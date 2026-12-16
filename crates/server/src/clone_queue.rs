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

//! Voice clone requests from agents, which only the user can approve.
//!
//! Upstream forbids cloning a voice without authorisation, and an agent
//! must never be able to clone on its own. So an agent can only *queue* a
//! request ([`AgentCloneQueue`]: submit and read, nothing else). Approval is
//! [`CloneQueue::approve`], which takes the user's explicit consent flag and
//! is called by the app's UI command, never by the MCP tools: the tool
//! handler holds an [`AgentCloneQueue`], which has no way to reach it.
//!
//! The reference audio is copied into the app data directory when the
//! request is made (the agent's file may disappear) and deleted as soon as
//! the request ends, whichever way. Pending requests expire after
//! [`REQUEST_TTL`] and at most [`MAX_PENDING`] wait at a time. Requests live
//! in memory only: the directory is cleared when the queue is created.

use cs_engine::ModelId;
use cs_engine::zonos::audio::Mono;
use serde::Serialize;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio_util::sync::CancellationToken;

use crate::audio_file::write_wav;
use crate::studio::{ApiError, ApiResult};

/// How long a request waits for the user.
pub const REQUEST_TTL: Duration = Duration::from_secs(10 * 60);
/// Requests waiting at once; more are refused (an agent cannot flood the UI).
pub const MAX_PENDING: usize = 3;
/// Ended requests kept so that agents can read the outcome.
pub const MAX_ENDED: usize = 20;
/// A reference shorter than this cannot be cloned (as in the app).
pub const MIN_REFERENCE_SECS: f64 = 3.0;
/// The longest file accepted: the app's recording cap. The app trims the
/// silence and cuts it to 10 s of speech at a pause, as for a recording.
pub const MAX_REFERENCE_SECS: f64 = 30.0;
/// Longest voice transcript accepted.
pub const MAX_TRANSCRIPT_CHARS: usize = 1000;

/// `CloneRequestState` in api.ts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CloneState {
    /// Waiting for the user.
    Pending,
    /// The user approved it; the voice is being cloned.
    Cloning,
    /// Cloned: `voice_id` is the new voice.
    Approved,
    /// The user refused it.
    Rejected,
    /// Approved, but cloning failed: `error` says why.
    Failed,
    /// Nobody answered within [`REQUEST_TTL`].
    Expired,
}

impl CloneState {
    pub fn is_final(self) -> bool {
        !matches!(self, Self::Pending | Self::Cloning)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Cloning => "cloning",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
            Self::Failed => "failed",
            Self::Expired => "expired",
        }
    }
}

/// `CloneRequest` in api.ts. Everything but the state comes from the agent:
/// untrusted text, to show as text and never interpret.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneRequest {
    pub id: String,
    pub name: String,
    pub language: String,
    pub model: ModelId,
    pub transcript: Option<String>,
    /// The file the agent named, as it named it.
    pub source_path: String,
    pub duration_secs: f64,
    /// Unix time in milliseconds.
    pub created_at: u64,
    pub expires_at: u64,
    pub state: CloneState,
    pub voice_id: Option<String>,
    pub error: Option<String>,
}

/// What an agent asks for, already validated by the tool layer.
#[derive(Debug, Clone)]
pub struct NewCloneRequest {
    pub name: String,
    pub language: String,
    pub model: ModelId,
    pub transcript: Option<String>,
    pub source_path: String,
    pub audio: Mono,
}

/// What [`CloneQueue::approve`] hands the app to clone with.
#[derive(Debug, Clone, PartialEq)]
pub struct ApprovedClone {
    pub id: String,
    pub name: String,
    pub language: String,
    pub model: ModelId,
    pub transcript: Option<String>,
    /// The copied reference, mono 16-bit. Deleted by [`CloneQueue::finish`].
    pub wav: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CloneEvent {
    Added(CloneRequest),
    /// The request reached a final state.
    Resolved(CloneRequest),
}

pub type Notify = Arc<dyn Fn(CloneEvent) + Send + Sync>;

/// Errors of the UI side of the queue.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum QueueError {
    #[error("This clone request does not exist any more.")]
    NotFound,
    #[error("This clone request is {} and can no longer be answered.", .0.as_str())]
    NotPending(CloneState),
    #[error("Cloning a voice requires the explicit consent of the person whose voice it is.")]
    ConsentRequired,
}

