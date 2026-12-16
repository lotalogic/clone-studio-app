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

//! A catalogue entry proposed by the assistant ("Model catalogue" in
//! AGENTS.md, *Who creates entries*): the model fills a **declarative**
//! [`Proposal`] (what the model is, which shipped adapter runs it, which
//! files of which Hugging Face repositories), and this module turns it into
//! a user entry (`catalogue.rs`) without trusting a number the model gave:
//!
//! - the engine kind must be `python-host` and the adapter a shipped
//!   `python-host` entry: configuration only. Anything that looks like code
//!   (a script, a Python project, requirements, an executable or a pickled
//!   checkpoint) is refused: this version cannot run another architecture;
//! - each repository is read from the Hub by a [`RepoResolver`]: the
//!   revision asked (a branch, a tag or a commit) is pinned to its
//!   40-character commit, every file's size and SHA-256 come from the
//!   Hub's listing (a small file without LFS is hashed), and the weights'
//!   licence is the one its model card declares. Sizes and hashes in the
//!   proposal are ignored; a licence the model claims is only compared;
//! - the result is serialised as `entry.toml` and validated exactly like a
//!   user entry ([`crate::catalogue::parse_user_entry`]).
//!
//! Nothing is written here until [`save`], which the app calls only after
//! the user accepted the entry on a trusted card; nothing is downloaded
//! but the repositories' listings (and files of 2 MB at most without a
//! published SHA-256) before the user installs it.
//!
//! Gated repositories are refused for now: their terms would have to be
//! read verbatim and their files' hashes need the user's token.

use crate::catalogue;
use crate::tts_models::{
    self, Capabilities, EngineKind, License, Manifest, Preset, ResidencyClass, Variant,
};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

/// Most files one proposal may list.
pub const MAX_FILES: usize = 200;
/// Most repositories one proposal may read.
pub const MAX_REPOS: usize = 4;
/// A file without a published SHA-256 is hashed by the engine up to this
/// size (configs, tokenizers); a larger one is refused.
pub const MAX_HASHED_BYTES: u64 = 2 * 1024 * 1024;

/// File types an adapter may be given: weights and data a loader reads
/// without running code. Pickled checkpoints (`.bin`, `.pt`, `.pth`,
/// `.ckpt`, `.pkl`) can run code when loaded, so they are not here.
const DATA_EXTENSIONS: &[&str] = &[
    "safetensors",
    "json",
    "txt",
    "model",
    "tiktoken",
    "yaml",
    "yml",
    "onnx",
    "gguf",
    "npy",
    "wav",
];

/// Keys of a proposal that would bring code, anywhere in it: refused as an
/// architecture this version cannot run (never ignored).
pub const CODE_KEYS: &[&str] = &[
    "adapter_code",
    "adapter_py",
    "code_files",
    "command",
    "commands",
    "dependencies",
    "executable",
    "install",
    "lock",
    "pip",
    "pyproject",
    "python",
    "requirements",
    "script",
    "scripts",
    "uv_lock",
    "url",
    "urls",
];

/// Licences (SPDX ids, lower case, as model cards write them) that allow
/// commercial use. Anything else is shown as not allowing it.
const COMMERCIAL: &[&str] = &[
    "apache-2.0",
    "mit",
    "bsd-2-clause",
    "bsd-3-clause",
    "isc",
    "mpl-2.0",
    "cc0-1.0",
    "cc-by-3.0",
    "cc-by-4.0",
    "cc-by-sa-4.0",
    "unlicense",
];

// ---------------------------------------------------------------- input

