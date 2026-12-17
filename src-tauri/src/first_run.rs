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

//! `--first-run`: the app as on a machine where it never ran, on a data
//! directory of its own, so the real installation can be tried from scratch
//! (language, brain choice with CLI install, the default models' real
//! downloads, name, voice list, voice prints) without touching the user's
//! data. The real data directory (`app_data_dir`, `com.clonestudio.app`:
//! settings, voices, models, the owner's print...) is then never read nor
//! written: every path of the app derives from the one root chosen here
//! ([`root`]), which `lib.rs` hands to the state, the engine, the stage, the
//! local API, the assistant and the CLI brains, and `page.rs` reads.
//!
//! - `--first-run` (or `CLONE_STUDIO_FIRST_RUN=1`): the dedicated directory
//!   `<app data dir>.first-run`, next to the real one, **emptied at each
//!   launch** (it is the app's own scratch directory; see [`wipe`] for the
//!   guards).
//! - `--first-run=keep` (or `CLONE_STUDIO_FIRST_RUN=keep`): the same
//!   directory, **reset at each launch but for its downloads**
//!   ([`reset_keeping_downloads`]): the models, environments, runtimes,
//!   caches and tools it downloaded stay ([`KEPT_ON_RESET`]); every setting
//!   value, the voices, the owner's print, page sessions, guides and
//!   downloaded media go, so the first run is shown again from its wizard
//!   (`Root::replay`) as on a new installation, without downloading
//!   gigabytes again. Add `--session=keep` to retain the test profile's
//!   web sessions and per-site opt-outs across that reset.
//! - `--first-run=<absolute dir>` (or `CLONE_STUDIO_DATA_DIR=<dir>`): that
//!   directory, created if needed, never emptied; refused when it is the
//!   real data directory, inside it, or one of its parents.
//!
//! The argument wins over the variables. Downloads are real in this mode
//! (that is what it tests); the development shortcuts (`CLONE_STUDIO_*_DIR`)
//! still link local files instead when set. A new data directory gets free
//! loopback ports for the stage and the local API, so a normal instance
//! running at the same time keeps its own.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// What the launch asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// The real data directory.
    Off,
    /// The dedicated directory, emptied first; reuses already-downloaded
    /// models from the real data directory (read-only, SHA-256 verified)
    /// unless the user asks to re-download.
    Fresh,
    /// The dedicated directory, emptied first, forcing fresh network downloads
    /// (`--first-run=download` / `CLONE_STUDIO_FIRST_RUN=download`).
    FreshDownload,
    /// Reset the test profile, retaining downloads.
    Keep,
    /// Also preserve isolated web stores and their identifiers.
    KeepSessions,
    /// A directory the user named: used, never emptied.
    Dir(PathBuf),
}

impl Mode {
    /// From the arguments (the program name first) and the variables
    /// `CLONE_STUDIO_FIRST_RUN` and `CLONE_STUDIO_DATA_DIR`.
    pub fn parse(
        args: impl IntoIterator<Item = String>,
        first_run_var: Option<String>,
        data_dir_var: Option<String>,
    ) -> Self {
        let args: Vec<_> = args.into_iter().skip(1).collect();
        let mode = Self::parse_mode(&args, first_run_var, data_dir_var);
        if mode == Self::Keep && args.iter().any(|a| a == "--session=keep") {
            Self::KeepSessions
        } else {
            mode
        }
    }

    fn parse_mode(
        args: &[String],
        first_run_var: Option<String>,
        data_dir_var: Option<String>,
    ) -> Self {
        for a in args {
            if a == "--first-run" {
                return Self::Fresh;
            }
            if let Some(v) = a.strip_prefix("--first-run=") {
                return Self::of_value(v);
            }
        }
        if let Some(v) = first_run_var.filter(|v| !v.trim().is_empty()) {
            return match v.trim() {
                "0" | "false" | "no" | "off" => Self::Off,
                "1" | "true" | "yes" | "on" => Self::Fresh,
                other => Self::of_value(other),
            };
        }
        match data_dir_var.filter(|v| !v.trim().is_empty()) {
            Some(d) => Self::Dir(PathBuf::from(d.trim())),
            None => Self::Off,
        }
    }

    fn of_value(v: &str) -> Self {
        match v.trim() {
            "" | "1" | "true" | "fresh" => Self::Fresh,
            "download" | "redownload" => Self::FreshDownload,
            "keep" => Self::Keep,
            dir => Self::Dir(PathBuf::from(dir)),
        }
    }
}

