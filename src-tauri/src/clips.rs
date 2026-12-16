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

//! The three clip slots of api.ts and the bookkeeping of the current recording.

use cs_audio::{Clip, CutOptions, TrimOptions};
use serde::{Deserialize, Serialize};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::error::{Error, Result};

/// `ClipSlot` in api.ts: the recordings kept in memory. Generated audios
/// live on disk (`generated.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Slot {
    Reference,
    Dictation,
    /// A voice message in the user's own voice: kept whole, as recorded.
    Message,
}

/// What a playback plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    TestSound,
    /// The reference audio of a clone request from the local API.
    CloneRequest(String),
    Slot(Slot),
    /// A generated audio, by id.
    Generated(String),
    VoicePreview(std::path::PathBuf),
    /// The assistant speaking its answer.
    Assistant,
    /// One version of a cleaned reference (`play_reference_version`).
    ReferenceVersion(ReferenceVersion),
    /// A range of a file the user is choosing from (`play_audio_file_range`).
    FilePreview,
    /// A generated voice-message preview played before confirming send.
    VoiceMessage,
    /// A sample of a model's preset voice (`preview_preset_voice`).
    PresetPreview(String),
}

impl Source {
    /// A clip the user asked to hear (anything but the assistant's own
    /// speech): never the user speaking, and never cut by a prompt.
    pub fn is_clip(&self) -> bool {
        !matches!(self, Self::Assistant)
    }

    /// For the log: what plays, never a path or a text.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::TestSound => "test sound",
            Self::CloneRequest(_) => "clone request",
            Self::Slot(Slot::Reference) => "reference",
            Self::Slot(Slot::Dictation) => "dictation",
            Self::Slot(Slot::Message) => "voice message take",
            Self::Generated(_) => "generated audio",
            Self::VoicePreview(_) => "voice sample",
            Self::Assistant => "assistant speech",
            Self::ReferenceVersion(_) => "reference version",
            Self::FilePreview => "file excerpt",
            Self::VoiceMessage => "voice message preview",
            Self::PresetPreview(_) => "preset sample",
        }
    }
}

/// A clip's playback, for the clip guard (cs-agent `clip_guard`). A
/// paused clip's span ends at its pause; resumed, a new span of the same
/// id begins (nothing sounds while paused: no echo to guard against).
#[derive(Debug, Clone)]
struct ClipRec {
    id: u64,
    start: Instant,
    end: Option<Instant>,
    /// Its voice scored at the clone threshold against the owner's print
    /// (`None`: not scored, or no print).
    owner_like: Option<bool>,
    /// Its voice's embedding (`None`: not computed, or no speaker model):
    /// a transport command matching it is the clip talking.
    voice: Option<std::sync::Arc<Vec<f32>>>,
}

/// An utterance over a clip: which one, and how it sits against it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipOver {
    pub id: u64,
    pub overlap: cs_agent::clip_guard::Overlap,
}

/// How an utterance sits against what the app played: a clip the user
/// asked to hear, and any playback (the assistant's speech included).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Overlaps {
    pub clip: Option<ClipOver>,
    /// `None`: apart from every playback and its tail.
    pub playback: Option<cs_agent::clip_guard::Overlap>,
}

impl Overlaps {
    /// Within a playback or its echo tail, and not outlasting it: what
    /// only the app's own sound could have made, unless proven otherwise.
    pub fn over_playback(&self) -> bool {
        self.playback == Some(cs_agent::clip_guard::Overlap::Within)
    }
}

/// `ReferenceVersion` in api.ts: the two versions of a cleaned reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReferenceVersion {
    Original,
    Cleaned,
}

/// Both versions of the reference after `clean_reference`, until the user
/// clones (the unchosen one is then dropped) or the reference is replaced.
#[derive(Debug, Clone)]
struct Versions {
    original: Clip,
    cleaned: Clip,
    record: cs_engine::CleaningRecord,
    chosen: ReferenceVersion,
}

/// `CleanedReference` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanedReference {
    /// The reference now in the slot: the cleaned version.
    #[serde(flatten)]
    pub clip: ClipInfo,
    pub cleaning: cs_engine::CleaningRecord,
}

/// `ClipInfo` in api.ts.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipInfo {
    /// Duration of the clip as kept (after trimming).
    pub duration_secs: f32,
    /// Silence removed from both ends; always 0 for `dictation`.
    pub trimmed_secs: f32,
    /// Speech cut after the kept part to respect [`MAX_REFERENCE_SECS`];
    /// always 0 for `dictation`.
    pub cut_secs: f32,
    /// True when measured background noise (`cs_engine::note_quality`) warrants
    /// proposing denoising before cloning.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub noisy: bool,
    /// Estimated speech-to-noise ratio (dB) when measured on a reference clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snr_db: Option<f32>,
}

/// Measures background noise on a reference clip with the engine's existing
/// `note_quality::measure` helper; silent clips with no speech return `(false, None)`.
fn measure_noise(clip: &Clip) -> (bool, Option<f32>) {
    let q = cs_engine::note_quality::measure(&clip.samples, clip.sample_rate);
    if q.speech_secs < 1.0 {
        return (false, None);
    }
    (q.is_noisy(), Some(q.snr_db))
}

/// `ImportedReference` in api.ts: the clip an import stored, and the source
/// to give `create_voice` or `reclone_voice` so that the voice remembers it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedReference {
    #[serde(flatten)]
    pub clip: ClipInfo,
    pub source: cs_engine::ReferenceSource,
}

/// What a finished take becomes before it is stored: the `reference` take
/// loses its leading and trailing silence, then is cut at a pause if it is
/// still longer than [`MAX_REFERENCE_SECS`]; the `dictation` take is kept as
/// is. Playback, `transcribe_reference` and `create_voice` all use the
/// stored clip. DSP: call it off the async core threads.
pub fn finalize(slot: Slot, clip: Clip) -> (Clip, ClipInfo) {
    finalize_with(slot, clip, trim_reference)
}

/// A range the user picked by hand in a video is kept whole: no silence
/// trimming (a quiet passage was read as silence) and no cut at a pause (a
/// 10.5 s range came back as 6 s). The user chose both ends knowingly; a
/// longer reference only makes OmniVoice slower, and the video step limits
/// the range to [`MAX_IMPORTED_SECS`].
pub fn finalize_imported(clip: Clip) -> (Clip, ClipInfo) {
    let (noisy, snr_db) = measure_noise(&clip);
    let info = ClipInfo {
        duration_secs: clip.duration_secs(),
        trimmed_secs: 0.0,
        cut_secs: 0.0,
        noisy,
        snr_db,
    };
    (clip, info)
}