/// What the assistant proposes. Declarative only.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    /// The new entry's id: lower-case letters, digits, '-' and '.'.
    pub id: String,
    pub name: String,
    /// One sentence: what it is.
    pub description: String,
    /// Upstream pages (https); the repositories' pages are added.
    #[serde(default)]
    pub upstream: Vec<String>,
    /// The engine kind: `python-host` is the only one an entry may use.
    pub engine: String,
    /// The shipped `python-host` entry whose adapter runs it.
    pub adapter: String,
    /// Licences as the model claims them: compared with what the model
    /// card says, never used instead.
    #[serde(default)]
    pub licence: ClaimedLicence,
    /// ISO 639-1 codes of the languages it speaks.
    pub languages: Vec<String>,
    /// It clones (only if its adapter does).
    #[serde(default)]
    pub clones: bool,
    /// Ready-made voices (needed when it does not clone).
    #[serde(default)]
    pub presets: Vec<ProposedPreset>,
    pub files: Vec<ProposedFile>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ClaimedLicence {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub code_url: Option<String>,
    #[serde(default)]
    pub weights: Option<String>,
    #[serde(default)]
    pub weights_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProposedPreset {
    pub id: String,
    pub name: String,
    pub language: String,
    #[serde(default)]
    pub gender: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProposedFile {
    /// `owner/name` on Hugging Face.
    pub repo: String,
    /// A branch, tag or commit (default `main`): pinned to its commit.
    #[serde(default)]
    pub revision: Option<String>,
    /// The file's path in the repository.
    pub repo_path: String,
    /// Where it goes under the model's folder (default: `repo_path`).
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub variant: Option<Variant>,
    /// Ignored: the Hub's size is used.
    #[serde(default, skip_serializing)]
    pub size: Option<serde_json::Value>,
    /// Ignored: the Hub's SHA-256 is used.
    #[serde(default, skip_serializing)]
    pub sha256: Option<serde_json::Value>,
}

/// Why a proposal is refused. Technical; the tool turns it into the
/// model's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProposalError {
    /// An engine kind an entry may not use, or that does not exist.
    UnknownEngine(String),
    /// Not a shipped `python-host` entry.
    UnknownAdapter(String),
    /// A key that would bring code.
    Code(String),
    /// A file type that is not plain data (code, pickled weights).
    FileType(String),
    BadId(String),
    /// Already in the catalogue.
    IdTaken(String),
    /// A repository, path, revision or language that is not well formed.
    BadSource(String),
    /// No such file at that revision.
    NotFound {
        repo: String,
        path: String,
    },
    /// A large file whose SHA-256 the Hub does not publish.
    NoHash {
        repo: String,
        path: String,
    },
    Gated(String),
    NoLicence(String),
    /// The Hub could not be read.
    Network(String),
    /// The built entry failed the user entry's validation.
    Invalid(String),
}

impl std::fmt::Display for ProposalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownEngine(e) => write!(f, "engine kind {e:?} cannot be used"),
            Self::UnknownAdapter(a) => write!(f, "{a:?} is not a shipped python-host adapter"),
            Self::Code(k) => write!(f, "{k:?} would bring code"),
            Self::FileType(p) => write!(f, "{p}: not a data file"),
            Self::BadId(i) => write!(f, "bad id {i:?}"),
            Self::IdTaken(i) => write!(f, "{i} is already in the catalogue"),
            Self::BadSource(s) => write!(f, "bad source: {s}"),
            Self::NotFound { repo, path } => write!(f, "{repo}: no {path}"),
            Self::NoHash { repo, path } => write!(f, "{repo}: {path} has no published SHA-256"),
            Self::Gated(r) => write!(f, "{r} is gated"),
            Self::NoLicence(r) => write!(f, "{r}: the model card declares no licence"),
            Self::Network(e) => write!(f, "the Hub could not be read: {e}"),
            Self::Invalid(e) => write!(f, "invalid entry: {e}"),
        }
    }
}

/// The first key of `raw` (at any depth) that would bring code.
pub fn code_key(raw: &serde_json::Value) -> Option<String> {
    match raw {
        serde_json::Value::Object(map) => map.iter().find_map(|(k, v)| {
            if CODE_KEYS.contains(&k.to_ascii_lowercase().as_str()) {
                Some(k.clone())
            } else {
                code_key(v)
            }
        }),
        serde_json::Value::Array(items) => items.iter().find_map(code_key),
        _ => None,
    }
}

// ---------------------------------------------------------------- the Hub

