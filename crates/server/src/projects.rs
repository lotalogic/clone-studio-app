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

//! Projects: work the assistant does with one brain, which the user starts
//! by voice ("start a new project, …", "I want to work on …") and comes
//! back to from the Projects screen or by name.
//!
//! A project is a record, one JSON file per project under
//! `<data root>/projects/` (a corrupt file loses that project only), plus
//! the id of the current one in `current`. The data root is a parameter:
//! the first-run mode's root keeps its own projects.
//!
//! What a project holds never reaches a model by itself: its folder is a
//! path of the user's disk (developer mode's repository, which developer
//! mode already tells its coding turns), and its session id goes back to
//! the vendor's program only, as `--resume` / `exec resume` does today.

use cs_lang::Lang;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// One vendor provider/program and model used on a project, with the resume
/// parameters needed to continue its conversation later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderUsage {
    /// Provider id (`claude-cli`, `codex-cli`, `agy-cli`, `anthropic`, `openai`, …).
    pub provider: String,
    /// Vendor CLI program name (`claude`, `codex`, `agy`), or `None` for hosted/local APIs.
    #[serde(default)]
    pub program: Option<String>,
    /// Model id used with this provider (`None`: provider's default).
    #[serde(default)]
    pub model: Option<String>,
    /// Vendor session, conversation, or thread id once a turn/task yielded one.
    #[serde(default)]
    pub session_id: Option<String>,
    /// Non-interactive CLI resume arguments for this provider and session
    /// (e.g. `["--resume", "<id>"]`, `["exec", "resume", "<id>"]`,
    /// `["--conversation", "<id>"]`). Empty for non-CLI providers.
    #[serde(default)]
    pub resume_args: Vec<String>,
    /// Unix milliseconds when this provider was last used on the project.
    #[serde(default)]
    pub last_used_at: u64,
}

/// The CLI executable name for a CLI brain provider, or `None` for non-CLI providers.
pub fn program_for_provider(provider: &str) -> Option<&'static str> {
    match provider {
        "claude-cli" => Some("claude"),
        "codex-cli" => Some("codex"),
        "agy-cli" => Some("agy"),
        _ => None,
    }
}

/// The CLI resume arguments for `provider` and an optional saved `session_id`.
/// Returns an empty list for hosted/local providers that do not run a vendor CLI.
pub fn resume_args_for(provider: &str, session_id: Option<&str>) -> Vec<String> {
    let sid = session_id.map(str::trim).filter(|s| !s.is_empty());
    match provider {
        "claude-cli" => match sid {
            Some(id) => vec!["--resume".into(), id.into()],
            None => vec!["--continue".into()],
        },
        "codex-cli" => match sid {
            Some(id) => vec!["exec".into(), "resume".into(), id.into()],
            None => vec!["exec".into(), "resume".into(), "--last".into()],
        },
        "agy-cli" => match sid {
            Some(id) => vec!["--conversation".into(), id.into()],
            None => vec!["--continue".into()],
        },
        _ => Vec::new(),
    }
}

/// Recorded discussion-watch setup on a messaging project: never stores the
/// discussion name (site data) or any automatic-reply consent (always
/// confirmed afresh by a trusted click).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectWatch {
    /// Messaging site host (e.g. `web.whatsapp.com`).
    pub site: String,
    /// Chosen voice id (`None` until chosen).
    #[serde(default)]
    pub voice_id: Option<String>,
    /// Whether automatic replies were requested for this project: on resume
    /// this only preselects the automatic-reply option so the trusted confirm
    /// click is always asked again.
    #[serde(default)]
    pub prefer_auto: bool,
}

/// One project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    /// Letters and digits only (it names the project's file).
    pub id: String,
    /// Short, from the name said or the goal.
    pub title: String,
    /// What the user said they want done, when they said it.
    #[serde(default)]
    pub goal: Option<String>,
    /// The brain it runs with: its provider (`codex-cli`, `claude-cli`…)…
    pub provider: String,
    /// …and that provider's model (`None`: the provider's own default).
    #[serde(default)]
    pub model: Option<String>,
    /// The folder it works in: developer mode's repository for a project
    /// on the app's own code; `None` for the others (not editable yet).
    #[serde(default)]
    pub folder: Option<String>,
    /// Unix milliseconds.
    pub created_at: u64,
    pub last_used_at: u64,
    /// The vendor program's session (Claude session id, Codex thread id,
    /// Antigravity conversation id), once a turn of this project gave one.
    #[serde(default)]
    pub session: Option<String>,
    /// Every provider/program and model used on this project, with its resume
    /// parameters, most recently used first. Missing in older files: defaults empty.
    #[serde(default)]
    pub providers: Vec<ProviderUsage>,
    /// Messaging discussion watch recorded for this project (site host and
    /// voice id; never the discussion name or any consent). Missing in older
    /// files: defaults to `None`.
    #[serde(default)]
    pub watch: Option<ProjectWatch>,
}

