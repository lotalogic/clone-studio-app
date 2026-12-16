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

//! The audio devices for the in-app assistant (cs-server `audio_devices`
//! decides): listing, switching through the Audio settings path
//! (`audio.inputDevice` / `audio.outputDevice`, so the hands-free listener
//! moves to a new microphone and playback uses a new output from the next
//! sound), the previous device kept for "reviens à l'ancien micro", and the
//! safety net: a microphone that cannot open is switched back at once, one
//! that hears nothing for about 10 s once the assistant is quiet is
//! switched back and the assistant says so. A chosen device that stops
//! working later (unplugged, switched off, silent) is not forgotten: the
//! session falls back to the system default and comes back to it
//! (`device_fallback`); choosing it again tries it at once.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use cs_agent::PromptLanguage;
use cs_agent::audio_commands::{self, AudioCommand};
use cs_agent::lang::{Say, say};
use cs_agent::voice_commands::NameMatcher;
use cs_server::audio_devices::{
    self as devices, AudioDeviceList, AudioDevicesHost, CheckState, DeviceKind, InputCheck, Match,
    SwitchFor, Switched, Target,
};
use cs_server::stage::Tone;
use cs_server::{ApiError, ApiResult};
use serde_json::Value;
use tauri::{AppHandle, Manager};

use crate::assistant::{self, Assistant};
use crate::clips::Source;
use crate::commands::{self, blocking};
use crate::handsfree;
use crate::settings::Settings;
use crate::state::AppState;

/// What the switches remember: the device before the last switch of each
/// kind, and which input check is current (a newer switch ends the older).
#[derive(Default)]
pub struct DeviceMemory {
    previous: Mutex<HashMap<&'static str, Option<String>>>,
    check: AtomicU64,
}

fn key(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Input => "audio.inputDevice",
        DeviceKind::Output => "audio.outputDevice",
    }
}

fn chosen(s: &Settings, kind: DeviceKind) -> Option<String> {
    match kind {
        DeviceKind::Input => s.input_device_id.clone(),
        DeviceKind::Output => s.output_device_id.clone(),
    }
}

/// The assistant language: what the device sentences are said in.
async fn lang(app: &AppHandle) -> PromptLanguage {
    PromptLanguage::from_code(&assistant::language_of(
        &*app.state::<AppState>().settings.lock().await,
    ))
}

/// The listing, as the Audio settings screen has it.
pub async fn list(app: &AppHandle) -> ApiResult<AudioDeviceList> {
    let s = app.state::<AppState>().settings.lock().await.clone();
    let (inputs, outputs) = blocking(|| {
        let side = |l: Vec<cs_audio::DeviceInfo>| -> Vec<(String, String, bool)> {
            l.into_iter()
                .map(|d| (d.id, d.name, d.is_default))
                .collect()
        };
        Ok::<_, cs_audio::AudioError>((
            side(cs_audio::list_input_devices()?),
            side(cs_audio::list_output_devices()?),
        ))
    })
    .await
    .map_err(|e| ApiError::failed(e.to_string()))?
    .map_err(|e| ApiError::failed(e.to_string()))?;
    Ok(devices::build(
        &inputs,
        &outputs,
        s.input_device_id.as_deref(),
        s.output_device_id.as_deref(),
    ))
}

/// The name of device `id` of `kind` (`None`: the system default's).
fn name_of(
    list: &AudioDeviceList,
    kind: DeviceKind,
    id: Option<&str>,
    lang: PromptLanguage,
) -> String {
    let found = match id {
        Some(id) => list.of(kind).iter().find(|d| d.id == id),
        None => list.of(kind).iter().find(|d| d.is_default),
    };
    match (found, id) {
        (Some(d), _) => d.name.clone(),
        (None, None) => say(lang, Say::DeviceDefault, &[]),
        (None, Some(_)) => say(lang, Say::DevicePrevious, &[]),
    }
}

