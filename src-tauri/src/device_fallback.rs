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

//! A chosen audio device that stops working, over the app: the system
//! default is used for the session, the user's choice is kept, and the
//! chosen device is used again once it works. The decisions are cs-audio's
//! ([`cs_audio::Fallback`], [`cs_audio::InputHealth`]); this is the wiring:
//! a watcher that looks at the devices every 2 s while a device is chosen
//! (or a stream is dead), the hands-free listener moved, the level monitor
//! moved, one sentence said with the assistant's voice and one toast on the
//! stage, and `audio://device-fallback` for the window.
//!
//! Every path that opens a device asks [`DeviceFallback::effective`]
//! through `commands::on_device`, so recordings (a clone take, a voice
//! message, the first run's audio check) use the same device as the
//! listener.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use cs_agent::PromptLanguage;
use cs_agent::lang::{Say, say};
use cs_audio::{
    Dead, DeviceInfo, Fallback, FallbackAction as Action, FallbackWhy, InputHealth, Observation,
};
use cs_server::stage::Tone;
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::commands::{Direction, blocking, emit};
use crate::state::AppState;

pub const EV_DEVICE_FALLBACK: &str = "audio://device-fallback";

/// How often the devices are looked at while it matters.
const POLL: Duration = Duration::from_secs(2);

/// One kind's fallback, for the window and the settings document.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FallbackDto {
    /// The user's choice, kept.
    pub chosen_id: String,
    /// Its name, when it was listed this session.
    pub chosen_name: Option<String>,
    /// The system default used meanwhile, by name.
    pub using_name: Option<String>,
    /// `gone`, `failed`, `no-audio` or `silent`.
    pub reason: &'static str,
}

/// `audio://device-fallback` and `get_device_fallbacks`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FallbacksDto {
    pub input: Option<FallbackDto>,
    pub output: Option<FallbackDto>,
}

#[derive(Debug, Clone)]
enum Pending {
    Fell { dir: Direction, chosen: String },
    Back { dir: Direction, chosen: String },
}

struct Inner {
    input: Fallback,
    output: Fallback,
    /// Names of the devices listed this session: a device that is gone is
    /// still named.
    names: HashMap<String, String>,
    /// The system defaults' names, at the last look.
    default_input: Option<String>,
    default_output: Option<String>,
    pending: Vec<Pending>,
}

/// Held in `AppState`.
pub struct DeviceFallback {
    inner: Mutex<Inner>,
    /// Fed by the hands-free listener.
    health: Arc<Mutex<InputHealth>>,
    wake: tokio::sync::Notify,
}

impl Default for DeviceFallback {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner {
                input: Fallback::new(true),
                output: Fallback::new(false),
                names: HashMap::new(),
                default_input: None,
                default_output: None,
                pending: Vec::new(),
            }),
            health: Arc::new(Mutex::new(InputHealth::new())),
            wake: tokio::sync::Notify::new(),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Inner {
    fn of(&mut self, dir: Direction) -> &mut Fallback {
        match dir {
            Direction::Input => &mut self.input,
            Direction::Output => &mut self.output,
        }
    }

    fn dto(&self, dir: Direction) -> Option<FallbackDto> {
        let (f, using) = match dir {
            Direction::Input => (&self.input, &self.default_input),
            Direction::Output => (&self.output, &self.default_output),
        };
        let why = f.fallen_back()?;
        let chosen = f.left()?.to_string();
        Some(FallbackDto {
            chosen_name: self.names.get(&chosen).cloned(),
            chosen_id: chosen,
            using_name: using.clone(),
            reason: why.as_str(),
        })
    }
}

impl DeviceFallback {
    /// The device to open for `dir` when the user chose `saved`: `saved`,
    /// unless the session fell back from it (`None`: the system default).
    pub fn effective(&self, dir: Direction, saved: Option<String>) -> Option<String> {
        let inner = lock(&self.inner);
        let f = match dir {
            Direction::Input => &inner.input,
            Direction::Output => &inner.output,
        };
        f.effective(saved.as_deref()).map(str::to_string)
    }

