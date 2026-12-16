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

//! The models folder (`storage.modelsFolder`, the user's only): where the
//! heavy data lives (`cs_engine::data_location`). A change applies at the
//! next launch, before the engine opens any model file or starts any
//! process, so nothing in use is ever moved; what that launch did is kept
//! for the settings to show. A first-run launch never applies it: its
//! data root is a test one, and the user's own models folder is never
//! moved nor written by it.
//!
//! A per-machine installation (the setup run elevated for every account)
//! leaves a marker beside the program and makes a shared folder,
//! `%ProgramData%\CloneStudio\models`, writable by every user: with no
//! models folder of their own, each account's heavy folders link there, so
//! the models are downloaded once per machine. Personal data never goes
//! there. A first-run launch never uses it either.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use cs_engine::data_location as loc;
use serde_json::{Value, json};

use crate::first_run::Root;
use crate::settings::Settings;

/// The file a per-machine installation writes beside the program
/// (`src-tauri/windows/installer-hooks.nsh`).
pub const MACHINE_MARKER: &str = "machine-install";

/// The shared models folder of a per-machine installation, when this
/// program is one.
pub fn machine_shared_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    #[cfg(windows)]
    let program_data = std::env::var_os("PROGRAMDATA");
    #[cfg(not(windows))]
    let program_data: Option<std::ffi::OsString> = None;
    shared_dir_for(exe.parent()?, program_data)
}

/// [`machine_shared_dir`] from the program's folder and `%ProgramData%`.
fn shared_dir_for(exe_dir: &Path, program_data: Option<std::ffi::OsString>) -> Option<PathBuf> {
    if !exe_dir.join(MACHINE_MARKER).is_file() {
        return None;
    }
    let base = PathBuf::from(program_data?);
    base.is_absolute()
        .then(|| base.join("CloneStudio").join("models"))
}

/// What the launch did with the models folder.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LaunchReport {
    /// Nothing to do: already where the setting says.
    #[default]
    InPlace,
    /// Moved: folders and bytes.
    Moved { folders: usize, bytes: u64 },
    /// Linked into the machine's shared folder: heavy folders moved there,
    /// and those kept in the data folder (the shared one had its own).
    Shared { moved: usize, kept: usize },
    /// Not moved; the data stays where it was.
    Refused(String),
    /// A first-run launch: the setting is not applied.
    FirstRun,
}

static REPORT: OnceLock<LaunchReport> = OnceLock::new();

/// The folder the setting asks for (`None`: the data root itself).
pub fn desired(s: &Settings) -> Option<PathBuf> {
    s.models_dir
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
}

/// The setting's value as typed: empty clears it, anything else must be a
/// full path apart from the data root. The folder itself is checked
/// (created, empty, writable) when the setting is saved, its free space at
/// the launch that moves the data.
pub fn validate(input: &str, root: &Path) -> Result<Option<String>, String> {
    let t = input.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let p = PathBuf::from(t);
    if loc::current_dir(root).as_deref() == Some(p.as_path()) {
        return Ok(Some(t.to_string()));
    }
    loc::check_target(root, &p, 0).map_err(|r| r.to_string())?;
    Ok(Some(t.to_string()))
}

/// Applies the setting at launch, before the engine exists. Blocking.
pub fn apply_at_launch(root: &Root) -> LaunchReport {
    let report = decide_and_move(root);
    match &report {
        LaunchReport::InPlace => {}
        LaunchReport::Moved { folders, bytes } => log::info!(
            "models folder: {folders} heavy folder(s) moved ({} MB)",
            bytes / 1_000_000
        ),
        LaunchReport::Shared { moved, kept } => log::info!(
            "models folder: the machine's shared folder ({moved} moved there, {kept} kept here)"
        ),
        LaunchReport::Refused(why) => log::warn!("models folder: not moved ({why})"),
        LaunchReport::FirstRun => {
            log::info!("models folder: not applied in first-run mode")
        }
    }
    let _ = REPORT.set(report.clone());
    report
}