fn finalize_with(
    slot: Slot,
    clip: Clip,
    trim: impl FnOnce(Clip) -> (Clip, f32),
) -> (Clip, ClipInfo) {
    let (clip, trimmed_secs, cut_secs, noisy, snr_db) = match slot {
        Slot::Reference => {
            let (clip, trimmed) = trim(clip);
            let (clip, cut) = cut_reference(clip);
            let (noisy, snr_db) = measure_noise(&clip);
            (clip, trimmed, cut, noisy, snr_db)
        }
        Slot::Dictation | Slot::Message => (clip, 0.0, 0.0, false, None),
    };
    let info = ClipInfo {
        duration_secs: clip.duration_secs(),
        trimmed_secs,
        cut_secs,
        noisy,
        snr_db,
    };
    (clip, info)
}

/// Removes the silence at both ends of a reference take and returns the
/// trimmed clip with the seconds removed. About 15 ms for a 30 s take.
fn trim_reference(clip: Clip) -> (Clip, f32) {
    let t = clip.trim_silence(&TrimOptions::default());
    // api.ts has no field for it: when no speech is found the take comes
    // back whole, which the UI sees as trimmedSecs == 0.
    log::debug!(
        "reference trimmed: {:.2} s at the start, {:.2} s at the end, speech found: {}",
        t.removed_start_secs,
        t.removed_end_secs,
        t.speech_found
    );
    (t.clip, t.removed_start_secs + t.removed_end_secs)
}

/// Cuts a trimmed reference take that is longer than [`MAX_REFERENCE_SECS`]
/// at its best pause (never under [`CutOptions::DEFAULT_MIN_SECS`]) and
/// returns it with the seconds of speech removed.
fn cut_reference(clip: Clip) -> (Clip, f32) {
    let opts = CutOptions {
        max_secs: MAX_REFERENCE_SECS,
        ..CutOptions::default()
    };
    let before = clip.duration_secs();
    let c = clip.cut_at_pause(&opts);
    if c.cut_secs > 0.0 {
        log::info!(
            "reference cut from {before:.2} s to {:.2} s ({:.2} s dropped), {}",
            c.clip.duration_secs(),
            c.cut_secs,
            if c.pause_found {
                "at a pause"
            } else {
                "no pause found, hard cut"
            }
        );
    }
    (c.clip, c.cut_secs)
}

/// Upstream recommends 3 to 10 s of reference. OmniVoice reprocesses the
/// reference at every generation (about 0.32 s of generation time per second
/// of reference), and with an explicit transcript it does not shorten a long
/// reference itself. [`finalize`] already cuts the take to 10 s at a pause;
/// [`prepare_reference`] is the guard before transcribing and cloning.
pub const MIN_REFERENCE_SECS: f32 = 3.0;
pub const MAX_REFERENCE_SECS: f32 = 10.0;
/// The longest range the video step accepts (`MAX_SECS` in `VideoStep.tsx`).
pub const MAX_IMPORTED_SECS: f32 = 20.0;

/// The guard before transcribing and cloning: refuses a take under 3 s and
/// truncates one over 20 s. A recorded take is never over 10 s after
/// [`finalize`] and a video range never over 20 s, so the truncation only
/// guards clips stored by other paths.
pub fn prepare_reference(mut clip: Clip) -> Result<Clip> {
    let secs = clip.duration_secs();
    if secs < MIN_REFERENCE_SECS {
        return Err(Error::ReferenceTooShort(secs, MIN_REFERENCE_SECS));
    }
    let max = (MAX_IMPORTED_SECS * clip.sample_rate as f32) as usize;
    clip.samples.truncate(max);
    Ok(clip)
}

/// How long `stop_recording` waits for a clip that the auto stop is
/// delivering. The callback is already queued when we wait; this is a guard.
pub const AUTO_STOP_WAIT: Duration = Duration::from_secs(5);

struct Recording {
    id: u64,
    slot: Slot,
    /// Set when the clip arrived through cs-audio's `on_auto_stop`.
    ended: Option<ClipInfo>,
}

#[derive(Default)]
struct Inner {
    /// The reference everything uses: playback, transcription, cloning. When
    /// `versions` is set, a copy of the chosen version.
    reference: Option<Clip>,
    /// Bumped whenever `reference` is replaced or emptied, so that a
    /// cleaning that ran on an older reference cannot store its result.
    reference_generation: u64,
    versions: Option<Versions>,
    dictation: Option<Clip>,
    message: Option<Clip>,
    next_id: u64,
    recording: Option<Recording>,
    next_play_id: u64,
    /// The length of the last playbacks begun, by id.
    playback_secs: std::collections::VecDeque<(u64, f64)>,
    /// The playback in progress and what it plays.
    playing: Option<(u64, Source)>,
    // Playback intervals on the same monotonic clock as microphone timestamps.
    // Include interrupted/replaced streams, even after their callback has returned.
    playback_times: std::collections::VecDeque<(Instant, Option<Instant>)>,
    /// The last clips the user asked to hear (not the assistant's speech).
    clips: std::collections::VecDeque<ClipRec>,
    /// The clip in progress is paused by the user (its id).
    paused: Option<u64>,
}

impl Inner {
    fn slot(&mut self, slot: Slot) -> &mut Option<Clip> {
        match slot {
            Slot::Reference => &mut self.reference,
            Slot::Dictation => &mut self.dictation,
            Slot::Message => &mut self.message,
        }
    }

    /// Replaces a slot; a new reference forgets the cleaned versions.
    fn put(&mut self, slot: Slot, clip: Option<Clip>) {
        if slot == Slot::Reference {
            self.reference_generation += 1;
            self.versions = None;
        }
        *self.slot(slot) = clip;
    }
}

/// Clips, the current recording and the current playback. A recording's clip comes back either
/// from `stop_recording` or from cs-audio's `on_auto_stop` (whichever wins
/// the race at `max_secs`); both paths end here, keyed by a recording id so
/// a late callback from an old recording cannot overwrite a newer one.
#[derive(Default)]
pub struct ClipStore {
    inner: Mutex<Inner>,
    auto_stopped: Condvar,
    ends: PlaybackEnds,
    pauses: PauseStates,
}

/// Every pause and resumption, with the playback's id (`true`: paused).
struct PauseStates(tokio::sync::broadcast::Sender<(u64, bool)>);

impl Default for PauseStates {
    fn default() -> Self {
        Self(tokio::sync::broadcast::channel(16).0)
    }
}

/// How a playback ended, as its listeners hear it (`PlaybackEnd` in
/// api.ts): `cut` when another playback replaced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EndKind {
    Finished,
    Stopped,
    Cut,
    Failed,
}

/// Every playback's end, with its id: whoever started one waits for its
/// own (a stage player, a screen), never for "a" playback's end.
struct PlaybackEnds(tokio::sync::broadcast::Sender<(u64, EndKind)>);

impl Default for PlaybackEnds {
    fn default() -> Self {
        Self(tokio::sync::broadcast::channel(64).0)
    }
}

