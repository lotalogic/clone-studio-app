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

//! Bidirectional Discord Bot channel over outbound Gateway WebSocket + REST.
//!
//! Creates a dedicated Discord thread per development task (falling back to
//! channel messages in DMs), renders approval buttons via Message Components,
//! uploads optional Ogg/Opus voice summaries, and listens for user replies,
//! audio attachments, and button clicks with zero open inbound ports.
//! Bot tokens and message contents are never logged.

use async_trait::async_trait;
use cs_server::channels::{
    ChannelError, InboundEvent, InboundPayload, MessageRef, OutboundMessage, RemoteChannel,
};
use futures_util::{SinkExt, StreamExt};
use reqwest::multipart::{Form, Part};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::{Mutex, mpsc};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_util::sync::CancellationToken;

pub(super) const DEFAULT_API_BASE: &str = "https://discord.com/api/v10";
const DEFAULT_GATEWAY_URL: &str = "wss://gateway.discord.gg/?v=10&encoding=json";
// GUILDS (1<<0) | GUILD_MESSAGES (1<<9) | DIRECT_MESSAGES (1<<12) | MESSAGE_CONTENT (1<<15)
const GATEWAY_INTENTS: u64 = (1 << 0) | (1 << 9) | (1 << 12) | (1 << 15);
const RECONNECT_BACKOFF: Duration = Duration::from_secs(4);
const MAX_VOICE_BYTES: usize = 10 * 1024 * 1024;
const MAX_CUSTOM_ID_LEN: usize = 100;

/// Configuration for a [`DiscordChannel`].
#[derive(Clone)]
pub struct DiscordConfig {
    pub bot_token: String,
    pub channel_id: String,
    pub api_base: Option<String>,
    pub gateway_url: Option<String>,
}

/// Discord Bot client implementing [`RemoteChannel`].
pub struct DiscordChannel {
    client: reqwest::Client,
    api_base: String,
    gateway_url: String,
    bot_token: String,
    channel_id: String,
    /// `task_id -> thread_channel_id`
    task_threads: Mutex<HashMap<String, String>>,
    /// `thread_channel_id -> task_id`
    thread_tasks: Mutex<HashMap<String, String>>,
}

impl DiscordChannel {
    pub fn new(config: DiscordConfig) -> Result<Self, ChannelError> {
        let token = config.bot_token.trim().to_owned();
        let channel_id = config.channel_id.trim().to_owned();
        if token.is_empty() || channel_id.is_empty() {
            return Err(ChannelError::NotConfigured("discord".into()));
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| ChannelError::Transport(e.to_string()))?;
        let api_base = config
            .api_base
            .unwrap_or_else(|| DEFAULT_API_BASE.to_owned())
            .trim_end_matches('/')
            .to_owned();
        let gateway_url = config
            .gateway_url
            .unwrap_or_else(|| DEFAULT_GATEWAY_URL.to_owned());
        Ok(Self {
            client,
            api_base,
            gateway_url,
            bot_token: token,
            channel_id,
            task_threads: Mutex::new(HashMap::new()),
            thread_tasks: Mutex::new(HashMap::new()),
        })
    }

    fn auth_header(&self) -> String {
        format!("Bot {}", self.bot_token)
    }

    /// Resolves or creates a dedicated thread for `task_id`, falling back to `self.channel_id`.
    async fn target_channel_for(&self, task_id: &str, title: &str) -> String {
        if task_id.is_empty() {
            return self.channel_id.clone();
        }
        if let Some(existing) = self.task_threads.lock().await.get(task_id).cloned() {
            return existing;
        }
        let thread_name: String = if title.trim().is_empty() {
            format!("task-{task_id}")
        } else {
            title.trim().chars().take(90).collect()
        };
        let url = format!("{}/channels/{}/threads", self.api_base, self.channel_id);
        let resp = self
            .client
            .post(&url)
            .header("Authorization", self.auth_header())
            .json(&json!({
                "name": thread_name,
                "type": 11,
                "auto_archive_duration": 1440,
            }))
            .send()
            .await;

        if let Ok(r) = resp
            && r.status().is_success()
            && let Ok(body) = r.json::<Value>().await
            && let Some(tid) = body.get("id").and_then(Value::as_str)
        {
            let tid = tid.to_owned();
            self.task_threads
                .lock()
                .await
                .insert(task_id.to_owned(), tid.clone());
            self.thread_tasks
                .lock()
                .await
                .insert(tid.clone(), task_id.to_owned());
            return tid;
        }
        self.channel_id.clone()
    }

    async fn ack_interaction(&self, interaction_id: &str, interaction_token: &str) {
        let url = format!(
            "{}/interactions/{interaction_id}/{interaction_token}/callback",
            self.api_base
        );
        let _ = self
            .client
            .post(&url)
            .json(&json!({ "type": 6 }))
            .send()
            .await;
    }

