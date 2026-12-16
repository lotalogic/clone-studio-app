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

//! The interpreter over the app (`docs/interpreter.md`): an utterance the
//! instant core did not take is read by a small, fast, tool-less model
//! (Claude Code kept open, Haiku, on the user's own sign-in), its decision
//! validated against the declarations (cs-agent `interpreter`) and carried
//! out through the entry points a click or a code-matched command uses. On
//! `chat`, `unclear`, a timeout, an invalid decision or no backend, the
//! caller runs today's path unchanged.
//!
//! Only wiring here: the context's facts from the engine, the backend's
//! life, the app commands' executors, the log line.

use cs_agent::interpreter::cli::{ClaudeConfig, ClaudeKept};
use cs_agent::interpreter::exec::{self, Executed, HostFacts};
use cs_agent::interpreter::{DEFAULT_DEADLINE, ModelEntity, SiteEntity, VoiceEntity};
use cs_agent::provider::ProviderKind;
use cs_agent::voice_commands::{HistoryCommand, HostCommand, WindowCommand};
use serde_json::{Map, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Manager};
use tokio_util::sync::CancellationToken;

use crate::cli_brain::CliBrains;
use crate::settings::Settings;
use crate::state::AppState;

/// The model the interpreter asks (Claude Code's alias for its Haiku).
const MODEL: &str = "haiku";
/// Requests of the user kept for the context (their own words only).
const RECENT: usize = 2;

/// The backend and the recent requests, for the app's life.
#[derive(Default)]
pub struct Interpreter {
    backend: tokio::sync::Mutex<Option<(PathBuf, Arc<ClaudeKept>)>>,
    recent: std::sync::Mutex<VecDeque<String>>,
}

/// What became of an utterance.
pub enum Handled {
    /// Done: what to say, if anything.
    Done(Option<String>),
    /// Today's path takes it.
    Fallback,
}

/// The kept-open Claude Code, started when first needed, replaced when its
/// program changed. `None`: Claude Code is not usable here.
async fn backend(app: &AppHandle, settings: &Settings) -> Option<Arc<ClaudeKept>> {
    let cli = app.try_state::<CliBrains>()?;
    let configured = settings
        .assistant_providers
        .get(ProviderKind::ClaudeCli)
        .cli_path
        .clone();
    let st = cli
        .status(ProviderKind::ClaudeCli, configured.as_deref(), false)
        .await?;
    if !st.usable {
        return None;
    }
    let program = PathBuf::from(st.path?);
    let me = app.state::<Interpreter>();
    let mut g = me.backend.lock().await;
    if let Some((p, b)) = g.as_ref()
        && *p == program
    {
        return Some(b.clone());
    }
    if let Some((_, old)) = g.take() {
        old.shutdown().await;
    }
    let registry = app.state::<AppState>().engine.child_registry();
    let b = ClaudeKept::new(ClaudeConfig {
        program: program.clone(),
        model: MODEL.into(),
        effort: Some("low".into()),
        env: Arc::new(|k: &str| std::env::var_os(k)),
        registry: Some(registry),
    })
    .ok()?;
    let b = Arc::new(b);
    *g = Some((program, b.clone()));
    Some(b)
}

/// The engine's facts for the context: the user's voices, the models, the
/// messaging sites (no discussion, file or page content).
async fn facts(app: &AppHandle, settings: &Settings) -> HostFacts {
    let state = app.state::<AppState>();
    let voices = state
        .engine
        .list_voices()
        .await
        .into_iter()
        .map(|v| VoiceEntity {
            name: v.name,
            language: v.language,
            model: v.model.as_str().to_string(),
        })
        .collect();
    let raw_voice_models = state.engine.list_models().await;
    let current_tts = crate::stage::active_voice_model(app).await;
    let active_tts = cs_server::stage::ModelCard::from_tts(&raw_voice_models, current_tts);
    let voice_models = raw_voice_models
        .into_iter()
        .map(|m| {
            let id = m.id.as_str().to_string();
            let in_use = active_tts.as_ref().is_some_and(|c| c.id == id);
            ModelEntity {
                id,
                name: m.name.clone(),
                installed: m.installed,
                in_use,
                clones: Some(m.clones),
            }
        })
        .collect();
    let raw_stt_models = state.engine.list_stt_models().await;
    let active_stt = cs_server::stage::ModelCard::from_stt(&raw_stt_models);
    let stt_models = raw_stt_models
        .into_iter()
        .map(|m| {
            let in_use = active_stt.as_ref().is_some_and(|c| c.id == m.id);
            ModelEntity {
                id: m.id.clone(),
                name: m.name.clone(),
                installed: m.installed,
                in_use,
                clones: None,
            }
        })
        .collect();
    let sites = cs_server::messaging_sites::all()
        .into_iter()
        .map(|s| SiteEntity {
            id: s.id,
            name: s.name,
        })
        .collect();
    let recent = app
        .state::<Interpreter>()
        .recent
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .cloned()
        .collect();
    HostFacts {
        language: crate::assistant::language_of(settings),
        voices,
        voice_models,
        stt_models,
        sites,
        playback: None,
        recent,
    }
}

