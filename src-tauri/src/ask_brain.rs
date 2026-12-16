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

//! The host side of `ask_brain` (a one-off question to a named AI): the
//! provider is built from the settings for one request (`cs_agent::ask`),
//! the assistant's own provider, conversation and settings untouched; and
//! the start of the workflow from a spoken request.

use async_trait::async_trait;
use cs_agent::provider::local::EngineLlm;
use cs_agent::{PromptLanguage, ProviderKind};
use cs_lang::mt;
use cs_server::brains::{BrainChoice, BrainsHost};
use cs_server::workflows::ask_brain::{Answer, AskError, AskHost, Exchange, one_off};
use std::sync::Arc;
use tauri::{AppHandle, Manager};
use tokio_util::sync::CancellationToken;

use crate::state::AppState;

pub struct AppAsk {
    pub app: AppHandle,
}

#[async_trait]
impl AskHost for AppAsk {
    async fn ask(
        &self,
        choice: &BrainChoice,
        thread: &[Exchange],
        question: &str,
        stop: &CancellationToken,
    ) -> Result<Answer, AskError> {
        let state = self.app.state::<AppState>();
        let settings = state.settings.lock().await.clone();
        let lang = PromptLanguage::from_code(&crate::assistant::language_of(&settings));
        let other =
            || AskError::Failed(cs_agent::voice_commands::cause_line(lang, "not-configured"));
        let kind = ProviderKind::ALL
            .into_iter()
            .find(|k| k.as_str() == choice.provider)
            .ok_or_else(other)?;
        // Checked again here: the workflow's listing may be older than the
        // settings (a key removed meanwhile).
        let report = crate::brains::AppBrains(self.app.clone()).brains().await;
        if !one_off(kind.as_str()) || !report.get(kind.as_str()).is_some_and(|b| b.ready()) {
            return Err(other());
        }
        let mut cfg =
            crate::assistant::provider_config(&settings, kind, state.engine.active_llm_model().id);
        if kind != ProviderKind::Local
            && let Some(m) = choice.model.as_deref().filter(|m| !m.is_empty())
        {
            cfg.model = m.to_string();
        }
        if let Some(a) = self.app.try_state::<crate::assistant::Assistant>() {
            cfg.effort = a.effort_in_use(kind, &cfg.model, cfg.effort.take());
        }
        let local: Arc<dyn cs_agent::provider::local::LocalLlm> = Arc::new(EngineLlm {
            engine: state.engine.clone(),
        });
        let provider = cs_agent::build_provider(&cfg, Some(local))
            .map(|p| crate::privacy::provider(&self.app, p))
            .map_err(|e| AskError::Failed(cs_agent::voice_commands::cause_line(lang, e.kind())))?;
        let system = mt!(workflows::ask_brain::SYSTEM);
        match cs_agent::ask::ask_once(provider.as_ref(), &system, thread, question, stop).await {
            Ok(text) => Ok(Answer {
                text,
                model: provider.model().to_string(),
            }),
            Err(_) if stop.is_cancelled() => Err(AskError::Cancelled),
            Err(cs_agent::ProviderError::Cancelled) => Err(AskError::Cancelled),
            Err(e) => {
                log::info!("ask_brain: {} failed ({})", kind.as_str(), e.kind());
                Err(AskError::Failed(cs_agent::voice_commands::cause_line(
                    lang,
                    e.kind(),
                )))
            }
        }
    }
}

/// Starts `ask_brain` for a spoken request ("ask ChatGPT to …"), its words
/// the request the parameters read. The provider's answer may take long:
/// the caller (the listener) is not held behind it; the page shows the
/// progress and the engine says the line that ends it. `Some`: what to say
/// now (the stage is off, or the start failed).
pub async fn start_spoken(app: &AppHandle, text: &str) -> Option<String> {
    let settings = app.state::<AppState>().settings.lock().await.clone();
    let lang = PromptLanguage::from_code(&crate::assistant::language_of(&settings));
    if !settings.stage_enabled {
        return Some(cs_agent::lang::say(
            lang,
            cs_agent::lang::Say::EnableStage,
            &[],
        ));
    }
    app.try_state::<crate::stage::StageHost>()?;
    let (app2, text) = (app.clone(), text.to_string());
    let mut h = tokio::spawn(async move {
        let wf = &app2.state::<crate::stage::StageHost>().workflows;
        // The start is the user's own (a click origin): the engine says
        // the step's line itself once the answer is shown.
        wf.start_for(
            cs_server::workflows::ask_brain::NAME,
            &serde_json::Map::new(),
            cs_server::workflows::Origin::Click,
            &text,
        )
        .await
    });
    let shown = cs_lang::Lang::from_code(lang.code());
    tokio::select! {
        r = &mut h => match r {
            Ok(Ok(_)) => Some(String::new()),
            Ok(Err(e)) => Some(e.shown(shown)),
            Err(e) => {
                log::warn!("ask_brain: the start failed: {e}");
                Some(String::new())
            }
        },
        // Still at work (the provider is answering): it goes on by itself.
        _ = tokio::time::sleep(cs_server::workflows::ANSWER_WAIT) => Some(String::new()),
    }
}
