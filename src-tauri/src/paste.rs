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

//! "Paste to the assistant" over the app (`docs/stage.md`, "Paste"): what
//! the stage's paste scene needs from the host. The brain a paste goes to,
//! the turn that has it analysed (the content as data), and what each
//! action the user picks does. The rules (the scene, the secret check,
//! what code detects) are cs-server's (`stage::paste`).

use std::sync::Arc;

use cs_agent::message::ImagePart;
use cs_agent::provider::ProviderKind;
use cs_agent::provider::config::leaves_machine;
use cs_server::stage::paste::{
    BrainFacts, PasteAction, PasteView, Pasted, PastedContent, TextKind, action, action_request,
    analysis_request,
};
use serde_json::{Map, Value};
use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// Longest text read aloud by "Read it aloud" (characters).
const READ_ALOUD_CHARS: usize = 4000;

pub struct AppPaste {
    pub app: AppHandle,
}

/// Whether `kind` sees images: the hosted APIs and the CLIs do; a custom
/// endpoint when the user declared it; the local model does not (Gemma's
/// multimodal projector is not installed, and llama-server needs one), nor
/// Antigravity CLI (images in its protocol's prompts were not tried).
pub fn sees_images(kind: ProviderKind, custom_vision: bool) -> bool {
    match kind {
        ProviderKind::Anthropic
        | ProviderKind::Openai
        | ProviderKind::Google
        | ProviderKind::ClaudeCli
        | ProviderKind::CodexCli => true,
        ProviderKind::Custom => custom_vision,
        // opencode's attachments were not tried.
        ProviderKind::Local | ProviderKind::AgyCli | ProviderKind::OpencodeCli => false,
    }
}

/// The assistant's language (the stage's locale).
fn lang(app: &AppHandle) -> cs_lang::Lang {
    cs_lang::Lang::from_code(
        &app.try_state::<crate::stage::StageHost>()
            .map(|h| h.stage.locale())
            .unwrap_or_default(),
    )
}

async fn image_part(path: std::path::PathBuf, media_type: &str) -> Option<ImagePart> {
    let p = path.clone();
    let data = tokio::task::spawn_blocking(move || std::fs::read(p))
        .await
        .ok()?
        .ok()?;
    Some(ImagePart {
        media_type: media_type.into(),
        path,
        data: Arc::from(data),
    })
}

/// Runs one assistant turn for a paste: `shown` is what the conversation
/// view shows of the user's part, `text` what the brain gets.
async fn turn(app: &AppHandle, shown: String, text: String, images: Vec<ImagePart>) {
    if let Err(e) = crate::assistant::paste_turn(app, shown, text, images).await {
        log::info!("paste: no turn ({e})");
        if let Some(h) = app.try_state::<crate::stage::StageHost>() {
            h.stage.toast(
                cs_server::stage::Tone::Info,
                &cs_lang::tr!(lang(app), paste::BUSY),
                Some(5000),
            );
        }
    }
}

#[async_trait::async_trait]
impl cs_server::stage::PasteHost for AppPaste {
    async fn brain(&self) -> BrainFacts {
        let state = self.app.state::<AppState>();
        let s = state.settings.lock().await.clone();
        let kind = s.assistant_provider;
        let local_model = state.engine.active_llm_model().id;
        let info = crate::assistant::brain_info(&self.app, &s, local_model);
        let custom = &s.assistant_providers.custom;
        BrainFacts {
            name: info.provider_name,
            leaves_machine: leaves_machine(kind, custom.base_url.as_deref()),
            sees_images: sees_images(kind, custom.vision.unwrap_or(false)),
        }
    }

    async fn analyse(&self, view: PasteView) {
        let lang = view.lang;
        let request = analysis_request(&view, lang);
        let shown = format!("{} {}", cs_lang::tr!(lang, paste::SHOWN), view.facts_line());
        let images = match &view.pasted.content {
            PastedContent::Image(i) => image_part(i.path.clone(), i.format.media_type())
                .await
                .into_iter()
                .collect(),
            PastedContent::Text { .. } => Vec::new(),
        };
        turn(&self.app, shown, request, images).await;
    }

    async fn act(&self, pasted: Arc<Pasted>, kind: Option<TextKind>, a: PasteAction) {
        let app = &self.app;
        let lang = lang(app);
        let workflows = app
            .try_state::<crate::stage::StageHost>()
            .map(|h| h.workflows.clone());
        let start = |name: &'static str, args: Map<String, Value>| {
            let w = workflows.clone();
            async move {
                if let Some(w) = w
                    && let Err(e) = w
                        .start(name, &args, cs_server::workflows::Origin::Click)
                        .await
                {
                    log::warn!("paste: the workflow {name} did not start: {}", e.message);
                }
            }
        };
        match (a.id.as_str(), &kind) {
            (action::CLONE_VIDEO, Some(TextKind::YouTube(url) | TextKind::Url(url))) => {
                // Only starts the workflow, the link filled in: the user
                // still picks the passage and gives the consent on screen.
                let mut m = Map::new();
                m.insert("url".into(), url.clone().into());
                start("clone_voice", m).await;
            }
            (action::CLONE_FILE, Some(TextKind::AudioPath(path))) => {
                let mut m = Map::new();
                m.insert("path".into(), path.clone().into());
                start("clone_voice", m).await;
            }
            (action::SWITCH_BRAIN, _) => start("choose_brain", Map::new()).await,
            (action::READ_ALOUD, _) => {
                if let PastedContent::Text { text, .. } = &pasted.content {
                    let text: String = text.chars().take(READ_ALOUD_CHARS).collect();
                    crate::assistant::read_aloud(app, &text).await;
                }
            }
            _ => {
                let label = if a.label.is_empty() {
                    a.id.clone()
                } else {
                    a.label.clone()
                };
                turn(app, label.clone(), action_request(&label, lang), Vec::new()).await;
            }
        }
    }

    async fn say(&self, text: &str) {
        crate::assistant::say_alone(&self.app, text).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn which_brains_see_images() {
        for k in [
            ProviderKind::Anthropic,
            ProviderKind::Openai,
            ProviderKind::Google,
            ProviderKind::ClaudeCli,
            ProviderKind::CodexCli,
        ] {
            assert!(sees_images(k, false));
        }
        assert!(!sees_images(ProviderKind::Local, true));
        assert!(!sees_images(ProviderKind::AgyCli, true));
        assert!(!sees_images(ProviderKind::Custom, false));
        assert!(sees_images(ProviderKind::Custom, true));
    }
}