impl Project {
    /// Saved session/conversation id for `provider`, checking `providers` first
    /// and falling back to the legacy top-level `session` field.
    pub fn session_for(&self, provider: &str) -> Option<&str> {
        self.providers
            .iter()
            .find(|u| u.provider == provider)
            .and_then(|u| u.session_id.as_deref())
            .or_else(|| {
                (self.provider == provider)
                    .then_some(self.session.as_deref())
                    .flatten()
            })
    }

    /// Program name and CLI resume arguments for the project's active provider,
    /// when it runs through a vendor CLI.
    pub fn active_resume(&self) -> Option<(&'static str, Vec<String>)> {
        let program = program_for_provider(&self.provider)?;
        if let Some(usage) = self.providers.iter().find(|u| u.provider == self.provider) {
            if !usage.resume_args.is_empty() {
                return Some((program, usage.resume_args.clone()));
            }
            return Some((
                program,
                resume_args_for(&self.provider, usage.session_id.as_deref()),
            ));
        }
        Some((
            program,
            resume_args_for(&self.provider, self.session.as_deref()),
        ))
    }

    /// Upserts `provider` in `self.providers` (most recently used first),
    /// preserving any existing session id when `session_id` is `None`.
    pub fn record_provider(
        &mut self,
        provider: &str,
        model: Option<&str>,
        session_id: Option<&str>,
        at: u64,
    ) {
        let existing_session = self
            .providers
            .iter()
            .find(|u| u.provider == provider)
            .and_then(|u| u.session_id.clone())
            .or_else(|| {
                (self.provider == provider)
                    .then(|| self.session.clone())
                    .flatten()
            });
        let existing_model = self
            .providers
            .iter()
            .find(|u| u.provider == provider)
            .and_then(|u| u.model.clone());
        let merged_session = session_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or(existing_session);
        let merged_model = model
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(String::from)
            .or(existing_model);
        self.providers.retain(|u| u.provider != provider);
        self.providers.insert(
            0,
            ProviderUsage {
                provider: provider.to_string(),
                program: program_for_provider(provider).map(String::from),
                model: merged_model,
                resume_args: resume_args_for(provider, merged_session.as_deref()),
                session_id: merged_session,
                last_used_at: at,
            },
        );
    }
}

/// What a new project is made of.
#[derive(Debug, Clone, Default)]
pub struct NewProject {
    pub title: String,
    pub goal: Option<String>,
    pub provider: String,
    pub model: Option<String>,
    pub folder: Option<String>,
    pub watch: Option<ProjectWatch>,
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    #[error("no such project")]
    NotFound,
    #[error("project store: {0}")]
    Io(#[from] std::io::Error),
    #[error("project store: {0}")]
    Json(#[from] serde_json::Error),
    #[error("project store: a task failed")]
    Join,
}

pub type Result<T> = std::result::Result<T, ProjectError>;

/// The projects of one data root.
#[derive(Clone)]
pub struct ProjectStore {
    inner: Arc<Inner>,
}

struct Inner {
    dir: PathBuf,
    /// One change at a time (a read, a change and a write).
    write: tokio::sync::Mutex<()>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// An id that can name a file: letters and digits, at most 40.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

fn new_id() -> String {
    let mut b = [0u8; 6];
    // Without the OS's randomness, the time alone (and the existing files
    // are checked before writing) still gives a usable id.
    let _ = getrandom::fill(&mut b);
    let rand: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("p{:x}{rand}", now_ms())
}

/// The blocking part: plain file I/O on the store's folder.
mod disk {
    use super::*;

    pub fn read(dir: &Path, id: &str) -> Result<Project> {
        if !valid_id(id) {
            return Err(ProjectError::NotFound);
        }
        let bytes = match std::fs::read(dir.join(format!("{id}.json"))) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(ProjectError::NotFound);
            }
            Err(e) => return Err(e.into()),
        };
        let p: Project = serde_json::from_slice(&bytes)?;
        if p.id != id {
            return Err(ProjectError::NotFound);
        }
        Ok(p)
    }

    /// Written whole, then renamed over the old file: a crash leaves the
    /// old one or the new one, never half of one.
    pub fn write(dir: &Path, p: &Project) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{}.json.tmp", p.id));
        std::fs::write(&tmp, serde_json::to_vec_pretty(p)?)?;
        std::fs::rename(&tmp, dir.join(format!("{}.json", p.id)))?;
        Ok(())
    }

