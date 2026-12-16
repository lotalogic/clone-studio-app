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

//! The assistant's own voice as a print (cs-engine `speaker::voice_print`),
//! over the app: made once per assistant voice, in the background, when it
//! is missing or stale (at launch, whenever `assistant.voice` changes, after
//! the speaker model is installed, after the voice is re-cloned), and used
//! by the listener to tell the assistant's echo from the user
//! (`owner_gate::who_spoke`) and by the owner gate's clone check.
//!
//! - **Never blocks a turn**: it waits until the assistant is idle (no
//!   request, nothing playing, no voice being heard) before generating its
//!   sample, then goes through the normal TTS path (the engine's residency
//!   rules apply). A turn starting meanwhile may wait for the rest of that
//!   one generation (a few seconds), never for more.
//! - **From the assistant's own speech first**: every sentence the
//!   assistant generates with a voice that has no print yet is gathered
//!   (`SpeechSampler`); 2.5 s of it (the confirmation said with a new
//!   voice) make a provisional print at once, kept in memory, 8 s make the
//!   print, saved. Nothing is synthesised for it then; the background
//!   sample is only for a voice that has not spoken.
//! - **Without the speaker model** it is skipped silently; the first run
//!   and the enrolment offer the model (shared install slot), and the print
//!   is made as soon as it is installed.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cs_engine::speaker::voice_print::{self, Sampled, SpeechSampler, VoicePrint};
use tauri::{AppHandle, Manager};

use crate::assistant::Assistant;
use crate::commands::blocking;
use crate::state::AppState;

/// How long the background job waits for the assistant to be idle.
const IDLE_WAIT: Duration = Duration::from_secs(300);

