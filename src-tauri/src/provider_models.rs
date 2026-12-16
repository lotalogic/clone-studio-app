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

//! The model lists the vendors' programs gave, kept between runs.
//!
//! A program's own list (its machine interface, `cs_agent::cli::models`) is
//! fetched when the provider is set up; without it a new session would show
//! the provider with no model until something asks the program again. The
//! file holds model ids, names and effort levels only: nothing secret, no
//! account data. Hosted providers are not kept: their list needs their key
//! and is fetched each session.
use cs_agent::provider::ProviderKind;
use cs_agent::provider::catalog::ProviderModel;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A provider's models with when they were fetched (ms since the epoch).
pub(crate) type Lists = HashMap<ProviderKind, (Vec<ProviderModel>, u64)>;

const FILE: &str = "provider-models.json";
/// A list longer than this is not a program's model list.
const MAX_MODELS: usize = 500;

#[derive(Serialize, Deserialize)]
struct Kept {
    models: Vec<ProviderModel>,
    at: u64,
}

pub(crate) fn file(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE)
}

/// What was kept: the programs' lists only. A missing or unreadable file is
/// no list (the app then falls back to what it declares for the provider).
pub(crate) fn load(path: &Path) -> Lists {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Lists::new();
    };
    let Ok(kept) = serde_json::from_str::<HashMap<String, Kept>>(&text) else {
        return Lists::new();
    };
    ProviderKind::ALL
        .into_iter()
        .filter(|k| k.is_cli())
        .filter_map(|k| {
            let list = kept.get(k.as_str())?;
            let cli = cs_agent::cli::CliKind::from_provider(k)?;
            // A list kept by an earlier version is read as this one
            // shows it (the provider's own rule).
            (!list.models.is_empty() && list.models.len() <= MAX_MODELS).then(|| {
                (
                    k,
                    (
                        cs_agent::cli::models::normalised(cli, list.models.clone()),
                        list.at,
                    ),
                )
            })
        })
        .collect()
}

/// The file's text for `lists`: the programs' lists, by provider id.
pub(crate) fn text(lists: &Lists) -> String {
    let kept: std::collections::BTreeMap<&str, Kept> = lists
        .iter()
        .filter(|(k, (models, _))| k.is_cli() && !models.is_empty())
        .map(|(k, (models, at))| {
            (
                k.as_str(),
                Kept {
                    models: models.clone(),
                    at: *at,
                },
            )
        })
        .collect();
    // A map of strings and plain values always serialises.
    serde_json::to_string_pretty(&kept).unwrap_or_default()
}

/// Writes the file beside itself first, so a crash leaves the old one.
pub(crate) fn save(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, name: &str) -> ProviderModel {
        ProviderModel {
            display_name: Some(name.into()),
            ..ProviderModel::id_only(id)
        }
    }

    #[test]
    fn a_programs_list_is_kept_and_read_back_a_hosted_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(dir.path());
        assert!(load(&path).is_empty());
        let mut lists = Lists::new();
        lists.insert(
            ProviderKind::AgyCli,
            (
                vec![
                    ProviderModel {
                        efforts: Some(vec!["low".into(), "high".into()]),
                        default_effort: Some("high".into()),
                        ..model("model-a", "Model A")
                    },
                    model("model-b", "Model B"),
                ],
                42,
            ),
        );
        lists.insert(
            ProviderKind::Openai,
            (vec![model("model-c", "Model C")], 43),
        );
        lists.insert(ProviderKind::CodexCli, (vec![], 44));
        save(&path, &text(&lists)).unwrap();
        let back = load(&path);
        assert_eq!(back.len(), 1);
        let (models, at) = &back[&ProviderKind::AgyCli];
        assert_eq!(*at, 42);
        assert_eq!(models, &lists[&ProviderKind::AgyCli].0);
        // A list kept with one entry per level is read as one model per
        // base model, with its levels.
        std::fs::write(
            &path,
            r#"{"agy-cli": {"models": [
                {"id": "model-a-high", "displayName": "Model A (High)", "efforts": []},
                {"id": "model-a-low", "displayName": "Model A (Low)", "efforts": []},
                {"id": "model-b", "displayName": "Model B (Other)", "efforts": []}], "at": 7}}"#,
        )
        .unwrap();
        let (old, _) = &load(&path)[&ProviderKind::AgyCli];
        assert_eq!(
            old.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["model-a", "model-b"]
        );
        assert_eq!(
            old[0].efforts.as_deref(),
            Some(&["low".to_string(), "high".to_string()][..])
        );
        assert_eq!(old[0].default_effort.as_deref(), Some("high"));
        // A hosted provider written by hand into the file is not taken.
        std::fs::write(
            &path,
            r#"{"openai": {"models": [{"id": "model-c"}], "at": 1}}"#,
        )
        .unwrap();
        assert!(load(&path).is_empty());
        // Anything else than the expected shape is no list.
        std::fs::write(&path, "not json").unwrap();
        assert!(load(&path).is_empty());
    }
}
