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

//! Isolated Git worktrees for asynchronous development tasks.
//!
//! Every git invocation disables repository hooks (`core.hooksPath=/dev/null`)
//! so untrusted repository scripts never execute during task creation,
//! inspection, or cleanup. Diff statistics and commit lists are always read
//! directly from Git rather than trusted from model text.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

const BRANCH_PREFIX: &str = "cs/";
const MAX_SLUG_LEN: usize = 40;

/// Metadata identifying one task's isolated Git worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeSpec {
    pub repo_root: PathBuf,
    pub worktree_path: PathBuf,
    pub branch: String,
    pub base_ref: String,
}

/// One commit created on a task branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitSummary {
    pub hash: String,
    pub subject: String,
}

/// Objective change summary computed directly from Git.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeReport {
    pub branch: String,
    pub base_ref: String,
    pub commits: Vec<CommitSummary>,
    pub files_changed: Vec<String>,
    pub insertions: u64,
    pub deletions: u64,
    pub uncommitted_files: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum WorktreeError {
    #[error("not a git repository")]
    NotAGitRepo,
    #[error("invalid worktree identifier")]
    InvalidId,
    #[error("worktree path conflicts with repository root")]
    PathConflict,
    #[error("repository has uncommitted changes; merge refused")]
    DirtyRepository,
    #[error("git {command} failed: {stderr}")]
    Git { command: String, stderr: String },
    #[error("worktree io: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, WorktreeError>;

fn git_cmd(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW keeps git silent when spawned from a GUI app.
        cmd.creation_flags(0x0800_0000);
    }
    cmd.current_dir(dir)
        .args(["-c", "core.hooksPath=/dev/null"]);
    cmd
}

