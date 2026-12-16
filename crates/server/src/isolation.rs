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

//! The voices of a video, as the `isolate_voices` workflow reaches them:
//! what must be installed first (each install a confirmation with its size
//! and licence, in the app's shared install slot), the isolation itself
//! (cs-engine `isolate`, long: progress, estimate, cancel), its clips to
//! listen to, and the hand-over of one voice's reference to `clone_voice`.
//! Behind one host trait the app implements (`src-tauri/src/isolation.rs`);
//! [`FakeIsolation`] in the tests and the demo.

use async_trait::async_trait;
use cs_engine::downloads::VideoRecall;
use cs_engine::isolate::{IsolationProgress, IsolationResult, VoiceEdit};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

use crate::reference::ReferenceFacts;
use crate::studio::{ApiError, ApiResult};

/// A model the isolation needs (or can use) that is not installed.
#[derive(Debug, Clone, PartialEq)]
pub struct NeededModel {
    pub id: String,
    pub name: String,
    /// What it is for, one sentence in the UI language.
    pub what: String,
    /// Download (and environment) bytes.
    pub bytes: u64,
    pub licence: String,
    /// Not required: Sortformer (overlapped speech).
    pub optional: bool,
}

/// Download progress, 0 to 1.
pub type Fraction = Arc<dyn Fn(f32) + Send + Sync>;
pub type OnProgress = Arc<dyn Fn(IsolationProgress) + Send + Sync>;

/// What a player of the result plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsolationClip {
    Original,
    Vocals,
    /// Voice N's excerpt.
    Voice(u32),
    /// Voice N's cloning reference as it is now (edited or not).
    Reference(u32),
}

impl IsolationClip {
    /// The `player` clip name (`isolation-original`, `isolation-vocals`,
    /// `isolation-voice-2`).
    pub fn name(self) -> String {
        match self {
            Self::Original => "isolation-original".into(),
            Self::Vocals => "isolation-vocals".into(),
            Self::Voice(n) => format!("isolation-voice-{n}"),
            Self::Reference(n) => format!("isolation-reference-{n}"),
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "isolation-original" => Some(Self::Original),
            "isolation-vocals" => Some(Self::Vocals),
            _ => {
                let n = |p: &str| {
                    s.strip_prefix(p)
                        .and_then(|n| n.parse::<u32>().ok())
                        .filter(|n| (1..=99).contains(n))
                };
                n("isolation-voice-")
                    .map(Self::Voice)
                    .or_else(|| n("isolation-reference-").map(Self::Reference))
            }
        }
    }
}

#[async_trait]
pub trait IsolationHost: Send + Sync + 'static {
    /// Required models missing first (the separator, the speaker model),
    /// then the optional ones (Sortformer).
    async fn missing_models(&self, lang: cs_lang::Lang) -> Vec<NeededModel>;
    /// Installs one in the shared install slot (`busy` while another
    /// install runs).
    async fn install_model(&self, id: &str, progress: Fraction) -> ApiResult<()>;
    /// Seconds of work for `audio_secs` of audio, after the download.
    fn estimate_secs(&self, audio_secs: f64) -> f64;
    /// Runs the isolation (or reopens a cached result); the result becomes
    /// the one the players and [`IsolationHost::use_voice`] refer to.
    /// `despite_memory`: the user chose to run it although the memory rule
    /// refused it (the engine's typed `SeparatorMemory`); never a model's
    /// choice.
    #[allow(clippy::too_many_arguments)]
    async fn isolate(
        &self,
        url: &str,
        start: f64,
        end: f64,
        language: &str,
        progress: OnProgress,
        cancel: CancellationToken,
        despite_memory: bool,
    ) -> ApiResult<IsolationResult>;
    /// Plays a clip of the current result on the speakers.
    async fn play(&self, clip: IsolationClip) -> ApiResult<()>;
    /// What the download memory holds for this video and range (`None`:
    /// no memory here, or not a video link).
    async fn recall(&self, _url: &str, _start: f64, _end: f64) -> Option<VideoRecall> {
        None
    }
    /// Opens stored result `id` again at once, without recomputing it; it
    /// becomes the current one.
    async fn reopen(&self, _id: &str) -> ApiResult<IsolationResult> {
        Err(ApiError::not_found(cs_lang::mt!(isolation::GONE)))
    }
    /// [`IsolationHost::isolate`], the audio downloaded again and every
    /// step recomputed; the stored result is replaced only once the new
    /// one is complete.
    #[allow(clippy::too_many_arguments)]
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
        self.isolate(url, start, end, language, progress, cancel, despite_memory)
            .await
    }
    /// Makes voice `number`'s reference of result `id` the reference being
    /// prepared (like a video import: kind video, its source the video with
    /// the pieces and the method). Consent is asked later, as for any
    /// video excerpt.
    async fn use_voice(&self, id: &str, number: u32) -> ApiResult<ReferenceFacts>;
    /// Edits voice `number`'s cloning reference of result `id` (an edit,
    /// an undo, back to the original), kept with the result; returns the
    /// result as it is now, which becomes the current one.
    async fn edit_voice(
        &self,
        _id: &str,
        _number: u32,
        _what: VoiceEdit,
    ) -> ApiResult<IsolationResult> {
        Err(ApiError::unavailable(cs_lang::mt!(isolation::NO_EDITING)))
    }
}

