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

//! Bidirectional remote channel contracts for development task supervision
//! (Telegram Bot, Discord Bot, and optional one-way notifiers).
//!
//! Security boundary: every inbound event is verified in code against an
//! explicit user-pinned [`AllowedSender`] allow-list before any task control
//! action can be dispatched. Remote channels never gain access to settings,
//! secrets, voice cloning, or new filesystem folders.

use async_trait::async_trait;
use cs_lang::{Lang, tr};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::dev_tasks::{DevTaskStatus, DevTaskSummary, InputKind, PermissionDecision};

/// One user-pinned remote identity allowed to interact with development tasks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AllowedSender {
    /// Channel identifier (for example `"telegram"` or `"discord"`).
    pub channel_id: String,
    /// Platform user identifier configured by the user in settings.
    pub user_id: String,
    /// Optional chat or channel restriction.
    #[serde(default)]
    pub chat_id: Option<String>,
}

fn ct_str_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

impl AllowedSender {
    pub fn matches(&self, channel_id: &str, user_id: &str, chat_id: Option<&str>) -> bool {
        if !ct_str_eq(&self.channel_id, channel_id) || !ct_str_eq(&self.user_id, user_id) {
            return false;
        }
        match (&self.chat_id, chat_id) {
            (Some(expected), Some(actual)) => ct_str_eq(expected, actual),
            (Some(_), None) => false,
            (None, _) => true,
        }
    }
}

/// Interactive button attached to an outbound remote notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionButton {
    /// Opaque callback payload parsed by [`parse_action_id`].
    pub id: String,
    pub label: String,
}

/// Outbound task notification delivered to a remote channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundMessage {
    pub task_id: String,
    pub title: String,
    pub text: String,
    /// Optional Ogg/Opus voice summary generated locally by `cs-engine`.
    pub voice_ogg: Option<Vec<u8>>,
    pub actions: Vec<ActionButton>,
}

/// Reference returned by a remote channel when a message is delivered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageRef {
    pub channel_id: String,
    pub external_id: String,
}

/// Content carried by an inbound remote message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InboundPayload {
    Text(String),
    /// Ogg/Opus voice note to be transcribed locally via `cs-engine`.
    VoiceOgg(Vec<u8>),
    ActionClick {
        task_id: String,
        action_id: String,
    },
}

/// Raw inbound event emitted by a [`RemoteChannel`] listener.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboundEvent {
    pub channel_id: String,
    pub sender_user_id: String,
    pub chat_id: Option<String>,
    pub reply_to_task: Option<String>,
    pub payload: InboundPayload,
}

/// Decoded callback button action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodedAction {
    Permission {
        request_id: String,
        decision: PermissionDecision,
    },
    Cancel,
}

#[derive(Debug, thiserror::Error)]
pub enum ChannelError {
    #[error("remote channel not configured: {0}")]
    NotConfigured(String),
    #[error("remote channel transport error: {0}")]
    Transport(String),
    #[error("remote sender rejected")]
    Unauthorized,
}

/// Implemented by each bidirectional external channel (Telegram Bot, Discord Bot).
#[async_trait]
pub trait RemoteChannel: Send + Sync {
    fn id(&self) -> &'static str;
    async fn send(&self, msg: OutboundMessage) -> Result<MessageRef, ChannelError>;
    async fn start_listener(&self, tx: mpsc::Sender<InboundEvent>, cancel: CancellationToken);
}

/// Enforces the user-configured allow-list before any inbound event is accepted.
#[derive(Debug, Clone, Default)]
pub struct ChannelGuard {
    allowed: Vec<AllowedSender>,
}

impl ChannelGuard {
    pub fn new(allowed: Vec<AllowedSender>) -> Self {
        Self { allowed }
    }

    /// Returns `Ok(event)` only when the sender matches an explicit allow-list entry.
    pub fn authorize(&self, event: InboundEvent) -> Result<InboundEvent, ChannelError> {
        let ok = self.allowed.iter().any(|entry| {
            entry.matches(
                &event.channel_id,
                &event.sender_user_id,
                event.chat_id.as_deref(),
            )
        });
        if ok {
            Ok(event)
        } else {
            log::warn!(
                "channels: rejected inbound event on channel {}",
                event.channel_id
            );
            Err(ChannelError::Unauthorized)
        }
    }
}

/// Encodes a permission callback identifier (`allow:<id>` / `deny:<id>`).
pub fn permission_action_id(request_id: &str, decision: PermissionDecision) -> String {
    match decision {
        PermissionDecision::AllowOnce => format!("allow:{request_id}"),
        PermissionDecision::Deny => format!("deny:{request_id}"),
    }
}

/// Parses an interactive button callback identifier.
pub fn parse_action_id(action_id: &str) -> Option<DecodedAction> {
    if action_id == "cancel" {
        return Some(DecodedAction::Cancel);
    }
    if let Some(req) = action_id.strip_prefix("allow:")
        && !req.is_empty()
    {
        return Some(DecodedAction::Permission {
            request_id: req.to_owned(),
            decision: PermissionDecision::AllowOnce,
        });
    }
    if let Some(req) = action_id.strip_prefix("deny:")
        && !req.is_empty()
    {
        return Some(DecodedAction::Permission {
            request_id: req.to_owned(),
            decision: PermissionDecision::Deny,
        });
    }
    None
}

