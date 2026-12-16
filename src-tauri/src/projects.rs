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

//! The host side of projects (`cs_server::projects`, the `new_project`
//! workflow): the store of this data root, developer mode's repository,
//! and the window's Projects screen. Wiring only.
use async_trait::async_trait;
use cs_agent::ProviderKind;
use cs_server::projects::{Project, ProjectStore};
use cs_server::quota::QuotaSnapshot;
use cs_server::workflows::new_project::{self, ProjectsHost};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

use crate::cli_brain::CliBrains;
use crate::dev_tasks::DevTasks;
use crate::state::AppState;

/// How long a non-interactive CLI quota probe (`agy usage`) is reused before
/// checking again.
const QUOTA_TTL_MS: u64 = 60_000;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// `onProjectsChanged` in api.ts.
pub const EV_PROJECTS_CHANGED: &str = "projects://changed";
/// `onOpenProjects` in api.ts.
pub const EV_OPEN_PROJECTS: &str = "projects://open";

/// The projects of this data root, managed by Tauri.
pub struct Projects(pub ProjectStore);

pub struct AppProjects {
    pub app: AppHandle,
    pub store: ProjectStore,
}

#[async_trait]
impl ProjectsHost for AppProjects {
    fn store(&self) -> &ProjectStore {
        &self.store
    }

    async fn developer_repository(&self) -> Option<PathBuf> {
        let cli = self.app.try_state::<CliBrains>()?;
        let ws = cli.developer.workspace.lock().await;
        ws.as_ref().map(|w| w.path.clone())
    }

    fn codes_with(&self, provider: &str) -> bool {
        self.app
            .state::<DevTasks>()
            .manager
            .supports_provider(provider)
    }

    async fn opened(&self, project: &Project) {
        log::info!("projects: {} is the current project", project.id);
        crate::commands::emit(&self.app, EV_PROJECTS_CHANGED, ());
    }

    fn open_projects(&self) {
        if let Some(w) = self.app.get_webview_window("main") {
            let _ = w.show();
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
        crate::commands::emit(&self.app, EV_OPEN_PROJECTS, ());
    }

    async fn quota(&self, provider: &str) -> Option<QuotaSnapshot> {
        quota_for_provider(&self.app, provider).await
    }
}

pub fn host(app: &AppHandle) -> AppProjects {
    AppProjects {
        app: app.clone(),
        store: app.state::<Projects>().0.clone(),
    }
}

/// `ProjectList` in api.ts.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectListDto {
    /// Most recently used first.
    pub projects: Vec<Project>,
    pub current: Option<String>,
}

/// Queries or reads the latest non-interactive quota snapshot for `provider`.
/// Only runs a non-interactive command for vendors that expose one (`agy usage`);
/// Codex and Claude Code surface live snapshots observed during worker runs and
/// return `None` otherwise (nothing is ever invented).
async fn quota_for_provider(app: &AppHandle, provider: &str) -> Option<QuotaSnapshot> {
    let cached = app
        .try_state::<DevTasks>()
        .and_then(|dev| dev.manager.quotas().get(provider));
    let fresh = cached
        .as_ref()
        .is_some_and(|s| now_ms().saturating_sub(s.checked_at) < QUOTA_TTL_MS);
    if fresh || provider != ProviderKind::AgyCli.as_str() {
        return cached;
    }
    let configured = {
        let state = app.try_state::<AppState>()?;
        let s = state.settings.lock().await;
        s.assistant_providers
            .get(ProviderKind::AgyCli)
            .cli_path
            .clone()
    };
    let cli = app.try_state::<CliBrains>()?;
    if let Some(snap) = cli.check_agy_quota(configured.as_deref()).await {
        if let Some(dev) = app.try_state::<DevTasks>() {
            dev.manager.quotas().update(snap.clone());
        }
        return Some(snap);
    }
    cached
}

#[tauri::command]
pub async fn get_provider_quotas(app: AppHandle) -> Result<HashMap<String, QuotaSnapshot>, String> {
    // Refresh Antigravity CLI non-interactively if installed and stale.
    let _ = quota_for_provider(&app, ProviderKind::AgyCli.as_str()).await;
    let out = app
        .try_state::<DevTasks>()
        .map(|dev| dev.manager.quotas().all())
        .unwrap_or_default();
    Ok(out)
}

