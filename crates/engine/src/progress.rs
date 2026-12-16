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

//! Progress types. They serialise exactly like the matching types in
//! `src/lib/api.ts`, so the Tauri layer can emit them as event payloads.

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SetupStep {
    /// The first voice model, on a machine with none (`first_voice`
    /// policy: ZONOS3-Mini, or Kokoro when the install page falls back).
    VoiceModel,
    WhisperModel,
    /// The speaker model (CAM++): telling the owner's voice from others and
    /// from the assistant's own. Optional: its failure does not fail setup.
    SpeakerModel,
    /// NVIDIA Sortformer (`isolate::sortformer`): finds overlapped speech
    /// for voice isolation. Optional, like the speaker model.
    DiarizerModel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepStatus {
    Pending,
    Running,
    Done,
    Error,
}

/// Payload of the `setup://progress` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupProgress {
    pub step: SetupStep,
    pub status: StepStatus,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VoiceStage {
    StartingEngine,
    LoadingModel,
    Transcribing,
    Cloning,
    Generating,
}

/// Payload of the `voice://progress` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceProgress {
    pub stage: VoiceStage,
    pub message: Option<String>,
}

/// Payload of the `model://progress` event while `installModel` runs.
/// Byte counters cover the whole install (runtime and weights together);
/// both are `None` while the Python environment of OmniVoice installs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelProgress {
    pub model: crate::registry::ModelId,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    /// Short English log line: the file being fetched or copied, a uv line.
    pub message: Option<String>,
}

/// Payload of the `stt-model://progress` event while `installSttModel`
/// runs: bytes of the model's single file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SttModelProgress {
    /// The speech-to-text model id (`SttModelInfo.id`).
    pub model: String,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    /// Short English log line: the file being fetched.
    pub message: Option<String>,
}

/// Payload of the `llm-model://progress` event while `installLlmModel`
/// runs: bytes of the runtime (when it is missing) and the model file
/// together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmModelProgress {
    /// The language model id (`LlmModelInfo.id`).
    pub model: String,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    /// Short English log line: the file being fetched or copied.
    pub message: Option<String>,
}

/// Why the local language model left memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UnloadReason {
    /// No request for the idle timeout.
    Idle,
    /// OmniVoice needed the memory (generation, cloning, preload).
    Omnivoice,
    /// The app asked (`unload_llm`).
    Requested,
    Shutdown,
    /// Another model was selected.
    ModelChanged,
    /// Its file was removed.
    Removed,
    /// The voice separator needed the memory (isolating the voices of a
    /// video).
    Separator,
}

/// What is loaded and why it changed: the memory rule made visible
/// (`assistant://memory` in api.ts).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum ResidencyEvent {
    /// The language model is loading (`llama-server` starting).
    LlmLoading {
        model: String,
    },
    LlmReady {
        model: String,
        load_secs: f64,
    },
    LlmUnloaded {
        model: String,
        reason: UnloadReason,
    },
    LlmLoadFailed {
        model: String,
        error: String,
    },
    /// A voice model was stopped to make room: `reason` is "llm".
    TtsUnloaded {
        model: crate::registry::ModelId,
        reason: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ImportStage {
    /// Finding or installing yt-dlp, reading the video information, or
    /// looking up the cache.
    Preparing,
    Downloading,
    /// Decoding the range.
    Extracting,
}

/// Payload of the `import://progress` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportProgress {
    pub stage: ImportStage,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub message: Option<String>,
}

/// Rate limiter for progress callbacks.
pub(crate) struct Throttle {
    every: Duration,
    last: Option<Instant>,
}

impl Throttle {
    pub(crate) fn new(every: Duration) -> Self {
        Self { every, last: None }
    }

    pub(crate) fn ready(&mut self) -> bool {
        let now = Instant::now();
        match self.last {
            Some(t) if now.duration_since(t) < self.every => false,
            _ => {
                self.last = Some(now);
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialises_like_api_ts() {
        let p = SetupProgress {
            step: SetupStep::VoiceModel,
            status: StepStatus::Running,
            downloaded_bytes: Some(1),
            total_bytes: None,
            message: None,
        };
        assert_eq!(
            serde_json::to_string(&p).unwrap(),
            r#"{"step":"voice-model","status":"running","downloadedBytes":1,"totalBytes":null,"message":null}"#
        );
        let v = VoiceProgress {
            stage: VoiceStage::StartingEngine,
            message: Some("x".into()),
        };
        assert_eq!(
            serde_json::to_string(&v).unwrap(),
            r#"{"stage":"starting-engine","message":"x"}"#
        );
        let i = ImportProgress {
            stage: ImportStage::Downloading,
            downloaded_bytes: Some(10),
            total_bytes: None,
            message: None,
        };
        assert_eq!(
            serde_json::to_string(&i).unwrap(),
            r#"{"stage":"downloading","downloadedBytes":10,"totalBytes":null,"message":null}"#
        );
        let m = ModelProgress {
            model: crate::registry::ModelId::Zonos3Mini,
            downloaded_bytes: Some(5),
            total_bytes: Some(9),
            message: Some("gguf/zac-keep2.gguf".into()),
        };
        assert_eq!(
            serde_json::to_string(&m).unwrap(),
            r#"{"model":"zonos3-mini","downloadedBytes":5,"totalBytes":9,"message":"gguf/zac-keep2.gguf"}"#
        );
        let s = SttModelProgress {
            model: "whisper-base".into(),
            downloaded_bytes: Some(1),
            total_bytes: Some(2),
            message: None,
        };
        assert_eq!(
            serde_json::to_string(&s).unwrap(),
            r#"{"model":"whisper-base","downloadedBytes":1,"totalBytes":2,"message":null}"#
        );
        for (stage, name) in [
            (ImportStage::Preparing, "\"preparing\""),
            (ImportStage::Extracting, "\"extracting\""),
        ] {
            assert_eq!(serde_json::to_string(&stage).unwrap(), name);
        }
    }
}