/// One repository at a revision, as the Hub lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoFacts {
    /// The 40-character commit the revision points to.
    pub commit: String,
    /// The licence the model card declares (`cardData.license`).
    pub licence: Option<String>,
    pub gated: bool,
    pub files: Vec<RemoteFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    pub path: String,
    pub size: u64,
    /// Published for LFS files only.
    pub sha256: Option<String>,
}

/// Reads repositories (the Hub, or a fake in tests).
#[async_trait]
pub trait RepoResolver: Send + Sync {
    async fn repo(&self, repo: &str, revision: &str) -> Result<RepoFacts, ProposalError>;
    /// The SHA-256 of a small file at `commit` (downloaded and hashed).
    async fn small_file_sha256(
        &self,
        repo: &str,
        commit: &str,
        path: &str,
    ) -> Result<String, ProposalError>;
}

/// The real resolver: public Hugging Face metadata, no token.
pub struct HubResolver {
    pub endpoint: String,
}

impl Default for HubResolver {
    fn default() -> Self {
        Self {
            endpoint: crate::models::HF_ENDPOINT.into(),
        }
    }
}

#[derive(Deserialize)]
struct HubRepo {
    sha: String,
    #[serde(default)]
    gated: serde_json::Value,
    #[serde(default, rename = "cardData")]
    card: Option<HubCard>,
    #[serde(default)]
    siblings: Vec<HubFile>,
}

#[derive(Deserialize)]
struct HubCard {
    #[serde(default)]
    license: serde_json::Value,
    #[serde(default)]
    license_name: Option<String>,
}

#[derive(Deserialize)]
struct HubFile {
    rfilename: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    lfs: Option<HubLfs>,
}

#[derive(Deserialize)]
struct HubLfs {
    sha256: String,
    size: u64,
}

/// What a model card's `license` says: one id, or the first of a list;
/// "other" is replaced by `license_name` when there is one.
fn card_licence(card: Option<&HubCard>) -> Option<String> {
    let card = card?;
    let id = match &card.license {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Array(v) => v.iter().find_map(|x| x.as_str().map(String::from)),
        _ => None,
    }?;
    let id = id.trim().to_ascii_lowercase();
    let id = if id == "other" {
        card.license_name.clone()?.trim().to_ascii_lowercase()
    } else {
        id
    };
    let ok = !id.is_empty()
        && id != "unknown"
        && id.len() <= 80
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.+".contains(&b));
    ok.then_some(id)
}

impl HubResolver {
    fn client(&self) -> Result<reqwest::Client, ProposalError> {
        reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(25))
            .build()
            .map_err(|e| ProposalError::Network(e.to_string()))
    }

    async fn body(
        &self,
        url: &str,
        limit: usize,
        repo: &str,
    ) -> Result<Option<Vec<u8>>, ProposalError> {
        let net = |e: reqwest::Error| ProposalError::Network(e.to_string());
        let response = self.client()?.get(url).send().await.map_err(net)?;
        let status = response.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(ProposalError::Gated(repo.into()));
        }
        let mut response = response.error_for_status().map_err(net)?;
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(net)? {
            if body.len() + chunk.len() > limit {
                return Err(ProposalError::Network(format!(
                    "{url}: larger than {limit} bytes"
                )));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(Some(body))
    }
}

#[async_trait]
impl RepoResolver for HubResolver {
    async fn repo(&self, repo: &str, revision: &str) -> Result<RepoFacts, ProposalError> {
        let url = format!(
            "{}/api/models/{repo}/revision/{revision}?blobs=true",
            self.endpoint
        );
        let Some(body) = self.body(&url, 16 * 1024 * 1024, repo).await? else {
            return Err(ProposalError::NotFound {
                repo: repo.into(),
                path: format!("@{revision}"),
            });
        };
        let meta: HubRepo = serde_json::from_slice(&body)
            .map_err(|e| ProposalError::Network(format!("{repo}: {e}")))?;
        Ok(RepoFacts {
            gated: !matches!(meta.gated, serde_json::Value::Bool(false)) && !meta.gated.is_null(),
            licence: card_licence(meta.card.as_ref()),
            commit: meta.sha,
            files: meta
                .siblings
                .into_iter()
                .map(|f| RemoteFile {
                    size: f.lfs.as_ref().map(|l| l.size).or(f.size).unwrap_or(0),
                    sha256: f.lfs.map(|l| l.sha256.to_ascii_lowercase()),
                    path: f.rfilename,
                })
                .collect(),
        })
    }

