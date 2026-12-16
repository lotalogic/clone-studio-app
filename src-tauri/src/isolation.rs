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

//! The voices of a video over the app (cs-server `isolation`,
//! `isolate_voices`; cs-engine `isolate`): what must be installed (each in
//! the shared install slot, with progress), the isolation itself, its clips
//! played on the speakers, and voice N's reference handed to `clone_voice`
//! as the reference being prepared (kind video, source: the video with its
//! pieces and the method). Also the Models screen's commands for the
//! separator and Sortformer. Wiring only.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use cs_engine::downloads::VideoRecall;
use cs_engine::isolate::{IsolationRequest, IsolationResult};
use cs_server::isolation::{Fraction, IsolationClip, IsolationHost, NeededModel, OnProgress};
use cs_server::reference::{ReferenceFacts, ReferenceKind};
use cs_server::{ApiError, ApiResult};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};
use tokio_util::sync::CancellationToken;

use crate::clips::{Slot, Source};
use crate::commands::{TaskGuard, blocking, is_running, unless_cancelled};
use crate::error::{Error, Result};
use crate::state::AppState;

/// The result the players and the hand-over refer to, and its hold on the
/// download memory (never evicted while it is the current one).
#[derive(Default)]
pub struct Isolations {
    current: Mutex<Option<IsolationResult>>,
    held: Mutex<Option<cs_engine::downloads::OwnedHold>>,
}

impl Isolations {
    fn set(&self, app: &AppHandle, r: &IsolationResult) {
        let mem = app.state::<AppState>().engine.downloads().clone();
        *lock(&self.held) = Some(mem.hold_owned(&r.video.memory_key()));
        *lock(&self.current) = Some(r.clone());
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn failed(e: impl std::fmt::Display) -> ApiError {
    ApiError::failed(e.to_string())
}

/// An engine failure, typed so that the step says it in the user's
/// language (`ApiError::shown`).
fn engine_failed(e: cs_engine::EngineError) -> ApiError {
    ApiError::from_engine(cs_server::ErrorCode::Failed, &e)
}

pub struct AppIsolation {
    pub app: AppHandle,
}

/// `IsolationModelInfo` in api.ts.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IsolationModelInfo {
    pub id: String,
    pub kind: &'static str,
    pub name: String,
    pub description: String,
    pub licence: String,
    pub licence_url: String,
    pub attribution: Option<String>,
    pub download_bytes: u64,
    pub install_bytes: u64,
    pub installed: bool,
    pub disk_bytes: u64,
    pub memory_note: Option<String>,
    pub optional: bool,
}

/// `SpeakerModelInfo` in api.ts.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeakerModelInfo {
    pub id: String,
    pub name: String,
    pub licence: String,
    pub attribution: Option<String>,
    pub download_bytes: u64,
    pub installed: bool,
    pub disk_bytes: u64,
    pub memory_note: Option<String>,
    pub print_waiting: bool,
}

pub async fn isolation_models(app: &AppHandle) -> Vec<IsolationModelInfo> {
    use cs_engine::isolate::sortformer as sf;
    let state = app.state::<AppState>();
    let mut out: Vec<IsolationModelInfo> = state
        .engine
        .list_separators()
        .await
        .into_iter()
        .map(|s| IsolationModelInfo {
            id: s.id,
            kind: "separator",
            name: s.name,
            description: s.description,
            licence: s.licence,
            licence_url: s.licence_url,
            attribution: s.attribution,
            download_bytes: s.download_bytes,
            install_bytes: s.install_bytes,
            installed: s.installed,
            disk_bytes: s.disk_bytes,
            memory_note: s.memory_note,
            optional: false,
        })
        .collect();
    let installed = state.engine.sortformer_installed().await;
    out.push(IsolationModelInfo {
        id: sf::ID.into(),
        kind: "diarizer",
        name: sf::NAME.into(),
        description: cs_lang::mt!(isolation::SORTFORMER),
        licence: sf::LICENCE.into(),
        licence_url: sf::LICENCE_URL.into(),
        attribution: Some(sf::ATTRIBUTION.into()),
        download_bytes: sf::FILE.size,
        install_bytes: 0,
        installed,
        disk_bytes: if installed { sf::FILE.size } else { 0 },
        memory_note: None,
        optional: true,
    });
    out
}