/// The data root chosen for this run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    pub dir: PathBuf,
    /// Not the real data directory: a simulated first launch.
    pub first_run: bool,
    /// The dedicated directory was emptied at this launch.
    pub wiped: bool,
    /// Read-only `models/` directory of the real installation, used in
    /// first-run mode to avoid re-downloading already-present pinned files
    /// unless the user asks to re-download (`Mode::FreshDownload` or the
    /// Setup screen's checkbox). `None` in normal mode or `FreshDownload`.
    pub seed_models_dir: Option<PathBuf>,
    /// The kept installation shows its first run again: the first-run flags
    /// are cleared at launch, as the app's own replay does, so the wizard
    /// comes first with "already installed" for what is there.
    pub replay: bool,
}

/// `<real>.first-run`, next to the real data directory.
pub fn dedicated(real: &Path) -> PathBuf {
    let mut name = real.file_name().unwrap_or_default().to_os_string();
    name.push(".first-run");
    real.with_file_name(name)
}

/// One path holds the other (or they are the same).
fn overlaps(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

/// The data root for `mode`, created; the dedicated directory emptied for
/// [`Mode::Fresh`]. Never creates, reads or writes anything under `real`
/// unless `mode` is [`Mode::Off`].
pub fn resolve(real: &Path, mode: &Mode) -> io::Result<Root> {
    let (dir, wiped, reuse_models) = match mode {
        Mode::Off => {
            std::fs::create_dir_all(real)?;
            return Ok(Root {
                dir: real.to_path_buf(),
                first_run: false,
                wiped: false,
                seed_models_dir: None,
                replay: false,
            });
        }
        Mode::Fresh => {
            let d = dedicated(real);
            let wiped = wipe(&d, real)?;
            (d, wiped, true)
        }
        Mode::FreshDownload => {
            let d = dedicated(real);
            let wiped = wipe(&d, real)?;
            (d, wiped, false)
        }
        Mode::Keep | Mode::KeepSessions => {
            let d = dedicated(real);
            let wiped = reset_keeping_downloads(&d, real, *mode == Mode::KeepSessions)?;
            (d, wiped, true)
        }
        Mode::Dir(d) => {
            if !d.is_absolute() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("the first-run directory must be absolute: {}", d.display()),
                ));
            }
            // Its real location (links followed, as far as it exists).
            let canon = canonical_prefix(d);
            let real_canon = canonical_prefix(real);
            if overlaps(d, real) || overlaps(&canon, &real_canon) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "the first-run directory {} must not be the app's data directory {}, inside it nor one of its parents",
                        d.display(),
                        real.display()
                    ),
                ));
            }
            (d.clone(), false, true)
        }
    };
    std::fs::create_dir_all(&dir)?;
    prepare(&dir, false)?;
    Ok(Root {
        dir,
        first_run: true,
        wiped,
        seed_models_dir: reuse_models.then(|| real.join("models")),
        replay: matches!(mode, Mode::Keep | Mode::KeepSessions),
    })
}

