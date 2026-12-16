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

//! The assistant wired into the app: the commands and events of api.ts's
//! "assistant" section over cs-agent (the loop, the providers) and
//! cs-engine (local models, memory rule). The loop, prompts and providers
//! live in cs-agent; this file holds state, settings, audio and events.
//!
//! One turn at a time. The conversation is kept in memory for the session.

use async_trait::async_trait;
use cs_agent::continuation::{Gathered, NewPiece, Requests};
use cs_agent::handsfree::{Interruption, Responsiveness, TurnState};
use cs_agent::provider::catalog::{self, EffortOptions, ProviderModel};
use cs_agent::provider::config::{PrivacyNotice, mask_key, privacy_notice};
use cs_agent::provider::local::EngineLlm;
use cs_agent::provider::{ProviderEvent, Usage};
use cs_agent::speech::{SpeechStats, Utterance};
use cs_agent::voice_commands::{self, Decision, ErrorReaction, Gate, NameMatcher};
use cs_agent::{
    Agent, AgentEvent, AgentState, Conversation, PromptLanguage, ProviderConfig, ProviderKind,
    SpeechPlan, ToolRegistry, TurnInput, TurnOutcome, VoiceBrief,
};
use cs_audio::Clip;
use cs_engine::{
    JudgedUtterance, LlmModelInfo, LlmModelProgress, LlmRuntimeInfo, ModelId, ResidencyEvent,
    Transcription, UnloadReason, VoiceMeta, WHISPER_SAMPLE_RATE,
};
use cs_server::Tools;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Manager, State};
use tokio_util::sync::CancellationToken;

use crate::cli_brain::CliBrains;
use crate::clips::Source;
use crate::commands::{
    self, Direction, TaskGuard, blocking, emit, is_running, level_emitter, on_device,
    unless_cancelled,
};
use crate::error::{Error, Result};
use crate::handsfree::{self, NoteDto, TransitionBy};
use crate::presence;
use crate::settings::{ProviderEntry, Settings};
use crate::settings_api::{one, patch_user};
use crate::state::AppState;

pub const EV_STATUS: &str = "assistant://status";
pub const EV_EVENT: &str = "assistant://event";
pub const EV_TURN: &str = "assistant://turn";
pub const EV_MEMORY: &str = "assistant://memory";
pub const EV_LLM_PROGRESS: &str = "llm-model://progress";

/// A voice turn records at most this long.
const MAX_LISTEN_SECS: f32 = 120.0;
/// A recording shorter than this is not transcribed.
const MIN_LISTEN_SECS: f32 = 0.3;
/// A hands-free utterance waits at most this long for the turn it
/// interrupted (barge-in) to let go of the slot.
const INTERRUPT_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

use crate::commands::now_ms;

// ---------------------------------------------------------------- DTOs

/// `AssistantPhase` in api.ts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    Idle,
    LoadingModel,
    Listening,
    Transcribing,
    Thinking,
    CallingTool,
    Speaking,
}

/// `AssistantStatus` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantStatus {
    pub phase: Phase,
    pub tool: Option<String>,
    pub turn_id: Option<String>,
    pub since: u64,
    pub blocked: Option<BlockDto>,
}

/// `AssistantBlock` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockDto {
    pub kind: String,
    pub message: String,
    pub since: u64,
}

/// The gate's clock: Unix time, so `since` reads as Unix ms.
fn clock() -> std::time::Duration {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
}

/// `AssistantTurnSource` in api.ts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TurnSource {
    Text,
    Voice,
}

/// `AssistantTurnOutcome` in api.ts: the agent's, plus `ignored`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    Complete,
    Cancelled,
    Error,
    StepLimit,
    Malformed,
    Refused,
    Ignored,
}

impl From<TurnOutcome> for Outcome {
    fn from(o: TurnOutcome) -> Self {
        match o {
            TurnOutcome::Complete => Self::Complete,
            TurnOutcome::Cancelled => Self::Cancelled,
            TurnOutcome::Error => Self::Error,
            TurnOutcome::StepLimit => Self::StepLimit,
            TurnOutcome::Malformed => Self::Malformed,
            TurnOutcome::Refused => Self::Refused,
        }
    }
}

/// `AssistantError` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnErrorDto {
    pub kind: String,
    pub message: String,
    /// `insufficient-memory` only (`AssistantError.memory`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<cs_engine::MemoryShortfall>,
}

/// `AssistantToolCall` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallDto {
    pub call_id: String,
    pub name: String,
    pub summary: String,
    pub ok: Option<bool>,
    pub result: Option<String>,
}

/// `AssistantTimings` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimingsDto {
    pub transcribe_secs: Option<f64>,
    pub end_of_speech_secs: Option<f64>,
    pub first_token_secs: Option<f64>,
    pub text_secs: f64,
    pub total_secs: f64,
    pub model_load_secs: f64,
    pub steps: u32,
    pub speech: Option<SpeechStats>,
    /// Where the turn's seconds went (`AssistantTimeline` in api.ts); also
    /// logged as one `turn timing` line when the turn ends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeline: Option<cs_agent::TimelineSummary>,
}

/// `AssistantTurn` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnDto {
    pub turn_id: String,
    pub source: TurnSource,
    pub user_text: String,
    pub answer: String,
    pub outcome: Outcome,
    pub error: Option<TurnErrorDto>,
    pub tool_calls: Vec<ToolCallDto>,
    pub spoke_with_tool: bool,
    pub spoken_with: Option<String>,
    pub provider: ProviderKind,
    pub model: String,
    pub usage: Option<Usage>,
    pub timings: TimingsDto,
    pub dropped_turns: usize,
    pub transcription: Option<Transcription>,
    pub started_at: u64,
    /// Cut by the user's voice (hands-free).
    pub interrupted: bool,
    /// The web pages the turn used (`show_sources` shows them).
    pub sources: Vec<cs_server::WebSource>,
}

/// `AssistantEvent` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum EventDto {
    UserText {
        turn_id: String,
        text: String,
        source: TurnSource,
    },
    Delta {
        turn_id: String,
        text: String,
    },
    ToolStarted {
        turn_id: String,
        call_id: String,
        name: String,
        summary: String,
    },
    ToolFinished {
        turn_id: String,
        call_id: String,
        name: String,
        ok: bool,
        result: String,
    },
    Notice {
        turn_id: String,
        notice: ProviderEvent,
    },
    Speaking {
        turn_id: String,
        on: bool,
    },
}

/// `ProviderSettings` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSettingsDto {
    pub kind: ProviderKind,
    pub model: String,
    pub effort: Option<String>,
    pub effort_options: EffortOptions,
    pub base_url: Option<String>,
    pub api_key_set: bool,
    pub api_key_hint: Option<String>,
    /// The model's name and version ("Claude Haiku 5.5"), when known.
    pub model_name: Option<String>,
    /// What leaves the machine: information, nothing to accept.
    pub privacy: PrivacyNotice,
    /// The models to offer before a list is fetched, with their names.
    pub suggested_models: Vec<ProviderModel>,
    /// CLI providers only: the program's state (`CliStatus` in api.ts).
    pub cli: Option<cs_agent::cli::discover::CliStatus>,
    /// CLI providers only: the path the user entered, if any.
    pub cli_path: Option<String>,
}

/// `AssistantProviders` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvidersDto {
    pub active: ProviderKind,
    pub providers: Vec<ProviderSettingsDto>,
}

/// `ProviderModelList` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelListDto {
    pub models: Vec<ProviderModel>,
    pub suggested: Vec<ProviderModel>,
    pub fetched_at: Option<u64>,
    pub from_cache: bool,
    pub error: Option<TurnErrorDto>,
}

/// `AssistantSettings` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantSettingsDto {
    pub voice_id: Option<String>,
    pub speak: bool,
    pub language: Option<String>,
    pub hands_free_at_launch: bool,
    pub hands_free_responsiveness: Responsiveness,
    pub hands_free_interruption: Interruption,
}

/// The patch of `setAssistantSettings`: absent = unchanged, null = cleared.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantSettingsPatch {
    #[serde(default, deserialize_with = "some")]
    pub voice_id: Option<Option<String>>,
    pub speak: Option<bool>,
    #[serde(default, deserialize_with = "some")]
    pub language: Option<Option<String>>,
    pub hands_free_at_launch: Option<bool>,
    pub hands_free_responsiveness: Option<Responsiveness>,
    pub hands_free_interruption: Option<Interruption>,
}

/// The patch of `updateProvider`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderPatch {
    pub model: Option<String>,
    #[serde(default, deserialize_with = "some")]
    pub effort: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    pub base_url: Option<Option<String>>,
    /// CLI providers: the program's full path; null = look for it.
    #[serde(default, deserialize_with = "some")]
    pub cli_path: Option<Option<String>>,
}

/// A present field, even `null`, is `Some`.
fn some<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// `AssistantVoice` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantVoiceDto {
    pub id: String,
    pub name: String,
    pub language: String,
    pub model: ModelId,
    pub installed: bool,
    pub fast: bool,
    pub is_assistant_voice: bool,
}

// ---------------------------------------------------------------- rules

/// A voice is quick to speak with in a conversation when its model can stay
/// loaded next to the language model without swapping. Kokoro (`light`,
/// RTF about 0.3 on the CPU) is fast: its answers are spoken sentence by
/// sentence, like ZONOS3-Mini's.
pub fn voice_is_fast(model: ModelId, provider: ProviderKind) -> bool {
    !model.heavy() || provider != ProviderKind::Local
}

/// What [`resolve_voice`] reads of a voice: the engine's metadata, or the
/// settings document's view of it (`settings_doc::VoiceCtx`).
pub trait VoiceRef {
    fn voice_id(&self) -> &str;
    fn voice_model(&self) -> ModelId;
}

impl VoiceRef for VoiceMeta {
    fn voice_id(&self) -> &str {
        &self.id
    }
    fn voice_model(&self) -> ModelId {
        self.model
    }
}

/// The assistant's voice: the chosen one if it still exists, else the last
/// used voice of the first-voice model (`first_voice::policy`: ZONOS3-Mini,
/// or the model this machine's wizard installs by default), the newest such
/// voice, the last used voice, the newest voice. `voices` is newest first.
pub fn resolve_voice<'a, T: VoiceRef>(
    chosen: Option<&str>,
    last_used: Option<&str>,
    voices: &'a [T],
) -> Option<&'a T> {
    resolve_voice_with(
        cs_engine::first_voice::policy().model(),
        chosen,
        last_used,
        voices,
    )
}

/// [`resolve_voice`] with `first` as the first-voice model.
fn resolve_voice_with<'a, T: VoiceRef>(
    first: ModelId,
    chosen: Option<&str>,
    last_used: Option<&str>,
    voices: &'a [T],
) -> Option<&'a T> {
    let by_id = |id: Option<&str>| id.and_then(|id| voices.iter().find(|v| v.voice_id() == id));
    by_id(chosen)
        .or_else(|| by_id(last_used).filter(|v| v.voice_model() == first))
        .or_else(|| voices.iter().find(|v| v.voice_model() == first))
        .or_else(|| by_id(last_used))
        .or_else(|| voices.first())
}

/// The assistant language's code: one of `PromptLanguage::all()`
/// (`crates/agent/prompts/lang/`), English when unset or unknown. It also
/// gives the speech-to-text language of hands-free and dictation.
pub(crate) fn language_of(s: &Settings) -> String {
    PromptLanguage::from_code(s.assistant_language.as_deref().unwrap_or("en"))
        .code()
        .into()
}

/// The provider configuration turns use, from the settings.
pub fn provider_config(s: &Settings, kind: ProviderKind, local_model: &str) -> ProviderConfig {
    let e: &ProviderEntry = s.assistant_providers.get(kind);
    let model = match kind {
        ProviderKind::Local => local_model.to_string(),
        ProviderKind::Custom => e.model.clone().unwrap_or_default(),
        _ => e
            .model
            .clone()
            .or_else(|| catalog::default_model(kind).map(String::from))
            .unwrap_or_default(),
    };
    ProviderConfig {
        kind,
        model,
        effort: e.effort.clone(),
        api_key: e.api_key.clone(),
        base_url: (kind == ProviderKind::Custom)
            .then(|| e.base_url.clone())
            .flatten(),
        vision: kind == ProviderKind::Custom && e.vision.unwrap_or(false),
    }
}

/// The brain answering now (`describe_models`, and the prompt's line
/// saying which model the assistant is). No secret: provider, model id,
/// effort, where it runs, a CLI's version as last checked.
pub fn brain_info(app: &AppHandle, s: &Settings, local_model: &str) -> cs_server::BrainInfo {
    brain_info_for(app, s, local_model, s.assistant_provider)
}

pub(crate) fn brain_info_for(
    app: &AppHandle,
    s: &Settings,
    local_model: &str,
    kind: ProviderKind,
) -> cs_server::BrainInfo {
    let mut cfg = provider_config(s, kind, local_model);
    if kind == ProviderKind::CodexCli
        && cfg.model.is_empty()
        && let Some(id) = app
            .try_state::<CliBrains>()
            .and_then(|c| c.codex_default_model())
    {
        cfg.model = id;
    }
    let on_machine = !cs_agent::provider::config::leaves_machine(kind, cfg.base_url.as_deref());
    let runs_on = match kind {
        ProviderKind::Local => "this computer".to_string(),
        ProviderKind::Anthropic | ProviderKind::ClaudeCli => "Anthropic's servers".to_string(),
        ProviderKind::Openai | ProviderKind::CodexCli => "OpenAI's servers".to_string(),
        ProviderKind::Google | ProviderKind::AgyCli => "Google's servers".to_string(),
        ProviderKind::OpencodeCli => {
            "the servers of the provider connected in opencode".to_string()
        }
        ProviderKind::Custom if on_machine => "this computer (custom endpoint)".to_string(),
        ProviderKind::Custom => format!(
            "{}'s servers",
            cfg.base_url
                .as_deref()
                .and_then(cs_server::web_source::checked_url)
                .and_then(|u| u.host_str().map(String::from))
                .unwrap_or_else(|| "the custom endpoint".into())
        ),
    };
    let cli = cs_agent::cli::CliKind::from_provider(kind);
    let cli_version = cli.and_then(|_| {
        app.try_state::<crate::cli_brain::CliBrains>()
            .and_then(|c| c.cached_status(kind))
            .and_then(|st| st.version)
    });
    // Antigravity CLI and opencode run without their own tools, web search
    // included, and the app's web tools are not among those they are given.
    let web = s.assistant_web && !matches!(kind, ProviderKind::AgyCli | ProviderKind::OpencodeCli);
    let web_how = web.then(|| {
        match kind {
            ProviderKind::Anthropic => "Anthropic's web search and web fetch tools, on its servers",
            ProviderKind::Openai => "OpenAI's web search tool, on its servers",
            ProviderKind::ClaudeCli => "Claude Code's WebSearch and WebFetch",
            ProviderKind::CodexCli => "Codex's live web search",
            ProviderKind::Local
            | ProviderKind::Custom
            | ProviderKind::Google
            | ProviderKind::AgyCli
            | ProviderKind::OpencodeCli => {
                if s.assistant_web_search_url.is_some() {
                    "the app's web_search (the user's SearXNG) and web_fetch, from this computer"
                } else {
                    "the app's web_search (Wikipedia only) and web_fetch, from this computer"
                }
            }
        }
        .to_string()
    });
    let model_name = if kind == ProviderKind::Local {
        cs_engine::llm::llm_model(&cfg.model).map(|m| m.name.to_string())
    } else {
        app.try_state::<Assistant>()
            .and_then(|a| a.model_name(kind, &cfg.model))
    };
    let effort = cfg.effort.filter(|e| !e.is_empty() && e != "default");
    // No level chosen: the one the provider's list gives as the model's
    // default is the one in use.
    let effort = match app.try_state::<Assistant>() {
        Some(a) => a.effort_in_use(kind, &cfg.model, effort),
        None => effort,
    };
    cs_server::BrainInfo {
        provider: kind.as_str().into(),
        provider_name: kind.display_name().into(),
        model_name,
        model: cfg.model,
        effort,
        runs_on,
        uses_local_memory: kind == ProviderKind::Local,
        cli: cli.map(|c| c.name().to_string()),
        cli_version,
        web,
        web_how,
    }
}

/// How the brain of `kind` reaches the web, for its prompt paragraph.
fn web_access(s: &Settings, kind: ProviderKind) -> cs_agent::WebAccess {
    // Antigravity CLI and opencode: no web tool at all (see `brain_info_for`).
    if !s.assistant_web || matches!(kind, ProviderKind::AgyCli | ProviderKind::OpencodeCli) {
        return cs_agent::WebAccess::Off;
    }
    match kind {
        // Gemini: Google Search grounding together with function calling is
        // a Preview on generateContent; the app's own tools instead.
        ProviderKind::Local | ProviderKind::Custom | ProviderKind::Google => {
            cs_agent::WebAccess::AppTools {
                scope: if s.assistant_web_search_url.is_some() {
                    "the whole web, through the user's SearXNG instance".into()
                } else {
                    "Wikipedia only (no general web search is set up)".into()
                },
            }
        }
        _ => cs_agent::WebAccess::Own,
    }
}

// ---------------------------------------------------------------- speaker

/// The assistant's speech over the engine and the speakers. Its audio goes
/// to a cache folder, not to the user's generated list, and is deleted once
/// loaded for playback.
pub struct AppSpeaker {
    app: AppHandle,
    dir: PathBuf,
    next: AtomicU64,
    /// Sentences numbered below this are not played (see [`Self::hush`]).
    hushed_below: AtomicU64,
    /// The playback in progress and the token that ends its wait.
    current: Mutex<Option<(u64, CancellationToken)>>,
    /// The last sentences played, for the echo check (`echo_hold`).
    spoken: Arc<Mutex<VecDeque<Spoken>>>,
    /// The running turn's timeline: its first sentence and first sound.
    timeline: Mutex<Option<cs_agent::TurnTimeline>>,
}

/// One sentence played: its text, length, and when it reached the speaker
/// and ended.
#[derive(Debug, Clone)]
struct Spoken {
    id: u64,
    text: String,
    duration: f64,
    started: Option<Instant>,
    ended: Option<Instant>,
}

/// Marks a sentence ended when its playback's `play` ends.
struct SpokenEnd(Arc<Mutex<VecDeque<Spoken>>>, u64);

impl Drop for SpokenEnd {
    fn drop(&mut self) {
        AppSpeaker::mark_spoken(&self.0, self.1, |r| {
            r.ended.get_or_insert_with(Instant::now);
        });
    }
}

/// Sentences kept for the echo check.
const SPOKEN_KEPT: usize = 4;
/// A sentence that ended this recently may still be in the microphone
/// (the room's reverberation, the output's latency).
const SPOKEN_RECENT: std::time::Duration = std::time::Duration::from_millis(1500);

impl AppSpeaker {
    fn new(app: &AppHandle, dir: PathBuf) -> Self {
        // Left over by a crash: never needed again.
        let _ = std::fs::remove_dir_all(&dir);
        Self {
            app: app.clone(),
            dir,
            next: AtomicU64::new(0),
            hushed_below: AtomicU64::new(0),
            current: Mutex::new(None),
            spoken: Arc::default(),
            timeline: Mutex::new(None),
        }
    }

    /// What may be in the microphone at `at` (see `echo_hold::EchoContext`).
    fn echo_context(&self, at: Instant) -> crate::echo_hold::EchoContext {
        let spoken = self.spoken.lock().unwrap_or_else(|e| e.into_inner());
        let mut ctx = crate::echo_hold::EchoContext::default();
        let mut previous_end: Option<Instant> = None;
        for r in spoken.iter() {
            let Some(started) = r.started.filter(|s| *s <= at) else {
                previous_end = r.ended.or(previous_end);
                continue;
            };
            match r.ended {
                Some(e) if e <= at => {
                    if at.duration_since(e) < SPOKEN_RECENT {
                        ctx.spoken.push(r.text.clone());
                    }
                }
                _ => {
                    let played = at.duration_since(started).as_secs_f64();
                    ctx.spoken.push(cs_agent::echo_check::spoken_prefix(
                        &r.text, played, r.duration,
                    ));
                    ctx.playing_for = Some(played);
                    ctx.gap_before =
                        previous_end.map(|p| started.saturating_duration_since(p).as_secs_f64());
                }
            }
            previous_end = r.ended.or(previous_end);
        }
        ctx
    }

    fn mark_spoken(spoken: &Mutex<VecDeque<Spoken>>, id: u64, f: impl FnOnce(&mut Spoken)) {
        let mut s = spoken.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = s.iter_mut().rev().find(|r| r.id == id) {
            f(r);
        }
    }

    fn timeline(&self) -> Option<cs_agent::TurnTimeline> {
        self.timeline
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// The sentence number `synthesize` put in the file name.
    fn seq_of(wav: &Path) -> Option<u64> {
        wav.file_stem()?.to_str()?.rsplit('-').next()?.parse().ok()
    }

    /// The voice `synthesize` put in the file name (`speech-<pid>-<voice>-<n>`).
    fn voice_of(wav: &Path) -> String {
        let stem = wav.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        stem.splitn(3, '-')
            .nth(2)
            .and_then(|rest| rest.rsplit_once('-'))
            .map_or_else(String::new, |(voice, _)| voice.to_string())
    }

    /// One line per spoken sentence, so that a report ("the end is cut")
    /// can be read from the log: never the text, only its length.
    fn log_sentence(u: &Utterance, played_secs: f64, ended: &str) {
        log::info!(
            "assistant speech: voice {}, {} chars, {:.2} s of audio generated in {:.2} s, played {:.2} s, {ended}",
            Self::voice_of(&u.wav),
            u.text.chars().count(),
            u.duration_secs,
            u.generate_secs,
            played_secs,
        );
    }

    /// Silences what the assistant is saying now and every sentence already
    /// generated or being generated, without cancelling the turn: the user
    /// answered a `ui_ask` while its question was spoken. What the turn
    /// says after the answer is numbered higher and plays.
    pub async fn hush(&self) {
        self.hushed_below
            .store(self.next.load(Ordering::SeqCst), Ordering::SeqCst);
        cs_agent::Speaker::stop(self).await;
    }
}

#[async_trait]
impl cs_agent::Speaker for AppSpeaker {
    async fn synthesize(
        &self,
        voice_id: &str,
        text: &str,
    ) -> std::result::Result<Utterance, String> {
        if let Some(t) = self.timeline() {
            t.sentence(Instant::now());
        }
        let state = self.app.state::<AppState>();
        speech_step("sentence: settings");
        // The turn fixed its voice before the model ran. If the user asked,
        // in this very turn, to change the assistant's voice, the sentences
        // not yet generated must already use the new one: otherwise "c'est
        // fait" is said with the old voice and the change seems one turn late.
        let chosen = state.settings.lock().await.assistant_voice_id.clone();
        let current = match chosen {
            Some(id) if id != voice_id => match state.engine.voice(&id).await {
                Some(v) if state.engine.model_installed(v.model).await => Some(id),
                _ => None,
            },
            _ => None,
        };
        let voice_id = current.as_deref().unwrap_or(voice_id);
        // A turn's answer follows its language (`voice_language`); canned
        // phrases (no turn running) keep the main voice.
        let followed = if self.timeline().is_some() {
            Some(crate::voice_language::voice_for_sentence(&self.app, voice_id, text).await)
        } else {
            None
        };
        let voice_id = followed.as_deref().unwrap_or(voice_id);
        let n = self.next.fetch_add(1, Ordering::SeqCst);
        let wav = self
            .dir
            .join(format!("speech-{}-{voice_id}-{n}.wav", std::process::id()));
        let dir = self.dir.clone();
        blocking(move || std::fs::create_dir_all(&dir))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let started = Instant::now();
        let options = commands::speech_options();
        speech_step("sentence: generating");
        let info = state
            .engine
            .generate_speech(voice_id, text, &wav, options, &|_| {})
            .await
            .map_err(|e| e.to_string())?;
        state
            .speech_timings
            .generated(&wav, &info, "assistant_sentence");
        Ok(Utterance {
            wav,
            text: text.to_string(),
            duration_secs: info.duration_secs,
            generate_secs: started.elapsed().as_secs_f64(),
        })
    }

