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

//! The settings document wired into the app: the commands and the event of
//! api.ts's "Settings document" section, the one place a change is applied
//! (validated by `settings_doc::apply`, saved, its side effects run, the
//! new document sent to every view), and the same operations for the tools
//! (`SettingsHost`, `ViewHost`), so a change from the assistant or an MCP
//! agent goes through exactly what the UI's does.

use async_trait::async_trait;
use cs_agent::ProviderKind;
use cs_engine::UnloadReason;
use cs_server::settings::{Actor, Document, KeyCode, PatchOutcome, SettingsHost, View, ViewHost};
use cs_server::{ApiError, ApiResult};
use serde::Serialize;
use serde_json::{Map, Value};
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Manager};

use crate::assistant::{self, Assistant};
use crate::commands::{blocking, emit, update_settings};
use crate::error::{Error, Result};
use crate::settings_doc::{self, Ctx, Effect, Item, VoiceCtx};
use crate::state::AppState;
use crate::{handsfree, local_api, settings};

pub const EV_SETTINGS_CHANGED: &str = "settings://changed";
pub const EV_SHOW_VIEW: &str = "assistant://show-view";

/// `SettingsChanged` in api.ts.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsChanged {
    pub document: Document,
    pub changed: Vec<String>,
    pub by: Actor,
}

/// `SettingActionResult` in api.ts.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionResult {
    pub ok: bool,
    pub message: String,
    pub error_kind: Option<String>,
    pub document: Document,
}

/// `ShowView` in api.ts.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowViewDto {
    pub view: View,
    /// The settings section to bring into view (`huggingface`), if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
}

/// `showSettingsSection` in api.ts: the user's click on "enter the
/// token" (New voice's model picker, the Models screen).
#[tauri::command]
pub fn show_settings_section(app: AppHandle, section: String) {
    open_settings_at(&app, &section);
}

/// The window's settings, at `section` (the Hugging Face token, from the
/// stage's token step): the app's window is shown and focused.
pub fn open_settings_at(app: &AppHandle, section: &str) {
    log::info!("settings shown at {section}");
    if let Some(w) = crate::stage::main_window(app) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    emit(
        app,
        EV_SHOW_VIEW,
        ShowViewDto {
            view: View::Settings,
            section: Some(section.to_string()),
        },
    );
}

/// The facts the document needs now.
pub async fn context(app: &AppHandle) -> Ctx {
    let state = app.state::<AppState>();
    let voices = state.engine.list_voices().await;
    let models = state.engine.list_models().await;
    let installed = |m| models.iter().any(|i| i.id == m && i.installed);
    let llm = state.engine.list_llm_models().await;
    let runtime = state.engine.llm_runtime_status().await;
    let stt = state.engine.list_stt_models().await;
    let devices = blocking(|| {
        (
            cs_audio::list_input_devices().unwrap_or_default(),
            cs_audio::list_output_devices().unwrap_or_default(),
        )
    })
    .await
    .unwrap_or_default();
    // The NVIDIA probe runs a program the first time.
    let audiocpp_options = blocking(|| {
        let target = cs_engine::llm::runtime::current_target();
        cs_engine::audiocpp::build_options(&target, cs_engine::hardware::nvidia())
    })
    .await
    .unwrap_or_default();
    let audiocpp_detected = state.engine.audiocpp_detected().await;
    let item = |d: &cs_audio::DeviceInfo| Item::new(&d.id, &d.name, true);
    let fallbacks = state.device_fallback.view();
    Ctx {
        voices: voices
            .iter()
            .map(|v| VoiceCtx {
                id: v.id.clone(),
                name: v.name.clone(),
                model: v.model,
                language: v.language.clone(),
                installed: installed(v.model),
            })
            .collect(),
        llm_models: llm
            .iter()
            .map(|m| Item::new(&m.id, &m.name, m.installed))
            .collect(),
        llm_selected: state.engine.active_llm_model().id.to_string(),
        llm_supported: runtime.supported,
        llm_runtime_installed: runtime.installed,
        stt_models: stt
            .iter()
            .map(|m| Item::new(&m.id, &m.name, m.installed))
            .collect(),
        stt_active: stt.iter().find(|m| m.active).map(|m| m.id.clone()),
        inputs: devices.0.iter().map(item).collect(),
        outputs: devices.1.iter().map(item).collect(),
        input_fallback: fallbacks.input.as_ref().map(|f| {
            f.using_name
                .clone()
                .unwrap_or_else(|| "the system default".into())
        }),
        output_fallback: fallbacks.output.as_ref().map(|f| {
            f.using_name
                .clone()
                .unwrap_or_else(|| "the system default".into())
        }),
        provider_models: app
            .try_state::<Assistant>()
            .map(|a| a.cached_models())
            .unwrap_or_default(),
        fresh_token: None,
        cli_status: app
            .try_state::<crate::cli_brain::CliBrains>()
            .map(|c| {
                ProviderKind::ALL
                    .into_iter()
                    .filter(|k| k.is_cli())
                    .filter_map(|k| c.cached_status(k).map(|st| (k, st)))
                    .collect()
            })
            .unwrap_or_default(),
        owner: crate::owner::settings_ctx(app).await,
        default_voice_languages: if installed(cs_engine::first_voice::default_voices().model()) {
            let mut langs: Vec<String> = cs_engine::default_voices::all()
                .iter()
                .map(|d| d.language.clone())
                .collect();
            langs.dedup();
            langs
        } else {
            Vec::new()
        },
        audiocpp_options,
        audiocpp_detected,
    }
}