pub async fn speaker_model(app: &AppHandle) -> Option<SpeakerModelInfo> {
    let state = app.state::<AppState>();
    let sp = state.engine.speaker().clone();
    let spec = sp.spec()?;
    let installed = sp.installed();
    let print_waiting = matches!(
        sp.current().await,
        cs_engine::speaker::ProfileState::AwaitingModel(_)
    );
    Some(SpeakerModelInfo {
        id: spec.id.into(),
        name: spec.name.into(),
        licence: spec.licence.into(),
        attribution: spec.attribution.map(String::from),
        download_bytes: spec.download_bytes(),
        installed,
        disk_bytes: if installed { sp.disk_bytes() } else { 0 },
        memory_note: match spec.memory {
            cs_engine::facts::MemoryNeed::Measured { note, .. } => Some(note.into()),
            _ => None,
        },
        print_waiting,
    })
}

/// Installs a separator or Sortformer in the shared install slot.
pub async fn install(
    app: &AppHandle,
    id: &str,
    progress: impl Fn(f32) + Send + Sync,
) -> Result<()> {
    let state = app.state::<AppState>();
    if is_running(&state.setup) {
        return Err(Error::SetupRunning);
    }
    if id == cs_engine::speaker::campplus::SPEC.id {
        return crate::owner::install_speaker_model(app, progress).await;
    }
    let name = isolation_models(app)
        .await
        .into_iter()
        .find(|m| m.id == id)
        .map(|m| m.name)
        .ok_or_else(|| Error::Engine(cs_engine::EngineError::SeparatorNotInstalled(id.into())))?;
    let (_guard, token) =
        TaskGuard::start(&state.model_install).ok_or(Error::ModelInstallRunning)?;
    let tracking = crate::installation::Tracking::start(app, &state, id, &name);
    let r = if id == cs_engine::isolate::sortformer::ID {
        let cb = |p: cs_engine::models::DownloadProgress| {
            tracking.progress(Some(p.downloaded_bytes), Some(p.total_bytes), Some(&p.file));
            if p.total_bytes > 0 {
                progress(p.downloaded_bytes as f32 / p.total_bytes as f32);
            }
        };
        state.engine.install_sortformer(&cb, &token).await
    } else {
        let cb = |done: Option<u64>, total: Option<u64>, detail: Option<String>| {
            tracking.progress(done, total, detail.as_deref());
            if let (Some(d), Some(t)) = (done, total)
                && t > 0
            {
                progress(d as f32 / t as f32);
            }
        };
        state.engine.install_separator(id, &cb, &token).await
    };
    tracking.finish(unless_cancelled(r, &token))?;
    log::info!("{id} installed");
    Ok(())
}

#[async_trait]
impl IsolationHost for AppIsolation {
    async fn missing_models(&self, lang: cs_lang::Lang) -> Vec<NeededModel> {
        let state = self.app.state::<AppState>();
        let mut out = Vec::new();
        for m in isolation_models(&self.app).await {
            if m.installed {
                continue;
            }
            out.push(NeededModel {
                what: if m.optional {
                    cs_lang::tr!(lang, isolate_voices::WHAT_OVERLAP)
                } else {
                    cs_lang::tr!(lang, isolate_voices::WHAT_SEPARATOR)
                },
                bytes: m.install_bytes.max(m.download_bytes),
                id: m.id,
                name: m.name,
                licence: m.licence,
                optional: m.optional,
            });
        }
        let sp = state.engine.speaker();
        if let Some(spec) = sp.spec()
            && !sp.installed()
        {
            out.insert(
                out.iter().take_while(|m| !m.optional).count(),
                NeededModel {
                    id: spec.id.into(),
                    name: spec.name.into(),
                    what: cs_lang::tr!(lang, isolate_voices::WHAT_SPEAKER),
                    bytes: spec.download_bytes(),
                    licence: spec.licence.into(),
                    optional: false,
                },
            );
        }
        out
    }

    async fn install_model(&self, id: &str, progress: Fraction) -> ApiResult<()> {
        install(&self.app, id, move |f| progress(f))
            .await
            .map_err(|e| match e {
                Error::ModelInstallRunning | Error::SetupRunning => ApiError::busy(e.to_string()),
                e => crate::local_api::api_error(e),
            })
    }

    fn estimate_secs(&self, audio_secs: f64) -> f64 {
        let state = self.app.state::<AppState>();
        let speed = state
            .engine
            .separator(None)
            .map_or(1.0, |s| s.manifest().secs_per_audio_sec);
        cs_engine::isolate::estimate_secs(audio_secs, speed)
    }

