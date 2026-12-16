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

//! A workflow host with no hardware, model or network: for the tests and
//! the stage demo (`examples/stage_demo.rs`). It records what it was asked
//! and answers with plausible facts; a take lasts until it is stopped, with
//! synthetic level frames.

use async_trait::async_trait;
use cs_engine::zonos::audio::Mono;
use cs_engine::{ModelId, ModelInfo, VoiceMeta};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

use super::{VoiceOrder, WorkflowHost};
use crate::reference::*;
use crate::stage::Consent;
use crate::studio::{ApiError, ApiResult};

/// The playback sounding now: its id and how its end is told.
type Playback = (u64, tokio::sync::oneshot::Sender<PlayEnd>);

pub struct FakeHost {
    pub discord_personal: bool,
    pub portal: Mutex<std::collections::VecDeque<serde_json::Value>>,
    pub language: String,
    /// The resume point kept last (`keep_resume_point`): `None` once
    /// forgotten.
    pub resume: Mutex<Option<super::resume_work::ResumePoint>>,
    pub models: Mutex<Vec<ModelInfo>>,
    /// The assistant voice's model (`current_voice_model`); `None`: the
    /// default model.
    pub current_model: Mutex<Option<ModelId>>,
    /// Override for [`WorkflowHost::can_coexist_tts`] when `a != b`.
    /// `None` (the default for fake tests) allows coexistence.
    pub coexist_tts: Mutex<Option<bool>>,
    pub cleaner: bool,
    /// Seconds of speech a take has once stopped.
    pub take_secs: Mutex<f64>,
    pub transcript: String,
    pub calls: Mutex<Vec<String>>,
    pub created: Mutex<Vec<VoiceOrder>>,
    pub said: Mutex<Vec<String>>,
    /// The turn slot is taken: `say` says nothing and returns false.
    pub busy: std::sync::atomic::AtomicBool,
    /// How long `say` takes to find the slot busy, in milliseconds: the
    /// time a real host spends before its refusal.
    pub busy_after_ms: std::sync::atomic::AtomicU64,
    /// An install requested from a step is still waiting or running
    /// (`install_pending`): the step waits while it is set.
    pub install_running: std::sync::atomic::AtomicBool,
    /// The file browser's world: its places are this folder's `Home`,
    /// `Downloads`, `Music` (when they exist), and it starts in `start`.
    pub browse_root: Mutex<Option<std::path::PathBuf>>,
    pub start: Mutex<Option<std::path::PathBuf>>,
    pub remembered: Mutex<Option<std::path::PathBuf>>,
    /// The audio file chosen last (`remember_file`).
    pub last_file: Mutex<Option<std::path::PathBuf>>,
    /// The microphones a take may choose from (`None`: no choice).
    pub devices: Mutex<Option<std::sync::Arc<dyn crate::audio_devices::AudioDevicesHost>>>,
    /// The audio of the next takes (16 kHz), in order; a take without one
    /// is silence.
    pub take_audio: Mutex<std::collections::VecDeque<Vec<f32>>>,
    last_audio: Mutex<Option<Vec<f32>>>,
    reference: Mutex<Option<ReferenceFacts>>,
    /// When true, recorded and imported references report measured noise
    /// (`noisy: true`, low SNR) so automatic noise removal proposals can be tested.
    pub noisy: Mutex<bool>,
    /// The voices of a video (`None`: not available).
    pub isolation: Mutex<Option<std::sync::Arc<dyn crate::isolation::IsolationHost>>>,
    /// The audio editor (`None`: not available).
    pub edits: Mutex<Option<std::sync::Arc<dyn crate::editing::EditHost>>>,
    /// What the clipboard holds for a Paste button's host read.
    pub clipboard: Mutex<Option<String>>,
    /// What `recent_download` answers (the page view's last saved file).
    pub recent: Mutex<Option<std::path::PathBuf>>,
    /// What `recent_downloads` answers (newest first), and the facts
    /// `note_quality` gives each.
    pub recent_list: Mutex<Vec<std::path::PathBuf>>,
    pub qualities: Mutex<Vec<(std::path::PathBuf, cs_engine::note_quality::NoteQuality)>>,
    /// The voice notes of the page shown (`collect_page_audio` gives them).
    pub page_notes: Mutex<Vec<std::path::PathBuf>>,
    /// How a search that finds none of them ends (default: no audio item
    /// shown, more screens to look at).
    pub notes_outcome: Mutex<Option<super::NotesOutcome>>,
    /// Files `probe_file` cannot read.
    pub unreadable: Mutex<Vec<std::path::PathBuf>>,
    /// The discussions the page lists (`page_rows`, `open_discussion`:
    /// matched within one letter per word); `None`: no page.
    pub chats: Mutex<Option<Vec<String>>>,
    /// The discussions a site lists once [`WorkflowHost::open_site`] opens
    /// it (no page before: `chats` stays `None` until then).
    pub site_chats: Mutex<Option<Vec<String>>>,
    /// The discussions opened (`open_discussion`), in order.
    pub opened: Mutex<Vec<String>>,
    /// The names `open_discussion` was asked, exactly as given.
    pub asked: Mutex<Vec<String>>,
    /// What the next opens answer instead (a dialog over the page, a click
    /// that did not happen), taken one per open.
    pub open_fails: Mutex<Vec<super::Discussion>>,
    /// The page was brought in front (`show_page`).
    pub page_shown_to_user: Mutex<u32>,
    /// What `page_readiness` answers, one per call, the last one kept
    /// (empty: ready).
    pub readiness: Mutex<Vec<super::PageReadiness>>,
    /// Every `page_use` (what the step shown does with the page).
    pub page_uses: Mutex<Vec<super::PageUse>>,
    /// Every `clone_task_changed`: (old task, new task).
    pub task_changes: Mutex<Vec<(u64, Option<u64>)>>,
    /// Every `workflow_done`, with its whole result (`private` included).
    pub done: Mutex<Vec<(String, serde_json::Value)>>,
    /// Every `record_change`, in order (acts as the history returned them).
    pub changes: Mutex<Vec<crate::StateChange>>,
    /// The session's acts, as the app keeps them.
    pub history: crate::action_history::ActionHistory,
    /// The session's pseudonyms (the history's handles are its own).
    pub names: std::sync::Arc<crate::pseudonyms::Pseudonyms>,
    /// A clip the user asked for is playing (`clip_playing`).
    pub clip: std::sync::atomic::AtomicBool,
    /// What the download memory says of the next video asked.
    pub video_recall: Mutex<Option<cs_engine::downloads::VideoRecall>>,
    /// How long a played clip lasts before it ends by itself.
    pub play_secs: Mutex<f64>,
    /// The playback sounding now (its id and its end), as cs-audio has
    /// one: a new one cuts it.
    playback: std::sync::Arc<Mutex<Option<Playback>>>,
    next_play: std::sync::atomic::AtomicU64,
    /// The web page shown now (`shown_site`).
    pub shown_site: Mutex<Option<String>>,
    /// What `open_chat` answers: the discussion open on the page shown.
    pub open_chat: Mutex<Option<String>>,
    /// The text waiting in the composer of the page shown.
    pub composer_draft: Mutex<Option<String>>,
    /// The names of the user's voices `voices` lists.
    pub voice_names: Mutex<Vec<String>>,
    /// More voices `voices` lists after those, whole (a kept recording,
    /// another model, another language).
    pub more_voices: Mutex<Vec<VoiceMeta>>,
    /// Models whose `create_voice` fails (a voice per model: the others
    /// are still made).
    pub fail_models: Mutex<Vec<ModelId>>,
    /// The voice the assistant speaks with (`assistant_voice`).
    pub assistant: Mutex<Option<String>>,
    /// The playback's paused state, as the app's host follows it.
    paused: std::sync::Arc<Mutex<Option<tokio::sync::watch::Sender<bool>>>>,
    /// Where the playback sounding now was moved to (`seek_playing`), and
    /// its length: its end comes after what is left from there.
    moved: std::sync::Arc<Mutex<Option<Moved>>>,
}