/// Managed by Tauri.
#[derive(Default)]
pub struct VoicePrints {
    /// The current assistant voice's print, once made or read.
    current: Mutex<Option<VoicePrint>>,
    /// Made from the voice's first sentences, while the full print waits
    /// (in memory only).
    provisional: Mutex<Option<VoicePrint>>,
    /// The assistant's sentences of a voice without a print.
    sampler: Mutex<SpeechSampler>,
    running: AtomicBool,
    /// Why there is none, for the settings.
    unavailable: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The print of the assistant's voice, as the settings show it.
#[derive(Debug, Clone, PartialEq)]
pub enum PrintStatus {
    Recorded {
        created_ms: u64,
    },
    Pending,
    /// No speaker model, or no assistant voice.
    Unavailable,
}

pub fn status(app: &AppHandle) -> PrintStatus {
    let Some(p) = app.try_state::<VoicePrints>() else {
        return PrintStatus::Unavailable;
    };
    if let Some(v) = lock(&p.current).as_ref().or(lock(&p.provisional).as_ref()) {
        return PrintStatus::Recorded {
            created_ms: v.created_ms,
        };
    }
    if p.unavailable.load(Ordering::SeqCst) {
        PrintStatus::Unavailable
    } else {
        PrintStatus::Pending
    }
}

/// The current assistant voice and its stamp. `None`: no voice.
async fn assistant_voice(app: &AppHandle) -> Option<(cs_engine::VoiceMeta, String)> {
    let state = app.state::<AppState>();
    let s = state.settings.lock().await.clone();
    let voices = state.engine.list_voices().await;
    let v = crate::assistant::resolve_voice(
        s.assistant_voice_id.as_deref(),
        s.last_voice_id.as_deref(),
        &voices,
    )?
    .clone();
    let dir = state.engine.voices_dir().join(&v.id);
    let created = v.created_unix;
    let stamp = blocking(move || voice_print::voice_stamp(&dir, created))
        .await
        .ok()?;
    Some((v, stamp))
}

/// The print the listener scores against now: the current voice's, fresh.
/// A stale or missing one schedules a new one and gives `None` meanwhile.
pub async fn current(app: &AppHandle) -> Option<VoicePrint> {
    let prints = app.try_state::<VoicePrints>()?;
    let spec = app.state::<AppState>().engine.speaker().spec()?;
    let (v, stamp) = assistant_voice(app).await?;
    let fresh = lock(&prints.current)
        .as_ref()
        .filter(|p| p.fresh(spec, &v.id, &stamp))
        .cloned();
    if fresh.is_none() {
        schedule(app);
        return lock(&prints.provisional)
            .as_ref()
            .filter(|p| p.fresh(spec, &v.id, &stamp))
            .cloned();
    }
    fresh
}

/// A sentence the assistant is about to play, generated with `voice_id`:
/// gathered for the voice's print when it has none (see the module's
/// header). Cheap when the print exists.
pub fn offer_speech(app: &AppHandle, voice_id: &str, clip: &cs_audio::Clip) {
    let Some(prints) = app.try_state::<VoicePrints>() else {
        return;
    };
    if voice_id.is_empty()
        || lock(&prints.current)
            .as_ref()
            .is_some_and(|p| p.voice_id == voice_id)
    {
        return;
    }
    let sp = app.state::<AppState>().engine.speaker().clone();
    if !sp.available() {
        return;
    }
    let sampled = lock(&prints.sampler).offer(voice_id, &clip.samples, clip.sample_rate);
    let (mono, full) = match sampled {
        Sampled::Gathering => return,
        Sampled::Provisional(m) => (m, false),
        Sampled::Full(m) => (m, true),
    };
    let (app, voice_id) = (app.clone(), voice_id.to_string());
    tauri::async_runtime::spawn(async move {
        if let Err(e) = from_speech(&app, &voice_id, mono, full).await {
            log::warn!("assistant voice print: not made from its speech: {e}");
        }
    });
}

/// The print of `voice_id` from its own sentences: provisional (memory)
/// or full (saved, as the background sample would be).
async fn from_speech(
    app: &AppHandle,
    voice_id: &str,
    mono: cs_engine::zonos::audio::Mono,
    full: bool,
) -> Result<(), String> {
    let state = app.state::<AppState>();
    let prints = app.state::<VoicePrints>();
    let sp = state.engine.speaker().clone();
    let spec = sp.spec().ok_or("no speaker model")?;
    let Some((voice, stamp)) = assistant_voice(app).await else {
        return Ok(());
    };
    // The assistant's voice changed again meanwhile, or its print was read
    // from disk since: nothing to make.
    if voice.id != voice_id
        || lock(&prints.current)
            .as_ref()
            .is_some_and(|p| p.fresh(spec, &voice.id, &stamp))
    {
        return Ok(());
    }
    let t0 = std::time::Instant::now();
    let sample_secs = mono.samples.len() as f32 / mono.rate.max(1) as f32;
    let embedding = sp.embed_sample(mono).await.map_err(|e| e.to_string())?;
    let p = VoicePrint {
        version: voice_print::PRINT_VERSION,
        voice_id: voice.id.clone(),
        voice_stamp: stamp,
        model: cs_engine::speaker::ProfileModel::of(spec),
        tts_model: voice.model.as_str().to_string(),
        embedding,
        sample_secs,
        created_ms: crate::commands::now_ms(),
    };
    if full {
        let dir = state.engine.voices_dir().join(&voice.id);
        let p2 = p.clone();
        blocking(move || voice_print::save(&dir, &p2))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        *lock(&prints.current) = Some(p);
    } else {
        *lock(&prints.provisional) = Some(p);
    }
    log::info!(
        "assistant voice print {} for voice {} from {sample_secs:.1} s of its own speech in {:.2} s",
        if full { "made" } else { "made (provisional)" },
        voice.id,
        t0.elapsed().as_secs_f64()
    );
    crate::owner::refresh_after_print(app);
    Ok(())
}

/// Makes the print in the background if it is missing or stale (once at a
/// time).
pub fn schedule(app: &AppHandle) {
    let Some(p) = app.try_state::<VoicePrints>() else {
        return;
    };
    if p.running.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        match ensure(&app, true).await {
            Ok(Some(_)) | Ok(None) => {}
            Err(e) => log::warn!("assistant voice print: not made: {e}"),
        }
        if let Some(p) = app.try_state::<VoicePrints>() {
            p.running.store(false, Ordering::SeqCst);
        }
    });
}

