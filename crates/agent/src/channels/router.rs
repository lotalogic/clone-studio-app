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

//! Bidirectional bridge connecting [`DevTaskManager`] with a [`RemoteChannel`].
//!
//! - Outbound: delivers `NeedsInput`, `Done`, and `Failed` transitions to the
//!   configured channel (optionally attaching a locally synthesized voice clip).
//! - Inbound: enforces [`ChannelGuard`] before decoding action buttons,
//!   transcribing inbound voice notes locally, and routing commands to
//!   [`DevTaskManager`].

use cs_lang::{Lang, tr};
use cs_server::channels::{
    ChannelGuard, DecodedAction, InboundEvent, InboundPayload, OutboundMessage, RemoteChannel,
    build_task_notification, parse_action_id,
};
use cs_server::dev_tasks::{DevTaskManager, DevTaskStatus, StartTaskRequest, WorktreePolicy};
use cs_server::projects::ProjectStore;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Local speech-to-text hook for inbound remote voice notes (Ogg/Opus bytes -> text).
pub type VoiceTranscriber = Arc<
    dyn Fn(Vec<u8>) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send>> + Send + Sync,
>;

/// Local text-to-speech hook for outbound remote voice summaries (text -> Ogg/Opus bytes).
pub type VoiceSynthesizer =
    Arc<dyn Fn(String) -> Pin<Box<dyn Future<Output = Option<Vec<u8>>> + Send>> + Send + Sync>;

/// Async language resolver for localized remote notifications and replies.
pub type LangProvider = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Lang> + Send>> + Send + Sync>;

/// Running handle for a [`RemoteBridge`]; call [`RemoteBridgeHandle::stop`] to shut it down.
pub struct RemoteBridgeHandle {
    cancel: CancellationToken,
}

impl RemoteBridgeHandle {
    pub fn stop(&self) {
        self.cancel.cancel();
    }
}

