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

//! Sanitized runtime diagnostics owned by [`crate::Engine`]: where each
//! loaded component runs, recent speech-to-text runs, active and recently
//! finished heavy tasks, and machine memory / GPU / residency state.
//!
//! Privacy boundary: every type here holds only catalogue model ids, engine
//! and backend names, enum phases, durations, byte counts, and hardware
//! names. Never paths, file names, URLs, voice names, discussion names,
//! secrets, or spoken/transcribed text.

use serde::Serialize;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Bounded ring capacity for recent speech-to-text runs.
pub const MAX_RECENT_STT_RUNS: usize = 10;

/// Bounded ring capacity for recently finished heavy tasks.
pub const MAX_RECENT_TASKS: usize = 10;

/// One loaded component and where it runs, as reported by its own engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LoadedComponent {
    /// Role: `speech_to_text`, `voice`, `local_llm`, `separator`, `cleaner`,
    /// `diarizer`, `speaker_verification`, `voice_detector`.
    pub component: String,
    /// Catalogue or manifest id of the loaded model.
    pub model_id: String,
    /// Runtime kind (`transcribe.cpp`, `audio.cpp`, `python-sidecar`,
    /// `zonos3-server`, `chatterbox-server`, `llama-server`, `tract-onnx`).
    pub engine: String,
    /// Device or backend as reported at load time (`Vulkan0`, `CPU`, `cuda`,
    /// `mps`, `vulkan`, `metal`, `cpu`); `None` when unknown (never guessed).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Extra runtime detail when known (dtype, variant, GPU layer offload).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// One completed speech-to-text run: durations and model id only (never text).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SttRun {
    pub model_id: String,
    pub audio_secs: f64,
    pub elapsed_secs: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

/// Category of a heavy engine or host task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    Install,
    Isolation,
    Separation,
    Generation,
    Clone,
}

impl TaskKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Isolation => "isolation",
            Self::Separation => "separation",
            Self::Generation => "generation",
            Self::Clone => "clone",
        }
    }
}

/// Final outcome of a finished heavy task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskOutcome {
    Ok,
    Cancelled,
    Failed,
}

impl TaskOutcome {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }
}

/// A heavy task running right now.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActiveTask {
    pub kind: TaskKind,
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
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FinishedTask {
    pub kind: TaskKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    pub outcome: TaskOutcome,
    pub duration_secs: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

struct RunningEntry {
    id: u64,
    kind: TaskKind,
    model_id: Option<String>,
    phase: Option<String>,
    progress: Option<f32>,
    started: Instant,
    audio_secs: Option<f64>,
    device: Option<String>,
}

#[derive(Default)]
struct TrackerInner {
    next_id: u64,
    active: Vec<RunningEntry>,
    finished: VecDeque<FinishedTask>,
}

/// Thread-safe tracker of running heavy tasks and a bounded ring of the last
/// [`MAX_RECENT_TASKS`] finished ones.
#[derive(Default)]
pub struct TaskTracker {
    inner: Mutex<TrackerInner>,
}

impl TaskTracker {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Starts tracking a heavy task. The returned [`TaskGuard`] removes the
    /// task from `active` and appends it to `finished` when finished or dropped.
    pub fn start(
        self: &Arc<Self>,
        kind: TaskKind,
        model_id: Option<String>,
        phase: Option<&str>,
    ) -> TaskGuard {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.next_id += 1;
        let id = inner.next_id;
        inner.active.push(RunningEntry {
            id,
            kind,
            model_id,
            phase: phase.map(str::to_string),
            progress: None,
            started: Instant::now(),
            audio_secs: None,
            device: None,
        });
        TaskGuard {
            tracker: Arc::clone(self),
            id,
            finished: false,
        }
    }

    /// Snapshot of currently running tasks and the last [`MAX_RECENT_TASKS`]
    /// finished ones (oldest first in `finished`).
    pub fn snapshot(&self) -> (Vec<ActiveTask>, Vec<FinishedTask>) {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let active = inner
            .active
            .iter()
            .map(|e| ActiveTask {
                kind: e.kind,
                model_id: e.model_id.clone(),
                phase: e.phase.clone(),
                progress: e.progress,
                elapsed_secs: round2(now.saturating_duration_since(e.started).as_secs_f64()),
                device: e.device.clone(),
            })
            .collect();
        let finished = inner.finished.iter().cloned().collect();
        (active, finished)
    }

    fn update(&self, id: u64, f: impl FnOnce(&mut RunningEntry)) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = inner.active.iter_mut().find(|e| e.id == id) {
            f(entry);
        }
    }

    fn finish_id(&self, id: u64, outcome: TaskOutcome) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(pos) = inner.active.iter().position(|e| e.id == id) else {
            return;
        };
        let entry = inner.active.remove(pos);
        let duration_secs = round2(entry.started.elapsed().as_secs_f64());
        if inner.finished.len() >= MAX_RECENT_TASKS {
            inner.finished.pop_front();
        }
        inner.finished.push_back(FinishedTask {
            kind: entry.kind,
            model_id: entry.model_id,
            outcome,
            duration_secs,
            audio_secs: entry.audio_secs.map(round2),
            device: entry.device,
        });
    }
}

