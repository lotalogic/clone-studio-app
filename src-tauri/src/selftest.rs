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

//! Developer self-test, debug builds only: drives the real command handlers
//! end to end without the UI, inside the running app (real Tauri runtime,
//! events, audio devices, engine and app data directory).
//!
//! ```sh
//! CLONE_STUDIO_SELFTEST=1 npm run tauri dev -- --features metal
//! ```
//!
//! Options (environment):
//! - `CLONE_STUDIO_SELFTEST_REF=/abs/ref.wav`: reference of the first voice
//!   (script mode) instead of recording 5 s from the microphone.
//! - `CLONE_STUDIO_SELFTEST_REF2=/abs/ref2.wav`: reference of the second voice
//!   (transcript mode, text from `transcribe_reference`); default: the first
//!   voice's reference again.
//! - `CLONE_STUDIO_SELFTEST_SCRIPT`: script text of the references.
//! - `CLONE_STUDIO_SELFTEST_TEXT`: sentence to generate.
//! - `CLONE_STUDIO_SELFTEST_LANG`: language of both voices (default fr).
//! - `CLONE_STUDIO_SELFTEST_EXPORT=/abs/out.wav`: export target.
//! - `CLONE_STUDIO_SELFTEST_KEEP=1`: keep the app open afterwards.
//! - `CLONE_STUDIO_SELFTEST_MODEL=zonos3-mini`: model of the first voice
//!   (default omnivoice; then it is installed first, which downloads its
//!   weights unless they are in place, and the voice is created without a
//!   transcript). The second voice is always OmniVoice.
//!
//! It needs an unlocked screen: macOS gives the app no audio input or
//! output while the screen is locked, and the test then fails at the monitor.
//!
//! It creates two voices, re-clones the second in place, and deletes them at
//! the end; their generated audios
//! stay in the list except the one it deletes. It changes `lastVoiceId` and
//! `lastModelId`.
//!
//! `CLONE_STUDIO_SELFTEST=zonos` with `CLONE_STUDIO_SELFTEST_EXIT_EARLY=1`
//! exits while the ZONOS3-Mini server is still starting (the exit must stay
//! quick: "engine stopped in …" with no "did not stop in time").
//!
//! `CLONE_STUDIO_SELFTEST=page` runs only the page view's checks (see the
//! header of `page_selftest.rs`; needs the network, writes only the test
//! data's download memory in first-run mode).
//!
//! `CLONE_STUDIO_SELFTEST=turn`, `=turn-codex`, `=turn-local` and
//! `=handsfree`: a whole voice turn through the real Claude Code or Codex
//! against a local fake API, or through a registry local model, and hands-free
//! listening with the echo canceller (see the header of `selftest_turn.rs`).
//!
//! `CLONE_STUDIO_SELFTEST=audio` runs only the audio devices and the system
//! volume, through the functions the commands, the assistant's tools and
//! its spoken commands call: both device lists, a switch of the input and
//! of the output to another device and back (the input opened on each, the
//! test sound played on each output), the volume read, set 10 points away
//! through the window's command and the assistant's tool, read back, and
//! restored. No model is needed or downloaded; it plays the test sound and
//! changes the system volume for a moment. With `--first-run` it touches
//! only the test data:
//!
//! ```sh
//! CLONE_STUDIO_SELFTEST=audio npm run tauri dev -- -- -- --first-run
//! ```

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Listener, Manager};
use tokio::sync::mpsc;

use crate::clips::{self, Slot};
use crate::commands::{self, EV_LEVEL, EV_PLAYBACK_ENDED, EV_RECORDING_ENDED, EV_VOICE_PROGRESS};
use crate::state::AppState;
use crate::voices::ReferenceText;
use cs_engine::ModelId;

type Res = std::result::Result<(), String>;

