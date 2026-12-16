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

//! Asynchronous software development tasks supervised outside the voice turn.
//!
//! Each task runs one [`CodingWorker`] inside its own isolated Git worktree
//! ([`crate::worktree`]), persists its state atomically under the data root,
//! and emits structured [`DevTaskEvent`] notifications for the stage, voice
//! announcements, and external bidirectional channels.
//!
//! Model-facing summaries ([`DevTaskSummary`]) intentionally omit local disk
//! paths so repository and worktree paths never leak to the assistant prompt.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::{Mutex, Semaphore, broadcast, mpsc};

use crate::projects::ProjectStore;
use crate::quota::{QuotaSnapshot, QuotaStore};
use crate::worktree::{self, WorktreeError, WorktreeReport, WorktreeSpec};

const DEFAULT_MAX_CONCURRENT: usize = 3;
const EVENT_CHANNEL_CAPACITY: usize = 128;

/// Permission boundary applied to a worker inside its worktree.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorktreePolicy {
    /// Every permission request escalates to the user.
    #[default]
    Supervised,
    /// File edits inside the worktree may proceed; external or destructive
    /// actions still escalate to the user.
    WorktreeAuto,
}

/// Kind of blocking user input a worker is waiting for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InputKind {
    Permission { tool: String, detail: String },
    Question,
}

/// One pending user interaction raised by a running worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingInput {
    pub request_id: String,
    pub kind: InputKind,
    pub summary: String,
    pub created_at: u64,
}

/// Explicit user decision on a worker permission request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionDecision {
    AllowOnce,
    Deny,
}

/// Explicit user settlement action once a task is no longer running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SettleAction {
    /// Merge the task branch into the repository's current branch and remove the worktree.
    Merge,
    /// Remove the worktree and delete its branch.
    Discard,
    /// Remove the worktree directory while keeping the local Git branch.
    KeepBranch,
}

/// Recorded result of settling a completed or failed task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum SettleOutcome {
    Merged { commit: String },
    Discarded,
    KeptBranch,
}

/// Lifecycle state of a development task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum DevTaskStatus {
    Queued,
    Running {
        phase: String,
    },
    NeedsInput(PendingInput),
    Done {
        summary: String,
        #[serde(default)]
        report: Option<WorktreeReport>,
    },
    Failed {
        reason: String,
    },
    Settled {
        outcome: SettleOutcome,
    },
}

impl DevTaskStatus {
    /// Inbox ordering priority (lower is more urgent).
    pub fn inbox_rank(&self) -> u8 {
        match self {
            Self::NeedsInput(_) => 0,
            Self::Done { .. } => 1,
            Self::Running { .. } => 2,
            Self::Queued => 3,
            Self::Failed { .. } => 4,
            Self::Settled { .. } => 5,
        }
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self,
            Self::Queued | Self::Running { .. } | Self::NeedsInput(_)
        )
    }
}

/// Full persisted task record (held locally on disk; never sent raw to models).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevTask {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub goal: String,
    pub provider: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub policy: WorktreePolicy,
    #[serde(default)]
    pub worktree: Option<WorktreeSpec>,
    #[serde(default)]
    pub notify_channels: Vec<String>,
    pub status: DevTaskStatus,
    pub created_at: u64,
    pub updated_at: u64,
}

impl DevTask {
    /// Path-free summary safe to share with the assistant model, stage, or remote channels.
    pub fn summary(&self) -> DevTaskSummary {
        DevTaskSummary {
            id: self.id.clone(),
            project_id: self.project_id.clone(),
            title: self.title.clone(),
            provider: self.provider.clone(),
            model: self.model.clone(),
            branch: self.worktree.as_ref().map(|w| w.branch.clone()),
            status: self.status.clone(),
            updated_at: self.updated_at,
        }
    }
}

/// Path-free projection of a [`DevTask`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevTaskSummary {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub provider: String,
    pub model: Option<String>,
    pub branch: Option<String>,
    pub status: DevTaskStatus,
    pub updated_at: u64,
}

/// Inputs required to launch a coding worker inside an isolated worktree.
#[derive(Debug, Clone)]
pub struct WorkerLaunch {
    pub task_id: String,
    pub worktree_path: PathBuf,
    pub goal: String,
    pub provider: String,
    pub model: Option<String>,
    pub session_id: Option<String>,
    pub policy: WorktreePolicy,
}

