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

//! Assistant requests to install or use a model. The MCP tool files a request.
//! A user-approved download runs in the shared install slot. Once it succeeds,
//! activation gets a separate request. Requests expire after ten minutes.

use crate::commands::{emit, now_ms};
use crate::error::{Error, Result};
use cs_server::{
    ApiError, ApiResult, ModelInstallHost, ModelKind, ModelRemovalHost, ModelToInstall,
    ModelToRemove,
};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Manager, State};

/// `ModelInstallRequest | null` in api.ts, on every change.
pub const EV_MODEL_INSTALL_REQUEST: &str = "model-install-request://changed";
pub const EXPIRY_MS: u64 = 10 * 60 * 1000;

/// `ModelInstallRequest` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallRequest {
    pub id: String,
    #[serde(skip)]
    pub online: Option<cs_engine::SttModelInfo>,
    pub source_url: Option<String>,
    pub kind: ModelKind,
    pub model_id: String,
    pub name: String,
    /// 0 when already installed (the request is then only to use it).
    pub download_bytes: u64,
    pub licence: String,
    pub use_it: bool,
    /// Upstream's terms for gated files, verbatim (English).
    pub gate_terms: Option<String>,
    /// Where those terms are accepted (the model's page).
    pub gate_url: Option<String>,
    /// A model split by language: the languages this install takes.
    pub languages: Vec<String>,
    /// Gated cloning parts: taken (`true`) or not, without a token.
    pub cloning: Option<bool>,
    /// A runtime installed just before the model: its name and size.
    pub runtime: Option<(String, u64)>,
    pub created_at: u64,
    pub expires_at: u64,
}

/// `ModelInstallOutcome` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallOutcome {
    pub installed: bool,
    pub used: bool,
}

/// The waiting request, if any. No Tauri here: tested on its own.
#[derive(Default)]
pub struct ModelRequests {
    pending: Mutex<std::collections::VecDeque<InstallRequest>>,
    next: std::sync::atomic::AtomicU64,
    /// "Use model X" asked for a model not installed: once the user has
    /// installed it, the operation goes on (`voice_model::use_model`).
    then_use: Mutex<Option<String>>,
    /// Installed for a workflow that waits for it (`clone_voice`'s model
    /// step): no voices offered after it, the workflow goes on.
    for_workflow: Mutex<Option<String>>,
    /// "Install cloning too": the model to offer again, with its cloning
    /// parts, once a Hugging Face token is saved.
    after_token: Mutex<Option<String>>,
}

impl ModelRequests {
    /// Once `model` is installed through its request, "use model" goes on.
    pub fn then_use(&self, model: &str) {
        *self.then_use.lock().unwrap_or_else(|e| e.into_inner()) = Some(model.to_string());
    }

    /// Whether an install of `model` waits for the user's answer.
    pub fn waiting_for(&self, model: &str, now: u64) -> bool {
        let mut p = self.lock();
        p.retain(|r| now < r.expires_at);
        p.iter().any(|r| r.model_id == model)
    }

    /// Sets request `id` aside until a token is saved (its model offered
    /// again then, with cloning). False: no such request waits.
    pub fn set_aside_for_token(&self, id: &str, now: u64) -> bool {
        match self.take(id, now) {
            Some(r) => {
                *self.after_token.lock().unwrap_or_else(|e| e.into_inner()) = Some(r.model_id);
                true
            }
            None => false,
        }
    }

