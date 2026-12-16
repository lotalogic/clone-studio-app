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

//! The audio editor over the app (cs-server `editing`, `audio_workbench`;
//! cs-engine `edit`): sessions under the data root, transcription with the
//! active speech-to-text model, DeepFilterNet 3 for "réduis le bruit", the
//! native save dialog, and an edited clip made the reference being prepared
//! (kind file, its source the file and the span it holds). Wiring only.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use cs_engine::edit::FileSession;
use cs_server::editing::{EditHost, Transcribed};
use cs_server::reference::{ReferenceFacts, ReferenceKind};
use cs_server::{ApiError, ApiResult};
use tauri::{AppHandle, Manager};

use crate::clips::Slot;
use crate::commands::blocking;
use crate::state::AppState;

fn failed(e: impl std::fmt::Display) -> ApiError {
    ApiError::failed(e.to_string())
}

pub struct AppEdits {
    pub app: AppHandle,
}

pub fn host(app: &AppHandle) -> Arc<dyn EditHost> {
    Arc::new(AppEdits { app: app.clone() })
}

#[async_trait]
impl EditHost for AppEdits {
    fn root(&self) -> PathBuf {
        self.app.state::<AppState>().engine.root().to_path_buf()
    }

    async fn transcribe(
        &self,
        samples: Vec<f32>,
        rate: u32,
        language: &str,
    ) -> ApiResult<Transcribed> {
        let state = self.app.state::<AppState>();
        let x = blocking(move || {
            cs_audio::Clip::new(samples, rate).resample(cs_engine::WHISPER_SAMPLE_RATE)
        })
        .await
        .map_err(failed)?
        .map_err(failed)?;
        let t = state
            .engine
            .transcribe(x.samples, Some(language.to_string()))
            .await
            .map_err(failed)?;
        let model = state
            .engine
            .list_stt_models()
            .await
            .into_iter()
            .find(|m| m.id == t.model_id)
            .map_or(t.model_id.clone(), |m| m.name);
        log::info!(
            "workbench: {:.1} s transcribed by {model} in {:.1} s",
            t.audio_secs,
            t.transcribe_secs
        );
        Ok(Transcribed {
            text: cs_engine::usable_transcript(&t.text),
            model,
        })
    }

    async fn can_denoise(&self) -> bool {
        let state = self.app.state::<AppState>();
        crate::commands::capability(state.engine.list_cleaners().await).available
    }

    async fn denoise(&self, samples: Vec<f32>, rate: u32) -> ApiResult<Vec<f32>> {
        let state = self.app.state::<AppState>();
        let progress: cs_engine::clean::ChainProgress = Arc::new(|_, _| {});
        let (y, record) = state
            .engine
            .clean_audio(
                samples,
                rate,
                progress,
                &tokio_util::sync::CancellationToken::new(),
            )
            .await
            .map_err(failed)?;
        log::info!("workbench: denoised in {:.1} s", record.total_secs());
        Ok(y)
    }

    async fn save_path(&self, suggested: &str) -> ApiResult<Option<PathBuf>> {
        use tauri_plugin_dialog::DialogExt;
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.app
            .dialog()
            .file()
            .add_filter("WAV", &["wav"])
            .set_file_name(suggested)
            .save_file(move |f| {
                let _ = tx.send(f.and_then(|f| f.into_path().ok()));
            });
        Ok(rx.await.unwrap_or(None))
    }