    async fn play(&self, u: &Utterance) -> std::result::Result<(), String> {
        let state = self.app.state::<AppState>();
        let wav = u.wav.clone();
        let measure_path = wav.clone();
        let timings = state.speech_timings.clone();
        let requested = Instant::now();
        let seq = Self::seq_of(&wav);
        let hushed = || seq.is_some_and(|n| n < self.hushed_below.load(Ordering::SeqCst));
        if hushed() {
            let _ = blocking(move || std::fs::remove_file(&wav)).await;
            Self::log_sentence(u, 0.0, "hushed before playing");
            return Ok(());
        }
        let turn_id = self.app.state::<Assistant>().current_turn_id();
        // The presence's track is computed here, before playing, from the
        // samples about to play.
        let (clip, track) = blocking(move || {
            let c = Clip::load_wav(&wav);
            let _ = std::fs::remove_file(&wav);
            c.map(|c| {
                let track = turn_id.and_then(|t| presence::prepare(&c, t));
                (c, track)
            })
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
        // A voice without a print yet (just chosen): its own sentences make
        // it, the first one at once (`voice_print::offer_speech`).
        crate::voice_print::offer_speech(&self.app, &Self::voice_of(&u.wav), &clip);
        // An answer held while the voice over it is checked: the next
        // sentence waits for the verdict (a stop cancels this wait). The
        // hold ends by itself within 8 s; bounded here too, never silent.
        speech_step("sentence: held for a voice over it");
        let held = Instant::now();
        let mut told = false;
        while self.app.state::<Assistant>().echo.holding() {
            if hushed() {
                Self::log_sentence(u, 0.0, "hushed before playing");
                return Ok(());
            }
            if !told && held.elapsed() > std::time::Duration::from_secs(15) {
                log::warn!("assistant: a sentence waits for a hold over the answer (15 s so far)");
                told = true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        // Re-check after WAV loading and echo hold: a hush() arriving while the
        // WAV was loaded or held had no `self.current` playback to stop yet.
        if hushed() {
            Self::log_sentence(u, 0.0, "hushed before playing");
            return Ok(());
        }
        speech_step("sentence: starting playback");
        let id = state.clips.begin_playback(Source::Assistant);
        {
            let mut s = self.spoken.lock().unwrap_or_else(|e| e.into_inner());
            if s.len() == SPOKEN_KEPT {
                s.pop_front();
            }
            s.push_back(Spoken {
                id,
                text: u.text.clone(),
                duration: u.duration_secs,
                started: None,
                ended: None,
            });
        }
        let spoken = self.spoken.clone();
        // Ended however `play` ends, dropped by a stop included.
        let _ended = SpokenEnd(self.spoken.clone(), id);
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let tx = Arc::new(Mutex::new(Some(tx)));
        let stop = CancellationToken::new();
        *self.current.lock().unwrap_or_else(|e| e.into_inner()) = Some((id, stop.clone()));
        if hushed() {
            state.clips.end_playback(id);
            self.current
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            Self::log_sentence(u, 0.0, "hushed before playing");
            return Ok(());
        }
        let store = state.clips.clone();
        let app = self.app.clone();
        let track = Arc::new(Mutex::new(track.map(|t| t.callbacks(&self.app))));
        // When the device started it and why it ended, for the log line.
        type Timing = (Option<Instant>, Option<cs_audio::PlaybackEnd>);
        let timing: Arc<Mutex<Timing>> = Arc::default();
        let asked = Instant::now();
        let t = timing.clone();
        let turn_timeline = self.timeline();
        let generate_secs = u.generate_secs;
        let played = on_device(&state, Direction::Output, move |audio, dev| {
            let (store, app, tx) = (store.clone(), app.clone(), tx.clone());
            let (t_start, t_end) = (t.clone(), t.clone());
            let timings = timings.clone();
            let measure_path = measure_path.clone();
            let spoken = spoken.clone();
            let turn_timeline = turn_timeline.clone();
            let (on_start, on_track_end) =
                match track.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    Some((s, e)) => (Some(s), Some(e)),
                    None => (None, None),
                };
            audio.play_tracked(
                dev,
                clip.clone(),
                move |at| {
                    Self::mark_spoken(&spoken, id, |r| r.started = Some(at));
                    timings.playing(&measure_path, requested, at);
                    if let Some(tl) = &turn_timeline {
                        tl.audio(at, generate_secs);
                    }
                    t_start.lock().unwrap_or_else(|e| e.into_inner()).0 = Some(at);
                    if let Some(f) = on_start {
                        f(at)
                    }
                },
                move |end| {
                    t_end.lock().unwrap_or_else(|e| e.into_inner()).1 = Some(end);
                    let kind = match (end, store.playing_id()) {
                        (cs_audio::PlaybackEnd::Finished, _) => crate::clips::EndKind::Finished,
                        (cs_audio::PlaybackEnd::Failed, _) => crate::clips::EndKind::Failed,
                        (cs_audio::PlaybackEnd::Stopped, Some(n)) if n != id => {
                            crate::clips::EndKind::Cut
                        }
                        (cs_audio::PlaybackEnd::Stopped, _) => crate::clips::EndKind::Stopped,
                    };
                    store.end_playback(id);
                    store.announce_end(id, kind);
                    emit(
                        &app,
                        commands::EV_PLAYBACK_ENDED,
                        commands::PlaybackEnded { id, end: kind },
                    );
                    if let Some(f) = on_track_end {
                        f(end)
                    }
                    if let Some(tx) = tx.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        let _ = tx.send(());
                    }
                },
            )
        })
        .await;
        if let Err(e) = played {
            state.clips.end_playback(id);
            self.current
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            Self::log_sentence(u, 0.0, "could not be played");
            return Err(e.to_string());
        }
        speech_step("sentence: playing");
        // The device reports the end. One line if it is late (the output
        // suspended while the Mac sleeps, for instance); the wait goes on.
        let late = std::time::Duration::from_secs_f64(u.duration_secs.max(0.0) + 10.0);
        let mut rx = rx;
        tokio::select! {
            _ = &mut rx => {}
            _ = stop.cancelled() => {}
            _ = tokio::time::sleep(late) => {
                log::warn!(
                    "assistant: a sentence's playback has not reported its end after {:.0} s (the output may be suspended); still waiting",
                    late.as_secs_f64()
                );
                tokio::select! {
                    _ = rx => {}
                    _ = stop.cancelled() => {}
                }
            }
        }
        speech_step("sentence: played");
        self.current
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let (started, end) = *timing.lock().unwrap_or_else(|e| e.into_inner());
        // From the first sample at the speaker (as the host reports it) to now.
        let played_secs = started
            .map_or_else(
                || asked.elapsed(),
                |at| Instant::now().saturating_duration_since(at),
            )
            .as_secs_f64()
            .min(u.duration_secs);
        let ended = match end {
            _ if hushed() => "hushed",
            Some(cs_audio::PlaybackEnd::Finished) => "ended naturally",
            Some(cs_audio::PlaybackEnd::Failed) => "output failed",
            // `stop`: the user's voice interrupted it, a stop, or the turn was cancelled.
            Some(cs_audio::PlaybackEnd::Stopped) | None => "interrupted",
        };
        Self::log_sentence(u, played_secs, ended);
        Ok(())
    }

    async fn stop(&self) {
        let current = self
            .current
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let Some((id, token)) = current else { return };
        token.cancel();
        let state = self.app.state::<AppState>();
        // Only our own sound: the user may have started another since.
        if state.clips.playing_id() == Some(id) {
            let audio = state.audio.clone();
            let _ = blocking(move || audio.stop_playback()).await;
        }
    }
}

// ---------------------------------------------------------------- state

struct Listening {
    /// Set by whoever takes the clip: the user's stop or the auto stop.
    taken: Arc<AtomicBool>,
}

struct Running {
    /// A brain switch waiting for this turn's end, with who asked for it.
    brain: Option<(cs_server::BrainChoice, cs_server::SwitchOrigin)>,
    turn_id: String,
    cancel: CancellationToken,
    listening: Option<Listening>,
}

/// Managed by Tauri next to [`AppState`].
pub struct Assistant {
    tools: Tools,
    speaker: Arc<AppSpeaker>,
    conversation: tokio::sync::Mutex<Conversation>,
    turns: Mutex<Vec<TurnDto>>,
    running: Mutex<Option<Running>>,
    status: Mutex<AssistantStatus>,
    models: Mutex<HashMap<ProviderKind, (Vec<ProviderModel>, u64)>>,
    /// Where the programs' lists are kept between runs
    /// (`crate::provider_models`), and the lists read from there that this
    /// session has not asked the program for yet.
    models_file: std::path::PathBuf,
    restored_models: Mutex<std::collections::HashSet<ProviderKind>>,
    quotas: Mutex<HashMap<ProviderKind, Option<u64>>>,
    next_turn: AtomicU64,
    /// Bumped by `newAssistantConversation`: a turn of an older epoch does
    /// not add itself to the new conversation.
    epoch: AtomicU64,
    /// The start of the voice turn being recorded, taken by whoever ends the
    /// recording (the user's stop, the time limit, a cancel).
    pending_voice: Mutex<Option<PendingVoice>>,
    /// Asleep or awake, and blocked by an error that would repeat: decided
    /// in code (cs-agent `voice_commands`), never by the model.
    gate: Mutex<Gate>,
    /// The turn the user's voice cut, until it ends (`TurnDto.interrupted`).
    interrupted: Mutex<Option<String>>,
    /// The hands-free request being said, in pieces (cs-agent
    /// `continuation`): each utterance, transcribed, held for more speech,
    /// sent, and continued while it has said nothing.
    pub(crate) requests: Arc<Requests<Piece>>,
    /// The turn holding the slot has said something aloud or called a tool
    /// (or the slot is a spoken notice): speech now interrupts it rather
    /// than continuing it.
    audible: AtomicBool,
    /// The detector hears voice now, confirmed or not (set by the listener).
    pub(crate) voice_heard: AtomicBool,
    /// A voice take is being recorded: no turn starts and nothing is said
    /// until it ends (nothing may play into the reference).
    taking: AtomicBool,
    /// The app-side web tools' calls of the last minute, across turns.
    web_minute: Arc<cs_agent::web::MinuteWindow>,
    /// An answer held on loudspeakers while the voice over it is checked
    /// (`echo_hold`).
    pub(crate) echo: crate::echo_hold::EchoGuard,
    /// Bounded journal of state changes since the last turn delivered to the
    /// assistant's model (`cs_server::state_snapshot`).
    state_changes: Mutex<cs_server::StateChangeJournal>,
    /// Changes drained for the turn currently in flight, restored if the turn
    /// is rolled back or fails before delivery.
    last_turn_changes: Mutex<Vec<cs_server::StateChange>>,
}

/// What a hands-free piece keeps besides its text: its transcription (the
/// model, the timings) and the detector's end-of-speech wait.
#[derive(Debug, Clone)]
pub(crate) struct Piece {
    transcription: Transcription,
    secs: f64,
    end_wait_secs: f32,
    /// When the speech ended (detection less the trailing silence waited).
    speech_end: Instant,
    /// When its transcription was ready.
    transcribed_at: Instant,
    /// The owner's voice gate ran and proved the owner at a full bar
    /// (`owner_gate::Judgement::proves_owner`); false with the gate off.
    owner_proven: bool,
}

type PendingVoice = Arc<Mutex<Option<TurnStart>>>;

/// Records a host-side state transition in the assistant's bounded journal,
/// to be delivered on the next model turn. No-op before `Assistant` is managed.
pub fn record_state_change(app: &AppHandle, mut change: cs_server::StateChange) {
    // An act in a web discussion gets its id and its discussion's handle
    // from the session's action history; the name never goes further.
    if change.event.is_action()
        && let Some(s) = app.try_state::<crate::state::AppState>()
    {
        change = s.action_history.record(change);
    }
    change.discussion_title = None;
    if let Some(a) = app.try_state::<Assistant>() {
        a.record_state_change(change);
    }
}

impl Assistant {
    pub fn new(app: &AppHandle, data_dir: &Path, queue: &Arc<cs_server::CloneQueue>) -> Self {
        let models_file = crate::provider_models::file(data_dir);
        let kept = crate::provider_models::load(&models_file);
        Self {
            restored_models: Mutex::new(kept.keys().copied().collect()),
            models_file,
            tools: crate::local_api::app_tools(app, queue, true),
            speaker: Arc::new(AppSpeaker::new(
                app,
                data_dir.join("cache").join("assistant"),
            )),
            conversation: tokio::sync::Mutex::new(Conversation::new()),
            turns: Mutex::new(Vec::new()),
            running: Mutex::new(None),
            status: Mutex::new(AssistantStatus {
                phase: Phase::Idle,
                tool: None,
                turn_id: None,
                since: now_ms(),
                blocked: None,
            }),
            models: Mutex::new(kept),
            quotas: Mutex::new(HashMap::new()),
            next_turn: AtomicU64::new(1),
            epoch: AtomicU64::new(0),
            pending_voice: Mutex::new(None),
            gate: Mutex::new(Gate::new()),
            interrupted: Mutex::new(None),
            requests: Arc::new(Requests::new()),
            audible: AtomicBool::new(true),
            voice_heard: AtomicBool::new(false),
            taking: AtomicBool::new(false),
            web_minute: Arc::new(cs_agent::web::MinuteWindow::default()),
            echo: crate::echo_hold::EchoGuard::new(),
            state_changes: Mutex::new(cs_server::StateChangeJournal::new()),
            last_turn_changes: Mutex::new(Vec::new()),
        }
    }

    /// Records a host-side state change for the next model turn.
    pub(crate) fn record_state_change(&self, change: cs_server::StateChange) {
        self.state_changes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(change);
    }

    /// Drains all pending state changes for the turn about to run, keeping a
    /// copy in case the turn is rolled back before delivery.
    pub(crate) fn drain_state_changes(&self) -> Vec<cs_server::StateChange> {
        let drained = self
            .state_changes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain();
        *self
            .last_turn_changes
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = drained.clone();
        drained
    }

    /// Restores the last turn's drained state changes after a rollback or
    /// pre-delivery abort.
    pub(crate) fn restore_last_turn_changes(&self) {
        let prev = std::mem::take(
            &mut *self
                .last_turn_changes
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        );
        if !prev.is_empty() {
            self.state_changes
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .restore(prev);
        }
    }

    /// Clears the pending change journal (new conversation).
    pub(crate) fn clear_state_changes(&self) {
        self.state_changes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.last_turn_changes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// What the speaker was saying at `at`, for the echo check.
    pub(crate) fn echo_context(&self, at: Instant) -> crate::echo_hold::EchoContext {
        self.speaker.echo_context(at)
    }

    /// What the user's speech would do to the turn in progress now
    /// (`pending`: an utterance is on its way to a turn).
    pub(crate) fn turn_state(&self, pending: bool) -> TurnState {
        if self.is_running() {
            if self.audible.load(Ordering::SeqCst) {
                TurnState::Audible
            } else {
                TurnState::Silent
            }
        } else if pending || self.requests.busy() {
            TurnState::Silent
        } else {
            TurnState::Idle
        }
    }

    /// The turn has now said or done something the user would talk over.
    pub(crate) fn mark_audible(&self) {
        self.audible.store(true, Ordering::SeqCst);
    }

    /// The hands-free detector hears voice now.
    pub(crate) fn hears_voice(&self) -> bool {
        self.voice_heard.load(Ordering::SeqCst)
    }

    pub(crate) fn set_voice_heard(&self, on: bool) {
        self.voice_heard.store(on, Ordering::SeqCst);
    }

    fn gate(&self) -> std::sync::MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Asleep: hands-free only listens for the wake command.
    pub(crate) fn is_asleep(&self) -> bool {
        self.gate().asleep()
    }

    /// The conversation as the next turn will find it; `None` while a turn
    /// holds it.
    pub(crate) fn conversation_now(&self) -> Option<Conversation> {
        self.conversation.try_lock().ok().map(|c| c.clone())
    }

    fn blocked_dto(&self) -> Option<BlockDto> {
        self.gate().blocked().map(|b| BlockDto {
            kind: b.kind.clone(),
            message: b.message.clone(),
            since: b.since.as_millis() as u64,
        })
    }

    /// Sends the status again after the blocked condition changed.
    fn refresh_status(&self, app: &AppHandle) {
        let blocked = self.blocked_dto();
        let s = {
            let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
            if st.blocked == blocked {
                return;
            }
            st.blocked = blocked;
            st.clone()
        };
        emit(app, EV_STATUS, s);
        crate::stage::refresh_presence(app);
    }

    /// The model lists fetched this session, for the settings document.
    pub(crate) fn cached_models(&self) -> crate::settings_doc::ProviderModels {
        self.models
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(k, (ms, _))| (*k, ms.clone()))
            .collect()
    }

    /// A program gave its list: kept for this session and written for the
    /// next ones.
    async fn remember_cli_models(&self, kind: ProviderKind, models: Vec<ProviderModel>, at: u64) {
        let text = {
            let mut lists = self.models.lock().unwrap_or_else(|e| e.into_inner());
            lists.insert(kind, (models, at));
            crate::provider_models::text(&lists)
        };
        self.restored_models
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&kind);
        let path = self.models_file.clone();
        // File I/O off the runtime's core threads. A list that cannot be
        // written is asked again in the next session.
        let written =
            tokio::task::spawn_blocking(move || crate::provider_models::save(&path, &text)).await;
        if !matches!(written, Ok(Ok(()))) {
            log::warn!("the programs' model lists could not be written");
        }
    }

    /// The key or URL of `kind` changed: its list is stale.
    pub(crate) fn forget_models(&self, kind: ProviderKind) {
        self.models
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&kind);
    }

    /// The turn holding the slot, if any.
    pub(crate) fn current_turn_id(&self) -> Option<String> {
        self.running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|r| r.turn_id.clone())
    }

    /// A turn holds the slot (any phase).
    pub(crate) fn is_running(&self) -> bool {
        self.running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    pub(crate) fn quota(&self, kind: ProviderKind) -> Option<Option<u64>> {
        let reset = self
            .quotas
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&kind)
            .copied()?;
        if reset.is_some_and(|t| t <= now_ms() / 1000) {
            None
        } else {
            Some(reset)
        }
    }

    pub(crate) fn pending_brain(&self) -> Option<cs_server::BrainChoice> {
        self.running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()?
            .brain
            .as_ref()
            .map(|(choice, _)| choice.clone())
    }

    pub(crate) fn switch_cancelled(&self) -> bool {
        self.running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_none_or(|r| r.cancel.is_cancelled())
    }

    /// Attach to the old turn, or reserve the idle slot for a stage click.
    pub(crate) fn reserve_switch(
        &self,
        choice: &cs_server::BrainChoice,
        origin: cs_server::SwitchOrigin,
    ) -> cs_server::ApiResult<bool> {
        loop {
            if let Some(turn) = self
                .running
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_mut()
            {
                if turn.brain.is_some() {
                    return Err(cs_server::ApiError::busy(
                        "A brain change is already pending.",
                    ));
                }
                turn.brain = Some((choice.clone(), origin));
                self.mark_audible();
                return Ok(false);
            }
            if origin == cs_server::SwitchOrigin::Tool {
                return Err(cs_server::ApiError::unavailable("The turn has ended."));
            }
            if self.begin(false).is_ok() {
                return Ok(true);
            }
        }
    }

    /// Frees the slot of a turn that is not one after all (a hands-free
    /// utterance rejected after its transcription): no turn is recorded or
    /// announced.
    pub(crate) async fn release(&self, app: &AppHandle) {
        loop {
            let (choice, origin) = {
                let mut slot = self.running.lock().unwrap_or_else(|e| e.into_inner());
                match slot.as_mut().and_then(|r| r.brain.take()) {
                    Some(c) => c,
                    None => {
                        slot.take();
                        break;
                    }
                }
            };
            // Boxed: a brain switch is rare and its future large, and every
            // turn path awaits `release` (often several times in one frame).
            if let Err(e) =
                Box::pin(crate::brains::AppBrains(app.clone()).commit(&choice, origin)).await
            {
                crate::stage::toast(app, cs_server::stage::Tone::Warning, &e.message);
                Box::pin(say(app, &e.message)).await;
            }
        }
        // A spoken notice cut by the user's voice (a workflow prompt): no
        // turn records it.
        self.interrupted
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        // An answer held for the owner's voice ends with its turn.
        crate::owner::clear_hold(app);
        crate::echo_hold::clear(app);
        self.set_status(app, Phase::Idle, None);
        crate::stage::slot_freed(app);
    }

    /// Phase, tool and blocked: what the stage's presence follows.
    pub(crate) fn presence_inputs(&self) -> (Phase, Option<String>, bool) {
        let s = self.status();
        (s.phase, s.tool, s.blocked.is_some())
    }

