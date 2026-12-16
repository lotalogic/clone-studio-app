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

//! Speaker verification, the seam of the "owner's voice only" gate: is the
//! person speaking the owner who enrolled? This module holds
//!
//! - the [`SpeakerVerifier`] trait (mono 16 kHz samples in, a fixed-size
//!   embedding out) and what a model says about itself
//!   ([`SpeakerModelSpec`]); the registry of the models this build offers is
//!   [`models::ALL`], empty until the trial's choice is plugged in (one file
//!   to add, see there);
//! - the owner's [`SpeakerProfile`] (`owner/profile.json`, 0600) and its
//!   enrolment phrases (`owner/enrolment/phrase-N.wav`, 16 kHz, 0600), kept
//!   so that the profile can be computed when a model is installed after
//!   the enrolment, or again when the model changes (embeddings of two
//!   models or revisions are never compared: [`ProfileState`]);
//! - the pure [`decide`] function and the [`quality`] check of a phrase.
//!
//! **Residency**: a speaker model is small (tens of MB) and runs on the CPU;
//! it is loaded lazily on the first embedding and kept, outside the TTS and
//! LLM residency rules (it unloads nothing and is never unloaded by them).
//! A model needing more than about 100 MB must join those rules first.
//!
//! **Privacy**: the print and the phrases stay under the app data
//! directory; nothing here sends them anywhere, and no tool exposes them
//! (tools may only say whether a profile exists).

pub mod decide;
pub mod models;
pub mod quality;
#[cfg(any(test, feature = "test-speaker"))]
pub mod test_double;
pub mod voice_print;

use crate::error::{EngineError, Result};
use crate::models::{DownloadProgress, ModelStore, PinnedFile};
use crate::zonos::audio::{Mono, resample};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub use decide::{Evidence, Policy, Strictness, Verdict, decide, is_owner_clone};
pub use models::campplus;

/// What every verifier takes.
pub const SAMPLE_RATE: u32 = 16_000;
/// Less audio than this is not embedded (the decision then has no score).
pub const MIN_EMBED_SECS: f32 = 0.5;
/// Speaker models live under `<models>/speaker/<id>/`.
pub const SPEAKER_DIR: &str = "speaker";
/// The owner's folder under the app data directory.
pub const OWNER_DIR: &str = "owner";
const PROFILE_FILE: &str = "profile.json";
const ENROLMENT_DIR: &str = "enrolment";
const PROFILE_VERSION: u32 = 1;

/// A speaker model: embeds a voice. `embed` is blocking (inference, CPU):
/// the service calls it from a blocking thread.
pub trait SpeakerVerifier: Send + Sync {
    /// Mono samples at [`SAMPLE_RATE`], at least [`MIN_EMBED_SECS`] long,
    /// to a vector of the model's `dim` (normalised or not: the service
    /// normalises).
    fn embed(&self, samples: &[f32]) -> Result<Vec<f32>>;
}

/// One file of a speaker model, at a pinned URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpeakerFile {
    pub url: &'static str,
    pub file: PinnedFile,
}

/// A speaker model, fixed at build time.
pub struct SpeakerModelSpec {
    /// Stable and filesystem-safe: its folder under `models/speaker/`.
    pub id: &'static str,
    pub name: &'static str,
    /// Embeddings of another revision are not compared with these.
    pub revision: &'static str,
    pub dim: usize,
    pub files: &'static [SpeakerFile],
    pub licence: &'static str,
    pub attribution: Option<&'static str>,
    pub memory: crate::facts::MemoryNeed,
    /// The decision's thresholds (by length, global: never per user) and
    /// the enrolment quality check.
    pub policy: decide::Policy,
    /// Makes the verifier from the model's folder.
    pub load: fn(&Path) -> Result<Box<dyn SpeakerVerifier>>,
}

impl std::fmt::Debug for SpeakerModelSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpeakerModelSpec")
            .field("id", &self.id)
            .field("revision", &self.revision)
            .finish()
    }
}

impl SpeakerModelSpec {
    pub fn download_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.file.size).sum()
    }
}