    /// The listener's health tracker.
    pub fn health(&self) -> Arc<Mutex<InputHealth>> {
        self.health.clone()
    }

    pub fn view(&self) -> FallbacksDto {
        let inner = lock(&self.inner);
        FallbacksDto {
            input: inner.dto(Direction::Input),
            output: inner.dto(Direction::Output),
        }
    }

    /// The chosen device is not listed when a stream was to open on it
    /// (`commands::on_device`): the default now, said by the watcher.
    pub fn missing(&self, dir: Direction, saved: &str) {
        let mut inner = lock(&self.inner);
        if inner
            .of(dir)
            .failed(Instant::now(), Some(saved), FallbackWhy::Gone)
            != Action::Nothing
        {
            log::warn!(
                "audio devices: the chosen {} is not listed; using the system default for now (the choice is kept)",
                dir_label(dir)
            );
            inner.pending.push(Pending::Fell {
                dir,
                chosen: saved.to_string(),
            });
            drop(inner);
            self.wake.notify_one();
        }
    }

    /// The user chose a device of `dir` (a new one, or the same one again):
    /// the fallback ends. Returns whether one was active.
    fn user_chose(&self, dir: Direction) -> bool {
        let mut inner = lock(&self.inner);
        let was = inner.of(dir).fallen_back().is_some();
        inner.of(dir).user_chose();
        inner.pending.retain(|p| match p {
            Pending::Fell { dir: d, .. } | Pending::Back { dir: d, .. } => !same(*d, dir),
        });
        was
    }
}

fn same(a: Direction, b: Direction) -> bool {
    matches!(
        (a, b),
        (Direction::Input, Direction::Input) | (Direction::Output, Direction::Output)
    )
}

fn dir_label(dir: Direction) -> &'static str {
    match dir {
        Direction::Input => "input",
        Direction::Output => "output",
    }
}

fn fallback_of(app: &AppHandle) -> &DeviceFallback {
    &app.state::<AppState>().inner().device_fallback
}

/// The window and the settings document follow the fallback's state.
fn emit_view(app: &AppHandle) {
    emit(app, EV_DEVICE_FALLBACK, fallback_of(app).view());
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let doc = crate::settings_api::document(&app).await;
        emit(
            &app,
            crate::settings_api::EV_SETTINGS_CHANGED,
            crate::settings_api::SettingsChanged {
                document: doc,
                changed: vec!["audio.inputDevice".into(), "audio.outputDevice".into()],
                by: cs_server::Actor::User,
            },
        );
    });
}

/// The user's choice of `dir` changed (any path: the Audio settings, the
/// assistant's `set_audio_device`, a spoken switch): the fallback of that
/// kind ends, and its device is used from now.
pub fn chosen_changed(app: &AppHandle, dir: Direction) {
    if fallback_of(app).user_chose(dir) {
        log::info!(
            "audio devices: the user chose an {}; the fallback ends",
            dir_label(dir)
        );
        emit_view(app);
    }
}

/// The chosen device of `dir` is chosen again while the session fell back
/// from it ("reviens au casque"): tried again at once.
pub async fn retry_chosen(app: &AppHandle, dir: Direction) -> bool {
    if !fallback_of(app).user_chose(dir) {
        return false;
    }
    log::info!(
        "audio devices: the chosen {} is chosen again; trying it",
        dir_label(dir)
    );
    emit_view(app);
    if matches!(dir, Direction::Input) {
        move_input(app).await;
    }
    true
}