    fn status(&self) -> AssistantStatus {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn set_status(&self, app: &AppHandle, phase: Phase, tool: Option<String>) {
        let s = {
            let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
            let turn_id = self
                .running
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .map(|r| r.turn_id.clone());
            if st.phase == phase && st.tool == tool && st.turn_id == turn_id {
                return;
            }
            *st = AssistantStatus {
                phase,
                tool,
                turn_id,
                since: now_ms(),
                blocked: st.blocked.clone(),
            };
            st.clone()
        };
        emit(app, EV_STATUS, s);
        crate::stage::refresh_presence(app);
    }

    /// Reserves the single turn slot.
    fn begin(
        &self,
        listening: bool,
    ) -> Result<(String, CancellationToken, Option<Arc<AtomicBool>>)> {
        let mut r = self.running.lock().unwrap_or_else(|e| e.into_inner());
        if r.is_some() {
            return Err(Error::InvalidArgument(
                "the assistant is already busy with a turn".into(),
            ));
        }
        if self.taking.load(Ordering::SeqCst) {
            return Err(Error::InvalidArgument(
                "a voice take is being recorded; the assistant is silent until it ends".into(),
            ));
        }
        let turn_id = format!("t{}", self.next_turn.fetch_add(1, Ordering::Relaxed));
        let cancel = CancellationToken::new();
        // A spoken notice, a typed or pushed-to-talk turn: speech over it
        // interrupts. A hands-free request clears it until it speaks.
        self.audible.store(true, Ordering::SeqCst);
        let taken = listening.then(|| Arc::new(AtomicBool::new(false)));
        *r = Some(Running {
            brain: None,
            turn_id: turn_id.clone(),
            cancel: cancel.clone(),
            listening: taken.clone().map(|taken| Listening { taken }),
        });
        Ok((turn_id, cancel, taken))
    }

    async fn end(&self, app: &AppHandle, mut turn: TurnDto, epoch: u64) {
        let cut = self
            .interrupted
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        turn.interrupted = cut.as_deref() == Some(turn.turn_id.as_str());
        log_timing(
            app,
            &turn,
            if turn.interrupted {
                "interrupted"
            } else {
                outcome_label(turn.outcome)
            },
        );
        if self.epoch.load(Ordering::SeqCst) == epoch {
            self.turns
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(turn.clone());
        }
        if let Some(e) = turn
            .error
            .as_ref()
            .filter(|_| turn.outcome == Outcome::Error)
        {
            turn_error_toast(app, &e.kind, &e.message).await;
        }
        emit(app, EV_TURN, turn);
        self.release(app).await;
    }

    /// `model` as `kind` listed it this session, when it did.
    fn cached_model(&self, kind: ProviderKind, model: &str) -> Option<ProviderModel> {
        self.models
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&kind)
            .and_then(|(ms, _)| ms.iter().find(|m| m.is(model)))
            .cloned()
    }

    /// The level `model` of `kind` runs at: the one chosen, else the
    /// default its provider's list gives for it (none: the provider's
    /// code decides).
    pub(crate) fn effort_in_use(
        &self,
        kind: ProviderKind,
        model: &str,
        chosen: Option<String>,
    ) -> Option<String> {
        chosen.filter(|e| !e.is_empty()).or_else(|| {
            self.cached_model(kind, model)
                .and_then(|m| m.default_effort)
        })
    }

    /// What `kind` listed this session, else what the app offers for it.
    pub(crate) fn listed_models(&self, kind: ProviderKind) -> Vec<ProviderModel> {
        self.models
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&kind)
            .map(|(ms, _)| ms.clone())
            .filter(|ms| !ms.is_empty())
            .unwrap_or_else(|| catalog::suggested_model_list(kind))
    }

    /// The name and version of `kind`'s model `id`, when known
    /// (`catalog::model_name`, over what the provider listed).
    pub(crate) fn model_name(&self, kind: ProviderKind, id: &str) -> Option<String> {
        catalog::model_name(kind, id, &self.listed_models(kind))
    }

    fn providers_dto(&self, s: &Settings, local_model: &str, cli: &CliBrains) -> ProvidersDto {
        let providers = ProviderKind::ALL
            .iter()
            .map(|&kind| {
                let cfg = provider_config(s, kind, local_model);
                let e = s.assistant_providers.get(kind);
                let listed = self.cached_model(kind, &cfg.model);
                ProviderSettingsDto {
                    kind,
                    effort: cfg.effort.clone(),
                    effort_options: catalog::effort_options_of(kind, &cfg.model, listed.as_ref()),
                    base_url: cfg.base_url.clone(),
                    api_key_set: e.api_key.as_deref().is_some_and(|k| !k.is_empty()),
                    api_key_hint: e.api_key.as_deref().filter(|k| !k.is_empty()).map(mask_key),
                    model_name: self.model_name(kind, &cfg.model),
                    privacy: privacy_notice(kind, cfg.base_url.as_deref()),
                    suggested_models: catalog::suggested_model_list(kind),
                    cli: cli.cached_status(kind),
                    cli_path: e.cli_path.clone().filter(|_| kind.is_cli()),
                    model: cfg.model,
                }
            })
            .collect();
        ProvidersDto {
            active: s.assistant_provider,
            providers,
        }
    }
}

/// Wires the engine's memory events to the UI (and to the status while a
/// turn runs). Call once at startup.
pub fn install_memory_listener(app: &AppHandle) {
    let handle = app.clone();
    let state = app.state::<AppState>();
    state
        .engine
        .set_residency_listener(Arc::new(move |ev: ResidencyEvent| {
            if let Some(a) = handle.try_state::<Assistant>() {
                let busy = a
                    .running
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .is_some();
                if busy {
                    match &ev {
                        ResidencyEvent::LlmLoading { .. } => {
                            a.set_status(&handle, Phase::LoadingModel, None)
                        }
                        ResidencyEvent::LlmReady { .. } | ResidencyEvent::LlmLoadFailed { .. }
                            if a.status().phase == Phase::LoadingModel =>
                        {
                            a.set_status(&handle, Phase::Thinking, None)
                        }
                        _ => {}
                    }
                }
            }
            emit(&handle, EV_MEMORY, ev);
        }));
}

// ---------------------------------------------------------------- turns

#[derive(Clone)]
struct TurnStart {
    turn_id: String,
    cancel: CancellationToken,
    source: TurnSource,
    started: Instant,
    started_at: u64,
    epoch: u64,
    /// Hands-free: the trailing silence waited for before the turn began.
    end_of_speech_secs: Option<f64>,
    /// Where the turn's seconds go (`turn timing` log line).
    timeline: cs_agent::TurnTimeline,
}

/// A turn that ended before reaching the model.
fn early_turn(
    t: &TurnStart,
    user_text: String,
    outcome: Outcome,
    error: Option<TurnErrorDto>,
    transcription: Option<Transcription>,
    transcribe_secs: Option<f64>,
    provider: ProviderKind,
) -> TurnDto {
    let total = t.started.elapsed().as_secs_f64();
    TurnDto {
        turn_id: t.turn_id.clone(),
        source: t.source,
        user_text,
        answer: String::new(),
        outcome,
        error,
        tool_calls: vec![],
        spoke_with_tool: false,
        spoken_with: None,
        provider,
        model: String::new(),
        usage: None,
        timings: TimingsDto {
            transcribe_secs,
            end_of_speech_secs: t.end_of_speech_secs,
            first_token_secs: None,
            text_secs: total,
            total_secs: total,
            model_load_secs: 0.0,
            steps: 0,
            speech: None,
            timeline: None,
        },
        dropped_turns: 0,
        transcription,
        started_at: t.started_at,
        interrupted: false,
        sources: Vec::new(),
    }
}

/// What a paste turn gives the brain: `user_text` is then only what the
/// conversation view shows ("(Collé) Lien · 45 caractères").
struct PasteInput {
    text: String,
    images: Vec<cs_agent::message::ImagePart>,
}

/// A turn for a paste on the stage (`paste.rs`): the content (as data) and
/// its images go to the brain; no spoken command is looked for in it.
pub(crate) async fn paste_turn(
    app: &AppHandle,
    shown: String,
    text: String,
    images: Vec<cs_agent::message::ImagePart>,
) -> Result<()> {
    let assistant = app.state::<Assistant>();
    let (turn_id, cancel, _) = assistant.begin(false)?;
    let t = start_info(&assistant, turn_id, cancel, TurnSource::Text);
    assistant.set_status(app, Phase::Thinking, None);
    let turn = run_agent_with(
        app,
        &t,
        shown,
        Some(PasteInput { text, images }),
        None,
        None,
    )
    .await;
    after_turn(app, &turn).await;
    assistant.end(app, turn, t.epoch).await;
    Ok(())
}

/// A request that waited for the page (signing in, a dialog) resumes: a
/// turn the host starts with its own line (`cs_server::resume`), through
/// the normal turn machinery. Not while asleep, blocked or paused by the
/// user; and it gives way to a turn already running (the user spoke).
pub(crate) async fn continuation_turn(app: &AppHandle, line: String) -> Result<()> {
    let assistant = app.state::<Assistant>();
    {
        let g = assistant.gate();
        if g.asleep() || g.blocked().is_some() {
            return Err(Error::InvalidArgument("asleep or blocked".into()));
        }
    }
    if app
        .try_state::<crate::handsfree::HandsFree>()
        .is_some_and(|h| h.status().user_paused)
    {
        return Err(Error::InvalidArgument("paused by the user".into()));
    }
    let (turn_id, cancel, _) = assistant.begin(false)?;
    crate::page::mark_continuation(app);
    let t = start_info(&assistant, turn_id, cancel, TurnSource::Text);
    assistant.set_status(app, Phase::Thinking, None);
    let turn = run_agent(app, &t, line, None, None).await;
    after_turn(app, &turn).await;
    assistant.end(app, turn, t.epoch).await;
    Ok(())
}

/// "Read it aloud" on a pasted text: said sentence by sentence with the
/// assistant's voice, in code, holding the turn slot (a press stops it).
pub(crate) async fn read_aloud(app: &AppHandle, text: &str) {
    let assistant = app.state::<Assistant>();
    let Ok((_, cancel, _)) = assistant.begin(false) else {
        return log::info!("assistant: busy; a pasted text is not read now");
    };
    let mut split = cs_agent::speech::SentenceSplitter::new();
    let mut sentences = split.push(text);
    sentences.extend(split.finish());
    for s in sentences {
        if cancel.is_cancelled() {
            break;
        }
        say(app, &s).await;
    }
    assistant.release(app).await;
}

/// Runs the language model part of a turn and returns it (not yet ended).
async fn run_agent(
    app: &AppHandle,
    t: &TurnStart,
    user_text: String,
    transcription: Option<Transcription>,
    transcribe_secs: Option<f64>,
) -> TurnDto {
    run_agent_with(app, t, user_text, None, transcription, transcribe_secs).await
}

async fn run_agent_with(
    app: &AppHandle,
    t: &TurnStart,
    user_text: String,
    paste: Option<PasteInput>,
    transcription: Option<Transcription>,
    transcribe_secs: Option<f64>,
) -> TurnDto {
    t.timeline.sent(Instant::now());
    // Boxed: the turn's future is large (every step a turn may take), and
    // every caller would otherwise hold it inline; in a debug build the
    // frames that move it around overflowed a tokio worker's stack
    // (2026-11-25). `turn_futures_stay_small` bounds what remains inline.
    let mut turn = cs_agent::timing::scope(
        t.timeline.clone(),
        Box::pin(run_agent_timed(
            app,
            t,
            user_text,
            paste,
            transcription,
            transcribe_secs,
        )),
    )
    .await;
    *app.state::<Assistant>()
        .speaker
        .timeline
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = None;
    t.timeline.end(Instant::now());
    turn.timings.timeline = Some(t.timeline.summary());
    turn
}

/// The `turn timing` line and the bounded in-memory ring: names, durations
/// and counts only (never text said or heard, voice names, or tool arguments).
fn log_timing(app: &AppHandle, turn: &TurnDto, outcome: &str) {
    if let Some(s) = &turn.timings.timeline {
        log::info!("{} {}", turn.turn_id, s.format_line(outcome));
        if let Some(state) = app.try_state::<AppState>() {
            state.turn_history.record(cs_server::TurnTimingOut {
                outcome: outcome.to_string(),
                brain_provider: s.brain_provider.clone(),
                brain_model: s.brain_model.clone(),
                brain_effort: s.brain_effort.clone(),
                voice_model: s.voice_model.clone(),
                stt_secs: s.stt_secs,
                sent_secs: s.sent_secs,
                spawn_secs: s.cli.then_some(s.request_secs).flatten(),
                request_secs: (!s.cli).then_some(s.request_secs).flatten(),
                first_token_secs: s.first_token_secs,
                first_sentence_secs: s.first_sentence_secs,
                first_audio_secs: s.first_audio_secs,
                tts_secs: s.first_tts_secs,
                end_secs: s.end_secs,
                requests: s.requests,
                tools: s
                    .tools
                    .iter()
                    .map(|t| cs_server::TurnToolOut {
                        name: t.name.clone(),
                        at_secs: t.at_secs,
                        secs: t.secs,
                    })
                    .collect(),
            });
        }
    }
}

fn outcome_label(o: Outcome) -> &'static str {
    match o {
        Outcome::Complete => "complete",
        Outcome::Cancelled => "cancelled",
        Outcome::Error => "error",
        Outcome::StepLimit => "step-limit",
        Outcome::Malformed => "malformed",
        Outcome::Refused => "refused",
        Outcome::Ignored => "ignored",
    }
}

/// The voices for a turn's prompt, and the assistant's voice if its model
/// is installed (the turn and the prompt cache's warm-up alike).
pub(crate) async fn turn_voices(
    app: &AppHandle,
    settings: &Settings,
    kind: ProviderKind,
) -> (Vec<VoiceBrief>, Option<VoiceMeta>) {
    let state = app.state::<AppState>();
    let voices = state.engine.list_voices().await;
    let models = state.engine.list_models().await;
    let installed = |m: ModelId| models.iter().any(|i| i.id == m && i.installed);
    let briefs = voices
        .iter()
        .map(|v| VoiceBrief {
            id: v.id.clone(),
            name: v.name.clone(),
            language: v.language.clone(),
            model: v.model.display_name().to_string(),
            fast: voice_is_fast(v.model, kind),
            available: installed(v.model),
        })
        .collect();
    let voice = resolve_voice(
        settings.assistant_voice_id.as_deref(),
        settings.last_voice_id.as_deref(),
        &voices,
    )
    .filter(|v| installed(v.model))
    .cloned();
    (briefs, voice)
}

/// A turn's system prompt, with what decides its paragraphs.
pub(crate) struct TurnPrompt {
    pub lang: PromptLanguage,
    pub web: cs_agent::WebAccess,
    pub system: String,
}

/// The system prompt of a turn. Built here for the turn and for the prompt
/// cache's warm-up (`llm_warm.rs`), so the local model reuses what the
/// warm-up read: what changes between requests comes last (the page shown,
/// the guides chosen by the words, the workflow's context). `speech_voice`:
/// the voice the answer is read with; `user_text`: picks the guides;
/// `real_turn`: the enrolment is offered once (the warm-up only looks).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn turn_prompt(
    app: &AppHandle,
    settings: &Settings,
    kind: ProviderKind,
    cfg: &ProviderConfig,
    model_name: &str,
    briefs: &[VoiceBrief],
    speech_voice: Option<&str>,
    user_text: &str,
    real_turn: bool,
) -> TurnPrompt {
    let local_model = app.state::<AppState>().engine.active_llm_model().id;
    let lang = PromptLanguage::from_code(&language_of(settings));
    let mut system =
        cs_agent::system_prompt_named(lang, &settings.assistant_name, briefs, speech_voice);
    let stage_extra = crate::stage::prompt_extra(app, lang).await;
    let stage_on = !stage_extra.is_empty();
    system.push_str(&stage_extra);
    // The rules are English for every language, this line too.
    system.push('\n');
    system.push_str(&cs_agent::lang::line("developer.line", &[]));
    system
        .push_str(&crate::developer::editing_capability(app, kind, PromptLanguage::English).await);
    let brain = brain_info(app, settings, local_model);
    system.push_str(&cs_agent::brain_prompt(
        lang,
        &cs_agent::BrainBrief {
            provider_name: brain.provider_name.clone(),
            model_name: if model_name == brain.model {
                brain.model_name.clone()
            } else if kind == ProviderKind::Local {
                cs_engine::llm::llm_model(model_name).map(|m| m.name.to_string())
            } else {
                app.state::<Assistant>().model_name(kind, model_name)
            },
            model: model_name.to_string(),
            effort: brain.effort.clone(),
            local: brain.uses_local_memory
                || !cs_agent::provider::config::leaves_machine(kind, cfg.base_url.as_deref()),
            vendor: match kind {
                ProviderKind::Anthropic | ProviderKind::ClaudeCli => "Anthropic".into(),
                ProviderKind::Openai | ProviderKind::CodexCli => "OpenAI".into(),
                _ => brain.runs_on.trim_end_matches("'s servers").to_string(),
            },
        },
    ));
    // The owner's first name (data) and whether the voice filter runs.
    system.push_str(&crate::owner::prompt(app, lang, real_turn).await);
    let web = web_access(settings, kind);
    system.push_str(&cs_agent::web_prompt(lang, &web, stage_on));
    // `open_page` / `close_page` and the page shown now (its title is the
    // site's: data, cleaned).
    if crate::page::offered(app) {
        let page = crate::page::context(app);
        system.push_str(&cs_agent::page_prompt(lang, page.as_ref()));
        // Task guides (built-in and the user's folder): only those for the
        // page shown or the words of this request.
        let host = page
            .as_ref()
            .and_then(|p| tauri::Url::parse(&p.url).ok())
            .and_then(|u| u.host_str().map(str::to_string));
        system.push_str(&crate::guides::prompt_for(host.as_deref(), user_text));
    }
    // Last (moved from the stage paragraph on 2026-11-27): it changes while
    // a workflow runs, and the local model reads again whatever follows a
    // change.
    system.push_str(&crate::stage::workflow_prompt(app).await);
    TurnPrompt { lang, web, system }
}

/// A turn's tools: the studio's, and the app's web tools when the brain
/// uses them (a fresh box per call: its per-turn limits start at zero).
pub(crate) fn turn_tools(
    assistant: &Assistant,
    settings: &Settings,
    web: &cs_agent::WebAccess,
) -> ToolRegistry {
    let mut tools = ToolRegistry::studio(assistant.tools.clone());
    if matches!(web, cs_agent::WebAccess::AppTools { .. }) {
        tools = tools.with(Arc::new(cs_agent::web::WebToolBox::standard(
            settings.assistant_web_search_url.as_deref(),
            &language_of(settings),
            assistant.web_minute.clone(),
        )));
    }
    tools
}