/// The assistant is in use and its brain can answer: not declined in the
/// setup wizard and the active provider ready (`settings::assistant_active`
/// over `settings_doc::brain_ready`). The one predicate behind the
/// microphone at launch, the greeting and the window's launch destination.
/// A vendor CLI not checked yet counts as ready: its first turn checks.
pub async fn assistant_ready(app: &AppHandle) -> bool {
    let ctx = context(app).await;
    let s = app.state::<AppState>().settings.lock().await.clone();
    settings::assistant_active(&s, settings_doc::brain_ready(&s, &ctx))
}

pub async fn document(app: &AppHandle) -> Document {
    let ctx = context(app).await;
    let state = app.state::<AppState>();
    let s = state.settings.lock().await.clone();
    settings_doc::document(&s, &ctx, state.settings_revision.load(Ordering::SeqCst))
}

/// Applies `patch` for `actor`, all or nothing: validation, save, side
/// effects, then `settings://changed`. A refused patch is an `Ok` outcome
/// with `applied: false`; `Err` only when the file could not be written.
pub async fn patch(
    app: &AppHandle,
    patch: Map<String, Value>,
    actor: Actor,
) -> Result<PatchOutcome> {
    patch_via(app, patch, actor, "the settings").await
}

/// [`patch`] from `via` (logged when it turns the voice filter on or off:
/// the settings, the stage's or the window's ignored line).
pub(crate) async fn patch_via(
    app: &AppHandle,
    patch: Map<String, Value>,
    actor: Actor,
    via: &'static str,
) -> Result<PatchOutcome> {
    patch_at_revision_via(app, patch, actor, None, via).await
}

/// A spoken switch must still address the settings that were announced.
pub(crate) async fn patch_at_revision(
    app: &AppHandle,
    patch: Map<String, Value>,
    actor: Actor,
    expected: Option<u64>,
) -> Result<PatchOutcome> {
    patch_at_revision_via(app, patch, actor, expected, "the settings").await
}