/// Where the heavy data should be: the user's models folder, else the
/// machine's shared folder, else the data folder (`None`). A first-run
/// root takes neither.
pub fn effective(s: &Settings, root: &Root, machine: Option<&Path>) -> Option<PathBuf> {
    if root.first_run {
        return None;
    }
    desired(s).or_else(|| machine.map(Path::to_path_buf))
}

fn decide_and_move(root: &Root) -> LaunchReport {
    decide_with(root, machine_shared_dir().as_deref())
}

fn decide_with(root: &Root, machine: Option<&Path>) -> LaunchReport {
    let s = crate::settings::load(&root.dir.join(crate::settings::FILE_NAME));
    if root.first_run {
        return if desired(&s).is_some() {
            LaunchReport::FirstRun
        } else {
            LaunchReport::InPlace
        };
    }
    let dir = &root.dir;
    let want = effective(&s, root, machine);
    let now = loc::current_dir(dir);
    // The machine's shared folder is joined, never emptied: other accounts
    // read from it.
    if let Some(m) = machine {
        if want.as_deref() == Some(m) && desired(&s).is_none() {
            if now.is_some() && now.as_deref() != Some(m) {
                // A folder of the user's own, cleared: back to the shared one
                // through the data folder first.
                if let Err(e) = loc::relocate(dir, None, &|_, _| {}) {
                    return LaunchReport::Refused(e.to_string());
                }
            }
            return match loc::join_shared(dir, m) {
                Ok(j) if j.moved == 0 && j.kept.is_empty() && now.as_deref() == Some(m) => {
                    LaunchReport::InPlace
                }
                Ok(j) => LaunchReport::Shared {
                    moved: j.moved,
                    kept: j.kept.len(),
                },
                Err(e) => LaunchReport::Refused(e.to_string()),
            };
        }
        if now.as_deref() == Some(m) {
            // Leaving it for a folder of the user's own (or the data
            // folder): a copy of their own, the shared one untouched.
            let needed = loc::heavy_bytes(dir);
            if let Some(t) = &want
                && let Err(r) = loc::check_target(dir, t, needed)
            {
                return LaunchReport::Refused(r.to_string());
            }
            return match loc::leave_shared(dir, m, want.as_deref()) {
                Ok(moved) => LaunchReport::Moved {
                    folders: moved.folders,
                    bytes: moved.bytes,
                },
                Err(e) => LaunchReport::Refused(e.to_string()),
            };
        }
    }
    if want == now {
        // New heavy folders still go to the models folder.
        return match loc::relocate(dir, want.as_deref(), &|_, _| {}) {
            Ok(_) => LaunchReport::InPlace,
            Err(e) => LaunchReport::Refused(e.to_string()),
        };
    }
    let needed = loc::heavy_bytes(dir);
    match &want {
        Some(t) => {
            if let Err(r) = loc::check_target(dir, t, needed) {
                return LaunchReport::Refused(r.to_string());
            }
        }
        None => {
            let need = needed.saturating_add(loc::SPACE_MARGIN);
            if let Some(free) = loc::free_space(dir)
                && free < need
            {
                return LaunchReport::Refused(
                    loc::Refusal::NoSpace { needed: need, free }.to_string(),
                );
            }
        }
    }
    let last = std::cell::Cell::new(0u64);
    let progress = |done: u64, total: u64| {
        // A line every tenth: a move across drives may take minutes.
        let step = (total / 10).max(1);
        if done / step != last.get() / step || done == total {
            log::info!(
                "models folder: {} of {} MB moved",
                done / 1_000_000,
                total / 1_000_000
            );
        }
        last.set(done);
    };
    match loc::relocate(dir, want.as_deref(), &progress) {
        Ok(m) => LaunchReport::Moved {
            folders: m.folders,
            bytes: m.bytes,
        },
        Err(e) => LaunchReport::Refused(e.to_string()),
    }
}