/// Builds a concise, path-free [`OutboundMessage`] from a [`DevTaskSummary`]
/// in `lang`.
pub fn build_task_notification(summary: &DevTaskSummary, lang: Lang) -> OutboundMessage {
    let mut actions = Vec::new();
    let branch_tag = summary
        .branch
        .as_deref()
        .map(|b| format!(" [{b}]"))
        .unwrap_or_default();

    let text = match &summary.status {
        DevTaskStatus::Queued => tr!(
            lang,
            dev_tasks::REMOTE_QUEUED,
            provider = summary.provider,
            branch = branch_tag
        ),
        DevTaskStatus::Running { phase } => tr!(
            lang,
            dev_tasks::REMOTE_RUNNING,
            provider = summary.provider,
            phase = phase,
            branch = branch_tag
        ),
        DevTaskStatus::NeedsInput(pending) => {
            if matches!(pending.kind, InputKind::Permission { .. }) {
                actions.push(ActionButton {
                    id: permission_action_id(&pending.request_id, PermissionDecision::AllowOnce),
                    label: tr!(lang, dev_tasks::ALLOW_ONCE),
                });
                actions.push(ActionButton {
                    id: permission_action_id(&pending.request_id, PermissionDecision::Deny),
                    label: tr!(lang, dev_tasks::DENY),
                });
            }
            tr!(
                lang,
                dev_tasks::REMOTE_NEEDS_INPUT,
                provider = summary.provider,
                branch = branch_tag,
                summary = pending.summary
            )
        }
        DevTaskStatus::Done {
            summary: done_text,
            report,
        } => {
            let stats = report
                .as_ref()
                .map(|r| {
                    format!(
                        " ({})",
                        tr!(
                            lang,
                            dev_tasks::DIFF_STATS,
                            commits = r.commits.len().to_string(),
                            files = r.files_changed.len().to_string(),
                            ins = r.insertions.to_string(),
                            del = r.deletions.to_string()
                        )
                    )
                })
                .unwrap_or_default();
            let header = tr!(
                lang,
                dev_tasks::REMOTE_DONE,
                provider = summary.provider,
                branch = branch_tag,
                stats = stats
            );
            if done_text.is_empty() {
                header
            } else {
                format!("{header}\n{done_text}")
            }
        }
        DevTaskStatus::Failed { reason } => tr!(
            lang,
            dev_tasks::REMOTE_FAILED,
            provider = summary.provider,
            branch = branch_tag,
            reason = reason
        ),
        DevTaskStatus::Settled { outcome } => tr!(
            lang,
            dev_tasks::REMOTE_SETTLED,
            provider = summary.provider,
            branch = branch_tag,
            outcome = format!("{outcome:?}")
        ),
    };

    OutboundMessage {
        task_id: summary.id.clone(),
        title: summary.title.clone(),
        text,
        voice_ogg: None,
        actions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dev_tasks::PendingInput;

    #[test]
    fn guard_rejects_unpinned_and_accepts_allowed_sender() {
        let guard = ChannelGuard::new(vec![AllowedSender {
            channel_id: "telegram".into(),
            user_id: "10042".into(),
            chat_id: Some("9001".into()),
        }]);

        let wrong_user = InboundEvent {
            channel_id: "telegram".into(),
            sender_user_id: "99999".into(),
            chat_id: Some("9001".into()),
            reply_to_task: None,
            payload: InboundPayload::Text("status".into()),
        };
        assert!(matches!(
            guard.authorize(wrong_user),
            Err(ChannelError::Unauthorized)
        ));

        let wrong_chat = InboundEvent {
            channel_id: "telegram".into(),
            sender_user_id: "10042".into(),
            chat_id: Some("other".into()),
            reply_to_task: None,
            payload: InboundPayload::Text("status".into()),
        };
        assert!(matches!(
            guard.authorize(wrong_chat),
            Err(ChannelError::Unauthorized)
        ));

        let valid = InboundEvent {
            channel_id: "telegram".into(),
            sender_user_id: "10042".into(),
            chat_id: Some("9001".into()),
            reply_to_task: Some("t1".into()),
            payload: InboundPayload::VoiceOgg(vec![1, 2, 3]),
        };
        assert!(guard.authorize(valid).is_ok());
    }

    #[test]
    fn permission_notification_builds_parseable_actions() {
        let summary = DevTaskSummary {
            id: "t1".into(),
            project_id: "p1".into(),
            title: "Refactor auth".into(),
            provider: "claude-cli".into(),
            model: None,
            branch: Some("cs/refactor-auth".into()),
            status: DevTaskStatus::NeedsInput(PendingInput {
                request_id: "req42".into(),
                kind: InputKind::Permission {
                    tool: "shell".into(),
                    detail: "cargo test".into(),
                },
                summary: "Run cargo test".into(),
                created_at: 10,
            }),
            updated_at: 10,
        };
        let msg = build_task_notification(&summary, Lang::English);
        assert_eq!(msg.actions.len(), 2);
        assert_eq!(
            parse_action_id(&msg.actions[0].id),
            Some(DecodedAction::Permission {
                request_id: "req42".into(),
                decision: PermissionDecision::AllowOnce
            })
        );
        assert_eq!(
            parse_action_id(&msg.actions[1].id),
            Some(DecodedAction::Permission {
                request_id: "req42".into(),
                decision: PermissionDecision::Deny
            })
        );
    }
}