async fn patch_at_revision_via(
    app: &AppHandle,
    patch: Map<String, Value>,
    actor: Actor,
    expected: Option<u64>,
    via: &'static str,
) -> Result<PatchOutcome> {
    let state = app.state::<AppState>();
    let mut ctx = context(app).await;
    ctx.fresh_token = cs_server::generate_token().ok();
    let (before_state, after_state, applied) = {
        let mut current = state.settings.lock().await;
        if expected
            .is_some_and(|revision| revision != state.settings_revision.load(Ordering::SeqCst))
        {
            return Err(Error::InvalidArgument(
                "Settings changed during the brain switch. Please choose again.".into(),
            ));
        }
        let before = SettingsChangeSnapshot::from(&*current);
        match settings_doc::apply(&current, &ctx, &patch, actor) {
            Err(results) => {
                drop(current);
                let keys: Vec<&String> = results
                    .iter()
                    .filter(|(_, r)| r.code != KeyCode::Ok && r.code != KeyCode::NotApplied)
                    .map(|(k, _)| k)
                    .collect();
                log::info!("settings change by {actor:?} refused: {keys:?}");
                return Ok(PatchOutcome {
                    applied: false,
                    results,
                    document: document(app).await,
                });
            }
            Ok(a) => {
                if a.settings.owner_voice_gate != current.owner_voice_gate {
                    log::info!(
                        "owner gate: the voice filter turned {} by {actor:?} through {via}",
                        if a.settings.owner_voice_gate == Some(false) {
                            "off"
                        } else {
                            "on"
                        }
                    );
                }
                if a.settings != *current {
                    let path = state.settings_path.clone();
                    let copy = a.settings.clone();
                    blocking(move || settings::save(&path, &copy).map_err(|e| Error::io(path, e)))
                        .await??;
                    *current = a.settings.clone();
                    state.settings_revision.fetch_add(1, Ordering::SeqCst);
                    // The engine reads the models' parameters at each
                    // generation.
                    crate::state::sync_engine(&state.engine, &a.settings);
                }
                let after = SettingsChangeSnapshot::from(&a.settings);
                (before, after, a)
            }
        }
    };
    // Keys only: values may be secrets.
    let changed: Vec<String> = patch.keys().cloned().collect();
    log::info!("settings changed by {actor:?}: {changed:?}");
    run_effects(app, &applied.effects).await;
    Box::pin(record_settings_state_changes(
        app,
        &before_state,
        &after_state,
        &applied.settings,
        &patch,
    ))
    .await;
    // A token saved: the models waiting for it are offered once.
    if patch.contains_key("huggingface.token") && state.engine.hf_token_set() {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            crate::model_requests::offer_gated_completion(&app).await;
        });
    }
    // The owner's gate follows the settings (the setting itself, the
    // strictness, the assistant's voice for the clone check).
    if patch
        .keys()
        .any(|k| k.starts_with("owner.") || k == "assistant.voice")
    {
        crate::owner::invalidate(app).await;
        crate::owner::refresh(app);
    }
    let doc = document(app).await;
    emit(
        app,
        EV_SETTINGS_CHANGED,
        SettingsChanged {
            document: doc.clone(),
            changed,
            by: actor,
        },
    );
    Ok(PatchOutcome {
        applied: true,
        results: applied.results,
        document: doc,
    })
}

/// For the dedicated commands: the user's patch, or the reasons it was
/// refused as one error.
pub(crate) async fn patch_user(app: &AppHandle, p: Map<String, Value>) -> Result<()> {
    let out = patch(app, p, Actor::User).await?;
    if out.applied {
        return Ok(());
    }
    let why: Vec<String> = out
        .results
        .values()
        .filter(|r| r.code != KeyCode::Ok && r.code != KeyCode::NotApplied)
        .filter_map(|r| r.message.clone())
        .collect();
    Err(Error::InvalidArgument(why.join(" ")))
}

/// `{key: value}` for [`patch_user`].
pub(crate) fn one(key: &str, value: impl Into<Value>) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert(key.into(), value.into());
    m
}

/// Compact subset of `Settings` compared across a patch so we do not hold a
/// full cloned `Settings` across `.await` points.
struct SettingsChangeSnapshot {
    assistant_provider: ProviderKind,
    llm_model_id: Option<String>,
    provider_model: Option<String>,
    provider_effort: Option<String>,
    assistant_voice_id: Option<String>,
    last_voice_id: Option<String>,
    assistant_speak: bool,
    last_model_id: Option<cs_engine::ModelId>,
}