/// [`IsolationHost::edit_voice`] on the disk under `root` (blocking work
/// on a blocking thread): what the app and the test host both do.
pub async fn edit_stored_voice(
    root: std::path::PathBuf,
    id: &str,
    number: u32,
    what: VoiceEdit,
) -> ApiResult<IsolationResult> {
    let id = id.to_string();
    tokio::task::spawn_blocking(move || cs_engine::isolate::edit_voice(&root, &id, number, what))
        .await
        .map_err(|e| ApiError::failed(e.to_string()))?
        .map_err(|e| match e {
            cs_engine::EngineError::Edit(cs_engine::edit::EditError::Gone) => {
                ApiError::not_found(cs_lang::mt!(isolation::GONE))
            }
            e => ApiError::from_engine(crate::studio::ErrorCode::Failed, &e),
        })
}

/// An isolation host with no model: a scripted result, calls recorded.
pub struct FakeIsolation {
    pub missing: Mutex<Vec<NeededModel>>,
    pub result: Mutex<Option<IsolationResult>>,
    /// Seconds each isolation takes (cancellation tests).
    pub secs: f32,
    pub calls: Mutex<Vec<String>>,
    /// What the download memory says of the next request.
    pub recall: Mutex<Option<VideoRecall>>,
    /// The next isolation fails (a re-download that fails).
    pub fail: std::sync::atomic::AtomicBool,
    /// Isolations are refused by the memory rule unless run despite it.
    pub memory_short: std::sync::atomic::AtomicBool,
    /// Where the result's files are, for edits (`None`: not editable).
    pub root: Mutex<Option<std::path::PathBuf>>,
}