/// The print of the current assistant voice, made if needed. `Ok(None)`:
/// no speaker model or no voice (skipped silently). `wait_idle`: wait for
/// the assistant to be idle first (the background job; the first-run step
/// runs while nothing else does).
pub async fn ensure(app: &AppHandle, wait_idle: bool) -> Result<Option<VoicePrint>, String> {
    let state = app.state::<AppState>();
    let prints = app.state::<VoicePrints>();
    let sp = state.engine.speaker().clone();
    let (Some(spec), true) = (sp.spec(), sp.available()) else {
        prints.unavailable.store(true, Ordering::SeqCst);
        return Ok(None);
    };
    let Some((voice, stamp)) = assistant_voice(app).await else {
        prints.unavailable.store(true, Ordering::SeqCst);
        return Ok(None);
    };
    prints.unavailable.store(false, Ordering::SeqCst);
    let dir = state.engine.voices_dir().join(&voice.id);
    let d2 = dir.clone();
    if let Some(p) = blocking(move || voice_print::load(&d2))
        .await
        .ok()
        .flatten()
        .filter(|p| p.fresh(spec, &voice.id, &stamp))
    {
        *lock(&prints.current) = Some(p.clone());
        return Ok(Some(p));
    }
    *lock(&prints.current) = None;
    // Its own sentences are making it (provisional now, full with 8 s of
    // speech): nothing is synthesised in the background for it.
    if wait_idle
        && let Some(p) = lock(&prints.provisional)
            .as_ref()
            .filter(|p| p.fresh(spec, &voice.id, &stamp))
            .cloned()
    {
        return Ok(Some(p));
    }
    if wait_idle {
        let start = std::time::Instant::now();
        loop {
            let a = app.state::<Assistant>();
            let idle = !a.requests.busy()
                && !a.voice_heard.load(Ordering::SeqCst)
                && state.clips.sounding_id().is_none();
            if idle {
                break;
            }
            if start.elapsed() > IDLE_WAIT {
                return Err("the assistant was never idle".into());
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
    let t0 = std::time::Instant::now();
    let work = state.engine.root().join("cache").join("voice-print");
    tokio::fs::create_dir_all(&work)
        .await
        .map_err(|e| e.to_string())?;
    let wav = work.join(format!("{}.wav", voice.id));
    let text = voice_print::sample_text(&voice.language);
    state
        .engine
        .generate_speech(
            &voice.id,
            text,
            &wav,
            crate::commands::speech_options(),
            &|_| {},
        )
        .await
        .map_err(|e| e.to_string())?;
    let w = wav.clone();
    let mono = blocking(move || cs_engine::zonos::audio::read_wav(&w))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let _ = tokio::fs::remove_file(&wav).await;
    let sample_secs = mono.samples.len() as f32 / mono.rate.max(1) as f32;
    let embedding = sp.embed_sample(mono).await.map_err(|e| e.to_string())?;
    let p = VoicePrint {
        version: voice_print::PRINT_VERSION,
        voice_id: voice.id.clone(),
        voice_stamp: stamp,
        model: cs_engine::speaker::ProfileModel::of(spec),
        tts_model: voice.model.as_str().to_string(),
        embedding,
        sample_secs,
        created_ms: crate::commands::now_ms(),
    };
    let (d2, p2) = (dir.clone(), p.clone());
    blocking(move || voice_print::save(&d2, &p2))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    log::info!(
        "assistant voice print made for voice {} ({sample_secs:.1} s sample) in {:.1} s",
        voice.id,
        t0.elapsed().as_secs_f64()
    );
    *lock(&prints.current) = Some(p.clone());
    lock(&prints.sampler).reset();
    // The clone check and the settings follow.
    crate::owner::refresh_after_print(app);
    Ok(Some(p))
}
