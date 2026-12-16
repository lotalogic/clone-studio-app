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

//! The assistant's own brain chooser. Listing reads local state and the model
//! catalogs already in memory. All writes go through the settings document.
use crate::{
    assistant::{self, Assistant},
    settings_api, settings_doc, stage,
    state::AppState,
};
use async_trait::async_trait;
use cs_agent::{ProviderKind, provider::catalog};
use cs_engine::llm::memory::{MemoryFit, judge};
use cs_lang::{Lang, tr};
use cs_server::brains::{self, READY, Target};
use cs_server::{
    Actor, ApiError, ApiResult, BrainChoice, BrainEntry, BrainModel, BrainsHost, BrainsReport,
    SwitchOrigin, SwitchOutcome, View, ViewHost,
};
use tauri::{AppHandle, Manager};

pub struct AppBrains(pub AppHandle);

/// Only the explicit provider choice survives the visit to Settings. Keys and
/// privacy consent are always entered there by the user.
#[derive(Default)]
pub struct GuidedSetup(std::sync::Mutex<Option<(BrainChoice, ProviderKind)>>);

#[tauri::command]
pub fn pending_assistant_setup(state: tauri::State<'_, GuidedSetup>) -> Option<String> {
    state
        .0
        .lock()
        .unwrap()
        .as_ref()
        .map(|(choice, _)| choice.provider.clone())
}

/// `listBrainCards` in api.ts: the cards of the stage's list of brains,
/// for the Models screen (`choose_brain::card_views`: the same cards, order
/// and groups).
#[tauri::command]
pub async fn list_brain_cards(app: AppHandle) -> Vec<cs_server::workflows::choose_brain::CardView> {
    let report = AppBrains(app).brains().await;
    cs_server::workflows::choose_brain::card_views(report)
}

/// `chooseBrain` in api.ts: the stage list's own switch, for a click on
/// the Models screen (the user's own act).
#[tauri::command]
pub async fn choose_brain(app: AppHandle, choice: BrainChoice) -> Result<(), String> {
    AppBrains(app)
        .switch(&choice, SwitchOrigin::Direct)
        .await
        .map(|_| ())
        .map_err(|e| e.message)
}

#[tauri::command]
pub async fn resume_assistant_setup(app: AppHandle) -> Result<(), String> {
    let setup = app.state::<GuidedSetup>();
    let pending = setup.0.lock().unwrap().clone();
    let Some((choice, original)) = pending else {
        return Ok(());
    };
    let state = app.state::<AppState>();
    let settings = state.settings.lock().await.clone();
    if settings.assistant_provider != original
        && settings.assistant_provider.as_str() != choice.provider
    {
        let mut pending = setup.0.lock().unwrap();
        if pending.as_ref() == Some(&(choice, original)) {
            pending.take();
        }
        return Ok(());
    }
    if let Some(kind) = ProviderKind::ALL
        .into_iter()
        .find(|k| k.is_cli() && k.as_str() == choice.provider)
    {
        app.state::<crate::cli_brain::CliBrains>()
            .status(
                kind,
                settings.assistant_providers.get(kind).cli_path.as_deref(),
                true,
            )
            .await;
    }
    let host = AppBrains(app.clone());
    let report = host.brains().await;
    let entry = report
        .get(&choice.provider)
        .ok_or_else(|| "Unknown provider.".to_owned())?;
    if setup.0.lock().unwrap().as_ref() != Some(&(choice.clone(), original)) {
        return Ok(());
    }
    if !entry.ready() {
        return Err(entry
            .user_must
            .clone()
            .unwrap_or_else(|| entry.state.clone()));
    }
    let mut choice = choice;
    if choice.provider == "local" && choice.model.is_none() {
        choice.model = entry
            .models
            .iter()
            .filter(|m| m.installed == Some(true) && m.unavailable.is_none())
            .max_by_key(|m| m.current)
            .map(|m| m.id.clone());
    }
    host.switch(&choice, SwitchOrigin::Direct)
        .await
        .map(|_| ())
        .map_err(|e| e.message)
}

async fn start_setup(
    app: &AppHandle,
    origin: cs_server::workflows::Origin,
) -> ApiResult<Option<String>> {
    let wf = &app.state::<stage::StageHost>().workflows;
    if !app.state::<AppState>().settings.lock().await.stage_enabled {
        AppBrains(app.clone()).open_settings();
        return Ok(None);
    }
    if let Some(active) = wf.status().await
        && active["workflow"] == "choose_brain"
        && active["step"]["id"] == "brain"
    {
        wf.cancel(active["workflow_id"].as_str()).await?;
    }
    let mut args = serde_json::Map::new();
    if !wf.active().await {
        args.insert("setup".into(), true.into());
    }
    let out = wf.start("choose_brain", &args, origin).await?;
    app.state::<GuidedSetup>().0.lock().unwrap().take();
    Ok(out.say)
}