/// The listener's device failed under it (cs-audio's `Failed`): the
/// default now, and listening again there. The session already ended.
pub fn input_failed(app: &AppHandle, device: Option<String>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let chosen = state.settings.lock().await.input_device_id.clone();
        let fb = &state.device_fallback;
        let now = Instant::now();
        let action = match (&chosen, device) {
            (Some(_), _) => {
                lock(&fb.inner)
                    .input
                    .failed(now, chosen.as_deref(), FallbackWhy::Failed)
            }
            // Following the default: open again on the default of now.
            (None, Some(device)) => {
                let default = default_id(&app, Direction::Input).await;
                let dead = Dead {
                    why: FallbackWhy::Failed,
                    device,
                    secs: 0.0,
                    chunks: 0,
                };
                lock(&fb.inner).input.observe(
                    now,
                    Observation {
                        chosen: None,
                        present: false,
                        default_id: default.as_deref(),
                        dead: Some(&dead),
                    },
                )
            }
            (None, None) => Action::Nothing,
        };
        match action {
            Action::FallBack(_) => {
                log::warn!(
                    "audio devices: the chosen input failed; listening with the system default for now (the choice is kept)"
                );
                lock(&fb.inner).pending.push(Pending::Fell {
                    dir: Direction::Input,
                    chosen: chosen.unwrap_or_default(),
                });
            }
            Action::FollowDefault => {
                log::warn!("audio devices: the input failed; listening again on the system default")
            }
            Action::Bounded => {
                log::warn!(
                    "audio devices: the input failed, but {} automatic switches were made in the last minute; not reopening",
                    cs_audio::MAX_SWITCHES
                );
                return;
            }
            _ => return,
        }
        if let Err(e) = crate::handsfree::start_listening(&app, true).await {
            log::warn!("audio devices: hands-free could not reopen: {e}");
        }
        move_monitor(&app).await;
        fb.wake.notify_one();
    });
}

async fn default_id(_app: &AppHandle, dir: Direction) -> Option<String> {
    let list = blocking(move || match dir {
        Direction::Input => cs_audio::list_input_devices(),
        Direction::Output => cs_audio::list_output_devices(),
    })
    .await
    .ok()?
    .ok()?;
    list.into_iter().find(|d| d.is_default).map(|d| d.id)
}

/// Moves the running listener and the level monitor to the device the
/// session uses now.
async fn move_input(app: &AppHandle) {
    crate::handsfree::restart_if_on(app).await;
    move_monitor(app).await;
}

async fn move_monitor(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state.monitor_on.load(std::sync::atomic::Ordering::SeqCst)
        && let Err(e) = crate::commands::start_monitor(app.clone(), app.state::<AppState>()).await
    {
        log::warn!("audio devices: the level monitor could not move: {e}");
    }
}

/// Starts the watcher (once, at launch).
pub fn spawn_watcher(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            {
                let fb = fallback_of(&app);
                tokio::select! {
                    _ = tokio::time::sleep(POLL) => {}
                    _ = fb.wake.notified() => {}
                }
            }
            look(&app).await;
            announce(&app).await;
        }
    });
}

/// One look at the devices: what each kind's fallback decides, done.
async fn look(app: &AppHandle) {
    let state = app.state::<AppState>();
    let (chosen_in, chosen_out) = {
        let s = state.settings.lock().await;
        (s.input_device_id.clone(), s.output_device_id.clone())
    };
    let fb = &state.device_fallback;
    let now = Instant::now();
    let dead = lock(&fb.health).verdict(now);
    // Following the default with a healthy stream: nothing to look at.
    if chosen_in.is_none() && chosen_out.is_none() && dead.is_none() {
        let mut inner = lock(&fb.inner);
        let was = inner.input.fallen_back().is_some() || inner.output.fallen_back().is_some();
        inner.input.user_chose();
        inner.output.user_chose();
        drop(inner);
        if was {
            emit_view(app);
        }
        return;
    }
    let Ok(Ok((inputs, outputs))) = blocking(|| {
        Ok::<_, cs_audio::AudioError>((
            cs_audio::list_input_devices()?,
            cs_audio::list_output_devices()?,
        ))
    })
    .await
    else {
        return;
    };
    let default = |l: &[DeviceInfo]| l.iter().find(|d| d.is_default).map(|d| d.id.clone());
    let listed = |l: &[DeviceInfo], c: &Option<String>| {
        c.as_ref().is_some_and(|c| l.iter().any(|d| &d.id == c))
    };
    let (def_in, def_out) = (default(&inputs), default(&outputs));
    let (before, act_in, act_out) = {
        let mut inner = lock(&fb.inner);
        for d in inputs.iter().chain(outputs.iter()) {
            inner.names.insert(d.id.clone(), d.name.clone());
        }
        inner.default_input = inputs.iter().find(|d| d.is_default).map(|d| d.name.clone());
        inner.default_output = outputs
            .iter()
            .find(|d| d.is_default)
            .map(|d| d.name.clone());
        let before = (inner.dto(Direction::Input), inner.dto(Direction::Output));
        let a = inner.input.observe(
            now,
            Observation {
                chosen: chosen_in.as_deref(),
                present: listed(&inputs, &chosen_in),
                default_id: def_in.as_deref(),
                dead: dead.as_ref(),
            },
        );
        let b = inner.output.observe(
            now,
            Observation {
                chosen: chosen_out.as_deref(),
                present: listed(&outputs, &chosen_out),
                default_id: def_out.as_deref(),
                dead: None,
            },
        );
        (before, a, b)
    };
    act(
        app,
        Direction::Input,
        act_in,
        chosen_in.as_deref(),
        dead.as_ref(),
    )
    .await;
    act(app, Direction::Output, act_out, chosen_out.as_deref(), None).await;
    let after = fb.view();
    if (before.0, before.1) != (after.input.clone(), after.output.clone()) {
        emit_view(app);
    }
}

