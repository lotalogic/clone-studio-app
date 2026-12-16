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

//! The developer driver over the app (`docs/stage.md`, "Developer driver";
//! cs-server `stage::dev`): drive the real app without a microphone.
//! **Debug builds only**: in a release build only the inert stubs below
//! remain (no utterance is ever a driver's, nothing is recorded), and the
//! stage serves no driver route.
//!
//! `heard`: the text becomes a synthetic utterance delivered as the
//! hands-free listener delivers one (`handsfree::deliver`), and the
//! transcription step hands back the text as the owner's, admitted by the
//! voice filter ([`take`], [`transcribed`]); from there it is the same
//! chain: `hands_free_turn` (the stage's ask → `stage_answer`; the instant
//! core, the interpreter when on, today's paths), the `Fate` accounting and
//! its logs.

/// The driver's text for this utterance, if it is one of the driver's
/// (taken: asked once).
#[cfg(debug_assertions)]
pub fn take(u: &cs_audio::Utterance) -> Option<String> {
    imp::take(u)
}

#[cfg(not(debug_assertions))]
pub fn take(_: &cs_audio::Utterance) -> Option<String> {
    None
}

/// What the transcription and the voice scoring give for the driver's text:
/// the text as transcribed, no score (the voice filter is not applied to
/// it: the caller passes no gate).
pub fn transcribed(
    text: String,
) -> (
    cs_engine::Result<cs_engine::Transcription>,
    cs_agent::owner_gate::VoiceScores,
    cs_agent::owner_gate::Timing,
    bool,
    crate::owner::Against,
) {
    (
        Ok(cs_engine::Transcription {
            model_id: "dev-driver".into(),
            text,
            audio_secs: 0.0,
            load_secs: None,
            transcribe_secs: 0.0,
        }),
        Default::default(),
        cs_agent::owner_gate::Timing {
            transcribe: std::time::Duration::ZERO,
            verify: None,
        },
        false,
        Default::default(),
    )
}

/// One outcome for the snapshot's recent list (`kind`: what decided,
/// `code`: how it ended). A log-style code, never a text the user said.
#[cfg(debug_assertions)]
pub fn note(kind: &'static str, code: &str) {
    imp::note(kind, code);
}