/// The brain choice of the first run, on the stage ("Rejouer
/// l'initialisation").
pub(crate) async fn start_init_setup(app: &AppHandle) {
    if let Err(e) = start_setup(app, cs_server::workflows::Origin::Click).await {
        log::info!(
            "first run: the brain choice could not be shown: {}",
            e.message
        );
    }
}

#[tauri::command]
pub async fn start_assistant_setup(app: AppHandle) -> Result<(), String> {
    crate::page::close(&app).await;
    start_setup(&app, cs_server::workflows::Origin::Click)
        .await
        .map(|_| ())
        .map_err(|e| e.message)
}

fn remedy(code: &str, lang: Lang) -> (&'static str, String) {
    use cs_lang::texts::app_brains::remedy as r;
    let (state, text) = match code {
        "api-key" => ("needs_key", r::API_KEY),
        "model" => ("needs_model", r::MODEL),
        "base-url" => ("needs_endpoint", r::BASE_URL),
        "cli-not-logged-in" => ("not_signed_in", r::CLI_NOT_LOGGED_IN),
        "cli-too-old" => ("cli_too_old", r::CLI_TOO_OLD),
        "cli-untested" => ("cli_untested", r::CLI_UNTESTED),
        "cli-not-found" => ("cli_missing", r::CLI_NOT_FOUND),
        "cli-unchecked" => ("cli_unchecked", r::CLI_UNCHECKED),
        "runtime-unsupported" => ("unsupported", r::RUNTIME_UNSUPPORTED),
        "runtime-missing" => ("runtime_missing", r::RUNTIME_MISSING),
        _ => ("model_not_installed", r::LOCAL_MODEL),
    };
    (state, cs_lang::text(lang, text, &[]))
}

fn model_entry(
    listed: &catalog::ProviderModel,
    name: Option<String>,
    selected: &str,
    efforts: catalog::EffortOptions,
    local: Option<&cs_engine::LlmModelInfo>,
    available: Option<u64>,
    lang: Lang,
) -> BrainModel {
    let fit = local.filter(|m| !m.loaded).map(|m| {
        match (available, judge(m.approx_memory_bytes, available)) {
            (None, _) => "unknown",
            (_, MemoryFit::Fits) => "fits",
            (_, MemoryFit::Tight) => "tight",
            (_, MemoryFit::DoesNotFit) => "does_not_fit",
        }
    });
    let unavailable = local.and_then(|m| {
        if !m.installed {
            return Some(remedy("local-model", lang).1);
        }
        if fit != Some("does_not_fit") {
            return None;
        }
        let needed = cs_engine::facts::gb(m.approx_memory_bytes);
        let free = cs_engine::facts::gb(available.unwrap_or_default());
        Some(tr!(
            lang,
            app_brains::INSUFFICIENT_MEMORY,
            needed = needed,
            free = free
        ))
    });
    BrainModel {
        current: listed.is(selected),
        earlier: listed.earlier,
        variants: listed
            .variants
            .iter()
            .map(|v| cs_server::brains::BrainVariant {
                id: v.id.clone(),
                label: v.label.clone(),
                current: v.id == selected,
            })
            .collect(),
        id: listed.id.clone(),
        name: local.map(|m| m.name.clone()).or(name),
        note: listed.note.clone(),
        efforts: efforts.levels,
        default_effort: efforts.default,
        recommended: false,
        recommended_effort: None,
        installed: local.map(|m| m.installed),
        disk_bytes: local.map(|m| m.bytes),
        memory_bytes: local.map(|m| m.approx_memory_bytes),
        available_bytes: local.and(available),
        fit: fit.map(str::to_owned),
        unavailable,
    }
}