    /// Every readable project, most recently used first. A file that does
    /// not parse is skipped (logged), the others are kept.
    pub fn list(dir: &Path) -> Vec<Project> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut out: Vec<Project> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let id = name.strip_suffix(".json")?.to_string();
                match read(dir, &id) {
                    Ok(p) => Some(p),
                    Err(err) => {
                        log::warn!("projects: {name} skipped: {err}");
                        None
                    }
                }
            })
            .collect();
        out.sort_by(|a, b| {
            b.last_used_at
                .cmp(&a.last_used_at)
                .then(b.created_at.cmp(&a.created_at))
        });
        out
    }

    pub fn current(dir: &Path) -> Option<String> {
        let id = std::fs::read_to_string(dir.join("current")).ok()?;
        let id = id.trim().to_string();
        valid_id(&id).then_some(id)
    }

    pub fn set_current(dir: &Path, id: Option<&str>) -> Result<()> {
        let path = dir.join("current");
        match id {
            Some(id) => {
                std::fs::create_dir_all(dir)?;
                std::fs::write(path, id)?;
            }
            None => match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            },
        }
        Ok(())
    }
}

impl ProjectStore {
    /// The store of `data_root` (its `projects` folder, made on the first
    /// write).
    pub fn new(data_root: &Path) -> Self {
        Self {
            inner: Arc::new(Inner {
                dir: data_root.join("projects"),
                write: tokio::sync::Mutex::new(()),
            }),
        }
    }