async fn run_agent_timed(
    app: &AppHandle,
    t: &TurnStart,
    user_text: String,
    paste: Option<PasteInput>,
    transcription: Option<Transcription>,
    transcribe_secs: Option<f64>,
) -> TurnDto {
    let state = app.state::<AppState>();
    let assistant = app.state::<Assistant>();
    let settings = state.settings.lock().await.clone();
    let kind = settings.assistant_provider;
    t.timeline
        .set_brain(kind.as_str().to_string(), kind.is_cli());
    let local_model = state.engine.active_llm_model().id;
    let mut cfg = provider_config(&settings, kind, local_model);
    cfg.effort = assistant.effort_in_use(kind, &cfg.model, cfg.effort.take());
    emit(
        app,
        EV_EVENT,
        EventDto::UserText {
            turn_id: t.turn_id.clone(),
            text: user_text.clone(),
            source: t.source,
        },
    );
    crate::stage::caption(app, cs_server::stage::Role::User, &user_text, true);
    let name = NameMatcher::new(&settings.assistant_name, &settings.assistant_name_spellings)
        .in_language(PromptLanguage::from_code(&language_of(&settings)));
    // A paste is content, not a command: nothing is matched in it.
    let answer = if paste.is_some() {
        None
    } else if let Some(answer) = crate::volume::spoken(app, &user_text, &name, &settings).await {
        Some(answer)
    } else if let Some(answer) =
        crate::audio_devices::spoken(app, &user_text, &name, &settings).await
    {
        Some(answer)
    } else if let Some(answer) = crate::editing::spoken(app, &user_text, &name).await {
        Some(answer)
    } else if let Some(cmd) = voice_commands::active_voice_command(&user_text, &name) {
        Some(
            crate::active_voice::apply_command(
                app,
                cmd,
                PromptLanguage::from_code(&language_of(&settings)),
            )
            .await,
        )
    } else if voice_commands::window_command(&user_text, &name)
        == Some(voice_commands::WindowCommand::ShowVoices)
    {
        Box::pin(crate::stage::window_command(
            app,
            voice_commands::WindowCommand::ShowVoices,
        ))
        .await;
        Some(String::new())
    } else if let Some(cmd) = voice_commands::voice_message_command(&user_text, &name) {
        match crate::voice_message::start_spoken(app, &user_text, &cmd).await {
            Ok(true) => Some(String::new()),
            Ok(false) => None,
            Err(e) => Some(e),
        }
    } else if voice_commands::asks_a_brain(&user_text, &name) {
        // Before `host_command`: "ask ChatGPT …" names a brain without
        // switching to it.
        crate::ask_brain::start_spoken(app, &user_text).await
    } else if let Some(cmd) = voice_commands::host_command(&user_text, &name) {
        crate::brains::command(app, cmd).await
    } else if let Some(h) = app.try_state::<crate::stage::StageHost>() {
        match h
            .workflows
            .spoken_for(Some("choose_brain"), &user_text)
            .await
        {
            Some(out) => Some(out.say.unwrap_or_default()),
            None => h.workflows.setup_prompt().await,
        }
    } else {
        None
    };
    if let Some(answer) = answer {
        if !answer.is_empty() {
            say(app, &answer).await;
        }
        let mut turn = early_turn(
            t,
            user_text,
            Outcome::Complete,
            None,
            transcription,
            transcribe_secs,
            kind,
        );
        turn.answer = answer;
        return turn;
    }
    let local: Arc<dyn cs_agent::provider::local::LocalLlm> = Arc::new(EngineLlm {
        engine: state.engine.clone(),
    });
    // The names the app holds now, so that none reaches the model under
    // its own name (unless the user allows it for the local model).
    crate::privacy::learn_names(app).await;
    // A CLI provider is a delegated agent, run below (`cli_brain`).
    let provider = match (!kind.is_cli())
        .then(|| {
            cs_agent::build_provider(&cfg, Some(local)).map(|p| crate::privacy::provider(app, p))
        })
        .transpose()
    {
        Ok(p) => p,
        Err(e) => {
            return early_turn(
                t,
                user_text,
                Outcome::Error,
                Some(TurnErrorDto {
                    kind: e.kind().into(),
                    message: e.to_string(),
                    memory: None,
                }),
                transcription,
                transcribe_secs,
                kind,
            );
        }
    };
    let model_name = provider
        .as_ref()
        .map(|p| p.model().to_string())
        .unwrap_or_else(|| cfg.model.clone());

    // The voices, freshly listed: for the prompt and the speech.
    let (briefs, voice) = turn_voices(app, &settings, kind).await;
    let voice = voice.as_ref();
    t.timeline.set_voice_model(
        voice
            .filter(|_| settings.assistant_speak)
            .map(|v| v.model.as_str().to_string()),
    );
    let speech = voice
        .filter(|_| settings.assistant_speak)
        .map(|v| SpeechPlan {
            speaker: assistant.speaker.clone(),
            voice_id: v.id.clone(),
            stream_sentences: voice_is_fast(v.model, kind),
            display_mutes: crate::stage::display_seen(app),
        });
    // Start loading the voice while the brain prepares its first words.
    // A local LLM and OmniVoice share the same memory slot.
    if speech.is_some()
        && let Some(model) = voice.map(|v| v.model)
        // A light voice: next to any brain.
        && (!model.heavy()
            // A heavy voice next to a hosted or CLI brain (the local
            // model would be unloaded by it).
            || (model.heavy() && kind != ProviderKind::Local))
        && state.engine.active_model().await != Some(model)
    {
        let engine = state.engine.clone();
        let cancel = t.cancel.clone();
        tauri::async_runtime::spawn(async move {
            if !cancel.is_cancelled()
                && let Err(e) = engine.preload_tts(model, &|_| {}).await
            {
                log::warn!("assistant: could not preload {}: {e}", model.as_str());
            }
        });
    }
    let prompt = turn_prompt(
        app,
        &settings,
        kind,
        &cfg,
        &model_name,
        &briefs,
        speech.as_ref().map(|s| s.voice_id.as_str()),
        &user_text,
        true,
    )
    .await;
    let (lang, web, system) = (prompt.lang, prompt.web, prompt.system);
    {
        let brain = brain_info(app, &settings, local_model);
        t.timeline.set_brain_parts(
            kind.as_str(),
            &model_name,
            brain.effort.as_deref(),
            kind.is_cli(),
        );
    }
    let spoken_with = speech.as_ref().map(|s| s.voice_id.clone());

    let app2 = app.clone();
    let turn_id = t.turn_id.clone();
    let said = Mutex::new(String::new());
    let timeline = t.timeline.clone();
    let sink: cs_agent::EventSink = Arc::new(move |ev: AgentEvent| {
        match &ev {
            AgentEvent::Delta { .. } => timeline.first_token(Instant::now()),
            AgentEvent::ToolStarted { call_id, name, .. } => {
                timeline.tool_started(call_id, name, Instant::now())
            }
            AgentEvent::ToolFinished { call_id, .. } => {
                timeline.tool_finished(call_id, Instant::now())
            }
            _ => {}
        }
        if let AgentEvent::Delta { text } = &ev {
            let mut s = said.lock().unwrap_or_else(|e| e.into_inner());
            s.push_str(text);
            crate::stage::caption(&app2, cs_server::stage::Role::Assistant, &s, false);
        }
        let a = app2.state::<Assistant>();
        if matches!(
            ev,
            AgentEvent::Speaking { on: true } | AgentEvent::ToolStarted { .. }
        ) {
            a.mark_audible();
        }
        let id = turn_id.clone();
        let dto = match ev {
            AgentEvent::Status { state, tool } => {
                let phase = match state {
                    AgentState::Thinking => Phase::Thinking,
                    AgentState::CallingTool => Phase::CallingTool,
                    AgentState::Speaking => Phase::Speaking,
                };
                // Loading the local model shows until it is ready.
                if !(phase == Phase::Thinking && a.status().phase == Phase::LoadingModel) {
                    a.set_status(&app2, phase, tool);
                }
                return;
            }
            AgentEvent::Delta { text } => EventDto::Delta { turn_id: id, text },
            AgentEvent::ToolStarted {
                call_id,
                name,
                summary,
            } => EventDto::ToolStarted {
                turn_id: id,
                call_id,
                name,
                summary,
            },
            AgentEvent::ToolFinished {
                call_id,
                name,
                ok,
                result,
            } => EventDto::ToolFinished {
                turn_id: id,
                call_id,
                name,
                ok,
                result,
            },
            AgentEvent::Provider(n) => EventDto::Notice {
                turn_id: id,
                notice: n,
            },
            AgentEvent::Speaking { on } => EventDto::Speaking { turn_id: id, on },
        };
        emit(&app2, EV_EVENT, dto);
    });
    let mut conv = assistant.conversation.lock().await;
    let (model_text, images) = match paste {
        Some(p) => (cs_agent::strip_app_state_tags(&p.text), p.images),
        None => (cs_agent::strip_app_state_tags(&user_text), Vec::new()),
    };
    let app_state = {
        let state_changes = assistant.drain_state_changes();
        // Boxed so `live_state` stays off `run_agent_timed`'s stack frame
        // (`turn_futures_stay_small`), and `live` drops before the turn awaits.
        let live = Box::pin(crate::stage::live_state(app, state_changes)).await;
        Some(cs_agent::TurnAppState::from_snapshot(&live.snapshot))
    };
    let input = TurnInput {
        user_text: model_text,
        system_prompt: system,
        language: lang,
        speech,
        web: web == cs_agent::WebAccess::Own,
        images,
        app_state,
    };
    // This request of the user may open one page, no more.
    crate::page::begin_turn(app, &t.turn_id);
    // ...and propose a few catalogue entries, no more.
    crate::model_entries::begin_turn(app, &t.turn_id);
    let continuation = crate::page::note_request(app, &t.turn_id, &user_text);
    // ...and move a running workflow once, with what was said.
    if let Some(h) = app.try_state::<crate::stage::StageHost>() {
        // A continuation's line is the host's (with the page's data): not
        // the user's words, so it feeds neither the clone intent nor the
        // words a value must come from.
        if continuation {
            h.workflows.begin_turn();
        } else {
            h.workflows.begin_turn_heard(&user_text);
        }
    }
    *assistant
        .speaker
        .timeline
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(t.timeline.clone());
    if let Some(vl) = app.try_state::<crate::voice_language::VoiceLanguage>() {
        vl.begin();
    }
    let report = match provider {
        Some(provider) => {
            let tools = turn_tools(&assistant, &settings, &web);
            // Boxed like the CLI turn below: the provider's own future stays
            // on the heap.
            Box::pin(Agent::new(provider, tools).run_turn(&mut conv, input, sink, &t.cancel)).await
        }
        None => {
            let cli = app.state::<CliBrains>();
            let path = settings.assistant_providers.get(kind).cli_path.clone();
            match Box::pin(cli.run_turn(&cfg, path.as_deref(), &mut conv, input, sink, &t.cancel))
                .await
            {
                Ok(r) => r,
                Err(cs_agent::provider::ProviderError::Cancelled) => {
                    assistant.restore_last_turn_changes();
                    drop(conv);
                    crate::page::end_turn(app);
                    crate::model_entries::end_turn(app);
                    return early_turn(
                        t,
                        user_text,
                        Outcome::Cancelled,
                        None,
                        transcription,
                        transcribe_secs,
                        kind,
                    );
                }
                Err(e) => {
                    assistant.restore_last_turn_changes();
                    drop(conv);
                    crate::page::end_turn(app);
                    crate::model_entries::end_turn(app);
                    return early_turn(
                        t,
                        user_text,
                        Outcome::Error,
                        Some(TurnErrorDto {
                            kind: e.kind().into(),
                            message: e.to_string(),
                            memory: None,
                        }),
                        transcription,
                        transcribe_secs,
                        kind,
                    );
                }
            }
        }
    };
    drop(conv);
    crate::page::end_turn(app);
    crate::model_entries::end_turn(app);
    crate::stage::caption(app, cs_server::stage::Role::Assistant, &report.answer, true);
    crate::stage::remember_sources(app, &t.turn_id, &report.sources);
    log::info!(
        "assistant turn {}: {:?}, {} step(s), {} tool call(s), {:.1} s",
        t.turn_id,
        report.outcome,
        report.timings.steps,
        report.tool_calls.len(),
        report.timings.total_secs
    );
    // Provider messages never contain the API key (it travels in a header).
    if let Some(e) = &report.error {
        log::warn!("assistant turn {} failed: {e:?}", t.turn_id);
    }
    let spoken = report
        .timings
        .speech
        .as_ref()
        .is_some_and(|s| s.sentences > 0);
    TurnDto {
        turn_id: t.turn_id.clone(),
        source: t.source,
        user_text,
        answer: report.answer,
        outcome: report.outcome.into(),
        error: report.error.map(|e| TurnErrorDto {
            kind: e.kind,
            message: e.message,
            memory: e.memory,
        }),
        tool_calls: report
            .tool_calls
            .into_iter()
            .map(|c| ToolCallDto {
                call_id: c.call_id,
                name: c.name,
                summary: c.summary,
                ok: Some(c.ok),
                result: Some(c.result),
            })
            .collect(),
        spoke_with_tool: report.spoke_with_tool,
        spoken_with: spoken.then_some(spoken_with).flatten(),
        provider: kind,
        model: model_name,
        usage: report.usage,
        timings: TimingsDto {
            transcribe_secs,
            end_of_speech_secs: t.end_of_speech_secs,
            first_token_secs: report.timings.first_token_secs,
            text_secs: report.timings.text_secs + transcribe_secs.unwrap_or(0.0),
            total_secs: t.started.elapsed().as_secs_f64(),
            model_load_secs: report.timings.model_load_secs,
            steps: report.timings.steps,
            speech: report.timings.speech,
            timeline: None,
        },
        dropped_turns: report.dropped_turns,
        transcription,
        started_at: t.started_at,
        interrupted: false,
        sources: report.sources,
    }
}

fn start_info(
    assistant: &Assistant,
    turn_id: String,
    cancel: CancellationToken,
    source: TurnSource,
) -> TurnStart {
    TurnStart {
        turn_id,
        cancel,
        source,
        started: Instant::now(),
        started_at: now_ms(),
        epoch: assistant.epoch.load(Ordering::SeqCst),
        end_of_speech_secs: None,
        timeline: cs_agent::TurnTimeline::new(Instant::now()),
    }
}

/// Transcribes a voice turn's recording and runs the turn.
async fn voice_turn(app: &AppHandle, t: TurnStart, clip: Clip) -> TurnDto {
    let state = app.state::<AppState>();
    let assistant = app.state::<Assistant>();
    let kind = state.settings.lock().await.assistant_provider;
    let language = language_of(&*state.settings.lock().await);
    if t.cancel.is_cancelled() {
        return early_turn(
            &t,
            String::new(),
            Outcome::Cancelled,
            None,
            None,
            None,
            kind,
        );
    }
    if clip.duration_secs() < MIN_LISTEN_SECS {
        return early_turn(&t, String::new(), Outcome::Ignored, None, None, None, kind);
    }
    assistant.set_status(app, Phase::Transcribing, None);
    let started = Instant::now();
    // Push to talk: the speech ended when the recording did.
    t.timeline.set_origin(started);
    // Push to talk has no detector: the trim's analysis says whether any
    // speech is in the take at all (evidence for the transcript filter).
    let prepared = blocking(move || {
        let speech = clip
            .trim_silence(&cs_audio::TrimOptions::default())
            .speech_found;
        clip.resample(WHISPER_SAMPLE_RATE)
            .map(|c| (c.samples, speech))
    })
    .await;
    let (samples, speech_found) = match prepared {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => return transcription_failed(&t, e.to_string(), kind),
        Err(e) => return transcription_failed(&t, e.to_string(), kind),
    };
    let transcribed = tokio::select! {
        _ = t.cancel.cancelled() => {
            return early_turn(&t, String::new(), Outcome::Cancelled, None, None, None, kind);
        }
        r = state.engine.transcribe(samples, Some(language)) => r,
    };
    let secs = started.elapsed().as_secs_f64();
    t.timeline.transcribed(Instant::now());
    let mut tr = match transcribed {
        Ok(tr) => tr,
        Err(e) => return transcription_failed(&t, e.to_string(), kind),
    };
    let evidence = (!speech_found).then_some(0.0);
    match cs_engine::judge_utterance(&tr.text, evidence) {
        JudgedUtterance::Usable(text) => {
            tr.text = text.clone();
            run_agent(app, &t, text, Some(tr), Some(secs)).await
        }
        JudgedUtterance::Junk(why) => {
            // Never send the model what is not a real utterance: noise once
            // triggered a real action in the trials.
            log::info!("assistant: nothing usable heard ({why:?}), the model is not called");
            tr.text = cs_engine::usable_transcript(&tr.text);
            let text = tr.text.clone();
            early_turn(&t, text, Outcome::Ignored, None, Some(tr), Some(secs), kind)
        }
    }
}

/// The instant core's orders and the refusal of a site never tried, for
/// [`hands_free_turn`]: `true` when the utterance ended here (settled,
/// the slot released).
#[allow(clippy::too_many_arguments)]
async fn instant_orders(
    app: &AppHandle,
    order: Option<voice_commands::InstantOrder>,
    texts: &[String],
    text: &str,
    lang: PromptLanguage,
    asleep: bool,
    upto: u64,
    fate: &mut crate::ignored::Fate,
) -> bool {
    let assistant = app.state::<Assistant>();
    match order {
        Some(voice_commands::InstantOrder::StopWatching) => {
            fate.settle("stop watching");
            assistant.requests.done(upto, false);
            crate::stage::caption(app, cs_server::stage::Role::User, text, true);
            let was_auto = crate::watch_discussion::stop_kind(app) == Some(true);
            assistant.release(app).await;
            let line = if was_auto {
                cs_lang::tr!(lang, watch_discussion::auto::STOPPED)
            } else {
                cs_lang::tr!(lang, watch_discussion::STOPPED)
            };
            Box::pin(say(app, &line)).await;
            return true;
        }
        Some(voice_commands::InstantOrder::StopOutreach) => {
            fate.settle("stop outreach");
            assistant.requests.done(upto, false);
            crate::stage::caption(app, cs_server::stage::Role::User, text, true);
            crate::outreach::stop(app);
            assistant.release(app).await;
            let line = cs_lang::tr!(lang, outreach::batch::STOPPED);
            Box::pin(say(app, &line)).await;
            return true;
        }
        Some(voice_commands::InstantOrder::CancelAll) => {
            fate.settle("cancel all");
            crate::page::drop_resume(app, cs_server::resume::Cancel::Cancelled);
            assistant.requests.done(upto, false);
            crate::stage::caption(app, cs_server::stage::Role::User, text, true);
            Box::pin(crate::stage::window_command(
                app,
                voice_commands::WindowCommand::CancelAll,
            ))
            .await;
            assistant.release(app).await;
            // Work a command left in the background: stopped when it can
            // be, else the user is told that it ends by itself.
            let line = match crate::late::cancel_line(app, lang) {
                Some(l) if l != cs_lang::tr!(lang, workflow::CANCELLED) => l,
                _ => cs_lang::tr!(lang, voice_commands::ALL_CANCELLED),
            };
            Box::pin(say(app, &line)).await;
            return true;
        }
        Some(voice_commands::InstantOrder::ClosePage) => {
            fate.settle("the page closed");
            assistant.requests.done(upto, false);
            crate::stage::caption(app, cs_server::stage::Role::User, text, true);
            Box::pin(crate::stage::window_command(
                app,
                voice_commands::WindowCommand::ClosePage,
            ))
            .await;
            assistant.release(app).await;
            return true;
        }
        Some(voice_commands::InstantOrder::CancelWorkflow) => {
            let said = texts.last().cloned().unwrap_or_default();
            // Boxed, like the other rare orders: off this turn's frame.
            if let Some(out) = Box::pin(crate::stage::workflow_spoken_instant(app, &said)).await {
                fate.settle("the workflow cancelled");
                crate::page::drop_resume(app, cs_server::resume::Cancel::Cancelled);
                assistant.requests.done(upto, false);
                crate::stage::caption(app, cs_server::stage::Role::User, text, true);
                assistant.release(app).await;
                if let Some(s) = out.say {
                    Box::pin(say(app, &s)).await;
                }
                return true;
            }
            if let Some(line) = crate::late::cancel_line(app, lang) {
                fate.settle("a cancel of work in the background");
                assistant.requests.done(upto, false);
                crate::stage::caption(app, cs_server::stage::Role::User, text, true);
                assistant.release(app).await;
                Box::pin(say(app, &line)).await;
                return true;
            }
            log::info!("hands-free: a cancel word found no workflow to cancel; it stops");
        }
        Some(voice_commands::InstantOrder::CancelWorkflowAnd { close_page }) => {
            fate.settle("the workflow cancelled (orders in one breath)");
            crate::page::drop_resume(app, cs_server::resume::Cancel::Cancelled);
            assistant.requests.done(upto, false);
            crate::stage::caption(app, cs_server::stage::Role::User, text, true);
            let out = match app.try_state::<crate::stage::StageHost>() {
                Some(h) => Box::pin(h.workflows.cancel_spoken()).await,
                None => None,
            };
            if close_page {
                Box::pin(crate::stage::window_command(
                    app,
                    voice_commands::WindowCommand::ClosePage,
                ))
                .await;
            }
            log::info!(
                "hands-free: orders in one breath: the workflow {}, the page {}",
                if out.is_some() {
                    "cancelled"
                } else {
                    "already gone"
                },
                if close_page { "closed" } else { "left" }
            );
            assistant.release(app).await;
            let line = out
                .and_then(|o| o.say)
                .unwrap_or_else(|| cs_lang::tr!(lang, workflow::CANCELLED));
            Box::pin(say(app, &line)).await;
            return true;
        }
        _ => {}
    }
    // "Send it on <a service never tried>": refused in code, before any
    // reader could put another site in its place.
    if !asleep && let Some(line) = cs_server::workflows::voice_message::send_refusal(lang, text) {
        fate.settle("a send on a site not supported");
        assistant.requests.done(upto, false);
        crate::stage::caption(app, cs_server::stage::Role::User, text, true);
        assistant.release(app).await;
        Box::pin(say(app, &line)).await;
        return true;
    }
    false
}