impl AppBrains {
    async fn report(&self, only: Option<&str>) -> (BrainsReport, Lang) {
        let app = &self.0;
        let state = app.state::<AppState>();
        let s = state.settings.lock().await.clone();
        let lang = Lang::from_code(&assistant::language_of(&s));
        let assistant = app.state::<Assistant>();
        let cli = app.state::<crate::cli_brain::CliBrains>();
        let local = state.engine.list_llm_models().await;
        let runtime = state.engine.llm_runtime_status().await;
        let available = state.engine.available_for_llm().await.ok().flatten();
        let mut ctx = settings_doc::Ctx {
            llm_selected: state.engine.active_llm_model().id.into(),
            llm_models: local
                .iter()
                .map(|m| settings_doc::Item::new(&m.id, &m.name, m.installed))
                .collect(),
            llm_supported: runtime.supported,
            llm_runtime_installed: runtime.installed,
            provider_models: assistant.cached_models(),
            ..Default::default()
        };
        let mut entries = Vec::new();
        for kind in ProviderKind::ALL {
            if only.is_some_and(|id| id != kind.as_str()) {
                continue;
            }
            if kind.is_cli()
                && let Some(st) = cli
                    .status(
                        kind,
                        s.assistant_providers.get(kind).cli_path.as_deref(),
                        false,
                    )
                    .await
            {
                ctx.cli_status.insert(kind, st);
            }
            let info = assistant::brain_info_for(app, &s, &ctx.llm_selected, kind);
            let cached = ctx.provider_models.get(&kind);
            let mut ids = cached.cloned().unwrap_or_default();
            let mut source = "fetched";
            if kind == ProviderKind::Local {
                source = "registry";
                ids = local
                    .iter()
                    .map(|m| catalog::ProviderModel::id_only(&m.id))
                    .collect();
            } else if kind == ProviderKind::CodexCli
                && ids.is_empty()
                && let Some(path) = ctx
                    .cli_status
                    .get(&kind)
                    .filter(|st| st.usable && st.logged_in == Some(true))
                    .and_then(|st| st.path.as_deref())
            {
                ids = cli.chooser_models(std::path::Path::new(path)).await;
                source = "catalog";
            } else if matches!(kind, ProviderKind::AgyCli | ProviderKind::OpencodeCli)
                && ids.is_empty()
                && ctx.cli_status.get(&kind).is_some_and(|st| st.usable)
                && cli.take_first_model_probe(kind)
            {
                let list = assistant::fetch_models(app, kind, false).await;
                if !list.models.is_empty() {
                    ids = list.models;
                    source = "fetched";
                }
            }
            if ids.is_empty() {
                ids = catalog::suggested_model_list(kind);
                source = if kind == ProviderKind::ClaudeCli {
                    "claude-code-table"
                } else if ids.is_empty() {
                    "configured"
                } else {
                    "suggested"
                };
            }
            if !info.model.is_empty() && !ids.iter().any(|m| m.is(&info.model)) {
                ids.insert(0, catalog::ProviderModel::id_only(&info.model));
            }
            let best = cs_agent::provider::recommended::recommended(kind, &ids);
            let mut models: Vec<_> = ids
                .iter()
                .map(|m| {
                    let efforts = catalog::effort_options_of(kind, &m.id, Some(m));
                    let local_info = local
                        .iter()
                        .find(|l| kind == ProviderKind::Local && l.id == m.id);
                    model_entry(
                        m,
                        catalog::model_name(kind, &m.id, &ids),
                        &info.model,
                        efforts,
                        local_info,
                        available,
                        lang,
                    )
                })
                .collect();
            // A local model is recommended for this machine (its memory
            // and graphics adapter), not by the conversation ranking.
            let suited = (kind == ProviderKind::Local).then(|| {
                cs_engine::hardware::recommended_llm(&cs_engine::hardware::Hardware::probe()).id
            });
            if let Some(best) = best
                && let Some(m) = models
                    .iter_mut()
                    .find(|m| m.id == suited.unwrap_or(best.model.as_str()))
            {
                m.recommended = true;
                m.recommended_effort = best.effort;
            }
            let missing = settings_doc::provider_missing(&s, &ctx, kind);
            let mut code = missing.as_ref().map(|r| r.code.as_str());
            if kind.is_cli()
                && ctx
                    .cli_status
                    .get(&kind)
                    .is_none_or(|st| st.usable && st.logged_in != Some(true))
            {
                code = Some("cli-unchecked");
            }
            if kind == ProviderKind::Local && runtime.supported {
                code = if !runtime.installed {
                    Some("runtime-missing")
                } else if models.iter().any(|m| m.installed == Some(true)) {
                    None
                } else {
                    Some("local-model")
                };
            }
            let (mut status, mut why) = code
                .map(|c| {
                    let (state, why) = remedy(c, lang);
                    (state, Some(why))
                })
                .unwrap_or((READY, None));
            if kind == ProviderKind::Local
                && status == READY
                && models.iter().all(|m| m.unavailable.is_some())
            {
                status = "does_not_fit";
                why = models
                    .iter()
                    .find(|m| m.installed == Some(true))
                    .and_then(|m| m.unavailable.clone());
            }
            let current = kind == s.assistant_provider;
            let quota = assistant.quota(kind);
            if let Some(reset) = quota
                && status == READY
            {
                status = "quota_exhausted";
                why = Some(quota_line(
                    cs_agent::PromptLanguage::from_code(&assistant::language_of(&s)),
                    reset,
                ));
            }
            entries.push(BrainEntry {
                provider: info.provider,
                name: info.provider_name,
                runs_on: info.runs_on,
                access: kind.access(),
                state: status.into(),
                why: why.clone(),
                user_must: why,
                quota_resets_at: quota.flatten(),
                current,
                model: info.model,
                effort: info.effort,
                models_from: source.into(),
                models,
            });
        }
        (
            BrainsReport {
                brains: entries,
                pending: assistant.pending_brain(),
            },
            lang,
        )
    }

