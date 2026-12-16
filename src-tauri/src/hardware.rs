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

//! Hardware changes between launches: the fingerprint of the machine
//! (memory, graphics adapter) is kept in the settings; when it differs at a
//! launch and the local language model in use is no longer the one that
//! suits the machine, the assistant suggests the other one, once. Nothing is
//! installed or switched by itself.

use std::time::Duration;

use cs_agent::{PromptLanguage, ProviderKind};
use cs_engine::hardware::{Hardware, recommended_llm};
use cs_lang::tr;
use cs_server::stage::Tone;
use tauri::{AppHandle, Manager};

use crate::commands::blocking;
use crate::settings;
use crate::state::AppState;

/// Between tries to say the suggestion while the assistant is busy.
const RETRY_EVERY: Duration = Duration::from_secs(20);
const TRIES: u32 = 15;

/// What the stored fingerprint and the one read now mean.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    /// Nothing stored: an installation made before this, or a first launch.
    First,
    Same,
    Changed,
}

fn compare(stored: Option<&str>, now: &str) -> Seen {
    match stored {
        None => Seen::First,
        Some(s) if s == now => Seen::Same,
        Some(_) => Seen::Changed,
    }
}

pub fn at_launch(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Ok(hw) = blocking(Hardware::probe).await else {
            return;
        };
        let now = hw.fingerprint();
        let state = app.state::<AppState>();
        let (seen, suggest, lang) = {
            let mut s = state.settings.lock().await;
            let seen = compare(s.hardware_fingerprint.as_deref(), &now);
            if seen != Seen::Same {
                s.hardware_fingerprint = Some(now.clone());
                let (path, copy) = (state.settings_path.clone(), s.clone());
                match blocking(move || settings::save(&path, &copy)).await {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => log::warn!("hardware: the fingerprint was not saved: {e}"),
                    Err(e) => log::warn!("hardware: the fingerprint was not saved: {e}"),
                }
            }
            let suited = recommended_llm(&hw);
            let in_use = s
                .llm_model_id
                .clone()
                .unwrap_or_else(|| cs_engine::llm::registry::DEFAULT_LLM_MODEL.to_string());
            let suggest = (seen == Seen::Changed
                && s.assistant_provider == ProviderKind::Local
                && !s.init.assistant_declined
                && in_use != suited.id)
                .then_some(suited.name);
            let lang = PromptLanguage::from_code(&crate::assistant::language_of(&s));
            (seen, suggest, lang)
        };
        log::info!(
            "hardware: {now} ({seen:?}); local model suited: {}",
            recommended_llm(&hw).id
        );
        let Some(model) = suggest else {
            return;
        };
        let line = tr!(lang, app_brains::HARDWARE_CHANGED, model = model);
        for _ in 0..TRIES {
            tokio::time::sleep(RETRY_EVERY).await;
            crate::stage::toast(&app, Tone::Info, &line);
            if crate::assistant::say_alone(&app, &line).await {
                return;
            }
        }
        log::info!("hardware: the suggestion was shown but never said (the assistant stayed busy)");
    });
}

/// Before the runtime install at launch: the window and the models come
/// first.
pub const RUNTIME_DELAY: Duration = Duration::from_secs(5);

/// `RuntimeProgress` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeProgress {
    pub runtime: cs_engine::runtimes::RuntimeId,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

/// Whether a progress callback is news worth an event: another whole
/// percent than the last one sent (`last`; `u64::MAX` before the first).
fn percent_step(last: u64, done: u64, total: u64) -> Option<u64> {
    let pct = (done * 100).checked_div(total).unwrap_or(0);
    (pct != last).then_some(pct)
}

