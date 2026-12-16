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

//! `send_voice_message` over the app (cs-server
//! `workflows/voice_message.rs`): the speech generated with one of the
//! user's voices, and the timed sequence on the page shown in place of the
//! assistant view that records it as a voice note and sends it.
//!
//! The page gets no microphone: its virtual one (`page_mic.js`, injected in
//! the main frame of every page view, unarmed) is armed here for one take,
//! only from the workflow's sending step, which needs the user's click on
//! the trusted confirm ([`Consent`]). The sequence: the page and the
//! conversation checked again; the speech handed to the page in base64
//! chunks; the record control (pinned when the workflow started) pressed;
//! the page's request for the microphone awaited; the speech's end
//! awaited; the send control that appeared since the press found
//! (`find_new`: the words the model gave, else [`SEND_WORDS`]) and
//! pressed; the microphone disarmed. Any failure after the press presses
//! the cancel control that appeared ([`CANCEL_WORDS`]) when there is
//! exactly one, else leaves the recording to the user, and says which.
//!
//! *As a file* ([`run_file`], the user's other button, or the only one
//! when the page has no record control): the audio as an attached file
//! (Ogg/Opus made by the web engine's encoder in the app's own webview,
//! `audio_encode`, else WAV; a file from disk as it is), armed in the
//! page's hook for one offer, then offered as a user would: dropped on the
//! composer (hit-tested), else pasted into it, else set on the page's own
//! file input that takes audio (never a native picker). The preview's send
//! control (named send, never a toggle, exactly one) pressed, and the same
//! sent / unknown check: the preview gone or one more item.
//!
//! One log line per send: the site, the form, the length and the voice's
//! id; never the text nor the conversation's name.

use async_trait::async_trait;
use base64::Engine as _;
use cs_lang::Lang;
use cs_lang::texts::app_voice_message as m;
use cs_server::workflows::voice_message::{
    Form, MessageTarget, MessageVoice, NotSent, Sent, VoiceMessageHost,
};
use cs_server::{ApiError, ApiResult, stage::Consent};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tokio_util::sync::CancellationToken;

use crate::clips::Source;
use crate::commands::{self, blocking};
use crate::page;
use crate::state::AppState;

/// What a send control is called, in the interface languages (a pattern
/// for `find_new`, matched against controls that appeared while
/// recording): "Send", "Envoyer"…
pub static SEND_WORDS: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| control_words(cs_lang::lex::web_controls::SEND));
/// What a control that discards the recording is called.
pub static CANCEL_WORDS: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| control_words(cs_lang::lex::web_controls::DISCARD));

/// What closes a preview: a discard control, or a notice's close.
pub static CLOSE_WORDS: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!(
        "{}|{}",
        control_words(cs_lang::lex::web_controls::DISCARD),
        control_words(cs_lang::lex::web_controls::CLOSE)
    )
});

/// What a recorder's pause or resume control is called (never pressed).
pub static PAUSE_WORDS: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| control_words(cs_lang::lex::web_controls::PAUSE));

/// A control's stems in every language, as the page's pattern reads them
/// ("send|envoy|enviar|…": a case-insensitive "contains one of them").
fn control_words(c: cs_lang::Concept) -> String {
    cs_lang::raw_forms_everywhere(c).join("|")
}

/// Base64 sent per evaluation (bytes of 16-bit samples before encoding).
const CHUNK_BYTES: usize = 192_000;
/// The page asks for the microphone within this after the press.
const REQUEST_WAIT: Duration = Duration::from_secs(4);
/// Kept after the speech ends, before send: the page's recorder gets its
/// last buffers.
const TAIL: Duration = Duration::from_millis(600);
/// The page's timer must leave 0:00 within this long of the start.
const TIMER_START: Duration = Duration::from_millis(2000);
/// The page's timer and the audio's length may differ by this much (the
/// timer shows whole seconds; the tail is recorded too).
const LENGTH_SLACK: f64 = 1.5;
/// After send, the page shows it went within this long (an upload takes
/// a moment).
const REST_WAIT: Duration = Duration::from_secs(10);

/// A file offered: the site shows its preview within this long.
const PREVIEW_WAIT: Duration = Duration::from_secs(8);
/// Bytes per evaluation of a file handed to the page (before base64).
const FILE_CHUNK_BYTES: usize = 192_000;
/// A file larger than this is not attached.
const MAX_ATTACH_BYTES: usize = cs_server::workflows::voice_message::MAX_DOCUMENT_BYTES as usize;

/// A stream that ends this soon after the click's release: the recorder
/// records only while pressed.
const EARLY_STOP: Duration = Duration::from_millis(700);

/// Arms the page's microphone with `samples` for one take.
async fn arm(
    ops: &dyn PageOps,
    samples: &[f32],
    rate: u32,
    stop: &CancellationToken,
    lang: Lang,
) -> Result<(), String> {
    let secs = samples.len() as f64 / f64::from(rate.max(1));
    let armed = ops
        .mic(json!({"op": "arm", "rate": rate, "samples": samples.len(),
               "timeout_secs": secs.ceil() as u64 + 60}))
        .await
        .map_err(|e| e.message)?;
    if armed["ok"] != true {
        return Err(t(lang, m::MIC_NOT_READY));
    }
    for (at, b64) in chunks(samples) {
        let r = if stop.is_cancelled() {
            None
        } else {
            Some(ops.mic(json!({"op": "chunk", "at": at, "b64": b64})).await)
        };
        if !r
            .as_ref()
            .is_some_and(|r| r.as_ref().is_ok_and(|r| r["ok"] == true))
        {
            let _ = ops.mic(json!({"op": "disarm"})).await;
            return Err(t(
                lang,
                if stop.is_cancelled() {
                    m::CANCELLED
                } else {
                    m::NOT_HANDED
                },
            ));
        }
    }
    Ok(())
}

/// The recorder's state just before release or send (held recorders).
async fn state_before_send(ops: &dyn PageOps, pin: &str) -> Value {
    recorder(ops, pin).await.unwrap_or_default()
}