    async fn prepare(
        &self,
        choice: &BrainChoice,
    ) -> ApiResult<(SwitchOutcome, serde_json::Map<String, serde_json::Value>)> {
        let (report, lang) = self.report(Some(&choice.provider)).await;
        let b = report
            .get(&choice.provider)
            .ok_or_else(|| ApiError::invalid("Unknown provider."))?;
        // A provider chosen anew that has no model of its own starts on the
        // one recommended for conversation, with its effort; an explicit
        // model or effort (asked now or saved) is never replaced.
        let saved = match ProviderKind::ALL
            .into_iter()
            .find(|k| k.as_str() == b.provider && *k != ProviderKind::Local)
        {
            Some(k) if choice.model.is_none() && !b.current => {
                let state = self.0.state::<AppState>();
                let s = state.settings.lock().await;
                let e = s.assistant_providers.get(k);
                e.model.is_none().then(|| e.effort.clone())
            }
            _ => None,
        };
        let fill = saved
            .as_ref()
            .and_then(|_| b.models.iter().find(|m| m.recommended));
        let id = fill
            .map(|m| m.id.as_str())
            .or(choice.model.as_deref())
            .unwrap_or(&b.model);
        let model = b.model(id);
        if !b.ready() || model.is_some_and(|m| m.unavailable.is_some()) {
            self.open_settings();
            return Err(ApiError::unavailable(
                model
                    .and_then(|m| m.unavailable.clone())
                    .or_else(|| b.user_must.clone())
                    .unwrap_or_else(|| b.state.clone()),
            ));
        }
        if choice.model.is_some() && model.is_none() {
            return Err(ApiError::invalid(cs_lang::mt!(
                brains::choose::LISTED_MODEL
            )));
        }
        let effort = match choice.effort.as_deref() {
            Some("default") => None,
            Some(e) if model.is_some_and(|m| m.efforts.iter().any(|v| v == e)) => {
                Some(e.to_string())
            }
            Some(_) => {
                return Err(ApiError::invalid(cs_lang::mt!(
                    brains::choose::NO_SUCH_EFFORT
                )));
            }
            None => match (fill, saved.flatten()) {
                (Some(m), None) => m.recommended_effort.clone(),
                _ => b
                    .effort
                    .clone()
                    .filter(|e| model.is_some_and(|m| m.efforts.contains(e))),
            },
        };
        let mut patch = settings_api::one("assistant.provider", b.provider.clone());
        if let Some(id) = fill.map(|m| &m.id).or(choice.model.as_ref()) {
            patch.insert(format!("assistant.{}.model", b.provider), id.clone().into());
        }
        let filled_effort = fill.is_some() && effort.is_some() && b.effort.is_none();
        if (choice.effort.is_some() || filled_effort)
            && model.is_some_and(|m| !m.efforts.is_empty())
        {
            let k = if b.provider == "local" {
                "assistant.local.thinking".into()
            } else {
                format!("assistant.{}.effort", b.provider)
            };
            patch.insert(k, effort.clone().into());
        }
        Ok((
            SwitchOutcome {
                status: "scheduled".into(),
                provider: b.provider.clone(),
                provider_name: b.name.clone(),
                model: id.into(),
                effort,
                say_now: brains::announcement(
                    lang,
                    b,
                    model.and_then(|m| m.name.as_deref()).unwrap_or(id),
                    true,
                ),
            },
            patch,
        ))
    }

