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

//! The local model's prompt cache, filled before the user's first request.
//!
//! A request's prompt starts with the system prompt and the tool schemas
//! (10.6k to 12.6k tokens): read cold, the first token of the first request
//! after a load came after about 100 s with Gemma 4 12B (22 of 48 layers on
//! an 8 GB card) and 52 s with Qwen3.5 9B (measured 2026-11-27, Windows,
//! RX 5700 XT, Vulkan). llama-server keeps the prompt it read in its slot
//! and reuses the common prefix of the next one (`cache_prompt`), so once
//! the model is loaded ahead of need, one request answering a single token
//! with the next turn's prompt (`cs_agent::Agent::warm_up`: the same system
//! prompt, tools and conversation, the user's words replaced by a
//! placeholder) makes that turn start at once.
//!
//! When: after the greeting at launch, and when the local model becomes the
//! brain or another local model is chosen (`Effect::WarmLlm`). Not after the
//! idle unload: the unload is there to give the memory back, and nothing
//! says a request is coming; the next request pays the load and the cold
//! prompt.
//!
//! Rules: only for the local provider with a brain ready, the assistant
//! awake and no turn running; never with a heavy assistant voice (OmniVoice:
//! the local model and it swap at every turn, and a warm-up would unload a
//! voice just loaded). The models a turn has in memory before its request
//! (the assistant's voice model, never a heavy one, and the speech-to-text
//! model) are loaded
//! first: on Windows the local model's GPU layers are fitted to the memory
//! they leave (`cs_engine::llm::gpu`). The warm-up holds its request's
//! share of the idle clock, as any request: the 5-minute unload counts
//! from its end, and it never re-arms itself. It gives the memory rule's
//! lease back (`LlmSession::yield_memory`): a voice model that needs the
//! memory stops the server instead of waiting behind it. A real request
//! arriving meanwhile queues behind it in llama-server and finds the prefix
//! read (measured faster than cancelling it).

use std::sync::Arc;
use std::sync::Mutex;
use std::time::Instant;

use cs_agent::provider::local::EngineLlm;
use cs_agent::{Agent, ChatProvider, ProviderKind, WarmReport};
use tauri::{AppHandle, Manager};
use tokio_util::sync::CancellationToken;

use crate::assistant::{self, Assistant};
use crate::state::AppState;

/// What asked for the warm-up (for the log).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Launch,
    BrainChosen,
    /// The turn self-test (debug builds).
    #[allow(dead_code)]
    Selftest,
}

/// Why no warm-up was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    NotLocal,
    NoBrain,
    Asleep,
    HeavyVoice,
    TurnRunning,
    Cancelled,
}

/// What decides whether a warm-up is worth sending.
#[derive(Debug, Clone, Copy, Default)]
pub struct Facts {
    pub local: bool,
    pub brain_ready: bool,
    pub asleep: bool,
    /// The answer is read with OmniVoice or another heavy voice model.
    pub heavy_voice: bool,
    pub turn_running: bool,
}

pub fn decide(f: &Facts) -> Result<(), Skip> {
    if !f.local {
        Err(Skip::NotLocal)
    } else if !f.brain_ready {
        Err(Skip::NoBrain)
    } else if f.asleep {
        Err(Skip::Asleep)
    } else if f.heavy_voice {
        Err(Skip::HeavyVoice)
    } else if f.turn_running {
        // The turn's own request fills the cache.
        Err(Skip::TurnRunning)
    } else {
        Ok(())
    }
}

/// How one warm-up ended.
#[derive(Debug, Clone)]
pub struct Done {
    pub why: Why,
    /// From the decision to the end (models loaded first included).
    pub secs: f64,
    pub result: Result<WarmReport, Ended>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ended {
    Skipped(Skip),
    Failed(String),
}

#[derive(Default)]
struct Current {
    generation: u64,
    cancel: Option<CancellationToken>,
}

pub struct LlmWarm {
    current: Mutex<Current>,
    /// `(running, last finished)`.
    status: tokio::sync::watch::Sender<(bool, Option<Done>)>,
}

impl Default for LlmWarm {
    fn default() -> Self {
        Self {
            current: Mutex::default(),
            status: tokio::sync::watch::channel((false, None)).0,
        }
    }
}

impl LlmWarm {
    fn current(&self) -> std::sync::MutexGuard<'_, Current> {
        self.current.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Starts a warm-up on a background task, cancelling one still running.
pub fn schedule(app: &AppHandle, why: Why) {
    let Some(w) = app.try_state::<LlmWarm>() else {
        return;
    };
    let token = CancellationToken::new();
    let generation = {
        let mut c = w.current();
        if let Some(old) = c.cancel.replace(token.clone()) {
            old.cancel();
        }
        c.generation += 1;
        c.generation
    };
    w.status.send_modify(|s| s.0 = true);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let t = Instant::now();
        let result = run(&app, &token).await;
        let done = Done {
            why,
            secs: t.elapsed().as_secs_f64(),
            result,
        };
        log_done(&done);
        let w = app.state::<LlmWarm>();
        let ours = {
            let mut c = w.current();
            let ours = c.generation == generation;
            if ours {
                c.cancel = None;
            }
            ours
        };
        w.status.send_modify(|s| {
            if ours {
                s.0 = false;
            }
            s.1 = Some(done);
        });
    });
}

/// Stops a running warm-up (the brain left the local model).
pub fn cancel(app: &AppHandle) {
    if let Some(w) = app.try_state::<LlmWarm>()
        && let Some(c) = w.current().cancel.take()
    {
        c.cancel();
    }
}