impl From<&settings::Settings> for SettingsChangeSnapshot {
    fn from(s: &settings::Settings) -> Self {
        let p = s.assistant_providers.get(s.assistant_provider);
        Self {
            assistant_provider: s.assistant_provider,
            llm_model_id: s.llm_model_id.clone(),
            provider_model: p.model.clone(),
            provider_effort: p.effort.clone(),
            assistant_voice_id: s.assistant_voice_id.clone(),
            last_voice_id: s.last_voice_id.clone(),
            assistant_speak: s.assistant_speak,
            last_model_id: s.last_model_id,
        }
    }
}

/// Records state-journal entries (`brain_changed`, `voice_changed`,
/// `tts_changed`) when an applied settings patch changes what is in use.
async fn record_settings_state_changes(
    app: &AppHandle,
    before: &SettingsChangeSnapshot,
    after: &SettingsChangeSnapshot,
    after_settings: &settings::Settings,
    patch: &Map<String, Value>,
) {
    let brain_before = (
        before.assistant_provider,
        before.llm_model_id.as_deref(),
        before.provider_model.as_deref(),
        before.provider_effort.as_deref(),
    );
    let brain_after = (
        after.assistant_provider,
        after.llm_model_id.as_deref(),
        after.provider_model.as_deref(),
        after.provider_effort.as_deref(),
    );
    if brain_before != brain_after {
        let local_model = app.state::<AppState>().engine.active_llm_model().id;
        let info = assistant::brain_info(app, after_settings, local_model);
        let id = if info.model.is_empty() {
            after.assistant_provider.as_str().to_string()
        } else {
            format!("{}/{}", after.assistant_provider.as_str(), info.model)
        };
        let label = info
            .model_name
            .as_deref()
            .filter(|n| !n.is_empty())
            .map(|n| format!("{} ({n})", info.provider_name))
            .unwrap_or_else(|| info.provider_name.clone());
        assistant::record_state_change(app, cs_server::StateChange::brain_changed(&id, &label));
    }

    let voice_or_tts_changed = before.assistant_voice_id != after.assistant_voice_id
        || before.assistant_speak != after.assistant_speak
        || before.last_model_id != after.last_model_id
        || patch.contains_key("voices.defaultModel");
    if voice_or_tts_changed {
        let voices = app.state::<AppState>().engine.list_voices().await;
        let prev_voice = assistant::resolve_voice(
            before.assistant_voice_id.as_deref(),
            before.last_voice_id.as_deref(),
            &voices,
        );
        let next_voice = assistant::resolve_voice(
            after.assistant_voice_id.as_deref(),
            after.last_voice_id.as_deref(),
            &voices,
        );
        if before.assistant_voice_id != after.assistant_voice_id
            || before.assistant_speak != after.assistant_speak
        {
            assistant::record_state_change(
                app,
                cs_server::StateChange::voice_changed(
                    next_voice.as_ref().map(|v| v.id.as_str()),
                    next_voice.as_ref().map(|v| v.name.as_str()),
                ),
            );
        }
        let prev_tts = prev_voice
            .as_ref()
            .map(|v| v.model)
            .or(before.last_model_id);
        let next_tts = next_voice.as_ref().map(|v| v.model).or(after.last_model_id);
        if prev_tts != next_tts
            || (patch.contains_key("voices.defaultModel")
                && before.last_model_id != after.last_model_id)
        {
            let target = next_tts.or(after.last_model_id).unwrap_or_default();
            assistant::record_state_change(
                app,
                cs_server::StateChange::tts_changed(target.as_str(), target.display_name()),
            );
        }
    }
}