    async fn small_file_sha256(
        &self,
        repo: &str,
        commit: &str,
        path: &str,
    ) -> Result<String, ProposalError> {
        let url = format!("{}/{repo}/resolve/{commit}/{path}", self.endpoint);
        let body = self
            .body(&url, MAX_HASHED_BYTES as usize, repo)
            .await?
            .ok_or_else(|| ProposalError::NotFound {
                repo: repo.into(),
                path: path.into(),
            })?;
        Ok(format!("{:x}", Sha256::digest(&body)))
    }
}

// ---------------------------------------------------------------- output

/// One repository the entry reads, as the engine found it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceFacts {
    pub repo: String,
    /// The pinned commit.
    pub commit: String,
    /// The model card at that commit.
    pub page: String,
    /// The licence its card declares.
    pub licence: String,
}

/// A resolved proposal, waiting for the user: what the card shows, and the
/// entry's text, saved only once the user accepts it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposedEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    /// The shipped entry whose adapter runs it, and its name.
    pub adapter: String,
    pub adapter_name: String,
    pub sources: Vec<SourceFacts>,
    /// The code that runs: the adapter's (its licence).
    pub code_licence: String,
    /// The weights' licence(s), from the model cards.
    pub weights_licence: String,
    /// The weights' licence the assistant claimed, when it differs.
    pub claimed_licence: Option<String>,
    pub commercial_use: bool,
    /// Every file, in bytes (resolved by the engine).
    pub download_bytes: u64,
    /// The adapter's environment, shared (0 when it is installed: the app
    /// knows that, not this module).
    pub environment_bytes: u64,
    pub languages: Vec<String>,
    pub clones: bool,
    pub preset_count: usize,
    pub file_count: usize,
    /// `entry.toml`.
    #[serde(skip)]
    pub text: String,
}

#[derive(Serialize)]
struct EntryToml {
    id: String,
    adapter: String,
    name: String,
    description: String,
    upstream: Vec<String>,
    engine_tag: String,
    profile_file: String,
    sample_rate: u32,
    residency: ResidencyClass,
    notes: Vec<String>,
    license: License,
    capabilities: Capabilities,
    memory: MemoryToml,
    presets: Vec<Preset>,
    files: Vec<FileToml>,
}

#[derive(Serialize)]
struct MemoryToml {
    source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

#[derive(Serialize)]
struct FileToml {
    path: String,
    repo: String,
    revision: String,
    repo_path: String,
    size: u64,
    sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    variant: Option<Variant>,
}

fn id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 40
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')
        && !id.starts_with(['-', '.'])
}

fn repo_ok(repo: &str) -> bool {
    let part = |s: &str| {
        !s.is_empty()
            && s.len() <= 96
            && !s.starts_with('.')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    let mut it = repo.split('/');
    matches!((it.next(), it.next(), it.next()), (Some(a), Some(b), None) if part(a) && part(b))
}

fn revision_ok(rev: &str) -> bool {
    !rev.is_empty()
        && rev.len() <= 100
        && !rev.starts_with(['.', '/'])
        && !rev.contains("..")
        && rev
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))
}

fn language_ok(l: &str) -> bool {
    (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase())
}

