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

//! The local language models the assistant can run (`LlmModelInfo` in
//! api.ts). One pinned GGUF file each, stored under `<models>/llm/`, served
//! by the managed `llama-server` (see [`super::server`]).
//!
//! The values come from the trial of 2026-11-20 (`~/Dev/llm-trial/RESULTS.md`
//! on the developer's machine): the files' sizes and SHA-256 match the
//! Hugging Face LFS ids at the pinned commits, and the sampling settings are
//! the ones the model cards recommend and the trial used (thinking off).

use crate::models::PinnedFile;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Directory of every LLM file under the models root.
pub const LLM_DIR: &str = "llm";

/// Sampling settings sent with every request to this model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sampling {
    pub temperature: f32,
    pub top_p: f32,
    pub top_k: u32,
    pub min_p: f32,
    pub presence_penalty: Option<f32>,
}

/// One local model: one file, pinned to a commit and a hash.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LlmModel {
    /// Stable id, stored in settings: never rename one.
    pub id: &'static str,
    /// Product name, not translated.
    pub name: &'static str,
    pub repo: &'static str,
    pub revision: &'static str,
    pub file: PinnedFile,
    /// SPDX id of the weights' licence.
    pub license: &'static str,
    /// `--ctx-size` given to the server: the context the agent budgets for.
    pub context_size: u32,
    /// Resident memory measured in the trial with this context (weights,
    /// KV cache, buffers), for the UI's memory notice.
    pub approx_memory_bytes: u64,
    /// The same figure with its source (`facts.rs`): `approx_memory_bytes`
    /// is its planning figure (tested).
    pub memory: crate::facts::MemoryNeed,
    /// Parameter count, from the model's name.
    pub parameters: &'static str,
    /// Quantisation of the file, from its name.
    pub quantization: &'static str,
    pub sampling: Sampling,
    /// Chat template family, e.g. "gemma4", "qwen3.5": informative.
    pub family: &'static str,
}

impl LlmModel {
    /// The file name, as in the repo.
    pub fn file_name(&self) -> &'static str {
        self.file.path.rsplit('/').next().unwrap_or(self.file.path)
    }

    /// Where the file lives under the models root.
    pub fn path_in(&self, models_root: &Path) -> PathBuf {
        models_root.join(LLM_DIR).join(self.file_name())
    }

    /// The file is there with its pinned size. Blocking (one `stat`).
    pub fn installed_in(&self, models_root: &Path) -> bool {
        std::fs::metadata(self.path_in(models_root))
            .is_ok_and(|m| m.is_file() && m.len() == self.file.size)
    }
}

pub const LLM_MODELS: &[LlmModel] = &[
    // 93 % on the trial's 33 French requests, 0 malformed tool calls of 162.
    LlmModel {
        id: "gemma-4-12b-it-q4_k_m",
        name: "Gemma 4 12B it (Q4_K_M)",
        repo: "unsloth/gemma-4-12b-it-GGUF",
        revision: "fc034cfff751157913579611efad8462ac1be606",
        file: PinnedFile {
            path: "gemma-4-12b-it-Q4_K_M.gguf",
            size: 7_121_861_440,
            sha256: "0a270ec9fe6b34f4a0d33992b6135117b484ebc4766ab76b51d4ae8c457e4c42",
        },
        license: "Apache-2.0",
        context_size: 16_384,
        approx_memory_bytes: 9_500_000_000,
        memory: crate::facts::MemoryNeed::Measured {
            min_bytes: 8_000_000_000,
            max_bytes: 9_500_000_000,
            note: "llama-server's resident memory in the local model trial of 2026-11-20 on the \
                   M2 Pro (~/Dev/llm-trial/RESULTS.md): 7.7 GB after loading at a 16k context \
                   (7.1 GB of mapped weights), 8.1 GB at the peak of the benchmark, 9.5 GB at \
                   the peak of the 99-request suite",
        },
        parameters: "12B",
        quantization: "Q4_K_M",
        sampling: Sampling {
            temperature: 1.0,
            top_p: 0.95,
            top_k: 64,
            min_p: 0.0,
            presence_penalty: None,
        },
        family: "gemma4",
    },
    // Faster and ~3 GB lighter, but 70 % in the trial with thinking off (it
    // tends to describe an action instead of calling the tool).
    LlmModel {
        id: "qwen3.5-9b-q4_k_m",
        name: "Qwen3.5 9B (Q4_K_M)",
        repo: "unsloth/Qwen3.5-9B-GGUF",
        revision: "3885219b6810b007914f3a7950a8d1b469d598a5",
        file: PinnedFile {
            path: "Qwen3.5-9B-Q4_K_M.gguf",
            size: 5_680_522_464,
            sha256: "03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8",
        },
        // Apache-2.0 per the Qwen model card; not re-checked against the
        // repo at the pinned commit (the trial notes do not record it).
        license: "Apache-2.0",
        context_size: 16_384,
        approx_memory_bytes: 6_400_000_000,
        memory: crate::facts::MemoryNeed::Measured {
            min_bytes: 6_400_000_000,
            max_bytes: 6_400_000_000,
            note: "llama-server's resident memory in the local model trial of 2026-11-20 on the \
                   M2 Pro (~/Dev/llm-trial/RESULTS.md): about 6.4 GB at a 16k context, measured \
                   next to an idle OmniVoice sidecar",
        },
        parameters: "9B",
        quantization: "Q4_K_M",
        sampling: Sampling {
            temperature: 0.7,
            top_p: 0.8,
            top_k: 20,
            min_p: 0.0,
            presence_penalty: Some(1.5),
        },
        family: "qwen3.5",
    },
];

