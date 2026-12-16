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

//! Bidirectional Telegram Bot channel over outbound HTTPS long-polling.
//!
//! Requires no open inbound port: outgoing `getUpdates` long-polling receives
//! user text messages, Ogg/Opus voice notes, and inline keyboard approval
//! clicks, while `sendMessage` and `sendVoice` deliver task notifications.
//! Bot tokens and message contents are never logged.

use async_trait::async_trait;
use cs_server::channels::{
    ChannelError, InboundEvent, InboundPayload, MessageRef, OutboundMessage, RemoteChannel,
};
use reqwest::multipart::{Form, Part};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const DEFAULT_API_BASE: &str = "https://api.telegram.org";
const DEFAULT_POLL_TIMEOUT_SECS: u64 = 25;
const ERROR_BACKOFF: Duration = Duration::from_secs(3);
const MAX_VOICE_BYTES: usize = 10 * 1024 * 1024;
const MAX_CALLBACK_BYTES: usize = 64;

/// Configuration for a [`TelegramChannel`].
#[derive(Clone)]
pub struct TelegramConfig {
    pub bot_token: String,
    pub chat_id: String,
    /// Override for tests; defaults to `https://api.telegram.org`.
    pub api_base: Option<String>,
    pub poll_timeout_secs: Option<u64>,
}

/// Telegram Bot client implementing [`RemoteChannel`].
pub struct TelegramChannel {
    client: reqwest::Client,
    api_base: String,
    bot_token: String,
    chat_id: String,
    poll_timeout_secs: u64,
}