fn remember(app: &AppHandle, text: &str) {
    let me = app.state::<Interpreter>();
    let mut r = me.recent.lock().unwrap_or_else(|e| e.into_inner());
    r.push_back(text.to_string());
    while r.len() > RECENT {
        r.pop_front();
    }
}

/// Reads `text` (a request the instant core did not take) and carries it
/// out, or says it is today's path's.
pub async fn handle(
    app: &AppHandle,
    text: &str,
    settings: &Settings,
    owner_proven: bool,
    cancel: &CancellationToken,
) -> Handled {
    if !settings.assistant_interpreter {
        return Handled::Fallback;
    }
    let Some(wf) = app
        .try_state::<crate::stage::StageHost>()
        .map(|h| h.workflows.clone())
    else {
        return Handled::Fallback;
    };
    let Some(b) = backend(app, settings).await else {
        log::info!("interpreter: no backend (Claude Code not usable); today's path");
        return Handled::Fallback;
    };
    let mut ctx = exec::context(&wf, facts(app, settings).await).await;
    let doc = crate::settings_api::document(app).await;
    if let Some(command) = ctx
        .commands
        .iter_mut()
        .find(|c| c.name == "update_settings")
    {
        cs_agent::interpreter::commands::describe_settings(command, &doc);
    }
    // The interpreter's model never reads a known name (a vendor's model,
    // whatever the level): pseudonyms out, names back before validation.
    let Some(guard) = crate::privacy::guard(app) else {
        return Handled::Fallback;
    };
    crate::privacy::learn_names(app).await;
    let guarded = guard.backend(b);
    let (run, done) = exec::handle(&guarded, &ctx, &wf, text, DEFAULT_DEADLINE, cancel).await;
    log::info!("{}", exec::log_line(&run, &done));
    crate::dev_driver::note_with("interpreter", done.code(), exec::log_fields(&run, &done));
    remember(app, text);
    match done {
        Executed::Workflow(o) => Handled::Done(o.say),
        Executed::Command { name, args } => {
            match Box::pin(command(
                app,
                settings,
                &name,
                &args,
                &ctx,
                text,
                owner_proven,
            ))
            .await
            {
                Some(line) => Handled::Done(line),
                None => Handled::Fallback,
            }
        }
        Executed::Fallback(_) => Handled::Fallback,
    }
}