    /// Report restricted to the active provider: matches `brains().await.current()`
    /// without probing non-active CLIs, used by `stage::live_state` for both
    /// the stage brain card and the assistant's app-state snapshot.
    pub async fn current_report(&self) -> BrainsReport {
        let provider = self
            .0
            .state::<AppState>()
            .settings
            .lock()
            .await
            .assistant_provider;
        self.report(Some(provider.as_str())).await.0
    }

    /// Called while the turn slot is reserved, after the old provider has finished.
    pub async fn commit(
        &self,
        choice: &BrainChoice,
        origin: SwitchOrigin,
    ) -> ApiResult<SwitchOutcome> {
        let revision = self
            .0
            .state::<AppState>()
            .settings_revision
            .load(std::sync::atomic::Ordering::SeqCst);
        // A stage card can outlive the CLI's sign-in: a switch to another
        // program probes it again before announcing it. A model or effort
        // change within the program in use does not (`probe_on_switch`): it
        // is answering already, and a probe spawns it (seconds).
        if let Some(kind) = ProviderKind::ALL
            .into_iter()
            .find(|k| k.is_cli() && k.as_str() == choice.provider)
        {
            let (current, path) = {
                let state = self.0.state::<AppState>();
                let s = state.settings.lock().await;
                (
                    s.assistant_provider,
                    s.assistant_providers.get(kind).cli_path.clone(),
                )
            };
            self.0
                .state::<crate::cli_brain::CliBrains>()
                .status(kind, path.as_deref(), probe_on_switch(current, kind))
                .await;
        }
        let (mut outcome, patch) = self.prepare(choice).await?;
        stage::toast(&self.0, cs_server::stage::Tone::Info, &outcome.say_now);
        assistant::say(&self.0, &outcome.say_now).await;
        // Cutting the announcement cancels a switch the model asked for. One
        // the user chose themselves (a click, an order matched in code) is
        // applied anyway: speech heard over the announcement is not a refusal,
        // and the workflow that asked has already ended as done.
        if origin == SwitchOrigin::Tool && self.0.state::<Assistant>().switch_cancelled() {
            return Err(ApiError::unavailable("Brain switch cancelled."));
        }
        let result =
            settings_api::patch_at_revision(&self.0, patch, Actor::BrainSwitch, Some(revision))
                .await
                .map_err(|e| ApiError::failed(e.to_string()))?;
        if !result.applied {
            self.open_settings();
            return Err(ApiError::unavailable(
                result
                    .results
                    .values()
                    .filter_map(|r| r.message.as_deref())
                    .collect::<Vec<_>>()
                    .join(" "),
            ));
        }
        assistant::unblock(&self.0, "brain selected");
        outcome.status = "switched".into();
        Ok(outcome)
    }
}

