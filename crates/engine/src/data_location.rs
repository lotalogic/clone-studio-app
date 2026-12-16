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

//! Where the heavy data lives: the downloaded models, the Python
//! environments, the native runtimes, the caches and the tools the app
//! downloads. They stay reached through the data root (`<root>/models`
//! and so on: every path of the app keeps deriving from the one root),
//! and the user may put them in a folder of their own, on another drive
//! (the settings' models folder): each heavy folder then lives there and
//! the root holds a link to it (a directory junction on Windows, which
//! needs no privilege; a symbolic link elsewhere).
//!
//! A move copies (or renames, on one volume), verifies every file's size,
//! and only then swaps the links and deletes the old copy. It runs at
//! launch, before any model process or model file is opened.

use std::io;
use std::path::{Path, PathBuf};

/// The heavy folders of the data root, in the order they are moved. What
/// is not here (settings, voices, recordings, generated audio, the
/// owner's print, logs, page sessions) always stays in the root.
pub const HEAVY: &[&str] = &["models", "python-envs", "runtimes", "cache", "bin"];

/// Free bytes for the current user on the volume holding `path` (or its
/// nearest existing parent). `None` when the system does not say.
pub fn free_space(path: &Path) -> Option<u64> {
    let mut p = path.to_path_buf();
    while !p.exists() {
        p = p.parent()?.to_path_buf();
    }
    free_space_of(&p)
}

#[cfg(windows)]
fn free_space_of(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0u64;
    // SAFETY: `wide` is a NUL-terminated UTF-16 path that outlives the
    // call; the out pointers are either a valid u64 or null.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(free)
}

#[cfg(unix)]
fn free_space_of(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid NUL-terminated path and `st` a writable
    // statvfs the call fills.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    Some((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
}

#[cfg(not(any(windows, unix)))]
fn free_space_of(_: &Path) -> Option<u64> {
    None
}

/// Whether `p` is a link (a symbolic link, or a junction on Windows).
pub fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// Where a link points, without Windows' verbatim prefix.
fn link_target(p: &Path) -> Option<PathBuf> {
    let t = std::fs::read_link(p).ok()?;
    Some(plain(&t))
}

fn plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\").or_else(|| s.strip_prefix(r"\??\")) {
        Some(rest) => PathBuf::from(rest),
        None => p.to_path_buf(),
    }
}

/// Where heavy folder `name` of `root` really is: its link's target, or
/// the folder itself; `None` when it does not exist yet.
pub fn heavy_location(root: &Path, name: &str) -> Option<PathBuf> {
    let p = root.join(name);
    if is_link(&p) {
        return link_target(&p);
    }
    p.is_dir().then_some(p)
}

/// The folder holding the heavy data now: the user's models folder when
/// the root's heavy folders link into one, `None` when they are in the
/// root itself (or not there yet).
pub fn current_dir(root: &Path) -> Option<PathBuf> {
    HEAVY.iter().find_map(|n| {
        let p = root.join(n);
        if is_link(&p) {
            link_target(&p).and_then(|t| t.parent().map(Path::to_path_buf))
        } else {
            None
        }
    })
}

/// The bytes the heavy folders hold, wherever they are.
pub fn heavy_bytes(root: &Path) -> u64 {
    HEAVY
        .iter()
        .filter_map(|n| heavy_location(root, n))
        .filter_map(|p| crate::artifacts::disk_usage(&p))
        .sum()
}

/// Why a models folder cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A relative path.
    NotAbsolute,
    /// The data root, inside it, or one of its parents.
    OverlapsRoot,
    /// It already holds one of the heavy folders' names, or files: the move
    /// never mixes with or overwrites what is there.
    NotEmpty,
    /// It cannot be created or written.
    NotWritable(String),
    /// Too little space for what moves (with a margin).
    NoSpace { needed: u64, free: u64 },
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAbsolute => write!(f, "the folder must be a full path"),
            Self::OverlapsRoot => write!(
                f,
                "the folder must not be the app's data folder, inside it, nor one of its parents"
            ),
            Self::NotEmpty => write!(f, "the folder must be empty"),
            Self::NotWritable(why) => write!(f, "the folder cannot be written: {why}"),
            Self::NoSpace { needed, free } => write!(
                f,
                "not enough free space there: {} MB needed, {} MB free",
                needed / 1_000_000,
                free / 1_000_000
            ),
        }
    }
}