struct Entry {
    req: CloneRequest,
    /// The copied reference, while the request has not ended.
    wav: Option<PathBuf>,
    deadline: Instant,
}

#[derive(Default)]
struct Inner {
    /// Oldest first.
    entries: VecDeque<Entry>,
}

pub struct CloneQueue {
    dir: PathBuf,
    ttl: Duration,
    inner: Mutex<Inner>,
    notify: Notify,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn remove_wav(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => log::warn!("could not remove {}: {e}", path.display()),
    }
}

impl CloneQueue {
    /// `dir`: where reference copies wait, under the app data directory.
    /// Removes what a previous run left there (requests do not survive a
    /// restart). Blocking.
    pub fn new(dir: impl Into<PathBuf>, notify: Notify) -> Self {
        Self::with_ttl(dir, notify, REQUEST_TTL)
    }

    pub fn with_ttl(dir: impl Into<PathBuf>, notify: Notify, ttl: Duration) -> Self {
        let dir = dir.into();
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => log::debug!("removed stale clone requests in {}", dir.display()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => log::warn!("could not clear {}: {e}", dir.display()),
        }
        Self {
            dir,
            ttl,
            inner: Mutex::new(Inner::default()),
            notify,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Ends `entry` in `state`: deletes its audio, keeps the record.
    fn end(entry: &mut Entry, state: CloneState) -> CloneRequest {
        entry.req.state = state;
        if let Some(wav) = entry.wav.take() {
            remove_wav(&wav);
        }
        entry.req.clone()
    }

    /// Drops the oldest ended records beyond [`MAX_ENDED`].
    fn prune(inner: &mut Inner) {
        let ended = inner
            .entries
            .iter()
            .filter(|e| e.req.state.is_final())
            .count();
        let mut excess = ended.saturating_sub(MAX_ENDED);
        inner.entries.retain(|e| {
            if excess > 0 && e.req.state.is_final() {
                excess -= 1;
                false
            } else {
                true
            }
        });
    }

    fn emit(&self, events: Vec<CloneEvent>) {
        for e in events {
            (self.notify)(e);
        }
    }

    /// Expires the pending requests past their deadline. Blocking (file
    /// removal); cheap when nothing expires.
    pub fn sweep(&self) {
        let now = Instant::now();
        let expired: Vec<CloneEvent> = {
            let mut inner = self.lock();
            let out = inner
                .entries
                .iter_mut()
                .filter(|e| e.req.state == CloneState::Pending && e.deadline <= now)
                .map(|e| CloneEvent::Resolved(Self::end(e, CloneState::Expired)))
                .collect();
            Self::prune(&mut inner);
            out
        };
        for e in &expired {
            if let CloneEvent::Resolved(r) = e {
                log::info!("clone request {} expired", r.id);
            }
        }
        self.emit(expired);
    }

    /// Sweeps every few seconds until `cancel`, so the UI hears of expired
    /// requests without polling.
    pub async fn run_expiry(self: Arc<Self>, cancel: CancellationToken) {
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        loop {
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = tick.tick() => {
                    let q = self.clone();
                    let _ = tokio::task::spawn_blocking(move || q.sweep()).await;
                }
            }
        }
    }

    fn pending_count(inner: &Inner) -> usize {
        inner
            .entries
            .iter()
            .filter(|e| e.req.state == CloneState::Pending)
            .count()
    }

    fn too_many() -> ApiError {
        ApiError::busy(format!(
            "{MAX_PENDING} clone requests are already waiting for the user. Wait until they \
             are answered or expire."
        ))
    }

    /// Queues a request: copies the audio, then announces it. Blocking.
    pub fn submit(&self, new: NewCloneRequest) -> ApiResult<CloneRequest> {
        self.sweep();
        if Self::pending_count(&self.lock()) >= MAX_PENDING {
            return Err(Self::too_many());
        }
        let id = crate::token::random_hex(8)
            .map_err(|e| ApiError::failed(format!("no randomness available: {e}")))?;
        let wav = self.dir.join(format!("{id}.wav"));
        write_wav(&wav, &new.audio).map_err(|e| {
            remove_wav(&wav);
            ApiError::failed(format!("Could not store the reference audio: {e}"))
        })?;
        let created_at = now_ms();
        let req = CloneRequest {
            id,
            name: new.name,
            language: new.language,
            model: new.model,
            transcript: new.transcript,
            source_path: new.source_path,
            duration_secs: new.audio.duration_secs(),
            created_at,
            expires_at: created_at + self.ttl.as_millis() as u64,
            state: CloneState::Pending,
            voice_id: None,
            error: None,
        };
        {
            let mut inner = self.lock();
            // Checked again: another submit may have won meanwhile.
            if Self::pending_count(&inner) >= MAX_PENDING {
                drop(inner);
                remove_wav(&wav);
                return Err(Self::too_many());
            }
            inner.entries.push_back(Entry {
                req: req.clone(),
                wav: Some(wav),
                deadline: Instant::now() + self.ttl,
            });
        }
        log::info!("clone request {} queued for the user", req.id);
        self.emit(vec![CloneEvent::Added(req.clone())]);
        Ok(req)
    }

    /// The request `id`, in its current state.
    pub fn get(&self, id: &str) -> Option<CloneRequest> {
        self.sweep();
        self.lock()
            .entries
            .iter()
            .find(|e| e.req.id == id)
            .map(|e| e.req.clone())
    }

    /// Every request still known, newest first.
    pub fn list(&self) -> Vec<CloneRequest> {
        self.sweep();
        self.lock()
            .entries
            .iter()
            .rev()
            .map(|e| e.req.clone())
            .collect()
    }

    /// The reference of a pending request, for the user to listen to.
    pub fn pending_wav(&self, id: &str) -> Result<PathBuf, QueueError> {
        self.sweep();
        let inner = self.lock();
        let e = inner
            .entries
            .iter()
            .find(|e| e.req.id == id)
            .ok_or(QueueError::NotFound)?;
        match (&e.wav, e.req.state) {
            (Some(wav), CloneState::Pending) => Ok(wav.clone()),
            (_, state) => Err(QueueError::NotPending(state)),
        }
    }

    /// **UI only.** The user approves request `id`. `consent` is the same
    /// explicit checkbox as in the app's own flow ("I have the consent of
    /// the person whose voice this is"); without it nothing happens. The
    /// request moves to `cloning` and the app clones from the returned
    /// audio, then calls [`CloneQueue::finish`].
    pub fn approve(&self, id: &str, consent: bool) -> Result<ApprovedClone, QueueError> {
        if !consent {
            return Err(QueueError::ConsentRequired);
        }
        self.sweep();
        let mut inner = self.lock();
        let e = inner
            .entries
            .iter_mut()
            .find(|e| e.req.id == id)
            .ok_or(QueueError::NotFound)?;
        let wav = match (&e.wav, e.req.state) {
            (Some(wav), CloneState::Pending) => wav.clone(),
            (_, state) => return Err(QueueError::NotPending(state)),
        };
        e.req.state = CloneState::Cloning;
        log::info!("clone request {id} approved by the user");
        Ok(ApprovedClone {
            id: e.req.id.clone(),
            name: e.req.name.clone(),
            language: e.req.language.clone(),
            model: e.req.model,
            transcript: e.req.transcript.clone(),
            wav,
        })
    }

    /// **UI only.** Ends an approved request with the cloning outcome: the
    /// new voice's id, or why it failed. Deletes the audio.
    pub fn finish(&self, id: &str, outcome: Result<String, String>) -> Option<CloneRequest> {
        let resolved = {
            let mut inner = self.lock();
            let e = inner
                .entries
                .iter_mut()
                .find(|e| e.req.id == id && e.req.state == CloneState::Cloning)?;
            let state = match outcome {
                Ok(voice_id) => {
                    e.req.voice_id = Some(voice_id);
                    CloneState::Approved
                }
                Err(reason) => {
                    e.req.error = Some(reason);
                    CloneState::Failed
                }
            };
            let r = Self::end(e, state);
            Self::prune(&mut inner);
            r
        };
        self.emit(vec![CloneEvent::Resolved(resolved.clone())]);
        Some(resolved)
    }

    /// **UI only.** The user refuses request `id`. Deletes the audio.
    pub fn reject(&self, id: &str) -> Result<CloneRequest, QueueError> {
        self.sweep();
        let resolved = {
            let mut inner = self.lock();
            let e = inner
                .entries
                .iter_mut()
                .find(|e| e.req.id == id)
                .ok_or(QueueError::NotFound)?;
            if e.req.state != CloneState::Pending {
                return Err(QueueError::NotPending(e.req.state));
            }
            let r = Self::end(e, CloneState::Rejected);
            Self::prune(&mut inner);
            r
        };
        log::info!("clone request {id} rejected by the user");
        self.emit(vec![CloneEvent::Resolved(resolved.clone())]);
        Ok(resolved)
    }
}

/// The agents' side of the queue: submit a request, read its state. It has
/// no way to approve, reject or finish one; the MCP tools only ever see this.
#[derive(Clone)]
pub struct AgentCloneQueue(Arc<CloneQueue>);

impl AgentCloneQueue {
    pub fn new(queue: Arc<CloneQueue>) -> Self {
        Self(queue)
    }