/// The settings path of the Audio settings screen.
async fn apply(app: &AppHandle, kind: DeviceKind, id: Option<&str>) -> ApiResult<()> {
    let mut p = serde_json::Map::new();
    p.insert(key(kind).into(), id.map(Value::from).unwrap_or(Value::Null));
    crate::settings_api::patch_user(app, p)
        .await
        .map_err(crate::local_api::api_error)
}

/// The microphone `id` opens: the hands-free listener moved to it (when it
/// was on), else a level monitor opened and closed on it.
async fn input_opens(
    app: &AppHandle,
    id: Option<&str>,
    listener_was_on: bool,
) -> Result<(), String> {
    let hf = app.state::<handsfree::HandsFree>();
    if listener_was_on {
        let st = hf.status();
        return if st.mic_open {
            Ok(())
        } else {
            Err(st.error.unwrap_or_else(|| "it did not open".into()))
        };
    }
    let state = app.state::<AppState>();
    // The settings screen's own monitor, or a take, has the microphone: no
    // probe then (the next use reports a failure).
    if state.monitor_on.load(Ordering::SeqCst) || state.clips.current().is_some() {
        return Ok(());
    }
    let audio = state.audio.clone();
    let id = id.map(String::from);
    blocking(move || {
        audio.start_monitor(id.as_deref(), |_| {})?;
        audio.stop_monitor()
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

pub struct AppAudioDevices {
    pub app: AppHandle,
}

#[async_trait]
impl AudioDevicesHost for AppAudioDevices {
    async fn list(&self) -> ApiResult<AudioDeviceList> {
        list(&self.app).await
    }

    async fn switch(&self, kind: DeviceKind, to: Target, why: SwitchFor) -> ApiResult<Switched> {
        switch(&self.app, kind, to, why).await
    }

    async fn test_output(&self) -> ApiResult<()> {
        let state = self.app.state::<AppState>();
        commands::play(&state, &self.app, cs_audio::test_tone(), Source::TestSound)
            .await
            .map(|_| ())
            .map_err(crate::local_api::api_error)
    }

    async fn language(&self) -> cs_lang::Lang {
        lang(&self.app).await
    }
}

pub async fn switch(
    app: &AppHandle,
    kind: DeviceKind,
    to: Target,
    why: SwitchFor,
) -> ApiResult<Switched> {
    let lang = lang(app).await;
    let mem = app.state::<DeviceMemory>();
    let current = chosen(&*app.state::<AppState>().settings.lock().await, kind);
    let list = list(app).await?;
    let new_id = match to {
        Target::Default => None,
        Target::Device(id) => Some(id),
        Target::Previous => mem
            .previous
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key(kind))
            .cloned()
            .ok_or_else(|| ApiError::not_found(say(lang, Say::DeviceNoPrevious, &[])))?,
    };
    let new_name = name_of(&list, kind, new_id.as_deref(), lang);
    let old_name = name_of(&list, kind, current.as_deref(), lang);
    let dir = match kind {
        DeviceKind::Input => crate::commands::Direction::Input,
        DeviceKind::Output => crate::commands::Direction::Output,
    };
    // The chosen device again while the session fell back from it: an
    // explicit retry, not "already in use" (only when it is listed: one
    // that is gone would fall back again at once).
    let listed = new_id
        .as_deref()
        .is_some_and(|id| list.of(kind).iter().any(|d| d.id == id));
    if new_id == current && listed && crate::device_fallback::retry_chosen(app, dir).await {
        return Ok(Switched {
            kind,
            device: new_name.clone(),
            follows_default: false,
            previous: None,
            unchanged: false,
            say: say(lang, Say::DeviceNowUsing, &[("device", &new_name)]),
        });
    }
    if new_id == current {
        return Ok(Switched {
            kind,
            device: new_name.clone(),
            follows_default: new_id.is_none(),
            previous: None,
            unchanged: true,
            say: say(lang, Say::DeviceAlready, &[("device", &new_name)]),
        });
    }
    let listener_was_on = app.state::<handsfree::HandsFree>().status().mic_open;
    apply(app, kind, new_id.as_deref()).await?;
    log::info!("audio devices: {} switched by the assistant", kind.as_str());
    if kind == DeviceKind::Input
        && let Err(e) = input_opens(app, new_id.as_deref(), listener_was_on).await
    {
        // Deaf on a microphone that does not open: back at once.
        log::warn!("audio devices: the new input did not open ({e}); switched back");
        let _ = apply(app, kind, current.as_deref()).await;
        if listener_was_on && !app.state::<handsfree::HandsFree>().status().mic_open {
            let _ = handsfree::start(app).await;
        }
        return Err(ApiError::failed(say(
            lang,
            Say::DeviceOpenFailed,
            &[
                ("device", &new_name),
                ("error", &e.to_string()),
                ("previous", &old_name),
            ],
        )));
    }
    mem.previous
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key(kind), current.clone());
    let epoch = mem.check.fetch_add(1, Ordering::SeqCst) + 1;
    let line = match kind {
        DeviceKind::Output => Say::DeviceHearMe,
        DeviceKind::Input if why == SwitchFor::Take => Say::DeviceRecordWith,
        DeviceKind::Input if listener_was_on => {
            spawn_input_check(app, epoch, new_id.clone(), current.clone());
            Say::DeviceListeningOn
        }
        DeviceKind::Input => Say::DeviceNowUsing,
    };
    let say = say(lang, line, &[("device", &new_name)]);
    Ok(Switched {
        kind,
        device: new_name,
        follows_default: new_id.is_none(),
        previous: Some(old_name),
        unchanged: false,
        say,
    })
}

/// Speech on the new microphone within the window, or back to the old one.
fn spawn_input_check(app: &AppHandle, epoch: u64, new_id: Option<String>, old_id: Option<String>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let started = Instant::now();
        let mut check = InputCheck::new();
        let mut heard = false;
        loop {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if app.state::<DeviceMemory>().check.load(Ordering::SeqCst) != epoch {
                return;
            }
            let a = app.state::<Assistant>();
            heard |= a.hears_voice();
            let quiet =
                !assistant::slot_busy(&app) && app.state::<AppState>().clips.playing().is_none();
            match check.poll(started.elapsed(), heard, quiet) {
                CheckState::Waiting => continue,
                CheckState::Heard => {
                    log::info!("audio devices: the new input hears the user");
                    return;
                }
                CheckState::GaveUp => return,
                CheckState::Silent => break,
            }
        }
        let still = chosen(
            &*app.state::<AppState>().settings.lock().await,
            DeviceKind::Input,
        );
        if still != new_id {
            return;
        }
        let lang = lang(&app).await;
        let list = list(&app).await.ok();
        let names = |id: Option<&str>| {
            list.as_ref()
                .map(|l| name_of(l, DeviceKind::Input, id, lang))
                .unwrap_or_default()
        };
        let (new_name, old_name) = (names(new_id.as_deref()), names(old_id.as_deref()));
        log::warn!("audio devices: nothing heard on the new input; switched back");
        if apply(&app, DeviceKind::Input, old_id.as_deref())
            .await
            .is_err()
        {
            return;
        }
        app.state::<DeviceMemory>()
            .previous
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key(DeviceKind::Input), new_id);
        let line = say(
            lang,
            Say::DeviceHeardNothing,
            &[("device", &new_name), ("previous", &old_name)],
        );
        crate::stage::toast(&app, Tone::Warning, &line);
        assistant::say_alone(&app, &line).await;
    });
}

