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

//! What the local API needs from its host, as two traits, so that the
//! transport (MCP over HTTP) stays separate from the app it serves:
//!
//! - [`Studio`]: the engine operations (voices, models, speech, transcription).
//!   The desktop app implements it over its one `Engine` and its list of
//!   generated audios; a future web server would implement it per user.
//! - [`HostAudio`]: the user's speakers and microphone. Optional: a host
//!   without local audio (a web server) passes none, and the tools that need
//!   it answer [`ErrorCode::Unavailable`].
//!
//! Nothing here depends on Tauri or on cs-audio.

use async_trait::async_trait;
use cs_engine::{ModelId, ModelInfo, SttModelInfo, Transcription, VoiceMeta};
use rmcp::schemars::{self, JsonSchema};
use serde::Serialize;
use std::path::PathBuf;

/// The class of a failure, as agents see it in `error.code`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The arguments are wrong; calling again with the same ones fails again.
    InvalidArgument,
    /// The voice, clip or request does not exist.
    NotFound,
    /// Another agent call, or the user, is using what this call needs. Retry
    /// later.
    Busy,
    /// This host cannot do it (no audio device, model not installed).
    Unavailable,
    /// Only the user may do it, in the app (a setting reserved to them).
    Forbidden,
    /// The operation ran and failed.
    Failed,
}

/// A tool failure: a code for programs and an English message for the
/// model and the logs. What the user sees goes through
/// [`ApiError::shown`]: a typed failure ([`Typed`]) or the text written for
/// the user (`user`) in their language, never the English message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[error("{message}")]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    /// The engine's typed failure, when it is one: one slot for the three
    /// kinds keeps the error small (it travels in every `Result`).
    #[serde(skip)]
    pub typed: Option<Typed>,
    /// What to show or say to the user, already in their language (from
    /// the language files); `None`: the failure has no text for them.
    #[serde(skip)]
    pub user: Option<String>,
}

/// What an engine failure is, typed so that it is said from the language
/// files (`range_text`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typed {
    Range(cs_engine::RangeProblem),
    Media(cs_engine::MediaProblem),
    Work(cs_engine::WorkProblem),
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            typed: None,
            user: None,
        }
    }

    /// The engine's failure `e`, typed as what it is (a range, a link or a
    /// work problem) so that [`ApiError::shown`] says it in the user's
    /// language; its English is the message.
    pub fn from_engine(code: ErrorCode, e: &cs_engine::EngineError) -> Self {
        let mut a = Self::new(code, e.to_string());
        a.typed = match e {
            cs_engine::EngineError::Range(r) => Some(Typed::Range(*r)),
            _ => e
                .media_problem()
                .map(Typed::Media)
                .or_else(|| e.work_problem().map(Typed::Work)),
        };
        a
    }

    /// The range problem this failure is, when it is one.
    pub fn range(&self) -> Option<cs_engine::RangeProblem> {
        match self.typed {
            Some(Typed::Range(r)) => Some(r),
            _ => None,
        }
    }

    /// The link problem this failure is, when it is one.
    pub fn media(&self) -> Option<cs_engine::MediaProblem> {
        match self.typed {
            Some(Typed::Media(m)) => Some(m),
            _ => None,
        }
    }

    /// The work problem this failure is, when it is one.
    pub fn work(&self) -> Option<cs_engine::WorkProblem> {
        match self.typed {
            Some(Typed::Work(w)) => Some(w),
            _ => None,
        }
    }

    /// The same failure, typed as the engine's work problem `w`.
    pub fn with_work(mut self, w: cs_engine::WorkProblem) -> Self {
        self.typed = Some(Typed::Work(w));
        self
    }

    /// The same failure, typed as the engine's link problem `m`.
    pub fn with_media(mut self, m: cs_engine::MediaProblem) -> Self {
        self.typed = Some(Typed::Media(m));
        self
    }

    /// The same failure, with `text` for the user (in their language).
    pub fn with_user(mut self, text: impl Into<String>) -> Self {
        self.user = Some(text.into());
        self
    }

    /// The message is already the user's text (made from the language
    /// files): shown as it is.
    pub fn for_user(mut self) -> Self {
        self.user = Some(self.message.clone());
        self
    }

    /// The same failure, typed as the engine's range problem `r`.
    pub fn with_range(mut self, r: cs_engine::RangeProblem) -> Self {
        self.typed = Some(Typed::Range(r));
        self
    }

    /// What to show or say to the user, in `lang`: a typed failure from
    /// the language files, else the user's text, else a generic line. The
    /// English message is for the model and the logs only (it can name
    /// tools and budgets): it is logged here, never shown.
    pub fn shown(&self, lang: cs_lang::Lang) -> String {
        if let Some(t) = self.for_user_in(lang) {
            return t;
        }
        log::info!(
            "a failure shown to the user as the generic line ({:?}): {}",
            self.code,
            self.message
        );
        cs_lang::tr!(lang, workflow::NOT_DONE)
    }

    /// The failure's own text for the user (a typed failure, or `user`),
    /// `None` when it has none: a caller adding detail to a line of its
    /// own adds nothing then.
    pub fn for_user_in(&self, lang: cs_lang::Lang) -> Option<String> {
        match self.typed {
            Some(Typed::Range(r)) => Some(crate::range_text::range_text(lang, r)),
            Some(Typed::Media(m)) => Some(crate::range_text::media_text(lang, m)),
            // A text a caller wrote for the user wins over a generic one.
            Some(Typed::Work(w)) => Some(
                self.user
                    .clone()
                    .unwrap_or_else(|| crate::range_text::work_text(lang, w)),
            ),
            None => self.user.clone(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidArgument, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, message)
    }

    pub fn busy(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Busy, message)
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Unavailable, message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Forbidden, message)
    }

    pub fn failed(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Failed, message)
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