async fn run_effects(app: &AppHandle, effects: &[Effect]) {
    let state = app.state::<AppState>();
    for e in effects {
        match e {
            Effect::UnloadLlm => {
                crate::llm_warm::cancel(app);
                state.engine.unload_llm(UnloadReason::Requested).await
            }
            Effect::SelectLlm(id) => {
                if let Err(e) = state.engine.select_llm_model(id).await {
                    log::warn!("could not select the local model {id}: {e}");
                }
            }
            Effect::SelectStt(id) => match state.engine.select_stt_model(id).await {
                Ok(model) => {
                    assistant::record_state_change(
                        app,
                        cs_server::StateChange::stt_activated(&model.id, &model.name),
                    );
                }
                Err(e) => {
                    log::warn!("could not select the speech-to-text model {id}: {e}");
                }
            },
            Effect::ForgetModels(kind) => {
                if let Some(a) = app.try_state::<Assistant>() {
                    a.forget_models(*kind);
                }
            }
            Effect::ListenerConfig => {
                let s = state.settings.lock().await.clone();
                handsfree::apply_settings(app, &s);
            }
            Effect::InputDevice => {
                crate::device_fallback::chosen_changed(app, crate::commands::Direction::Input);
                if state.monitor_on.load(Ordering::SeqCst)
                    && let Err(e) =
                        crate::commands::start_monitor(app.clone(), app.state::<AppState>()).await
                {
                    log::warn!("the level monitor could not move to the new microphone: {e}");
                }
                handsfree::restart_if_on(app).await;
            }
            Effect::OutputDevice => {
                crate::device_fallback::chosen_changed(app, crate::commands::Direction::Output);
            }
            Effect::LocalApi => {
                local_api::apply_settings(app).await;
            }
            Effect::LocalApiToken => local_api::token_changed(app).await,
            Effect::Unblock => assistant::unblock(app, "the settings changed"),
            Effect::Stage => crate::stage::apply_settings(app).await,
            Effect::Web(on) => crate::page::web_changed(app, *on).await,
            Effect::DownloadCap(bytes) => {
                let mem = app.state::<AppState>().engine.downloads().clone();
                let bytes = *bytes;
                let _ = crate::commands::blocking(move || mem.set_max_bytes(bytes)).await;
            }
            Effect::StopCliTools => {
                if let Some(c) = app.try_state::<crate::cli_brain::CliBrains>() {
                    c.stop_mcp().await;
                }
            }
            Effect::WarmLlm => crate::llm_warm::schedule(app, crate::llm_warm::Why::BrainChosen),
            Effect::Telegram => crate::dev_tasks::apply_telegram_settings(app).await,
            Effect::Discord => crate::dev_tasks::apply_discord_settings(app).await,
            Effect::AudiocppBuild => {
                let value = state.settings.lock().await.audiocpp_build.clone();
                state.engine.set_audiocpp_build(value);
                crate::hardware::install_audiocpp(app, std::time::Duration::ZERO);
            }
        }
    }
}

