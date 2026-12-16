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

//! `propose_model_entry`: a catalogue entry for a model the app does not
//! know ("Model catalogue" in AGENTS.md, *Who creates entries*). Like
//! installs, the assistant can only *ask*: [`ModelEntryHost::file`] queues
//! the resolved entry, which the user accepts or refuses on a trusted card;
//! only then is it saved and the normal install offered.
//!
//! What the model gives is a declaration ([`ProposeModelEntryArgs`]); the
//! engine resolves it against the Hub (`cs_engine::entry_proposal`), so a
//! size, hash or commit the model wrote is never used. Anything that would
//! bring code is refused as an architecture this version cannot run.
//!
//! Only the in-app assistant and the CLI brains' private MCP get it
//! (`Tools::with_model_entries`), only during a user turn
//! ([`ModelEntryHost::turn`]), and a few times: [`PER_TURN`] per request,
//! [`PER_HOUR`] per hour, counted before the Hub is read.

use crate::studio::{ApiError, ApiResult};
use async_trait::async_trait;
use cs_engine::entry_proposal::{ProposalError, ProposedEntry, RepoResolver};
use cs_lang::mt;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Mutex;

/// Proposals one user request may make.
pub const PER_TURN: u32 = 3;
/// Proposals in any hour.
pub const PER_HOUR: usize = 6;
const HOUR_MS: u64 = 60 * 60 * 1000;

/// What the model declares. Sizes, hashes and commits are not asked for
/// (and ignored when given): the engine reads them from the Hub.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProposeModelEntryArgs {
    /// The new entry's id: lower-case letters, digits, '-' and '.', at
    /// most 40 ("pocket-tts-fr-community").
    pub id: String,
    /// The model's product name.
    pub name: String,
    /// One English sentence: what it is.
    pub description: String,
    /// Its upstream pages (https), if any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upstream: Vec<String>,
    /// The engine kind: "python-host", the only one an entry may use.
    pub engine: String,
    /// The shipped python-host model whose adapter runs it (an id from
    /// describe_models, "pocket-tts").
    pub adapter: String,
    /// The licences as you understood them; the model card decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licence: Option<ClaimedLicenceArg>,
    /// ISO 639-1 codes of the languages it speaks.
    pub languages: Vec<String>,
    /// It clones voices (only if its adapter's model does).
    #[serde(default)]
    pub clones: bool,
    /// Its ready-made voices (required when it does not clone).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<PresetArg>,
    /// Its files, each from a Hugging Face repository.
    pub files: Vec<FileArg>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClaimedLicenceArg {
    /// The weights' licence (SPDX id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weights: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weights_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PresetArg {
    pub id: String,
    pub name: String,
    /// ISO 639-1.
    pub language: String,
    /// "female" or "male", when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gender: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileArg {
    /// The Hugging Face repository, "owner/name".
    pub repo: String,
    /// A branch, tag or commit (default "main"); pinned to its commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// The file's path in the repository.
    pub repo_path: String,
    /// Where the adapter expects it under the model's folder (default:
    /// repo_path).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Needed only for this language (ISO 639-1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// "cloning" or "presets", for a model whose cloning parts are separate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    /// Ignored: the Hub's size is used.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub size: Option<serde_json::Value>,
    /// Ignored: the Hub's SHA-256 is used.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub sha256: Option<serde_json::Value>,
}

impl ProposeModelEntryArgs {
    /// The engine's proposal (the same fields).
    pub fn proposal(&self) -> ApiResult<cs_engine::entry_proposal::Proposal> {
        serde_json::to_value(self)
            .and_then(serde_json::from_value)
            .map_err(|e| ApiError::invalid(mt!(tools::INVALID_ARGUMENTS, error = e)))
    }
}

/// The result: always pending.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ModelEntryOut {
    pub request_id: String,
    /// Always pending: the user accepts or refuses it in the app; nothing
    /// is saved or downloaded until then.
    pub state: String,
    pub model_id: String,
    pub name: String,
    /// The shipped adapter that runs it.
    pub adapter: String,
    /// Every file, as the Hub lists it.
    pub download_bytes: u64,
    /// From the model card(s).
    pub weights_licence: String,
    /// "owner/name@commit" of each repository read.
    pub sources: Vec<String>,
}

/// The rate of proposals, app-wide.
#[derive(Default)]
pub struct ProposalLimits {
    state: Mutex<LimitState>,
}

#[derive(Default)]
struct LimitState {
    turn: Option<String>,
    in_turn: u32,
    recent: VecDeque<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    PerTurn,
    PerHour,
}

