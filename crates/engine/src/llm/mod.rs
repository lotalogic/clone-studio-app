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

//! The local language model of the assistant: a registry of GGUF files
//! ([`registry`]), llama.cpp's `llama-server` installed from its pinned
//! release ([`runtime`]) and run as a managed process ([`server`]).
//!
//! The engine decides when the model may be in memory (`Engine::llm_session`,
//! the memory rule shared with the TTS models); the agent that talks to the
//! server lives in `cs-agent`.

pub mod gpu;
pub mod memory;
pub mod registry;
pub mod runtime;
pub mod server;

pub use memory::{MemoryFit, MemoryProbe, MemoryShortfall};
pub use registry::{
    DEFAULT_LLM_MODEL, LLM_DIR, LLM_MODELS, LlmModel, LlmModelInfo, Sampling, default_llm_model,
    llm_model,
};
pub use runtime::{LLAMA_ASSETS, LLAMA_DIR_VAR, LlamaAsset, LlamaRuntime, current_asset};
pub use server::{InFlight, LlmEndpoint, LlmServer, LlmServerConfig};

use serde::Serialize;

/// Environment variable naming a folder that already holds model files
/// (development shortcut, see `Engine::install_llm_model`).
pub const LLM_MODEL_DIR_VAR: &str = "CLONE_STUDIO_LLM_MODEL_DIR";

/// `LlmRuntimeInfo` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmRuntimeInfo {
    /// `llama-server` and its libraries are in `runtimes/llama/`.
    pub installed: bool,
    /// llama.cpp release tag of the installed runtime, e.g. "b12588".
    pub build: Option<String>,
    pub bytes: Option<u64>,
    /// This platform can get a runtime: a pinned release exists for it, or
    /// a development folder is set.
    pub supported: bool,
    /// A `llama-server` process runs now.
    pub running: bool,
    /// The model it has loaded.
    pub loaded_model_id: Option<String>,
}