impl Drop for RemoteBridgeHandle {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Configuration for [`RemoteBridge::start`].
pub struct RemoteBridge {
    pub channel: Arc<dyn RemoteChannel>,
    pub guard: ChannelGuard,
    pub manager: Arc<DevTaskManager>,
    pub projects: Option<ProjectStore>,
    pub transcriber: Option<VoiceTranscriber>,
    pub synthesizer: Option<VoiceSynthesizer>,
    pub lang: Option<LangProvider>,
}

async fn current_lang(provider: Option<&LangProvider>) -> Lang {
    match provider {
        Some(f) => f().await,
        None => Lang::English,
    }
}

impl RemoteBridge {
    /// Spawns the outbound notifier and inbound listener tasks.
    pub fn start(self) -> RemoteBridgeHandle {
        let cancel = CancellationToken::new();

        // Outbound: DevTaskEvent -> RemoteChannel.
        let out_cancel = cancel.clone();
        let out_channel = Arc::clone(&self.channel);
        let out_synth = self.synthesizer.clone();
        let out_lang = self.lang.clone();
        let mut task_rx = self.manager.subscribe();
        tokio::spawn(async move {
            let channel_id = out_channel.id();
            loop {
                tokio::select! {
                    _ = out_cancel.cancelled() => break,
                    res = task_rx.recv() => match res {
                        Ok(ev) => {
                            let relevant = matches!(
                                ev.task.status,
                                DevTaskStatus::NeedsInput(_)
                                    | DevTaskStatus::Done { .. }
                                    | DevTaskStatus::Failed { .. }
                            );
                            if !relevant {
                                continue;
                            }
                            if !ev.notify_channels.is_empty()
                                && !ev.notify_channels.iter().any(|c| c == channel_id)
                            {
                                continue;
                            }
                            let lang = current_lang(out_lang.as_ref()).await;
                            let mut msg = build_task_notification(&ev.task, lang);
                            if let Some(synth) = &out_synth {
                                let spoken = format!("{}. {}", msg.title, msg.text);
                                msg.voice_ogg = synth(spoken).await;
                            }
                            if let Err(err) = out_channel.send(msg).await {
                                log::warn!("channels: outbound send on {channel_id} failed: {err}");
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        });

        // Inbound: RemoteChannel -> ChannelGuard -> DevTaskManager.
        let (in_tx, mut in_rx) = mpsc::channel::<InboundEvent>(32);
        let listen_channel = Arc::clone(&self.channel);
        let listen_cancel = cancel.clone();
        tokio::spawn(async move {
            listen_channel.start_listener(in_tx, listen_cancel).await;
        });

        let handle_cancel = cancel.clone();
        let channel = self.channel;
        let guard = self.guard;
        let manager = self.manager;
        let projects = self.projects;
        let transcriber = self.transcriber;
        let in_lang = self.lang;
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = handle_cancel.cancelled() => break,
                    maybe = in_rx.recv() => {
                        let Some(raw) = maybe else { break };
                        let Ok(event) = guard.authorize(raw) else { continue };
                        let lang = current_lang(in_lang.as_ref()).await;
                        handle_authorized_event(
                            event,
                            lang,
                            &channel,
                            &manager,
                            projects.as_ref(),
                            transcriber.as_ref(),
                        )
                        .await;
                    }
                }
            }
        });

        RemoteBridgeHandle { cancel }
    }
}

async fn handle_authorized_event(
    event: InboundEvent,
    lang: Lang,
    channel: &Arc<dyn RemoteChannel>,
    manager: &Arc<DevTaskManager>,
    projects: Option<&ProjectStore>,
    transcriber: Option<&VoiceTranscriber>,
) {
    match event.payload {
        InboundPayload::ActionClick { task_id, action_id } => {
            let Some(decoded) = parse_action_id(&action_id) else {
                return;
            };
            let reply_text = match decoded {
                DecodedAction::Permission {
                    request_id,
                    decision,
                } => match manager
                    .answer_permission(&task_id, &request_id, decision)
                    .await
                {
                    Ok(_) => tr!(lang, dev_tasks::REMOTE_DECISION_RECORDED, id = task_id),
                    Err(e) => tr!(
                        lang,
                        dev_tasks::REMOTE_PERMISSION_FAILED,
                        error = e.to_string()
                    ),
                },
                DecodedAction::Cancel => match manager.cancel(&task_id).await {
                    Ok(_) => tr!(lang, dev_tasks::REMOTE_CANCELLED, id = task_id),
                    Err(e) => tr!(lang, dev_tasks::REMOTE_CANCEL_FAILED, error = e.to_string()),
                },
            };
            let _ = channel
                .send(OutboundMessage {
                    task_id,
                    title: String::new(),
                    text: reply_text,
                    voice_ogg: None,
                    actions: Vec::new(),
                })
                .await;
        }
        InboundPayload::VoiceOgg(bytes) => {
            let Some(stt) = transcriber else {
                let _ = channel
                    .send(OutboundMessage {
                        task_id: String::new(),
                        title: String::new(),
                        text: tr!(lang, dev_tasks::REMOTE_VOICE_DISABLED),
                        voice_ogg: None,
                        actions: Vec::new(),
                    })
                    .await;
                return;
            };
            match stt(bytes).await {
                Ok(text) if !text.trim().is_empty() => {
                    dispatch_text(text, event.reply_to_task, lang, channel, manager, projects)
                        .await;
                }
                Ok(_) => {}
                Err(err) => {
                    let _ = channel
                        .send(OutboundMessage {
                            task_id: String::new(),
                            title: String::new(),
                            text: tr!(lang, dev_tasks::REMOTE_VOICE_FAILED, error = err),
                            voice_ogg: None,
                            actions: Vec::new(),
                        })
                        .await;
                }
            }
        }
        InboundPayload::Text(text) => {
            dispatch_text(text, event.reply_to_task, lang, channel, manager, projects).await;
        }
    }
}

async fn dispatch_text(
    text: String,
    reply_to_task: Option<String>,
    lang: Lang,
    channel: &Arc<dyn RemoteChannel>,
    manager: &Arc<DevTaskManager>,
    projects: Option<&ProjectStore>,
) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }

