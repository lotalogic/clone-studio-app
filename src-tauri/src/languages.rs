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

//! The user's language folder (`<data root>/lang/`, `cs_lang`): files
//! that correct a word or a text without rebuilding, read at once. Only
//! texts, the lexicon, patterns, matching and numbers are taken from there,
//! never the assistant's prompt; a file that does not parse or check is
//! ignored and listed with why. No tool writes this folder.

use std::path::{Path, PathBuf};

/// The folder's name under the data root.
pub const USER_FOLDER: &str = "lang";

const README: &str = "Clone Studio language files: correct a word or a text without rebuilding.

Copy a file from the app's source (crates/lang/files/<code>/<domain>.toml)
into <code>/ here, keep only the keys you change, and edit them: a text
replaces the shipped text, a concept's list replaces the shipped list.
<code>.toml here may hold [matching] and [numbers]. The assistant's prompt
is never read from this folder. A file that does not parse or check is
ignored; Assistant > Settings > Languages says why. Changes apply within a
few seconds.

Example, fr/voice.toml:

    [lexicon]
    cancel = [\"annule\", \"annuler\", \"laisse tomber\", \"oublie\"]
";

/// `<data root>/lang`, `None` before the root is chosen.
pub fn dir() -> Option<PathBuf> {
    crate::first_run::root().map(|r| r.dir.join(USER_FOLDER))
}

/// Tells cs-lang where the user's files are (at launch, once the root is
/// chosen).
pub fn init(root: &Path) {
    cs_lang::set_user_dir(Some(root.join(USER_FOLDER)));
}

/// Makes the folder and its README.
pub fn ensure_folder(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let readme = dir.join("README.txt");
    if !readme.exists() {
        std::fs::write(readme, README)?;
    }
    // The texts for the model (English only, `cs_lang::mt!`).
    let model = dir.join("model");
    std::fs::create_dir_all(&model)?;
    let readme = model.join("README.txt");
    if !readme.exists() {
        std::fs::write(readme, cs_lang::MODEL_README)?;
    }
    Ok(())
}

/// One line per language for the settings: its name, reviewed or written
/// by a program, how much of the texts and the lexicon it has, and the
/// user's files in use or ignored.
pub fn summary() -> String {
    let mut lines = Vec::new();
    for s in cs_lang::statuses() {
        let pct = |(have, all): (usize, usize)| {
            if all == 0 { 100 } else { have * 100 / all }
        };
        let mut l = format!(
            "{} ({}): {}, texts {} %, words {} %",
            s.name,
            s.lang.code(),
            if s.machine_written {
                "machine-written"
            } else {
                "reviewed"
            },
            pct(s.texts),
            pct(s.concepts),
        );
        if !s.overridden.is_empty() {
            l.push_str(&format!(", {} file(s) of yours in use", s.overridden.len()));
        }
        lines.push(l);
        for (path, why) in &s.invalid {
            lines.push(format!(
                "  {}: ignored ({why})",
                Path::new(path)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            ));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_summary_lists_every_language() {
        let s = super::summary();
        assert_eq!(s.lines().filter(|l| !l.starts_with(' ')).count(), 12);
        assert!(s.contains("Français (fr): reviewed"));
    }

    #[test]
    fn the_folder_gets_its_readme_once() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("lang");
        super::ensure_folder(&dir).unwrap();
        std::fs::write(dir.join("README.txt"), "mine").unwrap();
        super::ensure_folder(&dir).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("README.txt")).unwrap(),
            "mine"
        );
    }
}
