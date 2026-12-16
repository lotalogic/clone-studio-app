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

//! `describe_runtime`: read-only runtime diagnostics offered to both the
//! in-app assistant and outside MCP clients through the same tool code.
//!
//! Exposes only sanitized facts: where loaded components run, recent turn
//! timings (last 5), recent speech-to-text runs (last 10), running and
//! recently finished heavy tasks, and machine memory / GPU / residency state.
//! Never paths, file names, URLs, secrets, voice or discussion names, tool
//! arguments, or spoken/transcribed text.

use cs_engine::runtime_diag::{
    ActiveTask, EngineRuntimeSnapshot, FinishedTask, GpuRuntime, LoadedComponent, ResidencyRuntime,
    SttRun, TaskKind, TaskOutcome,
};
use cs_lang::mt;
use rmcp::schemars::{self, JsonSchema};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::Mutex;

/// Maximum number of recent assistant turn timings kept in memory.
pub const MAX_RECENT_TURNS: usize = 5;

/// One loaded component and where it runs, as reported by its engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct LoadedComponentOut {
    /// Component role (`speech_to_text`, `voice`, `local_llm`, `separator`,
    /// `cleaner`, `diarizer`, `speaker_verification`, `voice_detector`).
    pub component: String,
    /// Catalogue or manifest model id.
    pub model_id: String,
    /// Runtime kind (`transcribe.cpp`, `audio.cpp`, `python-sidecar`,
    /// `zonos3-server`, `chatterbox-server`, `llama-server`, `tract-onnx`).
    pub engine: String,
    /// Device or backend reported at load time; omitted when unknown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Extra runtime detail when known (dtype, variant, GPU layer offload).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// One tool call inside an assistant turn: tool name and timings only (never
/// arguments or results).
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct TurnToolOut {
    pub name: String,
    pub at_secs: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secs: Option<f64>,
}

/// One recent assistant turn's timings, matching the `turn timing` log line
/// without any spoken/heard text, names, or tool arguments.
#[derive(Debug, Clone, Default, PartialEq, Serialize, JsonSchema)]
pub struct TurnTimingOut {
    /// `complete`, `interrupted`, `cancelled`, `error`, `step-limit`,
    /// `malformed`, `refused`, `ignored`, or `set aside`.
    pub outcome: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brain_provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brain_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brain_effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stt_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent_secs: Option<f64>,
    /// Time to spawn a CLI brain process (CLI brains only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spawn_secs: Option<f64>,
    /// Time to send the first HTTP model request (non-CLI brains).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_token_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_sentence_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_audio_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tts_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_secs: Option<f64>,
    pub requests: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<TurnToolOut>,
}

/// Bounded in-memory ring of the last [`MAX_RECENT_TURNS`] assistant turns.
#[derive(Default)]
pub struct TurnHistory(Mutex<VecDeque<TurnTimingOut>>);

impl TurnHistory {
    pub fn record(&self, mut entry: TurnTimingOut) {
        entry.stt_secs = entry.stt_secs.map(round2);
        entry.sent_secs = entry.sent_secs.map(round2);
        entry.spawn_secs = entry.spawn_secs.map(round2);
        entry.request_secs = entry.request_secs.map(round2);
        entry.first_token_secs = entry.first_token_secs.map(round2);
        entry.first_sentence_secs = entry.first_sentence_secs.map(round2);
        entry.first_audio_secs = entry.first_audio_secs.map(round2);
        entry.tts_secs = entry.tts_secs.map(round2);
        entry.end_secs = entry.end_secs.map(round2);
        for t in &mut entry.tools {
            t.at_secs = round2(t.at_secs);
            t.secs = t.secs.map(round2);
        }
        let mut ring = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if ring.len() >= MAX_RECENT_TURNS {
            ring.pop_front();
        }
        ring.push_back(entry);
    }

    pub fn recent(&self) -> Vec<TurnTimingOut> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }
}

