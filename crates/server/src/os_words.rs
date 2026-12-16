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

//! The operating system's own names, where a text shown or said names
//! them: macOS's Finder, Windows' File Explorer, a Linux desktop's file
//! manager. The words are in the language files (`os_words.toml`); this
//! module picks the platform's key. The macOS texts are the ones the stage
//! fixtures hold (`tests/stage_fixtures/`); the test helper [`canonical`]
//! maps the other platforms' texts back to them.

use cs_lang::{Lang, Text, mt, texts::os_words as w};

/// The file manager's name in a sentence of a tool's description (English:
/// the model reads it).
pub fn file_manager() -> String {
    if cfg!(target_os = "macos") {
        mt!(os_words::FILE_MANAGER_MACOS)
    } else if cfg!(windows) {
        mt!(os_words::FILE_MANAGER_WINDOWS)
    } else {
        mt!(os_words::FILE_MANAGER_OTHER)
    }
}

fn pick(mac: Text, win: Text, other: Text) -> Text {
    if cfg!(target_os = "macos") {
        mac
    } else if cfg!(windows) {
        win
    } else {
        other
    }
}

/// "Open this folder in the file manager" (`browse_directory`).
pub fn open_in_file_manager(lang: Lang) -> String {
    cs_lang::text(
        lang,
        pick(w::OPEN_FINDER, w::OPEN_EXPLORER, w::OPEN_FILE_MANAGER),
        &[],
    )
}

/// The button opening the system's file dialog (`clone_voice`'s file step);
/// Windows and Linux desktops do not name that dialog after their file
/// manager.
pub fn browse_files(lang: Lang) -> String {
    cs_lang::text(
        lang,
        pick(w::BROWSE_FINDER, w::BROWSE_FILES, w::BROWSE_FILES),
        &[],
    )
}

const PATH_MAC: &str = "/Users/…/message.m4a";
const PATH_WIN: &str = r"C:\Users\…\message.m4a";
const PATH_OTHER: &str = "/home/…/message.m4a";

/// The example path in a "paste the file's path" field: the shape this
/// system's paths have.
pub fn example_audio_path() -> &'static str {
    if cfg!(target_os = "macos") {
        PATH_MAC
    } else if cfg!(windows) {
        PATH_WIN
    } else {
        PATH_OTHER
    }
}

/// `s` with this platform's texts replaced by macOS's, in any language:
/// the stage fixtures are written once, from macOS's texts, and compared on
/// every platform.
#[doc(hidden)]
pub fn canonical(s: &str) -> Option<String> {
    let pairs = [
        (w::OPEN_EXPLORER, w::OPEN_FINDER),
        (w::OPEN_FILE_MANAGER, w::OPEN_FINDER),
        (w::BROWSE_FILES, w::BROWSE_FINDER),
    ];
    for lang in Lang::all() {
        for (from, to) in pairs {
            if s == cs_lang::text(lang, from, &[]) {
                return Some(cs_lang::text(lang, to, &[]));
            }
        }
    }
    match s {
        PATH_WIN | PATH_OTHER => Some(PATH_MAC.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_platform_text_maps_back_to_the_macos_one() {
        let fr = Lang::French;
        let mac_open = cs_lang::text(fr, w::OPEN_FINDER, &[]);
        let got = open_in_file_manager(fr);
        assert_eq!(canonical(&got).unwrap_or(got), mac_open);
        let mac_browse = cs_lang::text(Lang::English, w::BROWSE_FINDER, &[]);
        let got = browse_files(Lang::English);
        assert_eq!(canonical(&got).unwrap_or(got), mac_browse);
        assert_eq!(
            canonical(example_audio_path())
                .as_deref()
                .unwrap_or(PATH_MAC),
            PATH_MAC
        );
        assert_eq!(canonical(PATH_WIN).as_deref(), Some(PATH_MAC));
        assert_eq!(
            canonical(&cs_lang::text(Lang::English, w::OPEN_EXPLORER, &[])),
            Some(cs_lang::text(Lang::English, w::OPEN_FINDER, &[]))
        );
        assert_eq!(canonical("Annuler"), None);
    }
}