/// The model the embeddings of a profile were made with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileModel {
    pub id: String,
    pub revision: String,
    pub dim: usize,
}

impl ProfileModel {
    pub fn of(spec: &SpeakerModelSpec) -> Self {
        Self {
            id: spec.id.into(),
            revision: spec.revision.into(),
            dim: spec.dim,
        }
    }
}

/// One enrolment phrase, as kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhraseRecord {
    /// Under `owner/enrolment/`.
    pub file: String,
    pub duration_secs: f32,
    pub speech_secs: f32,
}

/// The owner's voice print (`owner/profile.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeakerProfile {
    pub version: u32,
    /// The owner's name when they enrolled (for display).
    pub owner_name: String,
    /// Milliseconds since the epoch.
    pub created_ms: u64,
    pub phrases: Vec<PhraseRecord>,
    /// `None`: no model was installed yet; the phrases wait for one.
    pub model: Option<ProfileModel>,
    /// One per phrase, normalised (empty without a model).
    pub embeddings: Vec<Vec<f32>>,
    /// Their normalised mean: what utterances are scored against.
    pub mean: Vec<f32>,
    /// Leave-one-phrase-out: each phrase against the mean of the others.
    /// A quality check of the enrolment only ([`SpeakerProfile::weak_phrases`]).
    pub self_scores: Vec<f32>,
    /// A per-user threshold, written by builds before the speaker trial's
    /// rule: read and ignored (thresholds are global, by length).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<f32>,
    /// Phrases (indexes) whose self-score is under the model's
    /// [`Policy::weak_phrase`]: a sign of a bad enrolment (noise, another
    /// voice, a wrong take), to suggest recording again.
    #[serde(default)]
    pub weak_phrases: Vec<usize>,
}

/// What a stored profile is worth with the model this build has now.
#[derive(Debug, Clone, PartialEq)]
pub enum ProfileState {
    Absent,
    /// Phrases kept, no model installed (or none registered): the gate is
    /// inactive.
    AwaitingModel(SpeakerProfile),
    /// Embeddings of the installed model: the gate can run.
    Ready(SpeakerProfile),
    /// Made with another model or revision and its phrases are gone: the
    /// owner must enrol again (embeddings are never compared across models).
    NeedsReenrolment(SpeakerProfile),
}

impl ProfileState {
    pub fn profile(&self) -> Option<&SpeakerProfile> {
        match self {
            Self::Absent => None,
            Self::AwaitingModel(p) | Self::Ready(p) | Self::NeedsReenrolment(p) => Some(p),
        }
    }

    pub fn ready(&self) -> Option<&SpeakerProfile> {
        match self {
            Self::Ready(p) => Some(p),
            _ => None,
        }
    }
}

/// Cosine similarity, 0 for empty or mismatched vectors.
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na * nb)
    }
}

pub(crate) fn normalised(mut v: Vec<f32>) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 && n.is_finite() {
        for x in &mut v {
            *x /= n;
        }
    }
    v
}

fn mean_of(embs: &[&Vec<f32>]) -> Vec<f32> {
    let Some(first) = embs.first() else {
        return Vec::new();
    };
    let mut m = vec![0.0; first.len()];
    for e in embs {
        for (a, x) in m.iter_mut().zip(e.iter()) {
            *a += x;
        }
    }
    normalised(m)
}

/// The mean of a set of enrolment embeddings (normalised), the
/// leave-one-phrase-out self-scores, and the phrases scoring under the
/// model's [`Policy::weak_phrase`]. With a single phrase there are no
/// self-scores.
pub fn enrolment_stats(embs: &[Vec<f32>], policy: &Policy) -> (Vec<f32>, Vec<f32>, Vec<usize>) {
    let all: Vec<&Vec<f32>> = embs.iter().collect();
    let mean = mean_of(&all);
    let self_scores: Vec<f32> = (0..embs.len())
        .filter(|_| embs.len() > 1)
        .map(|i| {
            let others: Vec<&Vec<f32>> = all
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, e)| *e)
                .collect();
            cosine(&embs[i], &mean_of(&others))
        })
        .collect();
    let weak = self_scores
        .iter()
        .enumerate()
        .filter(|(_, s)| **s < policy.weak_phrase)
        .map(|(i, _)| i)
        .collect();
    (mean, self_scores, weak)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Owner-only files: the voice print is personal data.