/// Runs an `action` setting for `actor`.
pub async fn run_action(app: &AppHandle, key: &str, actor: Actor) -> Result<ActionResult> {
    let doc = document(app).await;
    let entry = doc
        .entry(key)
        .filter(|e| matches!(e.descriptor, cs_server::settings::Descriptor::Action))
        .ok_or_else(|| Error::InvalidArgument(format!("{key} is not an action")))?;
    if !entry.who.allows(actor) {
        return Err(Error::InvalidArgument(
            cs_server::settings::forbidden_message(key),
        ));
    }
    if let Some(r) = entry.reason.as_ref().filter(|_| !entry.writable) {
        return Err(Error::InvalidArgument(format!("{key}: {}", r.message)));
    }
    let provider = |name: &str| -> Option<ProviderKind> {
        ProviderKind::ALL
            .into_iter()
            .find(|k| key == format!("assistant.{}.{name}", k.as_str()))
    };
    let (ok, message, error_kind) = if let Some(kind) = provider("testConnection") {
        let t = assistant::test_connection(app, kind).await;
        if t.ok {
            assistant::unblock(app, "a connection test succeeded");
        }
        (t.ok, t.message, t.error_kind)
    } else if let Some(kind) = provider("refreshModels") {
        let list = assistant::fetch_models(app, kind, true).await;
        match list.error {
            None => (true, format!("{} model(s).", list.models.len()), None),
            Some(e) => (false, e.message, Some(e.kind)),
        }
    } else if key == "localApi.regenerateToken" {
        let token = cs_server::generate_token()
            .map_err(|e| Error::Internal(format!("no randomness: {e}")))?;
        update_settings(&app.state::<AppState>(), |s| {
            s.local_api_token = Some(token)
        })
        .await?;
        local_api::token_changed(app).await;
        log::info!("local API token regenerated");
        (true, "A new token is in use.".to_string(), None)
    } else if key == "guides.openFolder" {
        let dir =
            crate::guides::dir().ok_or_else(|| Error::Internal("no data directory".into()))?;
        let readme = dir.join("README.txt");
        crate::commands::blocking(move || {
            cs_agent::guides::ensure_folder(&dir)
                .map_err(|e| e.to_string())
                .and_then(|()| {
                    tauri_plugin_opener::reveal_item_in_dir(&readme).map_err(|e| e.to_string())
                })
        })
        .await?
        .map_err(|e| Error::Internal(format!("guides folder: {e}")))?;
        (true, "The guides folder is open.".to_string(), None)
    } else if key == "languages.openFolder" {
        let dir =
            crate::languages::dir().ok_or_else(|| Error::Internal("no data directory".into()))?;
        let readme = dir.join("README.txt");
        crate::commands::blocking(move || {
            crate::languages::ensure_folder(&dir)
                .map_err(|e| e.to_string())
                .and_then(|()| {
                    tauri_plugin_opener::reveal_item_in_dir(&readme).map_err(|e| e.to_string())
                })
        })
        .await?
        .map_err(|e| Error::Internal(format!("language folder: {e}")))?;
        (true, "The language folder is open.".to_string(), None)
    } else if key == "assistant.forgetWebSessions" {
        let n = crate::page::forget_sessions(app, None).await?;
        (true, format!("{n} site session(s) forgotten."), None)
    } else if key == "huggingface.importCliToken" {
        // Read once, on the user's click only: the Hugging Face CLI's token
        // file. The token itself is never logged nor shown.
        match crate::commands::blocking(read_hf_cli_token).await? {
            Some(token) => {
                let mut patch = serde_json::Map::new();
                patch.insert("huggingface.token".into(), token.into());
                patch_user(app, patch).await?;
                log::info!("Hugging Face token taken from the CLI's file");
                (true, "The Hugging Face CLI's token is saved.".to_string(), None)
            }
            None => (
                false,
                "No token from the Hugging Face CLI was found on this computer (hf auth login saves one)."
                    .to_string(),
                Some("not-found".into()),
            ),
        }
    } else if key == "storage.restartNow" {
        // The move happens at the next start, before the engine opens any
        // model file (`models_folder.rs`).
        log::info!("models folder: restart asked to apply it");
        app.request_restart();
        (true, String::new(), None)
    } else if key == "downloads.clear" {
        let mem = app.state::<AppState>().engine.downloads().clone();
        let c = crate::commands::blocking(move || mem.clear()).await?;
        log::info!(
            "download memory emptied: {} source(s), {} bytes; {} in use kept",
            c.sources,
            c.bytes,
            c.kept
        );
        let mb = c.bytes / 1_000_000;
        let msg = if c.kept > 0 {
            format!(
                "Emptied: {} source(s), {mb} MB freed. {} in use now was kept.",
                c.sources, c.kept
            )
        } else {
            format!("Emptied: {} source(s), {mb} MB freed.", c.sources)
        };
        (true, msg, None)
    } else if key == "owner.recordVoice" {
        record_voice(app).await
    } else if key == "owner.deleteVoicePrint" {
        match crate::owner::delete_print(app).await {
            Ok(()) => (true, "Your voice print is deleted.".to_string(), None),
            Err(e) => (false, e.to_string(), Some("failed".into())),
        }
    } else if key == "channels.telegram.testConnection" {
        match crate::dev_tasks::run_telegram_test(app).await {
            Ok(msg) => (true, msg, None),
            Err(e) => (false, e, Some("failed".into())),
        }
    } else if key == "channels.discord.testConnection" {
        match crate::dev_tasks::run_discord_test(app).await {
            Ok(msg) => (true, msg, None),
            Err(e) => (false, e, Some("failed".into())),
        }
    } else if key == "init.replay" {
        match crate::owner::replay_init(app).await {
            Ok(()) => (
                true,
                "The first-run steps are shown on the stage.".to_string(),
                None,
            ),
            Err(e) => (false, e.to_string(), Some("failed".into())),
        }
    } else {
        return Err(Error::InvalidArgument(format!("{key} is not an action")));
    };
    let document = document(app).await;
    if ok {
        emit(
            app,
            EV_SETTINGS_CHANGED,
            SettingsChanged {
                document: document.clone(),
                changed: vec![key.to_string()],
                by: actor,
            },
        );
    }
    Ok(ActionResult {
        ok,
        message,
        error_kind,
        document,
    })
}