    /// See [`CloneQueue::submit`]. Blocking.
    pub fn submit(&self, new: NewCloneRequest) -> ApiResult<CloneRequest> {
        self.0.submit(new)
    }

    /// See [`CloneQueue::get`]. Blocking (an expired request's file is removed).
    pub fn get(&self, id: &str) -> Option<CloneRequest> {
        self.0.get(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio(secs: f64) -> Mono {
        Mono {
            samples: vec![0.1; (secs * 16_000.0) as usize],
            rate: 16_000,
        }
    }

    fn new_req(name: &str) -> NewCloneRequest {
        NewCloneRequest {
            name: name.into(),
            language: "fr".into(),
            model: ModelId::Zonos3Mini,
            transcript: None,
            source_path: "/tmp/x.wav".into(),
            audio: audio(4.0),
        }
    }

    fn queue(dir: &Path, ttl: Duration) -> (Arc<CloneQueue>, Arc<Mutex<Vec<CloneEvent>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let notify: Notify = Arc::new(move |e| sink.lock().unwrap().push(e));
        (
            Arc::new(CloneQueue::with_ttl(
                dir.join("clone-requests"),
                notify,
                ttl,
            )),
            events,
        )
    }

    #[test]
    fn approve_needs_consent_then_finish_deletes_the_audio() {
        let dir = tempfile::tempdir().unwrap();
        let (q, events) = queue(dir.path(), REQUEST_TTL);
        let r = q.submit(new_req("Alice")).unwrap();
        assert_eq!(r.state, CloneState::Pending);
        let wav = q.pending_wav(&r.id).unwrap();
        assert!(wav.is_file() && wav.starts_with(q.dir()));
        assert!(matches!(events.lock().unwrap()[0], CloneEvent::Added(_)));

        assert_eq!(q.approve(&r.id, false), Err(QueueError::ConsentRequired));
        assert_eq!(q.get(&r.id).unwrap().state, CloneState::Pending);

        let a = q.approve(&r.id, true).unwrap();
        assert_eq!(a.wav, wav);
        assert_eq!(q.get(&r.id).unwrap().state, CloneState::Cloning);
        // Approving twice or rejecting while cloning is refused.
        assert_eq!(
            q.approve(&r.id, true),
            Err(QueueError::NotPending(CloneState::Cloning))
        );
        assert!(q.reject(&r.id).is_err());

        let done = q.finish(&r.id, Ok("voice-1".into())).unwrap();
        assert_eq!(done.state, CloneState::Approved);
        assert_eq!(done.voice_id.as_deref(), Some("voice-1"));
        assert!(!wav.exists(), "the audio is deleted when the request ends");
        assert!(matches!(
            events.lock().unwrap().last(),
            Some(CloneEvent::Resolved(r)) if r.state == CloneState::Approved
        ));
        assert!(q.finish(&r.id, Ok("again".into())).is_none());
    }

    #[test]
    fn failure_and_rejection() {
        let dir = tempfile::tempdir().unwrap();
        let (q, _) = queue(dir.path(), REQUEST_TTL);
        let a = q.submit(new_req("A")).unwrap();
        let b = q.submit(new_req("B")).unwrap();
        let wav_b = q.pending_wav(&b.id).unwrap();
        q.approve(&a.id, true).unwrap();
        let failed = q.finish(&a.id, Err("too quiet".into())).unwrap();
        assert_eq!(failed.state, CloneState::Failed);
        assert_eq!(failed.error.as_deref(), Some("too quiet"));
        let rejected = q.reject(&b.id).unwrap();
        assert_eq!(rejected.state, CloneState::Rejected);
        assert!(!wav_b.exists());
        assert_eq!(
            q.approve(&b.id, true),
            Err(QueueError::NotPending(CloneState::Rejected))
        );
        assert_eq!(q.reject("nope"), Err(QueueError::NotFound));
        assert_eq!(q.list().len(), 2);
    }

    #[test]
    fn pending_requests_expire() {
        let dir = tempfile::tempdir().unwrap();
        let (q, events) = queue(dir.path(), Duration::from_millis(30));
        let r = q.submit(new_req("A")).unwrap();
        let wav = q.pending_wav(&r.id).unwrap();
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(q.get(&r.id).unwrap().state, CloneState::Expired);
        assert!(!wav.exists());
        assert_eq!(
            q.approve(&r.id, true),
            Err(QueueError::NotPending(CloneState::Expired))
        );
        assert!(matches!(
            events.lock().unwrap().last(),
            Some(CloneEvent::Resolved(r)) if r.state == CloneState::Expired
        ));
    }

    #[test]
    fn pending_requests_are_capped() {
        let dir = tempfile::tempdir().unwrap();
        let (q, _) = queue(dir.path(), REQUEST_TTL);
        let ids: Vec<_> = (0..MAX_PENDING)
            .map(|i| q.submit(new_req(&i.to_string())).unwrap().id)
            .collect();
        let e = q.submit(new_req("one too many")).unwrap_err();
        assert_eq!(e.code, crate::studio::ErrorCode::Busy);
        // The files of refused requests are not left behind.
        let files = std::fs::read_dir(q.dir()).unwrap().count();
        assert_eq!(files, MAX_PENDING);
        q.reject(&ids[0]).unwrap();
        q.submit(new_req("now it fits")).unwrap();
    }

    #[test]
    fn ended_records_are_bounded_and_the_dir_is_cleared_at_start() {
        let dir = tempfile::tempdir().unwrap();
        let (q, _) = queue(dir.path(), REQUEST_TTL);
        for i in 0..MAX_ENDED + 5 {
            let r = q.submit(new_req(&i.to_string())).unwrap();
            q.reject(&r.id).unwrap();
        }
        assert_eq!(q.list().len(), MAX_ENDED);
        q.submit(new_req("left over")).unwrap();
        let (q2, _) = queue(dir.path(), REQUEST_TTL);
        assert!(!q2.dir().exists(), "a new queue starts empty");
        assert!(q2.list().is_empty());
    }

    #[test]
    fn serialises_like_api_ts() {
        let r = CloneRequest {
            id: "ab".into(),
            name: "Alice".into(),
            language: "fr".into(),
            model: ModelId::Omnivoice,
            transcript: None,
            source_path: "/a.wav".into(),
            duration_secs: 4.5,
            created_at: 1,
            expires_at: 2,
            state: CloneState::Pending,
            voice_id: None,
            error: None,
        };
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            serde_json::json!({"id":"ab","name":"Alice","language":"fr","model":"omnivoice",
                "transcript":null,"sourcePath":"/a.wav","durationSecs":4.5,"createdAt":1,
                "expiresAt":2,"state":"pending","voiceId":null,"error":null})
        );
    }
}