fn restrict(path: &Path, dir: bool) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if dir { 0o700 } else { 0o600 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = (path, dir);
    Ok(())
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| EngineError::io(&tmp, e))?;
    restrict(&tmp, false).map_err(|e| EngineError::io(&tmp, e))?;
    std::fs::rename(&tmp, path).map_err(|e| EngineError::io(path, e))
}

fn wav_bytes(samples: &[f32]) -> Result<Vec<u8>> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut cur = std::io::Cursor::new(Vec::new());
    {
        let mut w = hound::WavWriter::new(&mut cur, spec)
            .map_err(|e| EngineError::Internal(format!("wav: {e}")))?;
        for s in samples {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)
                .map_err(|e| EngineError::Internal(format!("wav: {e}")))?;
        }
        w.finalize()
            .map_err(|e| EngineError::Internal(format!("wav: {e}")))?;
    }
    Ok(cur.into_inner())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| EngineError::Internal(format!("speaker task: {e}")))?
}

type Loaded = Option<(&'static str, &'static str, Arc<dyn SpeakerVerifier>)>;

/// A background embedding (a voice print's window, a clip's voice) waits
/// at most this long for the user's utterances being scored to finish
/// before it runs anyway (they take 0.1 to 0.5 s each).
pub const BACKGROUND_YIELD_MAX: Duration = Duration::from_secs(2);

/// The owner's voice print and the speaker model, under one app root.
pub struct SpeakerService {
    models: ModelStore,
    owner_dir: PathBuf,
    registry: Vec<&'static SpeakerModelSpec>,
    loaded: Mutex<Loaded>,
    /// The user's utterances being scored now ([`SpeakerService::embed`]):
    /// background embeddings wait for them ([`SpeakerService::embed_sample`]).
    foreground: Arc<AtomicUsize>,
    /// One write of the owner's files at a time.
    io: tokio::sync::Mutex<()>,
}

/// Counts one foreground embedding while alive.
struct Foreground(Arc<AtomicUsize>);

impl Foreground {
    fn enter(c: &Arc<AtomicUsize>) -> Self {
        c.fetch_add(1, Ordering::SeqCst);
        Self(c.clone())
    }
}

impl Drop for Foreground {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl SpeakerService {
    /// The service users get: [`models::ALL`].
    pub fn new(root: &Path, models: ModelStore) -> Self {
        Self::with_registry(root, models, models::ALL.to_vec())
    }

    pub fn with_registry(
        root: &Path,
        models: ModelStore,
        registry: Vec<&'static SpeakerModelSpec>,
    ) -> Self {
        Self {
            models,
            owner_dir: root.join(OWNER_DIR),
            registry,
            loaded: Mutex::new(None),
            foreground: Arc::new(AtomicUsize::new(0)),
            io: tokio::sync::Mutex::new(()),
        }
    }

    /// The model in use: the first registered one.
    pub fn spec(&self) -> Option<&'static SpeakerModelSpec> {
        self.registry.first().copied()
    }

    pub fn owner_dir(&self) -> &Path {
        &self.owner_dir
    }

    pub fn models_dir(&self) -> PathBuf {
        self.models.root().join(SPEAKER_DIR)
    }

    fn model_dir(&self, spec: &SpeakerModelSpec) -> PathBuf {
        self.models_dir().join(spec.id)
    }

    /// The model's files are all on disk (a few stats).
    pub fn installed(&self) -> bool {
        self.spec().is_some_and(|s| {
            let dir = self.model_dir(s);
            s.files.iter().all(|f| {
                std::fs::metadata(dir.join(f.file.path)).is_ok_and(|m| m.len() == f.file.size)
            })
        })
    }