/// One line of plain text: no control characters, at most `max` chars.
fn line(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

fn data_file(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| DATA_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

/// Resolves `p` against the Hub (through `resolver`) into an entry the
/// user can accept. Reads nothing but the listings (and small files
/// without a published hash); writes nothing.
pub async fn resolve(
    p: &Proposal,
    resolver: &dyn RepoResolver,
) -> Result<ProposedEntry, ProposalError> {
    if p.engine != EngineKind::PythonHost.as_str() {
        return Err(ProposalError::UnknownEngine(line(&p.engine, 60)));
    }
    let base = tts_models::manifest(&p.adapter)
        .filter(|b| b.adapter.is_none() && b.shipped().is_some())
        .ok_or_else(|| ProposalError::UnknownAdapter(line(&p.adapter, 60)))?;
    if !id_ok(&p.id) {
        return Err(ProposalError::BadId(line(&p.id, 60)));
    }
    let shipped_id = tts_models::BUILT_IN.iter().any(|(d, _)| *d == p.id)
        || tts_models::SHIPPED.iter().any(|s| s.dir == p.id);
    if shipped_id || tts_models::entry(&p.id).is_some() {
        return Err(ProposalError::IdTaken(p.id.clone()));
    }
    let name = line(&p.name, 80);
    let description = line(&p.description, 400);
    if p.files.is_empty() || p.files.len() > MAX_FILES {
        return Err(ProposalError::BadSource(format!("1 to {MAX_FILES} files")));
    }
    if p.languages.is_empty()
        || p.languages.len() > 40
        || !p.languages.iter().all(|l| language_ok(l))
    {
        return Err(ProposalError::BadSource("languages".into()));
    }
    let clones = p.clones && base.capabilities.clones;

    // Each file: a data file of a well-formed repository and path.
    let mut wanted: Vec<(String, String)> = Vec::new();
    for f in &p.files {
        let dest = f.path.clone().unwrap_or_else(|| f.repo_path.clone());
        if !repo_ok(&f.repo)
            || f.repo_path.len() > 300
            || dest.len() > 300
            || !crate::models::safe_relative(&f.repo_path)
            || !crate::models::safe_relative(&dest)
        {
            return Err(ProposalError::BadSource(line(
                &format!("{}:{}", f.repo, f.repo_path),
                200,
            )));
        }
        if !data_file(&f.repo_path) || !data_file(&dest) {
            return Err(ProposalError::FileType(line(&f.repo_path, 200)));
        }
        if let Some(l) = &f.language
            && !p.languages.contains(l)
        {
            return Err(ProposalError::BadSource(format!("{dest}: language {l:?}")));
        }
        let rev = f.revision.clone().unwrap_or_else(|| "main".into());
        if !revision_ok(&rev) {
            return Err(ProposalError::BadSource(line(&rev, 100)));
        }
        if !wanted.contains(&(f.repo.clone(), rev.clone())) {
            wanted.push((f.repo.clone(), rev));
        }
    }
    if wanted.len() > MAX_REPOS {
        return Err(ProposalError::BadSource(format!(
            "at most {MAX_REPOS} repositories"
        )));
    }

    // The Hub's facts, per repository.
    let mut facts: Vec<((String, String), RepoFacts)> = Vec::new();
    for (repo, rev) in &wanted {
        let r = resolver.repo(repo, rev).await?;
        if r.gated {
            return Err(ProposalError::Gated(repo.clone()));
        }
        if r.commit.len() != 40 || !r.commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ProposalError::Network(format!("{repo}: no commit")));
        }
        if r.licence.is_none() {
            return Err(ProposalError::NoLicence(repo.clone()));
        }
        facts.push(((repo.clone(), rev.clone()), r));
    }
    let facts_of = |repo: &str, rev: &str| {
        facts
            .iter()
            .find(|((r, v), _)| r == repo && v == rev)
            .map(|(_, f)| f)
    };

    let mut files = Vec::new();
    for f in &p.files {
        let rev = f.revision.clone().unwrap_or_else(|| "main".into());
        let Some(r) = facts_of(&f.repo, &rev) else {
            return Err(ProposalError::Network(f.repo.clone()));
        };
        let remote = r
            .files
            .iter()
            .find(|x| x.path == f.repo_path)
            .ok_or_else(|| ProposalError::NotFound {
                repo: f.repo.clone(),
                path: f.repo_path.clone(),
            })?;
        if remote.size == 0 {
            return Err(ProposalError::NotFound {
                repo: f.repo.clone(),
                path: f.repo_path.clone(),
            });
        }
        let sha256 = match &remote.sha256 {
            Some(s) if s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()) => s.clone(),
            _ if remote.size <= MAX_HASHED_BYTES => {
                resolver
                    .small_file_sha256(&f.repo, &r.commit, &f.repo_path)
                    .await?
            }
            _ => {
                return Err(ProposalError::NoHash {
                    repo: f.repo.clone(),
                    path: f.repo_path.clone(),
                });
            }
        };
        files.push(FileToml {
            path: f.path.clone().unwrap_or_else(|| f.repo_path.clone()),
            repo: f.repo.clone(),
            revision: r.commit.clone(),
            repo_path: f.repo_path.clone(),
            size: remote.size,
            sha256,
            language: f.language.clone(),
            variant: f.variant.filter(|_| clones),
        });
    }

    let sources: Vec<SourceFacts> = facts
        .iter()
        .map(|((repo, _), r)| SourceFacts {
            repo: repo.clone(),
            commit: r.commit.clone(),
            page: format!("https://huggingface.co/{repo}/blob/{}/README.md", r.commit),
            licence: r.licence.clone().unwrap_or_default(),
        })
        .collect();
    let mut licences: Vec<String> = sources.iter().map(|s| s.licence.clone()).collect();
    licences.dedup();
    let weights_licence = licences.join(" + ");
    let commercial_use = licences.iter().all(|l| COMMERCIAL.contains(&l.as_str()));
    let claimed = p
        .licence
        .weights
        .as_deref()
        .map(|w| line(w, 80).to_ascii_lowercase())
        .filter(|w| !w.is_empty() && !licences.contains(w));

    let mut upstream: Vec<String> = sources
        .iter()
        .map(|s| format!("https://huggingface.co/{}", s.repo))
        .collect();
    for u in &p.upstream {
        let u = line(u, 300);
        if u.starts_with("https://") && !u.contains(char::is_whitespace) && !upstream.contains(&u) {
            upstream.push(u);
        }
    }
    upstream.truncate(8);

    let caps = &base.capabilities;
    let memory = match base.memory.source.as_str() {
        "measured" | "estimated" => MemoryToml {
            source: "estimated".into(),
            min_bytes: None,
            max_bytes: base.memory.max_bytes,
            note: Some(format!(
                "Not measured for this entry: the figure of its adapter's model ({}).",
                base.name
            )),
        },
        _ => MemoryToml {
            source: "unknown".into(),
            min_bytes: None,
            max_bytes: None,
            note: None,
        },
    };
    let entry = EntryToml {
        id: p.id.clone(),
        adapter: base.id.clone(),
        name: name.clone(),
        description: description.clone(),
        upstream,
        engine_tag: format!("{}-{}", p.id, &sources[0].commit[..8]),
        profile_file: base.profile_file.clone(),
        sample_rate: base.sample_rate,
        residency: base.residency,
        notes: vec![
            "Proposed by the assistant and accepted by the user; not verified by Clone Studio. Sizes, SHA-256 and revisions were read from the Hub by the engine, the weights' licence from the model card.".into(),
        ],
        license: License {
            code: base.license.code.clone(),
            code_url: base.license.code_url.clone(),
            weights: weights_licence.clone(),
            weights_url: sources[0].page.clone(),
            commercial_use,
            notice: None,
        },
        capabilities: Capabilities {
            clones,
            needs_transcript: clones && caps.needs_transcript,
            reference_secs: caps.reference_secs.filter(|_| clones),
            languages: p.languages.clone(),
            streaming: caps.streaming,
            speed: caps.speed,
            style_controls: Vec::new(),
            watermark: caps.watermark,
            all_languages: false,
            optimised_for: Vec::new(),
            continues_from_reference: caps.continues_from_reference.filter(|_| clones),
        },
        memory,
        presets: p
            .presets
            .iter()
            .map(|x| Preset {
                id: line(&x.id, 64),
                name: line(&x.name, 60),
                language: line(&x.language, 3),
                gender: x
                    .gender
                    .as_deref()
                    .filter(|g| ["female", "male"].contains(g))
                    .map(String::from),
                note: None,
                licence: None,
                credit: None,
                source: None,
                language_default: false,
                // A proposed entry names voices embedded in its model only:
                // the recordings shipped with the app are not its to use.
                reference: None,
                voice: None,
                profile: None,
            })
            .collect(),
        files,
    };
    let text = toml::to_string(&entry).map_err(|e| ProposalError::Invalid(e.to_string()))?;
    let m =
        catalogue::parse_user_entry(&text, &p.id).map_err(|(r, _)| ProposalError::Invalid(r))?;
    Ok(ProposedEntry {
        id: m.id.clone(),
        name,
        description,
        adapter: base.id.clone(),
        adapter_name: base.name.clone(),
        sources,
        code_licence: base.license.code.clone(),
        weights_licence,
        claimed_licence: claimed,
        commercial_use,
        download_bytes: m.download_bytes(),
        environment_bytes: m.environment_bytes(),
        languages: m.capabilities.languages.clone(),
        clones,
        preset_count: m.presets.len(),
        file_count: m.files.len(),
        text,
    })
}