/// `path` with its longest existing prefix resolved (links followed).
fn canonical_prefix(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut p = path.to_path_buf();
    loop {
        if let Ok(c) = std::fs::canonicalize(&p) {
            let mut out = c;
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

/// Empties the dedicated first-run directory. Guarded so that nothing else
/// can ever be deleted: `dir` must be exactly [`dedicated`]`(real)` (so never
/// the real directory, a parent of it, nor a path the user typed), end in
/// `.first-run`, sit next to the real one, and be a plain directory, not a
/// link. Returns whether something was removed.
pub fn wipe(dir: &Path, real: &Path) -> io::Result<bool> {
    if !check_dedicated(dir, real)? {
        return Ok(false);
    }
    std::fs::remove_dir_all(dir)?;
    Ok(true)
}

/// What a `keep` launch leaves in the dedicated directory: what was
/// downloaded or installed (the heavy folders of
/// `cs_engine::data_location::HEAVY`, the CLIs the app installed), the
/// generation timings the estimates read, the provider model lists (a
/// cache), the record of child processes (a crashed run's are stopped from
/// it) and the logs. Everything else is the user's configuration or
/// content and goes.
pub const KEPT_ON_RESET: &[&str] = &[
    "models",
    "python-envs",
    "runtimes",
    "cache",
    "bin",
    "assistant-cli",
    "stats",
    "run",
    "logs",
    "provider-models.json",
];

/// Empties the dedicated first-run directory but for [`KEPT_ON_RESET`]:
/// settings, voices, the owner's print, page sessions and everything not
/// listed go; a link at the top (a heavy folder linked elsewhere) is never
/// followed: only the link is removed if it is not kept. Same guards as
/// [`wipe`]. Returns whether something was removed.
fn reset_keeping_downloads(dir: &Path, real: &Path, keep_sessions: bool) -> io::Result<bool> {
    if !check_dedicated(dir, real)? {
        return Ok(false);
    }
    if keep_sessions {
        // Never carry links to another profile through a reset. Validate
        // before replacing settings or deleting any test data.
        for (name, folder) in [(crate::settings::FILE_NAME, false), ("web-sessions", true)] {
            let path = dir.join(name);
            match std::fs::symlink_metadata(&path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
                Ok(m) if !is_junction(&path) && (if folder { m.is_dir() } else { m.is_file() }) => {
                    ()
                }
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "invalid test session storage",
                    ));
                }
            }
        }
        prepare(dir, true)?;
    }
    let mut removed = keep_sessions;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if keep_sessions && (name == "web-sessions" || name == crate::settings::FILE_NAME) {
            continue;
        }
        if name.to_str().is_some_and(|n| KEPT_ON_RESET.contains(&n)) {
            continue;
        }
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() || is_junction(&path) {
            // The link itself, never what it points to.
            std::fs::remove_dir(&path).or_else(|_| std::fs::remove_file(&path))?;
        } else if meta.is_dir() {
            std::fs::remove_dir_all(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
        removed = true;
    }
    Ok(removed)
}

/// A Windows junction (`mklink /J`), which `symlink_metadata` does not
/// report as a link.
fn is_junction(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        std::fs::symlink_metadata(path)
            .is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

/// The guards of [`wipe`] and [`reset_keeping_downloads`]: `dir` must be
/// exactly [`dedicated`]`(real)`, named `<app data dir>.first-run`, beside
/// the real one and a plain directory. `Ok(false)` when it does not exist.
fn check_dedicated(dir: &Path, real: &Path) -> io::Result<bool> {
    let refuse = |why: &str| {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("refusing to empty {}: {why}", dir.display()),
        ))
    };
    if dir != dedicated(real) {
        return refuse("not the dedicated first-run directory");
    }
    if !dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with(".first-run") && n.len() > ".first-run".len())
    {
        return refuse("not named <app data dir>.first-run");
    }
    if overlaps(dir, real) || dir.parent() != real.parent() {
        return refuse("it overlaps the app's data directory");
    }
    if overlaps(&canonical_prefix(dir), &canonical_prefix(real)) {
        return refuse("it resolves into the app's data directory");
    }
    let meta = match std::fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if meta.file_type().is_symlink() || is_junction(dir) || !meta.is_dir() {
        return refuse("not a plain directory");
    }
    Ok(true)
}

/// A new first-run data directory gets free loopback ports for the stage
/// and the local API (written once in its settings file), so that it never
/// takes the ports of a normal instance running beside it. Everything else
/// is a new installation's default.
fn prepare(dir: &Path, keep_sessions: bool) -> io::Result<()> {
    let path = dir.join(crate::settings::FILE_NAME);
    let saved = if path.try_exists()? {
        if !keep_sessions {
            return Ok(());
        }
        // A corrupt file must not silently orphan existing session keys.
        Some(serde_json::from_slice::<crate::settings::Settings>(
            &std::fs::read(&path)?,
        )?)
    } else {
        None
    };
    let free = || -> io::Result<u16> {
        Ok(std::net::TcpListener::bind(("127.0.0.1", 0))?
            .local_addr()?
            .port())
    };
    let mut s = crate::settings::Settings {
        stage_port: free()?,
        local_api_port: free()?,
        ..Default::default()
    };
    if let Some(old) = saved {
        s.web_sessions = old.web_sessions;
        s.web_sessions_never = old.web_sessions_never;
    }
    crate::settings::save(&path, &s)
}

static ROOT: OnceLock<Root> = OnceLock::new();