#[cfg(not(debug_assertions))]
#[inline]
pub fn note(_: &'static str, _: &str) {}

/// [`note`] with fields for the tool (the interpreter's: backend, time,
/// decision kind and target, check): codes and ids only, never words.
#[cfg(debug_assertions)]
pub fn note_with(kind: &'static str, code: &str, detail: serde_json::Value) {
    imp::note_with(kind, code, detail);
}

#[cfg(not(debug_assertions))]
#[inline]
pub fn note_with(_: &'static str, _: &str, _: serde_json::Value) {}

/// Connects the driver's routes to the app (debug builds only).
#[cfg(debug_assertions)]
pub fn install(app: &tauri::AppHandle, stage: &cs_server::stage::Stage) {
    stage.set_dev_host(std::sync::Arc::new(imp::AppDev { app: app.clone() }));
}

#[cfg(debug_assertions)]
mod imp {
    use serde_json::{Value, json};
    use std::collections::{HashMap, VecDeque};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use tauri::{AppHandle, Manager};

    use crate::assistant;
    use crate::state::AppState;

    /// Synthetic utterances are marked by their stream position, far past
    /// any real one (a stream would need millions of years to reach it).
    const MARK: u64 = 1 << 62;
    /// Outcomes kept for the snapshot.
    const KEPT: usize = 20;
    /// The voiced length the synthetic utterance claims: long enough that
    /// no rule about very short utterances (junk, the voice filter) applies.
    const VOICED_SECS: f32 = 1.5;

    static NEXT: AtomicU64 = AtomicU64::new(0);
    static TEXTS: Mutex<Option<HashMap<u64, String>>> = Mutex::new(None);
    static OUTCOMES: Mutex<VecDeque<Value>> = Mutex::new(VecDeque::new());

    pub fn take(u: &cs_audio::Utterance) -> Option<String> {
        let id = u.start_sample.checked_sub(MARK)?;
        TEXTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()?
            .remove(&id)
    }

    pub fn note(kind: &'static str, code: &str) {
        note_with(kind, code, Value::Null);
    }

    tokio::task_local! {
        /// The driver's utterance a hands-free turn runs for: its outcomes
        /// carry it, so `heard --wait` waits for that utterance's own.
        static SEQ: u64;
    }

    pub fn note_with(kind: &'static str, code: &str, detail: Value) {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let mut g = OUTCOMES.lock().unwrap_or_else(|e| e.into_inner());
        let mut v = json!({"at_ms": ms, "kind": kind, "code": code});
        if !detail.is_null() {
            v["detail"] = detail;
        }
        if let Ok(seq) = SEQ.try_with(|s| *s) {
            v["seq"] = seq.into();
        }
        g.push_back(v);
        while g.len() > KEPT {
            g.pop_front();
        }
    }

    /// The synthetic utterance and its sequence number (from 1).
    fn utterance(text: String) -> (cs_audio::Utterance, u64) {
        let id = NEXT.fetch_add(1, Ordering::SeqCst);
        TEXTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(HashMap::new)
            .insert(id, text);
        // A little silence: nothing reads it (the transcription step
        // takes the text), but lengths and logs stay plausible.
        let samples = vec![0.0; 8000];
        let u = cs_audio::Utterance {
            start_sample: MARK + id,
            speech_end_sample: MARK + id + samples.len() as u64,
            samples,
            voiced_secs: VOICED_SECS,
            end_wait_secs: 0.0,
            truncated: false,
        };
        (u, id + 1)
    }

    pub struct AppDev {
        pub app: AppHandle,
    }

    #[async_trait::async_trait]
    impl cs_server::stage::dev::DevHost for AppDev {
        async fn heard(&self, text: String) -> u64 {
            let app = self.app.clone();
            let (u, seq) = utterance(text);
            SEQ.sync_scope(seq, || note("dev", "heard"));
            // As `handsfree::deliver`: a piece of the request, unless the
            // stage's ask waits for an answer.
            let a = app.state::<assistant::Assistant>();
            let piece = (!crate::stage::awaits_voice(&app))
                .then(|| a.requests.announce(tokio::time::Instant::now()));
            let pending = Arc::new(AtomicBool::new(true));
            let stopped = Arc::new(AtomicBool::new(false));
            tauri::async_runtime::spawn(SEQ.scope(seq, async move {
                Box::pin(assistant::hands_free_turn(
                    &app,
                    u,
                    pending,
                    piece,
                    stopped,
                    false,
                    Default::default(),
                ))
                .await;
            }));
            seq
        }

        async fn mic(&self, on: bool) -> Value {
            let app = &self.app;
            let status = if on {
                match crate::handsfree::start_listening(app, false).await {
                    Ok(s) => s,
                    Err(e) => return json!({"error": e.to_string()}),
                }
            } else {
                assistant::pause_now(
                    app,
                    &app.state::<AppState>(),
                    &app.state::<assistant::Assistant>(),
                )
                .await
            };
            serde_json::to_value(status).unwrap_or(Value::Null)
        }

        async fn page(&self) -> Value {
            crate::page::dev_counts(&self.app).await
        }

        async fn state(&self) -> Value {
            let app = &self.app;
            let workflow = app
                .try_state::<crate::stage::StageHost>()
                .and_then(|h| h.workflows.dev_view());
            let page = crate::page::context(app).map(|p| {
                let host = tauri::Url::parse(&p.url)
                    .ok()
                    .map(|u| crate::page::site_of(&u));
                json!({"host": host, "state": p.state})
            });
            let clips = &app.state::<AppState>().clips;
            let playback = clips.playing().map(|s| {
                json!({
                    "kind": s.kind(),
                    "paused": clips.paused_id().is_some(),
                })
            });
            let a = app.state::<assistant::Assistant>();
            let outcomes: Vec<Value> = OUTCOMES
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .cloned()
                .collect();
            json!({
                "workflow": workflow,
                "page": page,
                "playback": playback,
                "asleep": a.is_asleep(),
                "turn_running": a.is_running(),
                "outcomes": outcomes,
            })
        }
    }
}