    async fn blocking<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Path) -> T + Send + 'static,
    ) -> std::result::Result<T, ProjectError> {
        let dir = self.inner.dir.clone();
        tokio::task::spawn_blocking(move || f(&dir))
            .await
            .map_err(|_| ProjectError::Join)
    }

    /// Every project, most recently used first.
    pub async fn list(&self) -> Vec<Project> {
        self.blocking(disk::list).await.unwrap_or_default()
    }

    pub async fn get(&self, id: &str) -> Result<Project> {
        let id = id.to_string();
        self.blocking(move |d| disk::read(d, &id)).await?
    }

    pub async fn create(&self, new: NewProject) -> Result<Project> {
        let _w = self.inner.write.lock().await;
        let at = now_ms();
        let mut p = Project {
            id: new_id(),
            title: new.title,
            goal: new.goal,
            provider: new.provider.clone(),
            model: new.model.clone(),
            folder: new.folder,
            created_at: at,
            last_used_at: at,
            session: None,
            providers: Vec::new(),
            watch: new.watch,
        };
        if !new.provider.is_empty() {
            p.record_provider(&new.provider, new.model.as_deref(), None, at);
        }
        let w = p.clone();
        self.blocking(move |d| disk::write(d, &w)).await??;
        Ok(p)
    }

    /// Changes one project with `f` and saves it.
    async fn change(
        &self,
        id: &str,
        f: impl FnOnce(&mut Project) + Send + 'static,
    ) -> Result<Project> {
        let _w = self.inner.write.lock().await;
        let id = id.to_string();
        self.blocking(move |d| {
            let mut p = disk::read(d, &id)?;
            f(&mut p);
            disk::write(d, &p)?;
            Ok(p)
        })
        .await?
    }

    /// Used now: it moves to the top of the list.
    pub async fn touch(&self, id: &str) -> Result<Project> {
        let at = now_ms();
        self.change(id, move |p| p.last_used_at = at.max(p.last_used_at + 1))
            .await
    }

    /// The brain it runs with from now on. Restores any previously saved
    /// session for `provider` (another vendor's session never carries over).
    pub async fn set_brain(
        &self,
        id: &str,
        provider: &str,
        model: Option<&str>,
    ) -> Result<Project> {
        let (provider, model) = (provider.to_string(), model.map(String::from));
        let at = now_ms();
        self.change(id, move |p| {
            let restored = p
                .providers
                .iter()
                .find(|u| u.provider == provider)
                .and_then(|u| u.session_id.clone());
            if p.provider != provider {
                // Another vendor's program cannot resume this session; restore
                // its own saved session if it ran on this project before.
                p.session = restored;
            }
            p.provider = provider.clone();
            p.model = model.clone();
            p.last_used_at = at.max(p.last_used_at + 1);
            p.record_provider(&provider, model.as_deref(), None, p.last_used_at);
        })
        .await
    }

    /// The vendor program's session this project continues (for its active provider).
    pub async fn set_session(&self, id: &str, session: &str) -> Result<Project> {
        let session = session.to_string();
        let at = now_ms();
        self.change(id, move |p| {
            p.session = Some(session.clone());
            let provider = p.provider.clone();
            let model = p.model.clone();
            p.record_provider(&provider, model.as_deref(), Some(&session), at);
        })
        .await
    }

    /// Records a session/conversation id produced by `provider` (and optional
    /// `model`) on this project, keeping per-provider resume history intact.
    pub async fn record_session(
        &self,
        id: &str,
        provider: &str,
        model: Option<&str>,
        session: &str,
    ) -> Result<Project> {
        let (provider, model, session) = (
            provider.to_string(),
            model.map(String::from),
            session.to_string(),
        );
        let at = now_ms();
        self.change(id, move |p| {
            if p.provider == provider {
                p.session = Some(session.clone());
                if model.is_some() {
                    p.model = model.clone();
                }
            }
            p.last_used_at = at.max(p.last_used_at + 1);
            p.record_provider(&provider, model.as_deref(), Some(&session), p.last_used_at);
        })
        .await
    }

    /// Associates a user-selected local repository folder with this project.
    pub async fn set_folder(&self, id: &str, folder: Option<String>) -> Result<Project> {
        self.change(id, move |p| p.folder = folder).await
    }

    /// Records the messaging watch setup (site host, optional voice id, and
    /// automatic-reply preference; never the discussion name or any consent)
    /// and optionally updates the project's saved goal/instructions.
    pub async fn set_watch(
        &self,
        id: &str,
        watch: ProjectWatch,
        goal: Option<String>,
    ) -> Result<Project> {
        let at = now_ms();
        self.change(id, move |p| {
            p.watch = Some(watch);
            if let Some(g) = goal.filter(|g| !g.trim().is_empty()) {
                p.goal = Some(g);
            }
            p.last_used_at = at.max(p.last_used_at + 1);
        })
        .await
    }

    /// Removes it (and makes no project current if it was). `false`: there
    /// was no such project.
    pub async fn remove(&self, id: &str) -> Result<bool> {
        let _w = self.inner.write.lock().await;
        if !valid_id(id) {
            return Ok(false);
        }
        let id = id.to_string();
        self.blocking(move |d| {
            let gone = match std::fs::remove_file(d.join(format!("{id}.json"))) {
                Ok(()) => true,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                Err(e) => return Err(e.into()),
            };
            if disk::current(d).as_deref() == Some(id.as_str()) {
                disk::set_current(d, None)?;
            }
            Ok(gone)
        })
        .await?
    }

    /// The project the assistant works on now, if any.
    pub async fn current(&self) -> Option<Project> {
        self.blocking(|d| disk::current(d).and_then(|id| disk::read(d, &id).ok()))
            .await
            .ok()
            .flatten()
    }

    pub async fn set_current(&self, id: Option<&str>) -> Result<()> {
        let _w = self.inner.write.lock().await;
        if let Some(id) = id {
            self.get(id).await?;
        }
        let id = id.map(String::from);
        self.blocking(move |d| disk::set_current(d, id.as_deref()))
            .await?
    }

    /// The project whose title is `name` as said (case, accents and
    /// punctuation aside; a word of four letters or more within one letter,
    /// as speech to text spells names), the most recent first. Also matches
    /// an unambiguous multi-character token/prefix when the user refers to a
    /// project by a shorter form (e.g. "real-estate" for "Real-estate listings").
    pub async fn find_named(&self, name: &str) -> Option<Project> {
        let want = cs_lang::fold(name);
        if want.is_empty() {
            return None;
        }
        let list = self.list().await;
        if let Some(p) = list.iter().find(|p| cs_lang::fold(&p.title) == want) {
            return Some(p.clone());
        }
        if let Some(p) = list.iter().find(|p| {
            let words = vec![p.title.clone()];
            let title_words = cs_lang::fold(&p.title).split(' ').count();
            title_words == want.split(' ').count() && crate::workflows::said_loosely(&words, name)
        }) {
            return Some(p.clone());
        }
        // Unambiguous subset match for longer titles when the user says a
        // distinctive part of the title (at least 6 chars so short generic
        // single words like "Clone" do not accidentally match "Clone Studio").
        if want.chars().count() >= 6 {
            let want_tokens: Vec<&str> =
                want.split(' ').filter(|w| w.chars().count() >= 3).collect();
            if !want_tokens.is_empty() {
                let hits: Vec<&Project> = list
                    .iter()
                    .filter(|p| {
                        let title = cs_lang::fold(&p.title);
                        let title_tokens: Vec<&str> = title.split(' ').collect();
                        want_tokens
                            .iter()
                            .all(|wt| title_tokens.iter().any(|tt| tt == wt || tt.starts_with(wt)))
                    })
                    .collect();
                if hits.len() == 1 {
                    return Some(hits[0].clone());
                }
            }
        }
        None
    }
}

// ---------------------------------------------------------------- words

/// `text` from `start` to `end` (byte offsets), without the punctuation and
/// spaces speech to text puts around it.
fn cleaned(text: &str) -> String {
    text.trim_matches(|c: char| {
        c.is_whitespace() || (!c.is_alphanumeric() && c != '"' && c != '\'')
    })
    .trim()
    .to_string()
}