pub fn start_if_requested(app: &AppHandle) {
    if std::env::var_os("CLONE_STUDIO_SELFTEST").is_none() {
        return;
    }
    let mode = std::env::var("CLONE_STUDIO_SELFTEST").unwrap_or_default();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let started = Instant::now();
        // A run killed while the volume was lowered gives it back now,
        // whatever this run's mode.
        #[cfg(windows)]
        crate::selftest_turn::restore_noted_volume(&app).await;
        let result = match mode.as_str() {
            "audio" => Box::pin(run_audio(&app)).await,
            "page" => Box::pin(run_page(&app)).await,
            "zonos" => Box::pin(run_zonos(&app)).await,
            #[cfg(windows)]
            "turn" => {
                Box::pin(crate::selftest_turn::run_turn(
                    &app,
                    crate::selftest_turn::Cli::Claude,
                ))
                .await
            }
            #[cfg(windows)]
            "turn-codex" => {
                Box::pin(crate::selftest_turn::run_turn(
                    &app,
                    crate::selftest_turn::Cli::Codex,
                ))
                .await
            }
            #[cfg(windows)]
            "turn-local" => Box::pin(crate::selftest_turn::run_turn_local(&app)).await,
            #[cfg(windows)]
            "handsfree" => Box::pin(crate::selftest_turn::run_handsfree(&app)).await,
            _ => Box::pin(run(&app)).await,
        };
        match &result {
            Ok(()) => log::info!(
                "SELFTEST PASSED in {:.1} s",
                started.elapsed().as_secs_f32()
            ),
            Err(e) => log::error!("SELFTEST FAILED: {e}"),
        }
        if std::env::var_os("CLONE_STUDIO_SELFTEST_KEEP").is_none() {
            app.exit(if result.is_ok() { 0 } else { 1 });
        }
    });
}

pub(crate) fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// Forwards one event kind into a channel.
pub(crate) fn events(app: &AppHandle, name: &'static str) -> mpsc::UnboundedReceiver<String> {
    let (tx, rx) = mpsc::unbounded_channel();
    app.listen(name, move |e| {
        let _ = tx.send(e.payload().to_string());
    });
    rx
}

pub(crate) async fn next(
    rx: &mut mpsc::UnboundedReceiver<String>,
    what: &str,
    secs: u64,
) -> Result<String, String> {
    tokio::time::timeout(Duration::from_secs(secs), rx.recv())
        .await
        .map_err(|_| format!("timed out waiting for {what}"))?
        .ok_or_else(|| format!("{what}: channel closed"))
}

macro_rules! step {
    ($name:expr, $e:expr) => {{
        let t = Instant::now();
        let r = $e.await.map_err(|e| format!("{}: {e}", $name))?;
        log::info!(
            "selftest: {} ok in {:.2} s",
            $name,
            t.elapsed().as_secs_f32()
        );
        r
    }};
}