/// One generated audio, added to the host's list of generated audios.
#[derive(Debug, Clone, PartialEq)]
pub struct Generated {
    /// The id of the entry in the host's list (`GeneratedClip.id` in the app).
    pub clip_id: String,
    /// The WAV on disk (mono 16-bit at the model's rate).
    pub wav_path: PathBuf,
    pub duration_secs: f64,
    pub voice_id: String,
    pub voice_name: String,
    pub language: String,
    pub model: ModelId,
    /// Inference time as the engine reported it.
    pub generate_secs: f64,
}

/// Microphone samples, mono, at the device's rate.
#[derive(Debug, Clone, PartialEq)]
pub struct Recorded {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

/// The engine operations behind the tools. Implementations must respect the
/// engine's rules (one TTS model in memory, requests serialised): the
/// desktop app's implementation goes through its single `Engine`, which
/// queues a request behind the ones in flight.
#[async_trait]
pub trait Studio: Send + Sync + 'static {
    /// Every voice, newest first.
    async fn voices(&self) -> Vec<VoiceMeta>;
    /// Every voice model, installed or not.
    async fn models(&self) -> Vec<ModelInfo>;
    /// A voice model split by language: the languages and cloning parts the
    /// next install takes with `extra` languages added, and what it
    /// downloads. `None` for any other model (and by default).
    async fn model_install_plan(
        &self,
        _model: ModelId,
        _extra: &[String],
    ) -> Option<cs_engine::InstallPlan> {
        None
    }
    /// Every speech-to-text model, installed or not; one is `active`.
    async fn stt_models(&self) -> Vec<SttModelInfo>;
    /// The voice of the last generation, if it still exists.
    async fn last_voice_id(&self) -> Option<String>;
    /// The voice the assistant speaks with, if it exists: listed first and
    /// marked wherever voices are listed (`crate::current`).
    async fn assistant_voice_id(&self) -> Option<String> {
        None
    }
    /// The default model for new voices (`voices.defaultModel`): marked
    /// in the voice model lists.
    async fn default_voice_model(&self) -> Option<ModelId> {
        None
    }
    /// The durable timings of clones and generations, oldest first
    /// (`cs_engine::stats`). None by default.
    async fn timing_records(&self) -> Vec<cs_engine::stats::TimingRecord> {
        Vec::new()
    }
    /// The language the user is spoken to in: the words of a ready scene a
    /// tool gives. English by default.
    async fn user_lang(&self) -> cs_lang::Lang {
        cs_lang::Lang::English
    }
    /// Speaks `text` (trimmed, non-empty) with voice `voice_id` and adds the
    /// result to the list of generated audios, exactly as the Generate
    /// screen does.
    async fn generate(&self, voice_id: &str, text: &str) -> ApiResult<Generated>;
    /// Transcribes 16 kHz mono samples with the active speech-to-text model.
    /// `language`: `None` lets the model detect it.
    async fn transcribe(
        &self,
        samples_16k: Vec<f32>,
        language: Option<String>,
    ) -> ApiResult<Transcription>;
    /// Every model with its facts, what is loaded and what it takes, and
    /// the assistant's brain (`describe_models`). A host that cannot say
    /// answers `unavailable` (the default).
    /// Changes a voice's tuning (`cs_engine::tuning`): checked against its
    /// model's parameters, all or nothing; returns the voice.
    /// Sets a model's declared parameters (`cs_engine::model_params`), all
    /// or nothing; the values in use after. Outside agents only read them.
    async fn set_model_params(
        &self,
        _model: &str,
        _patch: serde_json::Map<String, serde_json::Value>,
    ) -> ApiResult<serde_json::Map<String, serde_json::Value>> {
        Err(ApiError::forbidden(
            "Model parameters are changed in the app (Settings, or its assistant), not by outside agents.",
        ))
    }

