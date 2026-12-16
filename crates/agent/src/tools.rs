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

//! The tools the assistant can call: a registry of tool boxes. Today there
//! is one, Clone Studio's tools, the very implementation the MCP
//! server serves (`cs_server::Tools`), called in-process. The consent rule
//! holds because that box has no approval tool and its clone queue handle
//! (`AgentCloneQueue`) can only submit and read.
//!
//! A second box, `web::WebToolBox` (`web_search`, `web_fetch`), is added for
//! the brains without a web of their own when the setting allows it. Other
//! tools would be another [`ToolBox`] added to the registry. Names must stay
//! unique across boxes.

use async_trait::async_trait;
use cs_server::{ToolOutput, ToolSpec, Tools};
use std::sync::Arc;

/// A set of tools.
#[async_trait]
pub trait ToolBox: Send + Sync {
    fn specs(&self) -> Vec<ToolSpec>;
    /// Runs one of this box's tools. `None` if the name is not one of them.
    async fn call(
        &self,
        name: &str,
        args: serde_json::Map<String, serde_json::Value>,
    ) -> Option<ToolOutput>;
}

#[async_trait]
impl ToolBox for Tools {
    fn specs(&self) -> Vec<ToolSpec> {
        Tools::specs(self)
    }

    async fn call(
        &self,
        name: &str,
        args: serde_json::Map<String, serde_json::Value>,
    ) -> Option<ToolOutput> {
        self.run(name, Some(args)).await.ok()
    }
}

#[derive(Clone, Default)]
pub struct ToolRegistry {
    boxes: Vec<Arc<dyn ToolBox>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Clone Studio's tools, as served to MCP clients.
    pub fn studio(tools: Tools) -> Self {
        Self::new().with(Arc::new(tools))
    }

    pub fn with(mut self, b: Arc<dyn ToolBox>) -> Self {
        self.boxes.push(b);
        self
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        self.boxes.iter().flat_map(|b| b.specs()).collect()
    }

    pub fn has(&self, name: &str) -> bool {
        self.boxes
            .iter()
            .any(|b| b.specs().iter().any(|s| s.name == name))
    }

    /// Runs `name`; `None` when no box has it.
    pub async fn call(
        &self,
        name: &str,
        args: serde_json::Map<String, serde_json::Value>,
    ) -> Option<ToolOutput> {
        for b in &self.boxes {
            if b.specs().iter().any(|s| s.name == name) {
                return b.call(name, args).await;
            }
        }
        None
    }
}

/// A short, human-readable line for a call, for the conversation view:
/// `speak "Hello" (voice b7d24e10)`. Arguments are data: shown, never
/// interpreted; long ones are cut.
pub fn describe_call(name: &str, args: &serde_json::Value) -> String {
    let s = |k: &str| args.get(k).and_then(|v| v.as_str()).map(|v| cut(v, 60));
    match name {
        "speak" => {
            let mut out = format!("speak \u{ab} {} \u{bb}", s("text").unwrap_or_default());
            if let Some(v) = s("voice_id") {
                out.push_str(&format!(" (voice {v})"));
            }
            out
        }
        "transcribe_file" => format!("transcribe_file {}", s("path").unwrap_or_default()),
        "listen" => format!(
            "listen {} s",
            args.get("seconds").and_then(|v| v.as_f64()).unwrap_or(5.0)
        ),
        "request_voice_clone" => format!(
            "request_voice_clone \u{ab} {} \u{bb} ({})",
            s("name").unwrap_or_default(),
            s("model").unwrap_or_default()
        ),
        "get_clone_request" => format!("get_clone_request {}", s("request_id").unwrap_or_default()),
        "update_settings" => {
            let keys: Vec<String> = args
                .get("changes")
                .and_then(|c| c.as_object())
                .map(|c| {
                    c.iter()
                        .map(|(k, v)| format!("{} = {}", cut(k, 40), cut(&v.to_string(), 30)))
                        .collect()
                })
                .unwrap_or_default();
            format!("update_settings {}", keys.join(", "))
        }
        "show_view" => format!("show_view {}", s("view").unwrap_or_default()),
        "update_voice" => format!(
            "update_voice {} {}",
            s("voice_id").unwrap_or_default(),
            cut(
                &args
                    .get("tuning")
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
                60
            )
        ),
        "describe_models" => "describe_models".into(),
        "describe_runtime" => "describe_runtime".into(),
        "web_search" => format!(
            "web_search \u{ab} {} \u{bb}",
            s("query").unwrap_or_default()
        ),
        "web_fetch" => format!("web_fetch {}", s("url").unwrap_or_default()),
        "open_page" => match s("url") {
            Some(u) => format!("open_page {u}"),
            None => format!("open_page \u{ab} {} \u{bb}", s("query").unwrap_or_default()),
        },
        "request_model_install"
        | "request_model_removal"
        | "load_tts_model"
        | "list_preset_voices" => format!("{name} {}", s("model_id").unwrap_or_default()),
        "preview_preset_voice" | "add_preset_voice" => format!(
            "{name} {} {}",
            s("model_id").unwrap_or_default(),
            s("preset_id").unwrap_or_default()
        ),
        "request_voice_deletion" => format!(
            "request_voice_deletion {}",
            args.get("voice_ids")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0)
        ),
        "ui_show" | "ui_ask" => format!(
            "{name} {}",
            args.pointer("/scene/type")
                .and_then(|v| v.as_str())
                .unwrap_or("")
        ),
        "stage_window" => format!("stage_window {}", s("action").unwrap_or_default()),
        "workflow_start" => format!("workflow_start {}", s("name").unwrap_or_default()),
        "workflow_answer" => format!(
            "workflow_answer {} = {}",
            s("step_id").unwrap_or_default(),
            cut(
                &args
                    .get("answer")
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
                60
            )
        ),
        other => other.to_string(),
    }
}

/// At most `n` characters, with an ellipsis.
pub fn cut(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(n).collect();
        out.push('…');
        out
    }
}