    /// A model is registered and installed: embeddings can be made.
    pub fn available(&self) -> bool {
        self.installed()
    }

    /// Downloads the model's files (resumable, hashed). At once when there.
    pub async fn install(
        &self,
        progress: &(dyn Fn(DownloadProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let spec = self.spec().ok_or(EngineError::NoSpeakerModel)?;
        let dir = self.model_dir(spec);
        for f in spec.files {
            self.models
                .ensure_url(
                    f.url,
                    f.file.path,
                    f.file.size,
                    (!f.file.sha256.is_empty()).then_some(f.file.sha256),
                    &dir.join(f.file.path),
                    progress,
                    cancel,
                )
                .await?;
        }
        Ok(())
    }

    /// Deletes the model's files (the print and the phrases stay: the
    /// gate waits for a model again). Frees it first.
    pub async fn remove(&self) -> Result<()> {
        self.unload();
        let Some(spec) = self.spec() else {
            return Ok(());
        };
        let dir = self.model_dir(spec);
        blocking(move || match std::fs::remove_dir_all(&dir) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(EngineError::io(&dir, e)),
        })
        .await
    }

    /// Bytes on disk of the model's folder. Blocking.
    pub fn disk_bytes(&self) -> u64 {
        crate::artifacts::disk_usage(&self.models_dir()).unwrap_or(0)
    }

    /// The model, loaded once (lazily), for callers that embed many windows
    /// in a row on their own blocking thread (diarisation).
    pub fn loaded_verifier(&self) -> Result<Arc<dyn SpeakerVerifier>> {
        self.verifier()
    }

    fn verifier(&self) -> Result<Arc<dyn SpeakerVerifier>> {
        let spec = self.spec().ok_or(EngineError::NoSpeakerModel)?;
        let mut g = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((id, rev, v)) = g.as_ref()
            && *id == spec.id
            && *rev == spec.revision
        {
            return Ok(v.clone());
        }
        if !self.installed() {
            return Err(EngineError::NoSpeakerModel);
        }
        let v: Arc<dyn SpeakerVerifier> = Arc::from((spec.load)(&self.model_dir(spec))?);
        log::info!("speaker model {} loaded", spec.id);
        *g = Some((spec.id, spec.revision, v.clone()));
        Ok(v)
    }

    /// Frees the model (it is small; for tests and a removal).
    pub fn unload(&self) {
        self.loaded.lock().unwrap_or_else(|e| e.into_inner()).take();
    }

    /// The model is in memory.
    pub fn is_loaded(&self) -> bool {
        self.loaded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    /// Loads the model now, on a blocking thread, so that the first
    /// utterance is not the one that waits for it (11 s in a debug build,
    /// a fraction of a second in release). Nothing when already loaded.
    pub async fn preload(self: &Arc<Self>) -> Result<()> {
        let me = self.clone();
        blocking(move || me.verifier().map(|_| ())).await
    }

    /// The normalised embedding of `audio` (any rate; resampled to 16 kHz):
    /// the user's utterance, scored before anything in the background.
    /// Too short: an error. The model is loaded (if needed) and run on a
    /// blocking thread: never on the async runtime's threads, where a load
    /// once stalled the transcription running beside it for 11 s.
    pub async fn embed(self: &Arc<Self>, audio: Mono) -> Result<Vec<f32>> {
        let _fg = Foreground::enter(&self.foreground);
        self.embed_now(audio).await
    }

    async fn embed_now(self: &Arc<Self>, audio: Mono) -> Result<Vec<f32>> {
        let me = self.clone();
        let dim = self.spec().map(|s| s.dim).unwrap_or(0);
        blocking(move || {
            let v = me.verifier()?;
            let m = resample(&audio, SAMPLE_RATE)?;
            if (m.samples.len() as f32) < MIN_EMBED_SECS * SAMPLE_RATE as f32 {
                return Err(EngineError::Speaker("too little audio to embed".into()));
            }
            let e = normalised(v.embed(&m.samples)?);
            if e.len() != dim || e.iter().any(|x| !x.is_finite()) {
                return Err(EngineError::Speaker(format!(
                    "the model gave {} values, expected {dim}",
                    e.len()
                )));
            }
            Ok(e)
        })
        .await
    }

    /// Waits while the user's utterances are being scored (at most
    /// [`BACKGROUND_YIELD_MAX`]).
    async fn yield_to_foreground(&self) {
        let start = tokio::time::Instant::now();
        while self.foreground.load(Ordering::SeqCst) > 0 && start.elapsed() < BACKGROUND_YIELD_MAX {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// The print of a sample of a voice (any rate): the normalised mean of
    /// its windows' embeddings ([`voice_print::windows`]). Background work:
    /// each window waits for the user's utterances being scored first.
    pub async fn embed_sample(self: &Arc<Self>, audio: Mono) -> Result<Vec<f32>> {
        let m = blocking(move || resample(&audio, SAMPLE_RATE)).await?;
        let mut embs = Vec::new();
        for (a, b) in voice_print::windows(m.samples.len()) {
            if (b - a) as f32 >= MIN_EMBED_SECS * SAMPLE_RATE as f32 {
                self.yield_to_foreground().await;
                embs.push(
                    self.embed_now(Mono {
                        samples: m.samples[a..b].to_vec(),
                        rate: SAMPLE_RATE,
                    })
                    .await?,
                );
            }
        }
        if embs.is_empty() {
            return Err(EngineError::Speaker("too little audio to embed".into()));
        }
        Ok(voice_print::mean(&embs))
    }

    /// `audio` scored against `profile` (which must be [`ProfileState::Ready`]).
    pub async fn score(self: &Arc<Self>, profile: &SpeakerProfile, audio: Mono) -> Result<f32> {
        let e = self.embed(audio).await?;
        Ok(cosine(&e, &profile.mean))
    }

    fn profile_path(&self) -> PathBuf {
        self.owner_dir.join(PROFILE_FILE)
    }

    fn enrolment_dir(&self) -> PathBuf {
        self.owner_dir.join(ENROLMENT_DIR)
    }

    /// The stored profile, if any (an unreadable file reads as none).
    pub async fn load(&self) -> Option<SpeakerProfile> {
        let path = self.profile_path();
        blocking(move || {
            Ok(std::fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice::<SpeakerProfile>(&b).ok()))
        })
        .await
        .ok()
        .flatten()
    }

    /// What `profile` is worth with the model installed now.
    pub fn state_of(&self, profile: Option<SpeakerProfile>) -> ProfileState {
        let Some(p) = profile else {
            return ProfileState::Absent;
        };
        let current = self
            .spec()
            .filter(|_| self.available())
            .map(ProfileModel::of);
        match (&p.model, current) {
            (_, None) => ProfileState::AwaitingModel(p),
            (Some(m), Some(c)) if *m == c && !p.mean.is_empty() => ProfileState::Ready(p),
            _ if self.phrases_kept(&p) => ProfileState::AwaitingModel(p),
            _ => ProfileState::NeedsReenrolment(p),
        }
    }

    fn phrases_kept(&self, p: &SpeakerProfile) -> bool {
        !p.phrases.is_empty()
            && p.phrases
                .iter()
                .all(|r| self.enrolment_dir().join(&r.file).is_file())
    }

    /// The profile as it can be used now: loaded, and computed from the kept
    /// phrases when a model is installed and the stored embeddings are of
    /// another model, or missing. The answer to "is there a usable print?".
    pub async fn current(self: &Arc<Self>) -> ProfileState {
        let state = self.state_of(self.load().await);
        match state {
            ProfileState::AwaitingModel(p) if self.available() => {
                match self.reembed(p.clone()).await {
                    Ok(p) => ProfileState::Ready(p),
                    Err(e) => {
                        log::warn!("speaker: the kept phrases could not be embedded: {e}");
                        ProfileState::AwaitingModel(p)
                    }
                }
            }
            s => s,
        }
    }

    async fn reembed(self: &Arc<Self>, mut p: SpeakerProfile) -> Result<SpeakerProfile> {
        let spec = self.spec().ok_or(EngineError::NoSpeakerModel)?;
        let dir = self.enrolment_dir();
        let mut embs = Vec::new();
        for r in &p.phrases {
            let path = dir.join(&r.file);
            let mono = blocking(move || crate::zonos::audio::read_wav(&path)).await?;
            embs.push(self.embed(mono).await?);
        }
        let (mean, self_scores, weak) = enrolment_stats(&embs, &spec.policy);
        p.model = Some(ProfileModel::of(spec));
        p.embeddings = embs;
        p.mean = mean;
        p.self_scores = self_scores;
        p.threshold = None;
        if !weak.is_empty() {
            log::info!(
                "speaker: {} of {} enrolment phrases score low against the others",
                weak.len(),
                p.phrases.len()
            );
        }
        p.weak_phrases = weak;
        self.save(&p).await?;
        log::info!(
            "speaker: the owner's print was computed with {} ({} phrases)",
            spec.id,
            p.phrases.len()
        );
        Ok(p)
    }

    async fn save(&self, p: &SpeakerProfile) -> Result<()> {
        let _g = self.io.lock().await;
        let (dir, path) = (self.owner_dir.clone(), self.profile_path());
        let bytes =
            serde_json::to_vec_pretty(p).map_err(|e| EngineError::Internal(e.to_string()))?;
        blocking(move || {
            std::fs::create_dir_all(&dir).map_err(|e| EngineError::io(&dir, e))?;
            restrict(&dir, true).map_err(|e| EngineError::io(&dir, e))?;
            write_private(&path, &bytes)
        })
        .await
    }

    /// Makes the owner's profile from the enrolment phrases (any rate): the
    /// phrases are kept as 16 kHz WAVs (0600), replacing any earlier
    /// enrolment, and embedded at once when a model is installed (else the
    /// profile waits for one).
    pub async fn enrol(
        self: &Arc<Self>,
        owner_name: &str,
        phrases: Vec<Mono>,
    ) -> Result<SpeakerProfile> {
        if phrases.is_empty() {
            return Err(EngineError::InvalidReference("no enrolment phrase".into()));
        }
        let dir = self.enrolment_dir();
        let owner = self.owner_dir.clone();
        let records = {
            let _g = self.io.lock().await;
            blocking(move || {
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).map_err(|e| EngineError::io(&dir, e))?;
                restrict(&owner, true).map_err(|e| EngineError::io(&owner, e))?;
                restrict(&dir, true).map_err(|e| EngineError::io(&dir, e))?;
                let mut out = Vec::new();
                for (i, m) in phrases.iter().enumerate() {
                    let m = resample(m, SAMPLE_RATE)?;
                    let q = quality::analyse(&m.samples, SAMPLE_RATE);
                    let file = format!("phrase-{}.wav", i + 1);
                    write_private(&dir.join(&file), &wav_bytes(&m.samples)?)?;
                    out.push(PhraseRecord {
                        file,
                        duration_secs: q.duration_secs,
                        speech_secs: q.speech_secs,
                    });
                }
                Ok(out)
            })
            .await?
        };
        let p = SpeakerProfile {
            version: PROFILE_VERSION,
            owner_name: owner_name.into(),
            created_ms: now_ms(),
            phrases: records,
            model: None,
            embeddings: Vec::new(),
            mean: Vec::new(),
            self_scores: Vec::new(),
            threshold: None,
            weak_phrases: Vec::new(),
        };
        if self.available() {
            self.reembed(p).await
        } else {
            self.save(&p).await?;
            Ok(p)
        }
    }

    /// Deletes the print and the phrases ("delete my voice print").
    pub async fn delete(&self) -> Result<()> {
        let _g = self.io.lock().await;
        let dir = self.owner_dir.clone();
        blocking(move || match std::fs::remove_dir_all(&dir) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(EngineError::io(&dir, e)),
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::test_double::{self, alice, bob};
    use super::*;

    fn service(dir: &Path, spec: &'static SpeakerModelSpec) -> Arc<SpeakerService> {
        Arc::new(SpeakerService::with_registry(
            dir,
            ModelStore::new(dir.join("models")),
            vec![spec],
        ))
    }

    fn mono(s: Vec<f32>) -> Mono {
        Mono {
            samples: s,
            rate: SAMPLE_RATE,
        }
    }

    fn phrases(f: fn(f32, u32) -> Vec<f32>) -> Vec<Mono> {
        (1..=5).map(|i| mono(f(5.0, i))).collect()
    }

    #[tokio::test]
    async fn enrol_round_trip_permissions_and_scores() {
        let dir = tempfile::tempdir().unwrap();
        let s = service(dir.path(), &test_double::SPEC);
        assert_eq!(s.current().await, ProfileState::Absent);
        let p = s.enrol("John", phrases(alice)).await.unwrap();
        assert_eq!(p.phrases.len(), 5);
        assert_eq!(p.embeddings.len(), 5);
        assert_eq!(p.self_scores.len(), 5);
        assert!(p.threshold.is_none(), "no per-user threshold");
        assert!(p.weak_phrases.is_empty(), "{:?}", p.self_scores);
        let th = test_double::SPEC
            .policy
            .threshold(3.0, Strictness::Balanced);
        // Round trip.
        let back = s.load().await.unwrap();
        assert_eq!(back, p);
        assert!(matches!(s.current().await, ProfileState::Ready(_)));
        // Private files.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&dir.path().join("owner/profile.json")), 0o600);
            assert_eq!(
                mode(&dir.path().join("owner/enrolment/phrase-1.wav")),
                0o600
            );
            assert_eq!(mode(&dir.path().join("owner")), 0o700);
        }
        // The owner scores above the threshold, someone else below.
        let own = s.score(&p, mono(alice(3.0, 42))).await.unwrap();
        let other = s.score(&p, mono(bob(3.0, 42))).await.unwrap();
        assert!(own >= th, "{own} {th}");
        assert!(other < th - 0.05, "{other}");
        // Deletion removes everything.
        s.delete().await.unwrap();
        assert!(!dir.path().join("owner").exists());
        assert_eq!(s.current().await, ProfileState::Absent);
    }

    #[tokio::test]
    async fn without_a_model_the_phrases_wait_and_are_embedded_later() {
        let dir = tempfile::tempdir().unwrap();
        let none = Arc::new(SpeakerService::with_registry(
            dir.path(),
            ModelStore::new(dir.path().join("models")),
            vec![],
        ));
        let p = none.enrol("John", phrases(alice)).await.unwrap();
        assert!(p.model.is_none() && p.mean.is_empty());
        assert!(matches!(
            none.current().await,
            ProfileState::AwaitingModel(_)
        ));
        assert!(matches!(
            none.embed(mono(alice(1.0, 1))).await,
            Err(EngineError::NoSpeakerModel)
        ));
        // A model arrives: computed from the kept phrases.
        let s = service(dir.path(), &test_double::SPEC);
        let ProfileState::Ready(p) = s.current().await else {
            panic!("not ready")
        };
        assert_eq!(p.model.as_ref().unwrap().id, "test-spectral");
        assert_eq!(p.embeddings.len(), 5);
    }

    #[tokio::test]
    async fn a_revision_change_reembeds_or_asks_to_enrol_again() {
        let dir = tempfile::tempdir().unwrap();
        let s1 = service(dir.path(), &test_double::SPEC);
        let p1 = s1.enrol("John", phrases(alice)).await.unwrap();
        assert_eq!(p1.model.as_ref().unwrap().revision, "1");
        // Revision 2, phrases kept: re-embedded, never compared with rev 1.
        let s2 = service(dir.path(), &test_double::SPEC_V2);
        let ProfileState::Ready(p2) = s2.current().await else {
            panic!()
        };
        assert_eq!(p2.model.as_ref().unwrap().revision, "2");
        // Phrases gone: the user must enrol again.
        std::fs::remove_dir_all(dir.path().join("owner/enrolment")).unwrap();
        let s1 = service(dir.path(), &test_double::SPEC);
        assert!(matches!(
            s1.current().await,
            ProfileState::NeedsReenrolment(_)
        ));
    }

    #[test]
    fn self_scores_flag_a_bad_phrase_and_set_no_threshold() {
        let mut embs: Vec<Vec<f32>> = (1..=5)
            .map(|i| test_double::embed(&alice(4.0, i)))
            .collect();
        let policy = &test_double::SPEC.policy;
        let (mean, scores, weak) = enrolment_stats(&embs, policy);
        assert_eq!(scores.len(), 5);
        assert!((cosine(&mean, &mean) - 1.0).abs() < 1e-4);
        assert!(weak.is_empty(), "{scores:?}");
        // Someone else's take among the phrases: flagged.
        embs.push(test_double::embed(&bob(4.0, 9)));
        let (_, scores, weak) = enrolment_stats(&embs, policy);
        assert_eq!(weak, vec![5], "{scores:?}");
        // One phrase: no self-score.
        let (_, s, w) = enrolment_stats(&embs[..1], policy);
        assert!(s.is_empty() && w.is_empty());
    }

    /// Every embedding made by [`SLOW`]: (samples, start, end).
    static RUNS: Mutex<Vec<(usize, std::time::Instant, std::time::Instant)>> =
        Mutex::new(Vec::new());

    struct SlowVerifier;

    impl SpeakerVerifier for SlowVerifier {
        fn embed(&self, samples: &[f32]) -> Result<Vec<f32>> {
            let start = std::time::Instant::now();
            std::thread::sleep(Duration::from_millis(60));
            RUNS.lock()
                .unwrap()
                .push((samples.len(), start, std::time::Instant::now()));
            Ok(test_double::embed(samples))
        }
    }

    /// A verifier taking 60 ms per embedding, recording when each ran.
    static SLOW: SpeakerModelSpec = SpeakerModelSpec {
        id: "test-slow",
        load: |_dir: &Path| Ok(Box::new(SlowVerifier)),
        ..test_double::SPEC
    };

    /// The user's utterance is scored while a voice print is being made:
    /// it runs at once, in its own time, and no window of the print starts
    /// while it runs (the print yields between windows).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn scoring_the_user_has_priority_over_a_print_being_made() {
        let dir = tempfile::tempdir().unwrap();
        let s = service(dir.path(), &SLOW);
        s.preload().await.unwrap();
        assert!(s.is_loaded());
        RUNS.lock().unwrap().clear();
        // A 12 s sample: seven 3 s windows, 0.42 s of work at least.
        let bg = {
            let s = s.clone();
            tokio::spawn(async move { s.embed_sample(mono(alice(12.0, 1))).await })
        };
        tokio::time::sleep(Duration::from_millis(90)).await;
        let user = mono(alice(2.0, 2));
        let t = std::time::Instant::now();
        s.embed(user).await.unwrap();
        let took = t.elapsed();
        assert!(took < Duration::from_millis(200), "{took:?}");
        bg.await.unwrap().unwrap();
        let runs = RUNS.lock().unwrap().clone();
        let fg = runs
            .iter()
            .find(|r| r.0 == 2 * SAMPLE_RATE as usize)
            .copied()
            .unwrap();
        let windows: Vec<_> = runs.iter().filter(|r| r.0 != fg.0).collect();
        assert_eq!(windows.len(), 7);
        for w in windows {
            assert!(
                !(w.1 > fg.1 && w.1 < fg.2),
                "a print window started while the user was scored"
            );
        }
    }

    /// A profile written by a build with per-user thresholds still loads.
    #[test]
    fn an_old_profile_with_a_threshold_loads() {
        let json = serde_json::json!({
            "version": 1, "ownerName": "V", "createdMs": 1,
            "phrases": [], "model": null, "embeddings": [], "mean": [],
            "selfScores": [], "threshold": 0.71
        });
        let p: SpeakerProfile = serde_json::from_value(json).unwrap();
        assert_eq!(p.threshold, Some(0.71));
        assert!(p.weak_phrases.is_empty());
    }
}