impl ProposalLimits {
    /// Counts one proposal of `turn` at `now_ms`, or says which limit it
    /// would pass.
    pub fn admit(&self, turn: &str, now_ms: u64) -> Result<(), Limit> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.turn.as_deref() != Some(turn) {
            s.turn = Some(turn.to_string());
            s.in_turn = 0;
        }
        while s
            .recent
            .front()
            .is_some_and(|t| now_ms.saturating_sub(*t) >= HOUR_MS)
        {
            s.recent.pop_front();
        }
        if s.in_turn >= PER_TURN {
            return Err(Limit::PerTurn);
        }
        if s.recent.len() >= PER_HOUR {
            return Err(Limit::PerHour);
        }
        s.in_turn += 1;
        s.recent.push_back(now_ms);
        Ok(())
    }
}

#[async_trait]
pub trait ModelEntryHost: Send + Sync + 'static {
    /// The user's request being answered now; `None` outside one (no
    /// proposal then).
    fn turn(&self) -> Option<String>;
    fn limits(&self) -> &ProposalLimits;
    /// Reads the repositories (the Hub; a fake in tests).
    fn resolver(&self) -> &dyn RepoResolver;
    /// Queues the entry for the user; returns its id at once. Saves and
    /// downloads nothing. `busy` while another proposal waits.
    async fn file(&self, entry: ProposedEntry) -> ApiResult<String>;
}

/// The model's text for a refusal.
pub fn refusal(e: &ProposalError) -> ApiError {
    use ProposalError as E;
    match e {
        E::UnknownEngine(w) | E::UnknownAdapter(w) | E::Code(w) => ApiError::invalid(mt!(
            tools::propose_model_entry::UNSUPPORTED,
            what = format!("{w:?}")
        )),
        E::FileType(f) => ApiError::invalid(mt!(tools::propose_model_entry::FILE_TYPE, file = f)),
        E::BadId(i) => ApiError::invalid(mt!(
            tools::propose_model_entry::BAD_ID,
            id = format!("{i:?}")
        )),
        E::IdTaken(i) => ApiError::invalid(mt!(tools::propose_model_entry::ID_TAKEN, id = i)),
        E::BadSource(d) => {
            ApiError::invalid(mt!(tools::propose_model_entry::BAD_SOURCE, detail = d))
        }
        E::NotFound { repo, path } => ApiError::invalid(mt!(
            tools::propose_model_entry::NOT_FOUND,
            repo = repo,
            path = path
        )),
        E::NoHash { repo, path } => ApiError::invalid(mt!(
            tools::propose_model_entry::NO_HASH,
            repo = repo,
            path = path
        )),
        E::Gated(r) => ApiError::invalid(mt!(tools::propose_model_entry::GATED, repo = r)),
        E::NoLicence(r) => ApiError::invalid(mt!(tools::propose_model_entry::NO_LICENCE, repo = r)),
        E::Network(err) => {
            ApiError::unavailable(mt!(tools::propose_model_entry::NETWORK, error = err))
        }
        E::Invalid(r) => ApiError::invalid(mt!(tools::propose_model_entry::INVALID, reason = r)),
    }
}

/// A [`ModelEntryHost`] over a resolver that remembers what it filed: for
/// tests. In a turn named `turn` unless set to `None`.
pub struct RecordedEntries {
    pub resolver: Box<dyn RepoResolver>,
    pub turn: Mutex<Option<String>>,
    pub limits: ProposalLimits,
    pub filed: Mutex<Vec<ProposedEntry>>,
}

impl RecordedEntries {
    pub fn new(resolver: impl RepoResolver + 'static) -> Self {
        Self {
            resolver: Box::new(resolver),
            turn: Mutex::new(Some("turn-1".into())),
            limits: ProposalLimits::default(),
            filed: Mutex::default(),
        }
    }
}

#[async_trait]
impl ModelEntryHost for RecordedEntries {
    fn turn(&self) -> Option<String> {
        self.turn.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn limits(&self) -> &ProposalLimits {
        &self.limits
    }

    fn resolver(&self) -> &dyn RepoResolver {
        self.resolver.as_ref()
    }

    async fn file(&self, entry: ProposedEntry) -> ApiResult<String> {
        let mut v = self.filed.lock().unwrap_or_else(|e| e.into_inner());
        v.push(entry);
        Ok(format!("entry-{}", v.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_proposes_three_times_and_an_hour_six() {
        let l = ProposalLimits::default();
        for _ in 0..PER_TURN {
            l.admit("a", 0).unwrap();
        }
        assert_eq!(l.admit("a", 1), Err(Limit::PerTurn));
        for _ in 0..3 {
            l.admit("b", 2).unwrap();
        }
        assert_eq!(l.admit("c", 3), Err(Limit::PerHour));
        l.admit("d", HOUR_MS + 1).unwrap();
    }
}