impl TelegramChannel {
    pub fn new(config: TelegramConfig) -> Result<Self, ChannelError> {
        let token = config.bot_token.trim().to_owned();
        let chat_id = config.chat_id.trim().to_owned();
        if token.is_empty() || chat_id.is_empty() {
            return Err(ChannelError::NotConfigured("telegram".into()));
        }
        let poll_timeout_secs = config
            .poll_timeout_secs
            .unwrap_or(DEFAULT_POLL_TIMEOUT_SECS)
            .clamp(1, 50);
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(poll_timeout_secs + 15))
            .build()
            .map_err(|e| ChannelError::Transport(e.to_string()))?;
        let api_base = config
            .api_base
            .unwrap_or_else(|| DEFAULT_API_BASE.to_owned())
            .trim_end_matches('/')
            .to_owned();
        Ok(Self {
            client,
            api_base,
            bot_token: token,
            chat_id,
            poll_timeout_secs,
        })
    }

    fn endpoint(&self, method: &str) -> String {
        format!("{}/bot{}/{method}", self.api_base, self.bot_token)
    }

    fn file_url(&self, file_path: &str) -> String {
        format!(
            "{}/file/bot{}/{}",
            self.api_base,
            self.bot_token,
            file_path.trim_start_matches('/')
        )
    }

    async fn download_voice(&self, file_id: &str) -> Option<Vec<u8>> {
        let resp = self
            .client
            .post(self.endpoint("getFile"))
            .json(&json!({ "file_id": file_id }))
            .send()
            .await
            .ok()?;
        let body: Value = resp.json().await.ok()?;
        let file_path = body.pointer("/result/file_path")?.as_str()?;
        let file_resp = self
            .client
            .get(self.file_url(file_path))
            .send()
            .await
            .ok()?;
        if !file_resp.status().is_success() {
            return None;
        }
        if file_resp
            .content_length()
            .is_some_and(|n| n as usize > MAX_VOICE_BYTES)
        {
            return None;
        }
        let bytes = file_resp.bytes().await.ok()?;
        if bytes.len() > MAX_VOICE_BYTES {
            return None;
        }
        Some(bytes.to_vec())
    }

    async fn ack_callback(&self, callback_query_id: &str) {
        let _ = self
            .client
            .post(self.endpoint("answerCallbackQuery"))
            .json(&json!({ "callback_query_id": callback_query_id }))
            .send()
            .await;
    }

    async fn send_voice_ogg(&self, ogg: Vec<u8>) -> Result<(), ChannelError> {
        let part = Part::bytes(ogg)
            .file_name("summary.ogg")
            .mime_str("audio/ogg")
            .map_err(|e| ChannelError::Transport(e.to_string()))?;
        let form = Form::new()
            .text("chat_id", self.chat_id.clone())
            .part("voice", part);
        let resp = self
            .client
            .post(self.endpoint("sendVoice"))
            .multipart(form)
            .send()
            .await
            .map_err(|e| ChannelError::Transport(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(ChannelError::Transport(format!(
                "telegram sendVoice HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }
}

fn encode_callback_data(task_id: &str, action_id: &str) -> String {
    let raw = format!("{task_id}|{action_id}");
    if raw.len() <= MAX_CALLBACK_BYTES {
        raw
    } else {
        raw.chars().take(MAX_CALLBACK_BYTES).collect()
    }
}

fn decode_callback_data(data: &str) -> Option<(String, String)> {
    let (task_id, action_id) = data.split_once('|')?;
    if task_id.is_empty() || action_id.is_empty() {
        return None;
    }
    Some((task_id.to_owned(), action_id.to_owned()))
}

fn id_to_string(v: &Value) -> Option<String> {
    v.as_i64()
        .map(|n| n.to_string())
        .or_else(|| v.as_u64().map(|n| n.to_string()))
        .or_else(|| v.as_str().map(str::to_owned))
}

#[async_trait]
impl RemoteChannel for TelegramChannel {
    fn id(&self) -> &'static str {
        "telegram"
    }

    async fn send(&self, msg: OutboundMessage) -> Result<MessageRef, ChannelError> {
        let full_text = if msg.title.is_empty() {
            msg.text.clone()
        } else {
            format!("{}\n\n{}", msg.title, msg.text)
        };
        let mut payload = json!({
            "chat_id": self.chat_id,
            "text": full_text,
        });
        if !msg.actions.is_empty() {
            let row: Vec<Value> = msg
                .actions
                .iter()
                .map(|a| {
                    json!({
                        "text": a.label,
                        "callback_data": encode_callback_data(&msg.task_id, &a.id),
                    })
                })
                .collect();
            payload["reply_markup"] = json!({ "inline_keyboard": [row] });
        }

        let resp = self
            .client
            .post(self.endpoint("sendMessage"))
            .json(&payload)
            .send()
            .await
            .map_err(|e| ChannelError::Transport(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(ChannelError::Transport(format!(
                "telegram sendMessage HTTP {}",
                resp.status()
            )));
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| ChannelError::Transport(e.to_string()))?;
        if body.get("ok").and_then(Value::as_bool) == Some(false) {
            let desc = body
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("telegram API error");
            return Err(ChannelError::Transport(desc.to_owned()));
        }

        if let Some(ogg) = msg.voice_ogg
            && !ogg.is_empty()
            && let Err(err) = self.send_voice_ogg(ogg).await
        {
            log::warn!("telegram: voice attachment failed: {err}");
        }

        let external_id = body
            .pointer("/result/message_id")
            .and_then(id_to_string)
            .unwrap_or_default();
        Ok(MessageRef {
            channel_id: "telegram".to_owned(),
            external_id,
        })
    }

    async fn start_listener(&self, tx: mpsc::Sender<InboundEvent>, cancel: CancellationToken) {
        let mut offset: i64 = 0;
        while !cancel.is_cancelled() {
            let req = self
                .client
                .post(self.endpoint("getUpdates"))
                .json(&json!({
                    "offset": offset,
                    "timeout": self.poll_timeout_secs,
                    "allowed_updates": ["message", "callback_query"],
                }))
                .send();

            let resp = tokio::select! {
                _ = cancel.cancelled() => break,
                r = req => r,
            };

            let body: Value = match resp {
                Ok(r) if r.status().is_success() => match r.json().await {
                    Ok(v) => v,
                    Err(_) => {
                        tokio::select! {
                            _ = cancel.cancelled() => break,
                            _ = tokio::time::sleep(ERROR_BACKOFF) => continue,
                        }
                    }
                },
                _ => {
                    tokio::select! {
                        _ = cancel.cancelled() => break,
                        _ = tokio::time::sleep(ERROR_BACKOFF) => continue,
                    }
                }
            };

            let Some(updates) = body.get("result").and_then(Value::as_array) else {
                continue;
            };
            for upd in updates {
                if let Some(uid) = upd.get("update_id").and_then(Value::as_i64) {
                    offset = offset.max(uid + 1);
                }

                if let Some(cb) = upd.get("callback_query") {
                    if let Some(cb_id) = cb.get("id").and_then(Value::as_str) {
                        self.ack_callback(cb_id).await;
                    }
                    let Some(sender_user_id) = cb.pointer("/from/id").and_then(id_to_string) else {
                        continue;
                    };
                    let chat_id = cb.pointer("/message/chat/id").and_then(id_to_string);
                    let Some(data) = cb.get("data").and_then(Value::as_str) else {
                        continue;
                    };
                    let Some((task_id, action_id)) = decode_callback_data(data) else {
                        continue;
                    };
                    let event = InboundEvent {
                        channel_id: "telegram".to_owned(),
                        sender_user_id,
                        chat_id,
                        reply_to_task: Some(task_id.clone()),
                        payload: InboundPayload::ActionClick { task_id, action_id },
                    };
                    if tx.send(event).await.is_err() {
                        return;
                    }
                    continue;
                }

                if let Some(message) = upd.get("message") {
                    let Some(sender_user_id) = message.pointer("/from/id").and_then(id_to_string)
                    else {
                        continue;
                    };
                    let chat_id = message.pointer("/chat/id").and_then(id_to_string);
                    let payload = if let Some(text) = message.get("text").and_then(Value::as_str) {
                        InboundPayload::Text(text.to_owned())
                    } else if let Some(file_id) =
                        message.pointer("/voice/file_id").and_then(Value::as_str)
                    {
                        match self.download_voice(file_id).await {
                            Some(bytes) => InboundPayload::VoiceOgg(bytes),
                            None => continue,
                        }
                    } else {
                        continue;
                    };
                    let event = InboundEvent {
                        channel_id: "telegram".to_owned(),
                        sender_user_id,
                        chat_id,
                        reply_to_task: None,
                        payload,
                    };
                    if tx.send(event).await.is_err() {
                        return;
                    }
                }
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
    use axum::routing::{get, post};
    use cs_server::channels::ActionButton;
    use std::sync::Arc;
    use tokio::sync::Mutex;

    fn json_resp(v: Value) -> ([(axum::http::HeaderName, &'static str); 1], String) {
        ([(CONTENT_TYPE, "application/json")], v.to_string())
    }

    #[derive(Default)]
    struct FakeTelegramState {
        sent_messages: Vec<Value>,
        voice_uploads: usize,
        acked_callbacks: Vec<String>,
        updates_served: bool,
    }

    async fn spawn_fake_telegram(state: Arc<Mutex<FakeTelegramState>>) -> String {
        let app = Router::new()
            .route(
                "/botTESTTOKEN/sendMessage",
                post(
                    |State(s): State<Arc<Mutex<FakeTelegramState>>>, raw: String| async move {
                        if let Ok(body) = serde_json::from_str::<Value>(&raw) {
                            s.lock().await.sent_messages.push(body);
                        }
                        json_resp(json!({ "ok": true, "result": { "message_id": 101 } }))
                    },
                ),
            )
            .route(
                "/botTESTTOKEN/sendVoice",
                post(
                    |State(s): State<Arc<Mutex<FakeTelegramState>>>| async move {
                        s.lock().await.voice_uploads += 1;
                        json_resp(json!({ "ok": true, "result": { "message_id": 102 } }))
                    },
                ),
            )
            .route(
                "/botTESTTOKEN/getUpdates",
                post(
                    |State(s): State<Arc<Mutex<FakeTelegramState>>>| async move {
                        let mut guard = s.lock().await;
                        if !guard.updates_served {
                            guard.updates_served = true;
                            json_resp(json!({
                                "ok": true,
                                "result": [
                                    {
                                        "update_id": 1,
                                        "callback_query": {
                                            "id": "cb-1",
                                            "from": { "id": 777 },
                                            "message": { "chat": { "id": 888 } },
                                            "data": "t1|allow:req1"
                                        }
                                    },
                                    {
                                        "update_id": 2,
                                        "message": {
                                            "from": { "id": 777 },
                                            "chat": { "id": 888 },
                                            "voice": { "file_id": "v1" }
                                        }
                                    }
                                ]
                            }))
                        } else {
                            drop(guard);
                            tokio::time::sleep(Duration::from_millis(50)).await;
                            json_resp(json!({ "ok": true, "result": [] }))
                        }
                    },
                ),
            )
            .route(
                "/botTESTTOKEN/answerCallbackQuery",
                post(
                    |State(s): State<Arc<Mutex<FakeTelegramState>>>, raw: String| async move {
                        if let Ok(body) = serde_json::from_str::<Value>(&raw)
                            && let Some(id) = body.get("callback_query_id").and_then(Value::as_str)
                        {
                            s.lock().await.acked_callbacks.push(id.to_owned());
                        }
                        json_resp(json!({ "ok": true }))
                    },
                ),
            )
            .route(
                "/botTESTTOKEN/getFile",
                post(|| async {
                    json_resp(json!({ "ok": true, "result": { "file_path": "voice/v1.ogg" } }))
                }),
            )
            .route(
                "/file/botTESTTOKEN/voice/v1.ogg",
                get(|| async { vec![0x4f_u8, 0x67, 0x67, 0x53] }),
            )
            .with_state(state);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn telegram_sends_buttons_voice_and_receives_updates() {
        let state = Arc::new(Mutex::new(FakeTelegramState::default()));
        let base = spawn_fake_telegram(Arc::clone(&state)).await;
        let ch = Arc::new(
            TelegramChannel::new(TelegramConfig {
                bot_token: "TESTTOKEN".into(),
                chat_id: "888".into(),
                api_base: Some(base),
                poll_timeout_secs: Some(1),
            })
            .expect("channel"),
        );

        let msg_ref = ch
            .send(OutboundMessage {
                task_id: "t1".into(),
                title: "Build API".into(),
                text: "Approve cargo test?".into(),
                voice_ogg: Some(vec![1, 2, 3, 4]),
                actions: vec![ActionButton {
                    id: "allow:req1".into(),
                    label: "Allow once".into(),
                }],
            })
            .await
            .expect("send");
        assert_eq!(msg_ref.external_id, "101");

        {
            let s = state.lock().await;
            assert_eq!(s.sent_messages.len(), 1);
            assert_eq!(s.voice_uploads, 1);
            assert_eq!(
                s.sent_messages[0]["reply_markup"]["inline_keyboard"][0][0]["callback_data"],
                "t1|allow:req1"
            );
        }

        let (tx, mut rx) = mpsc::channel(8);
        let cancel = CancellationToken::new();
        let ch_bg = Arc::clone(&ch);
        let cancel_bg = cancel.clone();
        let handle = tokio::spawn(async move {
            ch_bg.start_listener(tx, cancel_bg).await;
        });

        let ev1 = tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .expect("timeout ev1")
            .expect("ev1");
        assert_eq!(
            ev1.payload,
            InboundPayload::ActionClick {
                task_id: "t1".into(),
                action_id: "allow:req1".into(),
            }
        );

        let ev2 = tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .expect("timeout ev2")
            .expect("ev2");
        assert_eq!(
            ev2.payload,
            InboundPayload::VoiceOgg(vec![0x4f, 0x67, 0x67, 0x53])
        );

        cancel.cancel();
        let _ = handle.await;
        assert_eq!(state.lock().await.acked_callbacks, vec!["cb-1".to_owned()]);
    }
}
