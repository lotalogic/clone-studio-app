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

//! The audio editor's host side (`audio_workbench`, cs-engine `edit`): where
//! sessions live (the app's data root), the speech-to-text and denoiser the
//! editor borrows, the native save dialog, and the hand-over of an edited
//! clip to `clone_voice` as the reference being prepared (consent asked
//! there, as for any file). The editing itself is cs-engine's, on disk; the
//! workflow drives it. Behind one trait the app implements
//! (`src-tauri/src/editing.rs`); [`FakeEdits`] in the tests.

use async_trait::async_trait;
use std::path::PathBuf;
use std::sync::Mutex;

use crate::reference::{ReferenceFacts, ReferenceKind};
use crate::studio::{ApiError, ApiResult};

/// A player of the workbench: version `version` of session `session`
/// (`edit-<session>-<version>`). The version is in the name, so an edit
/// changes the player's clip and a press always plays what is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditClip {
    pub session: String,
    pub version: u32,
}

impl EditClip {
    pub fn name(&self) -> String {
        format!("edit-{}-{}", self.session, self.version)
    }

    pub fn parse(s: &str) -> Option<Self> {
        let rest = s.strip_prefix("edit-")?;
        let (id, v) = rest.split_once('-')?;
        (cs_engine::edit::valid_session(id)).then_some(())?;
        Some(Self {
            session: id.to_string(),
            version: v.parse().ok().filter(|n| *n < 1_000_000)?,
        })
    }
}

/// What a transcription of the clip gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Transcribed {
    pub text: String,
    /// The speech-to-text model's name, shown with the text.
    pub model: String,
}

#[async_trait]
pub trait EditHost: Send + Sync + 'static {
    /// The data root: sessions go under `cache/edits/`.
    fn root(&self) -> PathBuf;
    /// What is said in `samples` (mono at `rate`), in `language`.
    async fn transcribe(
        &self,
        samples: Vec<f32>,
        rate: u32,
        language: &str,
    ) -> ApiResult<Transcribed>;
    /// Background noise can be reduced (a cleaner is installed).
    async fn can_denoise(&self) -> bool {
        false
    }
    /// `samples` with less background noise (DeepFilterNet 3).
    async fn denoise(&self, _samples: Vec<f32>, _rate: u32) -> ApiResult<Vec<f32>> {
        Err(ApiError::unavailable("No audio cleaner is installed."))
    }
    /// The system's save dialog, a WAV named `suggested`; `None` when the
    /// user closed it.
    async fn save_path(&self, suggested: &str) -> ApiResult<Option<PathBuf>>;
    /// The version in use of session `session` becomes the reference being
    /// prepared (kind file, its source the file and the span it holds).
    async fn use_as_reference(&self, session: &str) -> ApiResult<ReferenceFacts>;
}

/// An editor host for tests: a scratch root, a fixed transcript, a save
/// dialog that answers `save_to`, calls recorded.
pub struct FakeEdits {
    pub root: PathBuf,
    pub transcript: String,
    pub save_to: Mutex<Option<PathBuf>>,
    pub denoiser: bool,
    pub calls: Mutex<Vec<String>>,
}

impl FakeEdits {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            transcript: "Bonjour, ceci est un essai.".into(),
            save_to: Mutex::new(None),
            denoiser: false,
            calls: Mutex::new(Vec::new()),
        }
    }

    fn log(&self, s: impl Into<String>) {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(s.into());
    }

    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[async_trait]
impl EditHost for FakeEdits {
    fn root(&self) -> PathBuf {
        self.root.clone()
    }

    async fn transcribe(
        &self,
        samples: Vec<f32>,
        rate: u32,
        language: &str,
    ) -> ApiResult<Transcribed> {
        self.log(format!(
            "transcribe {:.1} s {language}",
            samples.len() as f64 / f64::from(rate.max(1))
        ));
        Ok(Transcribed {
            text: self.transcript.clone(),
            model: "Qwen3-ASR 0.6B".into(),
        })
    }

    async fn can_denoise(&self) -> bool {
        self.denoiser
    }

    async fn denoise(&self, samples: Vec<f32>, _rate: u32) -> ApiResult<Vec<f32>> {
        self.log("denoise");
        Ok(samples.iter().map(|v| v * 0.5).collect())
    }

    async fn save_path(&self, suggested: &str) -> ApiResult<Option<PathBuf>> {
        self.log(format!("save dialog {suggested}"));
        Ok(self
            .save_to
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone())
    }

    async fn use_as_reference(&self, session: &str) -> ApiResult<ReferenceFacts> {
        let s = cs_engine::edit::FileSession::load(&self.root, session)
            .map_err(|e| ApiError::not_found(e.to_string()))?;
        let secs = s.current().secs();
        self.log(format!("use_as_reference {:.2}", secs));
        Ok(ReferenceFacts {
            kind: ReferenceKind::File,
            duration_secs: secs,
            trimmed_secs: 0.0,
            cut_secs: 0.0,
            capped: false,
            too_short: secs < crate::reference::MIN_SPEECH_SECS,
            version: None,
            noisy: false,
            snr_db: None,
            ended: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_names_carry_an_id_and_a_version_never_a_path() {
        let c = EditClip {
            session: "0123456789abcdef".into(),
            version: 3,
        };
        assert_eq!(c.name(), "edit-0123456789abcdef-3");
        assert_eq!(EditClip::parse(&c.name()), Some(c));
        assert_eq!(EditClip::parse("edit-../../etc-1"), None);
        assert_eq!(EditClip::parse("edit-0123456789abcdef-x"), None);
        assert_eq!(EditClip::parse("reference"), None);
    }
}