#[tauri::command]
pub async fn list_projects(app: AppHandle) -> Result<ProjectListDto, String> {
    let store = app.state::<Projects>().0.clone();
    Ok(ProjectListDto {
        current: store.current().await.map(|p| p.id),
        projects: store.list().await,
    })
}

/// Creates a new project with its own provider/model without touching the
/// assistant's provider or conversation.
#[tauri::command]
pub async fn create_project(
    app: AppHandle,
    title: String,
    goal: Option<String>,
    provider: String,
    model: Option<String>,
) -> Result<Project, String> {
    let title = title.trim().to_owned();
    if title.is_empty() {
        return Err("Project name is required".into());
    }
    let goal = goal.map(|g| g.trim().to_owned()).filter(|g| !g.is_empty());
    let brains = crate::brains::AppBrains(app.clone());
    let report = cs_server::BrainsHost::brains(&brains).await;
    let entry = report
        .get(&provider)
        .ok_or_else(|| format!("Unknown provider {provider}"))?;
    let chosen_id = model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or(&entry.model);
    let chosen_model = entry.model(chosen_id);
    if !entry.ready() || chosen_model.is_some_and(|m| m.unavailable.is_some()) {
        return Err(chosen_model
            .and_then(|m| m.unavailable.clone())
            .or_else(|| entry.user_must.clone())
            .unwrap_or_else(|| entry.state.clone()));
    }
    let store = app.state::<Projects>().0.clone();
    let created = store
        .create(cs_server::projects::NewProject {
            title,
            goal,
            provider,
            model: (!chosen_id.is_empty()).then(|| chosen_id.to_owned()),
            folder: None,
            watch: None,
        })
        .await
        .map_err(|e| e.to_string())?;
    if let Err(e) = store.set_current(Some(&created.id)).await {
        log::warn!("projects: not made current: {e}");
    }
    crate::commands::emit(&app, EV_PROJECTS_CHANGED, ());
    Ok(created)
}

/// Resume opens the project's own session workflow (`start_dev_task` or
/// `ask_brain`). Never switches or resets the assistant's brain. Returns
/// `true` when a session workflow was opened on the stage.
#[tauri::command]
pub async fn resume_project(app: AppHandle, id: String) -> Result<bool, String> {
    let brains = crate::brains::AppBrains(app.clone());
    let host = host(&app);
    let (project, _) = new_project::resume(&brains, &host, &id)
        .await
        .map_err(|e| e.message)?;
    if let Some(start) = new_project::session_start(&host, &project, true)
        && let Some(workflow) = start["workflow"].as_str()
        && let Some(args) = start["args"].as_object()
        && let Some(stage) = app.try_state::<crate::stage::StageHost>()
        && app.state::<AppState>().settings.lock().await.stage_enabled
    {
        stage
            .workflows
            .start(workflow, args, cs_server::workflows::Origin::Click)
            .await
            .map_err(|e| e.message)?;
        return Ok(true);
    }
    Ok(false)
}

/// The user's Remove, after the window's confirmation.
#[tauri::command]
pub async fn remove_project(app: AppHandle, id: String) -> Result<(), String> {
    let store = app.state::<Projects>().0.clone();
    store.remove(&id).await.map_err(|e| e.to_string())?;
    crate::commands::emit(&app, EV_PROJECTS_CHANGED, ());
    Ok(())
}

/// Lets the user explicitly pick any local Git repository folder for a project.
#[tauri::command]
pub async fn choose_project_repository(
    app: AppHandle,
    id: String,
) -> Result<Option<String>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |p| {
        let _ = tx.send(p);
    });
    let Some(folder) = rx.await.map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let root = folder.into_path().map_err(|e| e.to_string())?;
    let verified = tauri::async_runtime::spawn_blocking(move || -> Result<String, String> {
        let mut cmd = std::process::Command::new("git");
        crate::process::no_window(&mut cmd);
        let out = cmd
            .current_dir(&root)
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "rev-parse",
                "--show-toplevel",
            ])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err("Selected folder is not a Git repository".into());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    })
    .await
    .map_err(|e| e.to_string())??;

    let store = app.state::<Projects>().0.clone();
    store
        .set_folder(&id, Some(verified.clone()))
        .await
        .map_err(|e| e.to_string())?;
    crate::commands::emit(&app, EV_PROJECTS_CHANGED, ());
    Ok(Some(verified))
}