/// Writes an accepted entry to `<root>/catalogue/<id>/entry.toml`, after
/// validating its text again as a user entry. Refused when the folder
/// exists. Blocking.
pub fn save(root: &Path, e: &ProposedEntry) -> Result<Manifest, String> {
    let m = catalogue::parse_user_entry(&e.text, &e.id).map_err(|(r, _)| r)?;
    if tts_models::entry(&m.id).is_some() {
        return Err(format!("{} is already in the catalogue", m.id));
    }
    let base = catalogue::dir(root);
    let folder = base.join(&m.id);
    if std::fs::symlink_metadata(&folder).is_ok() {
        return Err(format!("{} already exists", folder.display()));
    }
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    // Written beside the folders (a stray file is not an entry), then
    // moved in: the folder never holds a partial entry.
    let tmp = base.join(format!(".{}.entry.tmp", m.id));
    std::fs::write(&tmp, e.text.as_bytes()).map_err(|e| e.to_string())?;
    std::fs::create_dir(&folder).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, folder.join(catalogue::ENTRY_FILE)).map_err(|e| e.to_string())?;
    Ok(m)
}

/// A resolver over fixed listings: for tests (here and in other crates).
#[derive(Default)]
pub struct FakeResolver {
    pub repos: std::sync::Mutex<Vec<(String, RepoFacts)>>,
    /// (repo, path) → content, for files hashed by the engine.
    pub small: std::sync::Mutex<Vec<(String, String, Vec<u8>)>>,
    pub asked: std::sync::Mutex<Vec<String>>,
}