/// After send: any one sign that it went, within [`REST_WAIT`] (an upload
/// takes a moment): the recording UI gone (no send, cancel nor timer left),
/// the composer's text box back when recording had hidden it, or one more
/// item in the conversation. Which one, or what was seen, is logged.
async fn went(ops: &dyn PageOps, pin: &str, during: &Value, items_before: u64) -> bool {
    let had_ui =
        during["send"].as_array().is_some_and(|a| !a.is_empty()) || during["timer"].is_u64();
    let box_hidden = during["composer"] == false;
    let record_hidden = during["record_back"] == false;
    let by = Instant::now() + REST_WAIT;
    let mut last = Value::Null;
    loop {
        if let Some(r) = recorder(ops, pin).await {
            let ui_gone = had_ui
                && r["send"].as_array().is_none_or(Vec::is_empty)
                && r["cancel"].as_array().is_none_or(Vec::is_empty)
                && r["timer"].is_null();
            let box_back = box_hidden && r["composer"] == true;
            let more = r["items"].as_u64().unwrap_or(0) > items_before;
            let record_back = record_hidden && r["record_back"] == true;
            if ui_gone || box_back || more || record_back {
                log::info!(
                    "voice message: sent (seen: {})",
                    [
                        (ui_gone, "the recording UI gone"),
                        (box_back, "the text box back"),
                        (more, "one more item"),
                        (record_back, "the record control back"),
                    ]
                    .iter()
                    .filter(|(b, _)| *b)
                    .map(|(_, w)| *w)
                    .collect::<Vec<_>>()
                    .join(", ")
                );
                return true;
            }
            last = r;
        }
        if Instant::now() > by {
            log::warn!(
                "voice message: sent state unknown after {} s (send {}, cancel {}, timer {}, text box {}, items {} then {})",
                REST_WAIT.as_secs(),
                last["send"].as_array().map_or(0, Vec::len),
                last["cancel"].as_array().map_or(0, Vec::len),
                last["timer"],
                last["composer"],
                items_before,
                last["items"]
            );
            return false;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// The recorder's state in the composer region (`page_controls.js`
/// `recorder_state`): send and cancel controls, the timer, the record
/// control back.
async fn recorder(ops: &dyn PageOps, pin: &str) -> Option<Value> {
    ops.controls(json!({
        "action": "recorder_state",
        "pin": pin,
        "send": SEND_WORDS.as_str(),
        "cancel": CANCEL_WORDS.as_str(),
        "pause": PAUSE_WORDS.as_str(),
    }))
    .await
    .ok()
    .filter(|r| r["status"] == "recorder")
}

/// After a click on the record control, no recording within this long: the
/// control is held instead (a recorder that records only while pressed).
const CLICK_PROBE: Duration = Duration::from_millis(1200);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct AppVoiceMessages {
    pub app: AppHandle,
    /// When the app started: a voice created since was cloned in this
    /// session.
    started_unix: u64,
    dir: PathBuf,
    /// The message generated last, and its voice.
    wav: Mutex<Option<(PathBuf, String)>>,
    /// That file is one of the Generate list's (sent as it is): never
    /// deleted here.
    kept: std::sync::atomic::AtomicBool,
    /// A file from disk being sent: its original, attached as it is when
    /// sent as a file.
    original: Mutex<Option<PathBuf>>,
    /// The composer's text taken as a message's words
    /// (`params::ComposerDraft`): emptied from the composer before the
    /// record control is looked for, if it is still there.
    draft_taken: Mutex<Option<String>>,
}

impl AppVoiceMessages {
    pub fn new(app: &AppHandle, data_dir: &std::path::Path) -> Self {
        // What an earlier run left (a take, a message never sent).
        let dir = data_dir.join("cache").join("voice-message");
        let n = sweep_dir(&dir, LEFTOVER_AGE);
        if n > 0 {
            log::info!("voice message: {n} leftover files removed at launch");
        }
        Self {
            app: app.clone(),
            started_unix: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            dir: data_dir.join("cache").join("voice-message"),
            wav: Mutex::new(None),
            kept: std::sync::atomic::AtomicBool::new(false),
            original: Mutex::new(None),
            draft_taken: Mutex::new(None),
        }
    }

    /// The text waiting in the composer of the discussion shown, kept as
    /// taken (the composer is emptied before the message is recorded).
    pub async fn take_draft(&self) -> Option<String> {
        let pages = page::AppPages {
            app: self.app.clone(),
        };
        let text = pages.composer(false).await;
        if let Some(t) = &text {
            log::info!(
                "voice message: the composer's draft taken as the words ({} characters)",
                t.chars().count()
            );
        }
        *lock(&self.draft_taken) = text.clone();
        text
    }

    async fn lang(&self) -> Lang {
        let s = self.app.state::<AppState>().settings.lock().await.clone();
        Lang::from_code(&crate::assistant::language_of(&s))
    }

    /// The file to attach: a file from disk as it is; speech made here as
    /// Ogg/Opus by the web engine's encoder, else WAV.
    async fn attachment(&self, clip: cs_audio::Clip, lang: Lang) -> Result<AudioFile, String> {
        let failed = |why: String| cs_lang::tr!(lang, app_voice_message::FILE_NOT_MADE, why = why);
        let original = lock(&self.original).clone();
        if let Some(path) = original {
            return self.attach_original(path, lang).await;
        }
        let e = crate::audio_encode::encode(
            &crate::audio_encode::MainView(self.app.clone()),
            &clip.samples,
            clip.sample_rate,
        )
        .await
        .map_err(failed)?;
        Ok(AudioFile {
            bytes: e.bytes,
            name: format!(
                "{}.{}",
                t(lang, cs_lang::texts::voice_message::ATTACHMENT_NAME),
                e.ext
            ),
            mime: e.mime.to_string(),
        })
    }
}

impl AppVoiceMessages {
    /// [`VoiceMessageHost::target`]'s work; its failures carry the
    /// model's English (logged, and read by the model when it started the
    /// message) and, for the two found by the page's evidence, the user's.
    async fn find_target(
        &self,
        lang: Lang,
        record: Option<&str>,
        chat: Option<&str>,
    ) -> ApiResult<MessageTarget> {
        let url = page::voice_message_page(&self.app)?;
        // The draft taken as the words still in the composer: emptied, so
        // the site shows its record control again (and the text is not
        // sent twice).
        let taken = lock(&self.draft_taken).take();
        if let Some(taken) = taken {
            let pages = page::AppPages {
                app: self.app.clone(),
            };
            if pages.composer(false).await.as_deref() == Some(taken.trim()) {
                pages.composer(true).await;
            }
        }
        // Not given: the page's record control and the open conversation's
        // header, found by generic evidence (`page_controls.js`
        // `find_compose`); exactly one record control, or nothing.
        // The composer's text box: where a file is dropped or pasted.
        let compose =
            page::host_controls_hidden_ok(&self.app, json!({"action": "find_compose"})).await?;
        let found_box = compose["box"].as_str().map(str::to_string);
        let (found_record, found_chat) = if record.is_none() {
            let r = &compose;
            match (r["status"].as_str(), r["record"].as_str()) {
                (Some("found_compose"), Some(id)) => {
                    (Some(id.to_string()), r["chat"].as_str().map(str::to_string))
                }
                // A conversation with no record control: only the file
                // can go.
                (Some("not_found"), _) if found_box.is_some() => {
                    log::info!("voice message: no record control; a file can still be attached");
                    (None, None)
                }
                (status, _) => {
                    // Counts only: what the page showed of a composer.
                    log::info!(
                        "voice message: record control not found ({}: {} text boxes, {} buttons, {} named, {} trailing)",
                        status.unwrap_or("?"),
                        r["boxes"].as_u64().unwrap_or(0),
                        r["buttons"].as_u64().unwrap_or(0),
                        r["candidates"].as_u64().unwrap_or(0),
                        r["trailing"].as_u64().unwrap_or(0)
                    );
                    return Err(if status == Some("no_composer") {
                        ApiError::invalid(cs_lang::mt!(voice_message::NO_CONVERSATION))
                            .with_user(t(lang, m::NO_CONVERSATION_SHOWN))
                    } else {
                        ApiError::invalid(cs_lang::mt!(voice_message::NO_RECORD_CONTROL))
                            .with_user(t(lang, m::NO_RECORD_SHOWN))
                    });
                }
            }
        } else {
            (None, None)
        };
        let record = record.or(found_record.as_deref());
        let chat = chat.or(found_chat.as_deref());
        let record_pin = match record {
            None => String::new(),
            Some(record) => {
                let r = page::host_controls_hidden_ok(
                    &self.app,
                    json!({"action": "pin", "target": record, "actionable": true}),
                )
                .await?;
                match (r["status"].as_str(), r["pin"].as_str()) {
                    (Some("pinned"), Some(p)) => p.to_string(),
                    _ => {
                        return Err(ApiError::invalid(cs_lang::mt!(
                            voice_message::RECORD_CONTROL_STALE
                        )));
                    }
                }
            }
        };
        let box_pin = match &found_box {
            None => None,
            Some(id) => {
                let r = page::host_controls_hidden_ok(
                    &self.app,
                    json!({"action": "pin", "target": id}),
                )
                .await?;
                r["pin"].as_str().map(str::to_string)
            }
        };
        let (chat, chat_pin) = match chat {
            None => (None, None),
            Some(id) => {
                let r = page::host_controls_hidden_ok(
                    &self.app,
                    json!({"action": "pin", "target": id}),
                )
                .await?;
                match (r["status"].as_str(), r["pin"].as_str()) {
                    (Some("pinned"), Some(p)) => {
                        let name = cs_server::page::clean_title(r["text"].as_str().unwrap_or(""));
                        ((!name.is_empty()).then_some(name), Some(p.to_string()))
                    }
                    _ => {
                        return Err(ApiError::invalid(cs_lang::mt!(voice_message::CHAT_STALE)));
                    }
                }
            }
        };
        Ok(MessageTarget {
            site: page::site_of(&url),
            url: url.to_string(),
            chat,
            record_pin,
            chat_pin,
            box_pin,
        })
    }

    /// The user's own file, read as it is to be attached (audio or any
    /// document; its type by its extension).
    async fn attach_original(&self, path: PathBuf, lang: Lang) -> Result<AudioFile, String> {
        let failed = |why: String| cs_lang::tr!(lang, app_voice_message::FILE_NOT_MADE, why = why);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mime = mime_of(&name).unwrap_or_else(|| "application/octet-stream".into());
        let bytes = blocking(move || std::fs::read(&path))
            .await
            .map_err(|e| failed(e.to_string()))?
            .map_err(|e| failed(e.to_string()))?;
        Ok(AudioFile { bytes, name, mime })
    }
}

/// A message's files older than this are leftovers (a take or a message
/// never sent nor cancelled: the app was closed meanwhile).
const LEFTOVER_AGE: Duration = Duration::from_secs(3600);

/// Removes the files of `dir` last modified more than `max_age` ago; how
/// many. Blocking.
fn sweep_dir(dir: &std::path::Path, max_age: Duration) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let now = std::time::SystemTime::now();
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| {
            e.metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age > max_age)
        })
        .filter(|e| std::fs::remove_file(e.path()).is_ok())
        .count()
}

/// An audio file attached to a conversation.
#[derive(Debug, Clone)]
pub struct AudioFile {
    pub bytes: Vec<u8>,
    /// What the recipient sees as its name.
    pub name: String,
    pub mime: String,
}

/// The media type of an audio file, by its extension.
fn mime_of(name: &str) -> Option<String> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(
        match ext.as_str() {
            "ogg" | "oga" | "opus" => "audio/ogg",
            "mp3" => "audio/mpeg",
            "m4a" | "mp4" | "aac" => "audio/mp4",
            "wav" => "audio/wav",
            "flac" => "audio/flac",
            "webm" | "weba" => "audio/webm",
            "aif" | "aiff" => "audio/aiff",
            "caf" => "audio/x-caf",
            "3gp" => "audio/3gpp",
            // Documents, as a browser would type them when picked.
            "pdf" => "application/pdf",
            "txt" | "log" => "text/plain",
            "csv" => "text/csv",
            "json" => "application/json",
            "zip" => "application/zip",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "heic" => "image/heic",
            "mov" => "video/quicktime",
            "doc" => "application/msword",
            "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "xls" => "application/vnd.ms-excel",
            "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "ppt" => "application/vnd.ms-powerpoint",
            "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            "odt" => "application/vnd.oasis.opendocument.text",
            "rtf" => "application/rtf",
            _ => return None,
        }
        .to_string(),
    )
}

/// Plays the message generated last (the confirm step's Listen).
pub(crate) async fn play(app: &AppHandle) -> crate::error::Result<u64> {
    let host = app
        .try_state::<std::sync::Arc<AppVoiceMessages>>()
        .ok_or_else(|| crate::error::Error::Internal(cs_lang::mt!(voice_message::NONE)))?;
    let wav = lock(&host.wav).clone().map(|w| w.0).ok_or_else(|| {
        crate::error::Error::Internal(cs_lang::mt!(voice_message::NONE_GENERATED))
    })?;
    let clip = blocking(move || cs_audio::Clip::load_wav(&wav)).await??;
    let state = app.state::<AppState>();
    commands::play(&state, app, clip, Source::VoiceMessage).await
}

/// A text of the send's outcome.
fn t(lang: Lang, x: cs_lang::Text) -> String {
    cs_lang::text(lang, x, &[])
}

/// 16-bit little-endian samples, in base64 chunks of [`CHUNK_BYTES`].
fn chunks(samples: &[f32]) -> Vec<(usize, String)> {
    let per = CHUNK_BYTES / 2;
    samples
        .chunks(per)
        .enumerate()
        .map(|(i, c)| {
            let bytes: Vec<u8> = c
                .iter()
                .flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes())
                .collect();
            (
                i * per,
                base64::engine::general_purpose::STANDARD.encode(bytes),
            )
        })
        .collect()
}

/// "Envoie un vocal à Alice avec la voix d'Alice", read in code
/// (`cs_agent::voice_commands::voice_message_command`): `send_voice_message`
/// started with what was said. The workflow resolves the recipient itself
/// (the discussion open when the name fits its header, else opened by the
/// host, else asked with the discussions that fit), the voice (one of the
/// user's named so, else asked with the offer to clone it), then asks only
/// what is missing; the user still confirms on screen. Never left to the
/// brain for a recipient: `false` only without a stage.
pub async fn start_spoken(
    app: &AppHandle,
    text: &str,
    cmd: &cs_agent::voice_commands::VoiceMessageCommand,
) -> Result<bool, String> {
    let Some(h) = app.try_state::<crate::stage::StageHost>() else {
        return Ok(false);
    };
    let active_voice = app
        .try_state::<AppState>()
        .and_then(|s| s.active_voice.get())
        .map(|v| v.id);
    let args = spoken_args_with(cmd, active_voice.as_deref());
    let lang = {
        let s = app.state::<AppState>().settings.lock().await.clone();
        Lang::from_code(&crate::assistant::language_of(&s))
    };
    log::info!(
        "voice message: spoken start (recipient {}, voice {}, active voice {}, their voice {}, text {}, own {}, site {})",
        cmd.recipient.is_some(),
        cmd.voice.is_some(),
        active_voice.is_some(),
        cmd.their_voice,
        cmd.text.is_some(),
        cmd.own,
        cmd.site.is_some()
    );
    // The start is the user's own (a click origin), never rationed; its
    // words are this utterance's, never an earlier request's.
    h.workflows
        .start_for(
            "send_voice_message",
            &args,
            cs_server::workflows::Origin::Click,
            text,
        )
        .await
        .map(|_| true)
        .map_err(|e| e.shown(lang))
}