/// This run's mode, from its arguments and variables.
pub fn launch_mode() -> Mode {
    Mode::parse(
        std::env::args(),
        std::env::var("CLONE_STUDIO_FIRST_RUN").ok(),
        std::env::var("CLONE_STUDIO_DATA_DIR").ok(),
    )
}

/// Chooses the root once, at launch, from this run's arguments and
/// variables.
pub fn init(real: &Path) -> io::Result<&'static Root> {
    if let Some(r) = ROOT.get() {
        return Ok(r);
    }
    let mode = launch_mode();
    let root = resolve(real, &mode)?;
    if root.first_run {
        log::warn!(
            "FIRST-RUN MODE: data in {} ({}); the real data directory {} is not used",
            root.dir.display(),
            match (root.wiped, root.replay) {
                (true, true) if mode == Mode::KeepSessions =>
                    "reset at launch, downloads and web sessions kept",
                (true, true) => "reset at launch, downloads kept",
                (true, false) => "emptied at launch",
                (false, _) => "kept",
            },
            real.display()
        );
    }
    Ok(ROOT.get_or_init(|| root))
}

/// The data root of this run (the real data directory unless in first-run
/// mode). `None` before [`init`].
pub fn root() -> Option<&'static Root> {
    ROOT.get()
}

/// `LaunchMode` in api.ts.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchMode {
    pub first_run: bool,
    /// The test data's folder, in first-run mode.
    pub data_dir: Option<String>,
    /// True in first-run mode when already-downloaded models exist on this
    /// computer and will be reused by default unless the user opts to
    /// re-download them.
    pub has_local_models: bool,
}

