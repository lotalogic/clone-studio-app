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

//! The text-to-speech interface, one implementation per model: the Python
//! sidecar (OmniVoice) and the native ZONOS3-Mini server. An in-process Rust
//! engine can implement it later without touching callers.

use crate::error::Result;
use crate::progress::VoiceProgress;
use crate::registry::ModelId;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Progress callback for voice operations (`voice://progress` in the app).
pub type ProgressFn<'a> = &'a (dyn Fn(VoiceProgress) + Send + Sync);

#[derive(Debug, Clone, PartialEq)]
pub struct CreateVoiceRequest {
    /// Reference recording (WAV, any rate; 3 to 10 s works best).
    pub ref_wav: PathBuf,
    /// What is said in the recording. Must not be empty for a model that
    /// needs a transcript (`ModelId::needs_transcript`); ignored otherwise.
    pub ref_text: String,
    /// The voice's language (ISO 639-1): a model with one component per
    /// language clones with that language's.
    pub language: String,
    /// Where to write the voice profile (engine-specific format).
    pub profile_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceInfo {
    /// Transcript as stored in the profile (the engine may add punctuation).
    pub ref_text: String,
    /// Reference audio kept after silence trimming, in seconds.
    pub ref_secs: f64,
    pub elapsed_secs: f64,
}

/// OmniVoice's normal decoding steps (`model_params`: profile `normal`).
pub const OMNIVOICE_NORMAL_STEPS: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct GenerateOptions {
    /// OmniVoice only; ZONOS3-Mini ignores these options.
    /// Decoding steps: 32 by default, 16 is about twice as fast.
    pub num_step: Option<u32>,
    /// > 1.0 speaks faster.
    pub speed: Option<f32>,
    pub guidance_scale: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GenerateRequest {
    pub text: String,
    /// Language id such as "fr"; `None` lets the model guess.
    pub language: Option<String>,
    pub profile_path: PathBuf,
    /// Output WAV, mono 16-bit at `GenerateInfo::sample_rate` (24 kHz for
    /// OmniVoice, 44.1 kHz for ZONOS3-Mini).
    pub output_wav: PathBuf,
    pub options: GenerateOptions,
    /// ZONOS3-Mini's prompt conditions measured for the voice (`None`: all
    /// unknown). OmniVoice ignores them.
    pub conditions: Option<crate::zonos::conditions::ReferenceConditions>,
    /// A manifest model's adapter arguments from its declared parameters
    /// (`model_params`), checked; empty for the built-in engines.
    pub params: serde_json::Map<String, serde_json::Value>,
}

/// Voice design (OmniVoice only): speech in a voice described by
/// attributes, from no reference (see `design.rs`).
#[derive(Debug, Clone, PartialEq)]
pub struct DesignRequest {
    pub text: String,
    pub language: String,
    /// OmniVoice's attribute list, e.g. "female, young adult, low pitch".
    pub instruct: String,
    /// Seeds the sampler: the same seed and instruct give the same voice.
    pub seed: u32,
    pub output_wav: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GenerateInfo {
    /// Monotonic host time when the generation request was dispatched, after model load.
    #[serde(skip)]
    pub dispatched_at: Option<std::time::Instant>,
    pub duration_secs: f64,
    pub sample_rate: u32,
    /// Wall time of the generation itself (model already loaded).
    pub elapsed_secs: f64,
    /// `elapsed_secs / duration_secs`; below 1.0 is faster than real time.
    pub rtf: Option<f64>,
    /// Peak resident memory of the engine process so far, if known.
    #[serde(default)]
    pub peak_rss_mb: Option<f64>,
    /// Accelerator memory in use (CUDA peak, MPS driver total), if any.
    #[serde(default)]
    pub gpu_mb: Option<f64>,
    /// The model that generated it. Set by each engine (the OmniVoice
    /// sidecar does not send it, hence the default).
    #[serde(default)]
    pub model: ModelId,
    /// Wall time of the whole `Engine::generate_speech` call (a model load
    /// and the loudness pass included), set by the engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_secs: Option<f64>,
}

#[async_trait]
pub trait TtsEngine: Send + Sync {
    /// Builds a reusable voice profile from a reference recording.
    async fn create_voice(
        &self,
        req: &CreateVoiceRequest,
        progress: ProgressFn<'_>,
    ) -> Result<VoiceInfo>;

    /// Speaks `req.text` with a voice profile into `req.output_wav`.
    async fn generate(
        &self,
        req: &GenerateRequest,
        progress: ProgressFn<'_>,
    ) -> Result<GenerateInfo>;

    /// Speaks `req.text` in a designed voice (no reference). Only OmniVoice
    /// has voice design; the default refuses.
    async fn design(
        &self,
        _req: &DesignRequest,
        _progress: ProgressFn<'_>,
    ) -> Result<GenerateInfo> {
        Err(crate::error::EngineError::Internal(
            "this voice model has no voice design".into(),
        ))
    }

    /// Loads the model ahead of the first request (optional).
    async fn preload(&self, progress: ProgressFn<'_>) -> Result<()>;

    /// Frees the model memory; the next request loads it again.
    async fn unload(&self) -> Result<()>;
}
