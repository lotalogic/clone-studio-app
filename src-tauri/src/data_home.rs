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

//! Where the app's real data directory is. Windows keeps it in the local
//! application data (`%LOCALAPPDATA%\com.clonestudio.app`), not in the
//! roaming one: the models and Python environments are gigabytes, which a
//! roaming profile would copy at every sign-in. An installation that has
//! its data in the roaming folder (versions before this one) is moved
//! once, at launch. macOS and Linux have one folder for both (Tauri's
//! local and roaming data directories are the same there): nothing moves.

use std::path::{Path, PathBuf};

/// What happened to the data of an earlier installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Migration {
    /// Nothing to move (one folder on this system, or no earlier data).
    Nothing,
    /// The earlier folder became the new one.
    Moved,
    /// Both folders hold data: the new one is used, the earlier one is
    /// left as it is.
    BothKept,
    /// The move failed: the earlier folder stays the data directory for
    /// this run, so nothing is lost or split.
    Failed(String),
}

/// The real data directory, `local` unless the move of `roaming` into it
/// failed; and what was done. Never deletes anything.
pub fn choose(roaming: &Path, local: &Path) -> (PathBuf, Migration) {
    if roaming == local || !roaming.is_dir() {
        return (local.to_path_buf(), Migration::Nothing);
    }
    let empty = |p: &Path| std::fs::read_dir(p).map_or(true, |mut e| e.next().is_none());
    if local.exists() && !empty(local) {
        return (local.to_path_buf(), Migration::BothKept);
    }
    let moved = (|| -> std::io::Result<()> {
        if local.exists() {
            // Empty: made by an earlier start that found nothing to move.
            std::fs::remove_dir(local)?;
        }
        if let Some(parent) = local.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(roaming, local)
    })();
    match moved {
        Ok(()) => (local.to_path_buf(), Migration::Moved),
        Err(e) => (roaming.to_path_buf(), Migration::Failed(e.to_string())),
    }
}

/// The real data directory without moving anything (a first-run launch
/// never writes into the real installation): the roaming folder while it
/// still holds the data and the local one does not.
pub fn peek(roaming: &Path, local: &Path) -> PathBuf {
    let has = |p: &Path| std::fs::read_dir(p).is_ok_and(|mut e| e.next().is_some());
    if roaming != local && has(roaming) && !has(local) {
        roaming.to_path_buf()
    } else {
        local.to_path_buf()
    }
}

/// Logs what [`choose`] did (once the log file is attached).
pub fn log(dir: &Path, roaming: &Path, m: &Migration) {
    match m {
        Migration::Nothing => {}
        Migration::Moved => log::info!(
            "data directory moved from the roaming profile to {}",
            dir.display()
        ),
        Migration::BothKept => log::warn!(
            "data directory: {} is used; an earlier one in the roaming profile ({}) is left untouched",
            dir.display(),
            roaming.display()
        ),
        Migration::Failed(why) => log::warn!(
            "data directory: not moved out of the roaming profile ({why}); {} stays in use",
            dir.display()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_roaming_folder_moves_once_and_is_never_merged() {
        let t = tempfile::tempdir().unwrap();
        let roaming = t.path().join("Roaming/app");
        let local = t.path().join("Local/app");
        // Nothing earlier.
        assert_eq!(
            choose(&roaming, &local),
            (local.clone(), Migration::Nothing)
        );
        // An earlier installation: moved as a whole.
        std::fs::create_dir_all(roaming.join("models")).unwrap();
        std::fs::write(roaming.join("settings.json"), b"{}").unwrap();
        assert_eq!(choose(&roaming, &local), (local.clone(), Migration::Moved));
        assert!(local.join("settings.json").is_file());
        assert!(local.join("models").is_dir());
        assert!(!roaming.exists());
        // Both hold data: the local one wins, the other is not touched.
        std::fs::create_dir_all(&roaming).unwrap();
        std::fs::write(roaming.join("settings.json"), b"{}").unwrap();
        assert_eq!(
            choose(&roaming, &local),
            (local.clone(), Migration::BothKept)
        );
        assert!(roaming.join("settings.json").is_file());
    }

    #[test]
    fn an_empty_local_folder_does_not_block_the_move() {
        let t = tempfile::tempdir().unwrap();
        let roaming = t.path().join("r");
        let local = t.path().join("l");
        std::fs::create_dir_all(&roaming).unwrap();
        std::fs::write(roaming.join("settings.json"), b"{}").unwrap();
        std::fs::create_dir_all(&local).unwrap();
        assert_eq!(choose(&roaming, &local), (local.clone(), Migration::Moved));
        assert!(local.join("settings.json").is_file());
    }

    #[test]
    fn a_first_run_launch_reads_where_the_data_is_and_moves_nothing() {
        let t = tempfile::tempdir().unwrap();
        let roaming = t.path().join("r");
        let local = t.path().join("l");
        assert_eq!(peek(&roaming, &local), local);
        std::fs::create_dir_all(&roaming).unwrap();
        std::fs::write(roaming.join("settings.json"), b"{}").unwrap();
        assert_eq!(peek(&roaming, &local), roaming);
        assert!(roaming.join("settings.json").is_file(), "not moved");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::write(local.join("settings.json"), b"{}").unwrap();
        assert_eq!(peek(&roaming, &local), local);
    }

    #[test]
    fn one_folder_for_both_moves_nothing() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("settings.json"), b"{}").unwrap();
        assert_eq!(
            choose(t.path(), t.path()),
            (t.path().to_path_buf(), Migration::Nothing)
        );
    }
}
