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

//! A user-selected Git worktree for coding turns. Authority lasts until
//! the user leaves developer mode or quits the app. The edits survive both.
use crate::cli_brain::CliBrains;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

/// The branch developer mode works on (numbered on collision). A branch
/// of an earlier name is not reused: entering developer mode from it opens
/// this branch at its HEAD, with the uncommitted changes, so nothing is lost.
const BRANCH: &str = "assistant-development";

fn available_branch(root: &Path) -> Result<String, String> {
    let branches = git(
        root,
        &["for-each-ref", "--format=%(refname:strip=2)", "refs/heads"],
    )?;
    for index in 1.. {
        let candidate = if index == 1 {
            BRANCH.to_owned()
        } else {
            format!("{BRANCH}-{index}")
        };
        let prefix = format!("{candidate}/");
        if !branches.lines().any(|name| {
            let name = name.to_ascii_lowercase();
            name == candidate || name.starts_with(&prefix)
        }) {
            return Ok(candidate);
        }
    }
    unreachable!()
}

fn developer_branch(branch: &str) -> bool {
    branch == BRANCH
        || branch
            .strip_prefix(format!("{BRANCH}-").as_str())
            .is_some_and(|suffix| {
                suffix
                    .parse::<u32>()
                    .is_ok_and(|n| n >= 2 && suffix == n.to_string())
            })
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    // `/dev/null` as the hooks folder: no hook runs. Git for Windows reads
    // it as a folder that does not exist either, so the same holds there.
    let output = crate::process::no_window(&mut Command::new("git"))
        .current_dir(dir)
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().into());
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_owned())
}

#[derive(Clone)]
pub struct Workspace {
    git_dir: String,
    pub path: PathBuf,
    pub branch: String,
    pub cancel: CancellationToken,
    pub conversation: Arc<Mutex<cs_agent::Conversation>>,
}

impl Workspace {
    fn open(root: PathBuf) -> Result<Self, String> {
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let canonical = |p: String| PathBuf::from(p).canonicalize().map_err(|e| e.to_string());
        let top = canonical(git(&root, &["rev-parse", "--show-toplevel"])?)?;
        if root != top
            || !root.join("src-tauri/tauri.conf.json").is_file()
            || !root.join("crates/agent/Cargo.toml").is_file()
        {
            return Err("Select the root of the Clone Studio Git repository.".into());
        }
        let git_dir = git(&root, &["rev-parse", "--absolute-git-dir"])?;
        let current = git(&root, &["branch", "--show-current"])?;
        let branch = if developer_branch(&current) {
            current
        } else {
            // Branch from the current HEAD in place, retaining both the
            // index and the working files (including untracked files).
            let branch = available_branch(&root)?;
            git(&root, &["switch", "--no-track", "-c", &branch, "HEAD"])?;
            branch
        };
        let ws = Self {
            git_dir,
            path: root,
            branch,
            cancel: CancellationToken::new(),
            conversation: Default::default(),
        };
        ws.validate()?;
        Ok(ws)
    }

    pub fn validate(&self) -> Result<(), String> {
        let path = &self.path;
        if !developer_branch(&self.branch)
            || path.canonicalize().map_err(|e| e.to_string())? != *path
            || PathBuf::from(git(path, &["rev-parse", "--show-toplevel"])?)
                .canonicalize()
                .map_err(|e| e.to_string())?
                != *path
            || git(path, &["rev-parse", "--absolute-git-dir"])? != self.git_dir
            || git(path, &["branch", "--show-current"])? != self.branch
        {
            return Err(
                "The repository or active branch changed. Select the repository again in developer settings.".into(),
            );
        }
        Ok(())
    }
}

pub struct Developer {
    preview_data: PathBuf,
    pub workspace: Mutex<Option<Workspace>>,
    preview: Mutex<Option<Child>>,
}

impl Developer {
    pub fn new(app_data: &Path) -> Self {
        Self {
            preview_data: app_data.with_file_name("com.clonestudio.preview"),
            workspace: Default::default(),
            preview: Default::default(),
        }
    }
}

/// The normal app may already be serving its stage. On first preview launch,
/// choose a separate loopback port, retaining the preview's settings thereafter.
fn prepare_preview_data(data: &Path) -> Result<(), String> {
    let settings = data.join(crate::settings::FILE_NAME);
    if !settings.try_exists().map_err(|e| e.to_string())? {
        let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
        let preview = crate::settings::Settings {
            stage_port: socket.local_addr().map_err(|e| e.to_string())?.port(),
            ..Default::default()
        };
        crate::settings::save(&settings, &preview).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub async fn developer_workspace(
    cli: tauri::State<'_, CliBrains>,
) -> Result<Option<PathBuf>, String> {
    Ok(cli
        .developer
        .workspace
        .lock()
        .await
        .as_ref()
        .map(|w| w.path.clone()))
}

#[tauri::command]
pub async fn choose_developer_repository(
    app: tauri::AppHandle,
    cli: tauri::State<'_, CliBrains>,
) -> Result<Option<PathBuf>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |p| {
        let _ = tx.send(p);
    });
    let Some(folder) = rx.await.map_err(|e| e.to_string())? else {
        return developer_workspace(cli).await;
    };
    let root = folder.into_path().map_err(|e| e.to_string())?;
    let mut slot = cli.developer.workspace.lock().await;
    let ws = tauri::async_runtime::spawn_blocking(move || Workspace::open(root))
        .await
        .map_err(|e| e.to_string())??;
    let path = ws.path.clone();
    if let Some(old) = slot.replace(ws) {
        old.cancel.cancel();
        drop(old.conversation.lock().await);
    }
    Ok(Some(path))
}

