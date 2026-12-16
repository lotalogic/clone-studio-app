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

//! Measurement sentences of the examples, per language: one per line in
//! `examples/sentences/<lang>/<name>.txt` (blank lines and `#` comments
//! skipped), read at run time so that no human-language text sits in code.

use std::path::PathBuf;

/// The sentences `name` in `lang` (`--lang`, else French, the language
/// the trials were run in).
pub fn lines(name: &str) -> Vec<String> {
    let lang = std::env::args()
        .skip_while(|a| a != "--lang")
        .nth(1)
        .unwrap_or_else(|| "fr".into());
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples/sentences")
        .join(&lang)
        .join(format!("{name}.txt"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(String::from)
        .collect()
}

/// The one sentence of `name` in `lang`.
#[allow(dead_code)]
pub fn one(name: &str) -> String {
    lines(name).into_iter().next().unwrap_or_default()
}