pub const DEFAULT_LLM_MODEL: &str = "gemma-4-12b-it-q4_k_m";

pub fn llm_model(id: &str) -> Option<&'static LlmModel> {
    LLM_MODELS.iter().find(|m| m.id == id)
}

pub fn default_llm_model() -> &'static LlmModel {
    // The default id is one of the entries (tested).
    llm_model(DEFAULT_LLM_MODEL).unwrap_or(&LLM_MODELS[0])
}

/// `LlmModelInfo` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmModelInfo {
    pub id: String,
    pub name: String,
    pub repo: String,
    pub file: String,
    pub revision: String,
    pub bytes: u64,
    pub sha256: String,
    pub license: String,
    pub context_size: u32,
    pub approx_memory_bytes: u64,
    /// The file is on disk with its pinned size.
    pub installed: bool,
    /// The model the assistant uses (exactly one).
    pub selected: bool,
    /// Loaded in the running `llama-server` now.
    pub loaded: bool,
    pub is_default: bool,
}

impl LlmModelInfo {
    pub fn new(m: &LlmModel, installed: bool, selected: bool, loaded: bool) -> Self {
        Self {
            id: m.id.into(),
            name: m.name.into(),
            repo: m.repo.into(),
            file: m.file.path.into(),
            revision: m.revision.into(),
            bytes: m.file.size,
            sha256: m.file.sha256.into(),
            license: m.license.into(),
            context_size: m.context_size,
            approx_memory_bytes: m.approx_memory_bytes,
            installed,
            selected,
            loaded,
            is_default: m.id == DEFAULT_LLM_MODEL,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_is_consistent() {
        assert_eq!(default_llm_model().id, DEFAULT_LLM_MODEL);
        let mut ids: Vec<_> = LLM_MODELS.iter().map(|m| m.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), LLM_MODELS.len(), "unique ids");
        for m in LLM_MODELS {
            assert_eq!(m.file.sha256.len(), 64, "{}", m.id);
            assert!(m.file.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            assert_eq!(m.revision.len(), 40);
            assert!(m.file_name().ends_with(".gguf"));
            assert!(!m.file.path.contains(".."));
            assert!(m.context_size >= 8192);
            assert!(m.approx_memory_bytes > m.file.size);
        }
    }

    #[test]
    fn paths_and_install_check() {
        let tmp = tempfile::tempdir().unwrap();
        let m = default_llm_model();
        assert_eq!(
            m.path_in(tmp.path()),
            tmp.path().join("llm/gemma-4-12b-it-Q4_K_M.gguf")
        );
        assert!(!m.installed_in(tmp.path()));
        std::fs::create_dir_all(tmp.path().join("llm")).unwrap();
        std::fs::write(m.path_in(tmp.path()), b"short").unwrap();
        assert!(!m.installed_in(tmp.path()), "size checked");
    }

    #[test]
    fn info_serialises_like_api_ts() {
        let v =
            serde_json::to_value(LlmModelInfo::new(&LLM_MODELS[1], true, false, false)).unwrap();
        assert_eq!(v["id"], "qwen3.5-9b-q4_k_m");
        assert_eq!(v["bytes"], 5_680_522_464u64);
        assert_eq!(v["contextSize"], 16384);
        assert_eq!(v["approxMemoryBytes"], 6_400_000_000u64);
        assert_eq!(v["isDefault"], false);
        assert_eq!(v["file"], "Qwen3.5-9B-Q4_K_M.gguf");
        let keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys.len(), 14, "{keys:?}");
    }
}