#[tauri::command]
pub async fn close_developer_workspace(cli: tauri::State<'_, CliBrains>) -> Result<(), String> {
    let mut slot = cli.developer.workspace.lock().await;
    if let Some(old) = slot.take() {
        old.cancel.cancel();
        drop(old.conversation.lock().await);
    }
    Ok(())
}

// Build the selected checkout with its own app identifier and target folder.
// This runs repository build scripts, so only a direct user action launches it.
fn build_preview(ws: &Workspace, data: &Path) -> Result<Child, String> {
    ws.validate()?;
    let mut dirs = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .unwrap_or_default();
    if let Some(home) = cs_agent::cli::platform::user_home() {
        dirs.push(home.join(".cargo").join("bin"));
        dirs.push(home.join(".volta").join("bin"));
        if let Ok(nodes) = std::fs::read_dir(home.join(".nvm/versions/node")) {
            let mut bins: Vec<_> = nodes.flatten().map(|d| d.path().join("bin")).collect();
            bins.sort();
            dirs.extend(bins.into_iter().rev());
        }
    }
    if cfg!(windows) {
        // A terminal's PATH now (an installer may have changed it since the
        // app started), then Node's installer folder.
        dirs.extend(cs_agent::cli::platform::registry_path());
        if let Some(pf) = std::env::var_os("ProgramFiles") {
            dirs.push(PathBuf::from(pf).join("nodejs"));
        }
    } else {
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    let path = std::env::join_paths(dirs).map_err(|e| e.to_string())?;
    let target = ws.path.join("target").join("assistant-preview");
    std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
    // The identifier override as a file: Windows runs `npm.cmd` through
    // `cmd.exe`, whose quoting of a JSON argument is not reliable.
    let config = target.join("preview.conf.json");
    std::fs::write(
        &config,
        r#"{"identifier":"com.clonestudio.preview","productName":"Clone Studio Preview"}"#,
    )
    .map_err(|e| e.to_string())?;
    let config = config.to_string_lossy().into_owned();
    let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
    let run = |args: &[&str]| -> Result<(), String> {
        let out = crate::process::no_window(&mut Command::new(npm))
            .args(args)
            .current_dir(&ws.path)
            .env("PATH", &path)
            .env("CARGO_TARGET_DIR", &target)
            .env("CARGO_INCREMENTAL", "0")
            .output()
            .map_err(|e| format!("npm: {e}"))?;
        if !out.status.success() {
            let msg = String::from_utf8_lossy(&out.stderr);
            return Err(format!(
                "npm {}: {}",
                args[0],
                msg.chars()
                    .rev()
                    .take(3000)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<String>()
            ));
        }
        Ok(())
    };
    if !ws.path.join("node_modules").is_dir() {
        run(&["ci", "--no-audit", "--no-fund"])?;
    }
    run(&["run", "stage:build"])?;
    let mut args = vec![
        "run", "tauri", "--", "build", "--debug", "--config", &config,
    ];
    if cfg!(target_os = "macos") {
        args.extend(["--bundles", "app", "--skip-stapling"]);
    } else {
        args.push("--no-bundle");
    }
    if cfg!(feature = "metal") {
        args.extend(["--features", "metal"]);
    } else if cfg!(feature = "cuda") {
        args.extend(["--features", "cuda"]);
    } else if cfg!(feature = "vulkan") {
        args.extend(["--features", "vulkan"]);
    }
    run(&args)?;
    let bin_name = format!("clone-studio{}", std::env::consts::EXE_SUFFIX);
    let program = if cfg!(target_os = "macos") {
        let bundle = target.join("debug/bundle/macos/Clone Studio Preview.app");
        let status = Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-", "--timestamp=none"])
            .arg(&bundle)
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err("Could not sign the test app.".into());
        }
        bundle.join("Contents/MacOS").join(bin_name)
    } else {
        target.join("debug").join(bin_name)
    };
    prepare_preview_data(data)?;
    Command::new(program)
        .current_dir(&ws.path)
        .env("PATH", &path)
        .spawn()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn launch_developer_preview(cli: tauri::State<'_, CliBrains>) -> Result<(), String> {
    let ws = cli
        .developer
        .workspace
        .lock()
        .await
        .clone()
        .ok_or("Choose a repository first.")?;
    launch(&cli.developer, ws).await
}

/// "Can you edit your own code?": the answer for this brain and
/// workspace, in `lang` (`developer.*` of the assistant language's file).
pub async fn editing_capability(
    app: &tauri::AppHandle,
    provider: cs_agent::ProviderKind,
    lang: cs_agent::PromptLanguage,
) -> String {
    use cs_agent::lang::Say;
    let cli = app.state::<CliBrains>();
    let selected = cli.developer.workspace.lock().await.is_some();
    let what = match (provider == cs_agent::ProviderKind::CodexCli, selected) {
        (true, true) => Say::DeveloperActive,
        (true, false) => Say::DeveloperChooseRepository,
        (false, true) => Say::DeveloperChooseCodex,
        (false, false) => Say::DeveloperSetUp,
    };
    cs_agent::lang::say(lang, what, &[])
}

pub async fn spoken_preview(app: &tauri::AppHandle) -> Option<String> {
    let state = app.state::<crate::state::AppState>();
    let settings = state.settings.lock().await;
    if settings.assistant_provider != cs_agent::ProviderKind::CodexCli {
        return None;
    }
    let language = crate::assistant::language_of(&settings);
    let french = language == "fr";
    let lang = cs_agent::PromptLanguage::from_code(&language);
    drop(settings);
    let ws = app
        .state::<CliBrains>()
        .developer
        .workspace
        .lock()
        .await
        .clone()?;
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let cli = handle.state::<CliBrains>();
        match launch(&cli.developer, ws).await {
            Ok(()) => crate::stage::toast(
                &handle,
                cs_server::stage::Tone::Info,
                if french {
                    "Version de test lancée."
                } else {
                    "Test version launched."
                },
            ),
            Err(e) => crate::stage::toast(&handle, cs_server::stage::Tone::Danger, &e),
        }
    });
    Some(cs_agent::lang::say(
        lang,
        cs_agent::lang::Say::DeveloperPreview,
        &[],
    ))
}