/// What the settings show about the location (`storage.modelsLocation`'s
/// value): where the heavy data is now, what the setting asks, whether a
/// restart is pending, the free space there and what this launch did.
pub fn location_value(s: &Settings, root: &Root) -> Value {
    let machine = machine_shared_dir();
    let now = loc::current_dir(&root.dir);
    let shown = now.clone().unwrap_or_else(|| root.dir.clone());
    let pending = pending_with(s, root, machine.as_deref());
    let last = match REPORT.get() {
        Some(LaunchReport::Moved { folders, bytes }) => {
            json!({"kind": "moved", "folders": folders, "bytes": bytes})
        }
        Some(LaunchReport::Shared { moved, kept }) => {
            json!({"kind": "shared", "moved": moved, "kept": kept})
        }
        Some(LaunchReport::Refused(why)) => json!({"kind": "refused", "reason": why}),
        _ => Value::Null,
    };
    json!({
        "now": shown.display().to_string(),
        "inDataFolder": now.is_none(),
        "pending": pending,
        "freeBytes": loc::free_space(&shown),
        "firstRun": root.first_run,
        "shared": machine.is_some() && now.is_some() && now == machine,
        "last": last,
    })
}

/// Whether a change waits for the next launch.
pub fn pending(s: &Settings, root: &Root) -> bool {
    pending_with(s, root, machine_shared_dir().as_deref())
}