/// Room kept on top of what moves.
pub const SPACE_MARGIN: u64 = 1_000_000_000;

fn overlaps(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

/// `path` with its longest existing prefix resolved (links followed).
fn canonical_prefix(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut p = path.to_path_buf();
    loop {
        if let Ok(c) = std::fs::canonicalize(&p) {
            let mut out = plain(&c);
            for r in rest.iter().rev() {
                out.push(r);
            }
            return out;
        }
        match (p.file_name().map(|f| f.to_os_string()), p.parent()) {
            (Some(f), Some(parent)) => {
                rest.push(f);
                p = parent.to_path_buf();
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// Whether `target` can become the models folder of `root`, `needed`
/// bytes moving there. Creates the folder (empty) to test it.
pub fn check_target(root: &Path, target: &Path, needed: u64) -> Result<(), Refusal> {
    if !target.is_absolute() {
        return Err(Refusal::NotAbsolute);
    }
    if overlaps(target, root) || overlaps(&canonical_prefix(target), &canonical_prefix(root)) {
        return Err(Refusal::OverlapsRoot);
    }
    if let Ok(mut entries) = std::fs::read_dir(target)
        && entries.next().is_some()
    {
        return Err(Refusal::NotEmpty);
    }
    std::fs::create_dir_all(target).map_err(|e| Refusal::NotWritable(e.to_string()))?;
    let probe = target.join(".clone-studio-write-test");
    std::fs::write(&probe, b"ok").map_err(|e| Refusal::NotWritable(e.to_string()))?;
    let _ = std::fs::remove_file(&probe);
    let need = needed.saturating_add(SPACE_MARGIN);
    if let Some(free) = free_space(target)
        && free < need
    {
        return Err(Refusal::NoSpace { needed: need, free });
    }
    Ok(())
}

/// What a relocation did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Moved {
    /// Heavy folders moved.
    pub folders: usize,
    /// Bytes moved.
    pub bytes: u64,
}

/// Puts the heavy folders of `root` in `target` (`None`: back in the root
/// itself), reporting `(bytes done, bytes in all)`. Nothing to do when they
/// are already there. The old copies are deleted only once every folder
/// was copied and checked and the links swapped; a failure before that
/// leaves the data where it was (a staging copy is removed).
pub fn relocate(
    root: &Path,
    target: Option<&Path>,
    progress: &dyn Fn(u64, u64),
) -> io::Result<Moved> {
    // (name, where it is, where it goes)
    let plan: Vec<(&str, PathBuf, PathBuf)> = HEAVY
        .iter()
        .filter_map(|n| {
            let from = heavy_location(root, n)?;
            let to = target.map_or_else(|| root.join(n), |t| t.join(n));
            (from != to).then_some((*n, from, to))
        })
        .collect();
    // Links left with nothing behind them (a heavy folder never made, a
    // models folder emptied by hand) follow the target too.
    for n in HEAVY {
        let p = root.join(n);
        if is_link(&p) && heavy_location(root, n).is_some_and(|l| !l.exists()) {
            remove_link(&p)?;
        }
    }
    if plan.is_empty() {
        link_missing(root, target)?;
        return Ok(Moved::default());
    }
    let sizes: Vec<u64> = plan
        .iter()
        .map(|(_, from, _)| crate::artifacts::disk_usage(from).unwrap_or(0))
        .collect();
    let total: u64 = sizes.iter().sum();
    // 1. Stage every folder beside its destination: renamed when the
    // system can (one volume: nothing copied), else copied and checked.
    // (name, source, staging, destination, renamed)
    let mut staged: Vec<(&str, PathBuf, PathBuf, PathBuf, bool)> = Vec::new();
    let mut done = 0u64;
    let undo = |staged: &[(&str, PathBuf, PathBuf, PathBuf, bool)], e: io::Error| -> io::Error {
        for (_, from, stage, _, renamed) in staged {
            if *renamed {
                if let Err(back) = std::fs::rename(stage, from) {
                    log::warn!(
                        "data location: {} could not go back to {} ({back})",
                        stage.display(),
                        from.display()
                    );
                }
            } else {
                let _ = std::fs::remove_dir_all(stage);
            }
        }
        e
    };
    for ((name, from, to), size) in plan.iter().zip(&sizes) {
        let stage = staging(to);
        if stage.exists() {
            std::fs::remove_dir_all(&stage).map_err(|e| undo(&staged, e))?;
        }
        if let Some(parent) = stage.parent() {
            std::fs::create_dir_all(parent).map_err(|e| undo(&staged, e))?;
        }
        if std::fs::rename(from, &stage).is_ok() {
            done += size;
            progress(done, total);
            staged.push((name, from.clone(), stage, to.clone(), true));
            continue;
        }
        if let Err(e) = copy_tree(from, &stage, &mut |n| {
            done += n;
            progress(done, total);
        }) {
            let _ = std::fs::remove_dir_all(&stage);
            return Err(undo(&staged, e));
        }
        if !same_tree(from, &stage) {
            let _ = std::fs::remove_dir_all(&stage);
            return Err(undo(
                &staged,
                io::Error::other(format!("the copy of {name} does not match its source")),
            ));
        }
        staged.push((name, from.clone(), stage, to.clone(), false));
    }
    // 2. Swap: the copy takes its place, the root's entry points at it.
    let mut old: Vec<PathBuf> = Vec::new();
    for (name, from, stage, to, _) in &staged {
        let entry = root.join(name);
        if is_link(&entry) {
            remove_link(&entry)?;
        } else if entry.exists() {
            // The data in the root itself: set aside until the end.
            let aside = root.join(format!("{name}.moved-away"));
            std::fs::rename(&entry, &aside)?;
            old.push(aside);
        }
        std::fs::rename(stage, to)?;
        if target.is_some() {
            make_link(&entry, to)?;
        }
        if from != &entry && from.exists() {
            old.push(from.clone());
        }
    }
    // 3. Every folder is in place: the old copies go.
    for p in &old {
        if let Err(e) = std::fs::remove_dir_all(p) {
            log::warn!("data location: an old copy stays at {} ({e})", p.display());
        }
    }
    link_missing(root, target)?;
    Ok(Moved {
        folders: staged.len(),
        bytes: total,
    })
}

/// What joining a shared models folder did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Joined {
    /// Heavy folders now linked into the shared folder.
    pub linked: usize,
    /// Of those, the ones whose data this root moved there first.
    pub moved: usize,
    /// Heavy folders kept in this root: the shared folder already holds
    /// one of that name with data, and the two are never mixed.
    pub kept: Vec<String>,
}

/// Links the heavy folders of `root` into `shared`, a folder every account
/// of the machine uses (made by a per-machine installation). Unlike
/// [`relocate`], the target is not expected empty: another account may
/// have filled it. A heavy folder this root does not have, or has empty,
/// is linked to the shared one (made if missing); one with data moves
/// there when the shared folder has none of that name; when both hold
/// data, this root keeps its own and nothing is merged.
pub fn join_shared(root: &Path, shared: &Path) -> io::Result<Joined> {
    let mut out = Joined::default();
    std::fs::create_dir_all(root)?;
    for n in HEAVY {
        let entry = root.join(n);
        let dest = shared.join(n);
        if is_link(&entry) {
            if link_target(&entry).as_deref() == Some(dest.as_path()) {
                out.linked += 1;
                continue;
            }
            if heavy_location(root, n).is_some_and(|l| l.exists()) {
                // Linked to a folder of the user's own: theirs to change.
                out.kept.push((*n).to_string());
                continue;
            }
            remove_link(&entry)?;
        }
        let local_has_data = entry.is_dir() && !dir_is_empty(&entry);
        let shared_has_data = dest.is_dir() && !dir_is_empty(&dest);
        if local_has_data && shared_has_data {
            log::info!(
                "data location: {n} kept in the data folder (the shared folder has its own)"
            );
            out.kept.push((*n).to_string());
            continue;
        }
        if local_has_data {
            move_dir(&entry, &dest)?;
            out.moved += 1;
        } else if entry.is_dir() {
            std::fs::remove_dir(&entry)?;
        }
        std::fs::create_dir_all(&dest)?;
        make_link(&entry, &dest)?;
        out.linked += 1;
    }
    Ok(out)
}

/// Undoes [`join_shared`] for `root`: every heavy folder linked into
/// `shared` gets a copy of its own, in `to` (a models folder of the user's)
/// or in the root itself, checked file by file before the link is swapped.
/// The shared folder is never moved nor emptied: other accounts use it.
pub fn leave_shared(root: &Path, shared: &Path, to: Option<&Path>) -> io::Result<Moved> {
    let mut out = Moved::default();
    for n in HEAVY {
        let entry = root.join(n);
        let from = shared.join(n);
        if !is_link(&entry) || link_target(&entry).as_deref() != Some(from.as_path()) {
            continue;
        }
        let dest = to.map_or_else(|| entry.clone(), |t| t.join(n));
        let stage = staging(&dest);
        if stage.exists() {
            std::fs::remove_dir_all(&stage)?;
        }
        let mut bytes = 0u64;
        if from.is_dir() {
            copy_tree(&from, &stage, &mut |b| bytes += b)?;
            if !same_tree(&from, &stage) {
                let _ = std::fs::remove_dir_all(&stage);
                return Err(io::Error::other(format!(
                    "the copy of {n} does not match the shared folder"
                )));
            }
        } else {
            std::fs::create_dir_all(&stage)?;
        }
        remove_link(&entry)?;
        std::fs::rename(&stage, &dest)?;
        if to.is_some() {
            make_link(&entry, &dest)?;
        }
        out.folders += 1;
        out.bytes += bytes;
    }
    Ok(out)
}

fn dir_is_empty(p: &Path) -> bool {
    std::fs::read_dir(p).map_or(true, |mut e| e.next().is_none())
}

/// Moves the directory `from` to `to` (absent): a rename on one volume, else
/// a copy checked file by file, then the source removed.
fn move_dir(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let stage = staging(to);
    if stage.exists() {
        std::fs::remove_dir_all(&stage)?;
    }
    copy_tree(from, &stage, &mut |_| {})?;
    if !same_tree(from, &stage) {
        let _ = std::fs::remove_dir_all(&stage);
        return Err(io::Error::other("the copy does not match its source"));
    }
    std::fs::rename(&stage, to)?;
    std::fs::remove_dir_all(from)
}

/// With a models folder, a heavy folder that does not exist yet is made
/// there and linked, so that what the engine writes into it later lands
/// in the models folder too.
fn link_missing(root: &Path, target: Option<&Path>) -> io::Result<()> {
    let Some(t) = target else { return Ok(()) };
    for n in HEAVY {
        let p = root.join(n);
        if !p.exists() && !is_link(&p) {
            std::fs::create_dir_all(t.join(n))?;
            make_link(&p, &t.join(n))?;
        }
    }
    Ok(())
}

fn staging(to: &Path) -> PathBuf {
    let mut name = to.file_name().unwrap_or_default().to_os_string();
    name.push(".incoming");
    to.with_file_name(name)
}

/// Copies the tree `from` into `to` (created), files only (links inside
/// are not followed nor copied: the heavy folders hold none of their own),
/// reporting the bytes of each file copied.
fn copy_tree(from: &Path, to: &Path, done: &mut dyn FnMut(u64)) -> io::Result<()> {
    let mut stack = vec![(from.to_path_buf(), to.to_path_buf())];
    while let Some((src, dst)) = stack.pop() {
        std::fs::create_dir_all(&dst)?;
        for entry in std::fs::read_dir(&src)? {
            let entry = entry?;
            let ft = entry.file_type()?;
            let target = dst.join(entry.file_name());
            if ft.is_dir() {
                stack.push((entry.path(), target));
            } else if ft.is_file() {
                let n = std::fs::copy(entry.path(), &target)?;
                done(n);
            }
        }
    }
    Ok(())
}

/// Every file of `a` is in `b` with the same size (links skipped).
fn same_tree(a: &Path, b: &Path) -> bool {
    let mut stack = vec![(a.to_path_buf(), b.to_path_buf())];
    while let Some((x, y)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&x) else {
            return false;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                return false;
            };
            let other = y.join(entry.file_name());
            if ft.is_dir() {
                stack.push((entry.path(), other));
            } else if ft.is_file() {
                let size = entry.metadata().map(|m| m.len()).ok();
                let copy = std::fs::metadata(&other).map(|m| m.len()).ok();
                if size.is_none() || size != copy {
                    return false;
                }
            }
        }
    }
    true
}

/// A link at `link` to the directory `to`.
pub fn make_link(link: &Path, to: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(to, link)
    }
    #[cfg(windows)]
    {
        // A junction: unlike a symbolic link it needs no privilege nor the
        // developer mode. Made by the system's own `mklink /J`.
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(link)
            .arg(to)
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;
        if out.status.success() && is_link(link) {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "mklink /J failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )))
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (link, to);
        Err(io::Error::other("links are not supported here"))
    }
}

/// Removes the link itself, never what it points to.
fn remove_link(p: &Path) -> io::Result<()> {
    // A junction (or a directory symlink on Windows) is removed as a
    // directory, a Unix symlink as a file.
    std::fs::remove_dir(p).or_else(|_| std::fs::remove_file(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(root: &Path) {
        std::fs::create_dir_all(root.join("models/stt")).unwrap();
        std::fs::write(root.join("models/stt/a.bin"), vec![1u8; 1000]).unwrap();
        std::fs::create_dir_all(root.join("cache")).unwrap();
        std::fs::write(root.join("cache/c.txt"), b"cache").unwrap();
        std::fs::create_dir_all(root.join("voices")).unwrap();
        std::fs::write(root.join("voices/v.json"), b"{}").unwrap();
        std::fs::write(root.join("settings.json"), b"{}").unwrap();
    }

    #[test]
    fn a_target_must_be_absolute_empty_and_apart_from_the_root() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("data");
        tree(&root);
        assert_eq!(
            check_target(&root, Path::new("models"), 0),
            Err(Refusal::NotAbsolute)
        );
        assert_eq!(
            check_target(&root, &root.join("inner"), 0),
            Err(Refusal::OverlapsRoot)
        );
        assert_eq!(check_target(&root, t.path(), 0), Err(Refusal::OverlapsRoot));
        let full = t.path().join("full");
        std::fs::create_dir_all(&full).unwrap();
        std::fs::write(full.join("x"), b"x").unwrap();
        assert_eq!(check_target(&root, &full, 0), Err(Refusal::NotEmpty));
        let ok = t.path().join("elsewhere");
        assert_eq!(check_target(&root, &ok, 0), Ok(()));
        assert!(ok.is_dir(), "created");
        assert!(matches!(
            check_target(&root, &t.path().join("big"), u64::MAX / 2),
            Err(Refusal::NoSpace { .. })
        ));
    }

    #[test]
    fn heavy_folders_move_out_and_back_and_the_rest_stays() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("data");
        tree(&root);
        let dest = t.path().join("models-folder");
        let seen = std::cell::Cell::new(0u64);
        let m = relocate(&root, Some(&dest), &|d, _| seen.set(d)).unwrap();
        assert_eq!(m.folders, 2, "models and cache");
        assert_eq!(seen.get(), 1005, "all reported");
        // Reached through the root as before; the heavy folders not made
        // yet are linked there too.
        for n in HEAVY {
            assert!(is_link(&root.join(n)), "{n}");
        }
        assert_eq!(
            std::fs::read(root.join("models/stt/a.bin")).unwrap().len(),
            1000
        );
        assert!(dest.join("models/stt/a.bin").is_file());
        assert_eq!(current_dir(&root).as_deref(), Some(dest.as_path()));
        // The user's data never moves.
        assert!(!is_link(&root.join("voices")));
        assert!(root.join("settings.json").is_file());
        // Nothing set aside nor staged is left.
        assert!(!root.join("models.moved-away").exists());
        assert!(!dest.join("models.incoming").exists());
        assert_eq!(heavy_bytes(&root), 1005);

        // Already there: nothing to do.
        assert_eq!(
            relocate(&root, Some(&dest), &|_, _| {}).unwrap(),
            Moved::default()
        );

        // Back into the root (the three made empty in the models folder
        // come back too).
        let m = relocate(&root, None, &|_, _| {}).unwrap();
        assert_eq!(m.folders, HEAVY.len());
        assert!(!is_link(&root.join("models")));
        assert!(root.join("models/stt/a.bin").is_file());
        assert!(!dest.join("models").exists(), "the old copy is gone");
        assert_eq!(current_dir(&root), None);
    }

    #[test]
    fn a_missing_heavy_folder_is_made_in_the_target() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("data");
        std::fs::create_dir_all(&root).unwrap();
        let dest = t.path().join("m");
        relocate(&root, Some(&dest), &|_, _| {}).unwrap();
        for n in HEAVY {
            assert!(is_link(&root.join(n)), "{n}");
            assert!(dest.join(n).is_dir(), "{n}");
        }
    }

    #[test]
    fn a_copy_across_drives_is_checked_file_by_file() {
        // The path a move to another drive takes (a rename fails there).
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("data");
        tree(&root);
        let copy = t.path().join("copy");
        let mut bytes = 0u64;
        copy_tree(&root.join("models"), &copy, &mut |n| bytes += n).unwrap();
        assert_eq!(bytes, 1000);
        assert!(same_tree(&root.join("models"), &copy));
        std::fs::write(copy.join("stt/a.bin"), b"short").unwrap();
        assert!(!same_tree(&root.join("models"), &copy), "a size differs");
        std::fs::remove_file(copy.join("stt/a.bin")).unwrap();
        assert!(!same_tree(&root.join("models"), &copy), "a file is missing");
    }

    #[test]
    fn a_root_joins_a_shared_folder_another_account_filled() {
        let t = tempfile::tempdir().unwrap();
        let shared = t.path().join("shared");
        // Another account's download.
        std::fs::create_dir_all(shared.join("models/stt")).unwrap();
        std::fs::write(shared.join("models/stt/a.bin"), vec![1u8; 100]).unwrap();
        // This account: a cache of its own, an empty models folder.
        let root = t.path().join("data");
        std::fs::create_dir_all(root.join("models")).unwrap();
        std::fs::create_dir_all(root.join("cache")).unwrap();
        std::fs::write(root.join("cache/c.txt"), b"cache").unwrap();
        std::fs::create_dir_all(root.join("voices")).unwrap();
        let j = join_shared(&root, &shared).unwrap();
        assert_eq!(j.linked, HEAVY.len());
        assert_eq!(j.moved, 1, "the cache moved there");
        assert!(j.kept.is_empty());
        for n in HEAVY {
            assert!(is_link(&root.join(n)), "{n}");
        }
        assert!(
            root.join("models/stt/a.bin").is_file(),
            "the shared model is seen"
        );
        assert!(shared.join("cache/c.txt").is_file());
        assert!(!is_link(&root.join("voices")), "personal data stays");
        assert_eq!(current_dir(&root).as_deref(), Some(shared.as_path()));
        // Again: nothing changes.
        let again = join_shared(&root, &shared).unwrap();
        assert_eq!((again.linked, again.moved), (HEAVY.len(), 0));
    }

    #[test]
    fn data_on_both_sides_is_never_mixed() {
        let t = tempfile::tempdir().unwrap();
        let shared = t.path().join("shared");
        std::fs::create_dir_all(shared.join("models")).unwrap();
        std::fs::write(shared.join("models/theirs.bin"), b"x").unwrap();
        let root = t.path().join("data");
        std::fs::create_dir_all(root.join("models")).unwrap();
        std::fs::write(root.join("models/mine.bin"), b"y").unwrap();
        let j = join_shared(&root, &shared).unwrap();
        assert_eq!(j.kept, vec!["models".to_string()]);
        assert!(!is_link(&root.join("models")));
        assert!(root.join("models/mine.bin").is_file());
        assert!(!shared.join("models/mine.bin").exists());
    }

    #[test]
    fn leaving_the_shared_folder_copies_and_leaves_it_whole() {
        let t = tempfile::tempdir().unwrap();
        let shared = t.path().join("shared");
        std::fs::create_dir_all(shared.join("models")).unwrap();
        std::fs::write(shared.join("models/a.bin"), vec![2u8; 50]).unwrap();
        let root = t.path().join("data");
        join_shared(&root, &shared).unwrap();
        // To a folder of the user's own.
        let own = t.path().join("own");
        let m = leave_shared(&root, &shared, Some(&own)).unwrap();
        assert_eq!(m.folders, HEAVY.len());
        assert_eq!(m.bytes, 50);
        assert!(
            shared.join("models/a.bin").is_file(),
            "the shared copy stays"
        );
        assert!(own.join("models/a.bin").is_file());
        assert_eq!(current_dir(&root).as_deref(), Some(own.as_path()));
        // Back into the root from the shared folder.
        let root2 = t.path().join("data2");
        join_shared(&root2, &shared).unwrap();
        leave_shared(&root2, &shared, None).unwrap();
        assert!(!is_link(&root2.join("models")));
        assert!(root2.join("models/a.bin").is_file());
        assert!(shared.join("models/a.bin").is_file());
    }

    #[test]
    fn free_space_is_read_from_the_nearest_existing_parent() {
        let t = tempfile::tempdir().unwrap();
        assert!(free_space(&t.path().join("not/yet/here")).is_some_and(|f| f > 0));
    }
}