/// The workflow's arguments from the command: each value said, as said.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn spoken_args(
    cmd: &cs_agent::voice_commands::VoiceMessageCommand,
) -> serde_json::Map<String, serde_json::Value> {
    spoken_args_with(cmd, None)
}

/// [`spoken_args`], applying `active_voice_id` when the user selected a cloned
/// voice ("je veux utiliser la voix de John") and did not explicitly ask for
/// another voice or their own recorded voice.
pub(crate) fn spoken_args_with(
    cmd: &cs_agent::voice_commands::VoiceMessageCommand,
    active_voice_id: Option<&str>,
) -> serde_json::Map<String, serde_json::Value> {
    let mut args = serde_json::Map::new();
    let mut put = |k: &str, v: &Option<String>| {
        if let Some(v) = v {
            args.insert(k.into(), v.clone().into());
        }
    };
    put("to", &cmd.recipient);
    put("voice", &cmd.voice);
    put("text", &cmd.text);
    put("site", &cmd.site);
    let use_active =
        active_voice_id.filter(|_| cmd.voice.is_none() && !cmd.their_voice && !cmd.own_explicit);
    if let Some(id) = use_active {
        args.insert("voice".into(), id.into());
    } else if cmd.own {
        args.insert("own".into(), true.into());
    }
    if cmd.their_voice {
        args.insert("their_voice".into(), true.into());
    }
    args
}

#[async_trait]
impl VoiceMessageHost for AppVoiceMessages {
    async fn take_model_start(&self) -> ApiResult<()> {
        page::take_model_voice_message(&self.app)
    }
    async fn target(&self, record: Option<&str>, chat: Option<&str>) -> ApiResult<MessageTarget> {
        let lang = self.lang().await;
        self.find_target(lang, record, chat).await.map_err(|e| {
            log::info!(
                "voice message: the page's controls not taken: {}",
                e.message
            );
            // A user's step shows the failure: never the model's English.
            if e.user.is_some() {
                e
            } else {
                e.with_user(t(lang, m::PAGE_PROBLEM))
            }
        })
    }

    async fn voices(&self) -> Vec<MessageVoice> {
        let state = self.app.state::<AppState>();
        let mut voices = state.engine.list_voices().await;
        voices.sort_by_key(|v| std::cmp::Reverse(v.created_unix));
        voices
            .into_iter()
            .map(|v| MessageVoice {
                someone_else: matches!(
                    v.source,
                    Some(
                        cs_engine::ReferenceSource::Video(_) | cs_engine::ReferenceSource::File(_)
                    )
                ),
                model: Some(v.model),
                id: v.id,
                name: v.name,
            })
            .collect()
    }

    async fn session_voice(&self) -> Option<String> {
        let state = self.app.state::<AppState>();
        let voices = state.engine.list_voices().await;
        if let Some(active) = state.active_voice.get()
            && voices.iter().any(|v| v.id == active.id)
        {
            return Some(active.id);
        }
        voices
            .into_iter()
            .filter(|v| v.created_unix >= self.started_unix)
            .max_by_key(|v| v.created_unix)
            .map(|v| v.id)
    }

    async fn assistant_voice(&self) -> Option<String> {
        crate::voice_deletion::assistant_voice(&self.app).await
    }

    async fn generate(&self, voice_id: &str, text: &str) -> ApiResult<f64> {
        let state = self.app.state::<AppState>();
        let dir = self.dir.clone();
        blocking(move || std::fs::create_dir_all(&dir))
            .await
            .map_err(|e| ApiError::failed(e.to_string()))?
            .map_err(|e| ApiError::failed(e.to_string()))?;
        let wav = self.dir.join(format!("message-{}.wav", std::process::id()));
        let info = state
            .engine
            .generate_speech(voice_id, text, &wav, commands::speech_options(), &|_| {})
            .await
            .map_err(|e| ApiError::failed(e.to_string()))?;
        *lock(&self.wav) = Some((wav, voice_id.to_string()));
        *lock(&self.original) = None;
        self.kept.store(false, std::sync::atomic::Ordering::SeqCst);
        Ok(info.duration_secs)
    }

    async fn show_stage(&self, _on: bool) {
        // The stage's own attention decides (`page::set_attention`): its
        // steps bring it in front, the sending step gives the page back.
    }

    async fn send(
        &self,
        target: &MessageTarget,
        send_label: Option<&str>,
        form: Form,
        consent: &Consent,
        stop: CancellationToken,
    ) -> Result<Sent, NotSent> {
        // The user's click: the sends it covers (the workflow's list), no
        // other.
        let _clicked = consent;
        let lang = self.lang().await;
        let nothing = t(lang, m::NOTHING_SENT);
        let ops = AppPage {
            app: self.app.clone(),
        };
        // A document: the file as it is, never decoded.
        let document = lock(&self.wav)
            .is_none()
            .then(|| lock(&self.original).clone());
        if let Some(Some(path)) = document {
            if form != Form::File {
                return Err(NotSent::from(t(lang, m::GONE) + &nothing));
            }
            let file = self.attach_original(path, lang).await?;
            let sent = run_file(&ops, target, &file, 0.0, &stop, lang).await?;
            log::info!(
                "voice message: {} on {} (a document, {} bytes)",
                if sent.verified {
                    "sent"
                } else {
                    "send pressed, not verified"
                },
                target.site,
                file.bytes.len()
            );
            return Ok(sent);
        }
        let (wav, voice_id) = lock(&self.wav)
            .clone()
            .ok_or_else(|| t(lang, m::GONE) + &nothing)?;
        let clip = blocking(move || cs_audio::Clip::load_wav(&wav))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let secs = match form {
            Form::Voice => {
                run(
                    &ops,
                    target,
                    send_label,
                    &clip.samples,
                    clip.sample_rate,
                    &stop,
                    lang,
                )
                .await?
            }
            Form::File => {
                let secs = f64::from(clip.duration_secs());
                let file = self.attachment(clip, lang).await?;
                run_file(&ops, target, &file, secs, &stop, lang).await?
            }
        };
        log::info!(
            "voice message: {} on {} (form {}, {:.1} s, voice {voice_id})",
            if secs.verified {
                "sent"
            } else {
                "send pressed, not verified"
            },
            target.site,
            if form == Form::File { "file" } else { "voice" },
            secs.secs
        );
        Ok(secs)
    }

    async fn page_open(&self) -> bool {
        page::shown_url(&self.app).is_some()
    }

    async fn file_is_wav(&self) -> bool {
        !crate::audio_encode::opus_available(&crate::audio_encode::MainView(self.app.clone())).await
    }

    async fn discard(&self) {
        let taken = lock(&self.wav).take();
        let kept = self.kept.swap(false, std::sync::atomic::Ordering::SeqCst);
        if let Some((wav, _)) = taken
            && !kept
        {
            let _ = blocking(move || std::fs::remove_file(wav)).await;
        }
    }

    async fn use_generated(&self, id: &str) -> Option<(f64, MessageVoice, String)> {
        let state = self.app.state::<AppState>();
        let store = state.generated.clone();
        let list = blocking(move || store.list()).await.ok()?.ok()?;
        let clip = list.into_iter().find(|c| c.id == id)?;
        let wav = state.generated.wav_path(&clip.id)?;
        let someone_else = self
            .voices()
            .await
            .into_iter()
            .find(|v| v.id == clip.voice_id)
            .is_some_and(|v| v.someone_else);
        *lock(&self.wav) = Some((wav, clip.voice_id.clone()));
        *lock(&self.original) = None;
        self.kept.store(true, std::sync::atomic::Ordering::SeqCst);
        log::info!(
            "voice message: a generated audio to send ({:.1} s)",
            clip.duration_secs
        );
        Some((
            f64::from(clip.duration_secs),
            MessageVoice {
                id: clip.voice_id,
                name: clip.voice_name,
                someone_else,
                model: None,
            },
            clip.text,
        ))
    }

    async fn use_file(&self, path: &std::path::Path) -> Result<(f64, String), String> {
        use cs_server::workflows::voice_message::MAX_FILE_SECS;
        let lang = self.lang().await;
        let unreadable =
            |why: String| cs_lang::tr!(lang, voice_message::FILE_UNREADABLE, why = why);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !cs_server::workflows::browser::playable_name(&name) {
            return Err(unreadable(name));
        }
        let p = path.to_path_buf();
        let info = blocking(move || cs_engine::media::probe_audio_file(&p))
            .await
            .map_err(|e| unreadable(e.to_string()))?
            .map_err(|e| unreadable(e.to_string()))?;
        if info.duration_secs > MAX_FILE_SECS {
            return Err(cs_lang::tr!(
                lang,
                voice_message::FILE_TOO_LONG,
                secs = format!("{:.0}", info.duration_secs),
                max = format!("{MAX_FILE_SECS:.0}")
            ));
        }
        let dir = self.dir.clone();
        let wav = self
            .dir
            .join(format!("message-file-{}.wav", std::process::id()));
        let (p, out) = (path.to_path_buf(), wav.clone());
        // Decoded whole, mixed down to mono, written as it is: no trim, no
        // normalisation (the user's file is what goes).
        let secs = blocking(move || -> Result<f64, String> {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let d = cs_engine::media::decode_range(&p, 0.0, MAX_FILE_SECS)
                .map_err(|e| e.to_string())?;
            let clip = cs_audio::Clip::new(d.samples, d.sample_rate);
            let secs = f64::from(clip.duration_secs());
            clip.save_wav(&out).map_err(|e| e.to_string())?;
            Ok(secs)
        })
        .await
        .map_err(|e| unreadable(e.to_string()))?
        .map_err(unreadable)?;
        if secs < 0.3 {
            return Err(unreadable(name));
        }
        // The previous message's file, if it was ours.
        self.discard().await;
        *lock(&self.wav) = Some((wav, String::new()));
        *lock(&self.original) = Some(path.to_path_buf());
        self.kept.store(false, std::sync::atomic::Ordering::SeqCst);
        log::info!("voice message: an audio file to send ({secs:.1} s)");
        Ok((secs, name))
    }