fn pending_with(s: &Settings, root: &Root, machine: Option<&Path>) -> bool {
    !root.first_run && effective(s, root, machine) != loc::current_dir(&root.dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root_at(dir: &Path, first_run: bool) -> Root {
        Root {
            dir: dir.to_path_buf(),
            first_run,
            wiped: false,
            seed_models_dir: None,
            replay: false,
        }
    }

    fn with_setting(dir: &Path, models: Option<&Path>) {
        let s = Settings {
            models_dir: models.map(|p| p.display().to_string()),
            ..Default::default()
        };
        crate::settings::save(&dir.join(crate::settings::FILE_NAME), &s).unwrap();
    }

    #[test]
    fn a_launch_moves_the_heavy_data_where_the_setting_says_and_back() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path().join("data");
        std::fs::create_dir_all(data.join("models")).unwrap();
        std::fs::write(data.join("models/m.bin"), vec![0u8; 64]).unwrap();
        let models = t.path().join("models-folder");
        with_setting(&data, Some(&models));
        let r = apply_at_launch_once(&root_at(&data, false));
        assert!(matches!(r, LaunchReport::Moved { .. }), "{r:?}");
        assert!(models.join("models/m.bin").is_file());
        assert!(
            data.join("models/m.bin").is_file(),
            "still reached from the root"
        );
        // The same setting again: nothing to move.
        assert_eq!(
            apply_at_launch_once(&root_at(&data, false)),
            LaunchReport::InPlace
        );
        // Cleared: back in the data folder.
        with_setting(&data, None);
        assert!(matches!(
            apply_at_launch_once(&root_at(&data, false)),
            LaunchReport::Moved { .. }
        ));
        assert!(!loc::is_link(&data.join("models")));
        assert!(data.join("models/m.bin").is_file());
    }

    #[test]
    fn a_first_run_launch_never_applies_the_models_folder() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path().join("test-root");
        std::fs::create_dir_all(data.join("models")).unwrap();
        let models = t.path().join("users-models");
        std::fs::create_dir_all(&models).unwrap();
        std::fs::write(models.join("keep.bin"), b"x").unwrap();
        with_setting(&data, Some(&models));
        assert_eq!(
            apply_at_launch_once(&root_at(&data, true)),
            LaunchReport::FirstRun
        );
        assert!(!loc::is_link(&data.join("models")));
        assert!(models.join("keep.bin").is_file());
        let s = crate::settings::load(&data.join(crate::settings::FILE_NAME));
        assert!(!pending(&s, &root_at(&data, true)));
    }

    #[test]
    fn a_refused_folder_leaves_the_data_where_it_is() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path().join("data");
        std::fs::create_dir_all(data.join("models")).unwrap();
        std::fs::write(data.join("models/m.bin"), b"m").unwrap();
        let full = t.path().join("full");
        std::fs::create_dir_all(&full).unwrap();
        std::fs::write(full.join("other"), b"o").unwrap();
        with_setting(&data, Some(&full));
        assert!(matches!(
            apply_at_launch_once(&root_at(&data, false)),
            LaunchReport::Refused(_)
        ));
        assert!(!loc::is_link(&data.join("models")));
        assert!(data.join("models/m.bin").is_file());
    }

    #[test]
    fn the_typed_folder_is_checked_when_saved() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        assert_eq!(validate("  ", &data), Ok(None));
        assert!(validate("relative/models", &data).is_err());
        assert!(validate(&data.join("inside").display().to_string(), &data).is_err());
        let ok = t.path().join("models");
        assert_eq!(
            validate(&ok.display().to_string(), &data),
            Ok(Some(ok.display().to_string()))
        );
    }

    /// [`apply_at_launch`] without the once-per-process report, nor a
    /// per-machine installation.
    fn apply_at_launch_once(root: &Root) -> LaunchReport {
        decide_with(root, None)
    }

    #[test]
    fn only_a_marked_program_folder_names_the_shared_folder() {
        let t = tempfile::tempdir().unwrap();
        let exe_dir = t.path().join("program");
        std::fs::create_dir_all(&exe_dir).unwrap();
        let pd = t.path().join("program-data");
        assert_eq!(shared_dir_for(&exe_dir, Some(pd.clone().into())), None);
        std::fs::write(exe_dir.join(MACHINE_MARKER), b"").unwrap();
        assert_eq!(
            shared_dir_for(&exe_dir, Some(pd.clone().into())),
            Some(pd.join("CloneStudio").join("models"))
        );
        assert_eq!(shared_dir_for(&exe_dir, None), None);
        assert_eq!(shared_dir_for(&exe_dir, Some("relative".into())), None);
    }

    #[test]
    fn a_per_machine_installation_shares_its_models_unless_the_user_chose() {
        let t = tempfile::tempdir().unwrap();
        let shared = t.path().join("shared");
        // Another account's model.
        std::fs::create_dir_all(shared.join("models")).unwrap();
        std::fs::write(shared.join("models/a.bin"), b"a").unwrap();
        let data = t.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        with_setting(&data, None);
        let r = decide_with(&root_at(&data, false), Some(&shared));
        assert!(matches!(r, LaunchReport::Shared { .. }), "{r:?}");
        assert!(data.join("models/a.bin").is_file());
        let s = crate::settings::load(&data.join(crate::settings::FILE_NAME));
        assert!(!pending_with(&s, &root_at(&data, false), Some(&shared)));
        assert_eq!(
            decide_with(&root_at(&data, false), Some(&shared)),
            LaunchReport::InPlace
        );
        // The user's own folder wins: a copy there, the shared one whole.
        let own = t.path().join("own");
        with_setting(&data, Some(&own));
        let r = decide_with(&root_at(&data, false), Some(&shared));
        assert!(matches!(r, LaunchReport::Moved { .. }), "{r:?}");
        assert!(own.join("models/a.bin").is_file());
        assert!(shared.join("models/a.bin").is_file());
        assert_eq!(loc::current_dir(&data).as_deref(), Some(own.as_path()));
    }

    #[test]
    fn a_first_run_never_uses_the_shared_folder() {
        let t = tempfile::tempdir().unwrap();
        let shared = t.path().join("shared");
        std::fs::create_dir_all(shared.join("models")).unwrap();
        let data = t.path().join("test-root");
        std::fs::create_dir_all(&data).unwrap();
        with_setting(&data, None);
        let root = root_at(&data, true);
        assert_eq!(decide_with(&root, Some(&shared)), LaunchReport::InPlace);
        assert!(!loc::is_link(&data.join("models")));
        let s = crate::settings::load(&data.join(crate::settings::FILE_NAME));
        assert_eq!(effective(&s, &root, Some(&shared)), None);
        assert!(!pending_with(&s, &root, Some(&shared)));
    }
}