    async fn set_voice_tuning(
        &self,
        _voice_id: &str,
        _patch: serde_json::Map<String, serde_json::Value>,
    ) -> ApiResult<VoiceMeta> {
        Err(ApiError::unavailable(
            "This Clone Studio server cannot change voices.",
        ))
    }

    async fn model_facts(&self) -> ApiResult<crate::models_tool::ModelFacts> {
        Err(ApiError::unavailable(
            "This Clone Studio server cannot describe its models.",
        ))
    }

    /// Sanitized runtime diagnostics for `describe_runtime`: where loaded
    /// components run, recent turn and STT timings, active/recent heavy tasks,
    /// and machine memory / GPU / residency state.
    async fn runtime_report(&self) -> ApiResult<crate::runtime_tool::RuntimeReport> {
        Err(ApiError::unavailable(cs_lang::mt!(
            tools::describe_runtime::UNAVAILABLE
        )))
    }

    /// One of a model's preset voices becomes a voice of the user's
    /// (`source.kind = "preset"`); nobody is cloned, so no consent.
    async fn add_preset_voice(
        &self,
        _model: ModelId,
        _preset: &str,
        _name: Option<String>,
        _language: Option<String>,
    ) -> ApiResult<VoiceMeta> {
        Err(ApiError::unavailable(
            "This Clone Studio server cannot add voices.",
        ))
    }

    /// A short sample of a preset voice (generated once, then cached).
    async fn preview_preset(
        &self,
        _model: ModelId,
        _preset: &str,
        _language: Option<String>,
    ) -> ApiResult<Generated> {
        Err(ApiError::unavailable(
            "This Clone Studio server cannot preview voices.",
        ))
    }

    /// Loads a voice model now, under the engine's memory rules.
    async fn load_tts_model(&self, _model: ModelId) -> ApiResult<LoadOutcome> {
        Err(ApiError::unavailable(
            "This Clone Studio server cannot load models.",
        ))
    }
}

/// What [`Studio::load_tts_model`] did.
#[derive(Debug, Clone, PartialEq, serde::Serialize, JsonSchema)]
pub struct LoadOutcome {
    /// It was already in memory.
    pub already_loaded: bool,
    /// What was stopped to make room (voice model, local language model).
    pub unloaded: Vec<String>,
    pub load_secs: f64,
    /// The device it runs on, when it says.
    pub device: Option<String>,
}

/// The user's speakers and microphone, with the app's device settings.
#[async_trait]
pub trait HostAudio: Send + Sync + 'static {
    /// Plays a generated audio on the output device. Returns once playback
    /// has started; it replaces whatever was playing.
    async fn play(&self, clip: &Generated) -> ApiResult<()>;
    /// Stops a playback started by [`HostAudio::play`]. `false` when none
    /// was playing (a sound the user started in the app is left alone).
    async fn stop(&self) -> ApiResult<bool>;
    /// Records `secs` seconds from the input device and returns them.
    /// [`ErrorCode::Busy`] when the app is already recording.
    async fn record(&self, secs: f32) -> ApiResult<Recorded>;
}
