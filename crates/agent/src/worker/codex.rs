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

//! Persistent coding worker over Codex's JSON-RPC server (`codex app-server`).
//!
//! Starts `codex app-server` in the task's Git worktree with `workspace-write`
//! sandboxing, drives `thread/start` (or `thread/resume`) and `turn/start`,
//! and maps server approval requests to [`WorkerEvent::NeedsInput`].

use async_trait::async_trait;
use cs_server::dev_tasks::{
    CodingWorker, InputKind, PendingInput, PermissionDecision, WorkerError, WorkerEvent,
    WorkerLaunch, WorkerSession, WorktreePolicy,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::ffi::OsString;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::{ChannelControl, ControlMsg, WorkerConfig, map_open_error, now_ms};
use crate::cli::CliKind;
use crate::cli::process::{Session, Spawn};

const FINISH_GRACE: Duration = Duration::from_secs(3);

/// Coding worker for OpenAI Codex (`codex app-server`).
pub struct CodexCodingWorker {
    config: WorkerConfig,
}

impl CodexCodingWorker {
    pub fn new(config: WorkerConfig) -> Self {
        Self { config }
    }
}

fn approval_policy(policy: WorktreePolicy) -> &'static str {
    match policy {
        WorktreePolicy::Supervised => "on-request",
        WorktreePolicy::WorktreeAuto => "on-failure",
    }
}

fn parse_codex_approval(msg: &Value) -> Option<(String, Value, PendingInput)> {
    let method = msg.get("method").and_then(Value::as_str)?;
    if !method.ends_with("/requestApproval") {
        return None;
    }
    let rpc_id = msg.get("id")?.clone();
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let tool = if method.contains("commandExecution") {
        "command"
    } else if method.contains("fileChange") {
        "file_change"
    } else {
        "approval"
    }
    .to_owned();
    let detail = params
        .get("command")
        .and_then(Value::as_str)
        .or_else(|| params.get("reason").and_then(Value::as_str))
        .unwrap_or("")
        .to_owned();
    let request_id = format!("codex-{}", rpc_id.to_string().trim_matches('"'));
    let summary = if detail.is_empty() {
        format!("Codex {tool} approval")
    } else {
        format!("{tool}: {}", detail.chars().take(160).collect::<String>())
    };
    let pending = PendingInput {
        request_id: request_id.clone(),
        kind: InputKind::Permission { tool, detail },
        summary,
        created_at: now_ms(),
    };
    Some((request_id, rpc_id, pending))
}

fn build_codex_approval_response(rpc_id: Value, decision: PermissionDecision) -> Value {
    let value = match decision {
        PermissionDecision::AllowOnce => "accept",
        PermissionDecision::Deny => "decline",
    };
    json!({
        "jsonrpc": "2.0",
        "id": rpc_id,
        "result": { "decision": value }
    })
}

#[async_trait]
impl CodingWorker for CodexCodingWorker {
    fn provider_id(&self) -> &'static str {
        "codex-cli"
    }

    async fn start(&self, req: WorkerLaunch) -> Result<WorkerSession, WorkerError> {
        let spawn = Spawn {
            program: self.config.program.clone(),
            args: vec![OsString::from("app-server")],
            env: self.config.environment(CliKind::Codex),
            cwd: req.worktree_path.clone(),
            stdin: None,
        };
        let mut session = Session::open(&spawn, self.config.registry.as_ref(), "worker-codex")
            .await
            .map_err(map_open_error)?;

        let (ev_tx, ev_rx) = mpsc::channel(32);
        let (ctrl_tx, mut ctrl_rx) = mpsc::channel(16);
        let cancel = CancellationToken::new();
        let control = Arc::new(ChannelControl::new(ctrl_tx, cancel.clone()));

        tokio::spawn(async move {
            if let Err(err) =
                run_codex_session(&mut session, req, &ev_tx, &mut ctrl_rx, cancel.clone()).await
            {
                let _ = ev_tx
                    .send(WorkerEvent::Failed {
                        reason: err.to_string(),
                    })
                    .await;
            }
            if cancel.is_cancelled() {
                let _ = session.close().await;
            } else {
                let _ = session.finish(FINISH_GRACE).await;
            }
        });

        Ok(WorkerSession {
            events: ev_rx,
            control,
        })
    }
}