/// A device command said or typed, answered in code ("quel micro
/// utilises-tu", "passe sur les AirPods"); `None`: not one, or a name that
/// fits no listed device (the model has the tools).
pub async fn spoken(
    app: &AppHandle,
    text: &str,
    name: &NameMatcher,
    settings: &Settings,
) -> Option<String> {
    let cmd = audio_commands::parse(text, name)?;
    let lang = PromptLanguage::from_code(&assistant::language_of(settings));
    // The device summary is cs-server's, French or English.
    let list = match list(app).await {
        Ok(l) => l,
        Err(e) => return Some(e.message),
    };
    match cmd {
        AudioCommand::List => Some(devices::summary(&list, lang)),
        AudioCommand::Which(kind) => {
            let n = name_of(&list, kind, chosen(settings, kind).as_deref(), lang);
            let line = match kind {
                DeviceKind::Input => Say::DeviceListeningWith,
                DeviceKind::Output => Say::DeviceSpeakingOn,
            };
            Some(say(lang, line, &[("device", &n)]))
        }
        // Shown: a few words. Without a stage, said: the only delivery.
        AudioCommand::Show => show(app).await.or(Some(devices::summary(&list, lang))),
        AudioCommand::Switch { kind, query } => {
            let kinds: &[DeviceKind] = match kind {
                Some(DeviceKind::Input) => &[DeviceKind::Input],
                Some(DeviceKind::Output) => &[DeviceKind::Output],
                // "Passe sur les AirPods": the output first (where it
                // speaks), the input if no output fits.
                None => &[DeviceKind::Output, DeviceKind::Input],
            };
            for &k in kinds {
                let ds = list.of(k);
                let target = match devices::match_device(lang, &query, ds) {
                    Match::One(i) => Target::Device(ds[i].id.clone()),
                    Match::Default | Match::Previous if kind.is_none() => return None,
                    Match::Default => Target::Default,
                    Match::Previous => Target::Previous,
                    Match::Ambiguous(found) => {
                        let names: Vec<&str> = found.iter().map(|&i| ds[i].name.as_str()).collect();
                        return Some(say(
                            lang,
                            Say::DeviceWhich,
                            &[("choices", &cs_agent::lang::or_list(lang, &names))],
                        ));
                    }
                    Match::NoMatch => continue,
                };
                return Some(
                    match switch(app, k, target, SwitchFor::Conversation).await {
                        Ok(s) => s.say,
                        Err(e) => e.message,
                    },
                );
            }
            None
        }
    }
}