    async fn download_audio(&self, url: &str) -> Option<Vec<u8>> {
        let parsed = url::Url::parse(url).ok()?;
        let host = parsed.host_str()?;
        let allowed_host = host == "cdn.discordapp.com"
            || host == "media.discordapp.net"
            || host == "127.0.0.1"
            || host == "localhost";
        if !allowed_host {
            return None;
        }
        let resp = self.client.get(url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        if resp
            .content_length()
            .is_some_and(|n| n as usize > MAX_VOICE_BYTES)
        {
            return None;
        }
        let bytes = resp.bytes().await.ok()?;
        (bytes.len() <= MAX_VOICE_BYTES).then(|| bytes.to_vec())
    }

    async fn handle_dispatch(
        &self,
        event_name: &str,
        data: &Value,
        tx: &mpsc::Sender<InboundEvent>,
    ) {
        match event_name {
            "MESSAGE_CREATE" => {
                if data
                    .pointer("/author/bot")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    return;
                }
                let Some(sender_user_id) = data
                    .pointer("/author/id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                else {
                    return;
                };
                let raw_channel_id = data
                    .get("channel_id")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let reply_to_task = self.thread_tasks.lock().await.get(raw_channel_id).cloned();
                // Map child thread replies back to the configured parent channel id for ChannelGuard.
                let chat_id = if reply_to_task.is_some() {
                    Some(self.channel_id.clone())
                } else if !raw_channel_id.is_empty() {
                    Some(raw_channel_id.to_owned())
                } else {
                    None
                };

                let payload = if let Some(att) = data
                    .get("attachments")
                    .and_then(Value::as_array)
                    .and_then(|arr| {
                        arr.iter().find(|a| {
                            a.get("content_type")
                                .and_then(Value::as_str)
                                .is_some_and(|ct| ct.starts_with("audio/"))
                        })
                    })
                    && let Some(url) = att.get("url").and_then(Value::as_str)
                    && let Some(bytes) = self.download_audio(url).await
                {
                    InboundPayload::VoiceOgg(bytes)
                } else if let Some(text) = data
                    .get("content")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                {
                    InboundPayload::Text(text.to_owned())
                } else {
                    return;
                };

                let _ = tx
                    .send(InboundEvent {
                        channel_id: "discord".to_owned(),
                        sender_user_id,
                        chat_id,
                        reply_to_task,
                        payload,
                    })
                    .await;
            }
            "INTERACTION_CREATE" => {
                if data.get("type").and_then(Value::as_u64) != Some(3) {
                    return;
                }
                if let (Some(id), Some(tok)) = (
                    data.get("id").and_then(Value::as_str),
                    data.get("token").and_then(Value::as_str),
                ) {
                    self.ack_interaction(id, tok).await;
                }
                let Some(sender_user_id) = data
                    .pointer("/member/user/id")
                    .or_else(|| data.pointer("/user/id"))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                else {
                    return;
                };
                let raw_channel_id = data
                    .get("channel_id")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let is_thread = self.thread_tasks.lock().await.contains_key(raw_channel_id);
                let chat_id = if is_thread {
                    Some(self.channel_id.clone())
                } else if !raw_channel_id.is_empty() {
                    Some(raw_channel_id.to_owned())
                } else {
                    None
                };
                let Some(custom_id) = data.pointer("/data/custom_id").and_then(Value::as_str)
                else {
                    return;
                };
                let Some((task_id, action_id)) = decode_custom_id(custom_id) else {
                    return;
                };
                let _ = tx
                    .send(InboundEvent {
                        channel_id: "discord".to_owned(),
                        sender_user_id,
                        chat_id,
                        reply_to_task: Some(task_id.clone()),
                        payload: InboundPayload::ActionClick { task_id, action_id },
                    })
                    .await;
            }
            _ => {}
        }
    }
}

fn encode_custom_id(task_id: &str, action_id: &str) -> String {
    let raw = format!("{task_id}|{action_id}");
    if raw.len() <= MAX_CUSTOM_ID_LEN {
        raw
    } else {
        raw.chars().take(MAX_CUSTOM_ID_LEN).collect()
    }
}

fn decode_custom_id(data: &str) -> Option<(String, String)> {
    let (task_id, action_id) = data.split_once('|')?;
    if task_id.is_empty() || action_id.is_empty() {
        return None;
    }
    Some((task_id.to_owned(), action_id.to_owned()))
}

fn button_style(action_id: &str) -> u8 {
    if action_id.starts_with("allow:") {
        3 // Success (green)
    } else if action_id.starts_with("deny:") || action_id == "cancel" {
        4 // Danger (red)
    } else {
        2 // Secondary (grey)
    }
}