async fn send_rpc(session: &mut Session, payload: &Value) -> Result<(), WorkerError> {
    session
        .send(&payload.to_string())
        .await
        .map_err(|e| WorkerError::Protocol(e.to_string()))
}

async fn run_codex_session(
    session: &mut Session,
    req: WorkerLaunch,
    ev_tx: &mpsc::Sender<WorkerEvent>,
    ctrl_rx: &mut mpsc::Receiver<ControlMsg>,
    cancel: CancellationToken,
) -> Result<(), WorkerError> {
    let mut next_id: u64 = 1;
    let init_id = next_id;
    next_id += 1;
    send_rpc(
        session,
        &json!({
            "jsonrpc": "2.0",
            "id": init_id,
            "method": "initialize",
            "params": {
                "clientInfo": { "name": "clone-studio", "version": env!("CARGO_PKG_VERSION") }
            }
        }),
    )
    .await?;
    wait_response(session, init_id, &cancel).await?;
    send_rpc(
        session,
        &json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }),
    )
    .await?;

    let thread_req_id = next_id;
    next_id += 1;
    let cwd = req.worktree_path.to_string_lossy().into_owned();
    let thread_msg = if let Some(tid) = req.session_id.as_deref() {
        json!({
            "jsonrpc": "2.0",
            "id": thread_req_id,
            "method": "thread/resume",
            "params": {
                "threadId": tid,
                "cwd": cwd,
                "sandbox": "workspace-write",
                "approvalPolicy": approval_policy(req.policy),
            }
        })
    } else {
        let mut params = json!({
            "cwd": cwd,
            "sandbox": "workspace-write",
            "approvalPolicy": approval_policy(req.policy),
        });
        if let Some(m) = req.model.as_deref().filter(|m| !m.is_empty()) {
            params["model"] = json!(m);
        }
        json!({
            "jsonrpc": "2.0",
            "id": thread_req_id,
            "method": "thread/start",
            "params": params,
        })
    };
    send_rpc(session, &thread_msg).await?;
    let thread_resp = wait_response(session, thread_req_id, &cancel).await?;
    let thread_id = thread_resp
        .pointer("/result/thread/id")
        .or_else(|| thread_resp.pointer("/result/threadId"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or(req.session_id.clone())
        .ok_or_else(|| WorkerError::Protocol("missing thread id from codex app-server".into()))?;
    let _ = ev_tx.send(WorkerEvent::SessionId(thread_id.clone())).await;

    let turn_req_id = next_id;
    next_id += 1;
    send_rpc(
        session,
        &json!({
            "jsonrpc": "2.0",
            "id": turn_req_id,
            "method": "turn/start",
            "params": {
                "threadId": thread_id,
                "input": [{ "type": "text", "text": req.goal }],
            }
        }),
    )
    .await?;

    let mut summary_buf = String::new();
    let mut pending_approvals: HashMap<String, Value> = HashMap::new();

    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = send_rpc(
                    session,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": next_id,
                        "method": "turn/interrupt",
                        "params": { "threadId": thread_id }
                    }),
                ).await;
                return Err(WorkerError::Protocol("cancelled".into()));
            }
            Some(ctrl) = ctrl_rx.recv() => {
                match ctrl {
                    ControlMsg::AnswerPermission { request_id, decision } => {
                        if let Some(rpc_id) = pending_approvals.remove(&request_id) {
                            let resp = build_codex_approval_response(rpc_id, decision);
                            send_rpc(session, &resp).await?;
                        }
                    }
                    ControlMsg::Reply(text) => {
                        summary_buf.clear();
                        let rid = next_id;
                        next_id += 1;
                        send_rpc(
                            session,
                            &json!({
                                "jsonrpc": "2.0",
                                "id": rid,
                                "method": "turn/start",
                                "params": {
                                    "threadId": thread_id,
                                    "input": [{ "type": "text", "text": text }],
                                }
                            }),
                        ).await?;
                    }
                }
            }
            line_res = session.line() => {
                let Some(line) = line_res.map_err(|e| WorkerError::Protocol(e.to_string()))? else {
                    break;
                };
                let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if let Some((req_id, rpc_id, pending)) = parse_codex_approval(&msg) {
                    pending_approvals.insert(req_id, rpc_id);
                    let _ = ev_tx.send(WorkerEvent::NeedsInput(pending)).await;
                    continue;
                }
                match msg.get("method").and_then(Value::as_str) {
                    Some("account/rateLimits/updated") => {
                        if let Some(snap) =
                            crate::cli::quota::parse_codex_rate_limits(&msg, now_ms())
                        {
                            let _ = ev_tx.send(WorkerEvent::Quota(snap)).await;
                        }
                    }
                    Some("item/agentMessage/delta") => {
                        if let Some(delta) = msg.pointer("/params/delta").and_then(Value::as_str) {
                            summary_buf.push_str(delta);
                        }
                    }
                    Some("item/started") => {
                        if let Some(kind) = msg.pointer("/params/item/type").and_then(Value::as_str) {
                            let _ = ev_tx.send(WorkerEvent::Progress { phase: kind.to_owned() }).await;
                        }
                    }
                    Some("turn/completed") => {
                        let status = msg
                            .pointer("/params/turn/status")
                            .and_then(Value::as_str)
                            .unwrap_or("completed");
                        if status == "failed" {
                            let reason = msg
                                .pointer("/params/turn/error/message")
                                .and_then(Value::as_str)
                                .unwrap_or("codex turn failed")
                                .to_owned();
                            return Err(WorkerError::Protocol(reason));
                        }
                        let _ = ev_tx.send(WorkerEvent::Completed {
                            summary: summary_buf.trim().to_owned(),
                            session_id: Some(thread_id.clone()),
                        }).await;
                        return Ok(());
                    }
                    _ => {}
                }
            }
        }
    }

    Err(WorkerError::Closed)
}