/// Structured events streamed from a running [`CodingWorker`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerEvent {
    SessionId(String),
    Quota(QuotaSnapshot),
    Progress {
        phase: String,
    },
    NeedsInput(PendingInput),
    Completed {
        summary: String,
        session_id: Option<String>,
    },
    Failed {
        reason: String,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum WorkerError {
    #[error("worker executable missing: {0}")]
    MissingExecutable(String),
    #[error("worker protocol error: {0}")]
    Protocol(String),
    #[error("worker session closed")]
    Closed,
    #[error("worker io: {0}")]
    Io(#[from] std::io::Error),
}

/// Handle used by [`DevTaskManager`] to steer or cancel a live worker.
#[async_trait]
pub trait WorkerControl: Send + Sync {
    async fn send_reply(&self, text: String) -> std::result::Result<(), WorkerError>;
    async fn answer_permission(
        &self,
        request_id: String,
        decision: PermissionDecision,
    ) -> std::result::Result<(), WorkerError>;
    async fn cancel(&self) -> std::result::Result<(), WorkerError>;
}

/// Live worker session: incoming event stream plus outbound control handle.
pub struct WorkerSession {
    pub events: mpsc::Receiver<WorkerEvent>,
    pub control: Arc<dyn WorkerControl>,
}

/// Implemented by `cs-agent` for each CLI coding agent (Agy ACP, Codex app-server, Claude).
#[async_trait]
pub trait CodingWorker: Send + Sync {
    fn provider_id(&self) -> &'static str;
    async fn start(&self, req: WorkerLaunch) -> std::result::Result<WorkerSession, WorkerError>;
}

/// Request to create and start a new background development task.
#[derive(Debug, Clone)]
pub struct StartTaskRequest {
    pub project_id: String,
    pub repo_path: PathBuf,
    pub title: String,
    pub goal: String,
    pub provider: String,
    pub model: Option<String>,
    pub policy: WorktreePolicy,
    pub notify_channels: Vec<String>,
}

/// Broadcast notification emitted whenever a task changes state.
#[derive(Debug, Clone)]
pub struct DevTaskEvent {
    pub task: DevTaskSummary,
    pub notify_channels: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum DevTaskError {
    #[error("no such development task")]
    NotFound,
    #[error("unknown coding worker provider: {0}")]
    UnknownProvider(String),
    #[error("task is not active")]
    NotActive,
    #[error("task is still running; cancel it before settling")]
    StillActive,
    #[error("task has no worktree")]
    NoWorktree,
    #[error("worktree error: {0}")]
    Worktree(#[from] WorktreeError),
    #[error("worker error: {0}")]
    Worker(#[from] WorkerError),
    #[error("store io: {0}")]
    Io(#[from] std::io::Error),
    #[error("store json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("background join error")]
    Join,
}

pub type Result<T> = std::result::Result<T, DevTaskError>;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

fn new_task_id() -> String {
    let mut b = [0u8; 6];
    let _ = getrandom::fill(&mut b);
    let rand: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("t{:x}{rand}", now_ms())
}

/// Atomic file-backed persistence for [`DevTask`] records under one data root.
#[derive(Clone)]
pub struct DevTaskStore {
    dir: PathBuf,
    write_lock: Arc<Mutex<()>>,
}

impl DevTaskStore {
    pub fn open(data_root: &Path) -> Self {
        Self {
            dir: data_root.join("dev-tasks"),
            write_lock: Arc::new(Mutex::new(())),
        }
    }

    pub async fn save(&self, task: &DevTask) -> Result<()> {
        if !valid_id(&task.id) {
            return Err(DevTaskError::NotFound);
        }
        let _guard = self.write_lock.lock().await;
        let dir = self.dir.clone();
        let task = task.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            std::fs::create_dir_all(&dir)?;
            let tmp = dir.join(format!("{}.json.tmp", task.id));
            std::fs::write(&tmp, serde_json::to_vec_pretty(&task)?)?;
            std::fs::rename(&tmp, dir.join(format!("{}.json", task.id)))?;
            Ok(())
        })
        .await
        .map_err(|_| DevTaskError::Join)?
    }

    pub async fn get(&self, id: &str) -> Result<DevTask> {
        if !valid_id(id) {
            return Err(DevTaskError::NotFound);
        }
        let dir = self.dir.clone();
        let id = id.to_owned();
        tokio::task::spawn_blocking(move || -> Result<DevTask> {
            let path = dir.join(format!("{id}.json"));
            let bytes = match std::fs::read(path) {
                Ok(b) => b,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Err(DevTaskError::NotFound);
                }
                Err(e) => return Err(e.into()),
            };
            let task: DevTask = serde_json::from_slice(&bytes)?;
            if task.id != id {
                return Err(DevTaskError::NotFound);
            }
            Ok(task)
        })
        .await
        .map_err(|_| DevTaskError::Join)?
    }

    pub async fn list(&self) -> Vec<DevTask> {
        let dir = self.dir.clone();
        tokio::task::spawn_blocking(move || {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                return Vec::new();
            };
            let mut tasks: Vec<DevTask> = entries
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let id = name.strip_suffix(".json")?;
                    if !valid_id(id) {
                        return None;
                    }
                    let bytes = std::fs::read(entry.path()).ok()?;
                    let task: DevTask = serde_json::from_slice(&bytes).ok()?;
                    (task.id == id).then_some(task)
                })
                .collect();
            tasks.sort_by(|a, b| {
                a.status
                    .inbox_rank()
                    .cmp(&b.status.inbox_rank())
                    .then(b.updated_at.cmp(&a.updated_at))
            });
            tasks
        })
        .await
        .unwrap_or_default()
    }
}