fn run_git(dir: &Path, args: &[&str]) -> Result<String> {
    let output = git_cmd(dir).args(args).output()?;
    if !output.status.success() {
        return Err(WorktreeError::Git {
            command: args.first().copied().unwrap_or("git").to_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim_end_matches(&['\r', '\n'][..])
        .to_owned())
}

fn valid_task_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 48
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Converts a task title or hint into a safe Git branch slug.
pub fn sanitize_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = true;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= MAX_SLUG_LEN {
            break;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "task".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn pick_branch(repo_root: &Path, slug: &str) -> Result<String> {
    let refs = run_git(
        repo_root,
        &["for-each-ref", "--format=%(refname:strip=2)", "refs/heads"],
    )?;
    let existing: Vec<String> = refs.lines().map(|l| l.to_ascii_lowercase()).collect();
    for index in 1u32.. {
        let candidate = if index == 1 {
            format!("{BRANCH_PREFIX}{slug}")
        } else {
            format!("{BRANCH_PREFIX}{slug}-{index}")
        };
        let lower = candidate.to_ascii_lowercase();
        let prefix = format!("{lower}/");
        if !existing
            .iter()
            .any(|name| name == &lower || name.starts_with(&prefix))
        {
            return Ok(candidate);
        }
    }
    unreachable!()
}

/// Creates a dedicated worktree and branch for a development task.
pub fn create(
    repo: &Path,
    worktrees_root: &Path,
    task_id: &str,
    slug_hint: &str,
) -> Result<WorktreeSpec> {
    if !valid_task_id(task_id) {
        return Err(WorktreeError::InvalidId);
    }
    let top =
        run_git(repo, &["rev-parse", "--show-toplevel"]).map_err(|_| WorktreeError::NotAGitRepo)?;
    let repo_root = PathBuf::from(top);
    let base_ref = run_git(&repo_root, &["rev-parse", "HEAD"])?;
    let slug = sanitize_slug(slug_hint);
    let branch = pick_branch(&repo_root, &slug)?;

    std::fs::create_dir_all(worktrees_root)?;
    let worktree_path = worktrees_root.join(task_id);
    if worktree_path == repo_root {
        return Err(WorktreeError::PathConflict);
    }
    let path_str = worktree_path.to_string_lossy().into_owned();
    run_git(
        &repo_root,
        &["worktree", "add", "-b", &branch, &path_str, &base_ref],
    )?;

    Ok(WorktreeSpec {
        repo_root,
        worktree_path,
        branch,
        base_ref,
    })
}

/// Computes an objective report of commits, changed files, and line deltas.
pub fn inspect(spec: &WorktreeSpec) -> Result<WorktreeReport> {
    let range = format!("{}..HEAD", spec.base_ref);
    let log_out = run_git(&spec.worktree_path, &["log", "--format=%h\t%s", &range])?;
    let commits = log_out
        .lines()
        .filter_map(|line| {
            let (hash, subject) = line.split_once('\t')?;
            Some(CommitSummary {
                hash: hash.to_owned(),
                subject: subject.to_owned(),
            })
        })
        .collect();

    let numstat = run_git(&spec.worktree_path, &["diff", "--numstat", &spec.base_ref])?;
    let mut insertions = 0u64;
    let mut deletions = 0u64;
    let mut files = BTreeSet::new();
    for line in numstat.lines() {
        let mut parts = line.splitn(3, '\t');
        let (Some(add), Some(del), Some(file)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        if let Ok(n) = add.parse::<u64>() {
            insertions = insertions.saturating_add(n);
        }
        if let Ok(n) = del.parse::<u64>() {
            deletions = deletions.saturating_add(n);
        }
        if !file.is_empty() {
            files.insert(file.to_owned());
        }
    }

    let porcelain = run_git(&spec.worktree_path, &["status", "--porcelain"])?;
    let mut uncommitted = Vec::new();
    for line in porcelain.lines() {
        if line.len() >= 4 {
            let path = line[3..].trim().to_owned();
            if !path.is_empty() {
                files.insert(path.clone());
                uncommitted.push(path);
            }
        }
    }

    Ok(WorktreeReport {
        branch: spec.branch.clone(),
        base_ref: spec.base_ref.clone(),
        commits,
        files_changed: files.into_iter().collect(),
        insertions,
        deletions,
        uncommitted_files: uncommitted,
    })
}

/// Merges the task branch into the currently checked-out branch of `repo_root`.
///
/// Refuses to run when `repo_root` has uncommitted changes so user edits are
/// never clobbered.
pub fn merge_into_current(spec: &WorktreeSpec) -> Result<String> {
    let status = run_git(&spec.repo_root, &["status", "--porcelain"])?;
    if !status.trim().is_empty() {
        return Err(WorktreeError::DirtyRepository);
    }
    let msg = format!("Merge task branch {}", spec.branch);
    run_git(
        &spec.repo_root,
        &["merge", "--no-ff", "-m", &msg, &spec.branch],
    )?;
    run_git(&spec.repo_root, &["rev-parse", "--short", "HEAD"])
}

/// Removes a task's worktree directory and optionally deletes its local branch.
pub fn remove(spec: &WorktreeSpec, delete_branch: bool) -> Result<()> {
    if spec.worktree_path == spec.repo_root {
        return Err(WorktreeError::PathConflict);
    }
    if spec.worktree_path.exists() {
        let path_str = spec.worktree_path.to_string_lossy().into_owned();
        run_git(
            &spec.repo_root,
            &["worktree", "remove", "--force", &path_str],
        )?;
    } else {
        let _ = run_git(&spec.repo_root, &["worktree", "prune"]);
    }
    if delete_branch {
        let _ = run_git(&spec.repo_root, &["branch", "-D", &spec.branch]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn init_repo() -> TempDir {
        let dir = TempDir::new().expect("tempdir");
        let p = dir.path();
        run_git(p, &["init"]).expect("git init");
        run_git(p, &["config", "user.name", "John"]).expect("user.name");
        run_git(p, &["config", "user.email", "john@example.org"]).expect("user.email");
        std::fs::write(p.join("README.md"), "hello\n").expect("write");
        run_git(p, &["add", "README.md"]).expect("add");
        run_git(p, &["commit", "-m", "initial"]).expect("commit");
        dir
    }

    #[test]
    fn sanitize_slug_normalizes_and_bounds() {
        assert_eq!(sanitize_slug("Add CSV Export!!"), "add-csv-export");
        assert_eq!(sanitize_slug("   ---   "), "task");
        assert!(sanitize_slug(&"a".repeat(100)).len() <= MAX_SLUG_LEN);
    }

    #[test]
    fn create_inspect_merge_and_remove_worktree() {
        let repo = init_repo();
        let wt_root = TempDir::new().expect("wt_root");

        let spec = create(repo.path(), wt_root.path(), "t001", "Add CSV export").expect("create");
        assert_eq!(spec.branch, "cs/add-csv-export");
        assert!(spec.worktree_path.join("README.md").exists());

        std::fs::write(spec.worktree_path.join("export.rs"), "fn export() {}\n").expect("write");
        run_git(&spec.worktree_path, &["add", "export.rs"]).expect("add");
        run_git(&spec.worktree_path, &["commit", "-m", "add export"]).expect("commit");
        std::fs::write(spec.worktree_path.join("notes.txt"), "draft\n").expect("draft");

        let report = inspect(&spec).expect("inspect");
        assert_eq!(report.commits.len(), 1);
        assert_eq!(report.commits[0].subject, "add export");
        assert_eq!(report.insertions, 1);
        assert!(report.files_changed.contains(&"export.rs".to_owned()));
        assert!(report.uncommitted_files.contains(&"notes.txt".to_owned()));

        // Dirty main repo must refuse merge.
        std::fs::write(repo.path().join("dirty.txt"), "x").expect("dirty");
        assert!(matches!(
            merge_into_current(&spec),
            Err(WorktreeError::DirtyRepository)
        ));
        std::fs::remove_file(repo.path().join("dirty.txt")).expect("clean");

        let merge_hash = merge_into_current(&spec).expect("merge");
        assert!(!merge_hash.is_empty());
        assert!(repo.path().join("export.rs").exists());

        remove(&spec, true).expect("remove");
        assert!(!spec.worktree_path.exists());
    }

    #[test]
    fn duplicate_slugs_get_unique_branches() {
        let repo = init_repo();
        let wt_root = TempDir::new().expect("wt_root");

        let a = create(repo.path(), wt_root.path(), "t1", "Fix Bug").expect("a");
        let b = create(repo.path(), wt_root.path(), "t2", "Fix Bug").expect("b");
        assert_eq!(a.branch, "cs/fix-bug");
        assert_eq!(b.branch, "cs/fix-bug-2");

        remove(&a, true).expect("rm a");
        remove(&b, true).expect("rm b");
    }
}