/// Where the longest form of `c` is in `text`, as byte offsets of the
/// original text.
fn found(lang: Lang, c: cs_lang::Concept, text: &str) -> Option<(usize, usize)> {
    let (s, e) = cs_lang::lexicon(lang).find(c, text)?;
    let toks = cs_lang::tokens(text);
    Some((toks.get(s)?.start, toks.get(e.checked_sub(1)?)?.end))
}

/// `text` without a form of `c` at its start.
fn without_lead(lang: Lang, c: cs_lang::Concept, text: &str) -> String {
    let text = cleaned(text);
    match found(lang, c, &text) {
        Some((0, end)) => cleaned(&text[end..]),
        _ => text,
    }
}

/// `text` without a form of `c` at its end.
fn without_end(lang: Lang, c: cs_lang::Concept, text: &str) -> String {
    let lex = cs_lang::lexicon(lang);
    let toks = cs_lang::tokens(text);
    let folded: Vec<&str> = toks.iter().map(|t| t.folded.as_str()).collect();
    for (i, t) in toks.iter().enumerate().skip(1) {
        if lex.starts_at(c, &folded, i) == Some(toks.len() - i) {
            return cleaned(&text[..t.start]);
        }
    }
    cleaned(text)
}

/// Matches `"start a WhatsApp project ..."` where a messaging site name sits
/// inside the `new_project` phrase (for instance between "a" and "project"):
/// drops the site token(s) temporarily to find `NEW_PROJECT`, then maps the
/// end token back to its byte offset in `text`.
fn new_project_with_site_end(lang: Lang, text: &str) -> Option<usize> {
    crate::messaging_sites::host_of(lang, text)?;
    let toks = cs_lang::tokens(text);
    let mut kept_words: Vec<&str> = Vec::with_capacity(toks.len());
    let mut orig_idx: Vec<usize> = Vec::with_capacity(toks.len());
    for (i, t) in toks.iter().enumerate() {
        if crate::messaging_sites::by_said(lang, &t.folded).is_some() {
            continue;
        }
        kept_words.push(t.folded.as_str());
        orig_idx.push(i);
    }
    let lex = cs_lang::lexicon(lang);
    for start in 0..kept_words.len() {
        if let Some(len) = lex.starts_at(cs_lang::lex::projects::NEW_PROJECT, &kept_words, start) {
            let last = orig_idx.get(start + len - 1).copied()?;
            return Some(toks[last].end);
        }
    }
    None
}

/// The goal said with a request to start a project ("start a new project,
/// I want you to optimise your code" → "optimise your code"): what follows
/// the request, its lead-in words off. `None` without the request's words
/// or without a goal after them.
pub fn goal_said(lang: Lang, text: &str) -> Option<String> {
    use cs_lang::lex::projects as w;
    let end = match found(lang, w::NEW_PROJECT, text) {
        Some((_, end)) => end,
        None => new_project_with_site_end(lang, text)?,
    };
    let mut goal = without_lead(lang, w::GOAL_LEAD, &text[end..]);
    // In phrases like "démarre un projet WhatsApp et contacte ...", drop a
    // lone leading messaging site token when followed by a conjunction.
    let toks = cs_lang::tokens(&goal);
    if toks.len() >= 3
        && crate::messaging_sites::by_said(lang, &toks[0].folded).is_some()
        && cs_lang::lexicon(lang).word(cs_lang::lex::outreach::GOAL_CONJ, &toks[1].folded)
    {
        goal = cleaned(&goal[toks[2].start..]);
    }
    goal = without_lead(lang, cs_lang::lex::outreach::GOAL_CONJ, &goal);
    goal = without_lead(lang, w::GOAL_LEAD, &goal);
    (!goal.is_empty()).then_some(goal)
}

/// The project named in "I want to work on Clone Studio", "resume the
/// real-estate project" (and the languages whose verb comes last,
/// "Clone Studioの作業をしたい"). `None` for a request to start a new
/// project (its words after it are a goal, not a name).
pub fn name_said(lang: Lang, text: &str) -> Option<String> {
    use cs_lang::lex::projects as w;
    if found(lang, w::NEW_PROJECT, text).is_some() {
        return None;
    }
    let (start, end) = found(lang, w::WORK_ON, text)?;
    let after = cleaned(&text[end..]);
    let name = if after.is_empty() {
        cleaned(&text[..start])
    } else {
        after
    };
    let name = without_end(lang, w::NAME_END, &name);
    let name = without_lead(lang, w::NAME_LEAD, &name);
    let name = without_end(lang, w::NAME_END, &name);
    (!name.is_empty() && name.chars().count() <= 80).then_some(name)
}