    async fn use_as_reference(&self, session: &str) -> ApiResult<ReferenceFacts> {
        let state = self.app.state::<AppState>();
        let root = state.engine.root().to_path_buf();
        let id = session.to_string();
        let (clip, source) = blocking(move || -> cs_engine::Result<_> {
            let s = FileSession::load(&root, &id)?;
            let (x, rate) = s.samples(&root)?;
            // The span of the file the clip holds (its first piece's start
            // to its last piece's end), for the voice to keep.
            let ranges = s.current().source_ranges();
            let span = match (ranges.first(), ranges.last()) {
                (Some(a), Some(b)) => Some((a.0, b.1)),
                _ => None,
            };
            let source = span.and_then(|(a, b)| {
                cs_engine::FileSource::new(&s.file.path, a, b)
                    .ok()
                    .map(cs_engine::ReferenceSource::from)
            });
            // Taken: the working copy is no longer needed.
            FileSession::close(&root, &id);
            Ok((cs_audio::Clip::new(x, rate), source))
        })
        .await
        .map_err(failed)?
        .map_err(failed)?;
        let secs = f64::from(clip.duration_secs());
        state.clips.set(Slot::Reference, clip);
        if let Some(h) = self.app.try_state::<crate::stage::StageHost>() {
            h.set_made(ReferenceKind::File, source);
        }
        log::info!("workbench: an edited clip of {secs:.1} s became the reference");
        Ok(ReferenceFacts {
            kind: ReferenceKind::File,
            duration_secs: secs,
            trimmed_secs: 0.0,
            cut_secs: 0.0,
            capped: false,
            too_short: secs < cs_server::reference::MIN_SPEECH_SECS,
            version: None,
            noisy: false,
            snr_db: None,
            ended: None,
        })
    }
}

/// Plays version `version` of session `session` (the workbench's player).
pub async fn play(app: &AppHandle, session: &str, version: u32) -> crate::error::Result<u64> {
    let state = app.state::<AppState>();
    let path = cs_engine::edit::version_file(state.engine.root(), session, version)
        .ok_or_else(|| crate::error::Error::Engine(cs_engine::edit::EditError::Gone.into()))?;
    let clip = blocking(move || cs_audio::Clip::load_wav(&path)).await??;
    crate::commands::play(&state, app, clip, crate::clips::Source::FilePreview).await
}

/// "Affiche-moi un explorateur de fichiers", "montre mes fichiers": the
/// workbench opens on the stage, decided in code (no model, file names
/// never sent anywhere). `None`: not that phrase, or no stage (the
/// utterance then goes its usual way). A workflow waiting on screen is
/// left for it, its place kept for back (`Workflows::start_with`); a step
/// at work or a take refuses, with why.
pub async fn spoken(
    app: &AppHandle,
    text: &str,
    name: &cs_agent::voice_commands::NameMatcher,
) -> Option<String> {
    use cs_server::workflows::open_files;
    let core = cs_agent::voice_commands::command_core(text, name, 10)?;
    let lang = name.lang();
    if !app.state::<AppState>().settings.lock().await.stage_enabled {
        return None;
    }
    let h = app.try_state::<crate::stage::StageHost>()?;
    let mut args = serde_json::Map::new();
    // "Ouvre un fichier", "montre mes fichiers": the file picker; "ouvre
    // un dossier": the folder explorer; "envoie ce fichier à John" with a
    // selection recorded: the workflow that does it, with that selection.
    // The words are the request the workflow's parameters read ("…dans
    // Téléchargements": the picker opens there).
    let workflow = if open_files::is_open_phrase(lang, &core) {
        "open_files"
    } else if open_files::is_folder_phrase(lang, &core) {
        "browse_directory"
    } else if cs_server::workflows::audio_workbench::is_open_phrase(lang, &core) {
        "audio_workbench"
    } else {
        let sel = h.stage.selection()?;
        match open_files::selection_request(lang, text, &sel)? {
            open_files::SelectionRequest::Forget => {
                h.stage.set_selection(None);
                return Some(cs_lang::tr!(lang, open_files::FORGOTTEN));
            }
            open_files::SelectionRequest::Start(w, a) => {
                args = a;
                w
            }
        }
    };
    let out = match h
        .workflows
        .start_for(workflow, &args, cs_server::workflows::Origin::Voice, &core)
        .await
    {
        Ok(o) => o,
        Err(e) => {
            log::info!("files: {workflow} not started by voice");
            return Some(e.message);
        }
    };
    crate::stage::window_command(app, cs_agent::voice_commands::WindowCommand::Show).await;
    log::info!("files: {workflow} started by voice");
    out.say
}