async fn act(
    app: &AppHandle,
    dir: Direction,
    action: Action,
    chosen: Option<&str>,
    dead: Option<&Dead>,
) {
    let fb = fallback_of(app);
    let kind = dir_label(dir);
    match action {
        Action::Nothing => {}
        Action::FallBack(why) => {
            match dead {
                Some(d) if matches!(why, FallbackWhy::NoAudio | FallbackWhy::Silent) => {
                    log::warn!(
                        "audio devices: the chosen {kind} is unusable ({}: {:.1} s, {} chunks received since it opened); using the system default for now (the choice is kept)",
                        why.as_str(),
                        d.secs,
                        d.chunks
                    )
                }
                _ => log::warn!(
                    "audio devices: the chosen {kind} is unusable ({}: not listed for {} looks); using the system default for now (the choice is kept)",
                    why.as_str(),
                    cs_audio::GONE_OBSERVATIONS
                ),
            }
            lock(&fb.inner).pending.push(Pending::Fell {
                dir,
                chosen: chosen.unwrap_or_default().to_string(),
            });
            if matches!(dir, Direction::Input) {
                move_input(app).await;
            }
        }
        Action::Probe(id) => {
            let probe_id = id.clone();
            let probe = blocking(move || cs_audio::probe_input(&probe_id, cs_audio::PROBE_SECS))
                .await
                .ok();
            let alive = match &probe {
                Some(Ok(p)) => {
                    log::info!(
                        "audio devices: probe of the chosen input: {} callbacks, {} frames, peak {:.1} dBFS ({})",
                        p.callbacks,
                        p.frames,
                        20.0 * f64::from(p.peak.max(1e-12)).log10(),
                        if p.alive() { "alive" } else { "silent" }
                    );
                    p.alive()
                }
                Some(Err(e)) => {
                    log::info!("audio devices: probe of the chosen input failed: {e}");
                    false
                }
                None => false,
            };
            let then = lock(&fb.inner).input.probed(Instant::now(), alive);
            if then == Action::Return {
                Box::pin(act(app, dir, then, Some(&id), None)).await;
            }
        }
        Action::Return => {
            log::info!("audio devices: the chosen {kind} works again; using it again");
            lock(&fb.inner).pending.push(Pending::Back {
                dir,
                chosen: chosen.unwrap_or_default().to_string(),
            });
            if matches!(dir, Direction::Input) {
                move_input(app).await;
            }
        }
        Action::FollowDefault => {
            if let Some(d) = dead {
                log::warn!(
                    "audio devices: the {kind} listened to is unusable ({}: {:.1} s) and the system default moved; opening it again on the default",
                    d.why.as_str(),
                    d.secs
                );
            }
            move_input(app).await;
        }
        Action::SilentKept => log::info!(
            "audio devices: the chosen {kind} has delivered only digital silence for {:.0} s, but the system default never was it this session; kept (a microphone muted by its own button looks the same)",
            dead.map_or(cs_audio::SILENT_SECS, |d| d.secs)
        ),
        Action::Bounded => log::warn!(
            "audio devices: {} automatic switches of the {kind} in the last {} s; no return is tried until the minute has room",
            cs_audio::MAX_SWITCHES,
            cs_audio::SWITCH_WINDOW_SECS
        ),
    }
}