    async fn isolate(
        &self,
        url: &str,
        start: f64,
        end: f64,
        language: &str,
        progress: OnProgress,
        cancel: CancellationToken,
        despite_memory: bool,
    ) -> ApiResult<IsolationResult> {
        let state = self.app.state::<AppState>();
        let req = IsolationRequest {
            url: url.into(),
            start_secs: start,
            end_secs: end,
            language: Some(language.into()),
            despite_memory,
        };
        let r = state
            .engine
            .isolate_voices(&req, &move |p| progress(p), &cancel)
            .await
            .map_err(engine_failed)?;
        self.app.state::<Isolations>().set(&self.app, &r);
        Ok(r)
    }

    async fn recall(&self, url: &str, start: f64, end: f64) -> Option<VideoRecall> {
        let state = self.app.state::<AppState>();
        state.engine.recall_video(url, start, end, true).await.ok()
    }

    async fn reopen(&self, id: &str) -> ApiResult<IsolationResult> {
        let state = self.app.state::<AppState>();
        let r = state
            .engine
            .reopen_isolation(id)
            .await
            .ok_or_else(|| ApiError::not_found(cs_lang::mt!(isolation::GONE)))?;
        log::info!("isolation {id}: reopened from the download memory");
        self.app.state::<Isolations>().set(&self.app, &r);
        Ok(r)
    }

    async fn isolate_again(
        &self,
        url: &str,
        start: f64,
        end: f64,
        language: &str,
        progress: OnProgress,
        cancel: CancellationToken,
        despite_memory: bool,
    ) -> ApiResult<IsolationResult> {
        let state = self.app.state::<AppState>();
        let req = IsolationRequest {
            url: url.into(),
            start_secs: start,
            end_secs: end,
            language: Some(language.into()),
            despite_memory,
        };
        let r = state
            .engine
            .isolate_voices_with(&req, true, &move |p| progress(p), &cancel)
            .await
            .map_err(engine_failed)?;
        self.app.state::<Isolations>().set(&self.app, &r);
        Ok(r)
    }

    async fn play(&self, clip: IsolationClip) -> ApiResult<()> {
        self.play_clip(clip).await.map(|_| ())
    }

    async fn edit_voice(
        &self,
        id: &str,
        number: u32,
        what: cs_engine::isolate::VoiceEdit,
    ) -> ApiResult<IsolationResult> {
        let root = self.app.state::<AppState>().engine.root().to_path_buf();
        let r = cs_server::isolation::edit_stored_voice(root, id, number, what).await?;
        log::info!("isolation {id}: voice {number}'s reference edited ({what:?})");
        // The players and the hand-over use it from now on.
        self.app.state::<Isolations>().set(&self.app, &r);
        Ok(r)
    }

    async fn use_voice(&self, id: &str, number: u32) -> ApiResult<ReferenceFacts> {
        let state = self.app.state::<AppState>();
        let root = state.engine.root().to_path_buf();
        let id2 = id.to_string();
        let r = blocking(move || cs_engine::isolate::load_cached(&root, &id2))
            .await
            .map_err(failed)?
            .or_else(|| {
                lock(&self.app.state::<Isolations>().current)
                    .clone()
                    .filter(|r| r.id == id)
            })
            .ok_or_else(|| ApiError::not_found(cs_lang::mt!(isolation::NOT_CACHED)))?;
        let v = r
            .voice(number)
            .ok_or_else(|| ApiError::not_found(cs_lang::mt!(isolation::NO_SUCH_VOICE)))?
            .clone();
        // The reference as the user left it: edited ("enlève les 2
        // dernières secondes") or the original.
        let cur = v.current_reference();
        let path = cs_engine::isolate::cached_file(state.engine.root(), &r.id, &cur.file)
            .ok_or_else(|| ApiError::not_found(cs_lang::mt!(isolation::AUDIO_GONE)))?;
        let clip = blocking(move || cs_audio::Clip::load_wav(&path))
            .await
            .map_err(failed)?
            .map_err(failed)?;
        let secs = clip.duration_secs();
        let key = r
            .video
            .media_key()
            .ok_or_else(|| ApiError::not_found(cs_lang::mt!(isolation::GONE)))?;
        let source = cs_engine::VideoSource::isolated(
            &r.video.url,
            &key,
            r.video.start_secs,
            r.video.end_secs,
            r.video.title.clone(),
            cur.ranges.clone(),
            r.method.clone(),
        )
        .map_err(failed)?;
        state.clips.set(Slot::Reference, clip);
        if let Some(h) = self.app.try_state::<crate::stage::StageHost>() {
            h.set_made(ReferenceKind::Video, Some(source.into()));
        }
        Ok(ReferenceFacts {
            kind: ReferenceKind::Video,
            duration_secs: f64::from(secs),
            trimmed_secs: 0.0,
            cut_secs: 0.0,
            capped: false,
            too_short: f64::from(secs) < cs_server::reference::MIN_SPEECH_SECS,
            version: None,
            noisy: false,
            snr_db: None,
            ended: None,
        })
    }
}