#[async_trait]
impl BrainsHost for AppBrains {
    async fn brains(&self) -> BrainsReport {
        self.report(None).await.0
    }
    async fn switch(&self, choice: &BrainChoice, origin: SwitchOrigin) -> ApiResult<SwitchOutcome> {
        let (out, _) = self.prepare(choice).await?;
        self.0.state::<GuidedSetup>().0.lock().unwrap().take();
        let assistant = self.0.state::<Assistant>();
        if assistant.reserve_switch(choice, origin)? {
            // An idle stage click owns its own slot.
            let result = Box::pin(self.commit(choice, origin)).await;
            assistant.release(&self.0).await;
            return result;
        }
        Ok(out)
    }
    async fn configure(&self, choice: &BrainChoice) -> ApiResult<SwitchOutcome> {
        let state = self.0.state::<AppState>();
        let settings = state.settings.lock().await.clone();
        let lang = Lang::from_code(&assistant::language_of(&settings));
        if let Some(vendor) = cs_agent::cli::install::Vendor::for_choice(&choice.provider) {
            let kind = ProviderKind::ALL
                .into_iter()
                .find(|k| k.is_cli() && k.as_str() == choice.provider);
            let path = kind.and_then(|k| settings.assistant_providers.get(k).cli_path.as_deref());
            let home = cs_agent::cli::platform::user_home()
                .ok_or_else(|| ApiError::unavailable("Home directory unavailable."))?;
            // Installing is a separate, confirmed step (`cli_install`):
            // nothing is installed here.
            let program = vendor.locate(&home, path).await.ok_or_else(|| {
                ApiError::failed(if path.is_some_and(|p| !p.trim().is_empty()) {
                    tr!(
                        lang,
                        app_brains::PROGRAM_NOT_AT_PATH,
                        path = path.unwrap_or_default()
                    )
                } else {
                    tr!(lang, app_brains::NOT_INSTALLED, name = vendor.name())
                })
            })?;
            if let Some(kind) = kind {
                self.0
                    .state::<crate::cli_brain::CliBrains>()
                    .status(kind, path, true)
                    .await;
            } else {
                let mut cmd = tokio::process::Command::new(program);
                cmd.arg("--version").kill_on_drop(true);
                // A console program: no window flashes on Windows.
                cs_engine::children::no_window(&mut cmd);
                let version =
                    tokio::time::timeout(std::time::Duration::from_secs(10), cmd.output())
                        .await
                        .map_err(|_| {
                            ApiError::unavailable(format!("{}: timeout", vendor.program()))
                        })?
                        .map_err(|e| ApiError::failed(e.to_string()))?;
                if !version.status.success() {
                    return Err(ApiError::unavailable(format!(
                        "{} --version failed",
                        vendor.program()
                    )));
                }
                let version = String::from_utf8_lossy(&version.stdout);
                let name = vendor.name();
                // Installed, but no brain of the assistant runs it: said
                // as such on the cards the workflow goes back to, so that
                // the choice never looks made (status `installed`: nothing
                // was selected, the assistant's provider is unchanged).
                // With its signed-in state when the program has a command
                // that says it.
                use cs_agent::cli::signin::SignedIn;
                let msg = match crate::cli_install::signed_in(&self.0, choice).await {
                    Some(SignedIn::Yes) => {
                        tr!(lang, app_brains::CLI_SIGNED_IN_NOT_A_BRAIN_YET, name = name)
                    }
                    Some(SignedIn::No) => {
                        tr!(
                            lang,
                            app_brains::CLI_SIGNED_OUT_NOT_A_BRAIN_YET,
                            name = name
                        )
                    }
                    Some(SignedIn::Unknown) | None => tr!(
                        lang,
                        app_brains::CLI_NOT_A_BRAIN_YET,
                        name = name,
                        version = version.trim()
                    ),
                };
                return Ok(SwitchOutcome {
                    provider: choice.provider.clone(),
                    provider_name: name.into(),
                    model: String::new(),
                    effort: None,
                    status: "installed".into(),
                    say_now: msg,
                });
            }
        }
        let (report, _) = self.report(Some(&choice.provider)).await;
        let entry = report
            .get(&choice.provider)
            .ok_or_else(|| ApiError::invalid("Unknown provider."))?;
        if !entry.ready()
            && !matches!(
                entry.state.as_str(),
                "quota_exhausted" | "does_not_fit" | "unsupported"
            )
        {
            let original = self
                .0
                .state::<AppState>()
                .settings
                .lock()
                .await
                .assistant_provider;
            *self.0.state::<GuidedSetup>().0.lock().unwrap() = Some((choice.clone(), original));
            self.open_settings();
            return Err(ApiError::unavailable(
                entry
                    .user_must
                    .clone()
                    .unwrap_or_else(|| entry.state.clone()),
            ));
        }
        // A program just set up (found, signed in): its own model list is
        // asked now, through its machine interface, so that the setup's
        // model step and the lists show what this program offers. Best
        // effort: a program that gives none leaves what the app declares.
        if let Some(kind) = ProviderKind::ALL
            .into_iter()
            .find(|k| k.is_cli() && k.as_str() == choice.provider)
        {
            let list = assistant::fetch_models(&self.0, kind, true).await;
            if let Some(e) = list.error {
                log::info!("{}: no model list ({})", kind.as_str(), e.kind);
            }
        }
        let mut selected = choice.clone();
        if choice.provider == "local" && choice.model.is_none() {
            selected.model = entry
                .models
                .iter()
                .filter(|m| m.installed == Some(true) && m.unavailable.is_none())
                .max_by_key(|m| m.current)
                .map(|m| m.id.clone());
        }
        self.switch(&selected, SwitchOrigin::Direct).await
    }