/// Windows' privacy settings in the way of the microphone, if any: with
/// "Microphone access" or "Let desktop apps access your microphone" off,
/// WASAPI opens the device and delivers pure silence, no error. The
/// listener would then hear nothing and the "heard nothing" safety net
/// would switch a new microphone back (harmless: every input is silent
/// then), so the cause is logged once at launch instead of left to guess.
#[cfg(windows)]
pub fn microphone_blocked() -> Option<&'static str> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
    };
    use windows::core::{HSTRING, PCWSTR, w};
    const STORE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
    let denied = |root: HKEY, key: &str| {
        let key = HSTRING::from(key);
        let mut buf = [0u16; 16];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: the buffer and its byte length are passed together.
        let r = unsafe {
            RegGetValueW(
                root,
                PCWSTR(key.as_ptr()),
                w!("Value"),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut len),
            )
        };
        r.is_ok() && String::from_utf16_lossy(&buf[..(len as usize / 2)]).starts_with("Deny")
    };
    if denied(HKEY_LOCAL_MACHINE, STORE) {
        Some("Microphone access is off for this device (Settings, Privacy & security, Microphone)")
    } else if denied(HKEY_CURRENT_USER, STORE) {
        Some("Microphone access is off (Settings, Privacy & security, Microphone)")
    } else if denied(HKEY_CURRENT_USER, &format!(r"{STORE}\NonPackaged")) {
        Some(
            "\"Let desktop apps access your microphone\" is off (Settings, Privacy & security, Microphone)",
        )
    } else {
        None
    }
}

/// The stage's device scene (`audio_devices` workflow); its first prompt.
async fn show(app: &AppHandle) -> Option<String> {
    let h = app.try_state::<crate::stage::StageHost>()?;
    if !app.state::<AppState>().settings.lock().await.stage_enabled {
        return None;
    }
    let out = h
        .workflows
        .start(
            "audio_devices",
            &serde_json::Map::new(),
            cs_server::workflows::Origin::Voice,
        )
        .await
        .ok()?;
    crate::stage::window_command(app, cs_agent::voice_commands::WindowCommand::Show).await;
    out.say
}