/// A hands-free utterance (16 kHz, from the detector): one *piece* of the
/// request being said (cs-agent `continuation`). It is transcribed at once
/// on a task of its own; the turn takes the slot, waits for the pieces and
/// a short hold for more speech, then decides in code (sleep, wake,
/// blocked: `voice_commands::Gate`) and only then, if it is a request, runs
/// it with every piece's text as one user turn. A request cancelled because
/// the user went on speaking before it said anything leaves no trace and is
/// sent again by the next piece's turn. The audio is dropped once
/// transcribed. Asleep, nothing but the wake command counts: the rest is
/// dropped at once (not shown, not kept, not logged in clear, never sent).
/// `pending` is the listener's "a turn is on its way" flag, cleared once
/// this holds the slot (or gave up). `piece` is `None` when a `ui_ask`
/// waited as the utterance ended (it is that ask's answer).
pub(crate) async fn hands_free_turn(
    app: &AppHandle,
    utterance: cs_audio::Utterance,
    pending: Arc<AtomicBool>,
    piece: Option<NewPiece<Piece>>,
    stopped: Arc<AtomicBool>,
    suspect: bool,
    over: crate::clips::Overlaps,
) {
    let state = app.state::<AppState>();
    let assistant = app.state::<Assistant>();
    // A `ui_ask` waits on the stage: this utterance is its answer, not a
    // new turn.
    if (crate::stage::awaits_voice(app) && !assistant.is_asleep()) || piece.is_none() {
        if let Some(p) = piece {
            assistant.requests.forget(p.seq);
        }
        // Boxed: its future stays off this turn's own frame.
        return Box::pin(stage_answer(app, utterance, pending, &stopped, over)).await;
    }
    let Some(piece) = piece else { return };
    let seq = piece.seq;
    // Every way this utterance ends says so; one that does not is reported.
    let mut fate = crate::ignored::Fate::new(app);
    let settings = state.settings.lock().await.clone();
    let language = language_of(&settings);
    // The transcription belongs to the piece, not to a turn: a restart
    // never loses it.
    let (end_tx, end_rx) = tokio::sync::oneshot::channel::<PieceEnd>();
    {
        let app = app.clone();
        let language = language.clone();
        tauri::async_runtime::spawn(async move {
            let (heard, end) = transcribe_piece(&app, utterance, &language, suspect, over).await;
            // The piece's own verdict settles a silent request that waited
            // for it (the owner's voice gate on): usable words set it aside.
            if app.state::<Assistant>().requests.finish(piece, heard) {
                log::info!(
                    "hands-free: the owner went on speaking; the request in progress is set aside"
                );
            }
            let _ = end_tx.send(end);
        });
    }
    let mut end_rx = Some(end_rx);
    // Speech that held the answer on loudspeakers: when it was the
    // answer's own echo, the answer goes on and this is no request.
    let mut known_end = None;
    if suspect && let Some(rx) = end_rx.take() {
        let end = rx.await.unwrap_or(PieceEnd::Dropped);
        if end == PieceEnd::Echo {
            assistant.requests.forget(seq);
            pending.store(false, Ordering::SeqCst);
            fate.settle("the answer's own echo");
            return;
        }
        known_end = Some(end);
    }
    // The slot: an interrupted or continued turn lets go of it quickly;
    // while the thrash guard holds, a running request is waited for.
    let wait = if assistant.requests.tripped() {
        std::time::Duration::from_secs(120)
    } else {
        INTERRUPT_WAIT
    };
    let deadline = Instant::now() + wait;
    fate.at("waiting for the turn slot");
    while !stopped.load(Ordering::SeqCst) && assistant.is_running() && Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    if stopped.load(Ordering::SeqCst) {
        assistant.requests.forget(seq);
        pending.store(false, Ordering::SeqCst);
        fate.settle("listening paused");
        return;
    }
    let begun = assistant.begin(false);
    pending.store(false, Ordering::SeqCst);
    let Ok((turn_id, cancel, _)) = begun else {
        assistant.requests.drop_upto(seq);
        fate.settle("a turn held the slot (busy, or dropped with its reason)");
        // "Busy" only for words the user said and the gate let through: an
        // echo, a voice dropped (with its own reason) or noise is not a
        // request that was lost.
        let end = match (known_end, end_rx.take()) {
            (Some(e), _) => e,
            (None, Some(rx)) => tokio::time::timeout(std::time::Duration::from_secs(3), rx)
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or(PieceEnd::Dropped),
            (None, None) => PieceEnd::Dropped,
        };
        if end.lost_to_busy() {
            log::info!("hands-free: an utterance came while a turn ran; ignored");
            handsfree::note(app, NoteDto::Dropped { at: now_ms() });
            crate::ignored::report(app, crate::ignored::Reason::Busy, None);
        } else {
            log::debug!("hands-free: an utterance dropped ({end:?}) came while a turn ran");
        }
        return;
    };
    // A pause can land between the session check and the slot reservation.
    if stopped.load(Ordering::SeqCst) {
        assistant.requests.forget(seq);
        assistant.release(app).await;
        fate.settle("listening paused");
        return;
    }
    // Silent until it speaks or acts: speech meanwhile continues it.
    assistant.audible.store(false, Ordering::SeqCst);
    let mut t = start_info(&assistant, turn_id, cancel, TurnSource::Voice);
    let asleep = assistant.is_asleep();
    // Asleep, the status says nothing about what is heard.
    if !asleep {
        assistant.set_status(app, Phase::Transcribing, None);
    }
    let held_from = Instant::now();
    fate.at("gathering the request's pieces");
    let voice = || assistant.voice_heard.load(Ordering::SeqCst);
    let (pieces, upto) = match assistant.requests.gather(&t.cancel, &voice).await {
        Gathered::Request { pieces, upto } => (pieces, upto),
        Gathered::Yielded => {
            log::info!("hands-free: more speech came; the request waits for it");
            assistant.requests.yielded();
            assistant.release(app).await;
            fate.settle("joined the next request");
            return;
        }
        Gathered::Nothing => {
            assistant.release(app).await;
            // Each piece was dropped where it was judged, with its reason
            // (or quietly: the app's own echo, a clip's transport command).
            fate.settle("every piece dropped where it was judged");
            return;
        }
        Gathered::Cancelled => {
            // A press or Stop: what was said so far goes with it.
            assistant.requests.drop_upto(seq);
            assistant.release(app).await;
            fate.settle("cancelled by a press");
            return;
        }
    };
    let (texts, data): (Vec<String>, Vec<Piece>) = pieces.into_iter().unzip();
    let Some(last) = data.last().cloned() else {
        assistant.requests.done(upto, false);
        assistant.release(app).await;
        fate.settle("no piece left");
        return;
    };
    let mut tr = last.transcription;
    let secs = last.secs;
    t.end_of_speech_secs = Some(f64::from(last.end_wait_secs));
    t.timeline.set_origin(last.speech_end);
    t.timeline.transcribed(last.transcribed_at);
    t.timeline.sent(Instant::now());
    log::info!(
        "hands-free: request of {} piece(s) sent {:.2} s after the slot was taken",
        texts.len(),
        held_from.elapsed().as_secs_f64()
    );
    let text = texts.join(" ");
    let lang = PromptLanguage::from_code(&language);
    let name = NameMatcher::new(&settings.assistant_name, &settings.assistant_name_spellings)
        .in_language(PromptLanguage::from_code(&language_of(&settings)));
    // The instant core's orders (cs-agent `instant_order`): "cancel all",
    // "close the page", a cancel word on a waiting workflow, a stop word;
    // the same order for the listener and the developer driver (both
    // arrive here).
    let facts = voice_commands::InstantFacts {
        workflow_waiting: app
            .try_state::<crate::stage::StageHost>()
            .is_some_and(|h| h.workflows.busy()),
        page_shown: crate::page::context(app).is_some(),
        work_under_way: crate::late::working(app),
        watching_discussion: crate::watch_discussion::is_active(app),
        auto_replying: crate::watch_discussion::is_auto_active(app),
        outreach_batch: crate::outreach::is_active(app),
    };
    let order = if asleep {
        None
    } else {
        texts
            .last()
            .and_then(|l| voice_commands::instant_order(l, &name, lang, facts))
    };
    // Boxed: these rare orders stay off this turn's own frame.
    if Box::pin(instant_orders(
        app, order, &texts, &text, lang, asleep, upto, &mut fate,
    ))
    .await
    {
        return;
    }
    // "Stop" said after a request: it stops, it does not join it.
    if matches!(
        order,
        Some(voice_commands::InstantOrder::Stop | voice_commands::InstantOrder::CancelWorkflow)
    ) {
        // Barge-in already stopped the speech; a stop word is no request,
        // and a request waiting for the page does not resume.
        crate::page::drop_resume(app, cs_server::resume::Cancel::Cancelled);
        assistant.requests.done(upto, false);
        assistant.release(app).await;
        handsfree::note(app, NoteDto::Stopped { text, at: now_ms() });
        fate.settle("a stop command");
        return;
    }
    let mut decision =
        assistant
            .gate()
            .decide(&text, &name, settings.assistant_acknowledgements, clock());
    // "Je veux utiliser la voix de John" when idle: verified against the
    // user's cloned voices immediately in code, without waiting for a model.
    if !facts.workflow_waiting
        && matches!(decision, Decision::Turn(_))
        && let Some(cmd) = voice_commands::active_voice_command(&text, &name)
    {
        fate.settle("an active voice command");
        assistant.requests.done(upto, false);
        crate::stage::caption(app, cs_server::stage::Role::User, &text, true);
        let answer = crate::active_voice::apply_command(app, cmd, lang).await;
        if !answer.is_empty() {
            say(app, &answer).await;
        }
        assistant.release(app).await;
        return;
    }
    // "Affiche moi les voix disponibles", "affiche moi les modèles" when
    // idle: the voices list, or the models list (every family, or the one
    // named), opened right away in code: a list of the app's own things is
    // never left to the interpreter's candidates.
    if !facts.workflow_waiting
        && matches!(decision, Decision::Turn(_))
        && let Some(
            cmd @ (voice_commands::WindowCommand::ShowVoices
            | voice_commands::WindowCommand::ShowModels(_)),
        ) = voice_commands::window_command(&text, &name)
    {
        fate.settle("a list command");
        assistant.requests.done(upto, false);
        crate::stage::caption(app, cs_server::stage::Role::User, &text, true);
        Box::pin(crate::stage::window_command(app, cmd)).await;
        assistant.release(app).await;
        return;
    }
    // The interpreter (docs/interpreter.md): after the instant core (stop,
    // sleep and wake above; cancel all; the step's instant answers), a
    // small model reads the request and code carries out its decision;
    // anything it does not decide goes on to today's path below, unchanged.
    if settings.assistant_interpreter
        && matches!(decision, Decision::Turn(_))
        && voice_commands::window_command(&text, &name)
            != Some(voice_commands::WindowCommand::CancelAll)
    {
        fate.at("the step's instant answer");
        // The session's history ("suivant", "montre l'historique") wins
        // over a step that takes any words (a dictation or a name field),
        // as on today's path: not read as the step's free words.
        let history_order = voice_commands::history_command(&text, &name)
            .is_some_and(|c| c != voice_commands::HistoryCommand::Back);
        if !history_order && let Some(out) = crate::stage::workflow_spoken_instant(app, &text).await
        {
            fate.settle("a step answer (instant)");
            assistant.requests.done(upto, false);
            crate::stage::caption(app, cs_server::stage::Role::User, &text, true);
            if let Some(s) = out.say {
                say(app, &s).await;
            }
            assistant.release(app).await;
            return;
        }
        fate.at("the interpreter");
        assistant.set_status(app, Phase::Thinking, None);
        // Whether every piece of this request proved the owner's voice:
        // what a spoken order loosening the voice filter needs.
        let owner_proven = data.iter().all(|p| p.owner_proven);
        match Box::pin(crate::interpreter::handle(
            app,
            &text,
            &settings,
            owner_proven,
            &t.cancel,
        ))
        .await
        {
            crate::interpreter::Handled::Done(line) => {
                fate.settle("an interpreted request");
                assistant.requests.done(upto, false);
                crate::stage::caption(app, cs_server::stage::Role::User, &text, true);
                if let Some(s) = line.filter(|s| !s.is_empty()) {
                    say(app, &s).await;
                }
                assistant.release(app).await;
                return;
            }
            crate::interpreter::Handled::Fallback => {}
        }
    }
    fate.at("a volume command");
    let local_answer = if matches!(decision, Decision::Turn(_) | Decision::Blocked(_)) {
        match crate::volume::spoken(app, &text, &name, &settings).await {
            Some(a) => Some(a),
            // Boxed, like the other rare commands below: they stay off the
            // hands-free turn's own future and frame.
            None => {
                fate.at("an audio device command");
                match Box::pin(crate::audio_devices::spoken(app, &text, &name, &settings)).await {
                    Some(a) => Some(a),
                    None => {
                        fate.at("a file or selection command");
                        match Box::pin(crate::editing::spoken(app, &text, &name)).await {
                            Some(a) => Some(a),
                            // "Go to WhatsApp and open the discussion with
                            // Alice": the site and the discussion, in code;
                            // its steps are said by the engine (nothing here).
                            None => {
                                fate.at("an open-discussion request");
                                if Box::pin(crate::page::open_discussion_spoken(app, &text, lang))
                                    .await
                                {
                                    Some(String::new())
                                } else {
                                    // "Delete the last voice message": the
                                    // user's own message in the discussion
                                    // open, on the user's click.
                                    fate.at("a delete-message request");
                                    Box::pin(crate::page::delete_message_spoken(app, &text, lang))
                                        .await
                                        .then(String::new)
                                }
                            }
                        }
                    }
                }
            }
        }
    } else {
        None
    };
    if let Some(answer) = local_answer {
        fate.settle("a code-level answer");
        assistant.requests.done(upto, false);
        crate::stage::caption(app, cs_server::stage::Role::User, &text, true);
        if !answer.is_empty() {
            say(app, &answer).await;
        }
        assistant.release(app).await;
        return;
    }
    if matches!(decision, Decision::Blocked(_)) {
        // The chooser's ordinals still work when the previous brain failed.
        if let Some(h) = app.try_state::<crate::stage::StageHost>()
            && let Some(out) = h.workflows.spoken_for(Some("choose_brain"), &text).await
        {
            fate.settle("an answer to the brain chooser");
            assistant.requests.done(upto, false);
            if let Some(s) = out.say {
                say(app, &s).await;
            }
            assistant.release(app).await;
            return;
        }
        if let Some(cmd) = voice_commands::host_command(&text, &name)
            && let Some(answer) = Box::pin(crate::brains::command(app, cmd)).await
        {
            fate.settle("a host command");
            assistant.requests.done(upto, false);
            if !answer.is_empty() {
                say(app, &answer).await;
            }
            assistant.release(app).await;
            return;
        }
        if let Some(h) = app.try_state::<crate::stage::StageHost>()
            && let Some(prompt) = h.workflows.setup_prompt().await
        {
            fate.settle("the setup step said again");
            assistant.requests.done(upto, false);
            say(app, &prompt).await;
            assistant.release(app).await;
            return;
        }
        if assistant
            .blocked_dto()
            .is_some_and(|b| b.kind == "quota-exceeded")
        {
            unblock(app, "new request after quota error");
            decision = Decision::Turn(text.clone());
        }
    }
    if !matches!(decision, Decision::Turn(_)) {
        assistant.requests.done(upto, false);
    }
    match decision {
        Decision::Turn(text) => {
            // The model list's own answer while it is shown; else "use
            // the model X" naming an installed speech-to-text model.
            if model_use_spoken(app, &text, &name, lang, upto).await {
                fate.settle("a model list answer or a speech-to-text model command");
                return;
            }
            // "Utilise le modèle OmniVoice": the voice model, in code.
            if voice_model_spoken(app, &text, &name, lang, upto).await {
                fate.settle("a voice model command");
                return;
            }
            // "Je veux utiliser la voix de John": select or clear the active cloned voice.
            if let Some(cmd) = voice_commands::active_voice_command(&text, &name) {
                fate.settle("an active voice command");
                assistant.requests.done(upto, false);
                crate::stage::caption(app, cs_server::stage::Role::User, &text, true);
                let answer = crate::active_voice::apply_command(app, cmd, lang).await;
                if !answer.is_empty() {
                    say(app, &answer).await;
                }
                assistant.release(app).await;
                return;
            }
            // "Envoie un vocal à Alice avec sa voix : …" while a page is
            // shown: the workflow, in code (the brain once said it could
            // not).
            let spoken_message = voice_commands::voice_message_command(&text, &name);
            if spoken_message.is_none()
                && let Some(why) = voice_commands::voice_message_miss(&text, &name)
            {
                // Counts only, never the words: why a send request goes on.
                log::info!(
                    "voice message: a send request not read as one in code ({why}; {} words)",
                    text.split_whitespace().count()
                );
            }
            if let Some(cmd) = spoken_message {
                fate.at("a spoken voice message command");
                match crate::voice_message::start_spoken(app, &text, &cmd).await {
                    Ok(true) => {
                        fate.settle("a voice message command");
                        assistant.requests.done(upto, false);
                        crate::stage::caption(app, cs_server::stage::Role::User, &text, true);
                        log::info!("voice message: started from a spoken command");
                        assistant.release(app).await;
                        return;
                    }
                    Ok(false) => {}
                    Err(e) => {
                        fate.settle("a voice message command, refused aloud");
                        assistant.requests.done(upto, false);
                        crate::stage::caption(app, cs_server::stage::Role::User, &text, true);
                        assistant.release(app).await;
                        say_alone(app, &e).await;
                        return;
                    }
                }
            }
            // "Affiche-toi", "cache-toi": the window, at once, in code.
            if let Some(cmd) = voice_commands::window_command(&text, &name) {
                fate.at("a window command");
                assistant.requests.done(upto, false);
                if cmd == voice_commands::WindowCommand::ClosePage {
                    // Never a silent no-op: with no page, what is shown.
                    let line = Box::pin(crate::stage::close_shown(app, lang)).await;
                    fate.settle("a window command");
                    assistant.release(app).await;
                    if let Some(l) = line {
                        say(app, &l).await;
                    }
                    return;
                }
                Box::pin(crate::stage::window_command(app, cmd)).await;
                fate.settle("a window command");
                assistant.release(app).await;
                if cmd == voice_commands::WindowCommand::CancelAll {
                    say(app, &cs_lang::tr!(lang, voice_commands::ALL_CANCELLED)).await;
                }
                return;
            }
            // "Suivant", "montre l'historique", "reviens à la sélection":
            // the session's history wins over a step that would take any
            // words (a dictation or a name field). "Retour" stays the
            // workflow's own first (its previous step).
            let history = voice_commands::history_command(&text, &name);
            if let Some(cmd) = history.filter(|c| *c != voice_commands::HistoryCommand::Back)
                && let Some(h) = app.try_state::<crate::stage::StageHost>()
            {
                fate.settle("a history command");
                assistant.requests.done(upto, false);
                crate::stage::caption(app, cs_server::stage::Role::User, &text, true);
                let wf = h.workflows.clone();
                assistant.release(app).await;
                Box::pin(history_spoken(app, wf, cmd)).await;
                return;
            }
            // A workflow waits: an unambiguous answer to its step is
            // applied in code; anything else goes to the model, with the
            // step in its context.
            fate.at("the waiting workflow's step");
            if let Some(out) = crate::stage::workflow_spoken(app, &text).await {
                fate.settle("a step answer");
                assistant.requests.done(upto, false);
                crate::stage::caption(app, cs_server::stage::Role::User, &text, true);
                if let Some(s) = out.say {
                    say(app, &s).await;
                }
                assistant.release(app).await;
                return;
            }
            // "Retour", "suivant", "montre l'historique": the session's
            // history, in code (inside a workflow, its own Back came first).
            if let Some(cmd) = history
                && let Some(h) = app.try_state::<crate::stage::StageHost>()
            {
                fate.settle("a history command");
                assistant.requests.done(upto, false);
                crate::stage::caption(app, cs_server::stage::Role::User, &text, true);
                let wf = h.workflows.clone();
                assistant.release(app).await;
                // Boxed, like the other rare commands: off this future.
                Box::pin(history_spoken(app, wf, cmd)).await;
                return;
            }
            tr.text = text.clone();
            fate.settle("a request to the brain");
            let checkpoint = assistant.conversation.lock().await.checkpoint();
            let turn = run_agent(app, &t, text, Some(tr), Some(secs)).await;
            let answered = turn.outcome == Outcome::Complete;
            if assistant.requests.done(upto, answered) {
                // The user went on before anything was said: no trace of
                // it; the next piece's turn sends everything again.
                assistant.conversation.lock().await.rollback(checkpoint);
                assistant.restore_last_turn_changes();
                log::info!(
                    "hands-free: turn {} set aside, the user went on speaking",
                    t.turn_id
                );
                log_timing(app, &turn, "set aside");
                assistant.release(app).await;
                return;
            }
            after_turn(app, &turn).await;
            assistant.end(app, turn, t.epoch).await;
        }
        Decision::Sleep(ack) => {
            fate.settle("a sleep command");
            log::info!("assistant: asleep (by voice)");
            handsfree::slept_or_woke(app, true, TransitionBy::Voice);
            if let Some(p) = ack {
                say(app, &voice_commands::phrase(lang, p, "")).await;
            }
            assistant.release(app).await;
        }
        Decision::Wake(ack) => {
            fate.settle("a wake command");
            log::info!("assistant: awake (by voice)");
            handsfree::slept_or_woke(app, false, TransitionBy::Voice);
            if let Some(p) = ack {
                say(app, &voice_commands::phrase(lang, p, "")).await;
            }
            assistant.release(app).await;
        }
        Decision::Present(ack) => {
            fate.settle("the name alone, answered");
            if let Some(p) = ack {
                say(app, &voice_commands::phrase(lang, p, "")).await;
            }
            assistant.release(app).await;
        }
        Decision::IgnoredAsleep => {
            fate.settle("ignored while asleep");
            log::info!("hands-free: an utterance was ignored while asleep");
            crate::ignored::report(app, crate::ignored::Reason::Asleep, None);
            assistant.release(app).await;
        }
        Decision::Blocked(reminder) => {
            fate.settle("blocked, with its reason");
            let blocked = assistant.blocked_dto();
            let error_kind = blocked.as_ref().map(|b| b.kind.clone()).unwrap_or_default();
            log::info!("assistant: blocked by {error_kind}, no turn for this utterance");
            crate::ignored::report(app, crate::ignored::Reason::Blocked, None);
            handsfree::note(
                app,
                NoteDto::Blocked {
                    error_kind: error_kind.clone(),
                    reminded: reminder.is_some(),
                    at: now_ms(),
                },
            );
            if let Some(p) = reminder {
                let program = cli_program(app).await;
                say(
                    app,
                    &voice_commands::phrase_for(lang, p, &error_kind, program),
                )
                .await;
            }
            assistant.release(app).await;
        }
    }
}

/// A history command said: back, forward, back to a kind of place, or
/// the list; a refusal (nothing before, a step at work) is said.
pub(crate) async fn history_spoken(
    app: &AppHandle,
    wf: Arc<cs_server::workflows::Workflows>,
    cmd: voice_commands::HistoryCommand,
) {
    use cs_server::workflows::Nav;
    use voice_commands::HistoryCommand as H;
    let r = match cmd {
        H::Back => wf.navigate(Nav::Back).await,
        H::Forward => wf.navigate(Nav::Forward).await,
        H::BackTo(w) => wf.navigate(Nav::BackTo(w)).await,
        H::List => match wf.show_history(cs_server::workflows::Origin::Voice).await {
            Ok(o) => {
                if let Some(s) = o.say {
                    say(app, &s).await;
                }
                Ok(())
            }
            Err(e) => Err(e.message),
        },
    };
    if let Err(why) = r {
        say_alone(app, &why).await;
    }
}

/// How a piece's transcription ended, for the turn waiting on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PieceEnd {
    /// Usable words, admitted: a piece of the request.
    Heard,
    /// The answer's own echo under the echo check (`suspect`): no request.
    Echo,
    /// Dropped: the app's own echo (quietly), another voice, noise, a
    /// failure (each with its own reason, if any is shown).
    Dropped,
}

impl PieceEnd {
    /// Dropped because a turn held the slot, it is shown as "busy" only
    /// when it was words the user said and the gate let through.
    fn lost_to_busy(self) -> bool {
        self == Self::Heard
    }
}

/// The owner's voice and the assistant's print, scored while the utterance
/// is transcribed. Returns the transcription, the scores, the timing, and
/// whether a score was due and did not come (`missing`).
async fn transcribe_and_score(
    app: &AppHandle,
    samples: Vec<f32>,
    language: &str,
    gate: Option<&crate::owner::Active>,
    clip: Option<u64>,
) -> (
    cs_engine::Result<cs_engine::Transcription>,
    cs_agent::owner_gate::VoiceScores,
    cs_agent::owner_gate::Timing,
    bool,
    crate::owner::Against,
) {
    let state = app.state::<AppState>();
    let mut against = crate::owner::against(app, gate).await;
    // The clip it overlaps (or the paused one): its own voice saying a
    // transport word is the clip talking (`transport`).
    against.clip = clip.and_then(|id| state.clips.clip_voice(id));
    let embeddable = samples.len() as f32 / cs_engine::speaker::SAMPLE_RATE as f32
        >= cs_engine::speaker::MIN_EMBED_SECS;
    let to_score = against.any().then(|| samples.clone());
    let transcribe = state.engine.transcribe(samples, Some(language.to_string()));
    let verify = async {
        match to_score {
            Some(samples) => Some(crate::owner::scores(app, &against, samples).await),
            None => None,
        }
    };
    let (tr, scores, timing) =
        cs_agent::owner_gate::alongside(transcribe, verify, cs_agent::owner_gate::VERIFY_BOUND)
            .await;
    let scores = scores.flatten().unwrap_or_default();
    let missing = embeddable && against.profile.is_some() && scores.owner.is_none();
    (tr, scores, timing, missing, against)
}