/// "Record my voice": the enrolment on the stage, which is shown.
async fn record_voice(app: &AppHandle) -> (bool, String, Option<String>) {
    let Some(h) = app.try_state::<crate::stage::StageHost>() else {
        return (
            false,
            "The stage is not available.".into(),
            Some("unavailable".into()),
        );
    };
    match h
        .workflows
        .start(
            "owner_voice",
            &Map::new(),
            cs_server::workflows::Origin::Click,
        )
        .await
    {
        Ok(_) => {
            emit(
                app,
                EV_SHOW_VIEW,
                ShowViewDto {
                    view: View::Voice,
                    section: None,
                },
            );
            (true, "Recording your voice on the stage.".into(), None)
        }
        Err(e) => (false, e.message, Some("busy".into())),
    }
}

// ---------------------------------------------------------------- commands

/// Whether the window opens on the Assistant at launch (`assistant_ready`).
#[tauri::command]
pub async fn get_assistant_ready(app: AppHandle) -> Result<bool> {
    Ok(assistant_ready(&app).await)
}

#[tauri::command]
pub async fn get_settings_document(app: AppHandle) -> Result<Document> {
    Ok(document(&app).await)
}

#[tauri::command]
pub async fn update_settings_document(
    app: AppHandle,
    patch: Map<String, Value>,
) -> Result<PatchOutcome> {
    self::patch(&app, patch, Actor::User).await
}

#[tauri::command]
pub async fn run_setting_action(app: AppHandle, key: String) -> Result<ActionResult> {
    run_action(&app, &key, Actor::User).await
}

// ---------------------------------------------------------------- tools

/// The settings, for the tools (in-app assistant and MCP agents): the same
/// path as the UI's, with the caller as [`Actor::Assistant`].
pub struct AppSettingsHost {
    pub app: AppHandle,
}

#[async_trait]
impl SettingsHost for AppSettingsHost {
    async fn action(&self, key: &str) -> ApiResult<()> {
        let result = run_action(&self.app, key, Actor::User)
            .await
            .map_err(|e| ApiError::failed(e.to_string()))?;
        if result.ok {
            Ok(())
        } else {
            Err(ApiError::failed(result.message))
        }
    }

    async fn document(&self) -> Document {
        document(&self.app).await
    }

    async fn update(&self, p: Map<String, Value>, actor: Actor) -> ApiResult<PatchOutcome> {
        patch(&self.app, p, actor)
            .await
            .map_err(|e| ApiError::failed(e.to_string()))
    }
}

/// The window, for the in-app assistant's `show_view`.
pub struct AppViews {
    pub app: AppHandle,
}

impl ViewHost for AppViews {
    /// Settings: the app's window, Settings tab. The conversation (`voice`,
    /// and `transcript`, which the stage shows as captions or a
    /// `transcript` block): where `stage.surface` says, like "affiche-toi".
    fn show_view(&self, view: View) -> ApiResult<()> {
        log::info!("assistant: show the {view:?} view");
        if view == View::Settings {
            if !crate::stage::show_in_app(&self.app, view) {
                emit(
                    &self.app,
                    EV_SHOW_VIEW,
                    ShowViewDto {
                        view,
                        section: None,
                    },
                );
            }
            return Ok(());
        }
        let app = self.app.clone();
        tauri::async_runtime::spawn(async move {
            let Some(host) = app.try_state::<crate::stage::StageHost>() else {
                return;
            };
            let w = host.window.clone();
            if let Err(e) = cs_server::stage::StageWindow::open(&*w).await {
                log::warn!("assistant: the conversation could not be shown: {e}");
            }
        });
        Ok(())
    }
}

