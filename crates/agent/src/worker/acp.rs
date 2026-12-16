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

//! Persistent coding worker over the Agent Client Protocol (`agy acp`).
//!
//! Speaks JSON-RPC 2.0 line-by-line over stdio inside the task's Git worktree,
//! forwarding `session/update` progress and `session/request_permission`
//! prompts to [`cs_server::dev_tasks::DevTaskManager`].

use async_trait::async_trait;
use cs_server::dev_tasks::{
    CodingWorker, InputKind, PendingInput, PermissionDecision, WorkerError, WorkerEvent,
    WorkerLaunch, WorkerSession,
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

/// Coding worker for Antigravity CLI (`agy acp`).
pub struct AcpCodingWorker {
    config: WorkerConfig,
}

impl AcpCodingWorker {
    pub fn new(config: WorkerConfig) -> Self {
        Self { config }
    }
}

struct PendingAcpPermission {
    rpc_id: Value,
    allow_option: Option<String>,
    deny_option: Option<String>,
}

fn build_permission_response(
    pending: &PendingAcpPermission,
    decision: PermissionDecision,
) -> Value {
    let chosen = match decision {
        PermissionDecision::AllowOnce => pending.allow_option.as_deref(),
        PermissionDecision::Deny => pending.deny_option.as_deref(),
    };
    let outcome = match chosen {
        Some(option_id) => json!({ "outcome": "selected", "optionId": option_id }),
        None => json!({ "outcome": "cancelled" }),
    };
    json!({
        "jsonrpc": "2.0",
        "id": pending.rpc_id,
        "result": { "outcome": outcome }
    })
}

fn parse_permission_request(msg: &Value) -> Option<(String, PendingAcpPermission, PendingInput)> {
    let rpc_id = msg.get("id")?.clone();
    let params = msg.get("params")?;
    let tool = params
        .pointer("/toolCall/title")
        .or_else(|| params.pointer("/toolCall/kind"))
        .and_then(Value::as_str)
        .unwrap_or("tool")
        .to_owned();
    let detail = params
        .pointer("/toolCall/rawInput")
        .map(Value::to_string)
        .unwrap_or_default();

    let mut allow_option = None;
    let mut deny_option = None;
    if let Some(options) = params.get("options").and_then(Value::as_array) {
        for opt in options {
            let Some(id) = opt.get("optionId").and_then(Value::as_str) else {
                continue;
            };
            let kind = opt.get("kind").and_then(Value::as_str).unwrap_or_default();
            if kind == "allow_once" && allow_option.is_none() {
                allow_option = Some(id.to_owned());
            } else if kind == "reject_once" && deny_option.is_none() {
                deny_option = Some(id.to_owned());
            }
        }
    }

    let request_id = format!("acp-{}", rpc_id.to_string().trim_matches('"'));
    let summary = if detail.is_empty() {
        tool.clone()
    } else {
        format!("{tool}: {}", detail.chars().take(160).collect::<String>())
    };
    let input = PendingInput {
        request_id: request_id.clone(),
        kind: InputKind::Permission { tool, detail },
        summary,
        created_at: now_ms(),
    };
    Some((
        request_id,
        PendingAcpPermission {
            rpc_id,
            allow_option,
            deny_option,
        },
        input,
    ))
}

#[async_trait]
impl CodingWorker for AcpCodingWorker {
    fn provider_id(&self) -> &'static str {
        "agy-cli"
    }

    async fn start(&self, req: WorkerLaunch) -> Result<WorkerSession, WorkerError> {
        let spawn = Spawn {
            program: self.config.program.clone(),
            args: vec![OsString::from("acp")],
            env: self.config.environment(CliKind::Agy),
            cwd: req.worktree_path.clone(),
            stdin: None,
        };
        let mut session = Session::open(&spawn, self.config.registry.as_ref(), "worker-acp")
            .await
            .map_err(map_open_error)?;

        let (ev_tx, ev_rx) = mpsc::channel(32);
        let (ctrl_tx, mut ctrl_rx) = mpsc::channel(16);
        let cancel = CancellationToken::new();
        let control = Arc::new(ChannelControl::new(ctrl_tx, cancel.clone()));

        // Non-interactive quota check for Antigravity CLI while the worker runs.
        {
            let cfg = self.config.clone();
            let cwd = req.worktree_path.clone();
            let tx = ev_tx.clone();
            tokio::spawn(async move {
                if let Some(snap) =
                    crate::cli::quota::check_agy_usage(&cfg.program, &cfg.home, &cwd, &|k| {
                        (cfg.env)(k)
                    })
                    .await
                {
                    let _ = tx.send(WorkerEvent::Quota(snap)).await;
                }
            });
        }

        tokio::spawn(async move {
            if let Err(err) =
                run_acp_session(&mut session, req, &ev_tx, &mut ctrl_rx, cancel.clone()).await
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

async fn run_acp_session(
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
                "protocolVersion": 1,
                "clientInfo": { "name": "clone-studio", "version": env!("CARGO_PKG_VERSION") }
            }
        }),
    )
    .await?;

    // Wait for initialize response.
    wait_response(session, init_id, &cancel).await?;

    let open_id = next_id;
    next_id += 1;
    let cwd = req.worktree_path.to_string_lossy().into_owned();
    let open_msg = if let Some(sid) = req.session_id.as_deref() {
        json!({
            "jsonrpc": "2.0",
            "id": open_id,
            "method": "session/resume",
            "params": { "sessionId": sid, "cwd": cwd }
        })
    } else {
        json!({
            "jsonrpc": "2.0",
            "id": open_id,
            "method": "session/new",
            "params": { "cwd": cwd, "mcpServers": [] }
        })
    };
    send_rpc(session, &open_msg).await?;
    let open_resp = wait_response(session, open_id, &cancel).await?;
    let session_id = open_resp
        .pointer("/result/sessionId")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or(req.session_id.clone())
        .ok_or_else(|| WorkerError::Protocol("missing sessionId in ACP response".into()))?;
    let _ = ev_tx.send(WorkerEvent::SessionId(session_id.clone())).await;

    if let Some(model) = req.model.as_deref().filter(|m| !m.is_empty()) {
        let model_id = next_id;
        next_id += 1;
        send_rpc(
            session,
            &json!({
                "jsonrpc": "2.0",
                "id": model_id,
                "method": "session/set_model",
                "params": { "sessionId": session_id, "modelId": model }
            }),
        )
        .await?;
        let _ = wait_response(session, model_id, &cancel).await?;
    }

    let mut prompt_id = next_id;
    next_id += 1;
    send_rpc(
        session,
        &json!({
            "jsonrpc": "2.0",
            "id": prompt_id,
            "method": "session/prompt",
            "params": {
                "sessionId": session_id,
                "prompt": [{ "type": "text", "text": req.goal }]
            }
        }),
    )
    .await?;

    let mut summary_buf = String::new();
    let mut pending_perms: HashMap<String, PendingAcpPermission> = HashMap::new();

    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = send_rpc(
                    session,
                    &json!({
                        "jsonrpc": "2.0",
                        "method": "session/cancel",
                        "params": { "sessionId": session_id }
                    }),
                ).await;
                return Err(WorkerError::Protocol("cancelled".into()));
            }
            Some(ctrl) = ctrl_rx.recv() => {
                match ctrl {
                    ControlMsg::AnswerPermission { request_id, decision } => {
                        if let Some(pending) = pending_perms.remove(&request_id) {
                            let resp = build_permission_response(&pending, decision);
                            send_rpc(session, &resp).await?;
                        }
                    }
                    ControlMsg::Reply(text) => {
                        summary_buf.clear();
                        prompt_id = next_id;
                        next_id += 1;
                        send_rpc(
                            session,
                            &json!({
                                "jsonrpc": "2.0",
                                "id": prompt_id,
                                "method": "session/prompt",
                                "params": {
                                    "sessionId": session_id,
                                    "prompt": [{ "type": "text", "text": text }]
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
                if msg.get("id").and_then(Value::as_u64) == Some(prompt_id) {
                    if let Some(err) = msg.get("error") {
                        let reason = err
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("ACP prompt failed")
                            .to_owned();
                        return Err(WorkerError::Protocol(reason));
                    }
                    let summary = summary_buf.trim().to_owned();
                    let _ = ev_tx.send(WorkerEvent::Completed {
                        summary,
                        session_id: Some(session_id.clone()),
                    }).await;
                    return Ok(());
                }
                match msg.get("method").and_then(Value::as_str) {
                    Some("session/request_permission") => {
                        if let Some((req_id, pending, input)) = parse_permission_request(&msg) {
                            pending_perms.insert(req_id, pending);
                            let _ = ev_tx.send(WorkerEvent::NeedsInput(input)).await;
                        }
                    }
                    Some("session/update") => {
                        if let Some(update) = msg.pointer("/params/update") {
                            let kind = update
                                .get("sessionUpdate")
                                .and_then(Value::as_str)
                                .unwrap_or_default();
                            if kind == "agent_message_chunk"
                                && let Some(t) = update.pointer("/content/text").and_then(Value::as_str)
                            {
                                summary_buf.push_str(t);
                            } else if kind == "tool_call" {
                                let title = update
                                    .get("title")
                                    .and_then(Value::as_str)
                                    .unwrap_or("working")
                                    .to_owned();
                                let _ = ev_tx.send(WorkerEvent::Progress { phase: title }).await;
                            }
                        }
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
                            .unwrap_or("ACP error")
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
    fn parses_acp_permission_request_and_builds_reply() {
        let msg = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "session/request_permission",
            "params": {
                "toolCall": { "title": "Run tests", "rawInput": { "cmd": "cargo test" } },
                "options": [
                    { "optionId": "opt-allow", "kind": "allow_once" },
                    { "optionId": "opt-deny", "kind": "reject_once" }
                ]
            }
        });
        let (req_id, pending, input) = parse_permission_request(&msg).expect("parsed");
        assert_eq!(req_id, "acp-7");
        assert_eq!(input.request_id, "acp-7");
        let allow = build_permission_response(&pending, PermissionDecision::AllowOnce);
        assert_eq!(allow["result"]["outcome"]["optionId"], "opt-allow");
        let deny = build_permission_response(&pending, PermissionDecision::Deny);
        assert_eq!(deny["result"]["outcome"]["optionId"], "opt-deny");
    }
}
