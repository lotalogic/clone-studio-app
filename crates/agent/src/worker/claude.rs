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

//! Persistent coding worker over Claude Code's bidirectional `stream-json` stdio
//! protocol (`--input-format stream-json --output-format stream-json --verbose
//! --permission-prompt-tool stdio`).
//!
//! Speaks the native NDJSON wire protocol directly in Rust without requiring a
//! Node runtime or external SDK.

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

/// Coding worker for Claude Code (`claude` bidirectional `stream-json`).
pub struct ClaudeCodingWorker {
    config: WorkerConfig,
}

impl ClaudeCodingWorker {
    pub fn new(config: WorkerConfig) -> Self {
        Self { config }
    }
}

fn build_claude_args(req: &WorkerLaunch) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("-p"),
        OsString::from("--input-format"),
        OsString::from("stream-json"),
        OsString::from("--output-format"),
        OsString::from("stream-json"),
        OsString::from("--verbose"),
        OsString::from("--permission-prompt-tool"),
        OsString::from("stdio"),
        OsString::from("--permission-mode"),
        OsString::from(match req.policy {
            WorktreePolicy::Supervised => "default",
            WorktreePolicy::WorktreeAuto => "acceptEdits",
        }),
    ];
    if let Some(model) = req.model.as_deref().filter(|m| !m.is_empty()) {
        args.push(OsString::from("--model"));
        args.push(OsString::from(model));
    }
    if let Some(sid) = req.session_id.as_deref().filter(|s| !s.is_empty()) {
        args.push(OsString::from("--resume"));
        args.push(OsString::from(sid));
    }
    args
}

fn user_message_frame(text: &str) -> Value {
    json!({
        "type": "user",
        "message": {
            "role": "user",
            "content": text,
        }
    })
}

struct PendingClaudeControl {
    request_id: String,
    tool_input: Value,
}

fn parse_control_request(msg: &Value) -> Option<(String, PendingClaudeControl, PendingInput)> {
    if msg.get("type").and_then(Value::as_str) != Some("control_request") {
        return None;
    }
    let request_id = msg.get("request_id").and_then(Value::as_str)?.to_owned();
    let req = msg.get("request")?;
    if req.get("subtype").and_then(Value::as_str) != Some("can_use_tool") {
        return None;
    }
    let tool = req
        .get("tool_name")
        .and_then(Value::as_str)
        .unwrap_or("tool")
        .to_owned();
    let tool_input = req.get("input").cloned().unwrap_or_else(|| json!({}));
    let detail = tool_input.to_string();
    let summary = format!("{tool}: {}", detail.chars().take(160).collect::<String>());
    let pending = PendingInput {
        request_id: request_id.clone(),
        kind: InputKind::Permission { tool, detail },
        summary,
        created_at: now_ms(),
    };
    Some((
        request_id.clone(),
        PendingClaudeControl {
            request_id,
            tool_input,
        },
        pending,
    ))
}

fn build_control_response(ctrl: &PendingClaudeControl, decision: PermissionDecision) -> Value {
    let body = match decision {
        PermissionDecision::AllowOnce => json!({
            "behavior": "allow",
            "updatedInput": ctrl.tool_input,
        }),
        PermissionDecision::Deny => json!({
            "behavior": "deny",
            "message": "Denied by user",
        }),
    };
    json!({
        "type": "control_response",
        "response": {
            "subtype": "success",
            "request_id": ctrl.request_id,
            "response": body,
        }
    })
}