/// The app's own echo, before anything else: by its print (works without a
/// profile and with the gate off), or, with the gate on, a sound within
/// the app's playback whose voice is not the owner's (timing first,
/// `owner_gate::judge_over_playback`). Dropped quietly. Otherwise, with
/// the gate on and the sound over playback: its judgement for `admit`.
fn own_echo(
    app: &AppHandle,
    gate: Option<&crate::owner::Active>,
    scores: &cs_agent::owner_gate::VoiceScores,
    voiced: f32,
    over: crate::clips::Overlaps,
) -> Result<Option<cs_agent::owner_gate::PlaybackJudgement>, ()> {
    if crate::owner::is_own_voice(app, scores, voiced) {
        crate::owner::echo_dropped(app, scores, voiced, "its voice print");
        return Err(());
    }
    let (Some(a), true, Some(_)) = (gate, over.over_playback(), scores.owner) else {
        return Ok(None);
    };
    let pj = crate::owner::judge_playback(app, a, scores, voiced);
    if pj.what == cs_agent::owner_gate::OverPlayback::Echo {
        crate::owner::echo_dropped(
            app,
            scores,
            voiced,
            "over its playback, not the owner's voice",
        );
        return Err(());
    }
    Ok(Some(pj))
}

/// One piece's transcription, judged: its usable text, or `None` with a
/// note saying why (nothing is noted while asleep, nor for the app's own
/// echo, which is nothing the user said).
/// `suspect`: the utterance held the answer on loudspeakers (`echo_hold`);
/// its transcript decides whether the answer stops. Returns the piece, and
/// how it ended.
async fn transcribe_piece(
    app: &AppHandle,
    utterance: cs_audio::Utterance,
    language: &str,
    suspect: bool,
    over: crate::clips::Overlaps,
) -> (cs_agent::continuation::Heard<Piece>, PieceEnd) {
    let lang = PromptLanguage::from_code(language);
    let state = app.state::<AppState>();
    let voiced = utterance.voiced_secs;
    let end_wait_secs = utterance.end_wait_secs;
    let detected = Instant::now();
    let speech_end = detected
        .checked_sub(std::time::Duration::from_secs_f32(end_wait_secs.max(0.0)))
        .unwrap_or(detected);
    // The developer driver's text (debug builds): the owner's, admitted.
    let dev = crate::dev_driver::take(&utterance);
    // The owner's voice gate and the assistant's own voice print: one
    // embedding scored against both while the utterance is transcribed.
    let gate = match dev {
        Some(_) => None,
        None => crate::owner::active(app).await,
    };
    let began = Instant::now();
    let (tr, scores, timing, missing, against) = match dev {
        Some(text) => crate::dev_driver::transcribed(text),
        None => {
            transcribe_and_score(
                app,
                utterance.samples,
                language,
                gate.as_ref(),
                crate::transport::target(app, over),
            )
            .await
        }
    };
    let transcribed_at = began + timing.transcribe;
    let score = scores.owner;
    let secs = timing.transcribe.as_secs_f64();
    if against.any() {
        log::info!(
            "hands-free: transcribed in {secs:.2} s; voice scored in {}",
            timing
                .verify
                .map_or("(not in time)".to_string(), |d| format!(
                    "{:.2} s",
                    d.as_secs_f64()
                ))
        );
    }
    // "Stop", "pause", "reprends" over a clip (or while one is paused):
    // for the playback only, judged leniently, before the echo checks that
    // would drop the owner's short word mixed with the clip's sound.
    if !suspect
        && let Ok(t) = &tr
        && let JudgedUtterance::Usable(text) = cs_engine::judge_utterance(&t.text, Some(voiced))
        && crate::transport::spoken(app, &text, &scores, voiced, over, gate.is_some()).await
    {
        return (None, PieceEnd::Dropped);
    }
    // The app's own echo: dropped before anything else, quietly; an answer
    // under check goes on at once (the transcript check is the fallback
    // when there is no print or no profile).
    let over_playback = match own_echo(app, gate.as_ref(), &scores, voiced, over) {
        Ok(j) => j,
        Err(()) => {
            if suspect {
                crate::echo_hold::own_voice(app);
            }
            return (
                None,
                if suspect {
                    PieceEnd::Echo
                } else {
                    PieceEnd::Dropped
                },
            );
        }
    };
    // Over a clip the user asked to hear: its echo is no answer and no
    // request (cs-agent `clip_guard`).
    if let Some(c) = over.clip
        && crate::owner::clip_echo(app, c, score, voiced, gate.is_some()).await
    {
        crate::owner::not_speech(app);
        crate::ignored::report(app, crate::ignored::Reason::ClipEcho, None);
        return (None, PieceEnd::Dropped);
    }
    let asleep = app.state::<Assistant>().is_asleep();
    let tr = match tr {
        Ok(t) => t,
        Err(e) => {
            crate::owner::not_speech(app);
            if suspect {
                crate::echo_hold::heard(app, cs_agent::echo_check::Heard::Failed, lang);
            }
            log::warn!("hands-free: an utterance could not be transcribed: {e}");
            if !asleep {
                crate::stage::toast(
                    app,
                    cs_server::stage::Tone::Danger,
                    &format!("Speech recognition failed: {e}"),
                );
            }
            return (None, PieceEnd::Dropped);
        }
    };
    match cs_engine::judge_utterance(&tr.text, Some(voiced)) {
        JudgedUtterance::Usable(text) => {
            if suspect
                && crate::echo_hold::heard(app, cs_agent::echo_check::Heard::Words(&text), lang)
            {
                return (None, PieceEnd::Echo);
            }
            // Someone else's: dropped like junk, before any brain or
            // workflow sees it (a rejected piece is not joined).
            let mut owner_proven = false;
            if let Some(a) = &gate {
                let s = state.settings.lock().await.clone();
                let name = NameMatcher::new(&s.assistant_name, &s.assistant_name_spellings)
                    .in_language(PromptLanguage::from_code(&language_of(&s)));
                let expected = crate::stage::expects_spoken(app, &text).await;
                let (admission, proven) = crate::owner::admit(
                    app,
                    a,
                    score,
                    voiced,
                    &text,
                    &name,
                    lang,
                    expected,
                    over_playback,
                    missing,
                );
                if matches!(admission, cs_agent::owner_gate::Admission::Reject { .. }) {
                    return (None, PieceEnd::Dropped);
                }
                owner_proven = proven;
            }
            (
                Some((
                    text,
                    Piece {
                        transcription: tr,
                        secs,
                        end_wait_secs,
                        speech_end,
                        transcribed_at,
                        owner_proven,
                    },
                )),
                PieceEnd::Heard,
            )
        }
        JudgedUtterance::Junk(reason) => {
            crate::owner::not_speech(app);
            let echo = suspect
                && crate::echo_hold::heard(app, cs_agent::echo_check::Heard::NotSpeech, lang);
            if !echo {
                crate::ignored::report(app, crate::ignored::Reason::NoWords, None);
            }
            if asleep {
                log::info!("hands-free: an utterance was ignored while asleep");
            } else {
                log::info!("hands-free: utterance rejected ({reason:?}), the model is not called");
                handsfree::note(
                    app,
                    NoteDto::Rejected {
                        reason,
                        text: cs_engine::usable_transcript(&tr.text),
                        voiced_secs: voiced,
                        at: now_ms(),
                    },
                );
            }
            (
                None,
                if echo {
                    PieceEnd::Echo
                } else {
                    PieceEnd::Dropped
                },
            )
        }
    }
}

/// An utterance while a `ui_ask` waits: transcribed and judged like any
/// hands-free utterance, then handed to the ask (a stop command dismisses
/// it). The ask's turn keeps the slot; no new turn starts.
/// While the model list is shown, its own answer to `text` (an installed
/// model of any family: "use X"); else "use the model X" naming one
/// installed speech-to-text model and no voice model, made the active one.
/// Answered (said, the request `upto` done, the slot freed): true; false:
/// neither (the request goes on). Boxed in its own frame: built on the
/// heap, never on the hands-free turn's stack.
fn model_use_spoken<'a>(
    app: &'a AppHandle,
    text: &'a str,
    name: &'a NameMatcher,
    lang: PromptLanguage,
    upto: u64,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>> {
    Box::pin(async move {
        let line = if let Some(h) = app.try_state::<crate::stage::StageHost>()
            && let Some(out) = h.workflows.spoken_for(Some("models_list"), text).await
        {
            out.say
        } else {
            let Some(words) = voice_commands::use_model_words(text, name) else {
                return false;
            };
            if voice_commands::use_voice_model_command(text, name).is_some() {
                return false;
            }
            match crate::voice_model::use_stt_spoken(app, &words, lang).await {
                Some(l) => Some(l),
                None => return false,
            }
        };
        let assistant = app.state::<Assistant>();
        assistant.requests.done(upto, false);
        crate::stage::caption(app, cs_server::stage::Role::User, text, true);
        if let Some(s) = line {
            say(app, &s).await;
        }
        assistant.release(app).await;
        true
    })
}

/// "Use the OmniVoice model": the voice model, in code. Answered: true
/// (the request `upto` done, the slot freed). Boxed like
/// [`model_use_spoken`].
fn voice_model_spoken<'a>(
    app: &'a AppHandle,
    text: &'a str,
    name: &'a NameMatcher,
    lang: PromptLanguage,
    upto: u64,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>> {
    Box::pin(async move {
        let Some(model) = voice_commands::use_voice_model_command(text, name) else {
            return false;
        };
        let assistant = app.state::<Assistant>();
        assistant.requests.done(upto, false);
        crate::stage::caption(app, cs_server::stage::Role::User, text, true);
        let out = crate::voice_model::use_model(app, model).await;
        assistant.release(app).await;
        let display = cs_engine::ModelId::named(model).map_or(model, |m| m.display_name());
        // Switched: confirmed with the new voice; choosing: the stage asks.
        // Otherwise one short sentence.
        let line = match out {
            Ok(o) if o.status == "install-requested" => Some(cs_lang::tr!(
                lang,
                voice_model::INSTALL_FIRST,
                model = display
            )),
            Ok(o) if o.status == "already" => {
                Some(cs_lang::tr!(lang, voice_model::ALREADY, model = display))
            }
            // Its end is said with the new voice once it comes.
            Ok(o) if o.status == "switching" => Some(cs_lang::tr!(lang, workflow::UNDER_WAY)),
            Ok(_) => None,
            Err(e) => Some(e.message),
        };
        if let Some(l) = line {
            say_alone(app, &l).await;
        }
        true
    })
}

async fn stage_answer(
    app: &AppHandle,
    utterance: cs_audio::Utterance,
    pending: Arc<AtomicBool>,
    stopped: &AtomicBool,
    over: crate::clips::Overlaps,
) {
    let state = app.state::<AppState>();
    let mut fate = crate::ignored::Fate::new(app);
    let settings = state.settings.lock().await.clone();
    let language = language_of(&settings);
    let voiced = utterance.voiced_secs;
    let dev = crate::dev_driver::take(&utterance);
    let gate = match dev {
        Some(_) => None,
        None => crate::owner::active(app).await,
    };
    let (tr, scores, _, missing, _) = match dev {
        Some(text) => crate::dev_driver::transcribed(text),
        None => {
            transcribe_and_score(
                app,
                utterance.samples,
                &language,
                gate.as_ref(),
                crate::transport::target(app, over),
            )
            .await
        }
    };
    let score = scores.owner;
    pending.store(false, Ordering::SeqCst);
    if let Ok(t) = &tr
        && let JudgedUtterance::Usable(text) = cs_engine::judge_utterance(&t.text, Some(voiced))
        && crate::transport::spoken(app, &text, &scores, voiced, over, gate.is_some()).await
    {
        fate.settle("a transport command for the clip");
        return;
    }
    let Ok(over_playback) = own_echo(app, gate.as_ref(), &scores, voiced, over) else {
        fate.settle("the app's own echo");
        return;
    };
    if stopped.load(Ordering::SeqCst) {
        fate.settle("listening paused");
        return;
    }
    if let Some(c) = over.clip
        && crate::owner::clip_echo(app, c, score, voiced, gate.is_some()).await
    {
        crate::ignored::report(app, crate::ignored::Reason::ClipEcho, None);
        fate.settle("a clip's echo");
        return;
    }
    let tr = match tr {
        Ok(t) => t,
        Err(e) => {
            log::warn!("hands-free: an answer to the stage could not be transcribed: {e}");
            fate.settle("not transcribed");
            return;
        }
    };
    let text = match cs_engine::judge_utterance(&tr.text, Some(voiced)) {
        JudgedUtterance::Usable(text) => text,
        JudgedUtterance::Junk(reason) => {
            crate::ignored::report(app, crate::ignored::Reason::NoWords, None);
            handsfree::note(
                app,
                NoteDto::Rejected {
                    reason,
                    text: cs_engine::usable_transcript(&tr.text),
                    voiced_secs: voiced,
                    at: now_ms(),
                },
            );
            fate.settle("no words");
            return;
        }
    };
    if let Some(a) = &gate {
        let lang = PromptLanguage::from_code(&language_of(&settings));
        let name = NameMatcher::new(&settings.assistant_name, &settings.assistant_name_spellings)
            .in_language(lang);
        // An ask's spoken answer goes to the model as free text: no
        // expected-answer leniency (only workflow steps match in code).
        if matches!(
            crate::owner::admit(
                app,
                a,
                score,
                voiced,
                &text,
                &name,
                lang,
                false,
                over_playback,
                missing
            )
            .0,
            cs_agent::owner_gate::Admission::Reject { .. }
        ) {
            fate.settle("refused by the voice filter, with its reason");
            return;
        }
    }
    let lang = PromptLanguage::from_code(&language);
    crate::stage::caption(app, cs_server::stage::Role::User, &text, true);
    let taken = if cs_agent::handsfree::is_stop_command(&text, lang) {
        crate::stage::deliver_stop(app)
    } else {
        crate::stage::deliver_spoken(app, &text)
    };
    if taken {
        fate.settle("an answer to the question on the stage");
    } else {
        handsfree::note(app, NoteDto::Dropped { at: now_ms() });
        crate::ignored::report(app, crate::ignored::Reason::Busy, None);
        fate.settle("busy, with its reason");
    }
}

/// [`say`] for code outside a turn (a workflow's next prompt after a
/// click): takes the slot if it is free, so hands-free does not hear it.
/// False, saying nothing, while a turn holds the slot or the user's speech
/// is on its way to one: the workflow says it when the slot frees, if its
/// step is still the one shown (`Workflows::say_deferred`).
/// Where the last spoken sentence's path is (generation, playback…), for
/// the greeting's watchdog line when a launch stays silent.
static SPEECH_STEP: std::sync::Mutex<&'static str> = std::sync::Mutex::new("none yet");

pub(crate) fn speech_step(s: &'static str) {
    *SPEECH_STEP.lock().unwrap_or_else(|e| e.into_inner()) = s;
}

pub(crate) fn speech_step_now() -> &'static str {
    *SPEECH_STEP.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) async fn say_alone(app: &AppHandle, text: &str) -> bool {
    let assistant = app.state::<Assistant>();
    if app.state::<handsfree::HandsFree>().status().user_paused {
        log::info!("assistant: a spoken notice is not said: listening is paused by the user");
        return false;
    }
    if assistant.requests.busy()
        || assistant.voice_heard.load(Ordering::SeqCst)
        || assistant.begin(false).is_err()
    {
        log::info!("assistant: busy; a spoken notice is not said now");
        return false;
    }
    say(app, text).await;
    assistant.release(app).await;
    true
}

/// A voice take starts: the assistant goes silent and deaf as a
/// conversation, in code (the model is told nothing). The turn running is
/// cancelled with its speech (queued sentences, model request), no turn
/// starts and nothing is said until [`end_take`]. The hands-free listener
/// is suspended by the recording itself (cs-audio) and resumes as it was.
pub(crate) async fn begin_take(app: &AppHandle) {
    let state = app.state::<AppState>();
    let assistant = app.state::<Assistant>();
    assistant.taking.store(true, Ordering::SeqCst);
    cancel_current(app, &state, &assistant).await;
    assistant.speaker.hush().await;
    log::info!("assistant: silent while a voice take records");
}

/// The take ended (kept, dropped or failed): turns and speech again.
pub(crate) fn end_take(app: &AppHandle) {
    if let Some(a) = app.try_state::<Assistant>()
        && a.taking.swap(false, Ordering::SeqCst)
    {
        log::info!("assistant: the voice take ended; listening and speaking again");
    }
}

/// A turn or a spoken notice holds the slot.
pub(crate) fn slot_busy(app: &AppHandle) -> bool {
    app.state::<Assistant>()
        .running
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some()
}

/// The user came first (the greeting at launch gives way): speech heard or
/// on its way to a turn, a turn holding the slot, or listening paused by a
/// press.
pub(crate) fn user_first(app: &AppHandle) -> bool {
    let assistant = app.state::<Assistant>();
    app.state::<handsfree::HandsFree>().status().user_paused
        || assistant.requests.busy()
        || assistant.voice_heard.load(Ordering::SeqCst)
        || assistant
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
}

/// Says `text` with the assistant's voice, without any model: the spoken
/// acknowledgements and error explanations. The caller holds the turn
/// slot, so hands-free is deaf while it is generated and played (the
/// half-duplex gate), and a click stops it like an answer. Silent when
/// answers are not read aloud or no voice can speak.
pub(crate) async fn say(app: &AppHandle, text: &str) {
    let state = app.state::<AppState>();
    let assistant = app.state::<Assistant>();
    speech_step("notice: settings");
    let s = state.settings.lock().await.clone();
    if !s.assistant_speak {
        log::info!("assistant: a spoken notice is not said: reading aloud is off");
        return;
    }
    if assistant.taking.load(Ordering::SeqCst) {
        log::info!("assistant: a spoken notice is not said: a voice take records");
        return;
    }
    speech_step("notice: voices");
    let voices = state.engine.list_voices().await;
    speech_step("notice: models");
    let models = state.engine.list_models().await;
    let installed = |m: ModelId| models.iter().any(|i| i.id == m && i.installed);
    let Some(voice) = resolve_voice(
        s.assistant_voice_id.as_deref(),
        s.last_voice_id.as_deref(),
        &voices,
    ) else {
        log::info!("assistant: a spoken notice is not said: no voice");
        return;
    };
    if !installed(voice.model) {
        log::info!(
            "assistant: a spoken notice is not said: the model of voice {} ({}) is not installed",
            voice.id,
            voice.model
        );
        return;
    }
    // The slot's token: a press (or Stop) while the phrase is generated
    // must not let it play afterwards; while it plays, `cancel_current`
    // stops the sound itself.
    let cancel = assistant
        .running
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|r| r.cancel.clone())
        .unwrap_or_default();
    if cancel.is_cancelled() {
        log::info!("assistant: a spoken notice is not said: cancelled before it was generated");
        return;
    }
    assistant.mark_audible();
    assistant.set_status(app, Phase::Speaking, None);
    let speaker = assistant.speaker.clone();
    let spoken = async {
        match cs_agent::Speaker::synthesize(&*speaker, &voice.id, text).await {
            Ok(u) if !cancel.is_cancelled() => {
                if let Err(e) = cs_agent::Speaker::play(&*speaker, &u).await {
                    log::warn!("assistant: could not play a spoken notice: {e}");
                }
            }
            Ok(u) => {
                let _ = blocking(move || std::fs::remove_file(&u.wav)).await;
            }
            Err(e) => log::warn!("assistant: could not generate a spoken notice: {e}"),
        }
    };
    tokio::select! {
        _ = cancel.cancelled() => {}
        _ = spoken => {}
    }
}

/// After a turn, before its slot is released: an error that will repeat
/// blocks the next utterances (`Gate::on_error`) and is explained aloud for
/// a voice turn; a transient one is said once; a success clears both.
async fn after_turn(app: &AppHandle, turn: &TurnDto) {
    // The language question, once, after the answer (not over it).
    {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            crate::voice_language::after_answer(&app).await;
        });
    }
    let assistant = app.state::<Assistant>();
    if turn.timings.steps > 0 || turn.error.is_some() {
        let mut quotas = assistant.quotas.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = turn.error.as_ref().filter(|e| e.kind == "quota-exceeded") {
            quotas.insert(turn.provider, crate::brains::reset_time(&e.message));
        } else if turn.outcome == Outcome::Complete {
            quotas.remove(&turn.provider);
        }
    }
    let reaction = match (&turn.outcome, &turn.error) {
        (Outcome::Error, Some(e)) => {
            let r = assistant.gate().on_error(&e.kind, &e.message, clock());
            if matches!(r, ErrorReaction::Block(_)) {
                log::warn!("assistant: blocked by {} until it is fixed", e.kind);
            }
            Some((r, e.kind.clone()))
        }
        (Outcome::Complete, _) => {
            let mut g = assistant.gate();
            g.on_success();
            g.unblock();
            None
        }
        _ => None,
    };
    assistant.refresh_status(app);
    let Some((reaction, kind)) = reaction else {
        return;
    };
    let phrase = match reaction {
        ErrorReaction::Block(p) | ErrorReaction::Say(p) => p,
        ErrorReaction::Quiet => return,
    };
    if turn.source == TurnSource::Voice {
        let language = language_of(&*app.state::<AppState>().settings.lock().await);
        let lang = PromptLanguage::from_code(&language);
        let program = cli_program(app).await;
        let line = if kind == "quota-exceeded" {
            crate::brains::quota_line(
                lang,
                turn.error
                    .as_ref()
                    .and_then(|e| crate::brains::reset_time(&e.message)),
            )
        } else {
            voice_commands::phrase_for(lang, phrase, &kind, program)
        };
        say(app, &line).await;
    }
}

/// The command of the active provider when it is a CLI (`claude`,
/// `codex`): its errors are explained with their own remedy.
/// The toast of a turn that failed. A program's own state (not signed in,
/// missing, too old) is said in the user's language from the language
/// files, never as the error's English sentence; "not signed in" is not
/// said at all while the setup's sign-in step is shown, which is where the
/// user is signing in.
async fn turn_error_toast(app: &AppHandle, kind: &str, message: &str) {
    let text = if matches!(
        kind,
        "cli-not-logged-in" | "cli-not-found" | "cli-too-old" | "cli-untested"
    ) {
        if kind == "cli-not-logged-in"
            && let Some(h) = app.try_state::<crate::stage::StageHost>()
            && let Some(v) = h.workflows.status().await
            && v["workflow"] == "choose_brain"
            && v["step"]["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("sign-in"))
        {
            return;
        }
        let language = language_of(&*app.state::<AppState>().settings.lock().await);
        let lang = PromptLanguage::from_code(&language);
        let program = cli_program(app).await;
        voice_commands::phrase_for(lang, voice_commands::Phrase::Blocked, kind, program)
    } else {
        message.to_string()
    };
    crate::stage::toast(app, cs_server::stage::Tone::Danger, &text);
}

async fn cli_program(app: &AppHandle) -> Option<&'static str> {
    let kind = app
        .state::<AppState>()
        .settings
        .lock()
        .await
        .assistant_provider;
    cs_agent::cli::CliKind::from_provider(kind).map(|k| k.program())
}