/// Whether a warm-up was ever scheduled in this process.
#[allow(dead_code)]
pub fn scheduled_once(app: &AppHandle) -> bool {
    app.try_state::<LlmWarm>()
        .is_some_and(|w| w.current().generation > 0)
}

/// Waits for the running warm-up, if any, and returns the last one's end.
#[allow(dead_code)]
pub async fn finished(app: &AppHandle) -> Option<Done> {
    let mut rx = app.try_state::<LlmWarm>()?.status.subscribe();
    let s = rx.wait_for(|s| !s.0).await.ok()?;
    s.1.clone()
}

fn log_done(d: &Done) {
    match &d.result {
        Ok(r) => {
            let (prompt, cached) = r
                .usage
                .as_ref()
                .map(|u| (u.input_tokens, u.cached_input_tokens.unwrap_or(0)))
                .unwrap_or_default();
            log::info!(
                "llm warm-up ({:?}): {prompt} prompt tokens ({cached} already cached) read in \
                 {:.1} s; model load {}; {:.1} s in all",
                d.why,
                r.request_secs,
                r.load_secs
                    .map(|s| format!("{s:.1} s"))
                    .unwrap_or_else(|| "none (already loaded)".into()),
                d.secs,
            );
        }
        Err(Ended::Skipped(s)) => log::info!("llm warm-up ({:?}): not sent ({s:?})", d.why),
        Err(Ended::Failed(e)) => log::warn!("llm warm-up ({:?}) failed: {e}", d.why),
    }
}

async fn run(app: &AppHandle, cancel: &CancellationToken) -> Result<WarmReport, Ended> {
    let state = app.state::<AppState>();
    let a = app.state::<Assistant>();
    let settings = state.settings.lock().await.clone();
    let kind = settings.assistant_provider;
    let (briefs, voice) = assistant::turn_voices(app, &settings, kind).await;
    let speech_voice = voice.filter(|_| settings.assistant_speak);
    decide(&Facts {
        local: kind == ProviderKind::Local,
        brain_ready: crate::settings_api::assistant_ready(app).await,
        asleep: a.is_asleep(),
        heavy_voice: speech_voice.as_ref().is_some_and(|v| v.model.heavy()),
        turn_running: assistant::slot_busy(app),
    })
    .map_err(Ended::Skipped)?;

    let engine = state.engine.clone();
    if let Some(v) = &speech_voice
        && engine.active_model().await != Some(v.model)
        && let Err(e) = engine.preload_tts(v.model, &|_| {}).await
    {
        log::warn!("llm warm-up: the voice model could not be loaded first: {e}");
    }
    // Windows only: the GPU layers are fitted to the memory left on the card
    // (`cs_engine::llm::gpu`); elsewhere the model loads when first needed.
    if cfg!(windows)
        && let Err(e) = engine.preload_stt().await
    {
        log::warn!("llm warm-up: the speech-to-text model could not be loaded first: {e}");
    }
    if cancel.is_cancelled() {
        return Err(Ended::Skipped(Skip::Cancelled));
    }

    // From here as a turn builds its first request (`assistant.rs`).
    let cfg = assistant::provider_config(&settings, kind, engine.active_llm_model().id);
    let local: Arc<dyn cs_agent::provider::local::LocalLlm> = Arc::new(EngineLlm {
        engine: engine.clone(),
    });
    // Behind the same guard as the turns, so the prefix read is theirs.
    let provider: Arc<dyn ChatProvider> = cs_agent::build_provider(&cfg, Some(local))
        .map(|p| crate::privacy::provider(app, p))
        .map_err(|e| Ended::Failed(e.to_string()))?;
    let model_name = provider.model().to_string();
    let prompt = assistant::turn_prompt(
        app,
        &settings,
        kind,
        &cfg,
        &model_name,
        &briefs,
        speech_voice.as_ref().map(|v| v.id.as_str()),
        "",
        false,
    )
    .await;
    let tools = assistant::turn_tools(&a, &settings, &prompt.web);
    let conv = a
        .conversation_now()
        .ok_or(Ended::Skipped(Skip::TurnRunning))?;
    let agent = Agent::new(provider, tools);
    match agent
        .warm_up(
            &conv,
            &prompt.system,
            prompt.web == cs_agent::WebAccess::Own,
            cancel,
        )
        .await
    {
        Ok(Some(r)) => Ok(r),
        Ok(None) => Err(Ended::Skipped(Skip::NotLocal)),
        Err(cs_agent::ProviderError::Cancelled) => Err(Ended::Skipped(Skip::Cancelled)),
        Err(e) => Err(Ended::Failed(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_local_brain_ready_awake_and_idle_is_warmed() {
        let ok = Facts {
            local: true,
            brain_ready: true,
            ..Facts::default()
        };
        assert_eq!(decide(&ok), Ok(()));
        for (f, skip) in [
            (Facts { local: false, ..ok }, Skip::NotLocal),
            (
                Facts {
                    brain_ready: false,
                    ..ok
                },
                Skip::NoBrain,
            ),
            (Facts { asleep: true, ..ok }, Skip::Asleep),
            (
                Facts {
                    heavy_voice: true,
                    ..ok
                },
                Skip::HeavyVoice,
            ),
            (
                Facts {
                    turn_running: true,
                    ..ok
                },
                Skip::TurnRunning,
            ),
        ] {
            assert_eq!(decide(&f), Err(skip));
        }
    }
}