/// `name` names the app's own source code ("Clone Studio").
pub fn is_app(lang: Lang, name: &str) -> bool {
    let lex = cs_lang::lexicon(lang);
    lex.is(cs_lang::lex::projects::APP, name)
        || cs_lang::fold(name).replace(' ', "") == "clonestudio"
}

/// Whether a goal explicitly mentions Clone Studio's own source code
/// ("optimise your code", "Clone Studio").
pub fn goal_mentions_app(lang: Lang, goal: &str) -> bool {
    let lex = cs_lang::lexicon(lang);
    lex.find(cs_lang::lex::projects::APP, goal).is_some()
        || cs_lang::fold(goal).contains("clonestudio")
}

/// A short title for a project: the name said, else the goal's first words
/// (at most 48 characters, cut between words), its first letter capital.
pub fn title_for(lang: Lang, name: Option<&str>, goal: Option<&str>) -> String {
    let base = match (name, goal) {
        (Some(n), _) if !n.trim().is_empty() => cleaned(n),
        (_, Some(g)) => without_lead(lang, cs_lang::lex::projects::GOAL_LEAD, g),
        _ => String::new(),
    };
    let mut title = String::new();
    for word in base.split_whitespace() {
        let next = if title.is_empty() {
            word.to_string()
        } else {
            format!("{title} {word}")
        };
        if next.chars().count() > 48 {
            if title.is_empty() {
                title = next.chars().take(48).collect();
            }
            title.push('…');
            break;
        }
        title = next;
    }
    let title = title.trim_end_matches([',', ';', ':', '.']).to_string();
    let mut chars = title.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => cs_lang::tr!(lang, projects::TITLE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(title: &str) -> NewProject {
        NewProject {
            title: title.into(),
            goal: Some("optimise the code".into()),
            provider: "codex-cli".into(),
            model: Some("gpt-x".into()),
            folder: None,
            watch: None,
        }
    }

    #[tokio::test]
    async fn create_list_touch_remove() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProjectStore::new(dir.path());
        assert!(store.list().await.is_empty());
        assert!(store.current().await.is_none());
        let a = store.create(new("Alpha")).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(3)).await;
        let b = store.create(new("Beta")).await.unwrap();
        let titles = |l: Vec<Project>| l.into_iter().map(|p| p.title).collect::<Vec<_>>();
        // Most recent first.
        assert_eq!(titles(store.list().await), ["Beta", "Alpha"]);
        store.touch(&a.id).await.unwrap();
        assert_eq!(titles(store.list().await), ["Alpha", "Beta"]);
        // The current one, and its session.
        store.set_current(Some(&b.id)).await.unwrap();
        store.set_session(&b.id, "0123abcd-4567").await.unwrap();
        let cur = store.current().await.unwrap();
        assert_eq!(cur.id, b.id);
        assert_eq!(cur.session.as_deref(), Some("0123abcd-4567"));
        // Another vendor: the session does not carry over.
        let moved = store.set_brain(&b.id, "claude-cli", None).await.unwrap();
        assert_eq!(moved.session, None);
        assert!(store.set_current(Some("nope")).await.is_err());
        // Removing the current one leaves none current.
        assert!(store.remove(&b.id).await.unwrap());
        assert!(!store.remove(&b.id).await.unwrap());
        assert!(store.current().await.is_none());
        assert_eq!(titles(store.list().await), ["Alpha"]);
        // Ids never reach outside the folder.
        assert!(!store.remove("../x").await.unwrap());
        assert!(store.get("../current").await.is_err());
    }

    #[tokio::test]
    async fn a_corrupt_file_loses_only_its_project() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProjectStore::new(dir.path());
        let a = store.create(new("Alpha")).await.unwrap();
        let b = store.create(new("Beta")).await.unwrap();
        std::fs::write(
            dir.path().join("projects").join(format!("{}.json", b.id)),
            "{not json",
        )
        .unwrap();
        std::fs::write(dir.path().join("projects").join("stray.txt"), "x").unwrap();
        let list = store.list().await;
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, a.id);
        // The store still writes.
        store.create(new("Gamma")).await.unwrap();
        assert_eq!(store.list().await.len(), 2);
    }

    #[tokio::test]
    async fn a_project_is_found_by_its_name_as_said() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProjectStore::new(dir.path());
        let p = store.create(new("Clone Studio")).await.unwrap();
        assert_eq!(store.find_named("clone studio").await.unwrap().id, p.id);
        assert_eq!(store.find_named("Clone Stüdio.").await.unwrap().id, p.id);
        assert_eq!(store.find_named("Clone Stidio").await.unwrap().id, p.id);
        assert!(store.find_named("Clone").await.is_none());
        assert!(store.find_named("Alice").await.is_none());
    }

    #[test]
    fn goals_and_names_are_read_from_what_was_said() {
        let en = Lang::English;
        let fr = Lang::French;
        assert_eq!(
            goal_said(
                en,
                "Nova, start a new project, I want you to optimise your code."
            )
            .as_deref(),
            Some("optimise your code")
        );
        assert_eq!(
            goal_said(
                fr,
                "Nova, démarre un nouveau projet, je veux que tu optimises ton code"
            )
            .as_deref(),
            Some("optimises ton code")
        );
        assert_eq!(goal_said(fr, "nouveau projet").as_deref(), None);
        assert_eq!(goal_said(en, "optimise your code"), None);
        assert_eq!(
            name_said(fr, "Nova, je souhaite travailler sur Clone Studio.").as_deref(),
            Some("Clone Studio")
        );
        assert_eq!(
            name_said(en, "I want to work on Clone Studio please").as_deref(),
            Some("Clone Studio")
        );
        assert_eq!(
            name_said(Lang::from_code("de"), "Ich möchte an Clone Studio arbeiten").as_deref(),
            Some("Clone Studio")
        );
        assert_eq!(
            name_said(Lang::from_code("ja"), "Clone Studioの作業をしたい").as_deref(),
            Some("Clone Studio")
        );
        // A goal is not a name.
        assert_eq!(
            name_said(en, "start a new project, I want to work on the UI"),
            None
        );
        assert_eq!(name_said(en, "what is the weather"), None);
        assert!(is_app(fr, "Clone Studio"));
        assert!(is_app(en, "clonestudio"));
        assert!(!is_app(en, "Garden planner"));
    }

    #[test]
    fn every_language_reads_its_own_start_words() {
        // The first form of each language's request, followed by a goal.
        for lang in Lang::all() {
            let lex = cs_lang::lexicon(lang);
            let form = lex.forms(cs_lang::lex::projects::NEW_PROJECT)[0].clone();
            let said = format!("{form}, Clone Studio");
            assert_eq!(
                goal_said(lang, &said).as_deref(),
                Some("Clone Studio"),
                "{lang:?} {said}"
            );
        }
    }

    #[test]
    fn titles_are_short_and_start_with_a_capital() {
        let en = Lang::English;
        assert_eq!(
            title_for(en, None, Some("optimise your code")),
            "Optimise your code"
        );
        assert_eq!(
            title_for(en, Some("clone studio"), Some("x")),
            "Clone studio"
        );
        let long = "make every screen of the application load faster on older computers please";
        let t = title_for(en, None, Some(long));
        assert!(t.chars().count() <= 49 && t.ends_with('…'), "{t}");
        assert_eq!(title_for(en, None, None), "Project");
    }

    #[tokio::test]
    async fn providers_and_resume_args_persist_and_stay_backward_compatible() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProjectStore::new(dir.path());
        // Write a legacy project file without the `providers` field.
        let legacy_dir = dir.path().join("projects");
        std::fs::create_dir_all(&legacy_dir).unwrap();
        std::fs::write(
            legacy_dir.join("plegacy1.json"),
            serde_json::json!({
                "id": "plegacy1",
                "title": "Legacy",
                "provider": "claude-cli",
                "model": "sonnet",
                "createdAt": 100,
                "lastUsedAt": 100,
                "session": "aaaa1111-2222-3333-4444-555566667777"
            })
            .to_string(),
        )
        .unwrap();
        let loaded = store.get("plegacy1").await.unwrap();
        assert!(loaded.providers.is_empty());
        assert_eq!(
            loaded.session_for("claude-cli"),
            Some("aaaa1111-2222-3333-4444-555566667777")
        );
        assert_eq!(
            loaded.active_resume(),
            Some((
                "claude",
                vec![
                    "--resume".into(),
                    "aaaa1111-2222-3333-4444-555566667777".into(),
                ]
            ))
        );

        // Recording a second provider keeps both providers' resume parameters.
        let p = store
            .create(NewProject {
                title: "Real-estate".into(),
                goal: Some("find me real-estate listings".into()),
                provider: "claude-cli".into(),
                model: Some("sonnet".into()),
                folder: None,
                watch: None,
            })
            .await
            .unwrap();
        assert_eq!(p.providers.len(), 1);
        assert_eq!(p.providers[0].program.as_deref(), Some("claude"));
        assert_eq!(p.providers[0].resume_args, vec!["--continue"]);

        let p = store
            .record_session(
                &p.id,
                "claude-cli",
                Some("sonnet"),
                "11112222-3333-4444-5555-666677778888",
            )
            .await
            .unwrap();
        assert_eq!(
            p.active_resume(),
            Some((
                "claude",
                vec![
                    "--resume".into(),
                    "11112222-3333-4444-5555-666677778888".into(),
                ]
            ))
        );

        // Switch to Antigravity CLI and record its conversation id.
        let p = store
            .set_brain(&p.id, "agy-cli", Some("gemini-4-neon"))
            .await
            .unwrap();
        assert_eq!(p.session, None);
        assert_eq!(p.active_resume(), Some(("agy", vec!["--continue".into()])));
        let p = store
            .record_session(
                &p.id,
                "agy-cli",
                Some("gemini-4-neon"),
                "abcd1234-5678-90ef-1234-567890abcdef",
            )
            .await
            .unwrap();
        assert_eq!(
            p.active_resume(),
            Some((
                "agy",
                vec![
                    "--conversation".into(),
                    "abcd1234-5678-90ef-1234-567890abcdef".into(),
                ]
            ))
        );
        assert_eq!(p.providers.len(), 2);

        // Switching back to Claude restores its saved session id.
        let p = store
            .set_brain(&p.id, "claude-cli", Some("sonnet"))
            .await
            .unwrap();
        assert_eq!(
            p.session.as_deref(),
            Some("11112222-3333-4444-5555-666677778888")
        );
        assert_eq!(
            p.session_for("agy-cli"),
            Some("abcd1234-5678-90ef-1234-567890abcdef")
        );
    }

    #[test]
    fn resume_args_cover_each_cli_and_hosted_provider() {
        assert_eq!(
            resume_args_for("claude-cli", Some("s1")),
            vec!["--resume", "s1"]
        );
        assert_eq!(resume_args_for("claude-cli", None), vec!["--continue"]);
        assert_eq!(
            resume_args_for("codex-cli", Some("t1")),
            vec!["exec", "resume", "t1"]
        );
        assert_eq!(
            resume_args_for("codex-cli", None),
            vec!["exec", "resume", "--last"]
        );
        assert_eq!(
            resume_args_for("agy-cli", Some("c1")),
            vec!["--conversation", "c1"]
        );
        assert_eq!(resume_args_for("agy-cli", None), vec!["--continue"]);
        assert!(resume_args_for("anthropic", Some("x")).is_empty());
        assert_eq!(program_for_provider("anthropic"), None);
    }

    #[tokio::test]
    async fn real_estate_start_and_resume_phrases_parse_and_match() {
        let en = Lang::English;
        let fr = Lang::French;
        assert_eq!(
            goal_said(
                en,
                "Start a project: find me real-estate listings matching these criteria"
            )
            .as_deref(),
            Some("find me real-estate listings matching these criteria")
        );
        assert_eq!(
            goal_said(
                fr,
                "Démarre un projet : trouve-moi des annonces immobilières correspondant à ces critères"
            )
            .as_deref(),
            Some("trouve-moi des annonces immobilières correspondant à ces critères")
        );
        assert_eq!(
            name_said(en, "resume the real-estate project").as_deref(),
            Some("real-estate")
        );
        assert_eq!(
            name_said(fr, "reprends le projet immobilier").as_deref(),
            Some("immobilier")
        );
        assert!(!goal_mentions_app(
            en,
            "find me real-estate listings matching these criteria"
        ));
        assert!(goal_mentions_app(fr, "optimise ton code"));

        let dir = tempfile::tempdir().unwrap();
        let store = ProjectStore::new(dir.path());
        let p = store.create(new("Real-estate listings")).await.unwrap();
        assert_eq!(store.find_named("real-estate").await.unwrap().id, p.id);
    }

    #[tokio::test]
    async fn watch_metadata_persists_without_discussion_name_and_stays_backward_compatible() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProjectStore::new(dir.path());
        let p = store
            .create(NewProject {
                title: "WhatsApp".into(),
                goal: Some("Reply politely while in a meeting".into()),
                provider: "claude-cli".into(),
                model: Some("sonnet".into()),
                folder: None,
                watch: Some(ProjectWatch {
                    site: "web.whatsapp.com".into(),
                    voice_id: None,
                    prefer_auto: false,
                }),
            })
            .await
            .unwrap();
        assert_eq!(
            p.watch,
            Some(ProjectWatch {
                site: "web.whatsapp.com".into(),
                voice_id: None,
                prefer_auto: false,
            })
        );
        let updated = store
            .set_watch(
                &p.id,
                ProjectWatch {
                    site: "web.whatsapp.com".into(),
                    voice_id: Some("v-bob".into()),
                    prefer_auto: true,
                },
                Some("Updated meeting instructions".into()),
            )
            .await
            .unwrap();
        let reloaded = store.get(&p.id).await.unwrap();
        assert_eq!(reloaded.watch, updated.watch);
        assert_eq!(
            reloaded.goal.as_deref(),
            Some("Updated meeting instructions")
        );
    }
}