#[async_trait]
impl RepoResolver for FakeResolver {
    async fn repo(&self, repo: &str, revision: &str) -> Result<RepoFacts, ProposalError> {
        self.asked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(format!("{repo}@{revision}"));
        self.repos
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(r, _)| r == repo)
            .map(|(_, f)| f.clone())
            .ok_or_else(|| ProposalError::NotFound {
                repo: repo.into(),
                path: format!("@{revision}"),
            })
    }

    async fn small_file_sha256(
        &self,
        repo: &str,
        _commit: &str,
        path: &str,
    ) -> Result<String, ProposalError> {
        self.small
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(r, p, _)| r == repo && p == path)
            .map(|(_, _, b)| format!("{:x}", Sha256::digest(b)))
            .ok_or_else(|| ProposalError::NotFound {
                repo: repo.into(),
                path: path.into(),
            })
    }
}

impl FakeResolver {
    /// A public repository with a licence and these (path, size, sha256).
    pub fn with_repo(self, repo: &str, licence: &str, files: &[(&str, u64, Option<&str>)]) -> Self {
        self.repos.lock().unwrap_or_else(|e| e.into_inner()).push((
            repo.into(),
            RepoFacts {
                commit: format!("{:0>40}", format!("{:x}", repo.len() * 4099)),
                licence: Some(licence.into()),
                gated: false,
                files: files
                    .iter()
                    .map(|(p, s, h)| RemoteFile {
                        path: (*p).into(),
                        size: *s,
                        sha256: h.map(String::from),
                    })
                    .collect(),
            },
        ));
        self
    }
}

#[cfg(test)]
mod tests;
