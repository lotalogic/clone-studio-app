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

//! Progress for the single model install slot, independent of which surface started it.
use crate::commands::emit;
use crate::error::{Error, Result};
use crate::state::AppState;
use cs_server::model_install::{InstallationPhase as Phase, InstallationStatus};
use std::sync::Mutex;
use tauri::{AppHandle, Manager, State};

#[derive(Default)]
pub struct Installation(Mutex<Option<InstallationStatus>>);

/// The slot's revision and whether it holds a failure: a caller compares
/// two readings to know that the install it started reported its failure
/// there.
pub fn failure_mark(installation: &Installation) -> (u64, bool) {
    installation
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map_or((0, false), |s| (s.revision, s.phase == Phase::Failed))
}

#[tauri::command]
pub fn get_installation_status(state: State<'_, AppState>) -> Option<InstallationStatus> {
    state
        .installation
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

fn publish(app: &AppHandle, status: &InstallationStatus) {
    emit(app, "installation://status", status);
    if let Some(host) = app.try_state::<crate::stage::StageHost>() {
        host.stage.set_installation(status.clone());
    }
}

/// Created only after acquiring the install slot. Callbacks finish before the guard drops.
pub struct Tracking<'a> {
    app: &'a AppHandle,
    installation: &'a Installation,
    /// The assistant's language, for the failure explained to the user.
    lang: cs_lang::Lang,
    /// Diagnostic tracker guard for `describe_runtime` (never stores `detail` or file names).
    task: Mutex<Option<cs_engine::TaskGuard>>,
}

fn install_phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Preparing => "preparing",
        Phase::Downloading => "downloading",
        Phase::Installing => "installing",
        Phase::Finishing => "finishing",
        Phase::Installed => "installed",
        Phase::Cancelled => "cancelled",
        Phase::Failed => "failed",
    }
}

/// A failure the user can act on, said in their language: a Hugging Face
/// token missing, refused, or an account that has not accepted the terms,
/// and the failures the engine types as install problems (no runtime in
/// this build, network, disk, checksum). `name` is the model's.
fn explain(e: &Error, name: &str, lang: cs_lang::Lang) -> Option<String> {
    use cs_engine::{EngineError, HfAccessReason as R};
    let Error::Engine(engine) = e else {
        return None;
    };
    if let EngineError::HfAccess { reason, .. } = engine {
        return Some(match reason {
            R::TokenMissing => cs_lang::tr!(lang, model_install::HF_TOKEN_MISSING),
            R::TokenInvalid => cs_lang::tr!(lang, model_install::HF_TOKEN_INVALID),
            R::TermsNotAccepted => cs_lang::tr!(lang, model_install::HF_TERMS),
        });
    }
    engine
        .install_problem()
        .map(|p| cs_server::model_install::install_problem_text(p, name, lang))
}

impl<'a> Tracking<'a> {
    pub fn start(app: &'a AppHandle, state: &'a AppState, model: &str, name: &str) -> Self {
        let mut slot = state
            .installation
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let current = InstallationStatus {
            revision: slot.as_ref().map_or(1, |s| s.revision + 1),
            model: model.into(),
            name: name.into(),
            phase: Phase::Preparing,
            downloaded_bytes: None,
            total_bytes: None,
            detail: None,
        };
        publish(app, &current);
        *slot = Some(current);
        // The settings lock is free outside a settings change; English
        // otherwise (a failure line, not worth waiting for).
        let lang = state
            .settings
            .try_lock()
            .map(|s| cs_lang::Lang::from_code(&crate::assistant::language_of(&s)))
            .unwrap_or(cs_lang::Lang::English);
        let task = state.engine.tasks().start(
            cs_engine::TaskKind::Install,
            Some(model.into()),
            Some("preparing"),
        );
        Self {
            app,
            installation: &state.installation,
            lang,
            task: Mutex::new(Some(task)),
        }
    }

    fn update(&self, phase: Phase, done: Option<u64>, total: Option<u64>, detail: Option<&str>) {
        if let Ok(g) = self.task.lock()
            && let Some(t) = g.as_ref()
        {
            t.set_phase(install_phase_name(phase));
            if let (Some(d), Some(tot)) = (done, total)
                && tot > 0
            {
                t.set_progress(d as f32 / tot as f32);
            }
        }
        let mut slot = self
            .installation
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(s) = slot.as_mut() {
            s.revision += 1;
            s.phase = phase;
            s.downloaded_bytes = done;
            s.total_bytes = total;
            s.detail = detail.map(|d| d.chars().take(300).collect());
            publish(self.app, s);
        }
    }

    /// The completion, said once while the stage is on screen (a page
    /// connected), then its scene gives way to the idle view after a while
    /// unless a follow-up (the voices offered) replaced it.
    fn announce(&self) {
        let Some(host) = self.app.try_state::<crate::stage::StageHost>() else {
            return;
        };
        if host.stage.pages() == 0 {
            return;
        }
        let name = self
            .installation
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let text = cs_lang::tr!(self.lang, model_install::INSTALLED_SAY, name = name);
        let app = self.app.clone();
        tauri::async_runtime::spawn(async move {
            // Said when no turn holds the slot (a minute at most).
            for _ in 0..200 {
                if crate::assistant::say_alone(&app, &text).await {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            }
            tokio::time::sleep(std::time::Duration::from_secs(8)).await;
            if let Some(h) = app.try_state::<crate::stage::StageHost>() {
                h.stage.clear_install_scene();
            }
        });
    }

    pub fn progress(&self, done: Option<u64>, total: Option<u64>, detail: Option<&str>) {
        let phase = match (done, total) {
            (Some(done), Some(total)) if total > 0 && done >= total => Phase::Finishing,
            (Some(_), Some(_)) => Phase::Downloading,
            _ => Phase::Installing,
        };
        self.update(phase, done, total, detail);
    }

    pub fn finish(&self, result: Result<()>) -> Result<()> {
        let outcome = match &result {
            Ok(()) => {
                self.update(Phase::Installed, None, None, None);
                self.announce();
                cs_engine::TaskOutcome::Ok
            }
            Err(Error::Cancelled) => {
                self.update(Phase::Cancelled, None, None, None);
                cs_engine::TaskOutcome::Cancelled
            }
            Err(e) => {
                let (model, name) = self
                    .installation
                    .0
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_ref()
                    .map(|s| (s.model.clone(), s.name.clone()))
                    .unwrap_or_default();
                // The engine's own text, with what a developer needs (a
                // build variable, a file), is the log's.
                log::warn!("install of {model} failed: {e}");
                let detail = explain(e, &name, self.lang).unwrap_or_else(|| e.to_string());
                self.update(Phase::Failed, None, None, Some(&detail));
                cs_engine::TaskOutcome::Failed
            }
        };
        if let Ok(mut g) = self.task.lock()
            && let Some(t) = g.take()
        {
            t.finish(outcome);
        }
        result
    }
}
