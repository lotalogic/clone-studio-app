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

//! Clone Studio engine: model downloads, the uv-managed Python environment,
//! the two TTS models (OmniVoice through a Python sidecar, ZONOS3-Mini
//! through its native server, see `registry` and `zonos`), speech-to-text
//! (a registry of Whisper models, one in memory at a time, see `stt`), and
//! reference audio taken from a YouTube video (`media`). No Tauri here:
//! progress goes through callbacks and the app turns it into events.
//!
//! Start with [`Engine`]; the modules are public for finer control.

pub mod artifacts;
pub mod audiocpp;
pub mod catalogue;
pub mod chatterbox;
pub mod children;
pub mod clean;
pub mod data_location;
pub mod default_voices;
pub mod design;
pub mod downloads;
pub mod edit;
mod engine;
pub mod entry_proposal;
pub mod error;
pub mod facts;
pub mod first_voice;
pub mod first_voice_rules;
pub mod hardware;
pub mod isolate;
pub mod llm;
pub mod loudness;
pub mod media;
pub mod model_params;
pub mod models;
pub mod net_guard;
pub mod note_quality;
pub mod progress;
pub mod protocol;
pub mod pyenv;
pub mod reference_edges;
pub mod reference_voices;
pub mod registry;
pub mod runtime_diag;
pub mod runtimes;
pub mod separate;
pub mod sidecar;
pub mod speaker;
pub mod stats;
pub mod stt;
pub mod tts;
pub mod tts_models;
pub mod tuning;
pub mod voice_pack;
pub mod voices;
pub mod zonos;

#[cfg(test)]
mod testutil;

pub use artifacts::{Artifact, ArtifactKind};
pub use clean::{
    AudioCleaner, CleanTarget, CleanerInfo, CleanerSpec, CleaningRecord, CleaningStage,
};
pub use design::{
    DesignedPreview, DesignedSource, GALLERY, GalleryCard, VoiceSpec, design_text, gallery_card,
};
pub use engine::{
    CloneTarget, Engine, EngineOptions, InstallPlan, LlmSession, ModelPaths, Provenance, RefText,
    ReferenceVoices, ResidencyListener, SetupStatus,
};
pub use error::{
    EngineError, HfAccessReason, InstallProblem, MediaProblem, RangeOf, RangeProblem, Result,
    WorkProblem,
};
pub use llm::{LlmEndpoint, LlmModel, LlmModelInfo, LlmRuntimeInfo, MemoryShortfall, Sampling};
pub use media::AudioFileInfo;
pub use media::{ImportProgressFn, ImportedAudio, MediaImporter, MediaOptions};
pub use progress::{
    ImportProgress, ImportStage, LlmModelProgress, ModelProgress, ResidencyEvent, SetupProgress,
    SetupStep, StepStatus, SttModelProgress, UnloadReason, VoiceProgress, VoiceStage,
};
pub use registry::{CloneFacts, CloneState, Component, ModelId, ModelInfo};
pub use runtime_diag::{
    ActiveTask, EngineRuntimeSnapshot, FinishedTask, GpuRuntime, LoadedComponent, MachineRuntime,
    ResidencyRuntime, SttRun, TaskGuard, TaskKind, TaskOutcome, TaskTracker,
};
pub use sidecar::{DevicePreference, LoadInfo};
pub use stt::junk::{
    Junk, Utterance as JudgedUtterance, judge as judge_utterance, usable_transcript,
};
pub use stt::vad::SileroVad;
pub use stt::{
    DEFAULT_STT_MODEL, SttEngine, SttModel, SttModelInfo, Transcriber, Transcription,
    WHISPER_SAMPLE_RATE,
};
pub use tokio_util::sync::CancellationToken;
pub use tts::{
    CreateVoiceRequest, GenerateInfo, GenerateOptions, GenerateRequest, ProgressFn, TtsEngine,
    VoiceInfo,
};
pub use voices::{
    DefaultSource, FileSource, FileStatus, MAX_VOICE_NAME_CHARS, PresetSource, RefTextSource,
    ReferenceSource, VideoSource, VoiceMeta, VoiceStore,
};
