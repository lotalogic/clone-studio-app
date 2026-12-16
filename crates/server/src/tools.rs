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

//! The MCP tools: their schemas, descriptions and dispatch.
//!
//! The tool list is written out by hand (no macro) so that what an agent can
//! call is exactly [`TOOL_NAMES`], visible in one place. In particular there
//! is no tool that approves, rejects or finishes a clone request: the
//! handler only holds an [`AgentCloneQueue`], which cannot do any of that.
//!
//! Everything an agent sends (text to speak, names, transcripts, paths) is
//! data. It is validated, stored or spoken, never interpreted: no template,
//! shell, path expansion or command is ever built from it.
//!
//! Busy rule: the tools that use a model or the audio devices (`speak`,
//! `transcribe_file`, `listen`, `request_voice_clone`) run one at a time
//! across all agents. A second such call while one runs answers at once
//! with an error of code `busy`, so an agent never hangs on another agent.
//! Work the user started in the app is not refused: the engine queues the
//! agent's request behind it (one model in memory, requests in order), so
//! such a call waits for it.

use cs_engine::{ModelId, Transcription};
use cs_lang::mt;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    ToolAnnotations,
};
use rmcp::schemars::{self, JsonSchema};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::audio_devices::{
    AudioDeviceList, AudioDevicesHost, Match, SetDeviceArgs, SetDeviceOut, SwitchFor, Target,
};
use crate::audio_file::{self, AUDIO_TYPES, checked_audio_path, decode_mono, to_whisper_rate};
use crate::brains::{BrainChoice, BrainsHost, BrainsReport, SwitchOrigin, SwitchOutcome};
use crate::clone_queue::{
    AgentCloneQueue, CloneRequest, MAX_REFERENCE_SECS, MAX_TRANSCRIPT_CHARS, MIN_REFERENCE_SECS,
    NewCloneRequest,
};
use crate::model_install::{ModelInstallHost, ModelKind, ModelRemovalHost, ModelToRemove};
use crate::page::{
    CLOSE_TOOL, CONTROL_TOOL, OPEN_TOOL, PAGE_TOOLS, PageAction, PageHost, PageOpened, PageReport,
    PageRequest,
};
use crate::settings::{Actor, KeyCode, SettingsHost, View, ViewHost, compact};
use crate::studio::{ApiError, ApiResult, Generated, HostAudio, Studio};
use crate::voice_deletion::{VoiceDeletionHost, VoiceToDelete};

/// Every tool an agent can call. Nothing else is dispatched. `show_view`,
/// `list_brains`, `switch_brain`, `list_audio_devices`, `set_audio_device`,
/// `request_voice_deletion`,
/// `request_model_install`, `propose_model_entry`, the stage tools
/// (`ui_*`, `stage_window`), the workflow tools and the page tools
/// (`open_page`, `close_page`, only while the web is allowed) are listed
/// only for the in-app assistant (a window to show, a user to confirm in
/// it); outside agents never get them.
pub const TOOL_NAMES: [&str; 51] = [
    "list_voices",
    "list_models",
    "describe_models",
    "speak",
    "list_brains",
    "switch_brain",
    "get_speech_latency",
    "timing_stats",
    "action_history",
    "describe_runtime",
    "system_volume",
    "list_audio_devices",
    "set_audio_device",
    "stop_speaking",
    "transcribe_file",
    "listen",
    "request_voice_clone",
    "get_clone_request",
    "get_settings",
    "update_settings",
    "update_voice",
    "update_model_params",
    "show_view",
    "request_voice_deletion",
    "request_model_install",
    "propose_model_entry",
    "request_model_removal",
    "list_preset_voices",
    "preview_preset_voice",
    "add_preset_voice",
    "load_tts_model",
    "use_voice_model",
    "ui_show",
    "ui_ask",
    "ui_patch",
    "ui_clear",
    "ui_custom",
    "show_sources",
    "show_paste_analysis",
    "stage_window",
    "open_directory",
    "close_directory",
    "list_workflows",
    "workflow_start",
    "workflow_status",
    "workflow_answer",
    "workflow_back",
    "workflow_cancel",
    "open_page",
    "close_page",
    "control_page",
];

#[path = "stage_tools.rs"]
mod stage_tools;
pub use stage_tools::{
    LONG_TOOLS, PASTE_TOOL, UI_TOOLS, WINDOW_TOOL, WORKFLOW_TOOLS, sources_scene,
};

#[cfg(test)]
pub(crate) fn sources_scene_for_tests(s: &[crate::web_source::WebSource]) -> serde_json::Value {
    sources_scene(s)
}

/// The tool that needs a window ([`ViewHost`]).
const VIEW_TOOL: &str = "show_view";
/// The owner's first name: shown to the in-app assistant only.
const OWNER_NAME_KEY: &str = "owner.name";
/// The tool that needs a user to confirm ([`VoiceDeletionHost`]).
const DELETE_TOOL: &str = "request_voice_deletion";
/// The tool that needs a user to confirm ([`ModelInstallHost`]).
const INSTALL_TOOL: &str = "request_model_install";
/// The tool that files a catalogue entry for the user to accept
/// ([`crate::model_entry::ModelEntryHost`]).
const ENTRY_TOOL: &str = "propose_model_entry";
/// The tools over the in-app assistant's brains ([`BrainsHost`]).
pub const BRAIN_TOOLS: [&str; 2] = ["list_brains", "switch_brain"];
/// The tool that needs a user to confirm ([`ModelRemovalHost`]).
const REMOVE_TOOL: &str = "request_model_removal";
/// Tools that change what the app holds or play on the speakers: the
/// in-app assistant's only (with [`Tools::with_model_install`]).
/// `timing_stats` too: the record is the user's history of use, which an
/// outside agent has no need of.
const IN_APP_MODEL_TOOLS: [&str; 4] = [
    "preview_preset_voice",
    "add_preset_voice",
    "load_tts_model",
    "timing_stats",
];
/// Most voices one deletion request may name.
pub const MAX_DELETE_VOICES: usize = 100;

/// Longest text `speak` accepts. The engines take one text per request with
/// no limit of their own, but quality and memory are untested past a few
/// sentences and a ZONOS3-Mini request times out after 5 minutes.
pub const MAX_SPEAK_CHARS: usize = 2000;
/// Longest audio `transcribe_file` accepts.
pub const MAX_TRANSCRIBE_SECS: f64 = 600.0;
/// `listen`: default and longest recording.
pub const DEFAULT_LISTEN_SECS: f32 = 5.0;
pub const MAX_LISTEN_SECS: f32 = 30.0;

/// The server's instructions to every MCP client.
fn instructions() -> String {
    mt!(tools::INSTRUCTIONS)
}