async fn wait_response(
    session: &mut Session,
    expected_id: u64,
    cancel: &CancellationToken,
) -> Result<Value, WorkerError> {
    loop {
        tokio::select! {
            _ = cancel.cancelled() => return Err(WorkerError::Protocol("cancelled".into())),
            line_res = session.line() => {
                let Some(line) = line_res.map_err(|e| WorkerError::Protocol(e.to_string()))? else {
                    return Err(WorkerError::Closed);
                };
                let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if msg.get("id").and_then(Value::as_u64) == Some(expected_id) {
                    if let Some(err) = msg.get("error") {
                        let reason = err
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("codex app-server error")
                            .to_owned();
                        return Err(WorkerError::Protocol(reason));
                    }
                    return Ok(msg);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_codex_command_approval_and_builds_reply() {
        let msg = json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "item/commandExecution/requestApproval",
            "params": { "command": "cargo test --workspace" }
        });
        let (req_id, rpc_id, pending) = parse_codex_approval(&msg).expect("approval");
        assert_eq!(req_id, "codex-12");
        assert!(pending.summary.contains("cargo test"));
        let allow = build_codex_approval_response(rpc_id.clone(), PermissionDecision::AllowOnce);
        assert_eq!(allow["result"]["decision"], "accept");
        let deny = build_codex_approval_response(rpc_id, PermissionDecision::Deny);
        assert_eq!(deny["result"]["decision"], "decline");
    }
}