fn build_message_payload(msg: &OutboundMessage) -> Value {
    let mut payload = if msg.title.is_empty() {
        json!({ "content": msg.text })
    } else {
        json!({
            "embeds": [{
                "title": msg.title,
                "description": msg.text,
            }]
        })
    };
    if !msg.actions.is_empty() {
        let buttons: Vec<Value> = msg
            .actions
            .iter()
            .take(5)
            .map(|a| {
                json!({
                    "type": 2,
                    "style": button_style(&a.id),
                    "label": a.label,
                    "custom_id": encode_custom_id(&msg.task_id, &a.id),
                })
            })
            .collect();
        payload["components"] = json!([{
            "type": 1,
            "components": buttons,
        }]);
    }
    payload
}

#[async_trait]
impl RemoteChannel for DiscordChannel {
    fn id(&self) -> &'static str {
        "discord"
    }

    async fn send(&self, msg: OutboundMessage) -> Result<MessageRef, ChannelError> {
        let target = self.target_channel_for(&msg.task_id, &msg.title).await;
        let url = format!("{}/channels/{target}/messages", self.api_base);
        let payload = build_message_payload(&msg);

        let resp = if let Some(ogg) = msg.voice_ogg.filter(|b| !b.is_empty()) {
            let part = Part::bytes(ogg)
                .file_name("summary.ogg")
                .mime_str("audio/ogg")
                .map_err(|e| ChannelError::Transport(e.to_string()))?;
            let form = Form::new()
                .text("payload_json", payload.to_string())
                .part("files[0]", part);
            self.client
                .post(&url)
                .header("Authorization", self.auth_header())
                .multipart(form)
                .send()
                .await
                .map_err(|e| ChannelError::Transport(e.to_string()))?
        } else {
            self.client
                .post(&url)
                .header("Authorization", self.auth_header())
                .json(&payload)
                .send()
                .await
                .map_err(|e| ChannelError::Transport(e.to_string()))?
        };

        if !resp.status().is_success() {
            return Err(ChannelError::Transport(format!(
                "discord send HTTP {}",
                resp.status()
            )));
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| ChannelError::Transport(e.to_string()))?;
        let external_id = body
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        Ok(MessageRef {
            channel_id: "discord".to_owned(),
            external_id,
        })
    }

    async fn start_listener(&self, tx: mpsc::Sender<InboundEvent>, cancel: CancellationToken) {
        while !cancel.is_cancelled() {
            let connect_res = tokio::select! {
                _ = cancel.cancelled() => break,
                r = tokio_tungstenite::connect_async(&self.gateway_url) => r,
            };
            let (ws_stream, _) = match connect_res {
                Ok(pair) => pair,
                Err(_) => {
                    tokio::select! {
                        _ = cancel.cancelled() => break,
                        _ = tokio::time::sleep(RECONNECT_BACKOFF) => continue,
                    }
                }
            };

            let (mut write, mut read) = ws_stream.split();
            let mut seq: Option<u64> = None;
            let mut hb_interval = tokio::time::interval(Duration::from_secs(45));
            hb_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut identified = false;

            loop {
                tokio::select! {
                    _ = cancel.cancelled() => {
                        let _ = write.close().await;
                        return;
                    }
                    _ = hb_interval.tick(), if identified => {
                        let hb = json!({ "op": 1, "d": seq });
                        if write.send(WsMessage::Text(hb.to_string().into())).await.is_err() {
                            break;
                        }
                    }
                    msg = read.next() => {
                        let Some(Ok(WsMessage::Text(txt))) = msg else {
                            break;
                        };
                        let Ok(frame) = serde_json::from_str::<Value>(&txt) else {
                            continue;
                        };
                        if let Some(s) = frame.get("s").and_then(Value::as_u64) {
                            seq = Some(s);
                        }
                        match frame.get("op").and_then(Value::as_u64) {
                            Some(10) => {
                                let ms = frame
                                    .pointer("/d/heartbeat_interval")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(41_250)
                                    .max(5_000);
                                hb_interval = tokio::time::interval(Duration::from_millis(ms));
                                hb_interval.set_missed_tick_behavior(
                                    tokio::time::MissedTickBehavior::Delay,
                                );
                                let identify = json!({
                                    "op": 2,
                                    "d": {
                                        "token": self.bot_token,
                                        "intents": GATEWAY_INTENTS,
                                        "properties": {
                                            "os": std::env::consts::OS,
                                            "browser": "clone-studio",
                                            "device": "clone-studio",
                                        }
                                    }
                                });
                                if write
                                    .send(WsMessage::Text(identify.to_string().into()))
                                    .await
                                    .is_err()
                                {
                                    break;
                                }
                                identified = true;
                            }
                            Some(1) => {
                                let hb = json!({ "op": 1, "d": seq });
                                if write.send(WsMessage::Text(hb.to_string().into())).await.is_err() {
                                    break;
                                }
                            }
                            Some(0) => {
                                if let (Some(t), Some(d)) = (
                                    frame.get("t").and_then(Value::as_str),
                                    frame.get("d"),
                                ) {
                                    self.handle_dispatch(t, d, &tx).await;
                                }
                            }
                            Some(7 | 9) => break,
                            _ => {}
                        }
                    }
                }
            }

            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = tokio::time::sleep(RECONNECT_BACKOFF) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::extract::State;
    use axum::http::header::CONTENT_TYPE;
    use axum::routing::post;
    use cs_server::channels::ActionButton;
    use std::sync::Arc;

    fn json_resp(v: Value) -> ([(axum::http::HeaderName, &'static str); 1], String) {
        ([(CONTENT_TYPE, "application/json")], v.to_string())
    }

    #[derive(Default)]
    struct FakeDiscord {
        threads_created: usize,
        messages_posted: Vec<String>,
        acked_interactions: Vec<String>,
    }

    #[tokio::test]
    async fn discord_creates_thread_posts_buttons_and_dispatches_events() {
        let state = Arc::new(Mutex::new(FakeDiscord::default()));
        let app = Router::new()
            .route(
                "/channels/chan-1/threads",
                post(|State(s): State<Arc<Mutex<FakeDiscord>>>| async move {
                    s.lock().await.threads_created += 1;
                    json_resp(json!({ "id": "thread-99" }))
                }),
            )
            .route(
                "/channels/thread-99/messages",
                post(
                    |State(s): State<Arc<Mutex<FakeDiscord>>>, body: axum::body::Bytes| async move {
                        let text = String::from_utf8_lossy(&body).into_owned();
                        s.lock().await.messages_posted.push(text);
                        json_resp(json!({ "id": "msg-500" }))
                    },
                ),
            )
            .route(
                "/interactions/int-1/tok-1/callback",
                post(|State(s): State<Arc<Mutex<FakeDiscord>>>| async move {
                    s.lock().await.acked_interactions.push("int-1".into());
                    json_resp(json!({}))
                }),
            )
            .with_state(Arc::clone(&state));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let ch = DiscordChannel::new(DiscordConfig {
            bot_token: "DISCORD_TEST_TOKEN".into(),
            channel_id: "chan-1".into(),
            api_base: Some(format!("http://{addr}")),
            gateway_url: None,
        })
        .expect("channel");

        let sent = ch
            .send(OutboundMessage {
                task_id: "t1".into(),
                title: "Refactor auth".into(),
                text: "Approve cargo test?".into(),
                voice_ogg: Some(vec![0x4f, 0x67, 0x67, 0x53]),
                actions: vec![ActionButton {
                    id: "allow:req1".into(),
                    label: "Allow once".into(),
                }],
            })
            .await
            .expect("send");
        assert_eq!(sent.external_id, "msg-500");

        {
            let s = state.lock().await;
            assert_eq!(s.threads_created, 1);
            assert_eq!(s.messages_posted.len(), 1);
            assert!(s.messages_posted[0].contains("t1|allow:req1"));
            assert!(s.messages_posted[0].contains("summary.ogg"));
        }

        // Dispatch a thread reply + button click and verify normalization.
        let (tx, mut rx) = mpsc::channel(8);
        ch.handle_dispatch(
            "MESSAGE_CREATE",
            &json!({
                "author": { "id": "user-7", "bot": false },
                "channel_id": "thread-99",
                "content": "please add a unit test"
            }),
            &tx,
        )
        .await;
        let ev1 = rx.recv().await.expect("msg");
        assert_eq!(ev1.chat_id.as_deref(), Some("chan-1"));
        assert_eq!(ev1.reply_to_task.as_deref(), Some("t1"));
        assert_eq!(
            ev1.payload,
            InboundPayload::Text("please add a unit test".into())
        );

        ch.handle_dispatch(
            "INTERACTION_CREATE",
            &json!({
                "id": "int-1",
                "token": "tok-1",
                "type": 3,
                "channel_id": "thread-99",
                "member": { "user": { "id": "user-7" } },
                "data": { "custom_id": "t1|allow:req1" }
            }),
            &tx,
        )
        .await;
        let ev2 = rx.recv().await.expect("click");
        assert_eq!(
            ev2.payload,
            InboundPayload::ActionClick {
                task_id: "t1".into(),
                action_id: "allow:req1".into(),
            }
        );
        assert_eq!(state.lock().await.acked_interactions, vec!["int-1"]);
    }
}