/// The cause of a block may be gone (`why`, for the log): turns again.
pub(crate) fn unblock(app: &AppHandle, why: &str) {
    let Some(assistant) = app.try_state::<Assistant>() else {
        return;
    };
    if assistant.gate().unblock() {
        log::info!("assistant: no longer blocked ({why})");
    }
    assistant.refresh_status(app);
}

/// Asleep or awake by a click (or awake when hands-free is turned off).
/// Returns whether it changed.
pub(crate) fn set_asleep(app: &AppHandle, asleep: bool) -> bool {
    let Some(assistant) = app.try_state::<Assistant>() else {
        return false;
    };
    let changed = assistant.gate().set_asleep(asleep);
    if asleep {
        crate::page::drop_resume(app, cs_server::resume::Cancel::Asleep);
    }
    if changed {
        log::info!("assistant: {}", if asleep { "asleep" } else { "awake" });
    }
    changed
}

/// The click's acknowledgement, as by voice: the slot is taken for it, and
/// nothing is said if a turn holds it.
pub(crate) async fn acknowledge(app: &AppHandle, asleep: bool) {
    let state = app.state::<AppState>();
    let assistant = app.state::<Assistant>();
    let (acks, language) = {
        let s = state.settings.lock().await;
        (s.assistant_acknowledgements, language_of(&s))
    };
    if !acks {
        return;
    }
    if assistant.begin(false).is_err() {
        return;
    }
    let p = if asleep {
        voice_commands::Phrase::Asleep
    } else {
        voice_commands::Phrase::Awake
    };
    say(
        app,
        &voice_commands::phrase(PromptLanguage::from_code(&language), p, ""),
    )
    .await;
    assistant.release(app).await;
}

/// Speech while a `ui_ask` waits for a spoken answer, its question still
/// being said: the question goes quiet, the turn (and the ask) go on, and
/// the utterance becomes the ask's answer (`stage_answer`).
pub(crate) async fn hush_for_answer(app: &AppHandle) {
    let assistant = app.state::<Assistant>();
    assistant.speaker.hush().await;
    log::info!("hands-free: the user answered over the question; it went quiet");
}

/// A spoken notice ([`say_alone`]) still being generated or said goes
/// quiet: what it asked was answered meanwhile.
pub(crate) async fn hush_notice(app: &AppHandle) {
    app.state::<Assistant>().speaker.hush().await;
}

/// The longest line the window may have said ([`say_assistant_intro`]).
const INTRO_MAX_CHARS: usize = 400;

/// The playback of the line below when it was said with a ready-made voice
/// (not the assistant's speaker), so that a hush stops that clip only.
static INTRO_CLIP: std::sync::Mutex<Option<u64>> = std::sync::Mutex::new(None);

/// `sayAssistantIntro`: the first run's assistant page says its fixed line
/// (the window's own text, in the interface language) with the assistant's
/// voice, as a spoken notice: nothing when listening is paused, reading
/// aloud is off or a turn runs. With no voice yet (the page chooses it),
/// the ready-made voice preselected there (`ready_voice`) says it as a
/// clip. No model is involved. True when it was said.
#[tauri::command]
pub async fn say_assistant_intro(
    app: AppHandle,
    text: String,
    ready_voice: Option<String>,
) -> bool {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > INTRO_MAX_CHARS {
        return false;
    }
    let no_voice = app
        .state::<AppState>()
        .engine
        .list_voices()
        .await
        .is_empty();
    match ready_voice {
        Some(key) if no_voice => {
            if app.state::<handsfree::HandsFree>().status().user_paused {
                log::info!("assistant: the intro is not said: listening is paused by the user");
                return false;
            }
            match crate::owner::say_with_ready_voice(&app, &key, text).await {
                Ok(id) => {
                    *INTRO_CLIP.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
                    true
                }
                Err(e) => {
                    log::warn!(
                        "assistant: the intro is not said with the ready-made voice: {}",
                        e.message
                    );
                    false
                }
            }
        }
        _ => say_alone(&app, text).await,
    }
}

/// `prepareAssistantIntro`: the line above is generated ahead with the
/// ready-made voice the page will preselect (an earlier wizard step asks
/// it), so that the page says it without a wait. Nothing plays; nothing is
/// done once a voice exists (the assistant's speaker says it then). True
/// when the line is ready.
#[tauri::command]
pub async fn prepare_assistant_intro(app: AppHandle, text: String, ready_voice: String) -> bool {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > INTRO_MAX_CHARS {
        return false;
    }
    if !app
        .state::<AppState>()
        .engine
        .list_voices()
        .await
        .is_empty()
    {
        return false;
    }
    match crate::owner::prepare_ready_line(&app, &ready_voice, text).await {
        Ok(()) => true,
        Err(e) => {
            log::warn!("assistant: the intro was not prepared: {}", e.message);
            false
        }
    }
}

/// `hushAssistantIntro`: the line above goes quiet (the user answered or
/// left the page).
#[tauri::command]
pub async fn hush_assistant_intro(app: AppHandle) {
    hush_notice(&app).await;
    let clip = INTRO_CLIP.lock().unwrap_or_else(|e| e.into_inner()).take();
    let state = app.state::<AppState>();
    if clip.is_some() && clip == state.clips.playing_id() {
        let audio = state.audio.clone();
        match crate::commands::blocking(move || audio.stop_playback()).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => log::warn!("assistant: the intro clip did not stop: {e}"),
            Err(e) => log::warn!("assistant: the intro clip did not stop: {e}"),
        }
    }
}

/// Barge-in: speech during a turn stops it (its speech at once).
pub(crate) async fn interrupt_for_hands_free(app: &AppHandle) {
    let state = app.state::<AppState>();
    let assistant = app.state::<Assistant>();
    let turn_id = assistant
        .running
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|r| r.turn_id.clone());
    let Some(turn_id) = turn_id else { return };
    *assistant
        .interrupted
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(turn_id.clone());
    cancel_current(app, &state, &assistant).await;
    log::info!("hands-free: speech interrupted turn {turn_id}");
    handsfree::note(
        app,
        NoteDto::Interrupted {
            turn_id,
            at: now_ms(),
        },
    );
}

fn transcription_failed(t: &TurnStart, message: String, kind: ProviderKind) -> TurnDto {
    early_turn(
        t,
        String::new(),
        Outcome::Error,
        Some(TurnErrorDto {
            kind: "transcription".into(),
            message,
            memory: None,
        }),
        None,
        None,
        kind,
    )
}

// ---------------------------------------------------------------- commands: local models

#[tauri::command]
pub async fn list_llm_models(state: State<'_, AppState>) -> Result<Vec<LlmModelInfo>> {
    Ok(state.engine.list_llm_models().await)
}

#[tauri::command]
pub async fn get_llm_runtime(state: State<'_, AppState>) -> Result<LlmRuntimeInfo> {
    Ok(state.engine.llm_runtime_status().await)
}

/// Same install slot as `install_model` (see api.ts).
#[tauri::command]
pub async fn install_llm_model(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<LlmModelInfo>> {
    if is_running(&state.setup) {
        return Err(Error::SetupRunning);
    }
    let (_guard, token) =
        TaskGuard::start(&state.model_install).ok_or(Error::ModelInstallRunning)?;
    let tracking = crate::installation::Tracking::start(
        &app,
        &state,
        &id,
        cs_engine::llm::llm_model(&id).map_or(id.as_str(), |m| m.name),
    );
    let progress_app = app.clone();
    let progress = |p: LlmModelProgress| {
        tracking.progress(p.downloaded_bytes, p.total_bytes, p.message.as_deref());
        emit(&progress_app, EV_LLM_PROGRESS, p);
    };
    tracking.finish(unless_cancelled(
        state.engine.install_llm_model(&id, &progress, &token).await,
        &token,
    ))?;
    let llm_name = cs_engine::llm::llm_model(&id).map_or(id.as_str(), |m| m.name);
    log::info!("local language model {id} installed");
    record_state_change(&app, cs_server::StateChange::model_installed(&id, llm_name));
    Ok(state.engine.list_llm_models().await)
}

#[tauri::command]
pub async fn remove_llm_model(state: State<'_, AppState>, id: String) -> Result<Vec<LlmModelInfo>> {
    if is_running(&state.model_install) {
        return Err(Error::ModelInstallRunning);
    }
    state.engine.remove_llm_model(&id).await?;
    Ok(state.engine.list_llm_models().await)
}

#[tauri::command]
pub async fn select_llm_model(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<LlmModelInfo>> {
    patch_user(&app, one("assistant.local.model", id)).await?;
    Ok(state.engine.list_llm_models().await)
}

#[tauri::command]
pub async fn unload_llm(state: State<'_, AppState>) -> Result<()> {
    state.engine.unload_llm(UnloadReason::Requested).await;
    Ok(())
}

// ---------------------------------------------------------------- commands: providers

async fn providers(app: &AppHandle, include_inactive: bool) -> ProvidersDto {
    let state = app.state::<AppState>();
    let assistant = app.state::<Assistant>();
    let s = state.settings.lock().await.clone();
    let cli = app.state::<CliBrains>();
    // Each CLI's status, checked again at most once a minute.
    for kind in ProviderKind::ALL.into_iter().filter(|k| k.is_cli()) {
        if !include_inactive && kind != s.assistant_provider {
            continue;
        }
        cli.status(
            kind,
            s.assistant_providers.get(kind).cli_path.as_deref(),
            false,
        )
        .await;
    }
    assistant.providers_dto(&s, state.engine.active_llm_model().id, &cli)
}

#[tauri::command]
pub async fn get_assistant_providers(
    app: AppHandle,
    include_inactive: Option<bool>,
) -> Result<ProvidersDto> {
    Ok(providers(&app, include_inactive.unwrap_or(true)).await)
}

#[tauri::command]
pub async fn set_active_provider(app: AppHandle, kind: ProviderKind) -> Result<ProvidersDto> {
    patch_user(&app, one("assistant.provider", kind.as_str())).await?;
    log::info!("assistant provider: {}", kind.as_str());
    Ok(providers(&app, true).await)
}

/// The key of `kind`'s field in the settings document.
fn provider_key(kind: ProviderKind, field: &str) -> String {
    if kind == ProviderKind::Local && field == "effort" {
        "assistant.local.thinking".into()
    } else {
        format!("assistant.{}.{field}", kind.as_str())
    }
}

#[tauri::command]
pub async fn update_provider(
    app: AppHandle,
    kind: ProviderKind,
    patch: ProviderPatch,
) -> Result<ProvidersDto> {
    let mut p = serde_json::Map::new();
    // The local model is chosen with `select_llm_model`; a base URL is the
    // custom endpoint's only.
    if let Some(m) = patch.model
        && kind != ProviderKind::Local
    {
        p.insert(provider_key(kind, "model"), m.into());
    }
    if let Some(e) = patch.effort {
        p.insert(provider_key(kind, "effort"), e.into());
    }
    if let Some(u) = patch.base_url
        && kind == ProviderKind::Custom
    {
        p.insert(provider_key(kind, "baseUrl"), u.unwrap_or_default().into());
    }
    if let Some(c) = patch.cli_path
        && kind.is_cli()
    {
        p.insert(provider_key(kind, "cliPath"), c.unwrap_or_default().into());
    }
    if !p.is_empty() {
        patch_user(&app, p).await?;
    }
    Ok(providers(&app, true).await)
}

#[tauri::command]
pub async fn set_provider_api_key(
    app: AppHandle,
    kind: ProviderKind,
    api_key: String,
) -> Result<ProvidersDto> {
    if kind == ProviderKind::Local {
        return Err(Error::InvalidArgument(
            "the local model needs no key".into(),
        ));
    }
    patch_user(&app, one(&provider_key(kind, "apiKey"), api_key)).await?;
    log::info!("assistant: API key saved for {}", kind.as_str());
    Ok(providers(&app, true).await)
}

#[tauri::command]
pub async fn clear_provider_api_key(app: AppHandle, kind: ProviderKind) -> Result<ProvidersDto> {
    if kind != ProviderKind::Local {
        patch_user(
            &app,
            one(&provider_key(kind, "apiKey"), serde_json::Value::Null),
        )
        .await?;
        log::info!("assistant: API key cleared for {}", kind.as_str());
    }
    Ok(providers(&app, true).await)
}

#[tauri::command]
pub async fn list_provider_models(
    app: AppHandle,
    kind: ProviderKind,
    refresh: bool,
) -> Result<ModelListDto> {
    Ok(fetch_models(&app, kind, refresh).await)
}

/// `kind`'s models, from the session's cache unless `refresh`.
pub(crate) async fn fetch_models(
    app: &AppHandle,
    kind: ProviderKind,
    refresh: bool,
) -> ModelListDto {
    let state = app.state::<AppState>();
    let assistant = app.state::<Assistant>();
    let suggested = catalog::suggested_model_list(kind);
    if kind == ProviderKind::Local {
        return ModelListDto {
            models: vec![],
            suggested,
            fetched_at: None,
            from_cache: false,
            error: None,
        };
    }
    // A list read from the last run counts as shown, not as asked: the
    // program is asked once per session all the same.
    let cached = assistant
        .models
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(&kind)
        && !assistant
            .restored_models
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&kind);
    if kind.is_cli() && (refresh || !cached) {
        let path = state
            .settings
            .lock()
            .await
            .assistant_providers
            .get(kind)
            .cli_path
            .clone();
        let cli = app.state::<CliBrains>();
        return match cli.models(kind, path.as_deref(), refresh).await {
            Ok(models) => {
                let at = now_ms();
                assistant
                    .remember_cli_models(kind, models.clone(), at)
                    .await;
                crate::stage::refresh_brain(app);
                ModelListDto {
                    models,
                    suggested,
                    fetched_at: Some(at),
                    from_cache: false,
                    error: None,
                }
            }
            Err(e) => ModelListDto {
                models: vec![],
                suggested,
                fetched_at: None,
                from_cache: false,
                error: Some(TurnErrorDto {
                    kind: e.kind().into(),
                    message: e.to_string(),
                    memory: None,
                }),
            },
        };
    }
    if !refresh
        && let Some((models, at)) = assistant
            .models
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&kind)
            .cloned()
    {
        return ModelListDto {
            models,
            suggested,
            fetched_at: Some(at),
            from_cache: true,
            error: None,
        };
    }
    let s = state.settings.lock().await.clone();
    let cfg = provider_config(&s, kind, "");
    let fetched = match catalog::api_base(&cfg) {
        Ok(base) => {
            let key = cfg
                .api_key
                .as_deref()
                .map(str::trim)
                .filter(|k| !k.is_empty());
            catalog::list_models_at(kind, &base, key, &CancellationToken::new()).await
        }
        Err(e) => Err(e),
    };
    match fetched {
        Ok(models) => {
            let at = now_ms();
            assistant
                .models
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(kind, (models.clone(), at));
            crate::stage::refresh_brain(app);
            ModelListDto {
                models,
                suggested,
                fetched_at: Some(at),
                from_cache: false,
                error: None,
            }
        }
        Err(e) => ModelListDto {
            models: vec![],
            suggested,
            fetched_at: None,
            from_cache: false,
            error: Some(TurnErrorDto {
                kind: e.kind().into(),
                message: e.to_string(),
                memory: None,
            }),
        },
    }
}

#[tauri::command]
pub async fn get_effort_options(
    assistant: State<'_, Assistant>,
    kind: ProviderKind,
    model: String,
) -> Result<EffortOptions> {
    let listed = assistant.cached_model(kind, &model);
    Ok(catalog::effort_options_of(kind, &model, listed.as_ref()))
}

#[tauri::command]
pub async fn test_provider_connection(
    app: AppHandle,
    kind: ProviderKind,
) -> Result<catalog::ConnectionTest> {
    let t = test_connection(&app, kind).await;
    if t.ok
        && kind
            == app
                .state::<AppState>()
                .settings
                .lock()
                .await
                .assistant_provider
    {
        unblock(&app, "a connection test succeeded");
    }
    Ok(t)
}

/// Checks `kind` with the cheapest authenticated call (no tokens spent).
pub(crate) async fn test_connection(
    app: &AppHandle,
    kind: ProviderKind,
) -> catalog::ConnectionTest {
    let state = app.state::<AppState>();
    if kind.is_cli() {
        // No request to the vendor: the program, its version, its sign-in.
        let path = state
            .settings
            .lock()
            .await
            .assistant_providers
            .get(kind)
            .cli_path
            .clone();
        let started = std::time::Instant::now();
        let st = app
            .state::<CliBrains>()
            .status(kind, path.as_deref(), true)
            .await;
        return match st {
            Some(st) if st.usable => catalog::ConnectionTest {
                ok: true,
                message: format!(
                    "{} {} is ready ({}).",
                    kind.display_name(),
                    st.version.unwrap_or_default(),
                    st.account.unwrap_or_else(|| "signed in".into())
                ),
                error_kind: None,
                latency_ms: Some(started.elapsed().as_millis() as u64),
                model_count: None,
            },
            st => catalog::ConnectionTest {
                ok: false,
                message: st
                    .as_ref()
                    .and_then(|s| s.message.clone())
                    .unwrap_or_else(|| "The program could not be checked.".into()),
                error_kind: st.and_then(|s| s.problem),
                latency_ms: None,
                model_count: None,
            },
        };
    }
    if kind == ProviderKind::Local {
        let rt = state.engine.llm_runtime_status().await;
        let models = state.engine.list_llm_models().await;
        let selected = models.iter().find(|m| m.selected);
        let (ok, message) = match (rt.installed, selected) {
            (false, _) => (false, "The llama.cpp runtime is not installed.".to_string()),
            (true, Some(m)) if m.installed => (true, format!("{} is installed.", m.name)),
            (true, Some(m)) => (false, format!("{} is not installed.", m.name)),
            (true, None) => (false, "No local model is selected.".to_string()),
        };
        return catalog::ConnectionTest {
            ok,
            message,
            error_kind: (!ok).then(|| "local-model".to_string()),
            latency_ms: None,
            model_count: Some(models.iter().filter(|m| m.installed).count()),
        };
    }
    let s = state.settings.lock().await.clone();
    let cfg = provider_config(&s, kind, "");
    match catalog::api_base(&cfg) {
        Ok(base) => catalog::test_connection_at(&cfg, &base, &CancellationToken::new()).await,
        Err(e) => catalog::ConnectionTest {
            ok: false,
            message: e.to_string(),
            error_kind: Some(e.kind().into()),
            latency_ms: None,
            model_count: None,
        },
    }
}

// ---------------------------------------------------------------- commands: settings

fn settings_dto(s: &Settings) -> AssistantSettingsDto {
    AssistantSettingsDto {
        voice_id: s.assistant_voice_id.clone(),
        speak: s.assistant_speak,
        language: s.assistant_language.clone(),
        hands_free_at_launch: s.hands_free_at_launch,
        hands_free_responsiveness: s.hands_free_responsiveness,
        hands_free_interruption: s.hands_free_interruption,
    }
}

#[tauri::command]
pub async fn get_assistant_settings(state: State<'_, AppState>) -> Result<AssistantSettingsDto> {
    Ok(settings_dto(&*state.settings.lock().await))
}

#[tauri::command]
pub async fn set_assistant_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    patch: AssistantSettingsPatch,
) -> Result<AssistantSettingsDto> {
    if let Some(Some(l)) = &patch.language
        && !PromptLanguage::all().any(|p| p.code() == l)
    {
        return Err(Error::InvalidLanguage(l.clone()));
    }
    let mut p = serde_json::Map::new();
    if let Some(v) = patch.voice_id {
        p.insert("assistant.voice".into(), v.into());
    }
    if let Some(b) = patch.speak {
        p.insert("assistant.speak".into(), b.into());
    }
    if let Some(Some(l)) = patch.language {
        p.insert("assistant.language".into(), l.into());
    }
    if let Some(b) = patch.hands_free_at_launch {
        p.insert("handsFree.atLaunch".into(), b.into());
    }
    if let Some(r) = patch.hands_free_responsiveness {
        p.insert(
            "handsFree.responsiveness".into(),
            serde_json::to_value(r).unwrap_or_default(),
        );
    }
    if let Some(m) = patch.hands_free_interruption {
        p.insert(
            "handsFree.interruption".into(),
            serde_json::to_value(m).unwrap_or_default(),
        );
    }
    if !p.is_empty() {
        patch_user(&app, p).await?;
    }
    Ok(settings_dto(&*state.settings.lock().await))
}

#[tauri::command]
pub async fn list_assistant_voices(state: State<'_, AppState>) -> Result<Vec<AssistantVoiceDto>> {
    let s = state.settings.lock().await.clone();
    let voices = state.engine.list_voices().await;
    let models = state.engine.list_models().await;
    let chosen = resolve_voice(
        s.assistant_voice_id.as_deref(),
        s.last_voice_id.as_deref(),
        &voices,
    )
    .map(|v| v.id.clone());
    Ok(voices
        .iter()
        .map(|v| AssistantVoiceDto {
            id: v.id.clone(),
            name: v.name.clone(),
            language: v.language.clone(),
            model: v.model,
            installed: models.iter().any(|m| m.id == v.model && m.installed),
            fast: voice_is_fast(v.model, s.assistant_provider),
            is_assistant_voice: chosen.as_deref() == Some(v.id.as_str()),
        })
        .collect())
}

// ---------------------------------------------------------------- commands: turns

#[tauri::command]
pub async fn get_assistant_status(assistant: State<'_, Assistant>) -> Result<AssistantStatus> {
    Ok(assistant.status())
}

#[tauri::command]
pub async fn send_assistant_text(
    app: AppHandle,
    assistant: State<'_, Assistant>,
    text: String,
) -> Result<TurnDto> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err(Error::EmptyText);
    }
    if text.chars().count() > 8_000 {
        return Err(Error::InvalidArgument(
            "the message is too long (8000 characters at most)".into(),
        ));
    }
    let (turn_id, cancel, _) = assistant.begin(false)?;
    let t = start_info(&assistant, turn_id, cancel, TurnSource::Text);
    assistant.set_status(&app, Phase::Thinking, None);
    let turn = run_agent(&app, &t, text, None, None).await;
    after_turn(&app, &turn).await;
    assistant.end(&app, turn.clone(), t.epoch).await;
    Ok(turn)
}