/// Where the playback sounding now was moved to, and its length.
type Moved = (tokio::sync::watch::Sender<f64>, f64);

/// Audio devices with no hardware: fixed names, switches recorded.
pub struct FakeDevices {
    pub inputs: Vec<(String, String, bool)>,
    pub chosen: Mutex<Option<String>>,
    pub switches: Mutex<Vec<String>>,
}

impl FakeDevices {
    pub fn new(inputs: &[&str]) -> Self {
        Self {
            inputs: inputs
                .iter()
                .enumerate()
                .map(|(i, n)| (format!("mic{i}"), n.to_string(), i == 0))
                .collect(),
            chosen: Mutex::new(None),
            switches: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl crate::audio_devices::AudioDevicesHost for FakeDevices {
    async fn list(&self) -> ApiResult<crate::audio_devices::AudioDeviceList> {
        let chosen = self
            .chosen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        Ok(crate::audio_devices::build(
            &self.inputs,
            &[("out".into(), "Speakers".into(), true)],
            chosen.as_deref(),
            None,
        ))
    }

    async fn switch(
        &self,
        kind: crate::audio_devices::DeviceKind,
        to: crate::audio_devices::Target,
        why: crate::audio_devices::SwitchFor,
    ) -> ApiResult<crate::audio_devices::Switched> {
        let crate::audio_devices::Target::Device(id) = to else {
            return Err(ApiError::invalid("fake: devices only")); // lang: sample
        };
        self.switches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(format!("{} {id} {why:?}", kind.as_str()));
        *self.chosen.lock().unwrap_or_else(|e| e.into_inner()) = Some(id.clone());
        Ok(crate::audio_devices::Switched {
            kind,
            device: id,
            follows_default: false,
            previous: None,
            unchanged: false,
            say: String::new(),
        })
    }

    async fn test_output(&self) -> ApiResult<()> {
        Ok(())
    }
}

impl Default for FakeHost {
    fn default() -> Self {
        let names = std::sync::Arc::new(crate::pseudonyms::Pseudonyms::default());
        Self {
            discord_personal: false,
            portal: Mutex::default(),
            language: "fr".into(),
            resume: Mutex::new(None),
            models: Mutex::new(vec![
                ModelInfo::new(ModelId::Omnivoice, true),
                ModelInfo::new(ModelId::Zonos3Mini, true),
            ]),
            current_model: Mutex::new(None),
            coexist_tts: Mutex::new(None),
            cleaner: true,
            take_secs: Mutex::new(9.2),
            transcript: "Bonjour, je teste ma voix pour Clone Studio.".into(), // lang: sample
            calls: Mutex::new(Vec::new()),
            created: Mutex::new(Vec::new()),
            said: Mutex::new(Vec::new()),
            busy: std::sync::atomic::AtomicBool::new(false),
            busy_after_ms: std::sync::atomic::AtomicU64::new(0),
            install_running: std::sync::atomic::AtomicBool::new(false),
            browse_root: Mutex::new(None),
            start: Mutex::new(None),
            remembered: Mutex::new(None),
            last_file: Mutex::new(None),
            devices: Mutex::new(None),
            take_audio: Mutex::new(Default::default()),
            last_audio: Mutex::new(None),
            reference: Mutex::new(None),
            noisy: Mutex::new(false),
            isolation: Mutex::new(None),
            clipboard: Mutex::new(None),
            edits: Mutex::new(None),
            recent: Mutex::new(None),
            recent_list: Mutex::new(Vec::new()),
            qualities: Mutex::new(Vec::new()),
            page_notes: Mutex::new(Vec::new()),
            notes_outcome: Mutex::new(None),
            unreadable: Mutex::new(Vec::new()),
            chats: Mutex::new(None),
            site_chats: Mutex::new(None),
            opened: Mutex::new(Vec::new()),
            asked: Mutex::new(Vec::new()),
            open_fails: Mutex::new(Vec::new()),
            page_shown_to_user: Mutex::new(0),
            readiness: Mutex::new(Vec::new()),
            page_uses: Mutex::new(Vec::new()),
            task_changes: Mutex::new(Vec::new()),
            done: Mutex::new(Vec::new()),
            changes: Mutex::new(Vec::new()),
            history: crate::action_history::ActionHistory::with_names(names.clone()),
            names,
            clip: std::sync::atomic::AtomicBool::new(false),
            video_recall: Mutex::new(None),
            play_secs: Mutex::new(6.0),
            playback: Default::default(),
            next_play: std::sync::atomic::AtomicU64::new(0),
            paused: Default::default(),
            moved: Default::default(),
            shown_site: Mutex::new(None),
            open_chat: Mutex::new(None),
            composer_draft: Mutex::new(None),
            voice_names: Mutex::new(Vec::new()),
            more_voices: Mutex::new(Vec::new()),
            fail_models: Mutex::new(Vec::new()),
            assistant: Mutex::new(None),
        }
    }
}

impl FakeHost {
    /// The playback sounding now ends as `how` (a test's clock).
    pub fn end_playback(&self, how: PlayEnd) {
        if let Some((_, tx)) = self
            .playback
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = tx.send(how);
        }
    }

    /// Pauses or resumes the playback sounding now; false when nothing
    /// plays or it already is so.
    fn set_paused(&self, on: bool) -> bool {
        if self.playing_id().is_none() {
            return false;
        }
        let g = self.paused.lock().unwrap_or_else(|e| e.into_inner());
        let Some(tx) = g.as_ref() else { return false };
        if *tx.borrow() == on {
            return false;
        }
        self.log(if on {
            "pause_playing"
        } else {
            "resume_playing"
        });
        tx.send_replace(on);
        true
    }

    /// The playback sounding now is paused.
    pub fn is_paused(&self) -> bool {
        self.playing_id().is_some()
            && self
                .paused
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .is_some_and(|t| *t.borrow())
    }

    /// The id of the playback sounding now.
    pub fn playing_id(&self) -> Option<u64> {
        self.playback
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|p| p.0)
    }
}

fn facts(kind: ReferenceKind, secs: f64) -> ReferenceFacts {
    ReferenceFacts {
        kind,
        duration_secs: secs.min(if kind == ReferenceKind::Recording {
            10.0
        } else {
            20.0
        }),
        trimmed_secs: if kind == ReferenceKind::Recording {
            0.4
        } else {
            0.0
        },
        cut_secs: if kind == ReferenceKind::Recording {
            (secs - 10.0).max(0.0)
        } else {
            0.0
        },
        capped: false,
        too_short: secs < MIN_SPEECH_SECS,
        version: None,
        noisy: false,
        snr_db: None,
        ended: None,
    }
}

impl FakeHost {
    /// A host whose default language is `language`.
    pub fn speaking(language: &str) -> Self {
        Self {
            language: language.into(),
            ..Self::default()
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

    pub fn has_reference(&self) -> bool {
        self.reference
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    fn set(&self, mut f: ReferenceFacts) -> ReferenceFacts {
        if *self.noisy.lock().unwrap_or_else(|e| e.into_inner()) && f.version.is_none() {
            f.noisy = true;
            f.snr_db = Some(10.0);
        }
        *self.reference.lock().unwrap_or_else(|e| e.into_inner()) = Some(f.clone());
        f
    }
}

#[async_trait]
impl ReferenceHost for FakeHost {
    async fn default_language(&self) -> String {
        self.language.clone()
    }

    async fn cleaning(&self) -> CleaningOffer {
        CleaningOffer {
            available: self.cleaner,
            enabled: true,
        }
    }

    async fn record_take(
        &self,
        max_secs: f32,
        stop: CancellationToken,
        frames: FrameSink,
    ) -> ApiResult<ReferenceFacts> {
        self.log("record");
        let mut i = 0u32;
        let limit = tokio::time::sleep(Duration::from_secs_f32(max_secs));
        tokio::pin!(limit);
        loop {
            tokio::select! {
                _ = stop.cancelled() => break,
                _ = &mut limit => break,
                _ = tokio::time::sleep(Duration::from_millis(33)) => {
                    i += 1;
                    let level = (128.0 + 100.0 * (f64::from(i) / 5.0).sin()) as u8;
                    let mut bands = [0u8; 24];
                    for (b, v) in bands.iter_mut().enumerate() {
                        *v = level.saturating_sub((b * 6) as u8);
                    }
                    frames(bands, level);
                }
            }
        }
        let secs = *self.take_secs.lock().unwrap_or_else(|e| e.into_inner());
        let audio = self
            .take_audio
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front();
        *self.last_audio.lock().unwrap_or_else(|e| e.into_inner()) = audio;
        Ok(self.set(facts(ReferenceKind::Recording, secs)))
    }

    async fn record_message(
        &self,
        _max_secs: f32,
        stop: CancellationToken,
        _frames: FrameSink,
    ) -> ApiResult<ReferenceFacts> {
        // The user spoke and went quiet: a short take, never the reference.
        self.log("record_message");
        tokio::select! {
            _ = stop.cancelled() => {}
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
        }
        let secs = *self.take_secs.lock().unwrap_or_else(|e| e.into_inner());
        Ok(facts(ReferenceKind::Recording, secs))
    }

    async fn import_video(&self, url: &str, start: f64, end: f64) -> ApiResult<ReferenceFacts> {
        self.log(format!("import_video {url} {start} {end}"));
        if let Err(e) = cs_engine::media::parse_media_link(url) {
            let m = e
                .media_problem()
                .unwrap_or(cs_engine::MediaProblem::NotALink);
            return Err(ApiError::invalid(e.to_string()).with_media(m));
        }
        Ok(self.set(facts(ReferenceKind::Video, end - start)))
    }

    async fn import_video_again(
        &self,
        url: &str,
        start: f64,
        end: f64,
    ) -> ApiResult<ReferenceFacts> {
        self.log(format!("import_video_again {url} {start} {end}"));
        Ok(self.set(facts(ReferenceKind::Video, end - start)))
    }

    async fn recall_video(
        &self,
        url: &str,
        start: f64,
        end: f64,
    ) -> Option<cs_engine::downloads::VideoRecall> {
        self.log(format!("recall_video {url} {start} {end}"));
        self.video_recall
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    async fn probe_file(&self, path: &Path) -> ApiResult<ProbedFile> {
        self.log(format!("probe {}", path.display()));
        if self
            .unreadable
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|p| p == path)
        {
            return Err(ApiError::invalid("the file is empty")); // lang: sample
        }
        Ok(ProbedFile {
            file_name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            duration_secs: 42.0,
            codec: "AAC".into(),
            sample_rate: 44_100,
            channels: 1,
            is_video: false,
        })
    }

    async fn import_file(&self, path: &Path, start: f64, end: f64) -> ApiResult<ReferenceFacts> {
        self.log(format!("import_file {} {start} {end}", path.display()));
        Ok(self.set(facts(ReferenceKind::File, end - start)))
    }

    async fn play(&self, clip: HostClip) -> ApiResult<()> {
        self.play_tracked(clip).await.map(|_| ())
    }

    async fn play_tracked(&self, clip: HostClip) -> ApiResult<Played> {
        self.play_tracked_at(clip, 0.0).await
    }

    async fn play_tracked_at(&self, clip: HostClip, start: f64) -> ApiResult<Played> {
        if start > 0.0 {
            self.log(format!("play {clip:?} at {start}"));
        } else {
            self.log(format!("play {clip:?}"));
        }
        let id = self
            .next_play
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        let (tx, rx) = tokio::sync::oneshot::channel();
        let before = self
            .playback
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace((id, tx));
        if let Some((_, cut)) = before {
            let _ = cut.send(PlayEnd::Cut);
        }
        let secs = *self.play_secs.lock().unwrap_or_else(|e| e.into_inner());
        let playback = self.playback.clone();
        let (ptx, prx) = tokio::sync::watch::channel(false);
        *self.paused.lock().unwrap_or_else(|e| e.into_inner()) = Some(ptx);
        let mut paused = prx.clone();
        let (mtx, mut moved) = tokio::sync::watch::channel(start);
        *self.moved.lock().unwrap_or_else(|e| e.into_inner()) = Some((mtx, secs));
        let left_from = move |at: f64| Duration::from_secs_f64((secs - at).clamp(0.0, 86_400.0));
        tokio::spawn(async move {
            // Paused time does not count: the clip ends as late as it paused.
            let mut left = left_from(start);
            loop {
                if moved.has_changed().unwrap_or(false) {
                    left = left_from(*moved.borrow_and_update());
                }
                if *paused.borrow_and_update() {
                    if paused.changed().await.is_err() {
                        return;
                    }
                    continue;
                }
                let t = tokio::time::Instant::now();
                tokio::select! {
                    _ = tokio::time::sleep(left) => break,
                    r = paused.changed() => {
                        if r.is_err() {
                            return;
                        }
                        left = left.saturating_sub(t.elapsed());
                    }
                    r = moved.changed() => {
                        if r.is_err() {
                            return;
                        }
                        left = left_from(*moved.borrow_and_update());
                    }
                }
            }
            let mut g = playback.lock().unwrap_or_else(|e| e.into_inner());
            if g.as_ref().is_some_and(|p| p.0 == id)
                && let Some((_, tx)) = g.take()
            {
                let _ = tx.send(PlayEnd::Finished);
            }
        });
        Ok(Played {
            id,
            secs: Some(secs),
            ended: Some(rx),
            paused: Some(prx),
        })
    }

    async fn stop_playing(&self) {
        self.log("stop_playing");
        self.end_playback(PlayEnd::Stopped);
    }

    async fn pause_playing(&self) -> bool {
        self.set_paused(true)
    }

    async fn seek_playing(&self, secs: f64) -> Option<f64> {
        self.playing_id()?;
        let g = self.moved.lock().unwrap_or_else(|e| e.into_inner());
        let (tx, len) = g.as_ref()?;
        let at = secs.clamp(0.0, *len);
        self.log(format!("seek {at}"));
        tx.send_replace(at);
        Some(at)
    }

    async fn resume_playing(&self) -> bool {
        self.set_paused(false)
    }

    async fn clean(&self) -> ApiResult<CleanedFacts> {
        self.log("clean");
        let mut r = self
            .reference
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| ApiError::not_found("no reference"))?;
        r.version = Some("cleaned".into());
        Ok(CleanedFacts {
            cleaners: vec!["DeepFilterNet 3".into()],
            secs: 1.4,
            reference: self.set(r),
        })
    }

    async fn choose_version(&self, cleaned: bool) -> ApiResult<ReferenceFacts> {
        self.log(format!(
            "choose {}",
            if cleaned { "cleaned" } else { "original" }
        ));
        let mut r = self
            .reference
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| ApiError::not_found("no reference"))?;
        r.version = Some(if cleaned { "cleaned" } else { "original" }.into());
        Ok(self.set(r))
    }

    async fn transcribe(&self, language: &str) -> ApiResult<String> {
        self.log(format!("transcribe {language}"));
        Ok(self.transcript.clone())
    }

    async fn reference(&self) -> Option<ReferenceFacts> {
        self.reference
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    async fn reference_audio(&self) -> ApiResult<Mono> {
        let audio = self
            .last_audio
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        Ok(Mono {
            samples: audio.unwrap_or_else(|| vec![0.0; 16_000 * 4]),
            rate: 16_000,
        })
    }
}

#[async_trait]
impl WorkflowHost for FakeHost {
    fn keep_resume_point(&self, point: Option<super::resume_work::ResumePoint>) {
        *self.resume.lock().unwrap_or_else(|e| e.into_inner()) = point;
    }

    fn background_done(
        &self,
        workflow: &'static str,
        out: Result<serde_json::Map<String, serde_json::Value>, String>,
    ) {
        self.log(format!(
            "background done: {workflow} {}",
            match &out {
                Ok(args) => serde_json::Value::Object(args.clone()).to_string(),
                Err(line) => format!("failed: {line}"),
            }
        ));
    }

    async fn clipboard_text(&self) -> Option<String> {
        self.log("clipboard");
        self.clipboard
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    fn isolation(&self) -> Option<std::sync::Arc<dyn crate::isolation::IsolationHost>> {
        self.isolation
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn editing(&self) -> Option<std::sync::Arc<dyn crate::editing::EditHost>> {
        self.edits.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    async fn page_audio_count(&self) -> usize {
        self.page_notes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    async fn discord_owner(&self) -> Option<super::settings::discord::Owner> {
        self.discord_personal
            .then(|| super::settings::discord::Owner {
                app: "9".repeat(18),
                id: "1".repeat(18),
                username: "Alice".into(),
            })
    }
    async fn prepare_discord(&self, _: &super::settings::discord::Owner) -> bool {
        self.discord_personal
    }
    async fn discord_rooms(
        &self,
        _: &super::settings::discord::Owner,
    ) -> Vec<super::settings::discord::Room> {
        vec![super::settings::discord::Room {
            id: "2".repeat(18),
            label: "A / #abc".into(),
        }]
    }
    async fn open_discord_portal(&self) -> Option<u64> {
        (!self
            .portal
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty())
        .then_some(1)
    }

    async fn discord_portal_step(&self, _: &super::settings::discord::Portal) -> serde_json::Value {
        self.portal
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
            .unwrap_or_default()
    }

    /// Opens the site: the page then lists [`Self::chats`] (none set: an
    /// empty list) and is the site shown.
    async fn open_site(&self, host: &str) -> ApiResult<()> {
        self.log(format!("open_site {host}"));
        *self.shown_site.lock().unwrap_or_else(|e| e.into_inner()) = Some(host.to_string());
        let listed = self
            .site_chats
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let mut chats = self.chats.lock().unwrap_or_else(|e| e.into_inner());
        match listed {
            Some(l) => *chats = Some(l),
            None => {
                chats.get_or_insert_with(Vec::new);
            }
        }
        Ok(())
    }

    fn opens_sites(&self) -> bool {
        true
    }

    async fn page_shown(&self) -> bool {
        self.chats
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    async fn page_rows(&self, max: usize) -> Vec<String> {
        let g = self.chats.lock().unwrap_or_else(|e| e.into_inner());
        g.iter().flatten().take(max).cloned().collect()
    }

    async fn open_row(&self, title: &str) -> ApiResult<super::Discussion> {
        {
            let mut f = self.open_fails.lock().unwrap_or_else(|e| e.into_inner());
            if !f.is_empty() {
                return Ok(f.remove(0));
            }
        }
        let has = self
            .chats
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .flatten()
            .any(|c| c == title);
        if !has {
            return Ok(super::Discussion::NotFound);
        }
        self.log(format!("open row {title}"));
        self.opened
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(title.to_string());
        Ok(super::Discussion::Opened)
    }

    fn page_use(&self, running: super::PageUse) {
        self.page_uses
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(running);
    }

    fn clone_task_changed(&self, old: u64, new: Option<(u64, &str)>) {
        self.task_changes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((old, new.map(|n| n.0)));
    }

    async fn page_readiness(&self) -> super::PageReadiness {
        let mut r = self.readiness.lock().unwrap_or_else(|e| e.into_inner());
        self.log("readiness");
        match r.len() {
            0 => super::PageReadiness::Ready,
            1 => r[0].clone(),
            _ => r.remove(0),
        }
    }

    async fn show_page(&self) {
        *self
            .page_shown_to_user
            .lock()
            .unwrap_or_else(|e| e.into_inner()) += 1;
    }

    async fn open_discussion(&self, name: &str) -> ApiResult<super::Discussion> {
        self.asked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(name.to_string());
        {
            let mut f = self.open_fails.lock().unwrap_or_else(|e| e.into_inner());
            if !f.is_empty() {
                return Ok(f.remove(0));
            }
        }
        let chats = self
            .chats
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| ApiError::unavailable("No page here."))?; // lang: sample
        let fits: Vec<String> = chats
            .iter()
            .filter(|c| super::said_loosely(&[c.to_string()], name))
            .cloned()
            .collect();
        match fits.as_slice() {
            // As the real host: a near title asked about, never opened.
            [] => Ok(match crate::page_sense::near(name, &chats) {
                crate::page_sense::Near::One(t) => super::Discussion::Near(t),
                crate::page_sense::Near::Several(l) => super::Discussion::Several(l),
                crate::page_sense::Near::None => super::Discussion::NotFound,
            }),
            [one] => {
                self.log(format!("open {one}"));
                self.opened
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(one.clone());
                Ok(super::Discussion::Opened)
            }
            _ => Ok(super::Discussion::Several(fits)),
        }
    }

    async fn collect_page_audio(&self, search: super::NotesSearch) -> ApiResult<super::NotesFound> {
        self.log(if search.further_up {
            "collect further up"
        } else {
            "collect"
        });
        (search.progress)(super::NotesPhase::Looking);
        let l = self
            .page_notes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let paths: Vec<std::path::PathBuf> = l.into_iter().take(search.max).collect();
        let outcome = if paths.is_empty() {
            self.notes_outcome
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .unwrap_or(super::NotesOutcome::NoneSeen {
                    screens: 0,
                    at_top: false,
                })
        } else {
            super::NotesOutcome::Found
        };
        Ok(super::NotesFound { paths, outcome })
    }

    async fn recent_downloads(&self, n: usize) -> Vec<std::path::PathBuf> {
        let l = self
            .recent_list
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        l.into_iter().take(n).collect()
    }

    async fn note_quality(&self, path: &Path) -> ApiResult<cs_engine::note_quality::NoteQuality> {
        self.qualities
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, q)| *q)
            .ok_or_else(|| ApiError::unavailable("not measured"))
    }

    async fn recent_download(&self) -> Option<std::path::PathBuf> {
        self.recent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn workflow_done(&self, name: &'static str, result: &serde_json::Value) {
        self.done
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((name.to_string(), result.clone()));
    }

    fn record_change(&self, change: crate::StateChange) {
        let change = if change.event.is_action() {
            self.history.record(change)
        } else {
            change
        };
        self.changes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(change);
    }

    fn known_names(&self) -> Option<std::sync::Arc<crate::pseudonyms::Pseudonyms>> {
        Some(self.names.clone())
    }

    fn recorded_act(&self, seq: u64) -> Option<(crate::StateChange, Option<String>)> {
        let act = self.history.get(seq)?;
        let title = act
            .discussion
            .as_deref()
            .and_then(|d| self.history.discussion_title(d));
        Some((act, title))
    }

    fn audio_devices(&self) -> Option<std::sync::Arc<dyn crate::audio_devices::AudioDevicesHost>> {
        self.devices
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    async fn voices(&self) -> Vec<VoiceMeta> {
        let names = self
            .voice_names
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        names
            .into_iter()
            .enumerate()
            .map(|(i, name)| VoiceMeta {
                id: format!("v{i}"),
                name,
                language: "fr".into(),
                model: ModelId::Zonos3Mini,
                ref_text: String::new(),
                ref_text_source: cs_engine::RefTextSource::None,
                created_unix: 0,
                engine: String::new(),
                source: None,
                cleaning: None,
                conditions: None,
                tuning: None,
                reference_level: None,
                output_level: None,
                original: None,
                clone_secs: None,
                original_dropped: false,
            })
            .chain(
                self.more_voices
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone(),
            )
            .collect()
    }

    async fn use_voice_original(&self, id: &str) -> ApiResult<super::VoiceOriginal> {
        self.log(format!("use original {id}"));
        let voices = self.voices().await;
        let v = voices.iter().find(|v| v.id == id).ok_or_else(|| {
            ApiError::not_found(cs_lang::mt!(workflows::clone_voice::NO_ORIGINAL_HOST))
        })?;
        let kept = v.original.as_ref().ok_or_else(|| {
            ApiError::not_found(cs_lang::mt!(workflows::clone_voice::NO_ORIGINAL_HOST))
        })?;
        let kind = match &v.source {
            Some(cs_engine::ReferenceSource::Video(_)) => ReferenceKind::Video,
            Some(cs_engine::ReferenceSource::File(_)) => ReferenceKind::File,
            _ => ReferenceKind::Recording,
        };
        let reference = self.set(ReferenceFacts {
            kind,
            duration_secs: kept.secs,
            trimmed_secs: 0.0,
            cut_secs: 0.0,
            capped: false,
            too_short: false,
            version: None,
            noisy: false,
            snr_db: None,
            ended: None,
        });
        Ok(super::VoiceOriginal {
            reference,
            transcript: kept.text.clone(),
        })
    }

    async fn voice_models(&self) -> Vec<ModelInfo> {
        self.models
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// The install is confirmed and done at once: the model clones now.
    async fn install_pending(&self, _model: ModelId) -> bool {
        self.install_running
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    async fn request_clone_install(&self, model: ModelId) -> ApiResult<()> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("install {}", model.as_str()));
        for m in self.models.lock().unwrap().iter_mut() {
            if m.id == model {
                m.installed = true;
                m.clones = true;
                m.cloning = Some(cs_engine::CloneState::Ready);
            }
        }
        Ok(())
    }
    async fn cancel_install(&self) {
        self.calls.lock().unwrap().push("cancel install".into());
    }

    async fn open_token_settings(&self) -> ApiResult<()> {
        self.calls.lock().unwrap().push("token settings".into());
        Ok(())
    }
    async fn default_model(&self) -> Option<ModelId> {
        Some(ModelId::Omnivoice)
    }

    async fn assistant_voice(&self) -> Option<String> {
        self.assistant
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    async fn current_voice_model(&self) -> Option<ModelId> {
        let c = *self.current_model.lock().unwrap_or_else(|e| e.into_inner());
        match c {
            Some(m) => Some(m),
            None => self.default_model().await,
        }
    }

    fn can_coexist_tts(&self, a: ModelId, b: ModelId) -> bool {
        a == b
            || self
                .coexist_tts
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .unwrap_or(true)
    }

    async fn create_voice(&self, order: VoiceOrder, _consent: Consent) -> ApiResult<VoiceMeta> {
        match &order.replace {
            Some(r) => self.log(format!("create {} over {r}", order.name)),
            None => self.log(format!("create {}", order.name)),
        }
        let n = {
            let mut c = self.created.lock().unwrap_or_else(|e| e.into_inner());
            c.push(order.clone());
            c.len()
        };
        if self
            .fail_models
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&order.model)
        {
            return Err(ApiError::failed(format!(
                "{}: failed",
                order.model.as_str()
            )));
        }
        *self.reference.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(VoiceMeta {
            id: order.replace.clone().unwrap_or_else(|| format!("v{n}")),
            name: order.name,
            language: order.language,
            model: order.model,
            ref_text: String::new(),
            ref_text_source: cs_engine::RefTextSource::None,
            created_unix: 0,
            engine: String::new(),
            source: None,
            cleaning: None,
            conditions: None,
            tuning: None,
            reference_level: None,
            output_level: None,
            original: None,
            clone_secs: Some(2.5),
            original_dropped: false,
        })
    }

    async fn forget_original(&self, id: &str) -> ApiResult<VoiceMeta> {
        self.log(format!("forget original {id}"));
        let created = self
            .created
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let n: usize = id.trim_start_matches('v').parse().unwrap_or(0);
        let order = created.get(n.wrapping_sub(1)).cloned().ok_or_else(|| {
            ApiError::not_found(cs_lang::mt!(workflows::clone_voice::NO_ORIGINAL_HOST))
        })?;
        Ok(VoiceMeta {
            id: id.into(),
            name: order.name,
            language: order.language,
            model: order.model,
            ref_text: String::new(),
            ref_text_source: cs_engine::RefTextSource::None,
            created_unix: 0,
            engine: String::new(),
            source: None,
            cleaning: None,
            conditions: None,
            tuning: None,
            reference_level: None,
            output_level: None,
            original: None,
            clone_secs: Some(2.5),
            original_dropped: true,
        })
    }

    async fn discard_reference(&self) {
        self.log("discard");
        *self.reference.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    async fn say(&self, text: &str) -> bool {
        if self.busy.load(std::sync::atomic::Ordering::SeqCst) {
            let ms = self.busy_after_ms.load(std::sync::atomic::Ordering::SeqCst);
            if ms > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
            }
            return false;
        }
        self.said
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(text.into());
        true
    }

    async fn places(&self, lang: cs_lang::Lang) -> Vec<super::browser::Place> {
        let root = self
            .browse_root
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        match root {
            Some(r) => super::browser::default_places(&r.join("Home"), lang)
                .into_iter()
                .filter(|p| p.kind != "volume")
                .collect(),
            None => Vec::new(),
        }
    }

    async fn start_dir(&self) -> Option<std::path::PathBuf> {
        self.start.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    async fn remember_dir(&self, dir: &Path) {
        *self.remembered.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.to_path_buf());
    }

    async fn remember_file(&self, path: &Path) {
        *self.last_file.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.to_path_buf());
    }

    async fn last_file(&self) -> Option<std::path::PathBuf> {
        self.last_file
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    async fn speak_with(&self, voice_id: &str, text: &str) -> ApiResult<()> {
        self.log(format!("speak_with {voice_id} {text}"));
        Ok(())
    }

    fn clip_playing(&self) -> bool {
        self.clip.load(std::sync::atomic::Ordering::SeqCst)
    }

    async fn open_chat(&self) -> Option<String> {
        self.open_chat
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    async fn composer_draft(&self) -> Option<String> {
        self.composer_draft
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    async fn shown_site(&self) -> Option<String> {
        self.shown_site
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// A sample of no length (the workflow waits for it to play), with the
    /// card's spec and seed, as the engine would make it.
    async fn design_preview(
        &self,
        card: &str,
        language: &str,
    ) -> ApiResult<cs_engine::DesignedPreview> {
        self.log(format!("design {card} {language}"));
        let c = cs_engine::gallery_card(card)
            .ok_or_else(|| ApiError::invalid(format!("no card {card}")))?;
        let text = cs_engine::design_text(language).unwrap_or("");
        let mut p = cs_engine::DesignedPreview {
            id: String::new(),
            spec: c.spec,
            seed: c.seed,
            language: language.into(),
            text: text.into(),
            model_revision: "fake".into(),
            duration_secs: 0.01,
            sample_rate: 24_000,
            created_unix: 0,
        };
        p.id = p.expected_id();
        Ok(p)
    }

    async fn adopt_designed(
        &self,
        preview_id: &str,
        name: &str,
        replace: Option<&str>,
    ) -> ApiResult<VoiceMeta> {
        match replace {
            Some(r) => self.log(format!("adopt {preview_id} {name} over {r}")),
            None => self.log(format!("adopt {preview_id} {name}")),
        }
        Ok(VoiceMeta {
            id: "v1".into(),
            name: name.into(),
            language: self.language.clone(),
            model: ModelId::Omnivoice,
            ref_text: String::new(),
            ref_text_source: cs_engine::RefTextSource::Designed,
            created_unix: 0,
            engine: String::new(),
            source: None,
            cleaning: None,
            conditions: None,
            tuning: None,
            reference_level: None,
            output_level: None,
            original: None,
            clone_secs: None,
            original_dropped: false,
        })
    }
}

/// A [`crate::Studio`] with nothing in it: the tools of the demo and the
/// tests that need no engine.
pub struct NullStudio;

#[async_trait]
impl crate::Studio for NullStudio {
    async fn voices(&self) -> Vec<VoiceMeta> {
        Vec::new()
    }
    async fn models(&self) -> Vec<ModelInfo> {
        vec![
            ModelInfo::new(ModelId::Omnivoice, true),
            ModelInfo::new(ModelId::Zonos3Mini, true),
        ]
    }
    async fn stt_models(&self) -> Vec<cs_engine::SttModelInfo> {
        Vec::new()
    }
    async fn last_voice_id(&self) -> Option<String> {
        None
    }
    async fn generate(&self, _: &str, _: &str) -> ApiResult<crate::Generated> {
        Err(ApiError::unavailable("no engine here")) // lang: sample
    }
    async fn transcribe(
        &self,
        _: Vec<f32>,
        _: Option<String>,
    ) -> ApiResult<cs_engine::Transcription> {
        Err(ApiError::unavailable("no engine here")) // lang: sample
    }
}

/// Tools over [`NullStudio`] with a stage and workflows over `host`, as the
/// in-app assistant has them (no audio devices, a scratch clone queue).
pub fn stage_tools(
    stage: std::sync::Arc<crate::stage::Stage>,
    workflows: std::sync::Arc<super::Workflows>,
    queue_dir: &Path,
) -> crate::Tools {
    let notify: crate::Notify = std::sync::Arc::new(|_| {});
    let queue = std::sync::Arc::new(crate::CloneQueue::new(queue_dir, notify));
    crate::Tools::new(
        std::sync::Arc::new(NullStudio),
        None,
        crate::AgentCloneQueue::new(queue),
    )
    .with_stage(stage)
    .with_workflows(workflows)
}
