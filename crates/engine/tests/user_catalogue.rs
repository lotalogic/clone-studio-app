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

//! A user catalogue entry (`<root>/catalogue/<id>/entry.toml`) joins the
//! catalogue when the engine starts: its id parses, it is listed, it has a
//! Python engine running in its adapter's environment, and the folder is
//! listed in Artifacts. Its own process: the catalogue is process-wide.

use cs_engine::{Engine, EngineOptions, ModelId};

const ENTRY: &str = r#"
id = "pocket-tts-fr-community"
adapter = "pocket-tts"
name = "Pocket TTS French (community)"
description = "A community fine-tune of Pocket TTS's French model, run by the shipped Pocket TTS adapter."
upstream = ["https://huggingface.co/someone/pocket-tts-fr"]
engine_tag = "pocket-tts-fr-community-1"
profile_file = "voice.safetensors"
sample_rate = 24000
residency = "light"
[license]
code = "MIT"
code_url = "https://github.com/kyutai-labs/pocket-tts/blob/main/LICENSE"
weights = "CC-BY-4.0"
weights_url = "https://huggingface.co/someone/pocket-tts-fr"
commercial_use = true
[capabilities]
clones = false
needs_transcript = false
languages = ["fr"]
streaming = false
speed = false
[[presets]]
id = "fr-a"
name = "A"
language = "fr"
[[files]]
path = "languages/fr/model.safetensors"
repo = "someone/pocket-tts-fr"
revision = "0123456789abcdef0123456789abcdef01234567"
size = 3
sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
[memory]
source = "unknown"
"#;

#[tokio::test]
async fn a_valid_user_entry_is_a_model_like_the_shipped_ones() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let cat = root.join("catalogue");
    std::fs::create_dir_all(cat.join("pocket-tts-fr-community")).unwrap();
    std::fs::write(cat.join("pocket-tts-fr-community/entry.toml"), ENTRY).unwrap();
    std::fs::create_dir_all(cat.join("broken")).unwrap();
    std::fs::write(cat.join("broken/entry.toml"), "id = 3").unwrap();

    assert!("pocket-tts-fr-community".parse::<ModelId>().is_err());
    let engine = Engine::new(root, EngineOptions::default());

    let id: ModelId = "pocket-tts-fr-community".parse().unwrap();
    assert_eq!(id.display_name(), "Pocket TTS French (community)");
    assert!(id.speaks("fr") && !id.speaks("en"));
    let listing = engine.user_catalogue();
    assert_eq!(listing.len(), 2);
    assert!(
        listing
            .iter()
            .any(|e| e.id == "broken" && !e.valid && e.reason.is_some())
    );
    assert!(
        listing
            .iter()
            .any(|e| e.id == "pocket-tts-fr-community" && e.valid)
    );
    assert!("broken".parse::<ModelId>().is_err());

    let models = engine.list_models().await;
    let info = models.iter().find(|m| m.id == id).expect("listed");
    assert!(info.user_entry && info.removable && !info.installed);
    assert_eq!(info.preset_count, 1);
    // Shipped models are not marked as the user's.
    assert!(models.iter().filter(|m| m.user_entry).count() == 1);

    // Installable through the normal path: it has an engine, whose files go
    // to its own folder and whose environment is its adapter's.
    let paths = engine.model_paths(id).await.expect("a python engine");
    assert_eq!(
        paths.model_dir,
        root.join("models/tts/pocket-tts-fr-community")
    );
    assert_eq!(paths.env_dir, root.join("python-envs/pocket-tts"));

    let rows = engine.artifacts().await.unwrap();
    let row = rows.iter().find(|a| a.id == "catalogue").expect("listed");
    assert_eq!(std::path::Path::new(&row.path), cat);
}

/// An entry the assistant proposed and the user accepted joins the running
/// engine: saved under the user catalogue, listed, installable, its files
/// pinned to what the Hub said (a fake Hub here), without a restart.
#[tokio::test]
async fn an_accepted_proposal_joins_the_running_engine() {
    use cs_engine::entry_proposal::{FakeResolver, Proposal, resolve};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let engine = Engine::new(root, EngineOptions::default());
    let sha = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let hub = FakeResolver::default().with_repo(
        "someone/pocket-tts-de",
        "apache-2.0",
        &[("de/model.safetensors", 1234, Some(sha))],
    );
    let p: Proposal = serde_json::from_value(serde_json::json!({
        "id": "pocket-tts-de-live",
        "name": "Pocket TTS German (community)",
        "description": "Another checkpoint for the Pocket TTS adapter.",
        "engine": "python-host",
        "adapter": "pocket-tts",
        "languages": ["de"],
        "presets": [{"id": "de-a", "name": "A", "language": "de"}],
        "files": [{"repo": "someone/pocket-tts-de", "repo_path": "de/model.safetensors",
                   "size": 1, "sha256": "00"}]
    }))
    .unwrap();
    let e = resolve(&p, &hub).await.unwrap();
    // Nothing is written before the user's answer.
    assert!(!root.join("catalogue").exists());
    assert!("pocket-tts-de-live".parse::<ModelId>().is_err());

    let id = engine.add_catalogue_entry(&e).await.unwrap();
    assert_eq!(id.as_str(), "pocket-tts-de-live");
    assert!(
        root.join("catalogue/pocket-tts-de-live/entry.toml")
            .is_file()
    );
    assert!(
        engine
            .user_catalogue()
            .iter()
            .any(|u| u.id == "pocket-tts-de-live" && u.valid)
    );
    let info = engine
        .list_models()
        .await
        .into_iter()
        .find(|m| m.id == id)
        .expect("listed");
    assert!(info.user_entry && !info.installed);
    let paths = engine.model_paths(id).await.expect("an engine");
    assert_eq!(paths.env_dir, root.join("python-envs/pocket-tts"));
    let m = id.manifest().unwrap();
    assert_eq!(m.files[0].size, 1234);
    assert_eq!(m.files[0].sha256, sha);
    let url = m.files[0].source_url("https://huggingface.co").unwrap();
    assert!(url.starts_with("https://huggingface.co/someone/pocket-tts-de/resolve/"));
    assert!(!url.contains("/main/"));
    // Split by language: the plan downloads the resolved size.
    let plan = engine.install_plan(id, &["de".into()]).await;
    if let Some(plan) = plan {
        assert_eq!(plan.bytes, 1234);
    }
    // A second acceptance of the same entry is refused.
    assert!(engine.add_catalogue_entry(&e).await.is_err());
}