/// RAII handle for one running heavy task. Dropping without calling
/// [`TaskGuard::finish`] records the task as [`TaskOutcome::Failed`].
pub struct TaskGuard {
    tracker: Arc<TaskTracker>,
    id: u64,
    finished: bool,
}

impl TaskGuard {
    pub fn set_phase(&self, phase: &str) {
        self.tracker.update(self.id, |e| {
            e.phase = Some(phase.to_string());
        });
    }

    pub fn set_progress(&self, fraction: f32) {
        if fraction.is_finite() {
            let clamped = (fraction.clamp(0.0, 1.0) * 1000.0).round() / 1000.0;
            self.tracker.update(self.id, |e| {
                e.progress = Some(clamped);
            });
        }
    }

    pub fn set_model_id(&self, model_id: impl Into<String>) {
        let m = model_id.into();
        self.tracker.update(self.id, |e| {
            e.model_id = Some(m);
        });
    }

    pub fn set_device(&self, device: Option<String>) {
        if device.is_some() {
            self.tracker.update(self.id, |e| {
                e.device = device;
            });
        }
    }

    pub fn set_audio_secs(&self, secs: f64) {
        if secs.is_finite() && secs >= 0.0 {
            self.tracker.update(self.id, |e| {
                e.audio_secs = Some(secs);
            });
        }
    }

    pub fn finish(mut self, outcome: TaskOutcome) {
        self.finished = true;
        self.tracker.finish_id(self.id, outcome);
    }
}

impl Drop for TaskGuard {
    fn drop(&mut self) {
        if !self.finished {
            self.tracker.finish_id(self.id, TaskOutcome::Failed);
        }
    }
}

/// Graphics adapter detected by the hardware module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GpuRuntime {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used_bytes: Option<u64>,
}

/// State of the memory residency rule (which heavy model holds memory now).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ResidencyRuntime {
    /// Which heavy component holds the exclusive heavy-memory slot right now
    /// (e.g. `local_llm:<id>`, `voice:<id>`, `separator:<id>`), if any.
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

/// Machine memory, GPU, and residency state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MachineRuntime {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_memory_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available_memory_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu: Option<GpuRuntime>,
    pub residency: ResidencyRuntime,
}

/// Complete engine-side runtime snapshot for `describe_runtime`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct EngineRuntimeSnapshot {
    pub components: Vec<LoadedComponent>,
    pub stt_runs: Vec<SttRun>,
    pub active_tasks: Vec<ActiveTask>,
    pub recent_tasks: Vec<FinishedTask>,
    pub machine: MachineRuntime,
}

pub(crate) fn round2(v: f64) -> f64 {
    if v.is_finite() {
        (v * 100.0).round() / 100.0
    } else {
        0.0
    }
}

pub(crate) fn task_outcome_of<T>(r: &crate::error::Result<T>) -> TaskOutcome {
    match r {
        Ok(_) => TaskOutcome::Ok,
        Err(crate::error::EngineError::Cancelled) => TaskOutcome::Cancelled,
        Err(_) => TaskOutcome::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_tracker_tracks_active_and_caps_finished_ring() {
        let tracker = TaskTracker::new();

        // Active task updates phase, progress, device, audio_secs.
        let g = tracker.start(
            TaskKind::Separation,
            Some("melband-roformer-vocals".into()),
            Some("separating"),
        );
        g.set_progress(0.4567);
        g.set_device(Some("cpu".into()));
        g.set_audio_secs(120.0);

        let (active, finished) = tracker.snapshot();
        assert_eq!(active.len(), 1);
        assert!(finished.is_empty());
        assert_eq!(active[0].kind, TaskKind::Separation);
        assert_eq!(
            active[0].model_id.as_deref(),
            Some("melband-roformer-vocals")
        );
        assert_eq!(active[0].phase.as_deref(), Some("separating"));
        assert_eq!(active[0].progress, Some(0.457));
        assert_eq!(active[0].device.as_deref(), Some("cpu"));

        g.finish(TaskOutcome::Ok);
        let (active, finished) = tracker.snapshot();
        assert!(active.is_empty());
        assert_eq!(finished.len(), 1);
        assert_eq!(finished[0].outcome, TaskOutcome::Ok);
        assert_eq!(finished[0].audio_secs, Some(120.0));
        assert_eq!(finished[0].device.as_deref(), Some("cpu"));

        // Drop without finish marks Failed.
        {
            let _dropped = tracker.start(TaskKind::Clone, Some("zonos3-mini".into()), None);
        }
        let (active, finished) = tracker.snapshot();
        assert!(active.is_empty());
        assert_eq!(finished.len(), 2);
        assert_eq!(finished[1].outcome, TaskOutcome::Failed);

        // Ring cap holds at MAX_RECENT_TASKS, dropping oldest.
        for i in 0..15 {
            let guard = tracker.start(TaskKind::Generation, Some(format!("model-{i}")), None);
            guard.finish(TaskOutcome::Ok);
        }
        let (_, finished) = tracker.snapshot();
        assert_eq!(finished.len(), MAX_RECENT_TASKS);
        assert_eq!(finished[0].model_id.as_deref(), Some("model-5"));
        assert_eq!(
            finished[MAX_RECENT_TASKS - 1].model_id.as_deref(),
            Some("model-14")
        );
    }
}