/// Says and shows what changed since the last look, once.
async fn announce(app: &AppHandle) {
    let fb = fallback_of(app);
    let (pending, names, def_in, def_out) = {
        let mut inner = lock(&fb.inner);
        if inner.pending.is_empty() {
            return;
        }
        (
            std::mem::take(&mut inner.pending),
            inner.names.clone(),
            inner.default_input.clone(),
            inner.default_output.clone(),
        )
    };
    let state = app.state::<AppState>();
    let lang = PromptLanguage::from_code(&crate::assistant::language_of(
        &*state.settings.lock().await,
    ));
    let lines = sentences(lang, &pending, &names, def_in, def_out);
    emit_view(app);
    for (tone, line) in lines {
        crate::stage::toast(app, tone, &line);
        crate::assistant::say_alone(app, &line).await;
    }
}

/// The sentences for what changed: a fallback of both kinds at once (a
/// headset switched off) is one sentence, as is a return of both.
fn sentences(
    lang: PromptLanguage,
    pending: &[Pending],
    names: &HashMap<String, String>,
    def_in: Option<String>,
    def_out: Option<String>,
) -> Vec<(Tone, String)> {
    let chosen_name = |dir: Direction, id: &str| {
        names.get(id).cloned().unwrap_or_else(|| {
            say(
                lang,
                match dir {
                    Direction::Input => Say::DeviceChosenInput,
                    Direction::Output => Say::DeviceChosenOutput,
                },
                &[],
            )
        })
    };
    let default_name = |n: Option<String>| n.unwrap_or_else(|| say(lang, Say::DeviceDefault, &[]));
    let fell = |want: Direction| {
        pending.iter().rev().find_map(|p| match p {
            Pending::Fell { dir, chosen } if same(*dir, want) => Some(chosen.clone()),
            _ => None,
        })
    };
    let back = |want: Direction| {
        pending.iter().rev().find_map(|p| match p {
            Pending::Back { dir, chosen } if same(*dir, want) => Some(chosen.clone()),
            _ => None,
        })
    };
    let mut out = Vec::new();
    match (fell(Direction::Input), fell(Direction::Output)) {
        (Some(i), Some(_)) => out.push((
            Tone::Warning,
            say(
                lang,
                Say::DeviceBothFallback,
                &[
                    ("device", &chosen_name(Direction::Input, &i)),
                    ("input", &default_name(def_in)),
                    ("output", &default_name(def_out)),
                ],
            ),
        )),
        (Some(i), None) => out.push((
            Tone::Warning,
            say(
                lang,
                Say::DeviceInputFallback,
                &[
                    ("device", &chosen_name(Direction::Input, &i)),
                    ("fallback", &default_name(def_in)),
                ],
            ),
        )),
        (None, Some(o)) => out.push((
            Tone::Warning,
            say(
                lang,
                Say::DeviceOutputFallback,
                &[
                    ("device", &chosen_name(Direction::Output, &o)),
                    ("fallback", &default_name(def_out)),
                ],
            ),
        )),
        (None, None) => {}
    }
    let back_in = back(Direction::Input).map(|i| chosen_name(Direction::Input, &i));
    let back_out = back(Direction::Output).map(|o| chosen_name(Direction::Output, &o));
    let mut said: Vec<String> = Vec::new();
    for name in [back_in, back_out].into_iter().flatten() {
        // A headset is one name for both of its sides: said once.
        if !said.contains(&name) {
            out.push((Tone::Info, say(lang, Say::DeviceBack, &[("device", &name)])));
            said.push(name);
        }
    }
    out
}