// A developer-only script of every command in a row (debug builds only):
// its one frame is large, and it runs once, at the bottom of its own task.
#[allow(clippy::large_stack_frames)]
async fn run(app: &AppHandle) -> Res {
    let s = || app.state::<AppState>();
    let levels = Arc::new(AtomicUsize::new(0));
    let counter = levels.clone();
    app.listen(EV_LEVEL, move |_| {
        counter.fetch_add(1, Ordering::Relaxed);
    });
    app.listen(EV_VOICE_PROGRESS, |e| {
        log::info!("selftest: voice://progress {}", e.payload())
    });
    let mut played = events(app, EV_PLAYBACK_ENDED);
    let mut rec_ended = events(app, EV_RECORDING_ENDED);

    let st = step!("get_app_state", commands::get_app_state(s()));
    log::info!(
        "selftest: state {}",
        serde_json::to_string(&st).unwrap_or_default()
    );
    let saved = s().settings.lock().await.clone();
    let lang = env("CLONE_STUDIO_SELFTEST_LANG").unwrap_or_else(|| "fr".into());
    let model_a = match env("CLONE_STUDIO_SELFTEST_MODEL") {
        Some(m) => m.parse::<ModelId>()?,
        None => ModelId::Omnivoice,
    };

    step!(
        "run_setup",
        commands::run_setup(app.clone(), s(), None, None, None, None)
    );
    // The second test voice always uses OmniVoice.
    for model in [ModelId::Omnivoice, model_a] {
        if s().engine.model_installed(model).await {
            continue;
        }
        let models = step!(
            "install_model",
            commands::install_model(app.clone(), s(), model, None)
        );
        if !models.iter().any(|m| m.id == model && m.installed) {
            return Err(format!("{model} is not installed after install_model"));
        }
    }

    let devices = step!("list_audio_devices", commands::list_audio_devices());
    log::info!(
        "selftest: {} inputs, {} outputs, default input {:?}",
        devices.inputs.len(),
        devices.outputs.len(),
        devices
            .inputs
            .iter()
            .find(|d| d.is_default)
            .map(|d| &d.name)
    );

    // A saved device that vanished: fallback to the default and forget it.
    // Written straight to the settings, as a device unplugged since: the
    // settings commands only accept devices that are there.
    step!(
        "saved devices vanish",
        commands::update_settings(&s(), |x| {
            x.input_device_id = Some("bogus-in".into());
            x.output_device_id = Some("bogus-out".into());
        })
    );
    step!(
        "start_monitor (stale device)",
        commands::start_monitor(app.clone(), s())
    );
    tokio::time::sleep(Duration::from_secs(1)).await;
    let n = levels.swap(0, Ordering::Relaxed);
    log::info!("selftest: {n} level events in 1 s of monitor");
    if n < 10 {
        return Err(format!("monitor: only {n} level events"));
    }
    {
        let now = s().settings.lock().await.clone();
        if now.input_device_id.is_some() {
            return Err("stale input id was not cleared".into());
        }
        log::info!("selftest: stale input id cleared");
    }
    step!(
        "play_test_sound (stale device)",
        commands::play_test_sound(app.clone(), s())
    );
    next(&mut played, "playback-ended after the test sound", 5).await?;
    if s().settings.lock().await.output_device_id.is_some() {
        return Err("stale output id was not cleared".into());
    }
    // Put back what the user had.
    step!(
        "set_audio_devices(restore)",
        commands::set_audio_devices(
            app.clone(),
            saved.input_device_id.clone(),
            saved.output_device_id.clone()
        )
    );

    // Dictation that ends on its own at max_secs while the monitor runs.
    step!(
        "start_recording(dictation, 3 s)",
        commands::start_recording(app.clone(), s(), Slot::Dictation, 3.0)
    );
    let ended = next(&mut rec_ended, "recording-ended", 10).await?;
    log::info!("selftest: recording-ended {ended}");
    let again = step!(
        "stop_recording after auto stop",
        commands::stop_recording(s())
    );
    log::info!(
        "selftest: stop_recording returned {:.2} s",
        again.duration_secs
    );
    let heard = step!(
        "transcribe_dictation (room noise)",
        commands::transcribe_dictation(s(), lang.clone())
    );
    log::info!("selftest: heard {heard:?}");
    tokio::time::sleep(Duration::from_millis(500)).await;
    let n = levels.swap(0, Ordering::Relaxed);
    log::info!("selftest: {n} level events after the recording (monitor resumed)");
    step!("stop_monitor", commands::stop_monitor(s()));

    // First voice, script mode: a file, or 5 s from the microphone.
    if let Some(path) = env("CLONE_STUDIO_SELFTEST_REF") {
        load_reference(app, &path)?;
    } else {
        step!(
            "start_recording(reference, 30 s)",
            commands::start_recording(app.clone(), s(), Slot::Reference, 30.0)
        );
        tokio::time::sleep(Duration::from_secs(5)).await;
        let info = step!("stop_recording", commands::stop_recording(s()));
        log::info!(
            "selftest: reference {:.2} s, {:.2} s of silence trimmed, {:.2} s cut",
            info.duration_secs,
            info.trimmed_secs,
            info.cut_secs
        );
    }
    let first_reference = s().clips.get(Slot::Reference).ok_or("no reference")?;
    step!(
        "play_clip(reference)",
        commands::play_clip(app.clone(), s(), Slot::Reference)
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    step!("stop_playback", commands::stop_playback(s()));
    next(&mut played, "playback-ended after stop_playback", 5).await?;

    let script = env("CLONE_STUDIO_SELFTEST_SCRIPT")
        .unwrap_or_else(|| "Bonjour, ceci est un test de Clone Studio.".into());
    let voice_a = step!(
        "create_voice(script)",
        commands::create_voice(
            app.clone(),
            s(),
            "Selftest A".into(),
            lang.clone(),
            model_a.needs_transcript().then(|| ReferenceText::Script {
                text: script.clone()
            }),
            model_a,
            None,
            None
        )
    );
    log::info!("selftest: voice A {voice_a:?}");
    if voice_a.model != model_a || s().settings.lock().await.last_model_id != Some(model_a) {
        return Err("voice A: model or lastModelId wrong".into());
    }

    // Second voice, transcript mode: Whisper first, then the text as is.
    match env("CLONE_STUDIO_SELFTEST_REF2") {
        Some(path) => load_reference(app, &path)?,
        None => s().clips.set(Slot::Reference, first_reference),
    }
    let heard = step!(
        "transcribe_reference",
        commands::transcribe_reference(app.clone(), s(), lang.clone())
    )
    .text;
    log::info!("selftest: reference heard as {heard:?}");
    let blank = commands::create_voice(
        app.clone(),
        s(),
        "Selftest B".into(),
        lang.clone(),
        Some(ReferenceText::Transcript { text: " ".into() }),
        ModelId::Omnivoice,
        None,
        None,
    )
    .await;
    if blank.is_ok() {
        return Err("a blank transcript was accepted".into());
    }
    let transcript = if heard.is_empty() { script } else { heard };
    let voice_b = step!(
        "create_voice(transcript)",
        commands::create_voice(
            app.clone(),
            s(),
            "Selftest B".into(),
            lang.clone(),
            Some(ReferenceText::Transcript {
                text: transcript.clone()
            }),
            ModelId::Omnivoice,
            None,
            None
        )
    );
    log::info!("selftest: voice B {voice_b:?}");
    if voice_b.source.is_some() {
        return Err("voice B: a recorded voice has a video source".into());
    }

    // Voice B again, in place, as if its reference came from a video (the
    // source is only data here: nothing is downloaded). Same reference.
    let source: cs_engine::ReferenceSource =
        cs_engine::VideoSource::new("https://youtu.be/dQw4w9WgXcQ", 12.0, 22.5, None)
            .map_err(|e| e.to_string())?
            .into();
    let voice_b2 = step!(
        "reclone_voice(B)",
        commands::reclone_voice(
            app.clone(),
            s(),
            voice_b.id.clone(),
            Some(ReferenceText::Transcript { text: transcript }),
            Some(source.clone())
        )
    );
    if (
        &voice_b2.id,
        &voice_b2.name,
        voice_b2.created_at,
        voice_b2.model,
    ) != (
        &voice_b.id,
        &voice_b.name,
        voice_b.created_at,
        voice_b.model,
    ) || voice_b2.source != Some(source)
    {
        return Err(format!("reclone_voice changed the voice: {voice_b2:?}"));
    }

    let voices = step!("list_voices", commands::list_voices(s()));
    let ids: Vec<&str> = voices.iter().map(|v| v.id.as_str()).collect();
    let (pos_a, pos_b) = (
        ids.iter().position(|id| *id == voice_a.id),
        ids.iter().position(|id| *id == voice_b.id),
    );
    match (pos_a, pos_b) {
        (Some(a), Some(b)) if b < a => {}
        _ => return Err(format!("list_voices: both voices, newest first? {ids:?}")),
    }

    let text = env("CLONE_STUDIO_SELFTEST_TEXT")
        .unwrap_or_else(|| "Bonjour à tous, merci d'être venus si nombreux ce soir.".into());
    let info_b = step!(
        "generate_speech(B)",
        commands::generate_speech(app.clone(), s(), voice_b.id.clone(), text.clone())
    );
    let info = step!(
        "generate_speech(A)",
        commands::generate_speech(app.clone(), s(), voice_a.id.clone(), text.clone())
    );
    log::info!(
        "selftest: generated {} ({:.2} s) and {} ({:.2} s)",
        info.id,
        info.duration_secs,
        info_b.id,
        info_b.duration_secs
    );
    if (info.voice_id.as_str(), info.voice_name.as_str()) != (voice_a.id.as_str(), "Selftest A")
        || info_b.voice_id != voice_b.id
        || info.language != lang
        || info.model != model_a
        || info_b.model != ModelId::Omnivoice
    {
        return Err("generated clips do not name their voice".into());
    }
    if s().settings.lock().await.last_voice_id.as_deref() != Some(voice_a.id.as_str()) {
        return Err("lastVoiceId was not recorded".into());
    }
    let list = step!("list_generated", commands::list_generated(s()));
    if list.first().map(|c| &c.id) != Some(&info.id) {
        return Err("the new audio is not first in list_generated".into());
    }
    step!(
        "play_generated",
        commands::play_generated(app.clone(), s(), info.id.clone())
    );
    next(&mut played, "playback-ended after the generated clip", 60).await?;

    // Whisper on the generated audio, through the dictation path.
    let wav = s().generated.wav_path(&info.id).ok_or("bad generated id")?;
    let generated = cs_audio::Clip::load_wav(&wav).map_err(|e| e.to_string())?;
    s().clips.set(Slot::Dictation, generated);
    let heard = step!(
        "transcribe_dictation (generated)",
        commands::transcribe_dictation(s(), lang.clone())
    );
    log::info!("selftest: asked {text:?}, Whisper heard {heard:?}");

    let export = env("CLONE_STUDIO_SELFTEST_EXPORT").unwrap_or_else(|| {
        std::env::temp_dir()
            .join("clone-studio-selftest.wav")
            .display()
            .to_string()
    });
    step!(
        "export_generated",
        commands::export_generated(s(), info.id.clone(), export.clone())
    );
    log::info!("selftest: exported to {export}");
    // Deleting while it plays stops it.
    step!(
        "play_generated (to delete)",
        commands::play_generated(app.clone(), s(), info.id.clone())
    );
    step!(
        "delete_generated",
        commands::delete_generated(s(), info.id.clone())
    );
    next(&mut played, "playback-ended after delete_generated", 5).await?;
    let list = step!("list_generated", commands::list_generated(s()));
    if list.iter().any(|c| c.id == info.id) {
        return Err("deleted audio still listed".into());
    }

    let renamed = step!(
        "rename_voice",
        commands::rename_voice(
            app.clone(),
            s(),
            voice_a.id.clone(),
            "  Selftest A2 ".into()
        )
    );
    if renamed.name != "Selftest A2" || renamed.id != voice_a.id {
        return Err(format!("rename_voice returned {renamed:?}"));
    }
    for v in [&voice_a, &voice_b] {
        step!(
            "delete_voice",
            commands::delete_voice(app.clone(), s(), v.id.clone())
        );
    }
    step!(
        "delete_voice (already gone)",
        commands::delete_voice(app.clone(), s(), voice_a.id.clone())
    );
    let voices = step!("list_voices", commands::list_voices(s()));
    if voices
        .iter()
        .any(|v| v.id == voice_a.id || v.id == voice_b.id)
    {
        return Err("deleted voices still listed".into());
    }
    // A voice's audios outlive it.
    let list = step!("list_generated", commands::list_generated(s()));
    if !list.iter().any(|c| c.id == info_b.id) {
        return Err("deleting a voice removed its audios".into());
    }
    if commands::generate_speech(app.clone(), s(), voice_b.id.clone(), text)
        .await
        .is_ok()
    {
        return Err("generated with a deleted voice".into());
    }
    Ok(())
}

/// The audio devices and the volume (`CLONE_STUDIO_SELFTEST=audio`).
async fn run_audio(app: &AppHandle) -> Res {
    use cs_server::audio_devices::{AudioDevicesHost, DeviceKind, SwitchFor, Target};
    use cs_server::tools::SystemVolumeHost;
    let s = || app.state::<AppState>();
    let mut played = events(app, EV_PLAYBACK_ENDED);

    // A build without the ZONOS3-Mini runtime (no bundled one in the app's
    // resources, no development build): the setup's voice step fails at
    // once, before any download, and the install page has Kokoro to offer
    // instead. With a runtime (the Windows bundle) the step would install
    // ZONOS3-Mini and download its weights: not part of this check.
    let runtime = s().engine.zonos_runtime().bundle().map(|p| p.to_path_buf());
    let has_runtime = commands::blocking(move || {
        cs_engine::zonos::runtime::find_source(runtime.as_deref(), None).is_ok()
    })
    .await
    .unwrap_or(false);
    if has_runtime {
        log::info!(
            "selftest: a ZONOS3-Mini runtime is available; the Kokoro fallback is not checked"
        );
    } else if !s().engine.setup_status().await.voice_model_ready {
        let t = Instant::now();
        match commands::run_setup(app.clone(), s(), Some("en".into()), None, None, None).await {
            Ok(()) => return Err("run_setup installed a voice model without its runtime".into()),
            Err(e) => log::info!(
                "selftest: run_setup failed as expected in {:.2} s: {e}",
                t.elapsed().as_secs_f32()
            ),
        }
        let setup: commands::SetupStatusDto = s().engine.setup_status().await.into();
        if setup.voice_model_ready || setup.fallback_voice_model.id != "kokoro" {
            return Err(format!(
                "no Kokoro fallback offered: {:?}",
                setup.fallback_voice_model
            ));
        }
        log::info!(
            "selftest: fallback offered: {} ({} bytes)",
            setup.fallback_voice_model.name,
            setup.fallback_voice_model.bytes
        );
    }

    let raw = step!("list_audio_devices", commands::list_audio_devices());
    for d in raw.inputs.iter().chain(&raw.outputs) {
        log::info!(
            "selftest: device {} {:?}{}",
            d.id,
            d.name,
            if d.is_default { " (default)" } else { "" }
        );
    }
    let host = crate::audio_devices::AppAudioDevices { app: app.clone() };
    let list = step!("assistant's device list", host.list());
    if list.inputs.len() != raw.inputs.len() || list.outputs.len() != raw.outputs.len() {
        return Err("the two device lists differ".into());
    }
    if raw.outputs.is_empty() {
        return Err("no audio output".into());
    }
    for kind in [DeviceKind::Input, DeviceKind::Output] {
        let ds = list.of(kind);
        // The one in use first, marked (lists rule).
        if ds.first().is_some_and(|d| !d.selected) {
            return Err(format!("{}: the device in use is not first", kind.as_str()));
        }
    }
    log::info!(
        "selftest: {} inputs, {} outputs; in use: {:?} / {:?}",
        list.inputs.len(),
        list.outputs.len(),
        list.selected(DeviceKind::Input).map(|d| &d.name),
        list.selected(DeviceKind::Output).map(|d| &d.name)
    );

    for kind in [DeviceKind::Input, DeviceKind::Output] {
        let chosen = |st: &crate::settings::Settings| match kind {
            DeviceKind::Input => st.input_device_id.clone(),
            DeviceKind::Output => st.output_device_id.clone(),
        };
        let before = chosen(&*s().settings.lock().await);
        // Another device than the one in use, else the one there is, named.
        let ds = list.of(kind);
        let Some(other) = ds.iter().find(|d| !d.selected).or(ds.first()) else {
            log::info!("selftest: no {} device: switch skipped", kind.as_str());
            continue;
        };
        let sw = step!(
            &format!("switch {} to {:?}", kind.as_str(), other.name),
            host.switch(
                kind,
                Target::Device(other.id.clone()),
                SwitchFor::Conversation
            )
        );
        log::info!("selftest: {:?}", sw.say);
        if chosen(&*s().settings.lock().await).as_deref() != Some(other.id.as_str()) {
            return Err(format!("{}: the setting did not follow", kind.as_str()));
        }
        if kind == DeviceKind::Output {
            step!("test sound on the new output", host.test_output());
            next(&mut played, "playback-ended on the new output", 10).await?;
        }
        step!(
            &format!("switch {} back", kind.as_str()),
            host.switch(kind, Target::Previous, SwitchFor::Conversation)
        );
        if chosen(&*s().settings.lock().await) != before {
            return Err(format!("{}: not switched back", kind.as_str()));
        }
        if kind == DeviceKind::Output {
            step!("test sound on the old output", host.test_output());
            next(&mut played, "playback-ended on the old output", 10).await?;
        }
    }

    let n0 = step!(
        "get_output_volume",
        crate::volume::get_output_volume(app.clone())
    );
    let target = if n0 >= 50 { n0 - 10 } else { n0 + 10 };
    let checked = async {
        let set = step!(
            &format!("set_output_volume({target})"),
            crate::volume::set_output_volume(app.clone(), target)
        );
        let read = step!(
            "get_output_volume (read back)",
            crate::volume::get_output_volume(app.clone())
        );
        // The OS keeps a float: a point of rounding either way.
        if set.abs_diff(target) > 1 || read.abs_diff(target) > 1 {
            return Err(format!(
                "volume: asked {target}, set {set}, read {read} (was {n0})"
            ));
        }
        let tool = crate::volume::AppVolume(app.clone());
        let by_tool = step!("the assistant's volume tool (set)", tool.adjust(Some(n0)));
        let restored = step!("the assistant's volume tool (read)", tool.adjust(None));
        log::info!("selftest: volume {n0} -> {set} -> {by_tool}, read {restored}");
        if restored.abs_diff(n0) > 1 {
            return Err(format!("volume not restored: {restored} (was {n0})"));
        }
        Ok::<(), String>(())
    }
    .await;
    if checked.is_err() {
        // Whatever step failed, the user's level comes back.
        let back = crate::volume::set_output_volume(app.clone(), n0).await;
        log::info!("selftest: system volume set back to {n0}: {back:?}");
    }
    checked
}

/// Puts a WAV in the reference slot the way a recording ends (trimmed, cut).
fn load_reference(app: &AppHandle, path: &str) -> Res {
    let clip = cs_audio::Clip::load_wav(path).map_err(|e| format!("{path}: {e}"))?;
    let (clip, info) = clips::finalize(Slot::Reference, clip);
    log::info!(
        "selftest: reference {path} ({:.1} s kept, {:.2} s trimmed, {:.2} s cut)",
        info.duration_secs,
        info.trimmed_secs,
        info.cut_secs
    );
    app.state::<AppState>().clips.set(Slot::Reference, clip);
    Ok(())
}

/// `CLONE_STUDIO_SELFTEST=zonos`: a fresh installation's voice step with
/// the app's bundled ZONOS3-Mini runtime (`tauri.windows.conf.json`), then
/// one sentence with a default voice, written to the Generated list and not
/// played. `run_setup` installs everything the wizard does (speech-to-text,
/// CAM++, Sortformer): put the weights in the test data root first to spare
/// the downloads. Use a test data root (`--first-run`, `CLONE_STUDIO_DATA_DIR`).
async fn run_zonos(app: &AppHandle) -> Res {
    let s = || app.state::<AppState>();
    let voice = zonos_voice(app).await?;
    if env("CLONE_STUDIO_SELFTEST_EXIT_EARLY").is_some() {
        // The app closing while the server still starts (it once held the
        // engine past the exit's wait): the start is left running.
        let engine = s().engine.clone();
        tauri::async_runtime::spawn(async move {
            let _ = engine.preload_tts(ModelId::Zonos3Mini, &|_| {}).await;
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        log::info!("selftest: exiting while ZONOS3-Mini starts");
        return Ok(());
    }
    let t = Instant::now();
    let clip = step!(
        "generate_speech",
        commands::generate_speech(
            app.clone(),
            s(),
            voice.clone(),
            "Hello, this sentence comes from the Windows build.".into()
        )
    );
    log::info!(
        "selftest: generated {:.2} s of speech with {voice} in {:.1} s",
        clip.duration_secs,
        t.elapsed().as_secs_f32()
    );
    Ok(())
}

/// The setup (ZONOS3-Mini from the bundled runtime, the speech-to-text
/// model) and an English ready-made voice adopted as the assistant's: its id.
pub(crate) async fn zonos_voice(app: &AppHandle) -> Result<String, String> {
    let s = || app.state::<AppState>();
    let t = Instant::now();
    commands::run_setup(app.clone(), s(), Some("en".into()), None, None, None)
        .await
        .map_err(|e| format!("run_setup: {e}"))?;
    log::info!(
        "selftest: run_setup done in {:.1} s",
        t.elapsed().as_secs_f32()
    );
    let backend = s().engine.zonos_runtime().backend();
    log::info!("selftest: ZONOS3-Mini runtime backend {backend:?}");
    let ready = step!(
        "list_ready_voices",
        crate::owner::list_ready_voices(app.clone(), None)
    );
    if ready.model != ModelId::Zonos3Mini || !ready.installed {
        return Err(format!(
            "the first voice's model is {:?} (installed: {})",
            ready.model, ready.installed
        ));
    }
    let key = ready
        .voices
        .iter()
        .find(|v| v.language == "en")
        .or_else(|| ready.voices.first())
        .map(|v| v.key.clone())
        .ok_or("no ready-made voice")?;
    let name = step!(
        "adopt_ready_voice",
        crate::owner::adopt_ready_voice(app, &key)
    );
    let voice = s()
        .settings
        .lock()
        .await
        .assistant_voice_id
        .clone()
        .ok_or("the adopted voice is not the assistant's")?;
    log::info!("selftest: adopted {name} ({voice})");
    Ok(voice)
}

/// `CLONE_STUDIO_SELFTEST=page`: the page view (`page_selftest.rs`).
async fn run_page(app: &AppHandle) -> Res {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        // The window's UI has loaded and placed itself first.
        tokio::time::sleep(Duration::from_secs(3)).await;
        crate::page::selftest::run(app).await
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = app;
        Err("no embedded page view on this platform".into())
    }
}