/// The Hugging Face CLI's token file: `$HF_TOKEN_PATH`, else
/// `$HF_HOME/token`, else `~/.cache/huggingface/token` (huggingface_hub's
/// rules). Called only from the user's click.
fn read_hf_cli_token() -> Option<String> {
    hf_cli_token_with(|k| std::env::var_os(k))
}

/// [`read_hf_cli_token`] over an environment (tests give their own).
fn hf_cli_token_with(env: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<String> {
    let path = env("HF_TOKEN_PATH")
        .map(std::path::PathBuf::from)
        .or_else(|| env("HF_HOME").map(|h| std::path::PathBuf::from(h).join("token")))
        .or_else(|| {
            env(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(|h| {
                std::path::PathBuf::from(h)
                    .join(".cache")
                    .join("huggingface")
                    .join("token")
            })
        })?;
    let text = std::fs::read_to_string(path).ok()?;
    let t = text.trim();
    (t.starts_with("hf_")
        && t.len() < 200
        && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
    .then(|| t.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Hugging Face CLI's file, by its rules: `HF_TOKEN_PATH`, else
    /// `HF_HOME/token`, else `~/.cache/huggingface/token`; anything that
    /// is not a token is refused. Temporary files only.
    #[test]
    fn the_cli_token_is_found_by_the_hub_rules() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let cache = home.join(".cache").join("huggingface");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("token"), "hf_FromHome123\n").unwrap();
        let hf_home = d.path().join("hfhome");
        std::fs::create_dir_all(&hf_home).unwrap();
        std::fs::write(hf_home.join("token"), "hf_FromHfHome456").unwrap();
        let explicit = d.path().join("explicit");
        std::fs::write(&explicit, "hf_Explicit789").unwrap();
        let env = |vars: Vec<(&'static str, std::path::PathBuf)>| {
            move |k: &str| {
                vars.iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.clone().into_os_string())
            }
        };
        let home_var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        assert_eq!(
            hf_cli_token_with(env(vec![(home_var, home.clone())])).as_deref(),
            Some("hf_FromHome123")
        );
        assert_eq!(
            hf_cli_token_with(env(vec![(home_var, home.clone()), ("HF_HOME", hf_home)])).as_deref(),
            Some("hf_FromHfHome456")
        );
        assert_eq!(
            hf_cli_token_with(env(vec![
                (home_var, home),
                ("HF_TOKEN_PATH", explicit.clone())
            ]))
            .as_deref(),
            Some("hf_Explicit789")
        );
        std::fs::write(&explicit, "not a token; rm -rf").unwrap();
        assert_eq!(
            hf_cli_token_with(env(vec![("HF_TOKEN_PATH", explicit)])),
            None
        );
        assert_eq!(hf_cli_token_with(env(vec![])), None);
    }

    #[test]
    fn event_names_and_shapes_match_api_ts() {
        assert_eq!(EV_SETTINGS_CHANGED, "settings://changed");
        assert_eq!(EV_SHOW_VIEW, "assistant://show-view");
        let doc = settings_doc::document(&crate::settings::Settings::default(), &Ctx::default(), 2);
        let v = serde_json::to_value(SettingsChanged {
            document: doc.clone(),
            changed: vec!["assistant.speak".into()],
            by: Actor::Assistant,
        })
        .unwrap();
        assert_eq!(v["by"], "assistant");
        assert_eq!(v["changed"][0], "assistant.speak");
        assert_eq!(v["document"]["revision"], 2);
        let v = serde_json::to_value(ActionResult {
            ok: false,
            message: "m".into(),
            error_kind: Some("auth".into()),
            document: doc,
        })
        .unwrap();
        assert_eq!(v["errorKind"], "auth");
        assert_eq!(
            serde_json::to_value(ShowViewDto {
                view: View::Settings,
                section: None,
            })
            .unwrap(),
            serde_json::json!({"view": "settings"})
        );
    }
}
