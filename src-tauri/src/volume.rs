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

use crate::{assistant, settings::Settings, stage::StageHost};
use cs_agent::{
    voice_commands::{self, NameMatcher},
    volume::Request,
};
use cs_server::stage::{Stage, Tone};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};
use tokio::sync::Mutex;

#[derive(Default)]
pub struct Volume(Mutex<State>);
#[derive(Default)]
struct State {
    followup: Option<Instant>,
}

impl State {
    fn present(&mut self, stage: &Stage, level: u8, applied: bool) {
        self.followup = Some(Instant::now());
        stage.display_volume((!applied).then_some(level), true);
    }

    fn take_followup(&mut self) -> bool {
        self.followup
            .take()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(60))
    }
}

async fn system(value: Option<u8>) -> Result<u8, String> {
    tauri::async_runtime::spawn_blocking(move || cs_audio::volume::output(value))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

async fn from_ui(app: &AppHandle, value: Option<u8>) -> Result<u8, String> {
    let volume = app.state::<Volume>();
    let mut state = volume.0.lock().await;
    let n = system(value).await?;
    let stage = &app.state::<StageHost>().stage;
    if stage.volume_visible() {
        if value.is_some() {
            state.present(stage, n, true);
        } else {
            stage.display_volume(Some(n), false);
        }
    }
    Ok(n)
}

pub struct AppVolume(pub AppHandle);

#[async_trait::async_trait]
impl cs_server::tools::SystemVolumeHost for AppVolume {
    async fn adjust(&self, percent: Option<u8>) -> cs_server::ApiResult<u8> {
        let volume = self.0.state::<Volume>();
        let mut state = volume.0.lock().await;
        let n = system(percent).await.map_err(cs_server::ApiError::failed)?;
        state.present(&self.0.state::<StageHost>().stage, n, percent.is_some());
        Ok(n)
    }
}

#[tauri::command]
pub async fn get_output_volume(app: AppHandle) -> Result<u8, String> {
    from_ui(&app, None).await
}
#[tauri::command]
pub async fn set_output_volume(app: AppHandle, percent: u8) -> Result<u8, String> {
    from_ui(&app, Some(percent)).await
}

pub fn connect(app: &AppHandle, stage: &Arc<Stage>) {
    let mut rx = stage.watch_volume_controls();
    let (app, stage) = (app.clone(), stage.clone());
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(2));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let value = tokio::select! {
                event = rx.recv() => match event {
                    Some(Some(n)) => Some(n),
                    Some(None) => {
                        let volume = app.state::<Volume>();
                        let mut state = volume.0.lock().await;
                        state.followup = None;
                        stage.display_volume(None, false);
                        continue;
                    }
                    None => break,
                },
                _ = interval.tick() => {
                    if !stage.volume_on_screen() { continue; }
                    None
                },
            };
            let volume = app.state::<Volume>();
            let mut state = volume.0.lock().await;
            if !stage.volume_visible() {
                continue;
            }
            match system(value).await {
                Ok(n) => {
                    if value.is_some() {
                        state.present(&stage, n, true);
                    } else {
                        stage.display_volume(Some(n), false);
                    }
                }
                Err(e) => {
                    state.followup = None;
                    stage.display_volume(None, false);
                    stage.toast(Tone::Warning, &e, Some(6000));
                }
            }
        }
    });
}

pub async fn spoken(
    app: &AppHandle,
    text: &str,
    name: &NameMatcher,
    settings: &Settings,
) -> Option<String> {
    let volume = app.state::<Volume>();
    let mut state = volume.0.lock().await;
    let stage = &app.state::<StageHost>().stage;
    let request = voice_commands::volume_request_in_context(
        text,
        name,
        state.take_followup(),
        stage.volume_visible(),
    )?;
    let value = match request {
        Request::Set(n) => Some(n),
        _ => None,
    };
    use cs_agent::lang::{Say, say};
    let lang = cs_agent::PromptLanguage::from_code(&assistant::language_of(settings));
    let n = match system(value).await {
        Ok(n) => n,
        Err(e) => {
            return Some(say(lang, Say::VolumeUnavailable, &[("error", &e)]));
        }
    };
    state.present(stage, n, value.is_some());
    let mut answer = say(lang, Say::VolumeLevel, &[("percent", &n.to_string())]);
    if matches!(request, Request::Ask | Request::Invalid) {
        answer.push(' ');
        answer.push_str(&say(lang, Say::VolumeAsk, &[]));
    }
    Some(answer)
}

/// How the interpreter changes the volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    To(u8),
    By(i16),
}

/// A volume change the interpreter read (docs/interpreter.md): applied
/// through the same host control, and its level said.
pub async fn interpreted(app: &AppHandle, settings: &Settings, change: Change) -> String {
    use cs_agent::lang::{Say, say};
    let lang = cs_agent::PromptLanguage::from_code(&assistant::language_of(settings));
    let volume = app.state::<Volume>();
    let mut state = volume.0.lock().await;
    let stage = &app.state::<StageHost>().stage;
    let target = match change {
        Change::To(n) => Ok(n.min(100)),
        Change::By(d) => system(None)
            .await
            .map(|now| (i16::from(now) + d).clamp(0, 100) as u8),
    };
    let n = match target {
        Ok(t) => system(Some(t)).await,
        Err(e) => Err(e),
    };
    match n {
        Ok(n) => {
            state.present(stage, n, true);
            say(lang, Say::VolumeLevel, &[("percent", &n.to_string())])
        }
        Err(e) => say(lang, Say::VolumeUnavailable, &[("error", &e)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slider_closes_after_setting_and_the_next_turn_can_correct_it() {
        let stage = Stage::new("fr");
        let name = NameMatcher::new("Nova", &[]);
        let mut state = State::default();
        state.present(&stage, 20, false);
        assert!(stage.volume_visible());
        for (text, level) in [("33 %", 33), ("63", 63), ("Non, j’ai dit 63 %.", 63)] {
            assert_eq!(
                voice_commands::volume_request_in_context(
                    text,
                    &name,
                    state.take_followup(),
                    stage.volume_visible()
                ),
                Some(Request::Set(level))
            );
            state.present(&stage, level, true);
            assert!(!stage.volume_visible());
        }
        assert!(state.take_followup());
        assert!(!state.take_followup());
    }
}