    async fn use_own_take(&self) -> Result<f64, String> {
        let lang = self.lang().await;
        let state = self.app.state::<AppState>();
        let nothing = || cs_lang::tr!(lang, voice_message::OWN_TOO_SHORT);
        let clip = state
            .clips
            .get(crate::clips::Slot::Message)
            .ok_or_else(nothing)?;
        // Out of memory once it is a file; deleted with the message.
        state.clips.clear(crate::clips::Slot::Message);
        let secs = f64::from(clip.duration_secs());
        self.discard().await;
        let dir = self.dir.clone();
        let wav = self.dir.join(format!("own-{}.wav", std::process::id()));
        let out = wav.clone();
        blocking(move || -> Result<(), String> {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            clip.save_wav(&out).map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| e.to_string())??;
        *lock(&self.wav) = Some((wav, String::new()));
        *lock(&self.original) = None;
        self.kept.store(false, std::sync::atomic::Ordering::SeqCst);
        log::info!("voice message: the user's own take kept ({secs:.1} s)");
        Ok(secs)
    }

    async fn sweep(&self) {
        let dir = self.dir.clone();
        if let Ok(n) = blocking(move || sweep_dir(&dir, LEFTOVER_AGE)).await
            && n > 0
        {
            log::info!("voice message: {n} leftover files removed");
        }
    }

    async fn use_document(&self, path: &std::path::Path) -> Result<(u64, String), String> {
        use cs_server::workflows::voice_message::MAX_DOCUMENT_BYTES;
        let lang = self.lang().await;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let unreadable =
            |why: String| cs_lang::tr!(lang, voice_message::DOCUMENT_UNREADABLE, why = why);
        let p = path.to_path_buf();
        let meta = blocking(move || std::fs::metadata(&p))
            .await
            .map_err(|e| unreadable(e.to_string()))?
            .map_err(|e| unreadable(e.to_string()))?;
        if !meta.is_file() || meta.len() == 0 {
            return Err(unreadable(name));
        }
        if meta.len() > MAX_DOCUMENT_BYTES {
            let mb = |b: u64| format!("{:.0}", b as f64 / (1024.0 * 1024.0));
            return Err(cs_lang::tr!(
                lang,
                voice_message::FILE_TOO_BIG,
                size = mb(meta.len()),
                max = mb(MAX_DOCUMENT_BYTES)
            ));
        }
        // The previous message's file, if it was ours; nothing decoded.
        self.discard().await;
        *lock(&self.wav) = None;
        *lock(&self.original) = Some(path.to_path_buf());
        self.kept.store(false, std::sync::atomic::Ordering::SeqCst);
        log::info!("voice message: a document to send ({} bytes)", meta.len());
        Ok((meta.len(), name))
    }

    async fn open_site(&self, host: &str) -> ApiResult<()> {
        let shown =
            crate::page::shown_url(&self.app).map(|u| u.host_str().unwrap_or_default().to_string());
        if shown.as_deref() == Some(host) {
            return Ok(());
        }
        // The user's page, not the workflow's: it stays when the message is
        // sent, cancelled or fails (the next request is usually on the same
        // site); "close the page" and "cancel all" still close it.
        crate::page::open_kept(&self.app, &cs_server::messaging_sites::open_url(host))
            .await
            .map(|_| ())
    }
}

/// The page's side of a send, as [`run`] needs it.
#[async_trait]
pub trait PageOps: Send + Sync {
    /// The page's address now.
    fn url(&self) -> Option<String>;
    /// `page_controls.js` with these arguments.
    async fn controls(&self, args: Value) -> ApiResult<Value>;
    /// A message to the virtual microphone.
    async fn mic(&self, msg: Value) -> ApiResult<Value>;
}

struct AppPage {
    app: AppHandle,
}

#[async_trait]
impl PageOps for AppPage {
    fn url(&self) -> Option<String> {
        page::shown_url(&self.app).map(|u| u.to_string())
    }
    async fn controls(&self, args: Value) -> ApiResult<Value> {
        page::host_controls(&self.app, args).await
    }
    async fn mic(&self, msg: Value) -> ApiResult<Value> {
        page::mic_call(&self.app, msg).await
    }
}

/// The timed sequence, once the user clicked: the page and the
/// conversation checked again, the microphone armed with `samples`, record
/// pressed, the page's request awaited, the speech's end awaited, send
/// pressed, the microphone disarmed. The speech's length, or why not (the
/// recording discarded or left, said).
pub async fn run(
    ops: &dyn PageOps,
    target: &MessageTarget,
    send_label: Option<&str>,
    samples: &[f32],
    rate: u32,
    stop: &CancellationToken,
    lang: Lang,
) -> Result<Sent, NotSent> {
    // A recording that failed: the file can be offered (on a new click);
    // a cancel is never one.
    let rec = |why: String| NotSent {
        why,
        try_file: !stop.is_cancelled(),
    };
    let nothing = t(lang, m::NOTHING_SENT);
    let same_page = || ops.url().is_some_and(|u| u == target.url);
    if !same_page() {
        return Err(NotSent::from(t(lang, m::PAGE_CHANGED) + &nothing));
    }
    let same_chat = || async {
        match &target.chat_pin {
            None => true,
            Some(pin) => ops
                .controls(json!({"action": "pin_state", "pin": pin}))
                .await
                .is_ok_and(|r| r["status"] == "pinned"),
        }
    };
    if !same_chat().await {
        return Err(NotSent::from(t(lang, m::CHAT_CHANGED) + &nothing));
    }
    let secs = samples.len() as f64 / f64::from(rate.max(1));
    let (wav_peak, wav_rms) = signal_levels(samples);
    if wav_peak < 1e-4 {
        log::warn!(
            "voice message: refusing to send silent audio ({secs:.1} s, rate {rate}, peak {wav_peak:.5})"
        );
        return Err(rec(t(lang, m::NOT_HANDED) + &nothing));
    }
    let disarm = || async { ops.mic(json!({"op": "disarm"})).await.ok() };
    arm(ops, samples, rate, stop, lang)
        .await
        .map_err(|e| rec(e + &nothing))?;
    let _ = ops
        .controls(json!({"action": "mark", "pin": target.record_pin}))
        .await;
    // The conversation's items before: one more after send is a sign it went.
    let items_before = recorder(ops, &target.record_pin)
        .await
        .and_then(|r| r["items"].as_u64())
        .unwrap_or(0);
    let pressed = ops
        .controls(json!({"action": "click", "pin": target.record_pin}))
        .await;
    if !pressed
        .as_ref()
        .is_ok_and(|r| r["status"] == "click_dispatched")
    {
        disarm().await;
        return Err(rec(t(lang, m::RECORD_NOT_PRESSED) + &nothing));
    }
    // The page asks for its microphone: after a click (click to start), or
    // only while the control is held (press and hold): tried when nothing
    // asked within [`CLICK_PROBE`] of the click.
    let asked = Instant::now();
    let mut held = false;
    loop {
        let s = ops.mic(json!({"op": "status"})).await;
        if s.as_ref().is_ok_and(|s| s["used"] == true) {
            break;
        }
        if !held && asked.elapsed() > CLICK_PROBE {
            // Whatever the click opened, closed again (one control).
            if let Some(id) = find_one(ops, None, &CANCEL_WORDS).await {
                let _ = ops.controls(json!({"action": "click", "target": id})).await;
            }
            let down = ops
                .controls(json!({"action": "click", "pin": target.record_pin, "phase": "down"}))
                .await;
            held = down.as_ref().is_ok_and(|r| r["status"] == "press_held");
            log::info!("voice message: no recording after a click; held: {held}");
        }
        if asked.elapsed() > REQUEST_WAIT || stop.is_cancelled() {
            if held {
                let _ = ops
                    .controls(json!({"action": "click", "pin": target.record_pin, "phase": "up"}))
                    .await;
            }
            let left = abandon(ops, lang, &target.record_pin).await;
            return Err(rec(t(lang, m::MIC_NOT_ASKED) + &left));
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    // A recorder that records only while pressed: the click's release ended
    // the stream at once. Armed again, then the control is held.
    if !held {
        let by = Instant::now() + EARLY_STOP;
        while Instant::now() < by {
            let s = ops.mic(json!({"op": "status"})).await;
            if s.as_ref()
                .is_ok_and(|s| s["armed"] == false || s["track_ended"] == true)
            {
                log::info!("voice message: the recording stopped at the click's release; holding");
                disarm().await;
                if let Err(e) = arm(ops, samples, rate, stop, lang).await {
                    let left = abandon(ops, lang, &target.record_pin).await;
                    return Err(rec(e + &left));
                }
                let down = ops
                    .controls(json!({"action": "click", "pin": target.record_pin, "phase": "down"}))
                    .await;
                held = down.as_ref().is_ok_and(|r| r["status"] == "press_held");
                let asked = Instant::now();
                loop {
                    let s = ops.mic(json!({"op": "status"})).await;
                    if s.as_ref().is_ok_and(|s| s["used"] == true) {
                        break;
                    }
                    if !held || asked.elapsed() > REQUEST_WAIT || stop.is_cancelled() {
                        let _ = ops
                            .controls(
                                json!({"action": "click", "pin": target.record_pin, "phase": "up"}),
                            )
                            .await;
                        let left = abandon(ops, lang, &target.record_pin).await;
                        return Err(rec(t(lang, m::MIC_NOT_ASKED) + &left));
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    // The audio graph must run when the stream is handed over (a suspended
    // context feeds silence: the page records nothing).
    let running_by = Instant::now() + Duration::from_secs(1);
    loop {
        let s = ops.mic(json!({"op": "status"})).await;
        if s.as_ref()
            .is_ok_and(|s| s["ctx"] == "running" || s["ctx"].is_null())
        {
            break;
        }
        if Instant::now() > running_by {
            log::info!("voice message: the audio graph did not run");
            let left = abandon(ops, lang, &target.record_pin).await;
            return Err(rec(t(lang, m::MIC_NOT_READY) + &left));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // The page's own timer (an m:ss text in the composer), when it shows
    // one, must leave 0:00: a recorder that did not start records nothing.
    if !held {
        let by = Instant::now() + TIMER_START;
        loop {
            let r = recorder(ops, &target.record_pin).await;
            match r.as_ref().map(|r| r["timer"].as_u64()) {
                Some(Some(t)) if t > 0 => break,
                Some(None) | None if Instant::now() > by => break,
                Some(Some(_)) if Instant::now() > by => {
                    log::info!("voice message: the page's timer stayed at 0:00");
                    let left = abandon(ops, lang, &target.record_pin).await;
                    return Err(rec(t(lang, m::NOT_STARTED) + &left));
                }
                _ => {}
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    // The speech plays into the page's recorder.
    let until = Instant::now() + Duration::from_secs_f64(secs + 6.0);
    loop {
        if stop.is_cancelled() {
            let left = abandon(ops, lang, &target.record_pin).await;
            return Err(NotSent::from(t(lang, m::CANCELLED) + &left));
        }
        if !same_page() {
            let left = abandon(ops, lang, &target.record_pin).await;
            return Err(NotSent::from(t(lang, m::PAGE_CHANGED_RECORDING) + &left));
        }
        let s = ops.mic(json!({"op": "status"})).await;
        match s {
            Ok(s) if s["ended"] == true => break,
            Ok(s) if s["armed"] == false => {
                let left = abandon(ops, lang, &target.record_pin).await;
                return Err(rec(t(lang, m::MIC_STOPPED) + &left));
            }
            _ if Instant::now() > until => {
                let left = abandon(ops, lang, &target.record_pin).await;
                return Err(rec(t(lang, m::NOT_PLAYED) + &left));
            }
            _ => {}
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    tokio::time::sleep(TAIL).await;
    if held {
        // A held recorder sends on release.
        let during = state_before_send(ops, &target.record_pin).await;
        let up = ops
            .controls(json!({"action": "click", "pin": target.record_pin, "phase": "up"}))
            .await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let mic_final = disarm().await;
        log_audio_diag(wav_peak, wav_rms, rate, mic_final.as_ref());
        log::info!("voice message: released after holding ({secs:.1} s)");
        return if up.as_ref().is_ok_and(|r| r["status"] == "click_dispatched") {
            let verified = went(ops, &target.record_pin, &during, items_before).await;
            Ok(Sent { secs, verified })
        } else {
            Err(NotSent::from(t(lang, m::SEND_NOT_PRESSED)))
        };
    }
    if !same_chat().await || !same_page() {
        let left = abandon(ops, lang, &target.record_pin).await;
        return Err(NotSent::from(t(lang, m::CHAT_CHANGED_RECORDING) + &left));
    }
    // The send control: in the composer region, named send, never a
    // toggle (a "view once" switch), never cancel or pause; exactly one.
    let state = recorder(ops, &target.record_pin).await.unwrap_or_default();
    if let Some(timer) = state["timer"].as_u64()
        && (timer as f64 - secs).abs() > LENGTH_SLACK
    {
        log::info!("voice message: the page's timer says {timer} s for {secs:.1} s of audio");
        let left = abandon(ops, lang, &target.record_pin).await;
        return Err(rec(t(lang, m::LENGTH_MISMATCH) + &left));
    }
    let sends: Vec<String> = state["send"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let _ = send_label;
    let [send] = sends.as_slice() else {
        log::info!(
            "voice message: {} send controls ({} toggles beside)",
            sends.len(),
            state["toggles"].as_u64().unwrap_or(0)
        );
        let left = abandon(ops, lang, &target.record_pin).await;
        return Err(rec(t(lang, m::SEND_NOT_FOUND) + &left));
    };
    let sent = ops
        .controls(json!({"action": "click", "target": send}))
        .await;
    if !sent
        .as_ref()
        .is_ok_and(|r| r["status"] == "click_dispatched")
    {
        disarm().await;
        return Err(NotSent::from(t(lang, m::SEND_NOT_PRESSED)));
    }
    let verified = went(ops, &target.record_pin, &state, items_before).await;
    let mic_final = disarm().await;
    log_audio_diag(wav_peak, wav_rms, rate, mic_final.as_ref());
    Ok(Sent { secs, verified })
}

fn signal_levels(samples: &[f32]) -> (f32, f32) {
    if samples.is_empty() {
        return (0.0, 0.0);
    }
    let mut peak = 0.0f32;
    let mut sum_sq = 0.0f64;
    for &s in samples {
        let a = s.abs();
        if a > peak {
            peak = a;
        }
        sum_sq += f64::from(s) * f64::from(s);
    }
    let rms = (sum_sq / samples.len() as f64).sqrt() as f32;
    (peak, rms)
}

fn log_audio_diag(wav_peak: f32, wav_rms: f32, rate: u32, mic: Option<&Value>) {
    let peak = mic.and_then(|m| m["peak"].as_f64()).unwrap_or(-1.0);
    let page_peak = mic.and_then(|m| m["page_peak"].as_f64()).unwrap_or(-1.0);
    let page_nodes = mic.and_then(|m| m["page_nodes"].as_u64()).unwrap_or(0);
    let ctx = mic.and_then(|m| m["ctx"].as_str()).unwrap_or("?");
    let via = mic
        .and_then(|m| m["via"].as_array())
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default();
    let page_ctx = mic
        .and_then(|m| m["page_ctx"].as_array())
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default();
    let muted = mic
        .and_then(|m| m["track_muted"].as_bool())
        .unwrap_or(false);
    log::info!(
        "voice message: audio wav_peak={wav_peak:.3} wav_rms={wav_rms:.3} rate={rate} | mic peak={peak:.3} page_peak={page_peak:.3} page_nodes={page_nodes} ctx={ctx} via=[{via}] page_ctx=[{page_ctx}] muted={muted}"
    );
}

/// The one control that appeared since the record press and is named
/// as asked: the model's words first, else `words`.
async fn find_one(ops: &dyn PageOps, label: Option<&str>, words: &str) -> Option<String> {
    let mut tries = Vec::new();
    if let Some(l) = label.filter(|l| !l.trim().is_empty()) {
        tries.push(json!({"action": "find_new", "label": l}));
    }
    tries.push(json!({"action": "find_new", "pattern": words}));
    for args in tries {
        let Ok(r) = ops.controls(args).await else {
            continue;
        };
        if let Some([one]) = r["elements"].as_array().map(Vec::as_slice) {
            return one["id"].as_str().map(String::from);
        }
    }
    None
}

/// After the record press, on a failure: the recording is discarded
/// with the page's own control when exactly one appeared, else left to
/// the user; the microphone is disarmed. What became of it, to add to
/// the reason.
async fn abandon(ops: &dyn PageOps, lang: Lang, pin: &str) -> String {
    // The composer's cancel control (one, by name, never a toggle), else
    // the one cancel control that appeared since the press.
    let named = recorder(ops, pin)
        .await
        .and_then(|r| match r["cancel"].as_array() {
            Some(a) if a.len() == 1 => a[0].as_str().map(String::from),
            _ => None,
        });
    let cancel = match named {
        Some(id) => Some(id),
        None => find_one(ops, None, &CANCEL_WORDS).await,
    };
    let discarded = match cancel {
        Some(id) => ops
            .controls(json!({"action": "click", "target": id}))
            .await
            .is_ok_and(|r: Value| r["status"] == "click_dispatched"),
        None => false,
    };
    let _ = ops.mic(json!({"op": "disarm"})).await;
    log::info!(
        "voice message: not sent (recording {})",
        if discarded { "discarded" } else { "left" }
    );
    if discarded {
        t(lang, m::RECORDING_DELETED)
    } else {
        t(lang, m::RECORDING_LEFT)
    }
}

/// The preview's state (`page_controls.js` `preview_state`): the send and
/// close controls that appeared since `mark`, the conversation's items,
/// and whether `watch` is gone.
async fn preview(ops: &dyn PageOps, watch: Option<&str>) -> Option<Value> {
    ops.controls(json!({
        "action": "preview_state",
        "send": SEND_WORDS.as_str(),
        "cancel": CLOSE_WORDS.as_str(),
        "pause": PAUSE_WORDS.as_str(),
        "watch": watch,
    }))
    .await
    .ok()
    .filter(|r| r["status"] == "preview")
}

fn ids(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

/// A file offered that did not go: the preview closed with its one close
/// control when there is exactly one, else left to the user; the file
/// disarmed. What became of it, to add to the reason.
async fn close_preview(ops: &dyn PageOps, lang: Lang) -> String {
    let close = preview(ops, None).await.map(|r| ids(&r["cancel"]));
    let closed = match close.as_deref() {
        Some([one]) => ops
            .controls(json!({"action": "click", "target": one}))
            .await
            .is_ok_and(|r: Value| r["status"] == "click_dispatched"),
        _ => false,
    };
    let _ = ops.mic(json!({"op": "file_disarm"})).await;
    log::info!(
        "voice message: file not sent (preview {})",
        if closed { "closed" } else { "left" }
    );
    if closed {
        t(lang, m::PREVIEW_CLOSED)
    } else {
        t(lang, m::PREVIEW_LEFT)
    }
}

/// The audio as an attached file, once the user clicked: the page and the
/// conversation checked again, the file armed in the page's hook for one
/// offer, offered by a drop on the composer, else a paste into it, else
/// the page's own file input; the preview's one send control pressed; the
/// same sent / unknown check as a recording (the preview gone, or one more
/// item). Nothing is sent when no preview with one send control shows.
pub async fn run_file(
    ops: &dyn PageOps,
    target: &MessageTarget,
    file: &AudioFile,
    secs: f64,
    stop: &CancellationToken,
    lang: Lang,
) -> Result<Sent, NotSent> {
    let nothing = t(lang, m::NOTHING_SENT);
    let same_page = || ops.url().is_some_and(|u| u == target.url);
    let same_chat = || async {
        match &target.chat_pin {
            None => true,
            Some(pin) => ops
                .controls(json!({"action": "pin_state", "pin": pin}))
                .await
                .is_ok_and(|r| r["status"] == "pinned"),
        }
    };
    if !same_page() {
        return Err(NotSent::from(t(lang, m::PAGE_CHANGED) + &nothing));
    }
    if !same_chat().await {
        return Err(NotSent::from(t(lang, m::CHAT_CHANGED) + &nothing));
    }
    let Some(box_pin) = target.box_pin.as_deref() else {
        return Err(NotSent::from(t(lang, m::NO_BOX) + &nothing));
    };
    if file.bytes.is_empty() || file.bytes.len() > MAX_ATTACH_BYTES {
        return Err(NotSent::from(t(lang, m::FILE_NOT_HANDED) + &nothing));
    }
    let armed = ops
        .mic(
            json!({"op": "file_arm", "name": file.name, "type": file.mime,
               "size": file.bytes.len(), "timeout_secs": 120}),
        )
        .await;
    if !armed.is_ok_and(|r| r["ok"] == true) {
        let _ = ops.mic(json!({"op": "file_disarm"})).await;
        return Err(NotSent::from(t(lang, m::FILE_NOT_HANDED) + &nothing));
    }
    for (i, c) in file.bytes.chunks(FILE_CHUNK_BYTES).enumerate() {
        let b64 = base64::engine::general_purpose::STANDARD.encode(c);
        let ok = !stop.is_cancelled()
            && ops
                .mic(json!({"op": "file_chunk", "at": i * FILE_CHUNK_BYTES, "b64": b64}))
                .await
                .is_ok_and(|r| r["ok"] == true);
        if !ok {
            let _ = ops.mic(json!({"op": "file_disarm"})).await;
            let why = if stop.is_cancelled() {
                m::CANCELLED
            } else {
                m::FILE_NOT_HANDED
            };
            return Err(NotSent::from(t(lang, why) + &nothing));
        }
    }
    let _ = ops
        .controls(json!({"action": "mark", "pin": box_pin}))
        .await;
    let items_before = preview(ops, None)
        .await
        .and_then(|r| r["items"].as_u64())
        .unwrap_or(0);
    // A drop on the composer (its point hit-tested), else a paste into it,
    // else the page's own file input that takes audio.
    let mut offered = None;
    for how in ["drop", "paste", "input"] {
        let r = match how {
            "drop" => {
                let p = ops
                    .controls(json!({"action": "drop_point", "pin": box_pin}))
                    .await;
                match p {
                    Ok(p) if p["status"] == "point" => {
                        ops.mic(
                            json!({"op": "file_offer", "how": "drop", "x": p["x"], "y": p["y"]}),
                        )
                        .await
                    }
                    _ => continue,
                }
            }
            "paste" => {
                let f = ops
                    .controls(json!({"action": "focus_pin", "pin": box_pin}))
                    .await;
                if !f.is_ok_and(|f| f["status"] == "focused") {
                    continue;
                }
                ops.mic(json!({"op": "file_offer", "how": "paste"})).await
            }
            _ => ops.mic(json!({"op": "file_offer", "how": "input"})).await,
        };
        let status = r.ok().and_then(|r| r["status"].as_str().map(String::from));
        log::info!(
            "voice message: file offered by {how}: {}",
            status.as_deref().unwrap_or("?")
        );
        if matches!(status.as_deref(), Some("accepted" | "dropped" | "set")) {
            offered = Some(how);
            break;
        }
    }
    if offered.is_none() {
        let _ = ops.mic(json!({"op": "file_disarm"})).await;
        return Err(NotSent::from(t(lang, m::FILE_NOT_ACCEPTED) + &nothing));
    }
    // The preview and its one send control (never a toggle).
    let by = Instant::now() + PREVIEW_WAIT;
    let send = loop {
        if stop.is_cancelled() {
            let left = close_preview(ops, lang).await;
            return Err(NotSent::from(t(lang, m::CANCELLED) + &left));
        }
        if let Some(r) = preview(ops, None).await {
            let sends = ids(&r["send"]);
            match sends.as_slice() {
                [one] => break one.clone(),
                [] => {}
                more => {
                    log::info!(
                        "voice message: {} send controls in the preview ({} toggles)",
                        more.len(),
                        r["toggles"].as_u64().unwrap_or(0)
                    );
                    let left = close_preview(ops, lang).await;
                    return Err(NotSent::from(t(lang, m::PREVIEW_NOT_SHOWN) + &left));
                }
            }
        }
        if Instant::now() > by {
            let left = close_preview(ops, lang).await;
            return Err(NotSent::from(t(lang, m::PREVIEW_NOT_SHOWN) + &left));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    // Any caption stays empty: nothing is typed.
    if !same_page() || !same_chat().await {
        let left = close_preview(ops, lang).await;
        return Err(NotSent::from(t(lang, m::CHAT_CHANGED) + &left));
    }
    let pressed = ops
        .controls(json!({"action": "click", "target": send}))
        .await;
    if !pressed.is_ok_and(|r| r["status"] == "click_dispatched") {
        let left = close_preview(ops, lang).await;
        return Err(NotSent::from(t(lang, m::FILE_NOT_ACCEPTED) + &left));
    }
    let by = Instant::now() + REST_WAIT;
    let verified = loop {
        if let Some(r) = preview(ops, Some(&send)).await {
            let gone = r["gone"] == true;
            let more = r["items"].as_u64().unwrap_or(0) > items_before;
            if gone || more {
                log::info!(
                    "voice message: file sent (seen: {})",
                    match (gone, more) {
                        (true, true) => "the preview gone, one more item",
                        (true, false) => "the preview gone",
                        _ => "one more item",
                    }
                );
                break true;
            }
        }
        if Instant::now() > by {
            log::warn!(
                "voice message: file sent state unknown after {} s",
                REST_WAIT.as_secs()
            );
            break false;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    let _ = ops.mic(json!({"op": "file_disarm"})).await;
    log::info!(
        "voice message: file by {} on {} ({secs:.1} s, {} bytes)",
        offered.unwrap_or("?"),
        target.site,
        file.bytes.len()
    );
    Ok(Sent { secs, verified })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The spoken command, read in code, starts the workflow with what was
    /// said, whatever the page holds: with "Alice Taylor" open and a group
    /// named with Alice beside it, no question about who, the voice taken,
    /// only the text asked. Nothing here can leave it to the brain.
    #[tokio::test]
    async fn a_spoken_voice_message_reaches_the_text_with_the_open_discussion() {
        use cs_server::workflows::fake::FakeHost;
        use cs_server::workflows::voice_message::{Def, FakeMessages, MessageVoice};
        use std::sync::Arc;
        let name = cs_agent::voice_commands::NameMatcher::new("Nova", &[])
            .in_language(cs_agent::lang::PromptLanguage::French);
        for said in [
            "Nova, envoie un vocal à Alice avec la voix d'Alice.",
            "envoie un message vocal à Alyce avec la voix d’Alice",
            "Envoie à Alice un message vocal avec sa voix",
        ] {
            let cmd = cs_agent::voice_commands::voice_message_command(said, &name)
                .unwrap_or_else(|| panic!("{said}: not read"));
            let args = spoken_args(&cmd);
            assert!(args.contains_key("to"), "{said}: {args:?}");
            let host = Arc::new(FakeHost::default());
            *host.chats.lock().unwrap() = Some(vec![
                "Alice Taylor".into(),
                "Alice and Bob".into(),
                "Bob Miller".into(),
            ]);
            *host.open_chat.lock().unwrap() = Some("Alice Taylor".into());
            *host.voice_names.lock().unwrap() = vec!["Alice".into(), "Bob".into()];
            let msgs = Arc::new(FakeMessages {
                voices: vec![
                    MessageVoice {
                        id: "v-alice".into(),
                        name: "Alice".into(),
                        someone_else: false,
                        model: None,
                    },
                    MessageVoice {
                        id: "v-bob".into(),
                        name: "Bob".into(),
                        someone_else: false,
                        model: None,
                    },
                ],
                session: None,
                ..FakeMessages::default()
            });
            let stage = cs_server::stage::Stage::new("fr");
            let wf = cs_server::workflows::Workflows::with(
                stage,
                host.clone(),
                vec![Arc::new(Def::new(msgs.clone()))],
                Duration::from_secs(600),
            );
            wf.start_for(
                "send_voice_message",
                &args,
                cs_server::workflows::Origin::Click,
                said,
            )
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(80)).await;
            let s = wf.status().await.unwrap();
            assert_eq!(s["step"]["id"], "vm-text", "{said}: {s}");
            assert!(host.asked.lock().unwrap().is_empty(), "{said}");
            assert_eq!(s["values"]["voice"], "Alice", "{said}: {s}");
        }
    }

    /// With an active cloned voice ("John"), saying "envoie un message vocal
    /// whatsapp à Marie" or "envoie un vocal whatsapp à Marie" opens WhatsApp,
    /// opens Marie's discussion, uses John's voice (not recording own voice),
    /// asks for the message text, generates speech, and reaches confirm with
    /// the play control ready.
    #[tokio::test]
    async fn whatsapp_voice_message_uses_active_cloned_voice_and_asks_message() {
        use cs_server::workflows::fake::FakeHost;
        use cs_server::workflows::voice_message::{Def, FakeMessages, MessageVoice};
        use std::sync::Arc;
        let name = cs_agent::voice_commands::NameMatcher::new("Nova", &[])
            .in_language(cs_agent::lang::PromptLanguage::French);
        for said in [
            "envoie un message vocal whatsapp à Marie",
            "envoie un vocal whatsapp à Marie",
        ] {
            let cmd = cs_agent::voice_commands::voice_message_command(said, &name)
                .unwrap_or_else(|| panic!("{said}: not read"));
            let args = spoken_args_with(&cmd, Some("v-john"));
            assert_eq!(
                args.get("to").and_then(|v| v.as_str()),
                Some("Marie"),
                "{said}"
            );
            assert_eq!(
                args.get("site").and_then(|v| v.as_str()),
                Some("web.whatsapp.com"),
                "{said}"
            );
            assert_eq!(
                args.get("voice").and_then(|v| v.as_str()),
                Some("v-john"),
                "{said}"
            );
            assert!(args.get("own").is_none(), "{said}: {args:?}");

            let host = Arc::new(FakeHost::default());
            *host.chats.lock().unwrap() = Some(vec!["Marie".into(), "Paul".into()]);
            *host.voice_names.lock().unwrap() = vec!["John".into()];
            let msgs = Arc::new(FakeMessages {
                voices: vec![MessageVoice {
                    id: "v-john".into(),
                    name: "John".into(),
                    someone_else: true,
                    model: None,
                }],
                session: Some("v-john".into()),
                no_page: true,
                ..FakeMessages::default()
            });
            let stage = cs_server::stage::Stage::new("fr");
            let wf = cs_server::workflows::Workflows::with(
                stage,
                host.clone(),
                vec![Arc::new(Def::new(msgs.clone()))],
                Duration::from_secs(600),
            );
            wf.start_for(
                "send_voice_message",
                &args,
                cs_server::workflows::Origin::Click,
                said,
            )
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(80)).await;
            let s = wf.status().await.unwrap();
            assert_eq!(s["step"]["id"], "vm-text", "{said}: {s}");
            assert_eq!(s["values"]["voice"], "John", "{said}: {s}");
            assert!(
                msgs.calls()
                    .iter()
                    .any(|c| c == "open_site web.whatsapp.com"),
                "{said}: {:?}",
                msgs.calls()
            );
            // Provide the message text: generates speech and reaches confirm with player.
            let msg = serde_json::json!("Salut Marie, on se voit demain !");
            wf.answer_from_model(None, None, Some(&msg), None, None)
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(80)).await;
            let s = wf.status().await.unwrap();
            assert_eq!(s["step"]["id"], "vm-confirm", "{said}: {s}");
            assert!(
                msgs.calls()
                    .iter()
                    .any(|c| c == "generate v-john Salut Marie, on se voit demain !"),
                "{said}: {:?}",
                msgs.calls()
            );
        }
    }

    #[test]
    fn leftovers_older_than_the_age_are_swept_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("cs-vm-sweep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("own-1.wav"), b"x").unwrap();
        std::fs::write(dir.join("message-1.wav"), b"x").unwrap();
        // Nothing is old yet.
        assert_eq!(sweep_dir(&dir, Duration::from_secs(3600)), 0);
        std::thread::sleep(Duration::from_millis(20));
        // Every file older than the age, never a folder.
        assert_eq!(sweep_dir(&dir, Duration::from_millis(5)), 2);
        assert!(dir.join("sub").is_dir());
        assert_eq!(sweep_dir(&dir.join("missing"), Duration::ZERO), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A page with a recorder: the press asks for the microphone (unless
    /// `deaf`), the speech plays in real time, a Send control appears
    /// (unless `no_send`) and a Delete one.
    #[derive(Default)]
    struct FakePage {
        calls: Mutex<Vec<(String, Instant)>>,
        pressed: Mutex<Option<Instant>>,
        secs: Mutex<f64>,
        deaf: bool,
        no_send: bool,
        moves_while_recording: bool,
        chat_changed: bool,
        /// A view-once toggle beside send (never to be pressed).
        toggle: bool,
        /// The page's timer: shown, and stuck at 0:00.
        timer: bool,
        stuck: bool,
        /// Send pressed: the composer at rest again (unless `no_rest`).
        no_rest: bool,
        sent: Mutex<bool>,
    }

    impl FakePage {
        fn log(&self, s: String) {
            lock(&self.calls).push((s, Instant::now()));
        }
        fn names(&self) -> Vec<String> {
            lock(&self.calls).iter().map(|c| c.0.clone()).collect()
        }
        fn at(&self, name: &str) -> Option<Instant> {
            lock(&self.calls).iter().find(|c| c.0 == name).map(|c| c.1)
        }
    }

    #[async_trait]
    impl PageOps for FakePage {
        fn url(&self) -> Option<String> {
            let moved = self.moves_while_recording && lock(&self.pressed).is_some();
            Some(
                if moved {
                    "https://chat.example/other"
                } else {
                    "https://chat.example/"
                }
                .into(),
            )
        }
        async fn controls(&self, args: Value) -> ApiResult<Value> {
            let a = args["action"].as_str().unwrap_or("").to_string();
            match a.as_str() {
                "pin_state" => {
                    self.log("pin_state".into());
                    Ok(json!({"status": if self.chat_changed { "stale_target" } else { "pinned" }}))
                }
                "mark" => {
                    self.log("mark".into());
                    Ok(json!({"status": "marked"}))
                }
                "click" => {
                    let what = args["pin"]
                        .as_str()
                        .or(args["target"].as_str())
                        .unwrap_or("");
                    self.log(format!("click {what}"));
                    if what == "pin-rec" {
                        *lock(&self.pressed) = Some(Instant::now());
                    }
                    if what == "send-1" {
                        *lock(&self.sent) = true;
                    }
                    Ok(json!({"status": "click_dispatched"}))
                }
                "recorder_state" => {
                    let p = *lock(&self.pressed);
                    let timer = (self.timer && p.is_some()).then(|| {
                        if self.stuck {
                            0
                        } else {
                            p.map_or(0, |p| p.elapsed().as_secs_f64().floor() as u64)
                        }
                    });
                    let sent = *lock(&self.sent) && !self.no_rest;
                    let recording = p.is_some() && !sent;
                    let send: Vec<&str> = if self.no_send || !recording {
                        vec![]
                    } else {
                        vec!["send-1"]
                    };
                    Ok(json!({
                        "status": "recorder",
                        "send": send,
                        "cancel": if recording { vec!["delete-1"] } else { vec![] },
                        "toggles": u8::from(self.toggle),
                        "timer": if recording { timer } else { None },
                        "record_back": !recording,
                        "composer": !recording,
                        "items": u8::from(sent),
                    }))
                }
                "find_new" => {
                    let pattern = args["pattern"].as_str().unwrap_or("");
                    let label = args["label"].as_str().unwrap_or("");
                    let send = label == "Send" || pattern == SEND_WORDS.as_str();
                    let el = if send && !self.no_send {
                        vec![json!({"id": "send-1", "label": "Send"})]
                    } else if pattern == CANCEL_WORDS.as_str() {
                        vec![json!({"id": "delete-1", "label": "Delete"})]
                    } else {
                        vec![]
                    };
                    self.log(format!(
                        "find_new {}",
                        if pattern == CANCEL_WORDS.as_str() {
                            "cancel"
                        } else {
                            "send"
                        }
                    ));
                    Ok(json!({"elements": el}))
                }
                other => Ok(json!({"status": other})),
            }
        }
        async fn mic(&self, msg: Value) -> ApiResult<Value> {
            let op = msg["op"].as_str().unwrap_or("").to_string();
            match op.as_str() {
                "status" => {
                    let p = *lock(&self.pressed);
                    let used = p.is_some() && !self.deaf;
                    let ended =
                        used && p.is_some_and(|p| p.elapsed().as_secs_f64() >= *lock(&self.secs));
                    Ok(json!({"armed": true, "used": used, "ended": ended, "ctx": "running"}))
                }
                "chunk" => {
                    self.log("chunk".into());
                    Ok(json!({"ok": true}))
                }
                other => {
                    self.log(format!("mic {other}"));
                    Ok(json!({"ok": true}))
                }
            }
        }
    }

    fn target(chat: bool) -> MessageTarget {
        MessageTarget {
            site: "chat.example".into(),
            url: "https://chat.example/".into(),
            chat: chat.then(|| "Alice".into()),
            record_pin: "pin-rec".into(),
            chat_pin: chat.then(|| "pin-chat".into()),
            box_pin: Some("pin-box".into()),
        }
    }

    fn go(page: &FakePage, chat: bool, stop: &CancellationToken) -> Result<Sent, String> {
        go_full(page, chat, stop).map_err(|e| e.why)
    }

    fn go_full(page: &FakePage, chat: bool, stop: &CancellationToken) -> Result<Sent, NotSent> {
        // 0.4 s of speech at 8 kHz.
        *lock(&page.secs) = 0.4;
        let samples = vec![0.1f32; 3200];
        tauri::async_runtime::block_on(run(
            page,
            &target(chat),
            Some("Send"),
            &samples,
            8000,
            stop,
            Lang::French,
        ))
    }

    #[test]
    fn the_sequence_records_the_whole_speech_then_sends() {
        let page = FakePage::default();
        let r = go(&page, true, &CancellationToken::new());
        assert_eq!(
            r,
            Ok(Sent {
                secs: 0.4,
                verified: true
            })
        );
        let names = page.names();
        let pos = |n: &str| names.iter().position(|x| x == n).unwrap_or(usize::MAX);
        assert!(pos("mic arm") < pos("chunk"), "{names:?}");
        assert!(pos("chunk") < pos("mark"), "{names:?}");
        assert!(pos("mark") < pos("click pin-rec"), "{names:?}");
        assert!(pos("click pin-rec") < pos("click send-1"), "{names:?}");
        assert!(pos("click send-1") < pos("mic disarm"), "{names:?}");
        assert!(!names.iter().any(|n| n == "click delete-1"));
        let held = page.at("click send-1").unwrap() - page.at("click pin-rec").unwrap();
        assert!(held >= Duration::from_millis(400) + TAIL, "{held:?}");
    }

    #[test]
    fn a_page_or_conversation_that_changed_sends_nothing() {
        let page = FakePage {
            chat_changed: true,
            ..FakePage::default()
        };
        let r = go(&page, true, &CancellationToken::new());
        assert!(r.as_ref().is_err_and(|e| e.contains("discussion")), "{r:?}");
        assert!(
            !page
                .names()
                .iter()
                .any(|n| n.starts_with("mic") || n.starts_with("click"))
        );
        // The page moves while recording: discarded, never sent.
        let page = FakePage {
            moves_while_recording: true,
            ..FakePage::default()
        };
        let r = go(&page, false, &CancellationToken::new());
        assert!(r.as_ref().is_err_and(|e| e.contains("supprimé")), "{r:?}");
        let names = page.names();
        assert!(names.contains(&"click delete-1".to_string()), "{names:?}");
        assert!(!names.contains(&"click send-1".to_string()));
        assert!(names.contains(&"mic disarm".to_string()));
    }

    #[test]
    fn a_page_that_never_asks_or_has_no_send_control_is_left_clean() {
        let page = FakePage {
            deaf: true,
            ..FakePage::default()
        };
        let r = go(&page, false, &CancellationToken::new());
        assert!(
            r.as_ref()
                .is_err_and(|e| e.contains("n’a pas demandé le micro")),
            "{r:?}"
        );
        assert!(!page.names().contains(&"click send-1".to_string()));
        let page = FakePage {
            no_send: true,
            ..FakePage::default()
        };
        let r = go(&page, false, &CancellationToken::new());
        assert!(
            r.as_ref().is_err_and(|e| e.contains("bouton d’envoi")),
            "{r:?}"
        );
        assert!(page.names().contains(&"click delete-1".to_string()));
        // Cancelled before: nothing pressed.
        let stop = CancellationToken::new();
        stop.cancel();
        let page = FakePage::default();
        let r = go(&page, false, &stop);
        assert!(r.as_ref().is_err_and(|e| e.contains("annulé")), "{r:?}");
        assert!(!page.names().iter().any(|n| n.starts_with("click")));
    }

    #[test]
    fn samples_go_in_order_as_16_bit_chunks() {
        let s: Vec<f32> = (0..CHUNK_BYTES)
            .map(|i| (i % 7) as f32 / 10.0 - 0.3)
            .collect();
        let c = chunks(&s);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].0, 0);
        assert_eq!(c[1].0, CHUNK_BYTES / 2);
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&c[0].1)
            .unwrap();
        assert_eq!(bytes.len(), CHUNK_BYTES);
        let first = i16::from_le_bytes([bytes[0], bytes[1]]);
        assert_eq!(first, (-0.3f32 * 32767.0).round() as i16);
    }

    #[test]
    fn the_words_name_send_and_cancel_controls() {
        let send = regex_like(SEND_WORDS.as_str());
        for l in [
            "Send", "Envoyer", "Enviar", "Senden", "Invia", "发送", "送信", "전송",
        ] {
            assert!(send(l), "{l}");
        }
        assert!(!send("Voice message"));
        let cancel = regex_like(CANCEL_WORDS.as_str());
        for l in [
            "Delete",
            "Supprimer",
            "Annuler",
            "Cancel",
            "Löschen",
            "삭제",
        ] {
            assert!(cancel(l), "{l}");
        }
        assert!(!cancel("Send"));
    }

    /// The patterns are plain alternatives: a case-insensitive "contains
    /// one of them", as the page's `RegExp(…, 'i')` reads them.
    fn regex_like(p: &'static str) -> impl Fn(&str) -> bool {
        move |l: &str| {
            let l = l.to_lowercase();
            p.split('|').any(|w| l.contains(&w.to_lowercase()))
        }
    }

    /// The send control is the one named send, never a toggle beside it;
    /// a timer stuck at 0:00 aborts and cancels; a composer that does not
    /// come back to rest after send is said plainly.
    #[test]
    fn send_is_pressed_once_and_safely() {
        let page = FakePage {
            toggle: true,
            timer: true,
            ..Default::default()
        };
        *lock(&page.secs) = 1.2;
        let samples = vec![0.1f32; 9600];
        let r = tauri::async_runtime::block_on(run(
            &page,
            &target(false),
            None,
            &samples,
            8000,
            &CancellationToken::new(),
            Lang::French,
        ));
        assert_eq!(
            r,
            Ok(Sent {
                secs: 1.2,
                verified: true
            })
        );
        let names = page.names();
        assert_eq!(
            names.iter().filter(|n| *n == "click send-1").count(),
            1,
            "{names:?}"
        );
        assert!(!names.iter().any(|n| n == "click delete-1"), "{names:?}");
        // Stuck at 0:00: cancelled, nothing sent.
        let page = FakePage {
            timer: true,
            stuck: true,
            ..Default::default()
        };
        let r = go(&page, false, &CancellationToken::new());
        assert!(r.as_ref().is_err_and(|e| e.contains("0:00")), "{r:?}");
        let names = page.names();
        assert!(names.iter().any(|n| n == "click delete-1"), "{names:?}");
        assert!(!names.iter().any(|n| n == "click send-1"), "{names:?}");
        // Sent, but the composer did not come back: said, not retried.
        let page = FakePage {
            no_rest: true,
            ..Default::default()
        };
        let r = go(&page, false, &CancellationToken::new());
        assert_eq!(
            r,
            Ok(Sent {
                secs: 0.4,
                verified: false
            }),
            "pressed, not seen to go: unknown, never an error"
        );
        assert_eq!(
            page.names().iter().filter(|n| *n == "click send-1").count(),
            1
        );
    }

    /// A recording that failed offers the file; a cancel or a changed
    /// page does not.
    #[test]
    fn a_failed_recording_says_the_file_may_go_instead() {
        let page = FakePage {
            deaf: true,
            ..FakePage::default()
        };
        let r = go_full(&page, false, &CancellationToken::new());
        assert!(r.as_ref().is_err_and(|e| e.try_file), "{r:?}");
        let page = FakePage {
            no_send: true,
            ..FakePage::default()
        };
        assert!(go_full(&page, false, &CancellationToken::new()).is_err_and(|e| e.try_file));
        let page = FakePage {
            chat_changed: true,
            ..FakePage::default()
        };
        assert!(go_full(&page, true, &CancellationToken::new()).is_err_and(|e| !e.try_file));
        let stop = CancellationToken::new();
        stop.cancel();
        assert!(go_full(&FakePage::default(), false, &stop).is_err_and(|e| !e.try_file));
    }

    /// A page that takes a file one way (`accepts`) and shows a preview
    /// with `sends` send controls and a close control.
    struct FilePage {
        accepts: &'static str,
        sends: usize,
        calls: Mutex<Vec<String>>,
        offered: Mutex<bool>,
        sent: Mutex<bool>,
        received: Mutex<usize>,
    }

    impl FilePage {
        fn new(accepts: &'static str, sends: usize) -> Self {
            Self {
                accepts,
                sends,
                calls: Mutex::default(),
                offered: Mutex::new(false),
                sent: Mutex::new(false),
                received: Mutex::new(0),
            }
        }
        fn names(&self) -> Vec<String> {
            lock(&self.calls).clone()
        }
    }

    #[async_trait]
    impl PageOps for FilePage {
        fn url(&self) -> Option<String> {
            Some("https://chat.example/".into())
        }
        async fn controls(&self, args: Value) -> ApiResult<Value> {
            let a = args["action"].as_str().unwrap_or("").to_string();
            lock(&self.calls).push(a.clone());
            Ok(match a.as_str() {
                "drop_point" => json!({"status": "point", "x": 10, "y": 20}),
                "focus_pin" => json!({"status": "focused"}),
                "preview_state" => {
                    let shown = *lock(&self.offered) && !*lock(&self.sent);
                    let send: Vec<String> = if shown {
                        (0..self.sends).map(|i| format!("send-{i}")).collect()
                    } else {
                        vec![]
                    };
                    json!({"status": "preview", "send": send,
                           "cancel": if shown { vec!["close-1"] } else { vec![] },
                           "items": u8::from(*lock(&self.sent)),
                           "gone": !shown})
                }
                "click" => {
                    let t = args["target"].as_str().unwrap_or("").to_string();
                    lock(&self.calls).push(format!("click {t}"));
                    if t == "send-0" {
                        *lock(&self.sent) = true;
                    }
                    if t == "close-1" {
                        *lock(&self.offered) = false;
                    }
                    json!({"status": "click_dispatched"})
                }
                _ => json!({"status": a}),
            })
        }
        async fn mic(&self, msg: Value) -> ApiResult<Value> {
            let op = msg["op"].as_str().unwrap_or("").to_string();
            lock(&self.calls).push(op.clone());
            Ok(match op.as_str() {
                "file_arm" => json!({"ok": true}),
                "file_chunk" => {
                    let n = base64::engine::general_purpose::STANDARD
                        .decode(msg["b64"].as_str().unwrap_or(""))
                        .map_or(0, |b| b.len());
                    *lock(&self.received) += n;
                    json!({"ok": true})
                }
                "file_offer" => {
                    let how = msg["how"].as_str().unwrap_or("");
                    lock(&self.calls).push(format!("offer {how}"));
                    if how == self.accepts {
                        *lock(&self.offered) = true;
                        json!({"status": if how == "input" { "set" } else { "accepted" }})
                    } else {
                        json!({"status": "refused"})
                    }
                }
                _ => json!({"ok": true}),
            })
        }
    }

    fn send_file(page: &FilePage) -> Result<Sent, NotSent> {
        let file = AudioFile {
            bytes: vec![7u8; 300_000],
            name: "Message.ogg".into(),
            mime: "audio/ogg".into(),
        };
        tauri::async_runtime::block_on(run_file(
            page,
            &target(false),
            &file,
            2.0,
            &CancellationToken::new(),
            Lang::French,
        ))
    }

    /// The file goes by the first way the page takes, its preview's one
    /// send pressed once; none taken or an ambiguous preview: nothing sent.
    #[test]
    fn a_file_is_offered_in_order_and_sent_once_from_its_preview() {
        for how in ["drop", "paste", "input"] {
            let page = FilePage::new(how, 1);
            let r = send_file(&page);
            assert_eq!(
                r,
                Ok(Sent {
                    secs: 2.0,
                    verified: true
                }),
                "{how}"
            );
            let names = page.names();
            assert_eq!(*lock(&page.received), 300_000);
            assert_eq!(
                names.iter().filter(|n| *n == "click send-0").count(),
                1,
                "{names:?}"
            );
            let order: Vec<&String> = names.iter().filter(|n| n.starts_with("offer")).collect();
            let want = match how {
                "drop" => vec!["offer drop"],
                "paste" => vec!["offer drop", "offer paste"],
                _ => vec!["offer drop", "offer paste", "offer input"],
            };
            assert_eq!(order, want, "{names:?}");
            assert!(names.contains(&"file_disarm".to_string()));
        }
        // Taken nowhere: nothing pressed.
        let page = FilePage::new("none", 1);
        let r = send_file(&page);
        assert!(r.as_ref().is_err_and(|e| !e.try_file), "{r:?}");
        assert!(!page.names().iter().any(|n| n.starts_with("click")));
        // Two send controls in the preview: closed, never sent.
        let page = FilePage::new("drop", 2);
        let r = send_file(&page);
        assert!(r.is_err());
        let names = page.names();
        assert!(names.contains(&"click close-1".to_string()), "{names:?}");
        assert!(!names.iter().any(|n| n.starts_with("click send")));
    }

    #[test]
    fn an_attachment_s_type_follows_its_name() {
        assert_eq!(mime_of("a.OGG").as_deref(), Some("audio/ogg"));
        assert_eq!(mime_of("note.m4a").as_deref(), Some("audio/mp4"));
        assert_eq!(mime_of("x.exe"), None);
        assert_eq!(mime_of("noext"), None);
    }

    #[test]
    fn silent_audio_is_refused_before_arming() {
        let page = FakePage::default();
        let silent = vec![0.0f32; 3200];
        let r = tauri::async_runtime::block_on(run(
            &page,
            &target(false),
            None,
            &silent,
            8000,
            &CancellationToken::new(),
            Lang::French,
        ));
        assert!(r.is_err());
        assert!(
            !page
                .names()
                .iter()
                .any(|n| n == "arm" || n.starts_with("click")),
            "silent audio must never arm or press record: {:?}",
            page.names()
        );
    }
}