    if trimmed.eq_ignore_ascii_case("/status") || trimmed.eq_ignore_ascii_case("status") {
        let tasks = manager.inbox().await;
        let body = if tasks.is_empty() {
            tr!(lang, dev_tasks::EMPTY)
        } else {
            tasks
                .iter()
                .take(8)
                .map(|t| {
                    let state = match &t.status {
                        DevTaskStatus::Queued => tr!(lang, dev_tasks::STATE_QUEUED),
                        DevTaskStatus::Running { .. } => tr!(lang, dev_tasks::STATE_RUNNING),
                        DevTaskStatus::NeedsInput(_) => tr!(lang, dev_tasks::STATE_NEEDS_INPUT),
                        DevTaskStatus::Done { .. } => tr!(lang, dev_tasks::STATE_DONE),
                        DevTaskStatus::Failed { .. } => tr!(lang, dev_tasks::STATE_FAILED),
                        DevTaskStatus::Settled { .. } => tr!(lang, dev_tasks::STATE_SETTLED),
                    };
                    format!("- {} [{}] ({state})", t.title, t.id)
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let _ = channel
            .send(OutboundMessage {
                task_id: String::new(),
                title: tr!(lang, dev_tasks::INBOX_TITLE),
                text: body,
                voice_ogg: None,
                actions: Vec::new(),
            })
            .await;
        return;
    }

    if let Some(id) = trimmed.strip_prefix("/cancel ").map(str::trim)
        && !id.is_empty()
    {
        let text = match manager.cancel(id).await {
            Ok(_) => tr!(lang, dev_tasks::REMOTE_CANCELLED, id = id),
            Err(e) => tr!(lang, dev_tasks::REMOTE_CANCEL_FAILED, error = e.to_string()),
        };
        let _ = channel
            .send(OutboundMessage {
                task_id: id.to_owned(),
                title: String::new(),
                text,
                voice_ogg: None,
                actions: Vec::new(),
            })
            .await;
        return;
    }

    // `/start <project> : <goal>` starts a task on an already-approved project repository.
    if let Some(rest) = trimmed
        .strip_prefix("/start ")
        .or_else(|| trimmed.strip_prefix("/dev "))
        && let Some((proj_query, goal)) = rest.split_once(':')
    {
        let proj_query = proj_query.trim();
        let goal = goal.trim();
        if !proj_query.is_empty()
            && !goal.is_empty()
            && let Some(store) = projects
        {
            let all = store.list().await;
            let found = all.into_iter().find(|p| {
                p.id.eq_ignore_ascii_case(proj_query) || p.title.eq_ignore_ascii_case(proj_query)
            });
            let response = match found {
                Some(p) => match p.folder {
                    Some(folder) => {
                        let req = StartTaskRequest {
                            project_id: p.id.clone(),
                            repo_path: PathBuf::from(folder),
                            title: goal.chars().take(48).collect(),
                            goal: goal.to_owned(),
                            provider: p.provider.clone(),
                            model: p.model.clone(),
                            policy: WorktreePolicy::Supervised,
                            notify_channels: vec![channel.id().to_owned()],
                        };
                        match manager.start_task(req).await {
                            Ok(t) => tr!(
                                lang,
                                dev_tasks::REMOTE_STARTED,
                                id = t.id,
                                project = p.title
                            ),
                            Err(e) => {
                                tr!(lang, dev_tasks::REMOTE_START_FAILED, error = e.to_string())
                            }
                        }
                    }
                    None => tr!(lang, dev_tasks::REMOTE_PROJECT_NO_REPO, project = p.title),
                },
                None => tr!(
                    lang,
                    dev_tasks::REMOTE_PROJECT_NOT_FOUND,
                    query = proj_query
                ),
            };
            let _ = channel
                .send(OutboundMessage {
                    task_id: String::new(),
                    title: String::new(),
                    text: response,
                    voice_ogg: None,
                    actions: Vec::new(),
                })
                .await;
            return;
        }
    }

    // Otherwise route as a reply to the explicitly targeted task or the single blocked/active one.
    let target_id = if let Some(id) = reply_to_task {
        Some(id)
    } else {
        let tasks = manager.inbox().await;
        let blocked: Vec<_> = tasks
            .iter()
            .filter(|t| matches!(t.status, DevTaskStatus::NeedsInput(_)))
            .collect();
        if blocked.len() == 1 {
            Some(blocked[0].id.clone())
        } else {
            let active: Vec<_> = tasks.iter().filter(|t| t.status.is_active()).collect();
            (active.len() == 1).then(|| active[0].id.clone())
        }
    };

    if let Some(task_id) = target_id {
        let text = match manager.reply(&task_id, trimmed.to_owned()).await {
            Ok(_) => tr!(lang, dev_tasks::REMOTE_REPLY_SENT, id = task_id),
            Err(e) => tr!(lang, dev_tasks::REMOTE_REPLY_FAILED, error = e.to_string()),
        };
        let _ = channel
            .send(OutboundMessage {
                task_id,
                title: String::new(),
                text,
                voice_ogg: None,
                actions: Vec::new(),
            })
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use cs_server::channels::{AllowedSender, ChannelError, MessageRef};
    use cs_server::dev_tasks::{
        CodingWorker, InputKind, PendingInput, PermissionDecision, WorkerControl, WorkerError,
        WorkerEvent, WorkerLaunch, WorkerSession,
    };
    use std::path::Path;
    use std::process::Command;
    use std::time::Duration;
    use tempfile::TempDir;
    use tokio::sync::Mutex;

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .current_dir(dir)
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(args)
            .output()
            .expect("git");
        assert!(out.status.success());
    }

    fn temp_repo() -> TempDir {
        let d = TempDir::new().expect("repo");
        git(d.path(), &["init"]);
        git(d.path(), &["config", "user.name", "Alice"]);
        git(d.path(), &["config", "user.email", "alice@example.org"]);
        std::fs::write(d.path().join("main.rs"), "fn main() {}\n").expect("write");
        git(d.path(), &["add", "main.rs"]);
        git(d.path(), &["commit", "-m", "init"]);
        d
    }

    struct MockChannel {
        sent: Arc<Mutex<Vec<OutboundMessage>>>,
        inbound_rx: Mutex<Option<mpsc::Receiver<InboundEvent>>>,
    }

    #[async_trait]
    impl RemoteChannel for MockChannel {
        fn id(&self) -> &'static str {
            "telegram"
        }

        async fn send(&self, msg: OutboundMessage) -> Result<MessageRef, ChannelError> {
            self.sent.lock().await.push(msg);
            Ok(MessageRef {
                channel_id: "telegram".into(),
                external_id: "1".into(),
            })
        }

        async fn start_listener(&self, tx: mpsc::Sender<InboundEvent>, cancel: CancellationToken) {
            let mut rx = match self.inbound_rx.lock().await.take() {
                Some(r) => r,
                None => return,
            };
            loop {
                tokio::select! {
                    _ = cancel.cancelled() => break,
                    ev = rx.recv() => match ev {
                        Some(e) => { let _ = tx.send(e).await; }
                        None => break,
                    }
                }
            }
        }
    }

    struct OneShotControl(Arc<tokio::sync::Notify>);

    #[async_trait]
    impl WorkerControl for OneShotControl {
        async fn send_reply(&self, _text: String) -> Result<(), WorkerError> {
            self.0.notify_one();
            Ok(())
        }
        async fn answer_permission(
            &self,
            _request_id: String,
            _decision: PermissionDecision,
        ) -> Result<(), WorkerError> {
            self.0.notify_one();
            Ok(())
        }
        async fn cancel(&self) -> Result<(), WorkerError> {
            self.0.notify_one();
            Ok(())
        }
    }

    struct DemoWorker;

    #[async_trait]
    impl CodingWorker for DemoWorker {
        fn provider_id(&self) -> &'static str {
            "claude-cli"
        }
        async fn start(&self, _req: WorkerLaunch) -> Result<WorkerSession, WorkerError> {
            let (tx, rx) = mpsc::channel(8);
            let notify = Arc::new(tokio::sync::Notify::new());
            let ctrl = Arc::new(OneShotControl(Arc::clone(&notify)));
            tokio::spawn(async move {
                let _ = tx
                    .send(WorkerEvent::NeedsInput(PendingInput {
                        request_id: "p1".into(),
                        kind: InputKind::Permission {
                            tool: "Bash".into(),
                            detail: "cargo test".into(),
                        },
                        summary: "Run tests".into(),
                        created_at: 1,
                    }))
                    .await;
                notify.notified().await;
                let _ = tx
                    .send(WorkerEvent::Completed {
                        summary: "Tests green".into(),
                        session_id: Some("s1".into()),
                    })
                    .await;
            });
            Ok(WorkerSession {
                events: rx,
                control: ctrl,
            })
        }
    }

    #[tokio::test]
    async fn bridge_delivers_permission_and_accepts_remote_approval() {
        let data = TempDir::new().expect("data");
        let repo = temp_repo();
        let manager = Arc::new(DevTaskManager::new(
            data.path(),
            vec![Arc::new(DemoWorker)],
            Some(2),
        ));
        let sent = Arc::new(Mutex::new(Vec::new()));
        let (in_tx, in_rx) = mpsc::channel(8);
        let channel: Arc<dyn RemoteChannel> = Arc::new(MockChannel {
            sent: Arc::clone(&sent),
            inbound_rx: Mutex::new(Some(in_rx)),
        });

        let bridge = RemoteBridge {
            channel,
            guard: ChannelGuard::new(vec![AllowedSender {
                channel_id: "telegram".into(),
                user_id: "42".into(),
                chat_id: Some("100".into()),
            }]),
            manager: Arc::clone(&manager),
            projects: None,
            transcriber: None,
            synthesizer: None,
            lang: None,
        }
        .start();

        let task = manager
            .start_task(StartTaskRequest {
                project_id: "p1".into(),
                repo_path: repo.path().to_path_buf(),
                title: "Fix build".into(),
                goal: "Run and fix tests".into(),
                provider: "claude-cli".into(),
                model: None,
                policy: WorktreePolicy::Supervised,
                notify_channels: vec!["telegram".into()],
            })
            .await
            .expect("start");

        // Wait for NeedsInput outbound message.
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if sent.lock().await.iter().any(|m| !m.actions.is_empty()) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("needs_input sent");

        // Unauthorized sender must be ignored; authorized click unlocks completion.
        in_tx
            .send(InboundEvent {
                channel_id: "telegram".into(),
                sender_user_id: "intruder".into(),
                chat_id: Some("100".into()),
                reply_to_task: Some(task.id.clone()),
                payload: InboundPayload::ActionClick {
                    task_id: task.id.clone(),
                    action_id: "allow:p1".into(),
                },
            })
            .await
            .expect("send intruder");

        in_tx
            .send(InboundEvent {
                channel_id: "telegram".into(),
                sender_user_id: "42".into(),
                chat_id: Some("100".into()),
                reply_to_task: Some(task.id.clone()),
                payload: InboundPayload::ActionClick {
                    task_id: task.id.clone(),
                    action_id: "allow:p1".into(),
                },
            })
            .await
            .expect("send allowed");

        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if sent
                    .lock()
                    .await
                    .iter()
                    .any(|m| m.text.contains("Tests green"))
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("done sent");

        bridge.stop();
    }
}