    async fn clis(&self) -> Vec<(String, cs_server::CliPresence)> {
        crate::cli_install::clis(&self.0).await
    }
    async fn cli_check(&self, choice: &BrainChoice) -> ApiResult<cs_server::CliCheck> {
        crate::cli_install::check(&self.0, choice).await
    }
    async fn install_cli(
        &self,
        choice: &BrainChoice,
        method: Option<&str>,
        on_line: &cs_server::OnLine,
        stop: &tokio_util::sync::CancellationToken,
    ) -> ApiResult<String> {
        crate::cli_install::run(&self.0, choice, method, on_line, stop).await
    }
    async fn open_sign_in(&self, choice: &BrainChoice) -> ApiResult<()> {
        crate::cli_install::open_sign_in(&self.0, choice, None).await
    }
    async fn open_sign_in_method(&self, choice: &BrainChoice, method: &str) -> ApiResult<()> {
        crate::cli_install::open_sign_in(&self.0, choice, Some(method)).await
    }
    async fn sign_in_start(&self, choice: &BrainChoice, method: &str) -> ApiResult<()> {
        crate::cli_install::sign_in_start(&self.0, choice, method).await
    }
    async fn sign_in_view(&self, choice: &BrainChoice) -> Option<cs_server::CliSignInView> {
        crate::cli_install::sign_in_view(&self.0, choice)
    }
    async fn sign_in_code(&self, choice: &BrainChoice, code: &str) -> ApiResult<()> {
        crate::cli_install::sign_in_code(&self.0, choice, code).await
    }
    fn sign_in_stop(&self) {
        crate::cli_install::sign_in_stop(&self.0);
    }
    async fn terminal_start(&self, choice: &BrainChoice) -> ApiResult<()> {
        crate::cli_install::terminal_start(&self.0, choice).await
    }
    async fn terminal_view(
        &self,
        choice: &BrainChoice,
        seen: Option<u64>,
        wait: std::time::Duration,
    ) -> Option<cs_server::CliTerminalView> {
        crate::cli_install::terminal_view(&self.0, choice, seen, wait).await
    }
    async fn terminal_send(
        &self,
        choice: &BrainChoice,
        input: cs_server::CliTerminalInput,
    ) -> ApiResult<()> {
        crate::cli_install::terminal_send(&self.0, choice, input).await
    }
    async fn signed_in_now(&self, choice: &BrainChoice) -> Option<bool> {
        use cs_agent::cli::signin::SignedIn;
        match crate::cli_install::signed_in_quiet(&self.0, choice).await? {
            SignedIn::Yes => Some(true),
            SignedIn::No => Some(false),
            SignedIn::Unknown => None,
        }
    }
    async fn open_terminal(&self) -> ApiResult<()> {
        crate::cli_install::open_terminal()
    }
    async fn open_install_page(&self, choice: &BrainChoice) -> ApiResult<()> {
        crate::cli_install::open_install_page(choice)
    }

    fn open_settings(&self) {
        let _ = settings_api::AppViews {
            app: self.0.clone(),
        }
        .show_view(View::Settings);
    }
}

