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

//! What `describe_models` would say on this machine, read-only: the app
//! data directory's installed models, the choices in its settings file, and
//! the model processes a running Clone Studio started (from its
//! `run/children.json`), with their resident memory now. Nothing is
//! written, started or loaded.
//!
//! ```sh
//! cargo run -p cs-engine --example models_report -- \
//!   ["$HOME/Library/Application Support/com.clonestudio.app"]
//! ```

use cs_engine::children::ChildEntry;
use cs_engine::facts::{ReportInputs, build, gb};
use cs_engine::{Engine, EngineOptions};
use std::path::PathBuf;

#[tokio::main]
async fn main() {
    let root = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").expect("HOME"))
                .join("Library/Application Support/com.clonestudio.app")
        });
    let settings: serde_json::Value = std::fs::read(root.join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let s = |k: &str| settings.get(k).and_then(|v| v.as_str()).map(String::from);
    // Only `list_models` is used: file checks, nothing written.
    let engine = Engine::new(&root, EngineOptions::default());
    let voices = engine.list_models().await;
    // The running app's children: entries whose parent is alive.
    let children: Vec<ChildEntry> = std::fs::read(root.join("run/children.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let alive = |pid: u32| cs_engine::children::identity(pid).is_some();
    let live: Vec<&ChildEntry> = children
        .iter()
        .filter(|c| alive(c.pid) && alive(c.parent_pid))
        .collect();
    let app_pid = live.first().map(|c| c.parent_pid);
    let llm_loaded = live
        .iter()
        .any(|c| c.kind == "llama-server")
        .then(|| s("llmModelId").unwrap_or_else(|| "gemma-4-12b-it-q4_k_m".into()));
    let inputs = ReportInputs {
        models_root: root.join("models"),
        voice_installed: voices.iter().map(|m| (m.id, m.installed)).collect(),
        voice_active: None,
        voice_paths: vec![],
        stt_active: s("sttModelId").or(Some(cs_engine::DEFAULT_STT_MODEL.into())),
        stt_loaded: None,
        stt_device: None,
        llm_selected: s("llmModelId").or(Some("gemma-4-12b-it-q4_k_m".into())),
        llm_loaded,
        cleaners: vec![(
            cs_engine::clean::deepfilter::DEEPFILTERNET3,
            root.join("models/cleaners/deepfilternet3").exists(),
            None,
        )],
        vad_loaded: None,
        speaker: None,
        processes: live.iter().map(|c| (c.kind.clone(), c.pid)).collect(),
        app_pid,
        total_bytes: cs_engine::llm::memory::total_bytes(),
        available_bytes: cs_engine::llm::memory::available_bytes(),
    };
    let r = build(&inputs, &cs_engine::llm::memory::resident_bytes);
    println!(
        "machine: total {}, available {}, app process {}",
        inputs.total_bytes.map(gb).unwrap_or("?".into()),
        inputs.available_bytes.map(gb).unwrap_or("?".into()),
        r.machine
            .app_resident_bytes
            .map(gb)
            .unwrap_or("not running".into())
    );
    for p in &r.processes {
        println!(
            "process {} (pid {}): {} resident, serves {}",
            p.kind,
            p.pid,
            p.resident_bytes.map(gb).unwrap_or("?".into()),
            p.model.as_deref().unwrap_or("?")
        );
    }
    for m in r.models.iter().filter(|m| m.installed || m.in_use) {
        let need = match (m.memory.min_bytes, m.memory.max_bytes) {
            (Some(a), Some(b)) if a == b => gb(b),
            (Some(a), Some(b)) => format!("{:.1} to {}", a as f64 / 1e9, gb(b)),
            _ => "unknown".into(),
        };
        println!(
            "{:?} {} [{}]{}{}: {} rev {} {:?} q={} params={} licence {}; disk {}; needs {} ({:?}: {}){}{}",
            m.family,
            m.id,
            m.name,
            if m.in_use { " in use" } else { "" },
            if m.loaded == Some(true) {
                " loaded"
            } else {
                ""
            },
            m.repo.as_deref().unwrap_or("-"),
            m.revision
                .as_deref()
                .map(|r| &r[..r.len().min(8)])
                .unwrap_or("-"),
            m.files,
            m.quantization.as_deref().unwrap_or("-"),
            m.parameters.as_deref().unwrap_or("-"),
            m.licence,
            gb(m.disk_bytes),
            need,
            m.memory.source,
            m.memory.note.as_deref().unwrap_or(""),
            m.live_resident_bytes
                .map(|b| format!("; now {}", gb(b)))
                .unwrap_or_default(),
            m.fit
                .as_ref()
                .map(|f| format!("; fit now: {}", f.verdict))
                .unwrap_or_default(),
        );
    }
    let not = r
        .models
        .iter()
        .filter(|m| !m.installed && !m.in_use)
        .count();
    println!("({not} known models not installed)");
}