    fn take_after_token(&self) -> Option<String> {
        self.after_token
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    pub fn for_workflow(&self, model: &str) {
        *self.for_workflow.lock().unwrap_or_else(|e| e.into_inner()) = Some(model.to_string());
    }

    fn take_for_workflow(&self, model: &str) -> bool {
        let mut g = self.for_workflow.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_deref() == Some(model) {
            *g = None;
            true
        } else {
            false
        }
    }

    fn take_then_use(&self, model: &str) -> bool {
        let mut g = self.then_use.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_deref() == Some(model) {
            *g = None;
            true
        } else {
            false
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, std::collections::VecDeque<InstallRequest>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn current(&self, now: u64) -> Option<InstallRequest> {
        let mut p = self.lock();
        p.retain(|r| now < r.expires_at);
        p.front().cloned()
    }

    pub fn file(&self, m: ModelToInstall, now: u64) -> ApiResult<InstallRequest> {
        self.enqueue(m, now, false)
    }

    // A successful install always gets its use card, even if a new request arrived
    // during the download. Other requests still require an empty queue.
    fn enqueue(&self, m: ModelToInstall, now: u64, follow_up: bool) -> ApiResult<InstallRequest> {
        let mut pending = self.lock();
        pending.retain(|r| now < r.expires_at);
        if !follow_up && !pending.is_empty() {
            return Err(ApiError::busy(cs_lang::mt!(
                model_requests::INSTALL_WAITING
            )));
        }
        let n = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let r = InstallRequest {
            id: format!("inst-{now:x}-{n}"),
            source_url: m
                .online
                .as_ref()
                .map(cs_engine::stt::online::source_page)
                .or_else(|| m.gate.as_ref().map(|g| g.url.clone())),
            online: m.online,
            gate_terms: m.gate.as_ref().map(|g| g.terms.clone()),
            gate_url: m.gate.as_ref().map(|g| g.url.clone()),
            languages: m.languages,
            cloning: m.cloning,
            runtime: m.runtime,
            kind: m.kind,
            model_id: m.id,
            name: m.name,
            download_bytes: m.bytes,
            licence: m.licence,
            use_it: m.use_it,
            created_at: now,
            expires_at: now + EXPIRY_MS,
        };
        pending.push_back(r.clone());
        Ok(r)
    }

    pub fn take(&self, id: &str, now: u64) -> Option<InstallRequest> {
        let mut p = self.lock();
        match p.front() {
            Some(r) if r.id == id && now < r.expires_at => p.pop_front(),
            _ => None,
        }
    }
}

/// What installing `model` takes now (its languages, its cloning parts
/// when a token is set), as an install request: built from the engine's
/// facts, never from a model's numbers.
pub async fn voice_install(app: &AppHandle, model: cs_engine::ModelId) -> Result<ModelToInstall> {
    let engine = app.state::<crate::state::AppState>().engine.clone();
    let info = engine
        .list_models()
        .await
        .into_iter()
        .find(|m| m.id == model)
        .ok_or_else(|| Error::InvalidArgument(format!("unknown model {}", model.as_str())))?;
    let plan = engine.install_plan(model, &[]).await;
    let bytes = match &plan {
        Some(p) => p.bytes,
        None if info.installed => 0,
        None => info.install_bytes,
    };
    let gated = model.manifest().is_some_and(|m| m.cloning_gated());
    Ok(ModelToInstall {
        online: None,
        kind: ModelKind::Voice,
        id: model.as_str().to_string(),
        name: info.name.clone(),
        bytes,
        licence: info.license.clone(),
        use_it: false,
        gate: info.gate.clone(),
        languages: plan
            .as_ref()
            .map(|p| p.next.languages.clone())
            .unwrap_or_default(),
        cloning: plan.as_ref().filter(|_| gated).map(|p| p.next.cloning),
        runtime: if bytes > 0 {
            engine.missing_runtime(model).await
        } else {
            None
        },
    })
}

/// The Hugging Face token's setting (`settings_doc`).
const TOKEN_KEY: &str = "huggingface.token";

/// Where "Install cloning too" was pressed: the token is asked there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenAsked {
    /// The stage's card: the stage's own settings view, on the token, so
    /// the user stays in the assistant's view with what it showed.
    Stage,
    /// The window's dialog: the window's settings, at the token.
    Window,
}

/// "Install cloning too (token needed)" (the stage's card, the window's
/// dialog): request `id` is set aside and the Hugging Face token is asked
/// where the press came from; once one is saved, the install is offered
/// again with cloning. Nothing downloads.
pub async fn set_aside_for_token(
    app: &AppHandle,
    id: &str,
    asked: TokenAsked,
) -> cs_server::ApiResult<()> {
    let requests = app.state::<ModelRequests>();
    if !requests.set_aside_for_token(id, now_ms()) {
        return Err(cs_server::ApiError::invalid(cs_lang::mt!(
            model_requests::NOT_WAITING
        )));
    }
    emit(app, EV_MODEL_INSTALL_REQUEST, requests.current(now_ms()));
    log::info!("install set aside until a Hugging Face token is saved");
    let on_stage = match (asked, app.try_state::<crate::stage::StageHost>()) {
        (TokenAsked::Stage, Some(host)) => {
            let args = serde_json::Map::from_iter([("key".into(), TOKEN_KEY.into())]);
            match host
                .workflows
                .start("settings", &args, cs_server::workflows::Origin::Click)
                .await
            {
                Ok(_) => true,
                Err(e) => {
                    log::warn!("the token's setting was not shown on the stage: {e}");
                    false
                }
            }
        }
        _ => false,
    };
    if !on_stage {
        crate::settings_api::open_settings_at(app, "huggingface");
    }
    Ok(())
}

/// `installCloningToo` in api.ts: see [`set_aside_for_token`].
#[tauri::command]
pub async fn install_cloning_too(app: AppHandle, id: String) -> Result<()> {
    set_aside_for_token(&app, &id, TokenAsked::Window)
        .await
        .map_err(|e| Error::InvalidArgument(e.message))
}

/// The models a token just saved can complete: installed without their
/// gated cloning parts (`CloneState::NeedsInstall` of the cloning
/// component, gated). Pure, tested.
pub fn awaiting_token(models: &[cs_engine::ModelInfo]) -> Vec<cs_engine::ModelId> {
    models
        .iter()
        .filter(|m| {
            m.installed
                && m.id.manifest().is_some_and(|x| x.cloning_gated())
                && matches!(
                    m.cloning,
                    Some(cs_engine::CloneState::NeedsInstall {
                        component: cs_engine::Component::Cloning,
                        ..
                    })
                )
        })
        .map(|m| m.id)
        .collect()
}

/// Once a Hugging Face token is saved: the model set aside by "install
/// cloning too", else the first installed model whose gated cloning parts
/// it unlocks, is offered (one install request, which
/// the user confirms; nothing downloads by itself). Once per save.
pub async fn offer_gated_completion(app: &AppHandle) {
    let engine = app.state::<crate::state::AppState>().engine.clone();
    let models = engine.list_models().await;
    let set_aside = app
        .state::<ModelRequests>()
        .take_after_token()
        .and_then(|id| cs_engine::ModelId::named(&id));
    let Some(model) = set_aside.or_else(|| awaiting_token(&models).into_iter().next()) else {
        return;
    };
    match voice_install(app, model).await {
        Ok(m) if m.bytes > 0 => match file_and_show(app, m) {
            Ok(_) => log::info!(
                "token saved: completing {} with its cloning parts is offered",
                model.as_str()
            ),
            Err(e) => log::info!(
                "token saved: completing {} not offered now: {}",
                model.as_str(),
                e.message
            ),
        },
        Ok(_) => {}
        Err(e) => log::warn!("token saved: {}: {e}", model.as_str()),
    }
}

/// Files `m` and shows it (the stage's card, the window's dialog).
pub fn file_and_show(app: &AppHandle, m: ModelToInstall) -> cs_server::ApiResult<InstallRequest> {
    let r = app.state::<ModelRequests>().file(m, now_ms())?;
    log::info!(
        "install of {} ({} bytes) filed: waiting for the user",
        r.model_id,
        r.download_bytes
    );
    emit(app, EV_MODEL_INSTALL_REQUEST, Some(r.clone()));
    Ok(r)
}

/// The tool's host, over the app. Files requests; never downloads.
pub struct AppModelInstall {
    pub app: AppHandle,
}

/// The runtime a voice model's install would download first (the card
/// says it), when it downloads anything.
pub(crate) async fn missing_runtime(app: &AppHandle, m: &ModelToInstall) -> Option<(String, u64)> {
    if m.kind != ModelKind::Voice || m.bytes == 0 {
        return None;
    }
    let model = cs_engine::ModelId::named(&m.id)?;
    let engine = app.state::<crate::state::AppState>().engine.clone();
    engine.missing_runtime(model).await
}

#[async_trait::async_trait]
impl ModelInstallHost for AppModelInstall {
    async fn file(&self, mut model: ModelToInstall) -> ApiResult<String> {
        model.runtime = missing_runtime(&self.app, &model).await;
        let r = self.app.state::<ModelRequests>().file(model, now_ms())?;
        log::info!(
            "assistant asked to install {} ({} bytes): waiting for the user",
            r.model_id,
            r.download_bytes
        );
        emit(&self.app, EV_MODEL_INSTALL_REQUEST, Some(r.clone()));
        Ok(r.id)
    }
}

/// `getModelInstallRequest` in api.ts.
#[tauri::command]
pub fn get_model_install_request(requests: State<'_, ModelRequests>) -> Option<InstallRequest> {
    requests.current(now_ms())
}

/// `answerModelInstallRequest` in api.ts: the user's answer. On `confirm`,
/// installs the model (resolves once installed; cancelled by
/// `cancelModelInstall`), then offers activation if requested.
#[tauri::command]
pub async fn answer_model_install_request(
    app: AppHandle,
    requests: State<'_, ModelRequests>,
    id: String,
    confirm: bool,
) -> Result<InstallOutcome> {
    let r = requests
        .take(&id, now_ms())
        .ok_or_else(|| Error::InvalidArgument(cs_lang::mt!(model_requests::INSTALL_GONE)))?;
    emit(&app, EV_MODEL_INSTALL_REQUEST, requests.current(now_ms()));
    let mut out = InstallOutcome {
        installed: false,
        used: false,
    };
    if !confirm {
        log::info!("the user refused to install {}", r.model_id);
        crate::assistant::record_state_change(
            &app,
            cs_server::StateChange::approval_declined(&r.model_id, Some(&r.name)),
        );
        return Ok(out);
    }
    match r.kind {
        ModelKind::Voice => {
            let model: cs_engine::ModelId =
                serde_json::from_value(serde_json::Value::String(r.model_id.clone()))
                    .map_err(|_| Error::InvalidArgument(format!("unknown model {}", r.model_id)))?;
            if r.download_bytes > 0 {
                let langs = (!r.languages.is_empty()).then(|| r.languages.clone());
                crate::commands::install_model(app.clone(), app.state(), model, langs).await?;
                out.installed = true;
                let then_use = requests.take_then_use(&r.model_id);
                let for_workflow = requests.take_for_workflow(&r.model_id);
                if !then_use && !for_workflow {
                    let (app, m) = (app.clone(), model);
                    tauri::async_runtime::spawn(async move {
                        crate::voice_model::offer_voices_after_install(&app, m).await;
                    });
                }
                if then_use {
                    let (app, id) = (app.clone(), r.model_id.clone());
                    tauri::async_runtime::spawn(async move {
                        if let Err(e) = crate::voice_model::use_model(&app, &id).await {
                            log::warn!("voice model: after the install of {id}: {}", e.message);
                        }
                    });
                }
            }
            if r.use_it && !out.installed {
                crate::commands::set_default_tts_model(app.clone(), model).await?;
                out.used = true;
            }
        }
        ModelKind::SpeechToText => {
            if r.download_bytes > 0 {
                crate::commands::install_stt_source(
                    app.clone(),
                    app.state(),
                    r.model_id.clone(),
                    r.online.as_ref(),
                )
                .await?;
                out.installed = true;
            }
            if r.use_it && !out.installed {
                crate::commands::select_stt_model(app.clone(), app.state(), r.model_id.clone())
                    .await?;
                out.used = true;
            }
        }
    }
    if out.installed && r.use_it {
        requests
            .enqueue(
                ModelToInstall {
                    kind: r.kind,
                    id: r.model_id.clone(),
                    name: r.name.clone(),
                    bytes: 0,
                    licence: r.licence.clone(),
                    use_it: true,
                    online: r.online.clone(),
                    gate: None,
                    languages: Vec::new(),
                    cloning: None,
                    runtime: None,
                },
                now_ms(),
                true,
            )
            .map_err(|e| Error::InvalidArgument(e.message))?;
        emit(&app, EV_MODEL_INSTALL_REQUEST, requests.current(now_ms()));
    }
    log::info!(
        "model {} at the assistant's request, confirmed by the user: installed {}, used {}",
        r.model_id,
        out.installed,
        out.used
    );
    crate::assistant::record_state_change(
        &app,
        cs_server::StateChange::approval_confirmed(&r.model_id, Some(&r.name)),
    );
    Ok(out)
}

// ---------------------------------------------------------------- removals

/// `ModelRemovalRequest | null` in api.ts, on every change.
pub const EV_MODEL_REMOVAL_REQUEST: &str = "model-removal-request://changed";

/// `ModelRemovalRequest` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalRequest {
    pub id: String,
    pub model_id: String,
    pub name: String,
    /// What it takes on disk now.
    pub bytes: u64,
    /// The user's voices made with it: kept, silent until reinstalled.
    pub voices: Vec<String>,
    pub created_at: u64,
    pub expires_at: u64,
}

/// The waiting removal request, if any (one at a time, 10 minutes).
#[derive(Default)]
pub struct ModelRemovals {
    pending: Mutex<Option<RemovalRequest>>,
    next: std::sync::atomic::AtomicU64,
}

impl ModelRemovals {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<RemovalRequest>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn current(&self, now: u64) -> Option<RemovalRequest> {
        let mut p = self.lock();
        if p.as_ref().is_some_and(|r| now >= r.expires_at) {
            *p = None;
        }
        p.clone()
    }