// ---------------------------------------------------------------- inputs

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoArgs {}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpeakArgs {
    /// The text to say, as plain text in the voice's language (up to 2000
    /// characters). It is spoken verbatim.
    pub text: String,
    /// Id of the voice, from list_voices. Default: the voice used last. A
    /// name is taken when it has one voice (else the user is asked which
    /// model).
    #[serde(default)]
    pub voice_id: Option<String>,
    /// Play the audio on the user's speakers. Default true. With false the
    /// audio is only generated and saved.
    #[serde(default)]
    pub play: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TranscribeFileArgs {
    /// Absolute path of an audio file on the user's machine.
    pub path: String,
    /// Language spoken, as an ISO 639-1 code such as "en" or "fr". Default:
    /// detected.
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListenArgs {
    /// How long to record, in seconds (1 to 30). Default 5.
    #[serde(default)]
    pub seconds: Option<f32>,
    /// Language spoken, as an ISO 639-1 code such as "en" or "fr". Default:
    /// detected.
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequestVoiceCloneArgs {
    /// Absolute path of a recording of the voice: 3 to 30 seconds of one
    /// person speaking clearly, without music.
    pub audio_path: String,
    /// Name for the new voice (1 to 80 characters).
    pub name: String,
    /// Language the voice will speak, as listed for the model by list_models
    /// (e.g. "fr", "en").
    pub language: String,
    /// Voice model to clone with, installed (see list_models).
    pub model: ModelArg,
    /// Exactly what is said in the recording. Used by models that need a
    /// transcript (omnivoice); when absent, the recording is transcribed.
    #[serde(default)]
    pub transcript: Option<String>,
}

/// A voice model id, as list_models gives it ("omnivoice", "zonos3-mini",
/// "kokoro", "chatterbox-mtl", "qwen3-tts-audiocpp"...).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ModelArg(pub String);

impl ModelArg {
    /// The model it names, looked up in the app's registry: an unknown id
    /// is refused, never fetched.
    pub fn model(&self) -> ApiResult<ModelId> {
        ModelId::named(&self.0).ok_or_else(|| {
            ApiError::invalid(mt!(
                tools::UNKNOWN_VOICE_MODEL,
                id = format!("{:?}", self.0)
            ))
        })
    }
}

impl From<ModelId> for ModelArg {
    fn from(m: ModelId) -> Self {
        Self(m.as_str().to_string())
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetCloneRequestArgs {
    /// The request_id returned by request_voice_clone.
    pub request_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateSettingsArgs {
    /// The settings to change, by key (from get_settings), with their new
    /// values: {"assistant.speak": false, "handsFree.responsiveness":
    /// "patient"}. Applied all together or not at all.
    pub changes: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShowViewArgs {
    /// settings: the assistant's settings; voice or transcript: the
    /// conversation (the stage).
    pub view: View,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequestVoiceDeletionArgs {
    /// Ids of the voices to delete, from list_voices. The assistant's own
    /// voice is always kept, even if listed.
    pub voice_ids: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequestModelInstallArgs {
    /// A catalogue id or an online Whisper source. Use online:tiny.en-q5_1 for
    /// the lightweight English whisper.cpp model, online:<variant> for its siblings,
    /// or online:<owner>/<repo>:<file.bin> for a public Whisper ggml file.
    pub model_id: String,
    /// Once installed, offer to use it: the speech-to-text model in use, or the
    /// default model for new voices. Default true.
    #[serde(default = "yes")]
    pub use_it: bool,
    /// For a voice model with one component per language (Pocket TTS):
    /// languages to add (ISO 639-1, "de"); the assistant's and the
    /// interface's languages are always taken. Omit otherwise.
    #[serde(default)]
    pub languages: Vec<String>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelIdArgs {
    /// Id of a voice model, from list_models or describe_models.
    pub model_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListPresetVoicesArgs {
    /// Id of a voice model, from list_models or describe_models.
    pub model_id: String,
    /// Only the voices of this language (ISO 639-1, "fr").
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PresetVoiceArgs {
    /// Id of a voice model that has preset voices.
    pub model_id: String,
    /// The preset's id, from list_preset_voices ("ff_siwis").
    pub preset_id: String,
    /// add_preset_voice: the name of the new voice (default the preset's).
    #[serde(default)]
    pub name: Option<String>,
    /// The language it speaks (default the preset's own; one the model
    /// speaks).
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PresetOut {
    pub id: String,
    pub name: String,
    pub language: String,
    pub gender: Option<String>,
    /// Upstream's note (quality grade...).
    pub note: Option<String>,
    /// The user's voice made from it, if already added.
    pub voice_id: Option<String>,
    /// That voice is the assistant's (listed first).
    pub is_assistant_voice: bool,
    /// The voice's own licence (SPDX, or "unknown"), when the model says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub licence: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PresetVoicesOut {
    pub model_id: String,
    pub model_name: String,
    pub installed: bool,
    pub clones: bool,
    pub presets: Vec<PresetOut>,
    /// How many presets the model has in all (before the language filter).
    pub total: usize,
    /// A ready stage scene (a list of these voices) for ui_show.
    pub scene: serde_json::Value,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AddedVoiceOut {
    pub voice_id: String,
    pub name: String,
    pub language: String,
    pub model: ModelArg,
    pub preset_id: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PreviewOut {
    pub model_id: String,
    pub preset_id: String,
    pub language: String,
    pub duration_secs: f64,
    pub playing: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct LoadModelOut {
    pub model_id: String,
    pub name: String,
    #[serde(flatten)]
    pub outcome: crate::studio::LoadOutcome,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ModelRemovalOut {
    pub request_id: String,
    /// Always pending: the user confirms or refuses in the app, and the
    /// model is removed only then.
    pub state: String,
    pub model_id: String,
    pub name: String,
    /// Freed on disk (its files and its Python environment).
    pub bytes: u64,
    /// The user's voices made with it: they stay, but cannot speak until
    /// the model is installed again.
    pub voices_kept: Vec<String>,
}

// ---------------------------------------------------------------- outputs

/// `list_brains`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct BrainsOut {
    /// Every provider, its state and models; `current` marks the brain
    /// answering now.
    pub brains: Vec<crate::brains::BrainEntry>,
    /// A switch asked during this turn, applied when it ends.
    pub pending: Option<BrainChoice>,
}

#[derive(Debug, Serialize, JsonSchema, PartialEq)]
pub struct VoiceOut {
    pub id: String,
    pub name: String,
    /// The language the voice speaks.
    pub language: String,
    /// The model that speaks with it.
    pub model: ModelArg,
    /// False when its model was removed: speak then fails.
    pub model_installed: bool,
    /// Where it came from: video or file (its excerpt can be reused to
    /// clone it with another model), preset (a model's ready-made voice),
    /// or null (a recording).
    pub source: Option<String>,
    /// Its original recording is kept: clone_voice with from_voice makes
    /// a new voice from it with another model (consent asked again).
    pub has_original: bool,
    /// The voice speak uses when no voice_id is given.
    pub is_default: bool,
    /// The voice the assistant speaks with (listed first).
    pub is_assistant_voice: bool,
    /// Why it is listed where it is: `assistant` (the assistant's voice),
    /// `default` (speak's default); empty for the others.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub current: Vec<crate::current::Role>,
    /// How it was made: "recorded" (the microphone), "video", "file",
    /// "designed" (a ready-made synthetic voice: nobody's real voice),
    /// "preset" (a model's own voice) or "default" (a ZONOS3-Mini default
    /// voice shipped with the app, made from a credited public recording).
    pub origin: &'static str,
    /// For a designed voice, what it was designed as ("female, young adult").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub designed_as: Option<String>,
    /// Its tuning now, every parameter its model supports ({"speed": 1.0}
    /// is its natural pace); change it with update_voice.
    #[schemars(with = "serde_json::Value")]
    pub tuning: serde_json::Map<String, serde_json::Value>,
}

/// `VoiceOut::origin`.
pub fn voice_origin(source: Option<&cs_engine::ReferenceSource>) -> &'static str {
    match source {
        None => "recorded",
        Some(cs_engine::ReferenceSource::Video(_)) => "video",
        Some(cs_engine::ReferenceSource::File(_)) => "file",
        Some(cs_engine::ReferenceSource::Designed(_)) => "designed",
        Some(cs_engine::ReferenceSource::Preset(_)) => "preset",
        Some(cs_engine::ReferenceSource::Default(_)) => "default",
    }
}

/// `list_voices`' ready scene: the voices in the order given (the
/// assistant's voice first), each marked with its first role.
pub fn voices_scene(voices: &[VoiceOut]) -> serde_json::Value {
    let items: Vec<serde_json::Value> = voices
        .iter()
        .take(200)
        .enumerate()
        .map(|(i, v)| {
            let model = v
                .model
                .model()
                .map(|m| m.display_name().to_string())
                .unwrap_or_else(|_| v.model.0.clone());
            let mut sub = vec![v.language.clone(), model];
            if v.is_assistant_voice {
                sub.push(mt!(tools::VOICE_ITEM_ASSISTANT));
            }
            if !v.model_installed {
                sub.push(mt!(tools::VOICE_ITEM_NOT_INSTALLED));
            }
            let mut it = serde_json::json!({
                "id": format!("v{i}"),
                "title": v.name.chars().take(200).collect::<String>(),
                "subtitle": sub.join(" · ").chars().take(300).collect::<String>(),
            });
            crate::current::mark_item(&mut it, &v.current);
            it
        })
        .collect();
    serde_json::json!({"id": "voices", "type": "list", "props": {"items": items, "select": "none"}})
}

/// A tunable parameter of a voice, as `list_voices` describes it.
#[derive(Debug, Serialize, JsonSchema, PartialEq)]
pub struct TuningParamOut {
    pub key: String,
    pub label: String,
    pub help: String,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub default: f64,
    /// The voice models that support it.
    pub models: Vec<ModelArg>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct VoicesOut {
    /// In display order: the assistant's voice first, then speak's default;
    /// the voices of one name together (one per model).
    pub voices: Vec<VoiceOut>,
    /// The names, in display order, each with the models it exists with:
    /// a name is one person's voice, each model a version of it.
    pub names: Vec<NameGroupOut>,
    /// What update_voice can change, and on which models.
    pub tunable: Vec<TuningParamOut>,
    /// A ready stage scene (a list of these voices, in this order, the
    /// assistant's voice marked) for ui_show.
    pub scene: serde_json::Value,
}

/// One name of `list_voices` and its versions.
#[derive(Debug, Serialize, JsonSchema, PartialEq)]
pub struct NameGroupOut {
    pub name: String,
    /// One per model, in display order.
    pub voices: Vec<NameGroupVoice>,
}

#[derive(Debug, Serialize, JsonSchema, PartialEq)]
pub struct NameGroupVoice {
    pub id: String,
    pub model: ModelArg,
}

/// `VoicesOut::names` from the voices in display order.
pub fn name_groups(voices: &[VoiceOut]) -> Vec<NameGroupOut> {
    let mut out: Vec<(String, NameGroupOut)> = Vec::new();
    for v in voices {
        let key = cs_engine::voices::voice_name_key(&v.name);
        let entry = NameGroupVoice {
            id: v.id.clone(),
            model: v.model.clone(),
        };
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some((_, g)) => g.voices.push(entry),
            None => out.push((
                key,
                NameGroupOut {
                    name: v.name.clone(),
                    voices: vec![entry],
                },
            )),
        }
    }
    out.into_iter().map(|(_, g)| g).collect()
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateVoiceArgs {
    /// Id of the voice, from list_voices.
    pub voice_id: String,
    /// The parameters to change, with their new values: {"speed": 1.1}.
    /// null resets one to its default. Applied all together or not at all.
    #[schemars(with = "serde_json::Value")]
    pub tuning: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateModelParamsArgs {
    /// The model's id, from list_models (e.g. "omnivoice").
    pub model: String,
    /// The parameters to change: {"profile": "normal"}; null resets one.
    #[schemars(with = "serde_json::Value")]
    pub values: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct UpdateModelParamsOut {
    pub model: String,
    /// Every parameter's value in use now.
    #[schemars(with = "serde_json::Value")]
    pub values: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct UpdateVoiceOut {
    pub voice_id: String,
    pub voice_name: String,
    /// The voice's tuning after the change, every supported parameter.
    #[schemars(with = "serde_json::Value")]
    pub tuning: serde_json::Map<String, serde_json::Value>,
}

/// Every parameter `model` supports, with the voice's value or its default.
pub fn effective_tuning(
    model: ModelId,
    t: Option<&cs_engine::tuning::VoiceTuning>,
) -> serde_json::Map<String, serde_json::Value> {
    cs_engine::tuning::params_for(model)
        .into_iter()
        .map(|p| {
            let v = match p.key {
                "speed" => t.and_then(|t| t.speed),
                _ => None,
            }
            .unwrap_or(p.default);
            (p.key.to_string(), serde_json::json!(v))
        })
        .collect()
}

fn tunable() -> Vec<TuningParamOut> {
    cs_engine::tuning::PARAMS
        .iter()
        .map(|p| TuningParamOut {
            key: p.key.into(),
            label: p
                .labels
                .iter()
                .find(|(l, _)| *l == "en")
                .map(|(_, s)| s.to_string())
                .unwrap_or_default(),
            help: p.help.into(),
            min: p.min,
            max: p.max,
            step: p.step,
            default: p.default,
            models: ModelId::all()
                .into_iter()
                .filter(|m| {
                    cs_engine::tuning::params_for(*m)
                        .iter()
                        .any(|q| q.key == p.key)
                })
                .map(ModelArg::from)
                .collect(),
        })
        .collect()
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct VoiceModelOut {
    pub id: ModelArg,
    pub name: String,
    pub installed: bool,
    /// Languages its voices can speak.
    pub languages: Vec<String>,
    /// Whether cloning needs the text of the recording.
    pub needs_transcript: bool,
    /// Licence of the weights (SPDX id).
    pub license: String,
    pub commercial_use: bool,
    /// Builds voices from a recording (false: ready-made voices only).
    pub clones: bool,
    /// Whether it can clone now: `{state: ready | needs-install (bytes) |
    /// needs-token (page: where the terms are accepted; the user types the
    /// token in Settings, never in conversation) | needs-terms (page) |
    /// not-supported}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cloning: Option<serde_json::Value>,
    /// How many ready-made voices it has (list_preset_voices).
    pub preset_voices: usize,
    /// Download and install size, about.
    pub install_bytes: u64,
    /// `in-use` (the model of the assistant's voice), `default` (the model
    /// for new voices); empty for the others.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub current: Vec<crate::current::Role>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SttModelOut {
    pub id: String,
    pub name: String,
    pub installed: bool,
    /// Used by every transcription. Exactly one is active (listed first).
    pub active: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ModelsOut {
    /// In display order: the model in use first, then the default for new
    /// voices; the same for the speech-to-text models (the active first).
    pub voice_models: Vec<VoiceModelOut>,
    pub speech_to_text_models: Vec<SttModelOut>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SpeakOut {
    /// Id of the audio in Clone Studio's list of generated audios.
    pub clip_id: String,
    /// The WAV file (mono, 16-bit).
    pub wav_path: String,
    pub duration_secs: f64,
    /// Time the model took to generate it.
    pub generate_secs: f64,
    pub voice_id: String,
    pub voice_name: String,
    pub language: String,
    pub model: ModelArg,
    /// Whether it started playing on the user's speakers.
    pub playing: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct StopOut {
    /// False when nothing started by this server was playing.
    pub stopped: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TranscriptionOut {
    /// What was said; empty when no speech was recognised.
    pub text: String,
    /// The speech-to-text model used.
    pub model_id: String,
    pub audio_secs: f64,
    /// Time spent loading the model, when this call loaded it.
    pub load_secs: Option<f64>,
    pub transcribe_secs: f64,
}

impl From<Transcription> for TranscriptionOut {
    fn from(t: Transcription) -> Self {
        Self {
            text: t.text,
            model_id: t.model_id,
            audio_secs: t.audio_secs,
            load_secs: t.load_secs,
            transcribe_secs: t.transcribe_secs,
        }
    }
}

#[derive(Debug, Serialize, JsonSchema, PartialEq)]
pub struct CloneRequestOut {
    pub request_id: String,
    /// pending (waiting for the user), cloning (approved, in progress),
    /// approved (voice_id is the new voice), rejected, failed (see error),
    /// expired (not answered within 10 minutes).
    pub state: String,
    pub name: String,
    pub language: String,
    pub model: ModelArg,
    pub duration_secs: f64,
    /// Unix time in milliseconds after which a pending request expires.
    pub expires_at: u64,
    pub voice_id: Option<String>,
    pub error: Option<String>,
}

impl From<CloneRequest> for CloneRequestOut {
    fn from(r: CloneRequest) -> Self {
        Self {
            request_id: r.id,
            state: r.state.as_str().into(),
            name: r.name,
            language: r.language,
            model: r.model.into(),
            duration_secs: r.duration_secs,
            expires_at: r.expires_at,
            voice_id: r.voice_id,
            error: r.error,
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SettingsOut {
    /// Version of the settings document.
    pub version: u32,
    /// One entry per setting: key, label, type, value, options (enum) or
    /// range, and you_may_change. Settings marked only_the_user can only
    /// be changed by the user in the app.
    pub settings: Vec<serde_json::Value>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct UpdateSettingsOut {
    /// True: every change was applied.
    pub applied: bool,
    /// The new value of each changed setting.
    pub changed: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ShowViewOut {
    pub view: View,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ModelInstallOut {
    pub request_id: String,
    /// Always pending: the user confirms or refuses in the app, and the
    /// download starts only then.
    pub state: String,
    /// voice (text to speech: clones and speaks) or speech-to-text.
    pub kind: ModelKind,
    pub model_id: String,
    pub name: String,
    /// What the download weighs; 0 when it is already installed.
    pub download_bytes: u64,
    pub licence: String,
    pub already_installed: bool,
    pub use_it: bool,
}

#[derive(Debug, Serialize, JsonSchema, PartialEq)]
pub struct NamedVoiceOut {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema, PartialEq)]
pub struct VoiceDeletionOut {
    pub request_id: String,
    /// Always pending: the user confirms or refuses in the app, and the
    /// voices are deleted only then.
    pub state: String,
    /// The voices the user is asked to delete.
    pub voices: Vec<NamedVoiceOut>,
    /// The assistant's voice, when it was asked for and left out.
    pub kept: Option<NamedVoiceOut>,
}

// ---------------------------------------------------------------- tool list

fn tool<I: JsonSchema + 'static, O: JsonSchema + 'static>(
    name: &'static str,
    title: &str,
    description: String,
    annotations: ToolAnnotations,
) -> Tool {
    Tool::new(name, description, Arc::new(JsonObject::new()))
        .with_input_schema::<I>()
        .with_output_schema::<O>()
        .with_title(title)
        .with_annotations(annotations)
}

fn read_only() -> ToolAnnotations {
    ToolAnnotations::new()
        .read_only(true)
        .destructive(false)
        .idempotent(true)
        .open_world(false)
}

fn acting() -> ToolAnnotations {
    ToolAnnotations::new()
        .read_only(false)
        .destructive(false)
        .idempotent(false)
        .open_world(false)
}

#[async_trait::async_trait]
pub trait SystemVolumeHost: Send + Sync {
    async fn adjust(&self, percent: Option<u8>) -> ApiResult<u8>;
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct VolumeArgs {
    /// Absolute target requested by the user; omit to read the current level.
    #[schemars(range(min = 0, max = 100))]
    percent: Option<u8>,
}

#[derive(Serialize, JsonSchema)]
struct VolumeOut {
    percent: u8,
}

/// The tools, in [`TOOL_NAMES`] order.
pub fn tool_list() -> Vec<Tool> {
    vec![
        tool::<NoArgs, VoicesOut>(
            "list_voices",
            &mt!(tools::list_voices::TITLE),
            mt!(tools::list_voices::DESCRIPTION),
            read_only(),
        ),
        tool::<NoArgs, ModelsOut>(
            "list_models",
            &mt!(tools::list_models::TITLE),
            mt!(tools::list_models::DESCRIPTION),
            read_only(),
        ),
        tool::<crate::models_tool::DescribeModelsArgs, crate::models_tool::DescribeModelsOut>(
            "describe_models",
            &mt!(tools::describe_models::TITLE),
            mt!(tools::describe_models::DESCRIPTION),
            read_only(),
        ),
        tool::<SpeakArgs, SpeakOut>(
            "speak",
            &mt!(tools::speak::TITLE),
            mt!(tools::speak::DESCRIPTION, max = MAX_SPEAK_CHARS),
            acting(),
        ),
        tool::<NoArgs, BrainsOut>(
            "list_brains",
            &mt!(tools::list_brains::TITLE),
            mt!(tools::list_brains::DESCRIPTION),
            read_only(),
        ),
        tool::<BrainChoice, SwitchOutcome>(
            "switch_brain",
            &mt!(tools::switch_brain::TITLE),
            mt!(tools::switch_brain::DESCRIPTION),
            acting().idempotent(true),
        ),
        tool::<NoArgs, crate::speech_latency::SpeechLatency>(
            "get_speech_latency",
            &mt!(tools::get_speech_latency::TITLE),
            mt!(tools::get_speech_latency::DESCRIPTION),
            read_only(),
        ),
        tool::<crate::timing_stats::TimingStatsArgs, crate::timing_stats::TimingStatsOut>(
            "timing_stats",
            &mt!(tools::timing_stats::TITLE),
            mt!(tools::timing_stats::DESCRIPTION),
            read_only(),
        ),
        tool::<crate::action_history::ActionHistoryArgs, crate::action_history::ActionHistoryOut>(
            "action_history",
            &mt!(tools::action_history::TITLE),
            mt!(tools::action_history::DESCRIPTION),
            read_only(),
        ),
        tool::<NoArgs, crate::runtime_tool::RuntimeReport>(
            "describe_runtime",
            &mt!(tools::describe_runtime::TITLE),
            mt!(tools::describe_runtime::DESCRIPTION),
            read_only(),
        ),
        tool::<VolumeArgs, VolumeOut>(
            "system_volume",
            &mt!(tools::system_volume::TITLE),
            mt!(tools::system_volume::DESCRIPTION),
            acting().idempotent(true),
        ),
        tool::<NoArgs, AudioDeviceList>(
            "list_audio_devices",
            &mt!(tools::list_audio_devices::TITLE),
            mt!(tools::list_audio_devices::DESCRIPTION),
            read_only(),
        ),
        tool::<SetDeviceArgs, SetDeviceOut>(
            "set_audio_device",
            &mt!(tools::set_audio_device::TITLE),
            mt!(tools::set_audio_device::DESCRIPTION),
            acting().idempotent(true),
        ),
        tool::<NoArgs, StopOut>(
            "stop_speaking",
            &mt!(tools::stop_speaking::TITLE),
            mt!(tools::stop_speaking::DESCRIPTION),
            acting().idempotent(true),
        ),
        tool::<TranscribeFileArgs, TranscriptionOut>(
            "transcribe_file",
            &mt!(tools::transcribe_file::TITLE),
            mt!(
                tools::transcribe_file::DESCRIPTION,
                formats = AUDIO_TYPES,
                minutes = MAX_TRANSCRIBE_SECS / 60.0,
                mb = audio_file::MAX_FILE_BYTES / (1024 * 1024),
            ),
            read_only().idempotent(false),
        ),
        tool::<ListenArgs, TranscriptionOut>(
            "listen",
            &mt!(tools::listen::TITLE),
            mt!(
                tools::listen::DESCRIPTION,
                default_secs = DEFAULT_LISTEN_SECS,
                max_secs = MAX_LISTEN_SECS,
            ),
            acting(),
        ),
        tool::<RequestVoiceCloneArgs, CloneRequestOut>(
            "request_voice_clone",
            &mt!(tools::request_voice_clone::TITLE),
            mt!(
                tools::request_voice_clone::DESCRIPTION,
                min = MIN_REFERENCE_SECS,
                max = MAX_REFERENCE_SECS,
                formats = AUDIO_TYPES,
            ),
            acting(),
        ),
        tool::<GetCloneRequestArgs, CloneRequestOut>(
            "get_clone_request",
            &mt!(tools::get_clone_request::TITLE),
            mt!(tools::get_clone_request::DESCRIPTION),
            read_only(),
        ),
        tool::<NoArgs, SettingsOut>(
            "get_settings",
            &mt!(tools::get_settings::TITLE),
            mt!(tools::get_settings::DESCRIPTION),
            read_only(),
        ),
        tool::<UpdateSettingsArgs, UpdateSettingsOut>(
            "update_settings",
            &mt!(tools::update_settings::TITLE),
            mt!(tools::update_settings::DESCRIPTION),
            acting().idempotent(true),
        ),
        tool::<UpdateVoiceArgs, UpdateVoiceOut>(
            "update_voice",
            &mt!(tools::update_voice::TITLE),
            mt!(tools::update_voice::DESCRIPTION),
            acting().idempotent(true),
        ),
        tool::<UpdateModelParamsArgs, UpdateModelParamsOut>(
            "update_model_params",
            &mt!(tools::update_model_params::TITLE),
            mt!(tools::update_model_params::DESCRIPTION),
            acting().idempotent(true),
        ),
        tool::<ShowViewArgs, ShowViewOut>(
            VIEW_TOOL,
            &mt!(tools::show_view::TITLE),
            mt!(tools::show_view::DESCRIPTION),
            acting().idempotent(true),
        ),
        tool::<RequestVoiceDeletionArgs, VoiceDeletionOut>(
            DELETE_TOOL,
            &mt!(tools::request_voice_deletion::TITLE),
            mt!(
                tools::request_voice_deletion::DESCRIPTION,
                max = MAX_DELETE_VOICES
            ),
            // A request the user confirms in the app: not destructive itself.
            acting(),
        ),
        tool::<RequestModelInstallArgs, ModelInstallOut>(
            INSTALL_TOOL,
            &mt!(tools::request_model_install::TITLE),
            mt!(tools::request_model_install::DESCRIPTION),
            acting(),
        ),
        tool::<crate::model_entry::ProposeModelEntryArgs, crate::model_entry::ModelEntryOut>(
            ENTRY_TOOL,
            &mt!(tools::propose_model_entry::TITLE),
            mt!(tools::propose_model_entry::DESCRIPTION),
            // A request the user accepts in the app: saves nothing itself.
            acting(),
        ),
        tool::<ModelIdArgs, ModelRemovalOut>(
            REMOVE_TOOL,
            &mt!(tools::request_model_removal::TITLE),
            mt!(tools::request_model_removal::DESCRIPTION),
            // A request the user confirms in the app: not destructive itself.
            acting(),
        ),
        tool::<ListPresetVoicesArgs, PresetVoicesOut>(
            "list_preset_voices",
            &mt!(tools::list_preset_voices::TITLE),
            mt!(tools::list_preset_voices::DESCRIPTION),
            read_only(),
        ),
        tool::<PresetVoiceArgs, PreviewOut>(
            "preview_preset_voice",
            &mt!(tools::preview_preset_voice::TITLE),
            mt!(tools::preview_preset_voice::DESCRIPTION),
            acting(),
        ),
        tool::<PresetVoiceArgs, AddedVoiceOut>(
            "add_preset_voice",
            &mt!(tools::add_preset_voice::TITLE),
            mt!(tools::add_preset_voice::DESCRIPTION),
            acting(),
        ),
        tool::<ModelIdArgs, LoadModelOut>(
            "load_tts_model",
            &mt!(tools::load_tts_model::TITLE),
            mt!(tools::load_tts_model::DESCRIPTION),
            acting(),
        ),
        tool::<ModelIdArgs, crate::voice_model::UseVoiceModelOut>(
            "use_voice_model",
            &mt!(tools::use_voice_model::TITLE),
            mt!(tools::use_voice_model::DESCRIPTION),
            acting(),
        ),
    ]
    .into_iter()
    .chain(stage_tools::tools())
    .chain(page_tools())
    .collect()
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpenPageArgs {
    /// The page's address, or a bare domain ("lemonde.fr"). Public http or
    /// https pages only. Give url or query, not both.
    #[serde(default)]
    pub url: Option<String>,
    /// Words to search for: a search results page is shown instead.
    #[serde(default)]
    pub query: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ClosePageOut {
    pub done: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ControlArgs {
    command: PageAction,
}

fn page_tools() -> Vec<Tool> {
    vec![
        tool::<OpenPageArgs, PageOpened>(
            OPEN_TOOL,
            &mt!(tools::open_page::TITLE),
            mt!(tools::open_page::DESCRIPTION),
            acting().open_world(true),
        ),
        tool::<NoArgs, ClosePageOut>(
            CLOSE_TOOL,
            &mt!(tools::close_page::TITLE),
            mt!(tools::close_page::DESCRIPTION),
            acting().idempotent(true),
        ),
        tool::<ControlArgs, PageReport>(
            CONTROL_TOOL,
            &mt!(tools::control_page::TITLE),
            mt!(tools::control_page::DESCRIPTION),
            acting().open_world(true),
        ),
    ]
}

// ---------------------------------------------------------------- results

/// What a tool returns, independent of the transport: the MCP handler
/// turns it into a `CallToolResult`, the in-app assistant (cs-agent) into a
/// tool message for its model. One implementation, two callers.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolOutput {
    /// The call failed; `summary` then starts with `Error (<code>): `.
    pub is_error: bool,
    /// One line for people (and models): "Generated 2.5 s of speech, now
    /// playing.", or the error.
    pub summary: String,
    /// The result as JSON (absent for errors), matching the output schema.
    pub structured: Option<serde_json::Value>,
}

impl ToolOutput {
    /// The text a model reads: the summary, then the JSON on its own line.
    /// The same two parts as the MCP content blocks.
    pub fn text(&self) -> String {
        match &self.structured {
            Some(v) => format!("{}\n{v}", self.summary),
            None => self.summary.clone(),
        }
    }
}

impl From<ToolOutput> for CallToolResult {
    fn from(o: ToolOutput) -> Self {
        if o.is_error {
            return CallToolResult::error(vec![ContentBlock::text(o.summary)]);
        }
        let json = o.structured.unwrap_or(serde_json::Value::Null);
        let mut r = CallToolResult::success(vec![
            ContentBlock::text(o.summary),
            ContentBlock::text(json.to_string()),
        ]);
        r.structured_content = Some(json);
        r
    }
}

/// A tool as a model sees it, without MCP types: what cs-agent turns into
/// each provider's tool definition.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub title: Option<String>,
    pub description: String,
    /// JSON Schema of the arguments (an object schema).
    pub input_schema: serde_json::Value,
}

/// [`tool_list`] without MCP types, in [`TOOL_NAMES`] order.
pub fn tool_specs() -> Vec<ToolSpec> {
    tool_list()
        .into_iter()
        .map(|t| ToolSpec {
            name: t.name.to_string(),
            title: t.title.clone(),
            description: t.description.as_deref().unwrap_or_default().to_string(),
            input_schema: serde_json::Value::Object((*t.input_schema).clone()),
        })
        .collect()
}

/// A name that is not one of [`TOOL_NAMES`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Unknown tool: {0:?}")]
pub struct UnknownTool(pub String);

/// A success: a one-line summary and the structured content.
fn success<T: Serialize>(summary: String, value: &T) -> ToolOutput {
    ToolOutput {
        is_error: false,
        summary,
        structured: Some(serde_json::to_value(value).unwrap_or(serde_json::Value::Null)),
    }
}

/// A tool error: text only (structured content must match the success
/// schema). The code comes first so an agent can act on `busy`.
fn failure(e: &ApiError) -> ToolOutput {
    let code = serde_json::to_value(e.code)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default();
    ToolOutput {
        is_error: true,
        summary: format!("Error ({code}): {}", e.message),
        structured: None,
    }
}

fn args<T: DeserializeOwned>(raw: Option<JsonObject>) -> ApiResult<T> {
    serde_json::from_value(serde_json::Value::Object(raw.unwrap_or_default()))
        .map_err(|e| ApiError::invalid(mt!(tools::INVALID_ARGUMENTS, error = e)))
}

/// The language rule of the engine (it becomes a Whisper argument and a
/// directory name): short, ASCII letters, digits, '-' and '_'.
fn checked_language(language: Option<String>) -> ApiResult<Option<String>> {
    match language.map(|l| l.trim().to_ascii_lowercase()) {
        None => Ok(None),
        Some(l) if l.is_empty() || l == "auto" => Ok(None),
        Some(l)
            if l.len() <= 16
                && l.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') =>
        {
            Ok(Some(l))
        }
        Some(l) => Err(ApiError::invalid(mt!(
            tools::UNKNOWN_LANGUAGE,
            language = format!("{l:?}")
        ))),
    }
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> ApiResult<T> + Send + 'static,
) -> ApiResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ApiError::failed(mt!(tools::TASK_FAILED, error = e)))?
}

// ---------------------------------------------------------------- handler

/// The MCP server handler. Cheap to clone: one per HTTP request.
#[derive(Clone)]
pub struct Tools {
    studio: Arc<dyn Studio>,
    host: Option<Arc<dyn HostAudio>>,
    clones: AgentCloneQueue,
    /// Held by the calls that use a model or a device (see the module doc).
    heavy: Arc<tokio::sync::Mutex<()>>,
    settings: Option<Arc<dyn SettingsHost>>,
    views: Option<Arc<dyn ViewHost>>,
    deletion: Option<Arc<dyn VoiceDeletionHost>>,
    installs: Option<Arc<dyn ModelInstallHost>>,
    entries: Option<Arc<dyn crate::model_entry::ModelEntryHost>>,
    brains: Option<Arc<dyn BrainsHost>>,
    volume: Option<Arc<dyn SystemVolumeHost>>,
    devices: Option<Arc<dyn AudioDevicesHost>>,
    timings: Option<Arc<crate::speech_latency::SpeechTimings>>,
    removals: Option<Arc<dyn ModelRemovalHost>>,
    stage: Option<Arc<crate::stage::Stage>>,
    window: Option<Arc<dyn crate::stage::StageWindow>>,
    workflows: Option<Arc<crate::workflows::Workflows>>,
    page: Option<Arc<dyn PageHost>>,
    voice_models: Option<Arc<dyn crate::voice_model::VoiceModelHost>>,
    history: Option<Arc<crate::action_history::ActionHistory>>,
    names: Option<Arc<crate::pseudonyms::Pseudonyms>>,
}

impl Tools {
    pub fn new(
        studio: Arc<dyn Studio>,
        host: Option<Arc<dyn HostAudio>>,
        clones: AgentCloneQueue,
    ) -> Self {
        Self {
            studio,
            host,
            clones,
            heavy: Arc::new(tokio::sync::Mutex::new(())),
            settings: None,
            views: None,
            deletion: None,
            installs: None,
            entries: None,
            brains: None,
            volume: None,
            devices: None,
            timings: None,
            history: None,
            names: None,
            removals: None,
            stage: None,
            window: None,
            workflows: None,
            page: None,
            voice_models: None,
        }
    }

    /// `use_voice_model`, over `host`. Only for the in-app assistant.
    pub fn with_voice_models(mut self, host: Arc<dyn crate::voice_model::VoiceModelHost>) -> Self {
        self.voice_models = Some(host);
        self
    }

    /// `open_page` and `close_page`, over `host`, offered while
    /// [`PageHost::enabled`]. Only for the in-app assistant.
    pub fn with_page(mut self, host: Arc<dyn PageHost>) -> Self {
        self.page = Some(host);
        self
    }

    fn page_host(&self) -> Option<&Arc<dyn PageHost>> {
        self.page.as_ref().filter(|p| p.enabled())
    }

    /// The `ui_*` tools, over `stage`. Only for the in-app assistant.
    pub fn with_stage(mut self, stage: Arc<crate::stage::Stage>) -> Self {
        self.stage = Some(stage);
        self
    }

    /// `stage_window`, over `window`. Only for the in-app assistant.
    pub fn with_stage_window(mut self, window: Arc<dyn crate::stage::StageWindow>) -> Self {
        self.window = Some(window);
        self
    }

    /// The workflow tools, over `workflows`. Only for the in-app assistant.
    pub fn with_workflows(mut self, workflows: Arc<crate::workflows::Workflows>) -> Self {
        self.workflows = Some(workflows);
        self
    }

    /// The settings tools work over `host` (without it they answer
    /// `unavailable`).
    pub fn with_settings(mut self, host: Arc<dyn SettingsHost>) -> Self {
        self.settings = Some(host);
        self
    }

    /// `show_view` is offered, over `views`.
    pub fn with_views(mut self, views: Arc<dyn ViewHost>) -> Self {
        self.views = Some(views);
        self
    }

    /// `request_voice_deletion` is offered, over `host`. Only for the
    /// in-app assistant: never give it to the MCP server for outside agents.
    pub fn with_voice_deletion(mut self, host: Arc<dyn VoiceDeletionHost>) -> Self {
        self.deletion = Some(host);
        self
    }

    /// `request_model_install` is offered, over `host`. Only for the in-app
    /// assistant.
    pub fn with_model_install(mut self, host: Arc<dyn ModelInstallHost>) -> Self {
        self.installs = Some(host);
        self
    }

    /// `propose_model_entry` is offered, over `host`, to an instance that
    /// also has a user to confirm installs. Only for the in-app assistant
    /// (and the CLI brains' private MCP): never for outside agents.
    pub fn with_model_entries(mut self, host: Arc<dyn crate::model_entry::ModelEntryHost>) -> Self {
        self.entries = Some(host);
        self
    }

    fn entry_host(&self) -> Option<&Arc<dyn crate::model_entry::ModelEntryHost>> {
        self.entries.as_ref().filter(|_| self.in_app())
    }

    /// `list_brains` and `switch_brain` are offered, over `host`. Only for
    /// the in-app assistant: never give it to the MCP server for outside
    /// agents.
    pub fn with_brains(mut self, host: Arc<dyn BrainsHost>) -> Self {
        self.brains = Some(host);
        self
    }

    pub fn with_system_volume(mut self, host: Arc<dyn SystemVolumeHost>) -> Self {
        self.volume = Some(host);
        self
    }

    /// `list_audio_devices` and `set_audio_device`, over `host`. Only for
    /// the in-app assistant (and the CLI brains' private MCP): never for
    /// outside agents, a wrong device can make the app deaf or silent.
    pub fn with_audio_devices(mut self, host: Arc<dyn AudioDevicesHost>) -> Self {
        self.devices = Some(host);
        self
    }

    pub fn with_speech_timings(
        mut self,
        timings: Arc<crate::speech_latency::SpeechTimings>,
    ) -> Self {
        self.timings = Some(timings);
        self
    }

    /// `action_history` is offered, over the session's record of acts.
    pub fn with_action_history(
        mut self,
        history: Arc<crate::action_history::ActionHistory>,
    ) -> Self {
        self.history = Some(history);
        self
    }

    /// Calls over MCP ([`Tools::call`], [`crate::HookedTools`]) read
    /// pseudonyms in their arguments as the names they stand for, and get
    /// results with every known name replaced: a model behind MCP is never
    /// the app's own local model.
    pub fn with_pseudonyms(mut self, names: Arc<crate::pseudonyms::Pseudonyms>) -> Self {
        self.names = Some(names);
        self
    }

    /// The pseudonyms MCP calls go through, when set.
    pub fn pseudonyms(&self) -> Option<&Arc<crate::pseudonyms::Pseudonyms>> {
        self.names.as_ref()
    }

    /// `request_model_removal` is offered, over `host`. Only for the
    /// in-app assistant.
    pub fn with_model_removal(mut self, host: Arc<dyn ModelRemovalHost>) -> Self {
        self.removals = Some(host);
        self
    }

    /// The in-app assistant's instance (it has a user to confirm installs):
    /// it gets the model tools that change things and the install paths.
    fn in_app(&self) -> bool {
        self.installs.is_some()
    }

    /// The tools this instance offers: all of [`tool_list`], `show_view`
    /// only with a window, `request_voice_deletion` only with a user to
    /// confirm.
    pub fn tools(&self) -> Vec<Tool> {
        tool_list()
            .into_iter()
            .filter(|t| self.volume.is_some() || t.name != "system_volume")
            .filter(|t| {
                self.devices.is_some()
                    || (t.name != "list_audio_devices" && t.name != "set_audio_device")
            })
            .filter(|t| self.timings.is_some() || t.name != "get_speech_latency")
            .filter(|t| self.history.is_some() || t.name != "action_history")
            .filter(|t| self.views.is_some() || t.name != VIEW_TOOL)
            .filter(|t| self.deletion.is_some() || t.name != DELETE_TOOL)
            .filter(|t| self.installs.is_some() || t.name != INSTALL_TOOL)
            .filter(|t| self.entry_host().is_some() || t.name != ENTRY_TOOL)
            .filter(|t| self.brains.is_some() || !BRAIN_TOOLS.contains(&t.name.as_ref()))
            .filter(|t| self.removals.is_some() || t.name != REMOVE_TOOL)
            .filter(|t| self.voice_models.is_some() || t.name != "use_voice_model")
            .filter(|t| self.in_app() || !IN_APP_MODEL_TOOLS.contains(&t.name.as_ref()))
            .filter(|t| self.stage.is_some() || !UI_TOOLS.contains(&t.name.as_ref()))
            .filter(|t| self.window.is_some() || t.name != WINDOW_TOOL)
            .filter(|t| self.workflows.is_some() || !WORKFLOW_TOOLS.contains(&t.name.as_ref()))
            .filter(|t| self.page_host().is_some() || !PAGE_TOOLS.contains(&t.name.as_ref()))
            .collect()
    }

    /// [`Tools::tools`] without MCP types.
    pub fn specs(&self) -> Vec<ToolSpec> {
        let offered: Vec<String> = self.tools().iter().map(|t| t.name.to_string()).collect();
        tool_specs()
            .into_iter()
            .filter(|s| offered.contains(&s.name))
            .collect()
    }

    fn settings_host(&self) -> ApiResult<&Arc<dyn SettingsHost>> {
        self.settings
            .as_ref()
            .ok_or_else(|| ApiError::unavailable(mt!(tools::NO_SETTINGS)))
    }

    fn host(&self) -> ApiResult<&Arc<dyn HostAudio>> {
        self.host
            .as_ref()
            .ok_or_else(|| ApiError::unavailable(mt!(tools::NO_AUDIO_DEVICES)))
    }

    fn try_heavy(&self) -> ApiResult<tokio::sync::OwnedMutexGuard<()>> {
        self.heavy
            .clone()
            .try_lock_owned()
            .map_err(|_| ApiError::busy(mt!(tools::BUSY)))
    }

    /// Runs tool `name` for MCP. `Err` only for a name that is not a tool
    /// (a protocol error); tool failures are `Ok` results with `isError`.
    pub async fn call(
        &self,
        name: &str,
        raw: Option<JsonObject>,
    ) -> Result<CallToolResult, ErrorData> {
        let raw = match (&self.names, raw) {
            (Some(n), Some(args)) => Some(crate::pseudonyms::inbound_args(n, &args)),
            (_, raw) => raw,
        };
        self.run(name, raw)
            .await
            .map(|o| match &self.names {
                Some(n) => crate::pseudonyms::outbound_output(n, o),
                None => o,
            })
            .map(Into::into)
            .map_err(|e| ErrorData::invalid_params(e.to_string(), None))
    }

    /// Runs tool `name`, whatever the caller (MCP or the in-app assistant).
    /// `Err` only for a name that is not one of [`TOOL_NAMES`].
    pub async fn run(
        &self,
        name: &str,
        raw: Option<JsonObject>,
    ) -> Result<ToolOutput, UnknownTool> {
        let result = match name {
            "list_voices" => self.list_voices(raw).await,
            "list_models" => self.list_models(raw).await,
            "describe_models" => self.describe_models(raw).await,
            "describe_runtime" => self.describe_runtime(raw).await,
            "speak" => self.speak(raw).await,
            "stop_speaking" => self.stop_speaking(raw).await,
            "transcribe_file" => self.transcribe_file(raw).await,
            "listen" => self.listen(raw).await,
            "request_voice_clone" => self.request_voice_clone(raw).await,
            "get_clone_request" => self.get_clone_request(raw).await,
            "get_settings" => self.get_settings(raw).await,
            "update_settings" => self.update_settings(raw).await,
            "update_voice" => self.update_voice(raw).await,
            "update_model_params" => self.update_model_params(raw).await,
            VIEW_TOOL if self.views.is_some() => self.show_view(raw).await,
            DELETE_TOOL if self.deletion.is_some() => self.request_voice_deletion(raw).await,
            INSTALL_TOOL if self.installs.is_some() => self.request_model_install(raw).await,
            ENTRY_TOOL => match self.entry_host() {
                Some(host) => Self::propose_model_entry(host.as_ref(), raw).await,
                None => return Err(UnknownTool(name.into())),
            },
            "system_volume" => match &self.volume {
                Some(host) => self.system_volume(host.as_ref(), raw).await,
                None => return Err(UnknownTool(name.into())),
            },
            "list_audio_devices" => match &self.devices {
                Some(host) => self.list_audio_devices(host.as_ref(), raw).await,
                None => return Err(UnknownTool(name.into())),
            },
            "set_audio_device" => match &self.devices {
                Some(host) => self.set_audio_device(host.as_ref(), raw).await,
                None => return Err(UnknownTool(name.into())),
            },
            "get_speech_latency" => match &self.timings {
                Some(timings) => self.speech_latency(timings, raw),
                None => return Err(UnknownTool(name.into())),
            },
            "list_brains" if self.brains.is_some() => self.list_brains(raw).await,
            "switch_brain" if self.brains.is_some() => self.switch_brain(raw).await,
            OPEN_TOOL if self.page_host().is_some() => self.open_page(raw).await,
            CONTROL_TOOL if self.page_host().is_some() => self.control_page(raw).await,
            CLOSE_TOOL if self.page_host().is_some() => self.close_page(raw).await,
            REMOVE_TOOL if self.removals.is_some() => self.request_model_removal(raw).await,
            "list_preset_voices" => self.list_preset_voices(raw).await,
            "preview_preset_voice" if self.in_app() => self.preview_preset_voice(raw).await,
            "add_preset_voice" if self.in_app() => self.add_preset_voice(raw).await,
            "load_tts_model" if self.in_app() => self.load_tts_model(raw).await,
            "timing_stats" if self.in_app() => self.timing_stats(raw).await,
            "action_history" => match &self.history {
                Some(h) => self.action_history(h, raw),
                None => Err(ApiError::unavailable(mt!(tools::action_history::NONE_KEPT))),
            },
            "use_voice_model" => match &self.voice_models {
                Some(host) => Self::use_voice_model(host.as_ref(), raw).await,
                None => return Err(UnknownTool(name.into())),
            },
            other => match self.run_stage(other, raw).await {
                Some(r) => r,
                None => return Err(UnknownTool(name.to_string())),
            },
        };
        Ok(result.unwrap_or_else(|e| {
            log::info!("local API: {name} failed: {e}");
            failure(&e)
        }))
    }

    async fn default_voice(&self) -> Option<String> {
        let voices = self.studio.voices().await;
        let last = self.studio.last_voice_id().await;
        last.filter(|id| voices.iter().any(|v| &v.id == id))
            .or_else(|| voices.first().map(|v| v.id.clone()))
    }

    async fn list_voices(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        use crate::current::{Role, current_first, grouped_by_name};
        let NoArgs {} = args(raw)?;
        let voices = self.studio.voices().await;
        let models = self.studio.models().await;
        let default = self.default_voice().await;
        let assistant = self.studio.assistant_voice_id().await;
        let installed =
            |v: &cs_engine::VoiceMeta| models.iter().any(|x| x.id == v.model && x.installed);
        let marked = grouped_by_name(
            current_first(
                voices,
                &[
                    (Role::Assistant, &|v: &cs_engine::VoiceMeta| {
                        assistant.as_deref() == Some(v.id.as_str())
                    }),
                    (Role::Default, &|v: &cs_engine::VoiceMeta| {
                        default.as_deref() == Some(v.id.as_str())
                    }),
                ],
            ),
            |v| v.name.as_str(),
            installed,
        );
        let out = VoicesOut {
            voices: marked
                .into_iter()
                .map(|m| {
                    let (v, current) = (m.item, m.roles);
                    VoiceOut {
                        model_installed: models.iter().any(|x| x.id == v.model && x.installed),
                        is_default: current.contains(&Role::Default),
                        is_assistant_voice: current.contains(&Role::Assistant),
                        current,
                        origin: voice_origin(v.source.as_ref()),
                        designed_as: match &v.source {
                            Some(cs_engine::ReferenceSource::Designed(d)) => {
                                Some(d.spec.instruct())
                            }
                            _ => None,
                        },
                        tuning: effective_tuning(v.model, v.tuning.as_ref()),
                        source: v.source.as_ref().map(|s| voice_origin(Some(s)).to_owned()),
                        has_original: v.original.is_some(),
                        id: v.id,
                        name: v.name,
                        language: v.language,
                        model: v.model.into(),
                    }
                })
                .collect(),
            names: Vec::new(),
            tunable: tunable(),
            scene: serde_json::Value::Null,
        };
        let out = VoicesOut {
            scene: voices_scene(&out.voices),
            names: name_groups(&out.voices),
            ..out
        };
        Ok(success(
            mt!(
                tools::list_voices::SUMMARY,
                count = out.voices.len(),
                names = out.names.len(),
                order = crate::current::ORDER_NOTE,
            ),
            &out,
        ))
    }

    /// `v` when it is a voice's id; else the voice that name resolves to
    /// (`voice_names`: a name with several models takes the assistant's
    /// voice, else speak's default, when one of them is; otherwise the
    /// model is asked for).
    async fn voice_id_or_name(&self, v: &str) -> ApiResult<String> {
        use crate::voice_names::{NameMatch, resolve};
        let voices = self.studio.voices().await;
        if voices.iter().any(|x| x.id == v) {
            return Ok(v.to_string());
        }
        let assistant = self.studio.assistant_voice_id().await;
        let default = self.default_voice().await;
        let prefer = |x: &cs_engine::VoiceMeta| {
            assistant.as_deref() == Some(x.id.as_str()) || default.as_deref() == Some(x.id.as_str())
        };
        match resolve(
            cs_lang::Lang::English,
            &voices,
            |x| x.name.as_str(),
            |x| x.model,
            v,
            v,
            prefer,
        ) {
            NameMatch::One(x) => Ok(x.id.clone()),
            NameMatch::Models(xs) => Err(ApiError::invalid(mt!(
                tools::speak::NAME_MODELS,
                name = xs[0].name.clone(),
                models = xs
                    .iter()
                    .map(|x| format!("{} ({})", x.model.display_name(), x.id))
                    .collect::<Vec<_>>()
                    .join(", "),
            ))),
            NameMatch::None => Err(ApiError::not_found(mt!(
                tools::speak::UNKNOWN_VOICE,
                name = v.to_string()
            ))),
        }
    }

    async fn list_models(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        use crate::current::{Role, current_first, ordered};
        let NoArgs {} = args(raw)?;
        let in_use = self.current_voice_model().await;
        let default = self.studio.default_voice_model().await;
        let voice_models = current_first(
            self.studio.models().await,
            &[
                (Role::InUse, &|m: &cs_engine::ModelInfo| {
                    Some(m.id) == in_use
                }),
                (Role::Default, &|m: &cs_engine::ModelInfo| {
                    Some(m.id) == default
                }),
            ],
        );
        let stt = ordered(
            self.studio.stt_models().await,
            &[(Role::InUse, &|m: &cs_engine::SttModelInfo| m.active)],
        );
        let out = ModelsOut {
            voice_models: voice_models
                .into_iter()
                .map(|x| {
                    let m = x.item;
                    VoiceModelOut {
                        id: m.id.into(),
                        name: m.name,
                        installed: m.installed,
                        languages: m.languages,
                        needs_transcript: m.needs_transcript,
                        license: m.license,
                        commercial_use: m.commercial_use,
                        clones: m.clones,
                        cloning: m
                            .cloning
                            .as_ref()
                            .and_then(|c| serde_json::to_value(c).ok()),
                        preset_voices: m.preset_count,
                        install_bytes: m.install_bytes,
                        current: x.roles,
                    }
                })
                .collect(),
            speech_to_text_models: stt
                .into_iter()
                .map(|m| SttModelOut {
                    id: m.id,
                    name: m.name,
                    installed: m.installed,
                    active: m.active,
                })
                .collect(),
        };
        let installed = out.voice_models.iter().filter(|m| m.installed).count();
        Ok(success(
            mt!(
                tools::list_models::SUMMARY,
                installed = installed,
                count = out.voice_models.len(),
                order = crate::current::ORDER_NOTE,
            ),
            &out,
        ))
    }

    /// The model of the assistant's voice (the voice model in use), else
    /// the default model for new voices.
    async fn current_voice_model(&self) -> Option<ModelId> {
        let assistant = self.studio.assistant_voice_id().await;
        let voice_model = match assistant {
            Some(id) => self
                .studio
                .voices()
                .await
                .into_iter()
                .find(|v| v.id == id)
                .map(|v| v.model),
            None => None,
        };
        match voice_model {
            Some(m) => Some(m),
            None => self.studio.default_voice_model().await,
        }
    }

    async fn describe_models(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        use crate::models_tool as mt;
        let a: mt::DescribeModelsArgs = args(raw)?;
        let facts = self.studio.model_facts().await?;
        let (kept, left_out) = mt::select(&facts.report, &a);
        let not_listed = left_out.len();
        if let Some(id) = a.model_id.as_deref().filter(|s| !s.trim().is_empty())
            && kept.is_empty()
        {
            return Err(ApiError::not_found(mt!(
                tools::describe_models::NO_MODEL,
                id = format!("{id:?}")
            )));
        }
        let one = a.model_id.is_some() && kept.len() == 1;
        let paths = self.in_app();
        let mut summary = mt::summary(&facts, &kept, one);
        if one && let Some(line) = mt::voice_line(kept[0], paths) {
            summary.push(' ');
            summary.push_str(&line);
        }
        // The assistant's own voice, and so the voice model it speaks with.
        let assistant_voice = match &self.deletion {
            Some(d) => match d.protected_voice().await {
                Some(id) => self
                    .studio
                    .voices()
                    .await
                    .into_iter()
                    .find(|v| v.id == id)
                    .map(|v| {
                        let loaded = facts
                            .report
                            .models
                            .iter()
                            .find(|m| m.id == v.model.as_str())
                            .and_then(|m| m.loaded);
                        mt::AssistantVoice {
                            voice_id: v.id,
                            voice_name: v.name,
                            model_id: v.model.as_str().into(),
                            model_name: v.model.display_name().into(),
                            model_loaded: loaded,
                        }
                    }),
                None => None,
            },
            None => None,
        };
        if !one && let Some(av) = &assistant_voice {
            summary.push_str(&mt!(
                tools::describe_models::ASSISTANT_VOICE,
                voice = format!("{:?}", av.voice_name),
                model = av.model_name,
                loaded = match av.model_loaded {
                    Some(true) => mt!(tools::describe_models::LOADED_NOW),
                    Some(false) => mt!(tools::describe_models::NOT_LOADED_NOW),
                    None => String::new(),
                },
            ));
        }
        // In display order: in each family the one in use first.
        let default_model = self.studio.default_voice_model().await;
        let kept = mt::ordered(
            kept,
            assistant_voice.as_ref().map(|a| a.model_id.as_str()),
            default_model.map(|m| m.as_str()),
        );
        if !one {
            summary.push(' ');
            summary.push_str(crate::current::ORDER_NOTE);
        }
        let out = mt::DescribeModelsOut {
            brain: facts.brain.clone(),
            assistant_voice,
            machine: serde_json::to_value(&facts.report.machine).unwrap_or_default(),
            models: kept.iter().map(|m| mt::fact_json(m.item, paths)).collect(),
            processes: facts
                .report
                .processes
                .iter()
                .map(|p| serde_json::to_value(p).unwrap_or_default())
                .collect(),
            not_listed,
            available: mt::available(&left_out, facts.report.machine.total_bytes),
            scene: mt::scene(&kept, &left_out),
            paths_included: paths,
        };
        Ok(success(summary, &out))
    }

    async fn describe_runtime(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let _: NoArgs = args(raw)?;
        let report = self.studio.runtime_report().await?;
        let summary = report.summary();
        Ok(success(summary, &report))
    }

    async fn timing_stats(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        use crate::timing_stats as ts;
        let a: ts::TimingStatsArgs = args(raw)?;
        let models = self.studio.models().await;
        let voices = self.studio.voices().await;
        let f = ts::filter(&a, &models, &voices)?;
        let records = self.studio.timing_records().await;
        let lang = self.studio.user_lang().await;
        let (summary, out) = ts::build(&records, &f, &models, lang);
        Ok(success(summary, &out))
    }

    fn action_history(
        &self,
        history: &crate::action_history::ActionHistory,
        raw: Option<JsonObject>,
    ) -> ApiResult<ToolOutput> {
        use crate::action_history as ah;
        let a: ah::ActionHistoryArgs = args(raw)?;
        let (entries, matched) = history
            .list(&a)
            .map_err(|ah::BadKind| ApiError::invalid(mt!(tools::action_history::BAD_KIND)))?;
        let summary = if entries.is_empty() {
            mt!(tools::action_history::NONE)
        } else {
            mt!(
                tools::action_history::SUMMARY,
                shown = entries.len(),
                matched = matched
            )
        };
        Ok(success(summary, &ah::ActionHistoryOut { entries, matched }))
    }

    async fn system_volume(
        &self,
        host: &dyn SystemVolumeHost,
        raw: Option<JsonObject>,
    ) -> ApiResult<ToolOutput> {
        let VolumeArgs { percent } = args(raw)?;
        if percent.is_some_and(|n| n > 100) {
            return Err(ApiError::invalid(mt!(tools::system_volume::BAD_PERCENT)));
        }
        let percent = host.adjust(percent).await?;
        Ok(success(
            mt!(tools::system_volume::SUMMARY, percent = percent),
            &VolumeOut { percent },
        ))
    }

    async fn list_audio_devices(
        &self,
        host: &dyn AudioDevicesHost,
        raw: Option<JsonObject>,
    ) -> ApiResult<ToolOutput> {
        let NoArgs {} = args(raw)?;
        let list = host.list().await?;
        let summary = crate::audio_devices::summary(&list, host.language().await);
        Ok(success(summary, &list))
    }

    async fn set_audio_device(
        &self,
        host: &dyn AudioDevicesHost,
        raw: Option<JsonObject>,
    ) -> ApiResult<ToolOutput> {
        let SetDeviceArgs { kind, device } = args(raw)?;
        let list = host.list().await?;
        let devices = list.of(kind);
        let lang = host.language().await;
        let target = match crate::audio_devices::match_device(lang, &device, devices) {
            Match::Default => Target::Default,
            Match::Previous => Target::Previous,
            Match::One(i) => Target::Device(devices[i].id.clone()),
            Match::Ambiguous(found) => {
                let candidates: Vec<String> =
                    found.iter().map(|&i| devices[i].name.clone()).collect();
                return Ok(success(
                    mt!(
                        tools::set_audio_device::AMBIGUOUS,
                        kind = kind.as_str(),
                        device = device,
                        candidates = candidates.join(", "),
                    ),
                    &SetDeviceOut {
                        switched: None,
                        candidates,
                    },
                ));
            }
            Match::NoMatch => {
                let names: Vec<&str> = devices.iter().map(|d| d.name.as_str()).collect();
                return Err(ApiError::not_found(mt!(
                    tools::set_audio_device::NO_MATCH,
                    kind = kind.as_str(),
                    device = device,
                    names = names.join(", "),
                )));
            }
        };
        let switched = host.switch(kind, target, SwitchFor::Conversation).await?;
        Ok(success(
            switched.say.clone(),
            &SetDeviceOut {
                switched: Some(switched),
                candidates: Vec::new(),
            },
        ))
    }

    fn speech_latency(
        &self,
        timings: &crate::speech_latency::SpeechTimings,
        raw: Option<JsonObject>,
    ) -> ApiResult<ToolOutput> {
        let NoArgs {} = args(raw)?;
        let report = timings.report();
        Ok(success(report.spoken(cs_lang::Lang::English), &report))
    }

    fn brains_host(&self) -> ApiResult<&Arc<dyn BrainsHost>> {
        self.brains
            .as_ref()
            .ok_or_else(|| ApiError::unavailable(mt!(tools::NO_BRAINS)))
    }

    async fn list_brains(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let NoArgs {} = args(raw)?;
        let r: BrainsReport = self.brains_host()?.brains().await.current_first();
        let summary = format!(
            "{} {}",
            crate::brains::summary(&r),
            crate::current::ORDER_NOTE
        );
        Ok(success(
            summary,
            &BrainsOut {
                brains: r.brains,
                pending: r.pending,
            },
        ))
    }

    async fn switch_brain(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: BrainChoice = args(raw)?;
        let o: SwitchOutcome = self.brains_host()?.switch(&a, SwitchOrigin::Tool).await?;
        let summary = match o.status.as_str() {
            "unchanged" => mt!(tools::switch_brain::UNCHANGED, provider = o.provider_name),
            "scheduled" => mt!(
                tools::switch_brain::SCHEDULED,
                provider = o.provider_name,
                model = o.model,
            ),
            _ => mt!(
                tools::switch_brain::SWITCHED,
                provider = o.provider_name,
                model = o.model,
            ),
        };
        Ok(success(summary, &o))
    }

    async fn speak(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: SpeakArgs = args(raw)?;
        let text = a.text.trim().to_string();
        if text.is_empty() {
            return Err(ApiError::invalid(mt!(tools::speak::NO_TEXT)));
        }
        let chars = text.chars().count();
        if chars > MAX_SPEAK_CHARS {
            return Err(ApiError::invalid(mt!(
                tools::speak::TOO_LONG,
                chars = chars,
                max = MAX_SPEAK_CHARS,
            )));
        }
        let play = a.play.unwrap_or(true);
        // Checked before generating, so a host without speakers fails fast.
        let host = if play {
            Some(self.host()?.clone())
        } else {
            None
        };
        let voice_id = match a.voice_id.filter(|v| !v.trim().is_empty()) {
            Some(v) => self.voice_id_or_name(&v).await?,
            None => self
                .default_voice()
                .await
                .ok_or_else(|| ApiError::not_found(mt!(tools::speak::NO_VOICE)))?,
        };
        let _heavy = self.try_heavy()?;
        let g: Generated = self.studio.generate(&voice_id, &text).await?;
        let playing = match &host {
            Some(h) => {
                h.play(&g).await?;
                true
            }
            None => false,
        };
        let out = SpeakOut {
            clip_id: g.clip_id,
            wav_path: g.wav_path.to_string_lossy().into_owned(),
            duration_secs: g.duration_secs,
            generate_secs: g.generate_secs,
            voice_id: g.voice_id,
            voice_name: g.voice_name,
            language: g.language,
            model: g.model.into(),
            playing,
        };
        Ok(success(
            if playing {
                mt!(
                    tools::speak::GENERATED_PLAYING,
                    secs = format!("{:.1}", out.duration_secs)
                )
            } else {
                mt!(
                    tools::speak::GENERATED,
                    secs = format!("{:.1}", out.duration_secs)
                )
            },
            &out,
        ))
    }

    async fn stop_speaking(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let NoArgs {} = args(raw)?;
        let stopped = self.host()?.stop().await?;
        Ok(success(
            if stopped {
                mt!(tools::stop_speaking::STOPPED)
            } else {
                mt!(tools::stop_speaking::NOTHING)
            },
            &StopOut { stopped },
        ))
    }

    async fn transcribe_file(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: TranscribeFileArgs = args(raw)?;
        let language = checked_language(a.language)?;
        let _heavy = self.try_heavy()?;
        let samples = blocking(move || {
            let path = checked_audio_path(&a.path)?;
            to_whisper_rate(&decode_mono(&path, MAX_TRANSCRIBE_SECS)?)
        })
        .await?;
        let t: TranscriptionOut = self.studio.transcribe(samples, language).await?.into();
        Ok(success(transcription_summary(&t), &t))
    }

    async fn listen(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: ListenArgs = args(raw)?;
        let secs = a.seconds.unwrap_or(DEFAULT_LISTEN_SECS);
        if !(secs.is_finite() && (1.0..=MAX_LISTEN_SECS).contains(&secs)) {
            return Err(ApiError::invalid(mt!(
                tools::listen::BAD_SECONDS,
                max = MAX_LISTEN_SECS
            )));
        }
        let language = checked_language(a.language)?;
        let host = self.host()?.clone();
        let _heavy = self.try_heavy()?;
        let rec = host.record(secs).await?;
        let samples = blocking(move || {
            to_whisper_rate(&cs_engine::zonos::audio::Mono {
                samples: rec.samples,
                rate: rec.sample_rate,
            })
        })
        .await?;
        let t: TranscriptionOut = self.studio.transcribe(samples, language).await?.into();
        Ok(success(transcription_summary(&t), &t))
    }

    async fn request_voice_clone(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: RequestVoiceCloneArgs = args(raw)?;
        let model = a.model.model()?;
        if !model.clones() {
            return Err(ApiError::invalid(mt!(
                tools::request_voice_clone::NO_CLONE,
                model = model.display_name()
            )));
        }
        let name = cs_engine::voices::normalize_voice_name(&a.name)
            .map_err(|e| ApiError::invalid(e.to_string()))?;
        let language = checked_language(Some(a.language))?
            .ok_or_else(|| ApiError::invalid(mt!(tools::request_voice_clone::NO_LANGUAGE)))?;
        if !model.speaks(&language) {
            return Err(ApiError::invalid(mt!(
                tools::request_voice_clone::WRONG_LANGUAGE,
                model = model.display_name(),
                language = format!("{language:?}"),
                languages = model.languages().join(", "),
            )));
        }
        let installed = self
            .studio
            .models()
            .await
            .iter()
            .any(|m| m.id == model && m.installed);
        if !installed {
            return Err(ApiError::unavailable(mt!(
                tools::request_voice_clone::NOT_INSTALLED,
                model = model.display_name()
            )));
        }
        let transcript = a
            .transcript
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        if transcript
            .as_ref()
            .is_some_and(|t| t.chars().count() > MAX_TRANSCRIPT_CHARS)
        {
            return Err(ApiError::invalid(mt!(
                tools::request_voice_clone::TRANSCRIPT_TOO_LONG,
                max = MAX_TRANSCRIPT_CHARS
            )));
        }
        let _heavy = self.try_heavy()?;
        let clones = self.clones.clone();
        let source_path = a.audio_path;
        let req = blocking(move || {
            let path = checked_audio_path(&source_path)?;
            let audio = decode_mono(&path, MAX_REFERENCE_SECS)?;
            if audio.duration_secs() < MIN_REFERENCE_SECS {
                return Err(ApiError::invalid(mt!(
                    tools::request_voice_clone::TOO_SHORT,
                    secs = format!("{:.1}", audio.duration_secs()),
                    min = MIN_REFERENCE_SECS,
                )));
            }
            clones.submit(NewCloneRequest {
                name,
                language,
                model,
                transcript,
                source_path,
                audio,
            })
        })
        .await?;
        let out = CloneRequestOut::from(req);
        Ok(success(mt!(tools::request_voice_clone::PENDING), &out))
    }

    async fn get_clone_request(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: GetCloneRequestArgs = args(raw)?;
        let clones = self.clones.clone();
        let id = a.request_id;
        let req = blocking(move || {
            clones
                .get(&id)
                .ok_or_else(|| ApiError::not_found(mt!(tools::get_clone_request::NONE)))
        })
        .await?;
        let out = CloneRequestOut::from(req);
        Ok(success(
            mt!(tools::get_clone_request::SUMMARY, state = out.state),
            &out,
        ))
    }
}

impl Tools {
    async fn get_settings(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let NoArgs {} = args(raw)?;
        let doc = self.settings_host()?.document().await;
        let v = compact(&doc);
        let mut settings = v["settings"].as_array().cloned().unwrap_or_default();
        // Outside agents learn only whether a voice print exists and the
        // gate's state, never the owner's name.
        if !self.in_app() {
            settings.retain(|s| {
                s.get("key").and_then(serde_json::Value::as_str) != Some(OWNER_NAME_KEY)
            });
        }
        let out = SettingsOut {
            version: doc.version,
            settings,
        };
        Ok(success(
            mt!(tools::get_settings::SUMMARY, count = out.settings.len()),
            &out,
        ))
    }

    /// Permissions are checked here against the document, then again by
    /// the host's single validation path: a patch with one setting the
    /// user alone may change is refused whole, before anything is applied.
    async fn update_settings(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: UpdateSettingsArgs = args(raw)?;
        if a.changes.is_empty() {
            return Err(ApiError::invalid(mt!(tools::update_settings::EMPTY)));
        }
        let host = self.settings_host()?.clone();
        let doc = host.document().await;
        let mut forbidden = Vec::new();
        let mut unknown = Vec::new();
        for (key, value) in &a.changes {
            match doc.entry(key) {
                None => unknown.push(key.clone()),
                Some(e) => {
                    if let Err((KeyCode::Forbidden, _)) =
                        crate::settings::check(e, value, Actor::Assistant)
                    {
                        forbidden.push(key.clone());
                    }
                }
            }
        }
        if !forbidden.is_empty() {
            if let Some(wf) = &self.workflows {
                let args = serde_json::Map::from_iter([
                    ("key".into(), serde_json::Value::from(forbidden[0].clone())),
                    ("click_required".into(), serde_json::Value::Bool(true)),
                ]);
                let _ = wf
                    .start("settings", &args, crate::workflows::Origin::Model)
                    .await;
            }
            return Err(ApiError::forbidden(mt!(
                tools::update_settings::FORBIDDEN,
                keys = forbidden.join(", ")
            )));
        }
        if !unknown.is_empty() {
            return Err(ApiError::invalid(mt!(
                tools::update_settings::UNKNOWN,
                keys = unknown.join(", ")
            )));
        }
        let outcome = host.update(a.changes.clone(), Actor::Assistant).await?;
        if !outcome.applied {
            let why: Vec<String> = outcome
                .results
                .iter()
                .filter(|(_, r)| r.code != KeyCode::Ok && r.code != KeyCode::NotApplied)
                .map(|(k, r)| r.message.clone().unwrap_or_else(|| k.clone()))
                .collect();
            let forbidden = outcome
                .results
                .values()
                .any(|r| r.code == KeyCode::Forbidden);
            let message = mt!(tools::update_settings::REFUSED, why = why.join(" "));
            return Err(if forbidden {
                ApiError::forbidden(message)
            } else {
                ApiError::invalid(message)
            });
        }
        let mut changed = serde_json::Map::new();
        for key in a.changes.keys() {
            let value = outcome
                .document
                .entry(key)
                .map(|e| e.value.clone())
                .unwrap_or(serde_json::Value::Null);
            changed.insert(key.clone(), value);
        }
        let summary = mt!(
            tools::update_settings::CHANGED,
            keys = changed.keys().cloned().collect::<Vec<_>>().join(", ")
        );
        Ok(success(
            summary,
            &UpdateSettingsOut {
                applied: true,
                changed,
            },
        ))
    }

    async fn update_model_params(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: UpdateModelParamsArgs = args(raw)?;
        let model = a.model.trim();
        if cs_engine::model_params::declared_by_id(model).is_empty() {
            return Err(ApiError::invalid(mt!(
                tools::update_model_params::NO_PARAMS,
                model = format!("{model:?}")
            )));
        }
        let values = self.studio.set_model_params(model, a.values).await?;
        Ok(success(
            format!(
                "{model}: {}.",
                values
                    .iter()
                    .map(|(k, v)| format!("{k} {v}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            &UpdateModelParamsOut {
                model: model.to_string(),
                values,
            },
        ))
    }

    async fn update_voice(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: UpdateVoiceArgs = args(raw)?;
        if a.tuning.is_empty() {
            return Err(ApiError::invalid(mt!(tools::update_voice::EMPTY)));
        }
        let id = a.voice_id.trim();
        if !self.studio.voices().await.iter().any(|v| v.id == id) {
            return Err(ApiError::not_found(mt!(
                tools::update_voice::UNKNOWN,
                id = format!("{id:?}")
            )));
        }
        let v = self.studio.set_voice_tuning(id, a.tuning).await?;
        let tuning = effective_tuning(v.model, v.tuning.as_ref());
        let summary = mt!(
            tools::update_voice::SUMMARY,
            voice = v.name,
            tuning = tuning
                .iter()
                .map(|(k, x)| format!("{k} {x}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        Ok(success(
            summary,
            &UpdateVoiceOut {
                voice_id: v.id,
                voice_name: v.name,
                tuning,
            },
        ))
    }

    async fn show_view(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: ShowViewArgs = args(raw)?;
        let views = self
            .views
            .as_ref()
            .ok_or_else(|| ApiError::unavailable(mt!(tools::show_view::NO_WINDOW)))?;
        views.show_view(a.view)?;
        Ok(success(
            mt!(tools::show_view::SHOWN),
            &ShowViewOut { view: a.view },
        ))
    }

    async fn open_page(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: OpenPageArgs = args(raw)?;
        let host = self
            .page_host()
            .ok_or_else(|| ApiError::unavailable(mt!(tools::WEB_OFF)))?;
        let nonempty =
            |s: Option<String>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let request = match (nonempty(a.url), nonempty(a.query)) {
            (Some(u), None) => PageRequest::Url(u),
            (None, Some(q)) => PageRequest::Query(q),
            (Some(_), Some(_)) => return Err(ApiError::invalid(mt!(tools::open_page::BOTH))),
            (None, None) => return Err(ApiError::invalid(mt!(tools::open_page::NEITHER))),
        };
        let out = host.open(request).await?;
        Ok(success(crate::page::opened_summary(&out), &out))
    }

    async fn control_page(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: ControlArgs = args(raw)?;
        let host = self
            .page_host()
            .ok_or_else(|| ApiError::unavailable(mt!(tools::WEB_OFF)))?;
        // During a clone request, whose discussion to open comes from the
        // user's words of that request, never from the model's memory.
        if let (
            Some(wf),
            crate::page::PageAction::OpenItem { text, .. }
            | crate::page::PageAction::Find { text, .. },
        ) = (&self.workflows, &a.command)
        {
            wf.may_open_on_page(text).map_err(ApiError::forbidden)?;
        }
        let out = host.control(a.command).await?;
        Ok(success(crate::page::report_summary(&out), &out))
    }

    async fn close_page(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let NoArgs {} = args(raw)?;
        let host = self
            .page_host()
            .ok_or_else(|| ApiError::unavailable(mt!(tools::WEB_OFF)))?;
        let done = host.close().await?;
        Ok(success(done.clone(), &ClosePageOut { done }))
    }

    async fn request_model_install(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: RequestModelInstallArgs = args(raw)?;
        let host = self
            .installs
            .as_ref()
            .ok_or_else(|| ApiError::unavailable(mt!(tools::NO_CONFIRMER)))?;
        let model =
            crate::model_install::resolve(&*self.studio, &a.model_id, &a.languages, a.use_it)
                .await?;
        let installed = model.bytes == 0;
        if installed && !model.use_it {
            return Err(ApiError::invalid(mt!(
                tools::request_model_install::INSTALLED,
                model = model.name
            )));
        }
        let request_id = host.file(model.clone()).await?;
        let summary = mt!(
            tools::request_model_install::ASKED,
            action = if installed {
                mt!(tools::request_model_install::USING)
            } else {
                mt!(tools::request_model_install::INSTALLING)
            },
            model = model.name,
            kind = match model.kind {
                ModelKind::Voice => mt!(tools::request_model_install::KIND_VOICE),
                ModelKind::SpeechToText => mt!(tools::request_model_install::KIND_STT),
            },
        );
        let out = ModelInstallOut {
            request_id,
            state: "pending".into(),
            kind: model.kind,
            model_id: model.id,
            name: model.name,
            download_bytes: model.bytes,
            licence: model.licence,
            already_installed: installed,
            use_it: model.use_it,
        };
        Ok(success(summary, &out))
    }

    async fn propose_model_entry(
        host: &dyn crate::model_entry::ModelEntryHost,
        raw: Option<JsonObject>,
    ) -> ApiResult<ToolOutput> {
        use cs_engine::entry_proposal::{ProposalError, code_key, resolve};
        let Some(turn) = host.turn() else {
            return Err(ApiError::forbidden(mt!(
                tools::propose_model_entry::OUTSIDE_TURN
            )));
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        if let Err(limit) = host.limits().admit(&turn, now) {
            log::info!("catalogue entry proposal refused: {limit:?}");
            return Err(ApiError::busy(match limit {
                crate::model_entry::Limit::PerTurn => mt!(
                    tools::propose_model_entry::LIMIT_TURN,
                    max = crate::model_entry::PER_TURN
                ),
                crate::model_entry::Limit::PerHour => {
                    mt!(tools::propose_model_entry::LIMIT_HOUR)
                }
            }));
        }
        // Code anywhere is an architecture this version cannot run: said so,
        // not merely "invalid arguments".
        let value = serde_json::Value::Object(raw.clone().unwrap_or_default());
        if let Some(key) = code_key(&value) {
            log::info!("catalogue entry proposal refused: it would bring code ({key})");
            return Err(crate::model_entry::refusal(&ProposalError::Code(key)));
        }
        let a: crate::model_entry::ProposeModelEntryArgs = args(raw)?;
        let proposal = a.proposal()?;
        let entry = match resolve(&proposal, host.resolver()).await {
            Ok(e) => e,
            Err(e) => {
                log::info!(
                    "catalogue entry proposal {:?} (adapter {:?}) refused: {e}",
                    proposal.id,
                    proposal.adapter
                );
                return Err(crate::model_entry::refusal(&e));
            }
        };
        let request_id = host.file(entry.clone()).await?;
        log::info!(
            "catalogue entry {} proposed (adapter {}, {} file(s), {} bytes): waiting for the user",
            entry.id,
            entry.adapter,
            entry.file_count,
            entry.download_bytes
        );
        let size = format!("{} MB", (entry.download_bytes as f64 / 1e6).ceil() as u64);
        let summary = mt!(
            tools::propose_model_entry::ASKED,
            model = entry.name,
            adapter = entry.adapter_name,
            size = size,
            licence = entry.weights_licence,
        );
        let out = crate::model_entry::ModelEntryOut {
            request_id,
            state: "pending".into(),
            model_id: entry.id.clone(),
            name: entry.name.clone(),
            adapter: entry.adapter.clone(),
            download_bytes: entry.download_bytes,
            weights_licence: entry.weights_licence.clone(),
            sources: entry
                .sources
                .iter()
                .map(|s| format!("{}@{}", s.repo, s.commit))
                .collect(),
        };
        Ok(success(summary, &out))
    }

    async fn request_voice_deletion(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: RequestVoiceDeletionArgs = args(raw)?;
        let host = self
            .deletion
            .as_ref()
            .ok_or_else(|| ApiError::unavailable(mt!(tools::NO_CONFIRMER)))?;
        let mut ids: Vec<String> = Vec::new();
        for id in a.voice_ids {
            let id = id.trim().to_string();
            if !id.is_empty() && !ids.contains(&id) {
                ids.push(id);
            }
        }
        if ids.is_empty() {
            return Err(ApiError::invalid(mt!(tools::request_voice_deletion::EMPTY)));
        }
        if ids.len() > MAX_DELETE_VOICES {
            return Err(ApiError::invalid(mt!(
                tools::request_voice_deletion::TOO_MANY,
                max = MAX_DELETE_VOICES
            )));
        }
        let voices = self.studio.voices().await;
        let unknown: Vec<&str> = ids
            .iter()
            .filter(|id| !voices.iter().any(|v| &v.id == *id))
            .map(String::as_str)
            .collect();
        if !unknown.is_empty() {
            return Err(ApiError::invalid(mt!(
                tools::request_voice_deletion::UNKNOWN,
                ids = unknown.join(", ")
            )));
        }
        // Enforced here, not left to the model: the voice speaking now stays.
        let protected = host.protected_voice().await;
        let named = |id: &str| {
            voices.iter().find(|v| v.id == id).map(|v| VoiceToDelete {
                id: v.id.clone(),
                name: v.name.clone(),
            })
        };
        let kept = protected
            .as_deref()
            .filter(|p| ids.iter().any(|id| id == p))
            .and_then(named);
        let to_delete: Vec<VoiceToDelete> = ids
            .iter()
            .filter(|id| protected.as_deref() != Some(id.as_str()))
            .filter_map(|id| named(id))
            .collect();
        if to_delete.is_empty() {
            return Err(ApiError::forbidden(mt!(
                tools::request_voice_deletion::OWN_VOICE
            )));
        }
        let request_id = host.file(to_delete.clone()).await?;
        let out = VoiceDeletionOut {
            request_id,
            state: "pending".into(),
            voices: to_delete
                .into_iter()
                .map(|v| NamedVoiceOut {
                    id: v.id,
                    name: v.name,
                })
                .collect(),
            kept: kept.map(|v| NamedVoiceOut {
                id: v.id,
                name: v.name,
            }),
        };
        let n = out.voices.len();
        let mut summary = if n == 1 {
            mt!(tools::request_voice_deletion::ASKED_ONE, count = n)
        } else {
            mt!(tools::request_voice_deletion::ASKED_MANY, count = n)
        };
        if let Some(k) = &out.kept {
            summary.push_str(&mt!(
                tools::request_voice_deletion::KEPT,
                voice = format!("{:?}", k.name)
            ));
        }
        Ok(success(summary, &out))
    }
}

impl Tools {
    /// A model with preset voices, by id.
    fn preset_model(id: &str) -> ApiResult<(ModelId, &'static cs_engine::tts_models::Manifest)> {
        let model = ModelArg(id.to_string()).model()?;
        let m = model
            .entry()
            .filter(|m| !m.presets.is_empty())
            .ok_or_else(|| {
                ApiError::invalid(mt!(
                    tools::list_preset_voices::NO_PRESETS,
                    model = model.display_name()
                ))
            })?;
        Ok((model, m))
    }

    async fn installed(&self, model: ModelId) -> bool {
        self.studio
            .models()
            .await
            .iter()
            .any(|m| m.id == model && m.installed)
    }

    async fn need_installed(&self, model: ModelId) -> ApiResult<()> {
        if self.installed(model).await {
            Ok(())
        } else {
            Err(ApiError::unavailable(mt!(
                tools::MODEL_NOT_INSTALLED,
                model = model.display_name()
            )))
        }
    }

    async fn list_preset_voices(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: ListPresetVoicesArgs = args(raw)?;
        let (model, m) = Self::preset_model(&a.model_id)?;
        let language = checked_language(a.language)?;
        let voices = self.studio.voices().await;
        let added = |preset: &str| {
            voices.iter().find_map(|v| match &v.source {
                Some(cs_engine::ReferenceSource::Preset(p))
                    if v.model == model && p.preset == preset =>
                {
                    Some(v.id.clone())
                }
                _ => None,
            })
        };
        let assistant = self.studio.assistant_voice_id().await;
        let presets: Vec<PresetOut> = m
            .presets
            .iter()
            .filter(|p| language.as_deref().is_none_or(|l| p.language == l))
            .map(|p| {
                let voice_id = added(&p.id);
                PresetOut {
                    licence: p.licence.clone(),
                    id: p.id.clone(),
                    name: p.name.clone(),
                    language: p.language.clone(),
                    gender: p.gender.clone(),
                    note: p.note.clone(),
                    is_assistant_voice: voice_id.is_some() && voice_id == assistant,
                    voice_id,
                }
            })
            .collect();
        // The one the assistant speaks with first (`crate::current`).
        let presets = crate::current::ordered(
            presets,
            &[(crate::current::Role::Assistant, &|p: &PresetOut| {
                p.is_assistant_voice
            })],
        );
        let fr: Vec<&str> = m
            .presets
            .iter()
            .filter(|p| p.language == "fr")
            .map(|p| p.name.as_str())
            .collect();
        let mut summary = mt!(
            tools::list_preset_voices::SUMMARY,
            model = m.name,
            count = m.presets.len(),
            french = if fr.is_empty() {
                mt!(tools::list_preset_voices::NONE_FRENCH)
            } else {
                mt!(
                    tools::list_preset_voices::FRENCH,
                    count = fr.len(),
                    names = fr.join(", "),
                )
            },
        );
        if language.is_some() {
            summary.push_str(&mt!(
                tools::list_preset_voices::LISTED,
                count = presets.len()
            ));
        }
        summary.push_str(". ");
        summary.push_str(crate::current::ORDER_NOTE);
        let items: Vec<serde_json::Value> = presets
            .iter()
            .take(60)
            .map(|p| {
                // One line per voice (the compact list): the name, then its
                // language code and licence, small.
                let mut meta = vec![p.language.clone()];
                if let Some(l) = &p.licence {
                    meta.push(if l.starts_with("CC0") {
                        "CC0".into()
                    } else {
                        l.replace('-', " ")
                    });
                }
                let mut it = serde_json::json!({
                    "id": format!("p-{}", p.id),
                    "title": p.name,
                    "meta": meta.join(" · "),
                });
                if p.is_assistant_voice {
                    crate::current::mark_item(&mut it, &[crate::current::Role::Assistant]);
                }
                it
            })
            .collect();
        let out = PresetVoicesOut {
            model_id: model.as_str().into(),
            model_name: m.name.clone(),
            installed: self.installed(model).await,
            clones: m.capabilities.clones,
            total: m.presets.len(),
            presets,
            scene: serde_json::json!({"id": "presets", "type": "list", "props": {"items": items, "select": "none", "density": "compact"}}),
        };
        Ok(success(summary, &out))
    }

    async fn preview_preset_voice(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: PresetVoiceArgs = args(raw)?;
        let (model, m) = Self::preset_model(&a.model_id)?;
        let p = m
            .preset(a.preset_id.trim())
            .ok_or_else(|| ApiError::not_found(mt!(tools::NO_PRESET)))?;
        let language = checked_language(a.language)?;
        self.need_installed(model).await?;
        let host = self.host()?.clone();
        let _heavy = self.try_heavy()?;
        let g = self
            .studio
            .preview_preset(model, &p.id, language.clone())
            .await?;
        host.play(&g).await?;
        let out = PreviewOut {
            model_id: model.as_str().into(),
            preset_id: p.id.clone(),
            language: g.language.clone(),
            duration_secs: g.duration_secs,
            playing: true,
        };
        Ok(success(
            mt!(
                tools::preview_preset_voice::PLAYING,
                voice = p.name,
                model = m.name,
                secs = format!("{:.1}", g.duration_secs),
            ),
            &out,
        ))
    }

    async fn add_preset_voice(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: PresetVoiceArgs = args(raw)?;
        let (model, m) = Self::preset_model(&a.model_id)?;
        let p = m
            .preset(a.preset_id.trim())
            .ok_or_else(|| ApiError::not_found(mt!(tools::NO_PRESET)))?;
        let language = checked_language(a.language)?;
        if let Some(l) = &language
            && !model.speaks(l)
        {
            return Err(ApiError::invalid(mt!(
                tools::add_preset_voice::WRONG_LANGUAGE,
                model = m.name,
                language = format!("{l:?}"),
            )));
        }
        self.need_installed(model).await?;
        let name = a
            .name
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty());
        let v = self
            .studio
            .add_preset_voice(model, &p.id, name, language)
            .await?;
        let out = AddedVoiceOut {
            voice_id: v.id.clone(),
            name: v.name.clone(),
            language: v.language.clone(),
            model: model.into(),
            preset_id: p.id.clone(),
        };
        Ok(success(
            mt!(
                tools::add_preset_voice::ADDED,
                voice = format!("{:?}", v.name),
                model = m.name,
                preset = p.id,
                id = v.id,
            ),
            &out,
        ))
    }

    async fn use_voice_model(
        host: &dyn crate::voice_model::VoiceModelHost,
        raw: Option<JsonObject>,
    ) -> ApiResult<ToolOutput> {
        let a: ModelIdArgs = args(raw)?;
        let model = ModelArg(a.model_id).model()?;
        let out = host.use_model(model.as_str()).await?;
        Ok(success(out.note.clone(), &out))
    }

    async fn load_tts_model(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: ModelIdArgs = args(raw)?;
        let model = ModelArg(a.model_id).model()?;
        self.need_installed(model).await?;
        let _heavy = self.try_heavy()?;
        let outcome = self.studio.load_tts_model(model).await?;
        let summary = if outcome.already_loaded {
            mt!(tools::load_tts_model::ALREADY, model = model.display_name())
        } else if outcome.unloaded.is_empty() {
            mt!(
                tools::load_tts_model::LOADED,
                model = model.display_name(),
                secs = format!("{:.0}", outcome.load_secs),
            )
        } else {
            mt!(
                tools::load_tts_model::LOADED_STOPPED,
                model = model.display_name(),
                secs = format!("{:.0}", outcome.load_secs),
                stopped = outcome.unloaded.join(", "),
            )
        };
        let out = LoadModelOut {
            model_id: model.as_str().into(),
            name: model.display_name().into(),
            outcome,
        };
        Ok(success(summary, &out))
    }

    async fn request_model_removal(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: ModelIdArgs = args(raw)?;
        let host = self
            .removals
            .as_ref()
            .ok_or_else(|| ApiError::unavailable(mt!(tools::NO_CONFIRMER)))?;
        let model = ModelArg(a.model_id).model()?;
        let info = self
            .studio
            .models()
            .await
            .into_iter()
            .find(|m| m.id == model)
            .ok_or_else(|| ApiError::not_found(mt!(tools::request_model_removal::NO_MODEL)))?;
        if !info.removable {
            return Err(ApiError::invalid(mt!(
                tools::request_model_removal::BUILT_IN,
                model = info.name
            )));
        }
        if !info.installed {
            return Err(ApiError::invalid(mt!(
                tools::request_model_removal::NOT_INSTALLED,
                model = info.name
            )));
        }
        let voices = self.studio.voices().await;
        // Enforced here, not left to the model: the assistant keeps its voice.
        if let Some(own) = host.protected_voice().await
            && let Some(v) = voices.iter().find(|v| v.id == own && v.model == model)
        {
            return Err(ApiError::forbidden(mt!(
                tools::request_model_removal::OWN_VOICE,
                voice = format!("{:?}", v.name),
                model = info.name,
            )));
        }
        let kept: Vec<String> = voices
            .iter()
            .filter(|v| v.model == model)
            .map(|v| v.name.clone())
            .collect();
        let bytes = self
            .studio
            .model_facts()
            .await
            .ok()
            .and_then(|f| {
                f.report
                    .models
                    .into_iter()
                    .find(|m| m.id == model.as_str())
                    .map(|m| m.disk_bytes)
            })
            .unwrap_or(info.install_bytes);
        let request_id = host
            .file(ModelToRemove {
                id: model.as_str().into(),
                name: info.name.clone(),
                bytes,
                voices: kept.clone(),
            })
            .await?;
        let mut summary = mt!(tools::request_model_removal::ASKED, model = info.name);
        if !kept.is_empty() {
            summary.push_str(&mt!(
                tools::request_model_removal::VOICES_KEPT,
                count = kept.len()
            ));
        }
        let out = ModelRemovalOut {
            request_id,
            state: "pending".into(),
            model_id: model.as_str().into(),
            name: info.name,
            bytes,
            voices_kept: kept,
        };
        Ok(success(summary, &out))
    }
}

fn transcription_summary(t: &TranscriptionOut) -> String {
    if t.text.is_empty() {
        mt!(tools::NO_SPEECH)
    } else {
        mt!(tools::TRANSCRIBED, secs = format!("{:.1}", t.audio_secs))
    }
}

impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(
                Implementation::new("clone-studio", env!("CARGO_PKG_VERSION"))
                    .with_title("Clone Studio"),
            )
            .with_instructions(instructions())
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(self.tools()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        self.call(&request.name, request.arguments)
            .await
            .map(Into::into)
    }
}

#[cfg(test)]
mod annotation_tests {
    use super::*;

    /// Every tool says what it does (Codex 0.172.0 asks an approval it
    /// cannot get in `exec` for a destructive or open-world MCP tool, and
    /// MCP's defaults for a tool without hints are both true): explicit,
    /// truthful hints for all of them.
    #[test]
    fn every_tool_has_explicit_truthful_annotations() {
        let tools = tool_list();
        assert_eq!(
            tools.len(),
            TOOL_NAMES.len(),
            "tool_list and TOOL_NAMES agree"
        );
        for t in &tools {
            let a = t
                .annotations
                .as_ref()
                .unwrap_or_else(|| panic!("{}: no annotations", t.name));
            for (hint, v) in [
                ("read_only", a.read_only_hint),
                ("destructive", a.destructive_hint),
                ("idempotent", a.idempotent_hint),
                ("open_world", a.open_world_hint),
            ] {
                assert!(v.is_some(), "{}: {hint} left to the default", t.name);
            }
            // Nothing of ours destroys by itself: deletions and removals are
            // requests the user confirms in the app.
            assert_eq!(a.destructive_hint, Some(false), "{}", t.name);
            let web = PAGE_TOOLS.contains(&t.name.as_ref()) && t.name != CLOSE_TOOL;
            assert_eq!(a.open_world_hint, Some(web), "{}", t.name);
        }
        for name in [
            DELETE_TOOL,
            REMOVE_TOOL,
            INSTALL_TOOL,
            "request_voice_clone",
        ] {
            let t = tools.iter().find(|t| t.name == name).unwrap();
            let a = t.annotations.as_ref().unwrap();
            assert_eq!(a.read_only_hint, Some(false), "{name}");
            assert!(
                t.description
                    .as_deref()
                    .is_some_and(|d| d.contains("does NOT") || d.contains("approve")),
                "{name}: the description says the user decides"
            );
        }
    }
}