/// An app command the interpreter chose, by the executor the matched
/// command uses. `None`: not carried out (today's path takes it); `Some`:
/// done, with what to say. `owner_proven`: the owner's voice gate proved
/// the speaker at a full bar (the voice filter's "off" needs it).
async fn command(
    app: &AppHandle,
    settings: &Settings,
    name: &str,
    args: &Map<String, Value>,
    ctx: &cs_agent::interpreter::Context,
    text: &str,
    owner_proven: bool,
) -> Option<Option<String>> {
    let lang = cs_agent::PromptLanguage::from_code(&crate::assistant::language_of(settings));
    if name == "update_settings" {
        let key = args.get("key")?.as_str()?;
        let value = args.get("value")?.clone();
        let queue = app.try_state::<crate::local_api::LocalApi>()?.queue.clone();
        let tools = crate::local_api::app_tools(app, &queue, true);
        let input = Map::from_iter([("changes".into(), serde_json::json!({key:value}))]);
        let result = Box::pin(tools.run("update_settings", Some(input)))
            .await
            .ok()?;
        if result.is_error {
            log::info!("interpreter: settings tool refused a change; showing its control");
        }
        // Refresh any settings scene from the same document after applying.
        let host = app.try_state::<crate::stage::StageHost>()?;
        let args = Map::from_iter([
            ("key".into(), Value::from(key)),
            ("click_required".into(), Value::Bool(result.is_error)),
        ]);
        let outcome = host
            .workflows
            .start("settings", &args, cs_server::workflows::Origin::Voice)
            .await
            .ok()?;
        return Some(if result.is_error {
            outcome.say
        } else {
            Some(cs_lang::tr!(lang, settings_stage::SAVED))
        });
    }
    match name {
        "voice_filter_on" => {
            return Some(Box::pin(crate::owner::spoken_filter_on(app, lang, text)).await);
        }
        "voice_filter_off" => {
            return Some(crate::owner::spoken_filter_off(app, lang, owner_proven).await);
        }
        _ => {}
    }
    if name == "close_page" {
        return Some(Box::pin(crate::stage::close_shown(app, lang)).await);
    }
    let w = match name {
        "show_assistant" => Some(WindowCommand::Show),
        "hide_assistant" => Some(WindowCommand::Hide),
        "show_captions" => Some(WindowCommand::ShowText),
        "hide_captions" => Some(WindowCommand::HideText),
        "close_page" => Some(WindowCommand::ClosePage),
        "cancel_all" => Some(WindowCommand::CancelAll),
        _ => None,
    };
    if let Some(c) = w {
        crate::stage::window_command(app, c).await;
        return Some(
            (c == WindowCommand::CancelAll)
                .then(|| cs_lang::tr!(lang, voice_commands::ALL_CANCELLED)),
        );
    }
    match name {
        "back" | "forward" => {
            let h = app.try_state::<crate::stage::StageHost>()?;
            let cmd = if name == "back" {
                HistoryCommand::Back
            } else {
                HistoryCommand::Forward
            };
            Box::pin(crate::assistant::history_spoken(
                app,
                h.workflows.clone(),
                cmd,
            ))
            .await;
            Some(None)
        }
        "set_volume" => {
            let n = args.get("percent").and_then(Value::as_f64)?;
            let change = crate::volume::Change::To(n.clamp(0.0, 100.0) as u8);
            Some(Some(
                crate::volume::interpreted(app, settings, change).await,
            ))
        }
        "volume_up" | "volume_down" => {
            let d = if name == "volume_up" { 10 } else { -10 };
            let change = crate::volume::Change::By(d);
            Some(Some(
                crate::volume::interpreted(app, settings, change).await,
            ))
        }
        "current_brain" => {
            let line = Box::pin(crate::brains::command(app, HostCommand::Current)).await?;
            Some(Some(line))
        }
        "use_voice_model" => {
            let id = args.get("model").and_then(Value::as_str)?;
            let out = crate::voice_model::use_model(app, id).await;
            let display = ctx
                .voice_models
                .iter()
                .find(|m| m.id == id)
                .map_or(id, |m| m.name.as_str());
            Some(match out {
                Ok(o) if o.status == "install-requested" => Some(cs_lang::tr!(
                    lang,
                    voice_model::INSTALL_FIRST,
                    model = display
                )),
                Ok(o) if o.status == "already" => {
                    Some(cs_lang::tr!(lang, voice_model::ALREADY, model = display))
                }
                Ok(_) => None,
                Err(e) => Some(e.shown(lang)),
            })
        }
        "use_stt_model" => {
            let id = args.get("model").and_then(Value::as_str)?;
            let name = ctx.stt_models.iter().find(|m| m.id == id)?.name.clone();
            let line = crate::voice_model::use_stt_spoken(app, &name, lang).await?;
            Some(Some(line))
        }
        "use_cloned_voice" => {
            let voice = args.get("voice").and_then(Value::as_str)?.trim();
            if voice.is_empty() {
                return None;
            }
            let line = crate::active_voice::apply_command(
                app,
                cs_agent::voice_commands::ActiveVoiceCommand::Use(voice.to_string()),
                lang,
            )
            .await;
            Some(Some(line))
        }
        "clear_active_voice" => {
            let line = crate::active_voice::apply_command(
                app,
                cs_agent::voice_commands::ActiveVoiceCommand::Clear,
                lang,
            )
            .await;
            Some(Some(line))
        }
        _ => None,
    }
}