/// One completed speech-to-text run (audio seconds, elapsed seconds, model id).
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct SttRunOut {
    pub model_id: String,
    pub audio_secs: f64,
    pub elapsed_secs: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

/// A heavy task running now.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ActiveTaskOut {
    /// `install`, `isolation`, `separation`, `generation`, or `clone`.
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<f32>,
    pub elapsed_secs: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

/// A recently finished heavy task.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct FinishedTaskOut {
    /// `install`, `isolation`, `separation`, `generation`, or `clone`.
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    /// `ok`, `cancelled`, or `failed`.
    pub outcome: String,
    pub duration_secs: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Compact English summary for the model (e.g. "separated 120 s of audio in 407 s on cpu").
    pub note: String,
}

/// Detected graphics adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct GpuOut {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used_bytes: Option<u64>,
}

/// State of the memory residency rule (which heavy component holds memory now).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ResidencyOut {
    /// Which heavy component holds the exclusive heavy-memory slot right now,
    /// e.g. `local_llm:<id>`, `voice:<id>`, `separator:<id>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heavy_holder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tts: Option<String>,
    pub tts_heavy: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub llm: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub separator: Option<String>,
}

/// Machine memory, detected GPU, and residency state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct MachineOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_memory_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available_memory_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu: Option<GpuOut>,
    pub residency: ResidencyOut,
}

/// Output of `describe_runtime`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, JsonSchema)]
pub struct RuntimeReport {
    /// Components currently loaded in memory and where each runs.
    pub loaded: Vec<LoadedComponentOut>,
    /// Last 5 assistant turns' timings (oldest first).
    pub recent_turns: Vec<TurnTimingOut>,
    /// Last 10 speech-to-text runs (oldest first).
    pub recent_stt: Vec<SttRunOut>,
    /// Heavy tasks running right now.
    pub active_tasks: Vec<ActiveTaskOut>,
    /// Recently finished heavy tasks (oldest first).
    pub recent_tasks: Vec<FinishedTaskOut>,
    /// Machine memory, GPU, and residency state.
    pub machine: MachineOut,
}

impl RuntimeReport {
    /// Builds the tool output from an engine runtime snapshot and the host's
    /// recent assistant turn timings.
    pub fn from_engine(snapshot: EngineRuntimeSnapshot, recent_turns: Vec<TurnTimingOut>) -> Self {
        Self {
            loaded: snapshot.components.into_iter().map(Into::into).collect(),
            recent_turns,
            recent_stt: snapshot.stt_runs.into_iter().map(Into::into).collect(),
            active_tasks: snapshot.active_tasks.into_iter().map(Into::into).collect(),
            recent_tasks: snapshot.recent_tasks.into_iter().map(Into::into).collect(),
            machine: MachineOut {
                total_memory_bytes: snapshot.machine.total_memory_bytes,
                available_memory_bytes: snapshot.machine.available_memory_bytes,
                gpu: snapshot.machine.gpu.map(Into::into),
                residency: snapshot.machine.residency.into(),
            },
        }
    }

    pub fn summary(&self) -> String {
        mt!(
            tools::describe_runtime::SUMMARY,
            loaded = self.loaded.len(),
            running = self.active_tasks.len(),
            turns = self.recent_turns.len(),
            stt = self.recent_stt.len()
        )
    }
}

impl From<LoadedComponent> for LoadedComponentOut {
    fn from(c: LoadedComponent) -> Self {
        Self {
            component: c.component,
            model_id: c.model_id,
            engine: c.engine,
            device: c.device,
            detail: c.detail,
        }
    }
}

impl From<SttRun> for SttRunOut {
    fn from(r: SttRun) -> Self {
        Self {
            model_id: r.model_id,
            audio_secs: round2(r.audio_secs),
            elapsed_secs: round2(r.elapsed_secs),
            load_secs: r.load_secs.map(round2),
            device: r.device,
        }
    }
}