#[tauri::command]
pub async fn get_device_fallbacks(
    state: tauri::State<'_, AppState>,
) -> crate::error::Result<FallbacksDto> {
    Ok(state.device_fallback.view())
}

/// The window's "Try again": the chosen device of `kind` (`input` or
/// `output`) is used again at once; if it is still unusable, the fallback
/// comes back by the same rules.
#[tauri::command]
pub async fn retry_chosen_device(app: AppHandle, kind: String) -> crate::error::Result<bool> {
    let dir = match kind.as_str() {
        "input" => Direction::Input,
        "output" => Direction::Output,
        other => {
            return Err(crate::error::Error::InvalidArgument(format!(
                "unknown device kind: {other}"
            )));
        }
    };
    Ok(retry_chosen(&app, dir).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_headset_dropping_is_one_sentence_and_coming_back_too() {
        let names: HashMap<String, String> = [
            ("hs-in".to_string(), "Headset".to_string()),
            ("hs-out".to_string(), "Headset".to_string()),
        ]
        .into();
        let fell = [
            Pending::Fell {
                dir: Direction::Input,
                chosen: "hs-in".into(),
            },
            Pending::Fell {
                dir: Direction::Output,
                chosen: "hs-out".into(),
            },
        ];
        let lines = sentences(
            PromptLanguage::English,
            &fell,
            &names,
            Some("Built-in Microphone".into()),
            Some("Built-in Speakers".into()),
        );
        assert_eq!(lines.len(), 1);
        assert_eq!(
            lines[0].1,
            "Headset is not available; I'm listening with Built-in Microphone and speaking on Built-in Speakers for now."
        );
        let back = [
            Pending::Back {
                dir: Direction::Input,
                chosen: "hs-in".into(),
            },
            Pending::Back {
                dir: Direction::Output,
                chosen: "hs-out".into(),
            },
        ];
        let lines = sentences(PromptLanguage::English, &back, &names, None, None);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].1, "Headset is back; I'm using it again.");
    }

    #[test]
    fn a_device_never_listed_is_named_by_its_kind() {
        let fell = [Pending::Fell {
            dir: Direction::Input,
            chosen: "x".into(),
        }];
        let lines = sentences(PromptLanguage::French, &fell, &HashMap::new(), None, None);
        assert_eq!(
            lines[0].1,
            "le micro choisi n’est pas disponible ; j’écoute avec l’appareil par défaut en attendant."
        );
    }

    #[test]
    fn a_users_choice_ends_the_fallback_and_drops_what_was_to_be_said() {
        let fb = DeviceFallback::default();
        fb.missing(Direction::Input, "hs");
        assert_eq!(fb.effective(Direction::Input, Some("hs".into())), None);
        assert_eq!(
            fb.effective(Direction::Output, Some("spk".into()))
                .as_deref(),
            Some("spk")
        );
        let v = fb.view();
        assert_eq!(v.input.as_ref().map(|i| i.reason), Some("gone"));
        assert_eq!(v.output, None);
        assert!(fb.user_chose(Direction::Input));
        assert!(lock(&fb.inner).pending.is_empty());
        assert_eq!(
            fb.effective(Direction::Input, Some("hs".into())).as_deref(),
            Some("hs")
        );
        assert_eq!(fb.view(), FallbacksDto::default());
        assert!(!fb.user_chose(Direction::Input));
    }

    #[test]
    fn the_dto_shape_matches_api_ts() {
        let v = FallbacksDto {
            input: Some(FallbackDto {
                chosen_id: "hs".into(),
                chosen_name: Some("Headset".into()),
                using_name: Some("Built-in".into()),
                reason: "silent",
            }),
            output: None,
        };
        assert_eq!(
            serde_json::to_value(&v).unwrap(),
            serde_json::json!({
                "input": {"chosenId": "hs", "chosenName": "Headset", "usingName": "Built-in", "reason": "silent"},
                "output": null,
            })
        );
    }
}