impl ClipStore {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        // The data stays consistent even if a holder panicked: each update is
        // a single assignment.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn get(&self, slot: Slot) -> Option<Clip> {
        self.lock().slot(slot).clone()
    }

    /// Fills a slot with a clip that did not come from a recording: a
    /// reference imported from a video, or a WAV in the developer self-test.
    pub fn set(&self, slot: Slot, clip: Clip) {
        self.lock().put(slot, Some(clip));
    }

    /// The reference and its generation, for `clean_reference`.
    pub fn reference_for_cleaning(&self) -> Option<(Clip, u64)> {
        let g = self.lock();
        // Cleaning again starts from the original, never from a cleaned copy.
        let clip = match &g.versions {
            Some(v) => v.original.clone(),
            None => g.reference.clone()?,
        };
        Some((clip, g.reference_generation))
    }

    /// Stores the cleaned version next to the original and makes it the
    /// reference. `None` (nothing stored) when the reference changed since
    /// `generation` was read: a new take or import came in meanwhile.
    pub fn set_cleaned(
        &self,
        generation: u64,
        cleaned: Clip,
        record: cs_engine::CleaningRecord,
    ) -> Option<ClipInfo> {
        let mut g = self.lock();
        if g.reference_generation != generation {
            return None;
        }
        let original = match g.versions.take() {
            Some(v) => v.original,
            None => g.reference.take()?,
        };
        let info = ClipInfo {
            duration_secs: cleaned.duration_secs(),
            trimmed_secs: 0.0,
            cut_secs: 0.0,
            noisy: false,
            snr_db: None,
        };
        g.reference = Some(cleaned.clone());
        g.versions = Some(Versions {
            original,
            cleaned,
            record,
            chosen: ReferenceVersion::Cleaned,
        });
        Some(info)
    }

    /// Makes `version` the reference. `None` when there is no cleaned
    /// reference to choose from.
    pub fn choose_version(&self, version: ReferenceVersion) -> Option<ClipInfo> {
        let mut g = self.lock();
        let v = g.versions.as_mut()?;
        v.chosen = version;
        let clip = match version {
            ReferenceVersion::Original => v.original.clone(),
            ReferenceVersion::Cleaned => v.cleaned.clone(),
        };
        let info = ClipInfo {
            duration_secs: clip.duration_secs(),
            trimmed_secs: 0.0,
            cut_secs: 0.0,
            noisy: false,
            snr_db: None,
        };
        g.reference = Some(clip);
        Some(info)
    }

    /// One version of the cleaned reference, to listen to.
    pub fn version(&self, version: ReferenceVersion) -> Option<Clip> {
        let g = self.lock();
        let v = g.versions.as_ref()?;
        Some(match version {
            ReferenceVersion::Original => v.original.clone(),
            ReferenceVersion::Cleaned => v.cleaned.clone(),
        })
    }

    /// How the reference was cleaned, when the cleaned version is the one
    /// chosen; `None` when the original is used (or was never cleaned).
    pub fn chosen_cleaning(&self) -> Option<cs_engine::CleaningRecord> {
        let g = self.lock();
        let v = g.versions.as_ref()?;
        (v.chosen == ReferenceVersion::Cleaned).then(|| v.record.clone())
    }

    /// The reference as it was before cleaning, when the cleaned version
    /// is the one chosen (kept with the voice as its original).
    pub fn uncleaned(&self) -> Option<Clip> {
        let g = self.lock();
        let v = g.versions.as_ref()?;
        (v.chosen == ReferenceVersion::Cleaned).then(|| v.original.clone())
    }

    /// Makes a voice's kept recording the reference: `used` the version
    /// cloned, and with `cleaned` (the record and the version before it)
    /// both versions, the cleaned one chosen, as after a cleaning.
    pub fn set_kept(&self, used: Clip, cleaned: Option<(Clip, cs_engine::CleaningRecord)>) {
        let mut g = self.lock();
        g.put(Slot::Reference, Some(used.clone()));
        if let Some((original, record)) = cleaned {
            g.versions = Some(Versions {
                original,
                cleaned: used,
                record,
                chosen: ReferenceVersion::Cleaned,
            });
        }
    }

    /// The voice is cloned: the version not chosen is dropped (the chosen
    /// one stays the reference, as after any clone).
    pub fn drop_unchosen(&self) {
        self.lock().versions = None;
    }

    /// Records that a playback starts. Call before starting it: cs-audio
    /// stops the previous playback first, and that one's late end must not
    /// clear this one.
    pub fn begin_playback(&self, source: Source) -> u64 {
        let mut g = self.lock();
        g.next_play_id += 1;
        let id = g.next_play_id;
        let now = Instant::now();
        if let Some((_, end @ None)) = g.playback_times.back_mut() {
            *end = Some(now);
        }
        // A new playback stops a paused one (cs-audio), never resumes it.
        g.paused = None;
        if g.playback_times.len() == 64 {
            g.playback_times.pop_front();
        }
        g.playback_times.push_back((now, None));
        // A new playback stops the one before (cs-audio): its clip ends now.
        for c in g.clips.iter_mut().filter(|c| c.end.is_none()) {
            c.end = Some(now);
        }
        if source.is_clip() {
            if g.clips.len() == 8 {
                g.clips.pop_front();
            }
            g.clips.push_back(ClipRec {
                id,
                start: now,
                end: None,
                owner_like: None,
                voice: None,
            });
        }
        g.playing = Some((id, source));
        id
    }

    /// The user pauses clip `id`, the one in progress: its span (and the
    /// playback's) ends now, its place is kept by cs-audio. False when it
    /// is not the clip in progress or is paused already.
    pub fn pause_playback(&self, id: u64) -> bool {
        let mut g = self.lock();
        let ours = g
            .playing
            .as_ref()
            .is_some_and(|(p, s)| *p == id && s.is_clip());
        if !ours || g.paused.is_some() {
            return false;
        }
        let now = Instant::now();
        g.paused = Some(id);
        if let Some(c) = g.clips.iter_mut().find(|c| c.id == id && c.end.is_none()) {
            c.end = Some(now);
        }
        if let Some((_, end @ None)) = g.playback_times.back_mut() {
            *end = Some(now);
        }
        drop(g);
        let _ = self.pauses.0.send((id, true));
        true
    }

    /// Clip `id` resumes where it paused: a new span begins.
    pub fn resume_playback(&self, id: u64) -> bool {
        let mut g = self.lock();
        if g.paused != Some(id) {
            return false;
        }
        let now = Instant::now();
        g.paused = None;
        if g.playback_times.len() == 64 {
            g.playback_times.pop_front();
        }
        g.playback_times.push_back((now, None));
        let (owner_like, voice) = g
            .clips
            .iter()
            .rev()
            .find(|c| c.id == id)
            .map(|c| (c.owner_like, c.voice.clone()))
            .unwrap_or_default();
        if g.clips.len() == 8 {
            g.clips.pop_front();
        }
        g.clips.push_back(ClipRec {
            id,
            start: now,
            end: None,
            owner_like,
            voice,
        });
        drop(g);
        let _ = self.pauses.0.send((id, false));
        true
    }

    /// Clip `id` may be moved (sought): it is the clip in progress,
    /// playing or paused, and not the assistant's speech. Its spans stay
    /// as they are: one still sounding stays open, one paused stays
    /// closed (`commands::seek_playback`).
    pub fn seek_playback(&self, id: u64) -> bool {
        self.lock()
            .playing
            .as_ref()
            .is_some_and(|(p, s)| *p == id && s.is_clip())
    }

    /// The clip paused now, if any.
    pub fn paused_id(&self) -> Option<u64> {
        self.lock().paused
    }

    /// The playback sounding now: the one in progress unless paused.
    pub fn sounding_id(&self) -> Option<u64> {
        let g = self.lock();
        g.playing
            .as_ref()
            .map(|(id, _)| *id)
            .filter(|id| g.paused != Some(*id))
    }

    /// Whether a voice-message preview is currently sounding (not paused):
    /// hands-free listening pauses while the user listens to the message.
    pub fn voice_message_sounding(&self) -> bool {
        let g = self.lock();
        g.playing
            .as_ref()
            .is_some_and(|(id, src)| matches!(src, Source::VoiceMessage) && g.paused != Some(*id))
    }

    /// Pauses and resumptions from now on.
    pub fn subscribe_pauses(&self) -> tokio::sync::broadcast::Receiver<(u64, bool)> {
        self.pauses.0.subscribe()
    }

    /// Clip `id`'s voice embedding, once computed.
    pub fn set_voice(&self, id: u64, voice: Vec<f32>) {
        let voice = std::sync::Arc::new(voice);
        for c in self.lock().clips.iter_mut().filter(|c| c.id == id) {
            c.voice = Some(voice.clone());
        }
    }

    /// Clip `id`'s voice embedding, if computed.
    pub fn clip_voice(&self, id: u64) -> Option<std::sync::Arc<Vec<f32>>> {
        self.lock()
            .clips
            .iter()
            .rev()
            .find(|c| c.id == id)
            .and_then(|c| c.voice.clone())
    }

    /// Playback `id` ended, was stopped, or failed to start.
    pub fn end_playback(&self, id: u64) {
        let mut g = self.lock();
        let now = Instant::now();
        if let Some(c) = g.clips.iter_mut().find(|c| c.id == id && c.end.is_none()) {
            c.end = Some(now);
        }
        if g.playing.as_ref().is_some_and(|(p, _)| *p == id) {
            g.playing = None;
            g.paused = None;
            // A paused playback's span already ended at its pause.
            if let Some((_, end @ None)) = g.playback_times.back_mut() {
                *end = Some(now);
            }
        }
    }

    /// Playback ends from now on (subscribe before starting one, so that
    /// even a very short clip's end is heard).
    pub fn subscribe_ends(&self) -> tokio::sync::broadcast::Receiver<(u64, EndKind)> {
        self.ends.0.subscribe()
    }

    /// Tells the listeners that playback `id` ended (`end_playback` is
    /// called first).
    pub fn announce_end(&self, id: u64, how: EndKind) {
        let _ = self.ends.0.send((id, how));
    }

    /// Playback `id` lasts `secs`.
    pub fn note_secs(&self, id: u64, secs: f64) {
        let mut g = self.lock();
        if g.playback_secs.len() == 16 {
            g.playback_secs.pop_front();
        }
        g.playback_secs.push_back((id, secs));
    }

    /// How long playback `id` lasts, when it is a recent one.
    pub fn playback_secs(&self, id: u64) -> Option<f64> {
        self.lock()
            .playback_secs
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, s)| *s)
    }

    /// A clip the user asked to hear is playing now.
    pub fn clip_playing(&self) -> bool {
        self.lock()
            .playing
            .as_ref()
            .is_some_and(|(_, s)| s.is_clip())
    }

    /// Clip `id`'s voice was scored against the owner's print.
    pub fn set_owner_like(&self, id: u64, owner_like: bool) {
        for c in self.lock().clips.iter_mut().filter(|c| c.id == id) {
            c.owner_like = Some(owner_like);
        }
    }

    /// Clip `id`'s voice against the owner's print, if scored.
    pub fn owner_like(&self, id: u64) -> Option<bool> {
        self.lock()
            .clips
            .iter()
            .find(|c| c.id == id)
            .and_then(|c| c.owner_like)
    }

    /// The latest clip an utterance voiced from `start` to `end` (capture
    /// clock) overlaps, with its tail; `None` when it overlaps none.
    pub fn clip_over(&self, start: Instant, end: Instant) -> Option<ClipOver> {
        use cs_agent::clip_guard::{ClipSpan, Overlap, SpeechSpan, overlap};
        let g = self.lock();
        g.clips.iter().rev().find_map(|c| {
            let base = start.min(c.start);
            let at = |t: Instant| t.saturating_duration_since(base);
            let o = overlap(
                SpeechSpan {
                    start: at(start),
                    end: at(end),
                },
                ClipSpan {
                    start: at(c.start),
                    end: c.end.map(at),
                },
            );
            (o != Overlap::Apart).then_some(ClipOver {
                id: c.id,
                overlap: o,
            })
        })
    }

    /// How an utterance voiced from `start` to `end` (capture clock) sits
    /// against the latest playback it touches (any source), with its echo
    /// tail; `None` when apart from all.
    pub fn playback_over(
        &self,
        start: Instant,
        end: Instant,
    ) -> Option<cs_agent::clip_guard::Overlap> {
        use cs_agent::clip_guard::{ClipSpan, Overlap, SpeechSpan, overlap};
        let g = self.lock();
        let mut best = None;
        for &(pstart, pend) in g.playback_times.iter().rev() {
            let base = start.min(pstart);
            let at = |t: Instant| t.saturating_duration_since(base);
            let o = overlap(
                SpeechSpan {
                    start: at(start),
                    end: at(end),
                },
                ClipSpan {
                    start: at(pstart),
                    end: pend.map(at),
                },
            );
            match o {
                // Within any playback: echo is possible.
                Overlap::Within => return Some(Overlap::Within),
                Overlap::Outlasts => best = best.or(Some(Overlap::Outlasts)),
                Overlap::Apart => {}
            }
        }
        best
    }

    /// Time since the last playback ended (or paused); `None` while one
    /// sounds or when none played yet.
    pub fn since_playback_end(&self) -> Option<Duration> {
        let g = self.lock();
        if g.playing.is_some() && g.paused.is_none() {
            return None;
        }
        g.playback_times
            .back()
            .and_then(|(_, end)| *end)
            .map(|e| e.elapsed())
    }

    /// Could this captured microphone chunk contain output or its reverberation?
    pub fn playback_near_capture(
        &self,
        captured: Instant,
        duration: Duration,
        tail: Duration,
    ) -> bool {
        let chunk_end = captured + duration;
        self.lock()
            .playback_times
            .iter()
            .rev()
            .any(|&(start, end)| {
                start < chunk_end
                    && end.is_none_or(|end| captured.saturating_duration_since(end) < tail)
            })
    }

    /// The id of the playback in progress, if any.
    pub fn playing_id(&self) -> Option<u64> {
        self.lock().playing.as_ref().map(|(id, _)| *id)
    }

    /// What is playing, if anything.
    pub fn playing(&self) -> Option<Source> {
        self.lock().playing.as_ref().map(|(_, s)| s.clone())
    }

    /// Registers a new recording; call before starting the stream so the
    /// auto-stop callback finds it.
    pub fn begin(&self, slot: Slot) -> Result<u64> {
        let mut g = self.lock();
        if g.recording.as_ref().is_some_and(|r| r.ended.is_none()) {
            return Err(Error::AlreadyRecording);
        }
        g.next_id += 1;
        let id = g.next_id;
        g.recording = Some(Recording {
            id,
            slot,
            ended: None,
        });
        Ok(id)
    }

    /// The stream failed to start.
    pub fn abort(&self, id: u64) {
        let mut g = self.lock();
        if g.recording.as_ref().is_some_and(|r| r.id == id) {
            g.recording = None;
        }
    }

    /// Empties a slot (an import of the reference starts).
    pub fn clear(&self, slot: Slot) {
        self.lock().put(slot, None);
    }

    /// A recording is capturing right now (not merely waiting for
    /// `stop_recording` after its auto stop).
    pub fn is_capturing(&self) -> bool {
        self.lock()
            .recording
            .as_ref()
            .is_some_and(|r| r.ended.is_none())
    }

    /// The current recording: its id, its slot and, if the auto stop already
    /// delivered it, its info.
    pub fn current(&self) -> Option<(u64, Slot, Option<ClipInfo>)> {
        self.lock()
            .recording
            .as_ref()
            .map(|r| (r.id, r.slot, r.ended))
    }

    /// `stop_recording` got the clip, already through [`finalize`].
    pub fn finish(&self, id: u64, clip: Clip, info: ClipInfo) -> ClipInfo {
        let mut g = self.lock();
        if let Some(r) = g.recording.take_if(|r| r.id == id) {
            g.put(r.slot, Some(clip));
        }
        info
    }

    /// `on_auto_stop` got the clip, already through [`finalize`]. Returns the
    /// info to emit, or `None` for a stale recording.
    pub fn auto_stopped(&self, id: u64, clip: Clip, info: ClipInfo) -> Option<ClipInfo> {
        let mut g = self.lock();
        let slot = match g.recording.as_mut() {
            Some(r) if r.id == id && r.ended.is_none() => {
                r.ended = Some(info);
                r.slot
            }
            _ => return None,
        };
        g.put(slot, Some(clip));
        drop(g);
        self.auto_stopped.notify_all();
        Some(info)
    }

    /// Ends recording `id` whose clip arrives (or arrived) through the auto
    /// stop. Blocks up to `timeout`.
    pub fn take_auto_stopped(&self, id: u64, timeout: Duration) -> Option<ClipInfo> {
        let deadline = Instant::now() + timeout;
        let mut g = self.lock();
        loop {
            match g.recording.as_ref() {
                Some(r) if r.id == id => {
                    if let Some(info) = r.ended {
                        g.recording = None;
                        return Some(info);
                    }
                }
                _ => return None,
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                // cs-audio already said it is not recording: do not block the
                // next recording on a clip that will not come.
                g.recording = None;
                return None;
            }
            g = self
                .auto_stopped
                .wait_timeout(g, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn clip(secs: f32) -> Clip {
        Clip::new(vec![0.1; (secs * 1000.0) as usize], 1000)
    }

    /// The clip guard's facts: which playback an utterance overlaps, and
    /// how; the assistant's own speech is not a clip.
    #[test]
    fn utterances_are_placed_against_the_clips_the_user_plays() {
        use cs_agent::clip_guard::Overlap;
        let ms = Duration::from_millis;
        let store = ClipStore::default();
        let id = store.begin_playback(Source::VoicePreview("x.wav".into()));
        assert!(store.clip_playing());
        let t0 = Instant::now();
        // While it plays: within, whatever the length.
        let over = store.clip_over(t0, t0 + ms(5_000)).unwrap();
        assert_eq!((over.id, over.overlap), (id, Overlap::Within));
        store.end_playback(id);
        assert!(!store.clip_playing());
        let t1 = Instant::now();
        let at = |a: Duration, b: Duration| store.clip_over(t1 - ms(400) + a, t1 + b);
        // Ended before the clip's end plus its tail: the clip's echo case.
        assert_eq!(at(ms(0), ms(200)).unwrap().overlap, Overlap::Within);
        // Went on past it: the user.
        assert_eq!(at(ms(0), ms(1_200)).unwrap().overlap, Overlap::Outlasts);
        // Long after it: nothing to do with it.
        assert!(store.clip_over(t1 + ms(2_000), t1 + ms(3_000)).is_none());
        // Its voice, scored later.
        assert_eq!(store.owner_like(id), None);
        store.set_owner_like(id, true);
        assert_eq!(store.owner_like(id), Some(true));
        // The assistant speaking is not a clip; it ends the clip it replaces.
        let fresh = ClipStore::default();
        let a = fresh.begin_playback(Source::Assistant);
        assert!(!fresh.clip_playing());
        let now = Instant::now();
        assert!(fresh.clip_over(now, now + ms(500)).is_none());
        fresh.end_playback(a);
        let c = fresh.begin_playback(Source::FilePreview);
        let _next = fresh.begin_playback(Source::Assistant);
        let later = Instant::now() + ms(2_000);
        assert!(
            fresh.clip_over(later, later + ms(500)).is_none(),
            "replaced at once: clip {c} ended"
        );
    }

    /// A seek leaves the clip guard's spans as they are: a clip moved while
    /// it plays is still sounding (no hole where the microphone would be
    /// unguarded), one moved while paused is still silent; only the clip
    /// in progress moves, never the assistant's speech.
    #[test]
    fn a_seek_keeps_the_clip_spans() {
        use cs_agent::clip_guard::Overlap;
        let ms = Duration::from_millis;
        let s = ClipStore::default();
        let id = s.begin_playback(Source::FilePreview);
        assert!(s.seek_playback(id));
        assert!(!s.seek_playback(id + 1), "not the clip in progress");
        let now = Instant::now();
        let over = s.clip_over(now, now + ms(300)).unwrap();
        assert_eq!((over.id, over.overlap), (id, Overlap::Within));
        assert_eq!(s.sounding_id(), Some(id));
        assert!(s.pause_playback(id));
        assert!(s.seek_playback(id), "a paused clip moves too");
        assert_eq!(s.paused_id(), Some(id), "and stays paused");
        let later = Instant::now() + ms(2_000);
        assert!(s.clip_over(later, later + ms(400)).is_none());
        s.end_playback(id);
        assert!(!s.seek_playback(id), "over");
        let a = s.begin_playback(Source::Assistant);
        assert!(!s.seek_playback(a), "the assistant's speech never moves");
    }

    #[test]
    fn voice_message_sounding_tracks_play_pause_resume_and_end() {
        let s = ClipStore::default();
        assert!(!s.voice_message_sounding());
        let assistant_id = s.begin_playback(Source::Assistant);
        assert!(!s.voice_message_sounding());
        s.end_playback(assistant_id);

        let preview_id = s.begin_playback(Source::FilePreview);
        assert!(!s.voice_message_sounding());
        s.end_playback(preview_id);

        let vm_id = s.begin_playback(Source::VoiceMessage);
        assert!(s.voice_message_sounding());
        assert!(s.pause_playback(vm_id));
        assert!(!s.voice_message_sounding());
        assert!(s.resume_playback(vm_id));
        assert!(s.voice_message_sounding());
        s.end_playback(vm_id);
        assert!(!s.voice_message_sounding());
    }

    /// A paused clip: nothing sounds, so an utterance after its tail is
    /// apart from it; resumed, the clip guard holds again with its voice
    /// kept; another playback stops it, never resumes it.
    #[test]
    fn a_paused_clip_is_no_sound_and_resumes_as_the_same_clip() {
        use cs_agent::clip_guard::Overlap;
        let ms = Duration::from_millis;
        let s = ClipStore::default();
        let id = s.begin_playback(Source::FilePreview);
        s.set_voice(id, vec![0.5; 4]);
        s.set_owner_like(id, false);
        assert!(!s.resume_playback(id), "not paused");
        assert!(s.pause_playback(id));
        assert!(!s.pause_playback(id), "already paused");
        assert_eq!(s.paused_id(), Some(id));
        assert_eq!(s.sounding_id(), None);
        assert_eq!(s.playing_id(), Some(id), "still the playback in progress");
        assert!(s.since_playback_end().is_some());
        let later = Instant::now() + ms(2_000);
        assert!(s.clip_over(later, later + ms(400)).is_none());
        assert!(s.playback_over(later, later + ms(400)).is_none());
        assert!(s.resume_playback(id));
        assert_eq!(s.sounding_id(), Some(id));
        let now = Instant::now();
        let over = s.clip_over(now, now + ms(300)).unwrap();
        assert_eq!((over.id, over.overlap), (id, Overlap::Within));
        assert_eq!(s.owner_like(id), Some(false));
        assert_eq!(s.clip_voice(id).as_deref(), Some(&vec![0.5; 4]));
        // Paused, then another clip: the first is over, not paused.
        assert!(s.pause_playback(id));
        let next = s.begin_playback(Source::Generated("g".into()));
        assert_eq!(s.paused_id(), None);
        assert!(!s.resume_playback(id));
        // The assistant's speech is never paused.
        s.end_playback(next);
        let a = s.begin_playback(Source::Assistant);
        assert!(!s.pause_playback(a));
    }

    fn ci(secs: f32) -> ClipInfo {
        ClipInfo {
            duration_secs: secs,
            trimmed_secs: 0.0,
            cut_secs: 0.0,
            noisy: false,
            snr_db: None,
        }
    }

    /// Stands in for silence trimming: drops 0.5 s at the start and 0.25 s
    /// at the end.
    fn fake_trim(c: Clip) -> (Clip, f32) {
        let n = c.samples.len();
        let kept = c.samples[500..n - 250].to_vec();
        (Clip::new(kept, c.sample_rate), 0.75)
    }

    /// An utterance against the assistant's sentences: within one (or its
    /// 1.5 s tail) is over playback; going on 0.6 s past the last one
    /// outlasts it; apart from all is nothing.
    #[test]
    fn an_utterance_over_the_assistants_speech() {
        use cs_agent::clip_guard::Overlap;
        let s = ClipStore::default();
        let base = Instant::now();
        let at = |ms| base + Duration::from_millis(ms);
        s.lock()
            .playback_times
            .extend([(at(1000), Some(at(3000))), (at(3200), Some(at(5000)))]);
        assert_eq!(s.playback_over(at(0), at(500)), None);
        assert_eq!(s.playback_over(at(1500), at(1900)), Some(Overlap::Within));
        assert_eq!(s.playback_over(at(4800), at(5400)), Some(Overlap::Within));
        assert_eq!(s.playback_over(at(4800), at(6000)), Some(Overlap::Outlasts));
        assert_eq!(s.playback_over(at(6600), at(7000)), None);
        let o = Overlaps {
            clip: None,
            playback: s.playback_over(at(1500), at(1900)),
        };
        assert!(o.over_playback());
        assert!(!Overlaps::default().over_playback());
        // Still playing at the utterance's end: within.
        s.lock().playback_times.push_back((at(8000), None));
        assert_eq!(s.playback_over(at(8100), at(9000)), Some(Overlap::Within));
    }

    #[test]
    fn queued_microphone_chunks_use_the_time_they_were_captured() {
        let s = ClipStore::default();
        let base = Instant::now();
        let at = |ms| base + Duration::from_millis(ms);
        s.lock()
            .playback_times
            .extend([(at(100), Some(at(400))), (at(2000), None)]);
        let exposed = |ms| {
            s.playback_near_capture(
                at(ms),
                Duration::from_millis(20),
                Duration::from_millis(700),
            )
        };
        assert!(!exposed(20));
        assert!(exposed(90));
        assert!(exposed(300));
        assert!(exposed(1099));
        assert!(!exposed(1100));
        assert!(exposed(2100));
    }

    #[test]
    fn real_trim_on_the_reference_slot() {
        // 1 s of faint noise, 2 s of a loud tone, 1 s of faint noise.
        let rate = 16_000;
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32 * 2e-3 - 1e-3
        };
        let mut samples: Vec<f32> = (0..rate).map(|_| noise()).collect();
        samples
            .extend((0..2 * rate).map(|i| {
                0.3 * (2.0 * std::f32::consts::PI * 220.0 * i as f32 / rate as f32).sin()
            }));
        samples.extend((0..rate).map(|_| noise()));
        let take = Clip::new(samples, rate as u32);
        let (kept, info) = finalize(Slot::Reference, take.clone());
        assert!(info.trimmed_secs > 1.0, "{info:?}");
        assert!(
            (info.duration_secs + info.trimmed_secs - 4.0).abs() < 1e-3,
            "{info:?}"
        );
        assert_eq!(kept.duration_secs(), info.duration_secs);
        assert_eq!(info.cut_secs, 0.0);
        let (kept, info) = finalize(Slot::Dictation, take);
        assert_eq!(info.trimmed_secs, 0.0);
        assert_eq!(kept.samples.len(), 4 * rate);
    }

    #[test]
    fn trimmed_duration_bookkeeping() {
        let (kept, info) = finalize_with(Slot::Reference, clip(10.0), fake_trim);
        assert_eq!(kept.samples.len(), 9250);
        assert_eq!(info.duration_secs, 9.25);
        assert_eq!(info.trimmed_secs, 0.75);
        assert_eq!(info.cut_secs, 0.0);
        // Still too long after the trim: cut to 10 s (no speech to find a
        // pause in, so a hard cut), the trim still counted apart.
        let (kept, info) = finalize_with(Slot::Reference, clip(20.0), fake_trim);
        assert_eq!(kept.samples.len(), 10_000);
        assert_eq!(info.duration_secs, 10.0);
        assert_eq!(info.trimmed_secs, 0.75);
        assert_eq!(info.cut_secs, 9.25);
        // Dictation is never cut either.
        let (kept, info) = finalize_with(Slot::Dictation, clip(25.0), |_| {
            panic!("dictation must not be trimmed")
        });
        assert_eq!((kept.samples.len(), info.cut_secs), (25_000, 0.0));
        // Dictation is never trimmed.
        let (kept, info) = finalize_with(Slot::Dictation, clip(10.0), |_| {
            panic!("dictation must not be trimmed")
        });
        assert_eq!(kept.samples.len(), 10_000);
        assert_eq!(info, ci(10.0));
        // What the store keeps and reports is the finalized clip.
        let s = ClipStore::default();
        let id = s.begin(Slot::Reference).unwrap();
        let (kept, info) = finalize_with(Slot::Reference, clip(10.0), fake_trim);
        assert_eq!(s.auto_stopped(id, kept, info), Some(info));
        assert_eq!(s.current(), Some((id, Slot::Reference, Some(info))));
        assert_eq!(s.take_auto_stopped(id, Duration::ZERO), Some(info));
        assert_eq!(s.get(Slot::Reference).unwrap().duration_secs(), 9.25);
        // The real path: dictation reports 0 and keeps every sample.
        let (_, info) = finalize(Slot::Dictation, clip(2.0));
        assert_eq!(info, ci(2.0));
    }

    #[test]
    fn an_imported_range_is_kept_whole() {
        let rate = 16_000;
        // 2 s of silence, 8.5 s of tone, 2 s of silence: a recorded take
        // loses both ends, an imported range keeps all 12.5 s, uncut.
        let mut samples = vec![0.0f32; rate * 2];
        samples.extend((0..rate * 17 / 2).map(|i| (i as f32 * 0.05).sin() * 0.3));
        samples.extend(vec![0.0f32; rate * 2]);
        let take = Clip::new(samples, rate as u32);
        let (kept, info) = finalize_imported(take.clone());
        assert_eq!(kept, take);
        assert_eq!((info.trimmed_secs, info.cut_secs), (0.0, 0.0));
        assert_eq!(prepare_reference(kept.clone()).unwrap(), kept);
        let (trimmed, _) = finalize(Slot::Reference, take);
        assert!(trimmed.samples.len() < kept.samples.len());
    }

    #[test]
    fn real_cut_on_a_long_reference() {
        // 1 s of silence, 15 s of a loud tone (no pause), 1 s of silence.
        let rate = 16_000;
        let mut samples = vec![0.0; rate];
        samples
            .extend((0..15 * rate).map(|i| {
                0.3 * (2.0 * std::f32::consts::PI * 220.0 * i as f32 / rate as f32).sin()
            }));
        samples.extend(vec![0.0; rate]);
        let (kept, info) = finalize(Slot::Reference, Clip::new(samples, rate as u32));
        assert_eq!(kept.samples.len(), 10 * rate, "{info:?}");
        assert!(info.trimmed_secs > 1.0 && info.cut_secs > 4.0, "{info:?}");
        assert!(
            (info.duration_secs + info.trimmed_secs + info.cut_secs - 17.0).abs() < 1e-3,
            "{info:?}"
        );
        // What finalize keeps passes the guard untouched.
        assert_eq!(prepare_reference(kept.clone()).unwrap(), kept);
    }

    #[test]
    fn the_cut_never_makes_a_valid_take_too_short() {
        // A take over 10 s keeps at least the cut minimum, which is above
        // the 3 s rule; a shorter take is not cut at all.
        const _: () = assert!(CutOptions::DEFAULT_MIN_SECS >= MIN_REFERENCE_SECS);
        const _: () = assert!(CutOptions::DEFAULT_MIN_SECS <= MAX_REFERENCE_SECS);
        let (_, info) = finalize_with(Slot::Reference, clip(3.0), |c| (c, 0.0));
        assert_eq!(info.duration_secs, 3.0);
    }

    #[test]
    fn reference_rule() {
        assert!(matches!(
            prepare_reference(clip(2.9)),
            Err(Error::ReferenceTooShort(..))
        ));
        assert_eq!(prepare_reference(clip(3.0)).unwrap().samples.len(), 3000);
        assert_eq!(prepare_reference(clip(9.5)).unwrap().samples.len(), 9_500);
        let long = prepare_reference(clip(28.5)).unwrap();
        assert_eq!(long.samples.len(), 20_000);
        assert_eq!(long.sample_rate, 1000);
        assert!(
            Error::ReferenceTooShort(2.94, 3.0)
                .to_string()
                .contains("2.9 s")
        );
    }

    #[test]
    fn stop_recording_path() {
        let s = ClipStore::default();
        assert!(s.current().is_none());
        assert!(!s.is_capturing());
        let id = s.begin(Slot::Reference).unwrap();
        assert!(s.is_capturing());
        assert!(matches!(
            s.begin(Slot::Dictation),
            Err(Error::AlreadyRecording)
        ));
        assert_eq!(s.current(), Some((id, Slot::Reference, None)));
        let info = s.finish(id, clip(4.0), ci(4.0));
        assert_eq!(info.duration_secs, 4.0);
        assert!(s.current().is_none());
        assert_eq!(s.get(Slot::Reference).unwrap().samples.len(), 4000);
        assert!(s.get(Slot::Dictation).is_none());
        // A late callback for the finished recording is ignored.
        assert!(s.auto_stopped(id, clip(1.0), ci(1.0)).is_none());
        assert_eq!(s.get(Slot::Reference).unwrap().samples.len(), 4000);
    }

    #[test]
    fn auto_stop_then_stop() {
        let s = ClipStore::default();
        let id = s.begin(Slot::Dictation).unwrap();
        assert_eq!(
            s.auto_stopped(id, clip(5.0), ci(5.0))
                .unwrap()
                .duration_secs,
            5.0
        );
        assert!(
            s.auto_stopped(id, clip(1.0), ci(1.0)).is_none(),
            "delivered once"
        );
        assert_eq!(s.current(), Some((id, Slot::Dictation, Some(ci(5.0)))));
        assert!(
            !s.is_capturing(),
            "auto-stopped: the clip is already stored"
        );
        // A new recording may start once the previous one ended.
        assert_eq!(
            s.take_auto_stopped(id, Duration::ZERO)
                .unwrap()
                .duration_secs,
            5.0
        );
        assert!(s.current().is_none());
        let id2 = s.begin(Slot::Dictation).unwrap();
        assert_ne!(id, id2);
        assert!(s.auto_stopped(id, clip(9.0), ci(9.0)).is_none(), "stale id");
        s.abort(id2);
        assert!(s.current().is_none());
        assert_eq!(s.get(Slot::Dictation).unwrap().duration_secs(), 5.0);
    }

    #[test]
    fn stop_waits_for_the_auto_stop_callback() {
        let s = Arc::new(ClipStore::default());
        let id = s.begin(Slot::Reference).unwrap();
        let s2 = s.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            s2.auto_stopped(id, clip(30.0), ci(30.0))
        });
        let info = s.take_auto_stopped(id, Duration::from_secs(5)).unwrap();
        assert_eq!(info.duration_secs, 30.0);
        assert!(t.join().unwrap().is_some());
        assert!(s.current().is_none());
        // Nothing comes: give up after the timeout.
        let id = s.begin(Slot::Reference).unwrap();
        assert!(s.take_auto_stopped(id, Duration::from_millis(20)).is_none());
        assert!(s.current().is_none());
    }

    #[test]
    fn slot_names_match_api_ts() {
        assert_eq!(
            serde_json::to_string(&Slot::Reference).unwrap(),
            r#""reference""#
        );
        let r: Slot = serde_json::from_str(r#""dictation""#).unwrap();
        assert_eq!(r, Slot::Dictation);
        assert!(serde_json::from_str::<Slot>(r#""generated""#).is_err());
        assert_eq!(
            serde_json::to_string(&ClipInfo {
                duration_secs: 1.5,
                trimmed_secs: 0.25,
                cut_secs: 2.0,
                noisy: false,
                snr_db: None,
            })
            .unwrap(),
            r#"{"durationSecs":1.5,"trimmedSecs":0.25,"cutSecs":2.0}"#
        );
    }

    #[test]
    fn both_versions_are_kept_until_the_clone() {
        let s = ClipStore::default();
        assert!(s.reference_for_cleaning().is_none());
        s.set(Slot::Reference, clip(5.0));
        let (orig, generation) = s.reference_for_cleaning().unwrap();
        let record = cs_engine::CleaningRecord {
            stages: vec![cs_engine::CleaningStage {
                cleaner: "test-double".into(),
                name: "T".into(),
                removes: vec![cs_engine::CleanTarget::Noise],
                secs: 0.1,
            }],
        };
        let cleaned = Clip::new(vec![0.05; orig.samples.len()], orig.sample_rate);
        let info = s
            .set_cleaned(generation, cleaned.clone(), record.clone())
            .unwrap();
        assert_eq!(info, ci(5.0));
        // The cleaned version is the default: what everything uses.
        assert_eq!(s.get(Slot::Reference).unwrap(), cleaned);
        assert_eq!(s.chosen_cleaning(), Some(record.clone()));
        assert_eq!(s.version(ReferenceVersion::Original).unwrap(), orig);
        assert_eq!(s.version(ReferenceVersion::Cleaned).unwrap(), cleaned);
        // Choosing the original: it is the reference, no cleaning recorded.
        assert_eq!(s.choose_version(ReferenceVersion::Original), Some(ci(5.0)));
        assert_eq!(s.get(Slot::Reference).unwrap(), orig);
        assert_eq!(s.chosen_cleaning(), None);
        // Cleaning again starts from the original.
        let (again, g2) = s.reference_for_cleaning().unwrap();
        assert_eq!(again, orig);
        assert_eq!(g2, generation);
        s.choose_version(ReferenceVersion::Cleaned).unwrap();
        assert_eq!(s.reference_for_cleaning().unwrap().0, orig);
        // The clone drops the unchosen one; the chosen one stays.
        s.drop_unchosen();
        assert!(s.version(ReferenceVersion::Original).is_none());
        assert!(s.choose_version(ReferenceVersion::Original).is_none());
        assert_eq!(s.get(Slot::Reference).unwrap(), cleaned);
        assert_eq!(s.chosen_cleaning(), None);
    }

    #[test]
    fn a_new_reference_forgets_the_versions_and_stale_cleanings() {
        let s = ClipStore::default();
        s.set(Slot::Reference, clip(4.0));
        let (_, generation) = s.reference_for_cleaning().unwrap();
        let record = cs_engine::CleaningRecord { stages: vec![] };
        s.set_cleaned(generation, clip(4.0), record.clone())
            .unwrap();
        // A new import replaces it: versions gone.
        s.set(Slot::Reference, clip(6.0));
        assert!(s.version(ReferenceVersion::Cleaned).is_none());
        assert_eq!(s.get(Slot::Reference).unwrap().duration_secs(), 6.0);
        // A cleaning that started before a new take stores nothing.
        let (_, old) = s.reference_for_cleaning().unwrap();
        let id = s.begin(Slot::Reference).unwrap();
        s.finish(id, clip(7.0), ci(7.0));
        assert!(s.set_cleaned(old, clip(6.0), record.clone()).is_none());
        assert_eq!(s.get(Slot::Reference).unwrap().duration_secs(), 7.0);
        s.clear(Slot::Reference);
        assert!(s.set_cleaned(old, clip(6.0), record).is_none());
        assert!(s.get(Slot::Reference).is_none());
        // Dictation never touches the reference's versions.
        assert_eq!(
            serde_json::to_string(&ReferenceVersion::Cleaned).unwrap(),
            r#""cleaned""#
        );
    }

    #[test]
    fn playback_tracking() {
        let s = ClipStore::default();
        assert_eq!(s.playing(), None);
        let a = s.begin_playback(Source::Generated("1".into()));
        assert_eq!(s.playing(), Some(Source::Generated("1".into())));
        // A new playback replaces the first; the first one's late end is ignored.
        let b = s.begin_playback(Source::Slot(Slot::Reference));
        s.end_playback(a);
        assert_eq!(s.playing(), Some(Source::Slot(Slot::Reference)));
        s.end_playback(b);
        assert_eq!(s.playing(), None);
        let c = s.begin_playback(Source::TestSound);
        assert_eq!(s.playing(), Some(Source::TestSound));
        s.end_playback(c);
        assert_eq!(s.playing(), None);
    }
}