    pub fn file(&self, m: ModelToRemove, now: u64) -> ApiResult<RemovalRequest> {
        if self.current(now).is_some() {
            return Err(ApiError::busy(cs_lang::mt!(
                model_requests::REMOVAL_WAITING
            )));
        }
        let n = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let r = RemovalRequest {
            id: format!("rm-{now:x}-{n}"),
            model_id: m.id,
            name: m.name,
            bytes: m.bytes,
            voices: m.voices,
            created_at: now,
            expires_at: now + EXPIRY_MS,
        };
        *self.lock() = Some(r.clone());
        Ok(r)
    }

    pub fn take(&self, id: &str, now: u64) -> Option<RemovalRequest> {
        let mut p = self.lock();
        match p.as_ref() {
            Some(r) if r.id == id && now < r.expires_at => p.take(),
            _ => None,
        }
    }
}

/// The removal tool's host, over the app. Files requests; never removes.
pub struct AppModelRemoval {
    pub app: AppHandle,
}

#[async_trait::async_trait]
impl ModelRemovalHost for AppModelRemoval {
    async fn protected_voice(&self) -> Option<String> {
        crate::voice_deletion::assistant_voice(&self.app).await
    }

    async fn file(&self, model: ModelToRemove) -> ApiResult<String> {
        let r = self.app.state::<ModelRemovals>().file(model, now_ms())?;
        log::info!(
            "assistant asked to remove {}: waiting for the user",
            r.model_id
        );
        emit(&self.app, EV_MODEL_REMOVAL_REQUEST, Some(r.clone()));
        Ok(r.id)
    }
}

/// `getModelRemovalRequest` in api.ts.
#[tauri::command]
pub fn get_model_removal_request(requests: State<'_, ModelRemovals>) -> Option<RemovalRequest> {
    requests.current(now_ms())
}

/// `answerModelRemovalRequest` in api.ts: the user's answer. On `confirm`,
/// removes the model (`remove_model`), which checks the assistant's voice
/// again. Resolves with whether it was removed.
#[tauri::command]
pub async fn answer_model_removal_request(
    app: AppHandle,
    requests: State<'_, ModelRemovals>,
    id: String,
    confirm: bool,
) -> Result<bool> {
    let r = requests
        .take(&id, now_ms())
        .ok_or_else(|| Error::InvalidArgument(cs_lang::mt!(model_requests::REMOVAL_GONE)))?;
    emit(&app, EV_MODEL_REMOVAL_REQUEST, None::<RemovalRequest>);
    if !confirm {
        log::info!("the user kept {}", r.model_id);
        crate::assistant::record_state_change(
            &app,
            cs_server::StateChange::approval_declined(&r.model_id, Some(&r.name)),
        );
        return Ok(false);
    }
    let model: cs_engine::ModelId = r
        .model_id
        .parse()
        .map_err(|_| Error::InvalidArgument(format!("unknown model {}", r.model_id)))?;
    crate::commands::remove_model(app.clone(), app.state(), model).await?;
    log::info!(
        "model {} removed at the assistant's request, confirmed by the user",
        r.model_id
    );
    crate::assistant::record_state_change(
        &app,
        cs_server::StateChange::approval_confirmed(&r.model_id, Some(&r.name)),
    );
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A token saved offers the installed models whose gated cloning parts
    /// it unlocks, and only those.
    #[test]
    fn a_saved_token_offers_the_models_waiting_for_it() {
        use cs_engine::{CloneState as C, Component, ModelId, ModelInfo};
        let pocket = ModelId::named("pocket-tts").unwrap();
        let with = |id, installed, c| {
            let mut m = ModelInfo::new(id, installed);
            m.cloning = Some(c);
            m
        };
        let parts = C::NeedsInstall {
            component: Component::Cloning,
            bytes: 219_000_000,
        };
        assert_eq!(
            awaiting_token(&[with(pocket, true, parts.clone())]),
            [pocket]
        );
        // Not installed: the normal install, not an offer.
        assert!(awaiting_token(&[with(pocket, false, parts)]).is_empty());
        assert!(awaiting_token(&[with(pocket, true, C::Ready)]).is_empty());
        // Not gated: nothing to do with a token.
        assert!(
            awaiting_token(&[with(
                ModelId::Omnivoice,
                true,
                C::NeedsInstall {
                    component: Component::Cloning,
                    bytes: 1
                }
            )])
            .is_empty()
        );
    }

    #[test]
    fn a_request_set_aside_for_the_token_is_gone_and_remembered() {
        let r = ModelRequests::default();
        let req = r
            .file(
                ModelToInstall {
                    online: None,
                    kind: ModelKind::Voice,
                    id: "pocket-tts".into(),
                    name: "Pocket TTS".into(),
                    bytes: 10,
                    licence: "CC-BY-4.0".into(),
                    use_it: false,
                    gate: None,
                    languages: vec![],
                    cloning: Some(false),
                    runtime: None,
                },
                1,
            )
            .unwrap();
        assert!(r.waiting_for("pocket-tts", 2));
        assert!(r.set_aside_for_token(&req.id, 2));
        assert!(!r.waiting_for("pocket-tts", 3));
        assert_eq!(r.take_after_token().as_deref(), Some("pocket-tts"));
        assert_eq!(r.take_after_token(), None);
    }

    fn m(id: &str) -> ModelToInstall {
        ModelToInstall {
            online: None,
            kind: ModelKind::SpeechToText,
            id: id.into(),
            name: id.into(),
            bytes: 10,
            licence: "MIT".into(),
            use_it: true,
            gate: None,
            languages: Vec::new(),
            cloning: None,
            runtime: None,
        }
    }

    #[test]
    fn one_request_waits_until_answered_or_expired() {
        let r = ModelRequests::default();
        let a = r.file(m("a"), 1_000).unwrap();
        assert_eq!(
            r.file(m("b"), 2_000).unwrap_err().code,
            cs_server::ErrorCode::Busy
        );
        assert!(r.take("x", 2_000).is_none());
        assert_eq!(r.take(&a.id, 2_000), Some(a.clone()));
        assert!(r.current(2_000).is_none());
        let b = r.file(m("b"), 3_000).unwrap();
        assert!(r.take(&b.id, 3_000 + EXPIRY_MS).is_none());
        let j = serde_json::to_value(r.file(m("c"), 3_000 + EXPIRY_MS).unwrap()).unwrap();
        assert_eq!(j["kind"], "speech-to-text");
        assert_eq!(j["modelId"], "c");
        assert_eq!(j["downloadBytes"], 10);
        assert_eq!(j["useIt"], true);
    }

    #[test]
    fn an_activation_waits_behind_a_request_filed_during_download() {
        let requests = ModelRequests::default();
        let download = requests.file(m("first"), 1).unwrap();
        requests.take(&download.id, 2).unwrap();
        let another = requests.file(m("second"), 3).unwrap();
        let mut activation = m("first");
        activation.bytes = 0;
        let follow = requests.enqueue(activation, 4, true).unwrap();
        assert!(requests.take(&follow.id, 5).is_none());
        requests.take(&another.id, 6).unwrap();
        assert_eq!(requests.current(7).unwrap(), follow);
        assert_eq!(requests.take(&follow.id, 8).unwrap().download_bytes, 0);
    }

    #[test]
    fn one_removal_request_waits_until_answered_or_expired() {
        let r = ModelRemovals::default();
        let m = |id: &str| ModelToRemove {
            id: id.into(),
            name: id.into(),
            bytes: 5,
            voices: vec!["Siwis".into()],
        };
        let a = r.file(m("kokoro"), 1_000).unwrap();
        assert_eq!(
            r.file(m("x"), 2_000).unwrap_err().code,
            cs_server::ErrorCode::Busy
        );
        let j = serde_json::to_value(&a).unwrap();
        assert_eq!(j["modelId"], "kokoro");
        assert_eq!(j["voices"][0], "Siwis");
        assert_eq!(r.take(&a.id, 2_000), Some(a));
        assert!(r.current(2_000).is_none());
        let b = r.file(m("kokoro"), 3_000).unwrap();
        assert!(r.take(&b.id, 3_000 + EXPIRY_MS).is_none());
    }
}
