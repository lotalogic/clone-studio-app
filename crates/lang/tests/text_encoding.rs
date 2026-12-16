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

//! A language file written through a non-UTF-8 code page loses every
//! character outside it to `?` ("R?glages", a CJK line of `??`). Such a
//! file still parses, so nothing else notices: this test refuses a `?`
//! between two letters or two `?` in a row in any language folder.

use std::path::Path;

#[test]
fn language_files_hold_no_characters_lost_to_question_marks() {
    let files = Path::new(env!("CARGO_MANIFEST_DIR")).join("files");
    let mut bad = Vec::new();
    for lang in std::fs::read_dir(&files).expect("files folder").flatten() {
        // The model's files are English prose that may hold addresses
        // ("results?search_query").
        if !lang.path().is_dir() || lang.file_name() == "model" {
            continue;
        }
        for f in std::fs::read_dir(lang.path())
            .expect("language folder")
            .flatten()
        {
            let Ok(text) = std::fs::read_to_string(f.path()) else {
                continue;
            };
            for (n, line) in text.lines().enumerate() {
                let c: Vec<char> = line.chars().collect();
                let lost = c.windows(2).any(|w| w == ['?', '?'])
                    || c.windows(3)
                        .any(|w| w[1] == '?' && w[0].is_alphabetic() && w[2].is_alphabetic());
                if lost {
                    bad.push(format!("{}:{}", f.path().display(), n + 1));
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "characters lost to '?':\n{}",
        bad.join("\n")
    );
}