pub fn reset_time(message: &str) -> Option<u64> {
    message
        .split_once("resets at Unix time ")?
        .1
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

/// "Limit reached until …", in the assistant language.
pub fn quota_line(lang: cs_agent::PromptLanguage, reset: Option<u64>) -> String {
    use cs_agent::lang::{Say, say};
    let when = reset
        .and_then(|t| chrono::DateTime::from_timestamp(i64::try_from(t).ok()?, 0))
        .map(|d| d.with_timezone(&chrono::Local));
    match when {
        Some(d) => {
            let date = d.format(&cs_agent::lang::date_format(lang)).to_string();
            let time = d.format("%H:%M").to_string();
            say(lang, Say::QuotaUntil, &[("date", &date), ("time", &time)])
        }
        None => say(lang, Say::QuotaReached, &[]),
    }
}

pub async fn command(
    app: &AppHandle,
    cmd: cs_agent::voice_commands::HostCommand,
) -> Option<String> {
    use cs_agent::voice_commands::HostCommand;
    if let HostCommand::AssistantVoice(target) = &cmd {
        let voices = assistant::list_assistant_voices(app.state()).await.ok()?;
        let mut matching = voices
            .iter()
            .filter(|v| brains::normalise(&v.name) == *target);
        let voice = matching.next()?;
        let state = app.state::<AppState>();
        let lang = cs_agent::PromptLanguage::from_code(&assistant::language_of(
            &*state.settings.lock().await,
        ));
        if matching.next().is_some() {
            AppBrains(app.clone()).open_settings();
            return Some(cs_agent::lang::say(
                lang,
                cs_agent::lang::Say::VoiceSeveral,
                &[],
            ));
        }
        let result = settings_api::patch(
            app,
            settings_api::one("assistant.voice", voice.id.clone()),
            Actor::Assistant,
        )
        .await;
        return Some(match result {
            Ok(o) if o.applied => cs_agent::lang::say(
                lang,
                cs_agent::lang::Say::VoiceUsing,
                &[("voice", &voice.name)],
            ),
            Ok(o) => o
                .results
                .values()
                .filter_map(|r| r.message.as_deref())
                .collect::<Vec<_>>()
                .join(" "),
            Err(e) => e.to_string(),
        });
    }
    if cmd == HostCommand::Configure {
        stage::window_command(app, cs_agent::voice_commands::WindowCommand::ClosePage).await;
        return Some(
            match start_setup(app, cs_server::workflows::Origin::Voice).await {
                Ok(say) => say.unwrap_or_default(),
                Err(e) => e.message,
            },
        );
    }
    if cmd == HostCommand::SourceEditing {
        let state = app.state::<AppState>();
        let settings = state.settings.lock().await.clone();
        return Some(
            crate::developer::editing_capability(
                app,
                settings.assistant_provider,
                cs_agent::PromptLanguage::from_code(&assistant::language_of(&settings)),
            )
            .await,
        );
    }
    if cmd == HostCommand::LaunchPreview {
        return crate::developer::spoken_preview(app).await;
    }
    if cmd == HostCommand::SpeechLatency {
        let state = app.state::<AppState>();
        let lang = Lang::from_code(&assistant::language_of(&*state.settings.lock().await));
        return Some(state.speech_timings.report().spoken(lang));
    }
    if let HostCommand::Switch(target) = &cmd
        && let Some(h) = app.try_state::<stage::StageHost>()
        && let Some(out) = h.workflows.spoken_for(Some("choose_brain"), target).await
    {
        return Some(out.say.unwrap_or_default());
    }
    let host = AppBrains(app.clone());
    let (report, lang) = host.report(None).await;
    // One provider's models: the workflow's declared `provider` parameter.
    let mut args = serde_json::Map::new();
    if let HostCommand::ListOf(provider) = &cmd {
        args.insert("provider".into(), provider.clone().into());
    }
    match cmd {
        HostCommand::Current => return Some(brains::current_line(lang, &report)),
        HostCommand::Switch(target) => match brains::match_target(lang, &target, &report)? {
            Target::One(choice) => {
                // Preparing a brain may probe a program or wait for a
                // model: the turn that carries the order does not.
                let a = app.clone();
                return crate::late::spoken(app, lang, async move {
                    let host = AppBrains(a);
                    Some(match host.switch(&choice, SwitchOrigin::Direct).await {
                        Ok(_) => String::new(),
                        Err(e) => e.message,
                    })
                })
                .await;
            }
            Target::Ambiguous => {}
        },
        HostCommand::List | HostCommand::ListOf(_) => {}
        HostCommand::AssistantVoice(_)
        | HostCommand::Configure
        | HostCommand::SourceEditing
        | HostCommand::SpeechLatency
        | HostCommand::LaunchPreview => {
            unreachable!()
        }
    }
    let settings = app.state::<AppState>().settings.lock().await.clone();
    if !settings.stage_enabled {
        host.open_settings();
        let lang = cs_agent::PromptLanguage::from_code(&assistant::language_of(&settings));
        return Some(cs_agent::lang::say(
            lang,
            cs_agent::lang::Say::EnableStage,
            &[],
        ));
    }
    stage::window_command(app, cs_agent::voice_commands::WindowCommand::ClosePage).await;
    let wf = &app.state::<stage::StageHost>().workflows;
    Some(
        match wf
            .start("choose_brain", &args, cs_server::workflows::Origin::Voice)
            .await
        {
            Ok(o) => o.say.unwrap_or_default(),
            Err(e) => e.message,
        },
    )
}

/// Whether a brain switch probes the chosen CLI again (its version and
/// sign-in) rather than trusting its kept status: only when the switch goes
/// to another provider. A model or effort of the provider in use is a change
/// of arguments to a program that already answers.
fn probe_on_switch(current: ProviderKind, chosen: ProviderKind) -> bool {
    current != chosen
}

#[cfg(test)]
mod switch_tests {
    use super::*;

    #[test]
    fn a_model_change_within_the_program_in_use_is_not_probed() {
        assert!(!probe_on_switch(ProviderKind::AgyCli, ProviderKind::AgyCli));
        assert!(probe_on_switch(
            ProviderKind::ClaudeCli,
            ProviderKind::AgyCli
        ));
    }
}