/// Supervises asynchronous coding workers, worktrees, and task state transitions.
pub struct DevTaskManager {
    store: DevTaskStore,
    projects: ProjectStore,
    quotas: Arc<QuotaStore>,
    worktrees_root: PathBuf,
    workers: HashMap<String, Arc<dyn CodingWorker>>,
    active: Arc<Mutex<HashMap<String, Arc<dyn WorkerControl>>>>,
    permits: Arc<Semaphore>,
    events: broadcast::Sender<DevTaskEvent>,
}

impl DevTaskManager {
    pub fn new(
        data_root: &Path,
        workers: Vec<Arc<dyn CodingWorker>>,
        max_concurrent: Option<usize>,
    ) -> Self {
        Self::with_quotas(
            data_root,
            workers,
            max_concurrent,
            Arc::new(QuotaStore::new()),
        )
    }

    pub fn with_quotas(
        data_root: &Path,
        workers: Vec<Arc<dyn CodingWorker>>,
        max_concurrent: Option<usize>,
        quotas: Arc<QuotaStore>,
    ) -> Self {
        let mut map = HashMap::new();
        for w in workers {
            map.insert(w.provider_id().to_owned(), w);
        }
        let (events, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let limit = max_concurrent.unwrap_or(DEFAULT_MAX_CONCURRENT).max(1);
        Self {
            store: DevTaskStore::open(data_root),
            projects: ProjectStore::new(data_root),
            quotas,
            worktrees_root: data_root.join("worktrees"),
            workers: map,
            active: Arc::new(Mutex::new(HashMap::new())),
            permits: Arc::new(Semaphore::new(limit)),
            events,
        }
    }

    pub fn supports_provider(&self, provider: &str) -> bool {
        self.workers.contains_key(provider)
    }

    /// Most recently updated unsettled task for `(project_id, provider)` whose
    /// worktree is still on disk and that is not blocked on a permission check.
    pub async fn resumable_task_for_project(
        &self,
        project_id: &str,
        provider: &str,
    ) -> Option<DevTask> {
        self.store
            .list()
            .await
            .into_iter()
            .filter(|t| {
                t.project_id == project_id
                    && t.provider == provider
                    && !matches!(
                        t.status,
                        DevTaskStatus::Settled { .. }
                            | DevTaskStatus::NeedsInput(PendingInput {
                                kind: InputKind::Permission { .. },
                                ..
                            })
                    )
                    && t.worktree
                        .as_ref()
                        .is_some_and(|w| w.worktree_path.exists())
            })
            .max_by_key(|t| t.updated_at)
    }

    pub fn quotas(&self) -> Arc<QuotaStore> {
        Arc::clone(&self.quotas)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<DevTaskEvent> {
        self.events.subscribe()
    }

    pub async fn get(&self, task_id: &str) -> Result<DevTask> {
        self.store.get(task_id).await
    }

    /// Returns tasks ordered for the Inbox view (blocked first, then done, then running).
    pub async fn inbox(&self) -> Vec<DevTaskSummary> {
        self.store
            .list()
            .await
            .into_iter()
            .map(|t| t.summary())
            .collect()
    }

    /// Creates an isolated worktree, persists the task, and spawns its worker.
    pub async fn start_task(&self, req: StartTaskRequest) -> Result<DevTask> {
        let worker = self
            .workers
            .get(&req.provider)
            .cloned()
            .ok_or_else(|| DevTaskError::UnknownProvider(req.provider.clone()))?;

        let id = new_task_id();
        let wt_root = self.worktrees_root.clone();
        let repo = req.repo_path.clone();
        let id_for_wt = id.clone();
        let title_for_wt = req.title.clone();
        let spec = tokio::task::spawn_blocking(move || {
            worktree::create(&repo, &wt_root, &id_for_wt, &title_for_wt)
        })
        .await
        .map_err(|_| DevTaskError::Join)??;

        let now = now_ms();
        let task = DevTask {
            id: id.clone(),
            project_id: req.project_id,
            title: req.title,
            goal: req.goal.clone(),
            provider: req.provider.clone(),
            model: req.model.clone(),
            session_id: None,
            policy: req.policy,
            worktree: Some(spec.clone()),
            notify_channels: req.notify_channels,
            status: DevTaskStatus::Queued,
            created_at: now,
            updated_at: now,
        };
        self.store.save(&task).await?;
        let _ = self.events.send(DevTaskEvent {
            task: task.summary(),
            notify_channels: task.notify_channels.clone(),
        });

        let launch = WorkerLaunch {
            task_id: id,
            worktree_path: spec.worktree_path.clone(),
            goal: req.goal,
            provider: req.provider,
            model: req.model,
            session_id: None,
            policy: req.policy,
        };
        self.spawn_worker_loop(task.clone(), worker, launch);
        Ok(task)
    }

    /// Sends a user text reply to a live worker or resumes a completed/failed task.
    pub async fn reply(&self, task_id: &str, text: String) -> Result<DevTaskSummary> {
        let control = { self.active.lock().await.get(task_id).cloned() };
        if let Some(ctrl) = control {
            ctrl.send_reply(text).await?;
            let mut task = self.store.get(task_id).await?;
            task.status = DevTaskStatus::Running {
                phase: "working".to_owned(),
            };
            task.updated_at = now_ms();
            self.store.save(&task).await?;
            let summary = task.summary();
            let _ = self.events.send(DevTaskEvent {
                task: summary.clone(),
                notify_channels: task.notify_channels,
            });
            return Ok(summary);
        }

        // Not currently running: resume on the existing worktree if still available.
        let mut task = self.store.get(task_id).await?;
        let Some(spec) = task.worktree.clone() else {
            return Err(DevTaskError::NoWorktree);
        };
        if !spec.worktree_path.exists() {
            return Err(DevTaskError::NoWorktree);
        }
        if matches!(task.status, DevTaskStatus::Settled { .. }) {
            return Err(DevTaskError::NotActive);
        }
        let worker = self
            .workers
            .get(&task.provider)
            .cloned()
            .ok_or_else(|| DevTaskError::UnknownProvider(task.provider.clone()))?;

        let session_id = match task.session_id.clone() {
            Some(sid) => Some(sid),
            None => self
                .projects
                .get(&task.project_id)
                .await
                .ok()
                .and_then(|p| p.session_for(&task.provider).map(str::to_owned)),
        };
        if task.session_id.is_none() && session_id.is_some() {
            task.session_id = session_id.clone();
        }

        task.status = DevTaskStatus::Queued;
        task.updated_at = now_ms();
        self.store.save(&task).await?;
        let summary = task.summary();
        let _ = self.events.send(DevTaskEvent {
            task: summary.clone(),
            notify_channels: task.notify_channels.clone(),
        });

        let launch = WorkerLaunch {
            task_id: task.id.clone(),
            worktree_path: spec.worktree_path,
            goal: text,
            provider: task.provider.clone(),
            model: task.model.clone(),
            session_id,
            policy: task.policy,
        };
        self.spawn_worker_loop(task, worker, launch);
        Ok(summary)
    }

    /// Delivers an explicit user permission decision to a blocked worker.
    pub async fn answer_permission(
        &self,
        task_id: &str,
        request_id: &str,
        decision: PermissionDecision,
    ) -> Result<DevTaskSummary> {
        let ctrl = self
            .active
            .lock()
            .await
            .get(task_id)
            .cloned()
            .ok_or(DevTaskError::NotActive)?;
        ctrl.answer_permission(request_id.to_owned(), decision)
            .await?;

        let mut task = self.store.get(task_id).await?;
        task.status = DevTaskStatus::Running {
            phase: "working".to_owned(),
        };
        task.updated_at = now_ms();
        self.store.save(&task).await?;
        let summary = task.summary();
        let _ = self.events.send(DevTaskEvent {
            task: summary.clone(),
            notify_channels: task.notify_channels,
        });
        Ok(summary)
    }

    /// Cancels a running task and terminates its worker process tree.
    pub async fn cancel(&self, task_id: &str) -> Result<DevTaskSummary> {
        let ctrl = self.active.lock().await.remove(task_id);
        if let Some(ctrl) = ctrl {
            let _ = ctrl.cancel().await;
        }
        let mut task = self.store.get(task_id).await?;
        task.status = DevTaskStatus::Failed {
            reason: "cancelled".to_owned(),
        };
        task.updated_at = now_ms();
        self.store.save(&task).await?;
        let summary = task.summary();
        let _ = self.events.send(DevTaskEvent {
            task: summary.clone(),
            notify_channels: task.notify_channels,
        });
        Ok(summary)
    }

    /// Explicitly settles a completed or failed task (merge, discard, or keep branch).
    pub async fn settle(&self, task_id: &str, action: SettleAction) -> Result<DevTaskSummary> {
        let mut task = self.store.get(task_id).await?;
        if task.status.is_active() {
            return Err(DevTaskError::StillActive);
        }
        let spec = task.worktree.clone().ok_or(DevTaskError::NoWorktree)?;
        let outcome = tokio::task::spawn_blocking(move || -> Result<SettleOutcome> {
            match action {
                SettleAction::Merge => {
                    let commit = worktree::merge_into_current(&spec)?;
                    worktree::remove(&spec, true)?;
                    Ok(SettleOutcome::Merged { commit })
                }
                SettleAction::Discard => {
                    worktree::remove(&spec, true)?;
                    Ok(SettleOutcome::Discarded)
                }
                SettleAction::KeepBranch => {
                    worktree::remove(&spec, false)?;
                    Ok(SettleOutcome::KeptBranch)
                }
            }
        })
        .await
        .map_err(|_| DevTaskError::Join)??;

        task.status = DevTaskStatus::Settled { outcome };
        task.updated_at = now_ms();
        self.store.save(&task).await?;
        let summary = task.summary();
        let _ = self.events.send(DevTaskEvent {
            task: summary.clone(),
            notify_channels: task.notify_channels,
        });
        Ok(summary)
    }

    fn spawn_worker_loop(
        &self,
        mut task: DevTask,
        worker: Arc<dyn CodingWorker>,
        launch: WorkerLaunch,
    ) {
        let store = self.store.clone();
        let projects = self.projects.clone();
        let quotas = Arc::clone(&self.quotas);
        let active = Arc::clone(&self.active);
        let permits = Arc::clone(&self.permits);
        let events = self.events.clone();

        tokio::spawn(async move {
            let Ok(_permit) = permits.acquire_owned().await else {
                return;
            };
            task.status = DevTaskStatus::Running {
                phase: "starting".to_owned(),
            };
            task.updated_at = now_ms();
            let _ = store.save(&task).await;
            let _ = events.send(DevTaskEvent {
                task: task.summary(),
                notify_channels: task.notify_channels.clone(),
            });

            let mut session = match worker.start(launch).await {
                Ok(s) => s,
                Err(err) => {
                    task.status = DevTaskStatus::Failed {
                        reason: err.to_string(),
                    };
                    task.updated_at = now_ms();
                    let _ = store.save(&task).await;
                    let _ = events.send(DevTaskEvent {
                        task: task.summary(),
                        notify_channels: task.notify_channels.clone(),
                    });
                    return;
                }
            };

            active
                .lock()
                .await
                .insert(task.id.clone(), Arc::clone(&session.control));

            let mut terminal = false;
            while let Some(ev) = session.events.recv().await {
                match ev {
                    WorkerEvent::SessionId(sid) => {
                        task.session_id = Some(sid.clone());
                        task.updated_at = now_ms();
                        let _ = store.save(&task).await;
                        let _ = projects
                            .record_session(
                                &task.project_id,
                                &task.provider,
                                task.model.as_deref(),
                                &sid,
                            )
                            .await;
                    }
                    WorkerEvent::Quota(snap) => {
                        quotas.update(snap);
                        let _ = events.send(DevTaskEvent {
                            task: task.summary(),
                            notify_channels: Vec::new(),
                        });
                    }
                    WorkerEvent::Progress { phase } => {
                        task.status = DevTaskStatus::Running { phase };
                        task.updated_at = now_ms();
                        let _ = store.save(&task).await;
                        let _ = events.send(DevTaskEvent {
                            task: task.summary(),
                            notify_channels: task.notify_channels.clone(),
                        });
                    }
                    WorkerEvent::NeedsInput(pending) => {
                        task.status = DevTaskStatus::NeedsInput(pending);
                        task.updated_at = now_ms();
                        let _ = store.save(&task).await;
                        let _ = events.send(DevTaskEvent {
                            task: task.summary(),
                            notify_channels: task.notify_channels.clone(),
                        });
                    }
                    WorkerEvent::Completed {
                        summary,
                        session_id,
                    } => {
                        if let Some(sid) = session_id {
                            task.session_id = Some(sid.clone());
                            let _ = projects
                                .record_session(
                                    &task.project_id,
                                    &task.provider,
                                    task.model.as_deref(),
                                    &sid,
                                )
                                .await;
                        }
                        let report = match task.worktree.clone() {
                            Some(spec) => {
                                tokio::task::spawn_blocking(move || worktree::inspect(&spec).ok())
                                    .await
                                    .ok()
                                    .flatten()
                            }
                            None => None,
                        };
                        task.status = DevTaskStatus::Done { summary, report };
                        task.updated_at = now_ms();
                        let _ = store.save(&task).await;
                        let _ = events.send(DevTaskEvent {
                            task: task.summary(),
                            notify_channels: task.notify_channels.clone(),
                        });
                        terminal = true;
                        break;
                    }
                    WorkerEvent::Failed { reason } => {
                        task.status = DevTaskStatus::Failed { reason };
                        task.updated_at = now_ms();
                        let _ = store.save(&task).await;
                        let _ = events.send(DevTaskEvent {
                            task: task.summary(),
                            notify_channels: task.notify_channels.clone(),
                        });
                        terminal = true;
                        break;
                    }
                }
            }

            active.lock().await.remove(&task.id);
            if !terminal {
                // Only mark failed if it wasn't already cancelled externally.
                if let Ok(current) = store.get(&task.id).await
                    && current.status.is_active()
                {
                    task.status = DevTaskStatus::Failed {
                        reason: "worker ended without completion".to_owned(),
                    };
                    task.updated_at = now_ms();
                    let _ = store.save(&task).await;
                    let _ = events.send(DevTaskEvent {
                        task: task.summary(),
                        notify_channels: task.notify_channels.clone(),
                    });
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use tempfile::TempDir;

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .current_dir(dir)
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(args)
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn temp_repo() -> TempDir {
        let d = TempDir::new().expect("repo");
        git(d.path(), &["init"]);
        git(d.path(), &["config", "user.name", "John"]);
        git(d.path(), &["config", "user.email", "john@example.org"]);
        std::fs::write(d.path().join("lib.rs"), "pub fn a() {}\n").expect("write");
        git(d.path(), &["add", "lib.rs"]);
        git(d.path(), &["commit", "-m", "init"]);
        d
    }

    struct ScriptedControl {
        decisions: Arc<Mutex<Vec<(String, PermissionDecision)>>>,
        notify: Arc<tokio::sync::Notify>,
    }

    #[async_trait]
    impl WorkerControl for ScriptedControl {
        async fn send_reply(&self, _text: String) -> std::result::Result<(), WorkerError> {
            self.notify.notify_one();
            Ok(())
        }
        async fn answer_permission(
            &self,
            request_id: String,
            decision: PermissionDecision,
        ) -> std::result::Result<(), WorkerError> {
            self.decisions.lock().await.push((request_id, decision));
            self.notify.notify_one();
            Ok(())
        }
        async fn cancel(&self) -> std::result::Result<(), WorkerError> {
            self.notify.notify_one();
            Ok(())
        }
    }

    struct FakeWorker {
        decisions: Arc<Mutex<Vec<(String, PermissionDecision)>>>,
    }

    #[async_trait]
    impl CodingWorker for FakeWorker {
        fn provider_id(&self) -> &'static str {
            "fake-cli"
        }

        async fn start(
            &self,
            req: WorkerLaunch,
        ) -> std::result::Result<WorkerSession, WorkerError> {
            let (tx, rx) = mpsc::channel(16);
            let notify = Arc::new(tokio::sync::Notify::new());
            let ctrl = Arc::new(ScriptedControl {
                decisions: Arc::clone(&self.decisions),
                notify: Arc::clone(&notify),
            });
            let wt = req.worktree_path.clone();
            tokio::spawn(async move {
                let _ = tx.send(WorkerEvent::SessionId("sess-1".into())).await;
                let _ = tx
                    .send(WorkerEvent::NeedsInput(PendingInput {
                        request_id: "perm-1".into(),
                        kind: InputKind::Permission {
                            tool: "shell".into(),
                            detail: "cargo test".into(),
                        },
                        summary: "Run cargo test".into(),
                        created_at: 1,
                    }))
                    .await;
                notify.notified().await;
                std::fs::write(wt.join("feature.rs"), "pub fn b() {}\n").expect("write");
                git(&wt, &["add", "feature.rs"]);
                git(&wt, &["commit", "-m", "add feature"]);
                let _ = tx
                    .send(WorkerEvent::Completed {
                        summary: "Added feature".into(),
                        session_id: Some("sess-1".into()),
                    })
                    .await;
            });
            Ok(WorkerSession {
                events: rx,
                control: ctrl,
            })
        }
    }

    #[tokio::test]
    async fn task_lifecycle_permission_done_and_merge() {
        let data = TempDir::new().expect("data");
        let repo = temp_repo();
        let decisions = Arc::new(Mutex::new(Vec::new()));
        let worker: Arc<dyn CodingWorker> = Arc::new(FakeWorker {
            decisions: Arc::clone(&decisions),
        });
        let mgr = DevTaskManager::new(data.path(), vec![worker], Some(2));
        let mut rx = mgr.subscribe();

        let task = mgr
            .start_task(StartTaskRequest {
                project_id: "proj1".into(),
                repo_path: repo.path().to_path_buf(),
                title: "Add feature".into(),
                goal: "Implement feature b".into(),
                provider: "fake-cli".into(),
                model: None,
                policy: WorktreePolicy::Supervised,
                notify_channels: vec!["telegram".into()],
            })
            .await
            .expect("start");

        // Wait until the task reaches NeedsInput.
        loop {
            let ev = rx.recv().await.expect("ev");
            if matches!(ev.task.status, DevTaskStatus::NeedsInput(_)) {
                break;
            }
        }

        // Settling while active must be refused.
        assert!(matches!(
            mgr.settle(&task.id, SettleAction::Merge).await,
            Err(DevTaskError::StillActive)
        ));

        mgr.answer_permission(&task.id, "perm-1", PermissionDecision::AllowOnce)
            .await
            .expect("answer");

        // Wait until Done with objective git report.
        loop {
            let ev = rx.recv().await.expect("ev");
            if let DevTaskStatus::Done { report, .. } = ev.task.status {
                let r = report.expect("report");
                assert_eq!(r.commits.len(), 1);
                assert!(r.files_changed.contains(&"feature.rs".to_owned()));
                break;
            }
        }

        assert_eq!(decisions.lock().await.len(), 1);

        // Explicitly merge and verify the file landed in the main repo.
        let settled = mgr
            .settle(&task.id, SettleAction::Merge)
            .await
            .expect("settle");
        assert!(matches!(
            settled.status,
            DevTaskStatus::Settled {
                outcome: SettleOutcome::Merged { .. }
            }
        ));
        assert!(repo.path().join("feature.rs").exists());
    }

    struct SessionRecordingWorker {
        launches: Arc<Mutex<Vec<WorkerLaunch>>>,
    }

    #[async_trait]
    impl CodingWorker for SessionRecordingWorker {
        fn provider_id(&self) -> &'static str {
            "codex-cli"
        }

        async fn start(
            &self,
            req: WorkerLaunch,
        ) -> std::result::Result<WorkerSession, WorkerError> {
            self.launches.lock().await.push(req.clone());
            let (tx, rx) = mpsc::channel(8);
            let ctrl = Arc::new(ScriptedControl {
                decisions: Arc::new(Mutex::new(Vec::new())),
                notify: Arc::new(tokio::sync::Notify::new()),
            });
            let sid = req.session_id.unwrap_or_else(|| "thread-proj-1".into());
            tokio::spawn(async move {
                let _ = tx.send(WorkerEvent::SessionId(sid.clone())).await;
                let _ = tx
                    .send(WorkerEvent::Completed {
                        summary: "ok".into(),
                        session_id: Some(sid),
                    })
                    .await;
            });
            Ok(WorkerSession {
                events: rx,
                control: ctrl,
            })
        }
    }

    #[tokio::test]
    async fn resumable_task_for_project_and_reply_restores_project_session() {
        let data = TempDir::new().expect("data");
        let repo = temp_repo();
        let projects = ProjectStore::new(data.path());
        let project = projects
            .create(crate::projects::NewProject {
                title: "Clone Studio".into(),
                provider: "codex-cli".into(),
                model: Some("gpt-6-luna".into()),
                folder: Some(repo.path().to_string_lossy().into_owned()),
                ..crate::projects::NewProject::default()
            })
            .await
            .expect("project");

        let launches = Arc::new(Mutex::new(Vec::new()));
        let worker: Arc<dyn CodingWorker> = Arc::new(SessionRecordingWorker {
            launches: Arc::clone(&launches),
        });
        let mgr = DevTaskManager::new(data.path(), vec![worker], Some(2));
        let mut rx = mgr.subscribe();

        let task = mgr
            .start_task(StartTaskRequest {
                project_id: project.id.clone(),
                repo_path: repo.path().to_path_buf(),
                title: "First step".into(),
                goal: "Do first step".into(),
                provider: "codex-cli".into(),
                model: Some("gpt-6-luna".into()),
                policy: WorktreePolicy::Supervised,
                notify_channels: vec![],
            })
            .await
            .expect("start");

        loop {
            let ev = rx.recv().await.expect("ev");
            if matches!(ev.task.status, DevTaskStatus::Done { .. }) {
                break;
            }
        }

        // Session id was persisted onto the project.
        let saved_project = projects.get(&project.id).await.expect("project");
        assert_eq!(
            saved_project.session_for("codex-cli"),
            Some("thread-proj-1")
        );

        // Resumable lookup finds this unsettled task and its worktree.
        let found = mgr
            .resumable_task_for_project(&project.id, "codex-cli")
            .await
            .expect("resumable task");
        assert_eq!(found.id, task.id);

        // Even if task.session_id is missing, reply falls back to the project's
        // saved session id and reuses the same worktree.
        let mut without_sid = mgr.get(&task.id).await.expect("task");
        without_sid.session_id = None;
        mgr.store.save(&without_sid).await.expect("save");

        mgr.reply(&task.id, "Follow-up instruction".into())
            .await
            .expect("reply");

        loop {
            let ev = rx.recv().await.expect("ev");
            if matches!(ev.task.status, DevTaskStatus::Done { .. }) {
                break;
            }
        }

        let seen = launches.lock().await;
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].session_id, None);
        assert_eq!(seen[1].session_id.as_deref(), Some("thread-proj-1"));
        assert_eq!(seen[1].worktree_path, seen[0].worktree_path);
        assert_eq!(seen[1].model.as_deref(), Some("gpt-6-luna"));
    }
}
