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

//! The greeting at launch over the app (`cs_agent::greeting` decides): the
//! assistant voice's model loaded, then the greeting (`Say::Greeting`) said
//! through `assistant::say_alone`, the acknowledgements' path.

use std::sync::atomic::AtomicBool;

use async_trait::async_trait;
use cs_agent::greeting::{self, Facts, GreetingHost, Outcome, Reason, VoiceFacts};
use cs_agent::{PromptLanguage, ProviderKind};
use cs_engine::ModelId;
use tauri::{AppHandle, Manager};

use crate::assistant::{self, Assistant};
use crate::state::AppState;

/// Once per process: a `tauri dev` restart is a new launch.
static DONE: AtomicBool = AtomicBool::new(false);

/// When the greeting started (the launch), and how late it may still be
/// said.
static LAUNCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
const LATE: std::time::Duration = std::time::Duration::from_secs(30);

/// Where the greeting is, for the watchdog's line when it takes too long.
static STEP: std::sync::Mutex<&'static str> = std::sync::Mutex::new("not started");

fn step(s: &'static str) {
    *STEP.lock().unwrap_or_else(|e| e.into_inner()) = s;
}

struct AppGreeting {
    app: AppHandle,
}

impl AppGreeting {
    /// The assistant's voice model, as `say` resolves it.
    async fn voice_model(&self) -> Option<(ModelId, bool)> {
        let state = self.app.state::<AppState>();
        step("voice: settings");
        let s = state.settings.lock().await.clone();
        step("voice: voices");
        let voices = state.engine.list_voices().await;
        step("voice: models");
        let model = assistant::resolve_voice(
            s.assistant_voice_id.as_deref(),
            s.last_voice_id.as_deref(),
            &voices,
        )?
        .model;
        let models = state.engine.list_models().await;
        let installed = models.iter().any(|i| i.id == model && i.installed);
        Some((model, installed))
    }
}

#[async_trait]
impl GreetingHost for AppGreeting {
    async fn facts(&self) -> Facts {
        let state = self.app.state::<AppState>();
        step("facts: settings");
        let s = state.settings.lock().await.clone();
        step("facts: brain");
        Facts {
            enabled: s.assistant_greeting,
            speak: s.assistant_speak,
            // Declined in the setup wizard: as without a brain, not said.
            brain_ready: crate::settings_api::assistant_ready(&self.app).await,
            local_brain: s.assistant_provider == ProviderKind::Local,
            asleep: self.app.state::<Assistant>().is_asleep(),
            // (the voice's facts: `voice_model`)
            language: PromptLanguage::from_code(&assistant::language_of(&s)),
            voice: self
                .voice_model()
                .await
                .map(|(model, installed)| VoiceFacts {
                    installed,
                    heavy: model.heavy(),
                }),
        }
    }

    async fn preload(&self) -> Result<(), String> {
        let Some((model, _)) = self.voice_model().await else {
            return Err("no voice".into());
        };
        let engine = self.app.state::<AppState>().engine.clone();
        step("preload");
        engine
            .preload_tts(model, &|_| {})
            .await
            .map_err(|e| format!("{}: {e}", model.as_str()))
    }

    fn user_first(&self) -> bool {
        assistant::user_first(&self.app)
    }

    async fn say(&self, text: &str) -> bool {
        // A greeting later than this is said to nobody (the Mac asleep,
        // the app suspended): skipped, with why.
        let since = LAUNCH.get_or_init(std::time::Instant::now).elapsed();
        if since > LATE {
            log::info!(
                "greeting: too late to greet ({:.0} s after launch, at most {} s), not said",
                since.as_secs_f64(),
                LATE.as_secs()
            );
            return false;
        }
        step("say");
        assistant::say_alone(&self.app, text).await
    }
}

/// After startup, on a background task: never delays the window.
pub fn at_launch(app: &AppHandle) {
    let app = app.clone();
    LAUNCH.get_or_init(std::time::Instant::now);
    let finished = std::sync::Arc::new(AtomicBool::new(false));
    // A greeting that never ends says where it waits (it must never be
    // silent: every outcome below logs one line).
    {
        let finished = finished.clone();
        tauri::async_runtime::spawn(async move {
            for secs in [30u64, 120, 600] {
                tokio::time::sleep(std::time::Duration::from_secs(secs)).await;
                if finished.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                let at = *STEP.lock().unwrap_or_else(|e| e.into_inner());
                log::warn!(
                    "greeting: not finished after {secs} s more; waiting at: {at} (speech: {})",
                    assistant::speech_step_now()
                );
            }
        });
    }
    tauri::async_runtime::spawn(async move {
        let host = AppGreeting { app: app.clone() };
        let outcome = greeting::run(&host, &DONE).await;
        finished.store(true, std::sync::atomic::Ordering::SeqCst);
        match outcome {
            Outcome::Said => log::info!("greeting: said at launch"),
            Outcome::Preloaded(r) => {
                log::info!("greeting: voice model loaded, not said ({r:?})")
            }
            Outcome::KeptForTheLanguageModel(r) => log::info!(
                "greeting: not said ({r:?}); the voice model is not loaded next to the local language model"
            ),
            Outcome::Yielded => log::info!("greeting: the user came first, not said"),
            // The app closing while the model started: nothing went wrong.
            Outcome::PreloadFailed(e)
                if e.ends_with(&cs_engine::EngineError::StoppedWhileStarting.to_string()) =>
            {
                log::info!("greeting: not said, the voice engine is shutting down")
            }
            Outcome::PreloadFailed(e) => {
                log::warn!("greeting: the voice model could not be loaded, not said: {e}")
            }
            Outcome::AlreadyDone => log::info!("greeting: already done in this process"),
            Outcome::Skipped(r @ (Reason::NoVoice | Reason::NotInstalled)) => {
                log::info!("greeting: not said ({r:?})");
                // The studio's own guess (the last voice used in Generate),
                // as before the greeting existed.
                crate::commands::preload_in_background(&app, None);
            }
            Outcome::Skipped(r) => log::info!("greeting: not said ({r:?})"),
        }
        // After the greeting's voice: the local model's prompt read ahead of
        // the first request (`llm_warm.rs` decides whether it applies).
        crate::llm_warm::schedule(&app, crate::llm_warm::Why::Launch);
    });
}