#[async_trait]
impl CodingWorker for ClaudeCodingWorker {
    fn provider_id(&self) -> &'static str {
        "claude-cli"
    }

    async fn start(&self, req: WorkerLaunch) -> Result<WorkerSession, WorkerError> {
        let spawn = Spawn {
            program: self.config.program.clone(),
            args: build_claude_args(&req),
            env: self.config.environment(CliKind::Claude),
            cwd: req.worktree_path.clone(),
            stdin: None,
        };
        let mut session = Session::open(&spawn, self.config.registry.as_ref(), "worker-claude")
            .await
            .map_err(map_open_error)?;

        let (ev_tx, ev_rx) = mpsc::channel(32);
        let (ctrl_tx, mut ctrl_rx) = mpsc::channel(16);
        let cancel = CancellationToken::new();
        let control = Arc::new(ChannelControl::new(ctrl_tx, cancel.clone()));

        tokio::spawn(async move {
            if let Err(err) =
                run_claude_session(&mut session, req, &ev_tx, &mut ctrl_rx, cancel.clone()).await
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

async fn send_frame(session: &mut Session, frame: &Value) -> Result<(), WorkerError> {
    session
        .send(&frame.to_string())
        .await
        .map_err(|e| WorkerError::Protocol(e.to_string()))
}

async fn run_claude_session(
    session: &mut Session,
    req: WorkerLaunch,
    ev_tx: &mpsc::Sender<WorkerEvent>,
    ctrl_rx: &mut mpsc::Receiver<ControlMsg>,
    cancel: CancellationToken,
) -> Result<(), WorkerError> {
    send_frame(session, &user_message_frame(&req.goal)).await?;

    let mut session_id = req.session_id.clone();
    let mut last_text = String::new();
    let mut pending_controls: HashMap<String, PendingClaudeControl> = HashMap::new();

    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                return Err(WorkerError::Protocol("cancelled".into()));
            }
            Some(ctrl) = ctrl_rx.recv() => {
                match ctrl {
                    ControlMsg::AnswerPermission { request_id, decision } => {
                        if let Some(pending) = pending_controls.remove(&request_id) {
                            let resp = build_control_response(&pending, decision);
                            send_frame(session, &resp).await?;
                        }
                    }
                    ControlMsg::Reply(text) => {
                        last_text.clear();
                        send_frame(session, &user_message_frame(&text)).await?;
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
                if let Some((req_id, ctrl, pending)) = parse_control_request(&msg) {
                    pending_controls.insert(req_id, ctrl);
                    let _ = ev_tx.send(WorkerEvent::NeedsInput(pending)).await;
                    continue;
                }
                if let Some(sid) = msg.get("session_id").and_then(Value::as_str)
                    && session_id.as_deref() != Some(sid)
                {
                    session_id = Some(sid.to_owned());
                    let _ = ev_tx.send(WorkerEvent::SessionId(sid.to_owned())).await;
                }
                match msg.get("type").and_then(Value::as_str) {
                    Some("rate_limit_event") => {
                        if let Some(snap) = crate::cli::quota::parse_claude_rate_limit_event(
                            &msg,
                            now_ms(),
                        ) {
                            let _ = ev_tx.send(WorkerEvent::Quota(snap)).await;
                        }
                    }
                    Some("assistant") => {
                        if let Some(blocks) = msg.pointer("/message/content").and_then(Value::as_array) {
                            for block in blocks {
                                match block.get("type").and_then(Value::as_str) {
                                    Some("text") => {
                                        if let Some(t) = block.get("text").and_then(Value::as_str) {
                                            last_text = t.to_owned();
                                        }
                                    }
                                    Some("tool_use") => {
                                        let name = block
                                            .get("name")
                                            .and_then(Value::as_str)
                                            .unwrap_or("tool")
                                            .to_owned();
                                        let _ = ev_tx.send(WorkerEvent::Progress { phase: name }).await;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    Some("result") => {
                        let is_error = msg
                            .get("is_error")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let result_text = msg
                            .get("result")
                            .and_then(Value::as_str)
                            .unwrap_or(last_text.as_str())
                            .trim()
                            .to_owned();
                        if is_error {
                            let reason = if result_text.is_empty() {
                                "claude coding turn failed".to_owned()
                            } else {
                                result_text
                            };
                            return Err(WorkerError::Protocol(reason));
                        }
                        let _ = ev_tx.send(WorkerEvent::Completed {
                            summary: result_text,
                            session_id: session_id.clone(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn builds_safe_claude_worker_args_without_bypass_flags() {
        let args = build_claude_args(&WorkerLaunch {
            task_id: "t1".into(),
            worktree_path: PathBuf::from("/tmp/wt"),
            goal: "Add test".into(),
            provider: "claude-cli".into(),
            model: Some("sonnet".into()),
            session_id: Some("s1".into()),
            policy: WorktreePolicy::Supervised,
        });
        let joined: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(joined.contains(&"--permission-prompt-tool".to_owned()));
        assert!(joined.contains(&"stdio".to_owned()));
        assert!(!joined.iter().any(|a| a.contains("dangerously-skip")));
        assert!(!joined.iter().any(|a| a.contains("bypassPermissions")));
    }

    #[test]
    fn parses_claude_control_request_and_builds_allow_deny() {
        let frame = json!({
            "type": "control_request",
            "request_id": "cr-9",
            "request": {
                "subtype": "can_use_tool",
                "tool_name": "Bash",
                "input": { "command": "cargo test" }
            }
        });
        let (req_id, ctrl, pending) = parse_control_request(&frame).expect("parsed");
        assert_eq!(req_id, "cr-9");
        assert!(pending.summary.contains("Bash"));
        let allow = build_control_response(&ctrl, PermissionDecision::AllowOnce);
        assert_eq!(allow["response"]["response"]["behavior"], "allow");
        let deny = build_control_response(&ctrl, PermissionDecision::Deny);
        assert_eq!(deny["response"]["response"]["behavior"], "deny");
    }
}