/// Installs audio.cpp's runtime in the background, after `delay`, when it
/// is missing or is not the build wanted (`Engine::ensure_audiocpp_runtime`,
/// the user's `models.audiocppBuild` first), whatever voice model is in
/// use: at launch, and when the user chooses another build. Never blocks
/// the app: a failure (no network, disk) is logged, shown on the
/// runtime's row and tried again at the next launch, and a model's own
/// install still installs the runtime it lacks. It holds no install slot
/// and is no model's install, so the user's own installs are not held
/// behind it; its progress goes to `runtime://progress`, and the runtime
/// list to `runtimes://changed` when it starts and ends.
pub fn install_audiocpp(app: &AppHandle, delay: Duration) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(delay).await;
        let state = app.state::<AppState>();
        let choice = state.settings.lock().await.audiocpp_build.clone();
        if delay > Duration::ZERO {
            // At launch: the engine learns the setting before installing.
            state.engine.set_audiocpp_build(choice);
        }
        let last_log = std::sync::atomic::AtomicU64::new(u64::MAX);
        let last_event = std::sync::atomic::AtomicU64::new(u64::MAX);
        let started = std::sync::atomic::AtomicBool::new(false);
        let progress = |done: u64, total: u64, file: &str| {
            use std::sync::atomic::Ordering::Relaxed;
            if !started.swap(true, Relaxed) {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    publish(&app).await;
                });
            }
            let tenth = (done * 10).checked_div(total).unwrap_or(0);
            if last_log.swap(tenth, Relaxed) != tenth {
                log::info!("audio.cpp runtime: {file} {done}/{total} bytes");
            }
            if let Some(pct) = percent_step(last_event.load(Relaxed), done, total) {
                last_event.store(pct, Relaxed);
                crate::commands::emit(
                    &app,
                    crate::commands::EV_RUNTIME_PROGRESS,
                    RuntimeProgress {
                        runtime: cs_engine::runtimes::RuntimeId::Audiocpp,
                        downloaded_bytes: done,
                        total_bytes: total,
                    },
                );
            }
        };
        match state.engine.ensure_audiocpp_runtime(&progress).await {
            Ok(None) => log::info!("audio.cpp runtime: up to date"),
            Ok(Some(build)) => {
                log::info!("audio.cpp runtime: {build} installed");
                let models = state.engine.list_models().await;
                crate::commands::emit(&app, crate::commands::EV_VOICE_MODELS_CHANGED, &models);
            }
            Err(cs_engine::EngineError::Cancelled) => {
                log::info!("audio.cpp runtime: install cancelled (another build chosen)");
            }
            Err(e) => log::warn!("audio.cpp runtime: not installed: {e}"),
        }
        publish(&app).await;
    });
}

/// Sends the runtime list (`runtimes://changed`).
async fn publish(app: &AppHandle) {
    let list = app.state::<AppState>().engine.runtimes().await;
    crate::commands::emit(app, crate::commands::EV_RUNTIMES_CHANGED, &list);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_events_are_whole_percents() {
        assert_eq!(percent_step(u64::MAX, 0, 1000), Some(0));
        assert_eq!(percent_step(0, 5, 1000), None);
        assert_eq!(percent_step(0, 10, 1000), Some(1));
        assert_eq!(percent_step(99, 1000, 1000), Some(100));
        assert_eq!(percent_step(100, 1000, 1000), None);
        // A total not known yet: one event at 0.
        assert_eq!(percent_step(u64::MAX, 0, 0), Some(0));
        assert_eq!(percent_step(0, 0, 0), None);
        let p = RuntimeProgress {
            runtime: cs_engine::runtimes::RuntimeId::Audiocpp,
            downloaded_bytes: 1,
            total_bytes: 2,
        };
        assert_eq!(
            serde_json::to_value(p).unwrap(),
            serde_json::json!({"runtime": "audiocpp", "downloadedBytes": 1, "totalBytes": 2})
        );
    }

    #[test]
    fn only_a_stored_and_different_fingerprint_is_a_change() {
        assert_eq!(compare(None, "ram=32;gpu=A;vram=8"), Seen::First);
        assert_eq!(
            compare(Some("ram=32;gpu=A;vram=8"), "ram=32;gpu=A;vram=8"),
            Seen::Same
        );
        assert_eq!(
            compare(Some("ram=32;gpu=A;vram=8"), "ram=32;gpu=B;vram=16"),
            Seen::Changed
        );
    }
}