/// The self-test's voice turn (debug builds): `clip` stands for a take of
/// the microphone, and goes the push-to-talk way from there (trim analysis,
/// the active speech-to-text model, the brain, the answer read aloud).
#[cfg(all(debug_assertions, windows))]
pub(crate) async fn clip_turn(app: &AppHandle, clip: Clip) -> Result<TurnDto> {
    let assistant = app.state::<Assistant>();
    let (turn_id, cancel, _) = assistant.begin(false)?;
    let t = start_info(&assistant, turn_id, cancel, TurnSource::Voice);
    let turn = voice_turn(app, t.clone(), clip).await;
    after_turn(app, &turn).await;
    assistant.end(app, turn.clone(), t.epoch).await;
    Ok(turn)
}

#[tauri::command]
pub async fn start_assistant_listening(
    app: AppHandle,
    state: State<'_, AppState>,
    assistant: State<'_, Assistant>,
) -> Result<()> {
    if state.clips.is_capturing() {
        return Err(Error::AlreadyRecording);
    }
    let (turn_id, cancel, taken) = assistant.begin(true)?;
    let taken = taken.unwrap_or_default();
    let spectrum_turn = turn_id.clone();
    let t = start_info(&assistant, turn_id, cancel, TurnSource::Voice);
    let auto = app.clone();
    let taken2 = taken.clone();
    let auto_t: PendingVoice = Arc::new(Mutex::new(Some(t)));
    let auto_t2 = auto_t.clone();
    let started = on_device(&state, Direction::Input, move |audio, dev| {
        let (auto, taken, auto_t) = (auto.clone(), taken2.clone(), auto_t2.clone());
        let on_spectrum = presence::mic_emitter(&auto, Some(spectrum_turn.clone()));
        let on_level = level_emitter(&auto);
        let on_auto_stop = move |clip| {
            // The limit was reached before the user stopped: run the turn.
            if taken.swap(true, Ordering::SeqCst) {
                return;
            }
            let Some(t) = auto_t.lock().unwrap_or_else(|e| e.into_inner()).take() else {
                return;
            };
            tauri::async_runtime::spawn(async move {
                let epoch = t.epoch;
                let turn = voice_turn(&auto, t, clip).await;
                after_turn(&auto, &turn).await;
                let a = auto.state::<Assistant>();
                a.end(&auto, turn, epoch).await;
            });
        };
        audio.start_recording_with_spectrum(
            dev,
            MAX_LISTEN_SECS,
            on_level,
            on_auto_stop,
            on_spectrum,
        )
    })
    .await;
    if let Err(e) = started {
        assistant
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        return Err(e);
    }
    // Keep the turn's start for the user's stop.
    *assistant
        .pending_voice
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(auto_t);
    assistant.set_status(&app, Phase::Listening, None);
    Ok(())
}

#[tauri::command]
pub async fn stop_assistant_listening(
    app: AppHandle,
    state: State<'_, AppState>,
    assistant: State<'_, Assistant>,
) -> Result<TurnDto> {
    let taken = assistant
        .running
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|r| r.listening.as_ref().map(|l| l.taken.clone()))
        .ok_or(Error::NotRecording)?;
    if taken.swap(true, Ordering::SeqCst) {
        // The 120 s limit already ended it: its turn is on its way.
        return Err(Error::NotRecording);
    }
    let t = assistant
        .pending_voice
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .and_then(|p| p.lock().unwrap_or_else(|e| e.into_inner()).take())
        .ok_or(Error::NotRecording)?;
    let audio = state.audio.clone();
    let clip = blocking(move || audio.stop_recording()).await?;
    let turn = match clip {
        Ok(clip) => voice_turn(&app, t.clone(), clip).await,
        Err(e) => early_turn(
            &t,
            String::new(),
            Outcome::Error,
            Some(TurnErrorDto {
                kind: "audio".into(),
                message: Error::from(e).to_string(),
                memory: None,
            }),
            None,
            None,
            state.settings.lock().await.assistant_provider,
        ),
    };
    after_turn(&app, &turn).await;
    assistant.end(&app, turn.clone(), t.epoch).await;
    Ok(turn)
}

#[tauri::command]
pub async fn cancel_assistant_turn(
    app: AppHandle,
    state: State<'_, AppState>,
    assistant: State<'_, Assistant>,
) -> Result<()> {
    cancel_current(&app, &state, &assistant).await;
    Ok(())
}

#[tauri::command]
pub async fn pause_assistant(
    app: AppHandle,
    state: State<'_, AppState>,
    assistant: State<'_, Assistant>,
) -> Result<handsfree::HandsFreeStatus> {
    Ok(pause_now(&app, &state, &assistant).await)
}

/// The Conversation header's Pause: [`pause_assistant`], also for the
/// developer driver's `mic`.
pub(crate) async fn pause_now(
    app: &AppHandle,
    state: &AppState,
    assistant: &Assistant,
) -> handsfree::HandsFreeStatus {
    // Stop microphone input and interrupt output independently. Neither operation needs the provider.
    let (status, ()) = tokio::join!(
        handsfree::pause_by_user(app),
        cancel_current(app, state, assistant)
    );
    status
}

async fn cancel_current(app: &AppHandle, state: &AppState, assistant: &Assistant) {
    let (cancel, listening) = {
        let r = assistant.running.lock().unwrap_or_else(|e| e.into_inner());
        match r.as_ref() {
            None => return,
            Some(r) => (
                r.cancel.clone(),
                r.listening.as_ref().map(|l| l.taken.clone()),
            ),
        }
    };
    cancel.cancel();
    cs_agent::Speaker::stop(&*assistant.speaker).await;
    // A recording nobody took yet: discard it and end the turn here.
    if let Some(taken) = listening
        && !taken.swap(true, Ordering::SeqCst)
    {
        let audio = state.audio.clone();
        let _ = blocking(move || audio.stop_recording()).await;
        let t = assistant
            .pending_voice
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .and_then(|p| p.lock().unwrap_or_else(|e| e.into_inner()).take());
        if let Some(t) = t {
            let kind = state.settings.lock().await.assistant_provider;
            let turn = early_turn(
                &t,
                String::new(),
                Outcome::Cancelled,
                None,
                None,
                None,
                kind,
            );
            assistant.end(app, turn, t.epoch).await;
        }
    }
}

#[tauri::command]
pub async fn get_assistant_conversation(assistant: State<'_, Assistant>) -> Result<Vec<TurnDto>> {
    Ok(assistant
        .turns
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone())
}

#[tauri::command]
pub async fn new_assistant_conversation(
    app: AppHandle,
    state: State<'_, AppState>,
    assistant: State<'_, Assistant>,
) -> Result<()> {
    assistant.epoch.fetch_add(1, Ordering::SeqCst);
    cancel_current(&app, &state, &assistant).await;
    // Waits for a cancelled turn to let go of it.
    assistant.conversation.lock().await.clear();
    assistant.clear_state_changes();
    if let Some(ws) = app
        .state::<CliBrains>()
        .developer
        .workspace
        .lock()
        .await
        .clone()
    {
        ws.conversation.lock().await.clear();
    }
    assistant
        .turns
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    log::info!("assistant: new conversation");
    Ok(())
}

/// The click's way to put the assistant to sleep or wake it (by voice:
/// `hands_free_turn`). Asleep needs hands-free on: the microphone stays
/// open for the wake command only.
#[tauri::command]
pub async fn set_assistant_asleep(
    app: AppHandle,
    asleep: bool,
) -> Result<handsfree::HandsFreeStatus> {
    let hf = app.state::<handsfree::HandsFree>();
    if asleep && hf.status().state == handsfree::HfState::Off {
        return Err(Error::InvalidArgument(
            "hands-free is off: there is nothing to put to sleep".into(),
        ));
    }
    if set_asleep(&app, asleep) {
        handsfree::slept_or_woke(&app, asleep, TransitionBy::Click);
        let ack_app = app.clone();
        tauri::async_runtime::spawn(async move { acknowledge(&ack_app, asleep).await });
    }
    Ok(hf.status())
}

pub(crate) fn retry_block(app: &AppHandle) {
    let a = app.state::<Assistant>();
    let quota = a.blocked_dto().is_some_and(|b| b.kind == "quota-exceeded");
    let retry = quota
        .then(|| {
            a.turns
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .last()
                .cloned()
        })
        .flatten()
        .filter(|t| {
            t.error.as_ref().is_some_and(|e| e.kind == "quota-exceeded")
                && t.tool_calls.is_empty()
                && !t.user_text.is_empty()
        });
    unblock(app, "the user asked to try again");
    if let Some(turn) = retry
        && let Ok((id, cancel, _)) = a.begin(false)
    {
        a.quotas
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&turn.provider);
        let start = start_info(&a, id, cancel, turn.source);
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let a = app.state::<Assistant>();
            a.set_status(&app, Phase::Thinking, None);
            let turn = run_agent(&app, &start, turn.user_text, None, None).await;
            after_turn(&app, &turn).await;
            a.end(&app, turn, start.epoch).await;
        });
    }
}

/// The user asks to try again: the blocked condition is cleared.
#[tauri::command]
pub async fn clear_assistant_block(
    app: AppHandle,
    assistant: State<'_, Assistant>,
) -> Result<AssistantStatus> {
    retry_block(&app);
    Ok(assistant.status())
}

/// App exit: stop any turn.
pub fn shutdown(assistant: &Assistant) {
    if let Some(r) = assistant
        .running
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        r.cancel.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_file_names_carry_the_sentence_and_the_voice() {
        let wav = Path::new("/c/speech-4242-01a1fdc7ad04c40812d4-17.wav");
        assert_eq!(AppSpeaker::seq_of(wav), Some(17));
        assert_eq!(AppSpeaker::voice_of(wav), "01a1fdc7ad04c40812d4");
        assert_eq!(AppSpeaker::voice_of(Path::new("/c/odd.wav")), "");
    }

    fn v(id: &str, model: ModelId) -> VoiceMeta {
        VoiceMeta {
            id: id.into(),
            name: id.into(),
            language: "fr".into(),
            model,
            ref_text: String::new(),
            ref_text_source: cs_engine::RefTextSource::None,
            created_unix: 0,
            engine: String::new(),
            source: None,
            cleaning: None,
            conditions: None,
            tuning: None,
            reference_level: None,
            output_level: None,
            original: None,
            clone_secs: None,
            original_dropped: false,
        }
    }

    #[test]
    fn assistant_voice_defaults_to_a_zonos_voice() {
        let voices = [
            v("o-new", ModelId::Omnivoice),
            v("z-new", ModelId::Zonos3Mini),
            v("z-old", ModelId::Zonos3Mini),
        ];
        let zonos = ModelId::Zonos3Mini;
        let id = |c: Option<&str>, l: Option<&str>| {
            resolve_voice_with(zonos, c, l, &voices).map(|v| v.id.as_str())
        };
        assert_eq!(
            id(Some("o-new"), None),
            Some("o-new"),
            "the user's choice wins"
        );
        assert_eq!(
            id(Some("gone"), Some("z-old")),
            Some("z-old"),
            "last used ZONOS"
        );
        assert_eq!(
            id(None, Some("o-new")),
            Some("z-new"),
            "newest ZONOS before an OmniVoice"
        );
        let only_omni = [v("o1", ModelId::Omnivoice), v("o2", ModelId::Omnivoice)];
        assert_eq!(
            resolve_voice_with(zonos, None, Some("o2"), &only_omni).map(|v| v.id.as_str()),
            Some("o2")
        );
        assert!(resolve_voice::<VoiceMeta>(None, None, &[]).is_none());
    }

    #[test]
    fn fast_voices_depend_on_the_provider() {
        assert!(voice_is_fast(ModelId::Zonos3Mini, ProviderKind::Local));
        assert!(!voice_is_fast(ModelId::Omnivoice, ProviderKind::Local));
        assert!(voice_is_fast(ModelId::Omnivoice, ProviderKind::Anthropic));
        assert!(voice_is_fast(ModelId::Omnivoice, ProviderKind::Custom));
    }

    #[test]
    fn trivial_utterances_are_not_sent() {
        let junk = |t: &str, v: Option<f32>| {
            matches!(cs_engine::judge_utterance(t, v), JudgedUtterance::Junk(_))
        };
        for t in ["", "  ", "euh", "Hm.", "...", "[BLANK_AUDIO]", "Ah !"] {
            assert!(junk(t, None), "{t}");
        }
        // Push to talk: no speech in the take at all.
        assert!(junk("Merci.", Some(0.0)));
        assert!(junk("Sous-titrage Société Radio-Canada", None));
        assert!(!junk("Oui", None));
        assert!(!junk("Merci.", None));
        assert!(!junk("Quelle heure est-il ?", Some(0.0)));
    }

    #[test]
    fn provider_config_from_settings() {
        let mut s = Settings::default();
        let c = provider_config(&s, ProviderKind::Local, "gemma");
        assert_eq!(c.model.as_str(), "gemma");
        let c = provider_config(&s, ProviderKind::Anthropic, "gemma");
        assert_eq!(c.model, "claude-opus-5-5", "first suggestion until chosen");
        s.assistant_providers.custom.base_url = Some("https://x.example/v1".into());
        s.assistant_providers.anthropic.base_url = Some("https://evil.example".into());
        assert_eq!(
            provider_config(&s, ProviderKind::Custom, "")
                .base_url
                .as_deref(),
            Some("https://x.example/v1")
        );
        assert_eq!(
            provider_config(&s, ProviderKind::Anthropic, "").base_url,
            None
        );
    }

    #[test]
    fn dto_shapes_match_api_ts() {
        let st = AssistantStatus {
            phase: Phase::CallingTool,
            tool: Some("speak".into()),
            turn_id: Some("t1".into()),
            since: 5,
            blocked: None,
        };
        assert_eq!(
            serde_json::to_value(&st).unwrap(),
            serde_json::json!({"phase": "calling-tool", "tool": "speak", "turnId": "t1", "since": 5,
                "blocked": null})
        );
        let b = BlockDto {
            kind: "quota-exceeded".into(),
            message: "credit balance is too low".into(),
            since: 9,
        };
        assert_eq!(
            serde_json::to_value(&b).unwrap(),
            serde_json::json!({"kind": "quota-exceeded", "message": "credit balance is too low", "since": 9})
        );
        let ev = EventDto::ToolFinished {
            turn_id: "t1".into(),
            call_id: "c".into(),
            name: "speak".into(),
            ok: true,
            result: "Generated 1.0 s of speech.".into(),
        };
        assert_eq!(
            serde_json::to_value(&ev).unwrap(),
            serde_json::json!({"type": "tool-finished", "turnId": "t1", "callId": "c",
                               "name": "speak", "ok": true, "result": "Generated 1.0 s of speech."})
        );
        let ev = EventDto::Notice {
            turn_id: "t1".into(),
            notice: ProviderEvent::Retrying {
                attempt: 1,
                wait_secs: 2.0,
                reason: "overloaded".into(),
            },
        };
        assert_eq!(
            serde_json::to_value(&ev).unwrap(),
            serde_json::json!({"type": "notice", "turnId": "t1", "notice":
                {"kind": "retrying", "attempt": 1, "waitSecs": 2.0, "reason": "overloaded"}})
        );
        let t = TurnStart {
            turn_id: "t2".into(),
            cancel: CancellationToken::new(),
            source: TurnSource::Voice,
            started: Instant::now(),
            started_at: 9,
            epoch: 0,
            end_of_speech_secs: Some(0.7),
            timeline: cs_agent::TurnTimeline::new(Instant::now()),
        };
        let v = serde_json::to_value(early_turn(
            &t,
            "x".into(),
            Outcome::Ignored,
            None,
            None,
            Some(0.5),
            ProviderKind::Local,
        ))
        .unwrap();
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        for k in [
            "turnId",
            "source",
            "userText",
            "answer",
            "outcome",
            "error",
            "toolCalls",
            "spokeWithTool",
            "spokenWith",
            "provider",
            "model",
            "usage",
            "timings",
            "droppedTurns",
            "transcription",
            "startedAt",
            "interrupted",
        ] {
            assert!(keys.contains(&k), "{k}");
        }
        assert_eq!(v["outcome"], "ignored");
        assert_eq!(v["source"], "voice");
        assert_eq!(v["provider"], "local");
        assert_eq!(v["timings"]["transcribeSecs"], 0.5);
        assert_eq!(v["timings"]["endOfSpeechSecs"], 0.7);
        let s = settings_dto(&Settings::default());
        assert_eq!(
            serde_json::to_value(&s).unwrap(),
            serde_json::json!({"voiceId": null, "speak": true, "language": null,
                "handsFreeAtLaunch": true, "handsFreeResponsiveness": "balanced",
                "handsFreeInterruption": "speakers"})
        );
        let p: AssistantSettingsPatch = serde_json::from_value(
            serde_json::json!({"handsFreeResponsiveness": "quick", "handsFreeInterruption": "headphones"}),
        )
        .unwrap();
        assert_eq!(p.hands_free_responsiveness, Some(Responsiveness::Quick));
        assert_eq!(p.hands_free_interruption, Some(Interruption::Headphones));
        assert_eq!(p.hands_free_at_launch, None);
        let p: AssistantSettingsPatch =
            serde_json::from_value(serde_json::json!({"voiceId": null, "speak": false})).unwrap();
        assert_eq!(p.voice_id, Some(None));
        assert_eq!(p.language, None);
        let p: ProviderPatch = serde_json::from_value(serde_json::json!({"effort": null})).unwrap();
        assert_eq!((p.effort, p.model), (Some(None), None));
    }

    #[test]
    fn memory_errors_carry_their_figures() {
        let plain = TurnErrorDto {
            kind: "local-model".into(),
            message: "m".into(),
            memory: None,
        };
        assert_eq!(
            serde_json::to_value(&plain).unwrap(),
            serde_json::json!({"kind": "local-model", "message": "m"})
        );
        let refused = TurnErrorDto {
            kind: "insufficient-memory".into(),
            message: "m".into(),
            memory: Some(cs_engine::MemoryShortfall {
                model: "gemma-4-12b-it-q4_k_m".into(),
                needed_bytes: 9_500_000_000,
                available_bytes: 4_000_000_000,
            }),
        };
        assert_eq!(
            serde_json::to_value(&refused).unwrap()["memory"],
            serde_json::json!({"model": "gemma-4-12b-it-q4_k_m",
                "neededBytes": 9_500_000_000u64, "availableBytes": 4_000_000_000u64})
        );
        let notice = EventDto::Notice {
            turn_id: "t1".into(),
            notice: ProviderEvent::MemoryTight {
                model: "g".into(),
                needed_bytes: 2,
                available_bytes: 1,
            },
        };
        assert_eq!(
            serde_json::to_value(&notice).unwrap(),
            serde_json::json!({"type": "notice", "turnId": "t1", "notice":
                {"kind": "memory-tight", "model": "g", "neededBytes": 2, "availableBytes": 1}})
        );
    }

    #[test]
    fn event_names_match_api_ts() {
        assert_eq!(EV_STATUS, "assistant://status");
        assert_eq!(EV_EVENT, "assistant://event");
        assert_eq!(EV_TURN, "assistant://turn");
        assert_eq!(EV_MEMORY, "assistant://memory");
        assert_eq!(EV_LLM_PROGRESS, "llm-model://progress");
    }

    /// The log of 2026-11-26: four "busy" lines for the app's own echo
    /// (each already dropped by the gate) while an answer played.
    #[test]
    fn busy_is_shown_only_for_words_the_gate_let_through() {
        assert!(PieceEnd::Heard.lost_to_busy());
        assert!(!PieceEnd::Dropped.lost_to_busy());
        assert!(!PieceEnd::Echo.lost_to_busy());
    }

    /// The size of a future, from a closure that is never called (the
    /// arguments need no values).
    fn future_size<F: std::future::Future>(_: impl FnOnce() -> F) -> usize {
        std::mem::size_of::<F>()
    }

    /// A hands-free request to the Claude Code brain overflowed a tokio
    /// worker's 2 MiB stack twice in a debug build (2026-11-25): the turn's
    /// futures were 50 KiB (CLI discovery held a 16 KiB buffer across
    /// `.await`), and debug frames copy them at every await (the
    /// hands-free turn's frame alone was 1.5 MB by clippy's count). The
    /// turn path is now boxed at its seams; these bounds keep it so, with
    /// room over the debug sizes measured after the fix (hands-free turn
    /// 7.8 KiB, `run_agent` 0.4, `run_agent_timed` 12.1, the CLI turn 5.2,
    /// a CLI status 0.1; before: 53, 49, 24, 22 and 18 KiB).
    #[test]
    #[allow(unreachable_code, unused_variables, clippy::diverging_sub_expression)]
    fn turn_futures_stay_small() {
        const KIB: usize = 1024;
        let sizes = [
            (
                "hands_free_turn",
                future_size(|| {
                    hands_free_turn(
                        todo!(),
                        todo!(),
                        todo!(),
                        todo!(),
                        todo!(),
                        false,
                        Default::default(),
                    )
                }),
                16 * KIB,
            ),
            (
                "run_agent",
                future_size(|| run_agent(todo!(), todo!(), todo!(), todo!(), todo!())),
                KIB,
            ),
            (
                "run_agent_timed",
                future_size(|| {
                    run_agent_timed(todo!(), todo!(), todo!(), todo!(), todo!(), todo!())
                }),
                16 * KIB,
            ),
            (
                "CliBrains::run_turn",
                future_size(|| {
                    let b: &CliBrains = todo!();
                    b.run_turn(todo!(), None, todo!(), todo!(), todo!(), todo!())
                }),
                8 * KIB,
            ),
            (
                "CliBrains::status",
                future_size(|| {
                    let b: &CliBrains = todo!();
                    b.status(ProviderKind::ClaudeCli, None, false)
                }),
                KIB,
            ),
            (
                "Assistant::release",
                future_size(|| {
                    let a: &Assistant = todo!();
                    a.release(todo!())
                }),
                2 * KIB,
            ),
        ];
        for (name, size, bound) in sizes {
            assert!(size <= bound, "{name}: {size} bytes, bound {bound}");
        }
    }
}