impl FakeIsolation {
    pub fn new(result: IsolationResult) -> Self {
        Self {
            missing: Mutex::new(Vec::new()),
            result: Mutex::new(Some(result)),
            secs: 0.0,
            calls: Mutex::new(Vec::new()),
            recall: Mutex::new(None),
            fail: std::sync::atomic::AtomicBool::new(false),
            memory_short: std::sync::atomic::AtomicBool::new(false),
            root: Mutex::new(None),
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

    /// A result with `voices` voices (and one group set aside), for tests.
    pub fn sample(voices: u32) -> IsolationResult {
        use cs_engine::isolate::*;
        let clip = |f: String, secs: f32| IsolatedClip {
            file: f,
            secs,
            ranges: vec![(53.7, 56.9), (61.1, 63.8)],
            transcript: Some("Monsieur, je détecte une formation de glace.".into()), // lang: sample
        };
        IsolationResult {
            id: "0123456789abcdef01234567".into(),
            version: PIPELINE_VERSION,
            video: IsolatedVideo {
                url: "https://www.youtube.com/watch?v=LtzgAqzXAM8".into(),
                video_id: "LtzgAqzXAM8".into(),
                title: Some("Iron Man".into()),
                start_secs: 47.0,
                end_secs: 167.0,
            },
            method: IsolationMethod {
                separator: "melband-roformer-vocals".into(),
                separator_revision: "ac9b0614ab3cd7f77219e18ba494dfd93956c348".into(),
                diarisation: METHOD_WINDOWS.into(),
            },
            duration_secs: 120.0,
            original_file: "original.wav".into(),
            vocals_file: "vocals.wav".into(),
            voices: (1..=voices)
                .map(|n| IsolatedVoice {
                    number: n,
                    speech_secs: 10.0 + n as f32,
                    ranges: vec![(53.7, 56.9), (61.1, 63.8)],
                    words: 30,
                    pitch_hz: Some(140.0),
                    pitch_hint: Some("low".into()),
                    excerpt: clip(format!("voice-{n}-excerpt.wav"), 6.0),
                    reference: clip(format!("voice-{n}-reference.wav"), 12.0),
                    edit: None,
                })
                .collect(),
            discarded: vec![DiscardedGroup {
                speech_secs: 10.3,
                ranges: vec![(77.1, 79.8)],
                reason: Discarded::NoWords,
                pitch_hint: Some("high".into()),
            }],
            sortformer_speakers: None,
            overlap_secs: None,
            timings: IsolationTimings::default(),
            created_ms: 0,
        }
    }
}

#[async_trait]
impl IsolationHost for FakeIsolation {
    async fn missing_models(&self, _lang: cs_lang::Lang) -> Vec<NeededModel> {
        self.missing
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    async fn install_model(&self, id: &str, progress: Fraction) -> ApiResult<()> {
        self.log(format!("install {id}"));
        progress(0.5);
        progress(1.0);
        self.missing
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|m| m.id != id);
        Ok(())
    }

    fn estimate_secs(&self, audio_secs: f64) -> f64 {
        audio_secs * 1.1 + 10.0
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
        let despite = if despite_memory {
            " despite-memory"
        } else {
            ""
        };
        self.log(format!("isolate {url} {start} {end} {language}{despite}"));
        if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(ApiError::failed("The download failed.") // lang: sample
                .with_media(cs_engine::MediaProblem::Network));
        }
        if !despite_memory && self.memory_short.load(std::sync::atomic::Ordering::SeqCst) {
            let e = cs_engine::EngineError::SeparatorInsufficientMemory {
                needed_bytes: 3_800_000_000,
                available_bytes: 2_300_000_000,
            };
            return Err(ApiError::from_engine(crate::studio::ErrorCode::Failed, &e));
        }
        progress(IsolationProgress {
            stage: cs_engine::isolate::IsolationStage::Separating,
            fraction: Some(0.5),
            remaining_secs: Some(30.0),
        });
        if self.secs > 0.0 {
            tokio::select! {
                _ = cancel.cancelled() => {
                    self.log("isolate cancelled");
                    return Err(ApiError::failed("Cancelled."));
                }
                _ = tokio::time::sleep(std::time::Duration::from_secs_f32(self.secs)) => {}
            }
        }
        self.result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| ApiError::failed("No speech was found in this part of the video.")) // lang: sample
    }

    async fn play(&self, clip: IsolationClip) -> ApiResult<()> {
        self.log(format!("play {}", clip.name()));
        Ok(())
    }

    async fn recall(&self, url: &str, start: f64, end: f64) -> Option<VideoRecall> {
        self.log(format!("recall {url} {start} {end}"));
        self.recall
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    async fn reopen(&self, id: &str) -> ApiResult<IsolationResult> {
        self.log(format!("reopen {id}"));
        self.result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .filter(|r| r.id == id)
            .ok_or_else(|| ApiError::not_found("This result is no longer stored.")) // lang: sample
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
        self.log(format!("isolate_again {url} {start} {end}"));
        self.isolate(url, start, end, language, progress, cancel, despite_memory)
            .await
    }

    async fn edit_voice(
        &self,
        id: &str,
        number: u32,
        what: VoiceEdit,
    ) -> ApiResult<IsolationResult> {
        self.log(format!("edit_voice {id} {number} {what:?}"));
        let root = self
            .root
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| ApiError::unavailable("no files here"))?; // lang: sample
        let r = edit_stored_voice(root, id, number, what).await?;
        *self.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(r.clone());
        Ok(r)
    }

    async fn use_voice(&self, id: &str, number: u32) -> ApiResult<ReferenceFacts> {
        self.log(format!("use_voice {id} {number}"));
        let secs = self
            .result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|r| r.voice(number).map(|v| v.current_reference().secs))
            .unwrap_or(12.0);
        Ok(ReferenceFacts {
            kind: crate::reference::ReferenceKind::Video,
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