impl AppIsolation {
    /// Plays a clip of the current result on the speakers.
    pub async fn play_clip(&self, clip: IsolationClip) -> ApiResult<u64> {
        let state = self.app.state::<AppState>();
        let r = lock(&self.app.state::<Isolations>().current)
            .clone()
            .ok_or_else(|| ApiError::not_found(cs_lang::mt!(isolation::NONE_ISOLATED)))?;
        let file = match clip {
            IsolationClip::Original => r.original_file.clone(),
            IsolationClip::Vocals => r.vocals_file.clone(),
            IsolationClip::Voice(n) => r
                .voice(n)
                .map(|v| v.excerpt.file.clone())
                .ok_or_else(|| ApiError::not_found(cs_lang::mt!(isolation::NO_SUCH_VOICE)))?,
            IsolationClip::Reference(n) => r
                .voice(n)
                .map(|v| v.current_reference().file)
                .ok_or_else(|| ApiError::not_found(cs_lang::mt!(isolation::NO_SUCH_VOICE)))?,
        };
        let path = cs_engine::isolate::cached_file(state.engine.root(), &r.id, &file)
            .ok_or_else(|| ApiError::not_found(cs_lang::mt!(isolation::AUDIO_GONE)))?;
        let clip = blocking(move || cs_audio::Clip::load_wav(&path))
            .await
            .map_err(failed)?
            .map_err(failed)?;
        crate::commands::play(&state, &self.app, clip, Source::FilePreview)
            .await
            .map_err(failed)
    }
}

pub fn host(app: &AppHandle) -> Arc<dyn IsolationHost> {
    Arc::new(AppIsolation { app: app.clone() })
}

// ---------------------------------------------------------------- commands

#[tauri::command]
pub async fn get_speaker_model(app: AppHandle) -> Result<Option<SpeakerModelInfo>> {
    Ok(speaker_model(&app).await)
}

#[tauri::command]
pub async fn install_speaker_model(app: AppHandle) -> Result<Option<SpeakerModelInfo>> {
    crate::owner::install_speaker_model(&app, |_| {}).await?;
    Ok(speaker_model(&app).await)
}

#[tauri::command]
pub async fn remove_speaker_model(app: AppHandle) -> Result<Option<SpeakerModelInfo>> {
    crate::owner::remove_speaker_model(&app).await?;
    Ok(speaker_model(&app).await)
}

#[tauri::command]
pub async fn list_isolation_models(app: AppHandle) -> Result<Vec<IsolationModelInfo>> {
    Ok(isolation_models(&app).await)
}

#[tauri::command]
pub async fn install_isolation_model(
    app: AppHandle,
    id: String,
) -> Result<Vec<IsolationModelInfo>> {
    install(&app, &id, |_| {}).await?;
    Ok(isolation_models(&app).await)
}

#[tauri::command]
pub async fn remove_isolation_model(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<IsolationModelInfo>> {
    if is_running(&state.model_install) {
        return Err(Error::ModelInstallRunning);
    }
    if id == cs_engine::isolate::sortformer::ID {
        state.engine.remove_sortformer().await?;
    } else {
        state.engine.remove_separator(&id).await?;
    }
    log::info!("{id} removed");
    Ok(isolation_models(&app).await)
}

/// Starts `isolate_voices` on the stage (the New voice entry); the UI then
/// shows the Conversation tab.
#[tauri::command]
pub async fn start_isolate_voices(
    app: AppHandle,
    url: Option<String>,
    start_secs: Option<f64>,
    end_secs: Option<f64>,
) -> Result<()> {
    let h = app.try_state::<crate::stage::StageHost>().ok_or_else(|| {
        Error::Engine(cs_engine::EngineError::Isolation(cs_lang::mt!(
            isolation::NO_STAGE
        )))
    })?;
    let mut args = serde_json::Map::new();
    if let Some(u) = url.filter(|u| !u.trim().is_empty()) {
        args.insert("url".into(), u.into());
    }
    if let Some(s) = start_secs {
        args.insert("start".into(), s.into());
    }
    if let Some(e) = end_secs {
        args.insert("end".into(), e.into());
    }
    h.workflows
        .start("isolate_voices", &args, cs_server::workflows::Origin::Click)
        .await
        .map_err(|e| Error::Engine(cs_engine::EngineError::Isolation(e.message)))?;
    Ok(())
}