async fn launch(developer: &Developer, ws: Workspace) -> Result<(), String> {
    let _access = ws
        .conversation
        .try_lock()
        .map_err(|_| "A developer operation is in progress.")?;
    if ws.cancel.is_cancelled() {
        return Err("Developer mode is off.".into());
    }
    let mut preview = developer
        .preview
        .try_lock()
        .map_err(|_| "A preview is building.")?;
    if let Some(child) = preview.as_mut()
        && child.try_wait().map_err(|e| e.to_string())?.is_none()
    {
        return Err("Close the running preview before launching a new build.".into());
    }
    let build = ws.clone();
    let data = developer.preview_data.clone();
    *preview = Some(
        tauri::async_runtime::spawn_blocking(move || build_preview(&build, &data))
            .await
            .map_err(|e| e.to_string())??,
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direct_workspace_preserves_staged_unstaged_and_untracked_edits() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repo");
        std::fs::create_dir_all(root.join("src-tauri")).unwrap();
        std::fs::create_dir_all(root.join("crates/agent")).unwrap();
        std::fs::write(root.join("src-tauri/tauri.conf.json"), "{}").unwrap();
        std::fs::write(root.join("crates/agent/Cargo.toml"), "").unwrap();
        git(&root, &["init"]).unwrap();
        git(&root, &["add", "."]).unwrap();
        git(
            &root,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.org",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "-m",
                "setup",
            ],
        )
        .unwrap();
        git(&root, &["branch", "assistant"]).unwrap();
        assert_eq!(available_branch(&root).unwrap(), BRANCH);
        git(&root, &["branch", BRANCH]).unwrap();
        git(&root, &["branch", "assistant-development-2/topic"]).unwrap();
        let tracked = root.join("src-tauri/tauri.conf.json");
        std::fs::write(&tracked, "staged").unwrap();
        git(&root, &["add", "src-tauri/tauri.conf.json"]).unwrap();
        std::fs::write(&tracked, "unstaged").unwrap();
        std::fs::write(root.join("note.txt"), "new file").unwrap();
        let ws = Workspace::open(root.clone()).unwrap();
        assert_eq!(ws.path, root.canonicalize().unwrap());
        assert_eq!(ws.branch, "assistant-development-3");
        assert_eq!(
            git(&root, &["show", ":src-tauri/tauri.conf.json"]).unwrap(),
            "staged"
        );
        assert_eq!(std::fs::read_to_string(&tracked).unwrap(), "unstaged");
        assert_eq!(
            std::fs::read_to_string(ws.path.join("note.txt")).unwrap(),
            "new file"
        );
        assert_eq!(Workspace::open(root.clone()).unwrap().branch, ws.branch);
        git(&root, &["switch", "--detach"]).unwrap();
        assert!(ws.validate().is_err());
    }
}