#[tauri::command]
pub fn get_launch_mode() -> LaunchMode {
    match root() {
        Some(r) if r.first_run => LaunchMode {
            first_run: true,
            data_dir: Some(r.dir.to_string_lossy().into_owned()),
            has_local_models: r.seed_models_dir.as_ref().is_some_and(|d| d.is_dir()),
        },
        _ => LaunchMode {
            first_run: false,
            data_dir: None,
            has_local_models: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        std::iter::once("clone-studio")
            .chain(a.iter().copied())
            .map(String::from)
            .collect()
    }

    #[test]
    fn the_mode_comes_from_the_argument_then_the_variables() {
        assert_eq!(Mode::parse(args(&[]), None, None), Mode::Off);
        assert_eq!(Mode::parse(args(&["--first-run"]), None, None), Mode::Fresh);
        assert_eq!(
            Mode::parse(args(&["--first-run=download"]), None, None),
            Mode::FreshDownload
        );
        assert_eq!(
            Mode::parse(args(&[]), Some("download".into()), None),
            Mode::FreshDownload
        );
        assert_eq!(
            Mode::parse(args(&["--lang", "fr", "--first-run=keep"]), None, None),
            Mode::Keep
        );
        assert_eq!(
            Mode::parse(args(&["--first-run=/tmp/x"]), None, None),
            Mode::Dir("/tmp/x".into())
        );
        assert_eq!(Mode::parse(args(&[]), Some("1".into()), None), Mode::Fresh);
        assert_eq!(
            Mode::parse(args(&[]), Some("keep".into()), None),
            Mode::Keep
        );
        assert_eq!(Mode::parse(args(&[]), Some("0".into()), None), Mode::Off);
        assert_eq!(
            Mode::parse(args(&[]), None, Some("/tmp/d".into())),
            Mode::Dir("/tmp/d".into())
        );
        // The argument wins.
        assert_eq!(
            Mode::parse(args(&["--first-run=keep"]), Some("1".into()), None),
            Mode::Keep
        );
    }

    fn tree(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p.clone());
                    out.push((p, Vec::new()));
                } else {
                    out.push((p.clone(), std::fs::read(&p).unwrap()));
                }
            }
        }
        out.sort();
        out
    }

    /// A real data directory with the user's things in it.
    fn real_with_data(tmp: &Path) -> PathBuf {
        let real = tmp.join("com.clonestudio.app");
        for f in [
            "settings.json",
            "voices/v1/voice.json",
            "models/whisper/ggml.bin",
            "owner/profile.json",
        ] {
            let p = real.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, f).unwrap();
        }
        real
    }

    #[test]
    fn a_fresh_first_run_starts_empty_and_never_touches_the_real_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let real = real_with_data(tmp.path());
        let before = tree(&real);
        let r = resolve(&real, &Mode::Fresh).unwrap();
        assert!(r.first_run && !r.wiped);
        assert_eq!(r.seed_models_dir, Some(real.join("models")));
        assert_eq!(r.dir, tmp.path().join("com.clonestudio.app.first-run"));
        let dl = resolve(&real, &Mode::FreshDownload).unwrap();
        assert!(dl.first_run && dl.seed_models_dir.is_none());
        // A new installation's settings, with ports of its own.
        let s = crate::settings::load(&r.dir.join(crate::settings::FILE_NAME));
        assert_ne!(s.stage_port, crate::settings::DEFAULT_STAGE_PORT);
        assert_eq!(s.init, Default::default());
        assert!(s.assistant_voice_id.is_none() && s.owner_name.is_none());
        // What the app builds on it stays under it.
        let engine = cs_engine::Engine::new(&r.dir, cs_engine::EngineOptions::default());
        engine.start_download_memory(cs_engine::downloads::DEFAULT_MAX_BYTES);
        std::fs::write(r.dir.join("voices-marker"), b"x").unwrap();
        // `keep` (which alone replays the first run) resets it but for the
        // downloads; the next fresh launch empties it.
        std::fs::create_dir_all(r.dir.join("models")).unwrap();
        std::fs::write(r.dir.join("models/weights.bin"), b"w").unwrap();
        let kept = resolve(&real, &Mode::Keep).unwrap();
        assert!(kept.replay && kept.wiped);
        assert!(!kept.dir.join("voices-marker").exists());
        assert!(kept.dir.join("models/weights.bin").exists());
        assert!(!resolve(&real, &Mode::Off).unwrap().replay);
        std::fs::write(r.dir.join("voices-marker"), b"x").unwrap();
        let again = resolve(&real, &Mode::Fresh).unwrap();
        assert!(again.wiped);
        assert!(!again.dir.join("voices-marker").exists());
        assert_eq!(tree(&real), before, "the real data directory is untouched");
        // Nothing else appeared beside them.
        let mut names: Vec<_> = std::fs::read_dir(tmp.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["com.clonestudio.app", "com.clonestudio.app.first-run"]
        );
    }

    #[test]
    fn nothing_but_the_dedicated_directory_is_ever_emptied() {
        let tmp = tempfile::tempdir().unwrap();
        let real = real_with_data(tmp.path());
        let before = tree(&real);
        // The real directory, its parent, a user's folder: refused.
        assert!(wipe(&real, &real).is_err());
        assert!(wipe(tmp.path(), &real).is_err());
        let other = tmp.path().join("mine.first-run");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("keep"), b"x").unwrap();
        assert!(wipe(&other, &real).is_err());
        assert!(other.join("keep").exists());
        // A link in place of the dedicated directory is not followed.
        #[cfg(unix)]
        {
            let d = dedicated(&real);
            std::os::unix::fs::symlink(&real, &d).unwrap();
            assert!(wipe(&d, &real).is_err());
            assert!(resolve(&real, &Mode::Fresh).is_err());
            std::fs::remove_file(&d).unwrap();
        }
        // Windows: a junction (what `mklink /J` makes, no rights needed) is
        // a link too.
        #[cfg(windows)]
        {
            let d = dedicated(&real);
            let ok = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&d)
                .arg(&real)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "the junction could not be made");
            assert!(wipe(&d, &real).is_err());
            assert!(resolve(&real, &Mode::Fresh).is_err());
            // Removing a junction removes the link, not its target.
            std::fs::remove_dir(&d).unwrap();
        }
        assert_eq!(tree(&real), before);
    }

    #[test]
    fn sessions_are_opt_in_and_only_modify_the_download_preserving_reset() {
        for flags in [
            ["--first-run=keep", "--session=keep"],
            ["--session=keep", "--first-run=keep"],
        ] {
            assert_eq!(Mode::parse(args(&flags), None, None), Mode::KeepSessions);
        }
        assert_eq!(
            Mode::parse(args(&["--session=keep"]), None, None),
            Mode::Off
        );
        assert_eq!(
            Mode::parse(args(&["--session=keep", "--first-run"]), None, None),
            Mode::Fresh
        );
        let tmp = tempfile::tempdir().unwrap();
        let real = real_with_data(tmp.path());
        let before = tree(&real);
        let d = resolve(&real, &Mode::KeepSessions).unwrap().dir;
        let path = d.join(crate::settings::FILE_NAME);
        let mut s = crate::settings::load(&path);
        s.owner_name = Some("John".into());
        s.web_sessions.push(crate::settings::WebSession {
            host: "chat.example.org".into(),
            id: "a".repeat(32),
        });
        s.web_sessions_never.push("example.org".into());
        crate::settings::save(&path, &s).unwrap();
        for folder in ["web-sessions/profiles", "models", "voices"] {
            std::fs::create_dir_all(d.join(folder)).unwrap();
            std::fs::write(d.join(folder).join("sample"), b"x").unwrap();
        }
        let key = d
            .join("web-sessions")
            .join(format!("{}.key", s.web_sessions[0].id));
        std::fs::write(&key, [7; 16]).unwrap();
        for _ in 0..2 {
            let r = resolve(&real, &Mode::KeepSessions).unwrap();
            assert!(r.replay && r.wiped);
            let restored = crate::settings::load(&path);
            assert_eq!(restored.web_sessions, s.web_sessions);
            assert_eq!(restored.web_sessions_never, s.web_sessions_never);
            assert!(restored.owner_name.is_none());
            assert_eq!(std::fs::read(&key).unwrap(), [7; 16]);
            assert!(d.join("web-sessions/profiles/sample").exists());
            assert!(d.join("models/sample").exists());
            assert!(!d.join("voices").exists());
        }
        resolve(&real, &Mode::Keep).unwrap();
        assert!(!key.exists());
        assert!(crate::settings::load(&path).web_sessions.is_empty());
        assert_eq!(tree(&real), before);
    }

    #[test]
    fn keep_resets_settings_voices_print_and_sessions_but_keeps_downloads() {
        let tmp = tempfile::tempdir().unwrap();
        let real = real_with_data(tmp.path());
        let before = tree(&real);
        let d = resolve(&real, &Mode::Fresh).unwrap().dir;
        // A configured simulated installation: a brain chosen, a voice, a
        // print, a kept page session; and its downloads.
        let mut s = crate::settings::load(&d.join(crate::settings::FILE_NAME));
        s.owner_name = Some("John".into());
        crate::settings::save(&d.join(crate::settings::FILE_NAME), &s).unwrap();
        for dir in ["voices/v1", "owner", "web-sessions/example.org", "guides"] {
            std::fs::create_dir_all(d.join(dir)).unwrap();
            std::fs::write(d.join(dir).join("f"), b"x").unwrap();
        }
        for dir in KEPT_ON_RESET.iter().filter(|n| !n.contains('.')) {
            std::fs::create_dir_all(d.join(dir)).unwrap();
            std::fs::write(d.join(dir).join("f"), b"x").unwrap();
        }
        std::fs::write(d.join("provider-models.json"), b"{}").unwrap();
        let r = resolve(&real, &Mode::Keep).unwrap();
        assert!(r.wiped && r.replay);
        for gone in ["voices", "owner", "web-sessions", "guides"] {
            assert!(!d.join(gone).exists(), "{gone}");
        }
        for kept in KEPT_ON_RESET {
            assert!(d.join(kept).exists(), "{kept}");
        }
        // The settings are a new installation's, with ports of their own.
        let s = crate::settings::load(&d.join(crate::settings::FILE_NAME));
        assert!(s.owner_name.is_none());
        assert_ne!(s.stage_port, crate::settings::DEFAULT_STAGE_PORT);
        // The guards are those of the full wipe.
        assert!(reset_keeping_downloads(&real, &real, false).is_err());
        assert!(reset_keeping_downloads(tmp.path(), &real, false).is_err());
        assert_eq!(tree(&real), before, "the real data directory is untouched");
    }

    #[test]
    fn a_named_directory_is_used_never_emptied_and_never_the_real_one() {
        let tmp = tempfile::tempdir().unwrap();
        let real = real_with_data(tmp.path());
        let mine = tmp.path().join("test-data");
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::write(mine.join("keep"), b"x").unwrap();
        let r = resolve(&real, &Mode::Dir(mine.clone())).unwrap();
        assert_eq!(r.dir, mine);
        assert!(r.first_run && !r.wiped && mine.join("keep").exists());
        for bad in [
            real.clone(),
            real.join("voices"),
            tmp.path().to_path_buf(),
            PathBuf::from("relative/dir"),
        ] {
            assert!(resolve(&real, &Mode::Dir(bad.clone())).is_err(), "{bad:?}");
        }
    }
}
