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

//! Persistent CLI coding workers implementing [`cs_server::dev_tasks::CodingWorker`].
//!
//! Unlike the conversational CLI brains in [`crate::cli`], which disable all
//! built-in coding tools and run one process per turn, these workers run inside
//! an isolated Git worktree over each CLI's structured bidirectional stdio
//! protocol:
//!
//! - [`acp::AcpCodingWorker`]: Antigravity CLI (`agy acp`, JSON-RPC 2.0).
//! - [`codex::CodexCodingWorker`]: Codex (`codex app-server`, JSON-RPC 2.0).
//! - [`claude::ClaudeCodingWorker`]: Claude Code (`claude --input-format stream-json`).
//!
//! All three reuse [`crate::cli::process::Session`] so they inherit Windows Job
//! Objects, Unix process groups, `.cmd` shim resolution, and `ChildRegistry`
//! tracking automatically.

pub mod acp;
pub mod claude;
pub mod codex;

pub use acp::AcpCodingWorker;
pub use claude::ClaudeCodingWorker;
pub use codex::CodexCodingWorker;

use async_trait::async_trait;
use cs_engine::children::ChildRegistry;
use cs_server::dev_tasks::{PermissionDecision, WorkerControl, WorkerError};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::cli::brain::EnvFn;
use crate::cli::{CliKind, command};
use crate::provider::ProviderError;

/// Shared launch configuration for a CLI coding worker.
#[derive(Clone)]
pub struct WorkerConfig {
    pub program: PathBuf,
    pub home: PathBuf,
    pub registry: Option<Arc<ChildRegistry>>,
    pub env: EnvFn,
}

impl WorkerConfig {
    pub(crate) fn environment(&self, kind: CliKind) -> Vec<(OsString, OsString)> {
        command::environment(kind, &self.program, &self.home, &|k| (self.env)(k), None)
    }
}

/// Outbound commands sent from [`ChannelControl`] into a worker's I/O loop.
#[derive(Debug, Clone)]
pub(crate) enum ControlMsg {
    Reply(String),
    AnswerPermission {
        request_id: String,
        decision: PermissionDecision,
    },
}

/// Shared [`WorkerControl`] implementation backed by an async channel + cancel token.
pub(crate) struct ChannelControl {
    tx: mpsc::Sender<ControlMsg>,
    cancel: CancellationToken,
}

impl ChannelControl {
    pub(crate) fn new(tx: mpsc::Sender<ControlMsg>, cancel: CancellationToken) -> Self {
        Self { tx, cancel }
    }
}

#[async_trait]
impl WorkerControl for ChannelControl {
    async fn send_reply(&self, text: String) -> Result<(), WorkerError> {
        self.tx
            .send(ControlMsg::Reply(text))
            .await
            .map_err(|_| WorkerError::Closed)
    }

    async fn answer_permission(
        &self,
        request_id: String,
        decision: PermissionDecision,
    ) -> Result<(), WorkerError> {
        self.tx
            .send(ControlMsg::AnswerPermission {
                request_id,
                decision,
            })
            .await
            .map_err(|_| WorkerError::Closed)
    }

    async fn cancel(&self) -> Result<(), WorkerError> {
        self.cancel.cancel();
        Ok(())
    }
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn map_open_error(err: ProviderError) -> WorkerError {
    match err {
        ProviderError::CliNotFound { program } => WorkerError::MissingExecutable(program),
        other => WorkerError::Protocol(other.to_string()),
    }
}