impl From<ActiveTask> for ActiveTaskOut {
    fn from(t: ActiveTask) -> Self {
        Self {
            kind: t.kind.as_str().into(),
            model_id: t.model_id,
            phase: t.phase,
            progress: t.progress,
            elapsed_secs: round2(t.elapsed_secs),
            device: t.device,
        }
    }
}

impl From<FinishedTask> for FinishedTaskOut {
    fn from(t: FinishedTask) -> Self {
        let note = finished_note(&t);
        Self {
            kind: t.kind.as_str().into(),
            model_id: t.model_id,
            outcome: t.outcome.as_str().into(),
            duration_secs: round2(t.duration_secs),
            audio_secs: t.audio_secs.map(round2),
            device: t.device,
            note,
        }
    }
}

impl From<GpuRuntime> for GpuOut {
    fn from(g: GpuRuntime) -> Self {
        Self {
            name: g.name,
            memory_bytes: g.memory_bytes,
            used_bytes: g.used_bytes,
        }
    }
}

impl From<ResidencyRuntime> for ResidencyOut {
    fn from(r: ResidencyRuntime) -> Self {
        Self {
            heavy_holder: r.heavy_holder,
            tts: r.tts,
            tts_heavy: r.tts_heavy,
            llm: r.llm,
            separator: r.separator,
        }
    }
}

fn finished_note(t: &FinishedTask) -> String {
    let dur = fmt_secs(t.duration_secs);
    if t.outcome != TaskOutcome::Ok {
        return mt!(
            tools::describe_runtime::TASK_OUTCOME,
            kind = t.kind.as_str(),
            outcome = t.outcome.as_str(),
            duration = dur
        );
    }
    match (t.kind, t.audio_secs, t.device.as_deref()) {
        (TaskKind::Separation, Some(a), Some(dev)) => mt!(
            tools::describe_runtime::TASK_SEPARATED,
            audio = fmt_secs(a),
            duration = dur,
            device = dev
        ),
        (TaskKind::Separation, Some(a), None) => mt!(
            tools::describe_runtime::TASK_SEPARATED_NO_DEVICE,
            audio = fmt_secs(a),
            duration = dur
        ),
        (TaskKind::Generation, Some(a), Some(dev)) => mt!(
            tools::describe_runtime::TASK_GENERATED,
            audio = fmt_secs(a),
            duration = dur,
            device = dev
        ),
        (TaskKind::Generation, Some(a), None) => mt!(
            tools::describe_runtime::TASK_GENERATED_NO_DEVICE,
            audio = fmt_secs(a),
            duration = dur
        ),
        (_, _, Some(dev)) => mt!(
            tools::describe_runtime::TASK_DONE_DEVICE,
            kind = t.kind.as_str(),
            duration = dur,
            device = dev
        ),
        (_, _, None) => mt!(
            tools::describe_runtime::TASK_DONE,
            kind = t.kind.as_str(),
            duration = dur
        ),
    }
}

fn fmt_secs(s: f64) -> String {
    let r = round2(s);
    if (r - r.round()).abs() < 0.005 {
        format!("{}", r.round() as i64)
    } else if ((r * 10.0) - (r * 10.0).round()).abs() < 0.05 {
        format!("{r:.1}")
    } else {
        format!("{r:.2}")
    }
}

