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

//! The task guides over the app (`cs_agent::guides`): the user's folder
//! under the data root, the guides a request gets, and their list for the
//! settings. No tool reaches this folder: it is written only by the user
//! (and its README once, by the app).

use std::path::PathBuf;
use std::sync::Once;

/// `<data root>/guides`, `None` before the root is chosen.
pub fn dir() -> Option<PathBuf> {
    crate::first_run::root().map(|r| r.dir.join(cs_agent::guides::USER_FOLDER))
}

/// Makes the folder and its README once per launch (on first use).
fn ensure() -> Option<PathBuf> {
    static MADE: Once = Once::new();
    let dir = dir()?;
    MADE.call_once(|| {
        if let Err(e) = cs_agent::guides::ensure_folder(&dir) {
            log::warn!("guides: the folder could not be made: {e}");
        }
    });
    Some(dir)
}

/// The guides' section of this request's system prompt: those for the page
/// shown (`host`) or the user's words. Read at each request (cached by
/// modification time), so an edit applies at once.
pub fn prompt_for(host: Option<&str>, said: &str) -> String {
    let dir = ensure();
    let set = cs_agent::guides::load(dir.as_deref());
    let chosen = cs_agent::guides::relevant(&set, host, said);
    if !chosen.is_empty() {
        log::info!(
            "guides: {}",
            chosen
                .iter()
                .map(|g| g.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    cs_agent::guides::prompt(&chosen)
}

/// One line per guide for the settings (built-in or the user's, hosts,
/// on/off, replaced, cut), then the invalid files.
pub fn summary() -> String {
    let dir = ensure();
    let set = cs_agent::guides::load(dir.as_deref());
    let mut lines: Vec<String> = cs_agent::guides::statuses(&set)
        .into_iter()
        .map(|s| {
            if s.overridden {
                return format!("{}: built-in, replaced by your file", s.id);
            }
            let mut l = format!(
                "{} ({}): {}{}",
                s.id,
                if s.built_in { "built-in" } else { "yours" },
                if s.hosts.is_empty() {
                    "by words".to_string()
                } else {
                    s.hosts.join(", ")
                },
                if s.enabled { "" } else { ", off" }
            );
            if s.truncated {
                l.push_str(&format!(
                    ", cut at {} characters",
                    cs_agent::guides::GUIDE_MAX_CHARS
                ));
            }
            l
        })
        .collect();
    for (path, why) in &set.invalid {
        lines.push(format!(
            "{}: invalid ({why})",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    #[test]
    fn no_tool_writes_the_guides_folder() {
        // The tools' code never names the folder; the page's downloads go
        // to the user's Downloads folder, never under the data root.
        for (name, src) in [
            ("tools.rs", include_str!("../../crates/server/src/tools.rs")),
            (
                "page.rs (server)",
                include_str!("../../crates/server/src/page.rs"),
            ),
            ("page.rs", include_str!("page.rs")),
            ("settings_api.rs", include_str!("settings_api.rs")),
        ] {
            assert!(!src.contains("guides::USER_FOLDER"), "{name}");
            assert!(!src.contains("join(\"guides\")"), "{name}");
        }
        assert!(include_str!("page.rs").contains(".download_dir()"));
    }
}