fn round2(v: f64) -> f64 {
    if v.is_finite() {
        (v * 100.0).round() / 100.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_engine::runtime_diag::MachineRuntime;

    #[test]
    fn turn_history_caps_at_five_and_rounds_seconds() {
        let hist = TurnHistory::default();
        for i in 1..=8u32 {
            hist.record(TurnTimingOut {
                outcome: "complete".into(),
                brain_provider: Some("claude-cli".into()),
                brain_model: Some(format!("model-{i}")),
                brain_effort: Some("low".into()),
                voice_model: Some("zonos3-mini".into()),
                stt_secs: Some(0.12345),
                sent_secs: Some(0.56789),
                spawn_secs: Some(0.98765),
                first_token_secs: Some(1.5),
                first_sentence_secs: Some(1.8),
                first_audio_secs: Some(2.3),
                tts_secs: Some(0.45),
                end_secs: Some(3.1),
                requests: 1,
                tools: vec![TurnToolOut {
                    name: "describe_models".into(),
                    at_secs: 1.1111,
                    secs: Some(0.0567),
                }],
                ..Default::default()
            });
        }
        let recent = hist.recent();
        assert_eq!(recent.len(), MAX_RECENT_TURNS);
        assert_eq!(recent[0].brain_model.as_deref(), Some("model-4"));
        assert_eq!(
            recent[MAX_RECENT_TURNS - 1].brain_model.as_deref(),
            Some("model-8")
        );
        assert_eq!(recent[0].stt_secs, Some(0.12));
        assert_eq!(recent[0].tools[0].secs, Some(0.06));
    }

    #[test]
    fn finished_separation_note_formats_compactly() {
        let out: FinishedTaskOut = FinishedTask {
            kind: TaskKind::Separation,
            model_id: Some("melband-roformer-vocals".into()),
            outcome: TaskOutcome::Ok,
            duration_secs: 407.0,
            audio_secs: Some(120.0),
            device: Some("cpu".into()),
        }
        .into();
        assert_eq!(out.note, "separated 120 s of audio in 407 s on cpu");
    }

    #[test]
    fn from_engine_maps_all_sections() {
        let snap = EngineRuntimeSnapshot {
            components: vec![LoadedComponent {
                component: "speech_to_text".into(),
                model_id: "whisper-large-v3-turbo-q5_0".into(),
                engine: "transcribe.cpp".into(),
                device: Some("Vulkan0".into()),
                detail: None,
            }],
            stt_runs: vec![SttRun {
                model_id: "whisper-large-v3-turbo-q5_0".into(),
                audio_secs: 4.2,
                elapsed_secs: 0.35,
                load_secs: None,
                device: Some("Vulkan0".into()),
            }],
            active_tasks: vec![ActiveTask {
                kind: TaskKind::Install,
                model_id: Some("kokoro".into()),
                phase: Some("downloading".into()),
                progress: Some(0.5),
                elapsed_secs: 12.3,
                device: None,
            }],
            recent_tasks: vec![FinishedTask {
                kind: TaskKind::Generation,
                model_id: Some("zonos3-mini".into()),
                outcome: TaskOutcome::Ok,
                duration_secs: 1.4,
                audio_secs: Some(3.0),
                device: Some("vulkan".into()),
            }],
            machine: MachineRuntime {
                total_memory_bytes: Some(16_000_000_000),
                available_memory_bytes: Some(8_000_000_000),
                gpu: Some(GpuRuntime {
                    name: "Example GPU".into(),
                    memory_bytes: Some(8_000_000_000),
                    used_bytes: Some(2_000_000_000),
                }),
                residency: ResidencyRuntime {
                    heavy_holder: Some("local_llm:gemma-4-12b-it-q4_k_m".into()),
                    tts: Some("zonos3-mini".into()),
                    tts_heavy: false,
                    llm: Some("gemma-4-12b-it-q4_k_m".into()),
                    separator: None,
                },
            },
        };
        let report = RuntimeReport::from_engine(snap, vec![]);
        assert_eq!(report.loaded.len(), 1);
        assert_eq!(report.loaded[0].device.as_deref(), Some("Vulkan0"));
        assert_eq!(report.recent_stt.len(), 1);
        assert_eq!(report.active_tasks.len(), 1);
        assert_eq!(
            report.recent_tasks[0].note,
            "generated 3 s of audio in 1.4 s on vulkan"
        );
        assert_eq!(
            report.machine.residency.heavy_holder.as_deref(),
            Some("local_llm:gemma-4-12b-it-q4_k_m")
        );
    }
}
