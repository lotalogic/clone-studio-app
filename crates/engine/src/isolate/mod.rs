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

//! "Isolate the voices of a video and clone voice number N": a range of a
//! YouTube video's audio, the voices separated from the music (`separate`),
//! told apart (CAM++ windows, optionally Sortformer for overlapped speech),
//! numbered by first appearance, and for each voice a listening excerpt and
//! a cloning reference (the best 10 to 20 s of that voice alone) with its
//! transcript. The pipeline and its parameters are the voice isolation
//! trial's (`~/Dev/voice-isolation-trial`, 2026-11-25; see [`diarise`]).
//!
//! Steps ([`crate::Engine::isolate_voices`]): download (yt-dlp, stereo
//! float kept until the separator: the trial's AAC decode exceeded 0 dBFS) →
//! separate (Mel-Band RoFormer vocals, CPU, heavy, killed after use) →
//! Silero VAD on the vocals → CAM++ on 1.5 s windows every 0.5 s →
//! clustering → turns snapped to pauses → transcripts of each run (the
//! active speech-to-text model) → voices. **No denoiser before the speaker
//! detection** (DeepFilterNet 3 hurt verification in every condition of the
//! speaker trial).
//!
//! **Kept in the download memory**: every file goes under
//! `downloads/isolation/<id>/` (folder 0700, files 0600): the original and
//! the isolated mix (to listen to), each voice's excerpt and reference,
//! `result.json`. Never logged. Recorded in `crate::downloads` and bounded
//! by its size cap (least recently used video out); no age limit. The id
//! hashes the video, the range, the separator's revision and
//! [`PIPELINE_VERSION`]: the same request finds the stored result, which
//! the workflow offers to reopen. A redo is built in `<id>.new/` and
//! replaces the old folder only once complete.

pub mod diarise;
mod pipeline;
pub mod sortformer;

use crate::error::{EngineError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub use diarise::Discarded;

/// Bumped when the pipeline changes what it produces: older cached results
/// are not reused.
pub const PIPELINE_VERSION: u32 = 1;
/// The former session-only cache's folder under `cache/` (removed at
/// launch by the download memory).
pub const CACHE_DIR: &str = "isolation";
/// The default range: two minutes from the link's `t` (0 without one).
pub const DEFAULT_SECS: f64 = 120.0;
/// Over this, the time is estimated and the user asked first.
pub const ASK_OVER_SECS: f64 = 180.0;
/// The diarisation methods, as recorded.
pub const METHOD_WINDOWS: &str = "campplus-windows";
pub const METHOD_WITH_SORTFORMER: &str = "campplus-windows+sortformer";

/// A request: the video and the range, in seconds of the video.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IsolationRequest {
    pub url: String,
    pub start_secs: f64,
    pub end_secs: f64,
    /// The language the transcripts are made in (`None`: the model's guess).
    pub language: Option<String>,
    /// Separate even when the memory rule says it does not fit: only the
    /// user's own choice after that refusal (`Engine::separate_vocals`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub despite_memory: bool,
}

/// The video, as the result records it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IsolatedVideo {
    pub url: String,
    /// The item's key, `extractor:id` (results stored before other sites
    /// were accepted hold a bare YouTube id: see
    /// [`IsolatedVideo::memory_key`]).
    pub video_id: String,
    pub title: Option<String>,
    pub start_secs: f64,
    pub end_secs: f64,
}

impl IsolatedVideo {
    /// Its key in the download memory, whichever form the result stored.
    pub fn memory_key(&self) -> String {
        crate::media::MediaKey::from_stored(&self.video_id)
            .map(|k| k.as_key())
            .unwrap_or_else(|| self.video_id.clone())
    }

    /// Its key, when the stored id is one.
    pub fn media_key(&self) -> Option<crate::media::MediaKey> {
        crate::media::MediaKey::from_stored(&self.video_id)
    }
}

/// What separated the voices and told them apart (stored in `voice.json`
/// with a voice cloned from the result).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IsolationMethod {
    /// The separator's id and pinned revision.
    pub separator: String,
    pub separator_revision: String,
    /// [`METHOD_WINDOWS`] or [`METHOD_WITH_SORTFORMER`].
    pub diarisation: String,
}

/// An excerpt or a reference: pieces of one voice joined with 0.25 s of
/// silence, written in the cache.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IsolatedClip {
    /// File name in the result's cache folder.
    pub file: String,
    pub secs: f32,
    /// The pieces, in seconds of the video.
    pub ranges: Vec<(f64, f64)>,
    /// What is said (the reference only), by the active speech-to-text
    /// model: to be checked by the user before cloning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript: Option<String>,
}

/// One voice found ("Voix 2").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IsolatedVoice {
    /// 1, 2, …: by first appearance.
    pub number: u32,
    /// Seconds of speech attributed to it.
    pub speech_secs: f32,
    /// Its runs, in seconds of the video.
    pub ranges: Vec<(f64, f64)>,
    pub words: usize,
    /// Median f0, Hz, and `low` / `medium` / `high`.
    pub pitch_hz: Option<f32>,
    pub pitch_hint: Option<String>,
    /// 5 to 8 s to listen to.
    pub excerpt: IsolatedClip,
    /// 10 to 20 s to clone (fewer when the voice has less).
    pub reference: IsolatedClip,
    /// The user's edits of the reference ("enlève les 2 dernières
    /// secondes"), oldest first: the reference cloned is the last one; the
    /// original stays in `reference` and its file (`crate::edit`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<crate::edit::EditStack>,
}

/// A voice's reference as it is now: the original, or its last edit.
#[derive(Debug, Clone, PartialEq)]
pub struct CurrentReference {
    pub file: String,
    pub secs: f64,
    /// The pieces of the video it holds.
    pub ranges: Vec<(f64, f64)>,
    /// Seconds of speech in it (the joining silences left out).
    pub speech_secs: f64,
    /// The original's transcript; `None` once edited (what is said changed:
    /// transcribed again when cloning).
    pub transcript: Option<String>,
    pub edited: bool,
}

impl IsolatedVoice {
    pub fn edited(&self) -> bool {
        self.edit.as_ref().is_some_and(|e| !e.is_empty())
    }

    pub fn current_reference(&self) -> CurrentReference {
        match self.edit.as_ref().and_then(|e| e.versions.last()) {
            Some(v) => CurrentReference {
                file: v.clip.file.clone(),
                secs: v.clip.secs(),
                ranges: v.clip.source_ranges(),
                speech_secs: v.clip.source_secs(),
                transcript: None,
                edited: true,
            },
            None => {
                let r = &self.reference;
                let speech: f64 = r.ranges.iter().map(|(a, b)| (b - a).max(0.0)).sum();
                CurrentReference {
                    file: r.file.clone(),
                    secs: f64::from(r.secs),
                    ranges: r.ranges.clone(),
                    speech_secs: speech,
                    transcript: r.transcript.clone(),
                    edited: false,
                }
            }
        }
    }
}

/// What to do to an isolated voice's reference.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VoiceEdit {
    Apply(crate::edit::EditOp),
    Undo,
    /// Every edit dropped: the original again.
    Restore,
}

/// Edits voice `number`'s reference of stored result `id` (blocking): the
/// new version beside the result's files, the history in `result.json`.
/// Returns the result as stored now.
pub fn edit_voice(root: &Path, id: &str, number: u32, what: VoiceEdit) -> Result<IsolationResult> {
    let mut r = load_cached(root, id).ok_or(crate::edit::EditError::Gone)?;
    let dir = cache_dir(root, id);
    let v = r
        .voices
        .iter_mut()
        .find(|v| v.number == number)
        .ok_or(crate::edit::EditError::Gone)?;
    let mut stack = v.edit.take().unwrap_or_default();
    let stem = format!("voice-{number}-reference.e");
    let done = match what {
        VoiceEdit::Apply(op) => {
            let base = crate::edit::base_facts(
                &dir,
                &v.reference.file,
                &v.reference.ranges,
                f64::from(diarise::JOIN_GAP_SECS),
            )?;
            stack.apply(&dir, &stem, &base, op).map(|_| ())
        }
        VoiceEdit::Undo => stack.undo(&dir),
        VoiceEdit::Restore => {
            stack.restore(&dir);
            Ok(())
        }
    };
    // Nothing edited: the record says so by its absence.
    v.edit = (!stack.is_empty()).then_some(stack);
    let saved = save_result(root, &r);
    done?;
    saved?;
    Ok(r)
}

/// Writes `result.json` of `r` again (atomic, owner-only).
fn save_result(root: &Path, r: &IsolationResult) -> Result<()> {
    let dir = cache_dir(root, &r.id);
    let p = dir.join("result.json");
    let tmp = dir.join("result.json.tmp");
    let bytes = serde_json::to_vec_pretty(r).map_err(|e| EngineError::Internal(e.to_string()))?;
    std::fs::write(&tmp, bytes).map_err(|e| EngineError::io(&tmp, e))?;
    restrict(&tmp, false);
    std::fs::rename(&tmp, &p).map_err(|e| EngineError::io(&p, e))
}

/// Speech set aside, with why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscardedGroup {
    pub speech_secs: f32,
    pub ranges: Vec<(f64, f64)>,
    pub reason: Discarded,
    pub pitch_hint: Option<String>,
}

/// How long each step took, for the log and the next estimate.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IsolationTimings {
    pub download_secs: f64,
    pub separate_secs: f64,
    pub detect_secs: f64,
    pub transcribe_secs: f64,
}

/// The result, as `result.json` keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IsolationResult {
    pub id: String,
    pub version: u32,
    pub video: IsolatedVideo,
    pub method: IsolationMethod,
    /// Seconds of audio processed.
    pub duration_secs: f64,
    /// The original range and the isolated mix, to listen to (file names).
    pub original_file: String,
    pub vocals_file: String,
    pub voices: Vec<IsolatedVoice>,
    pub discarded: Vec<DiscardedGroup>,
    /// Speakers Sortformer heard (with at least 3 s each), when it ran.
    pub sortformer_speakers: Option<usize>,
    /// Seconds of overlapped speech left out, when Sortformer ran.
    pub overlap_secs: Option<f32>,
    pub timings: IsolationTimings,
    pub created_ms: u64,
}

impl IsolationResult {
    pub fn voice(&self, number: u32) -> Option<&IsolatedVoice> {
        self.voices.iter().find(|v| v.number == number)
    }
}

/// The step running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum IsolationStage {
    Downloading,
    Separating,
    Detecting,
    Recognising,
    Transcribing,
}

/// Progress: the step, its fraction when known, and the seconds left by
/// the estimate.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IsolationProgress {
    pub stage: IsolationStage,
    pub fraction: Option<f32>,
    pub remaining_secs: Option<f64>,
}

/// Seconds the whole isolation of `audio_secs` should take after the
/// download, from the separator's measured speed plus the rest of the
/// pipeline (about 15 % in the trial).
pub fn estimate_secs(audio_secs: f64, separator_secs_per_sec: f64) -> f64 {
    audio_secs * (separator_secs_per_sec * 1.15) + 10.0
}

/// The id of a request's result.
pub fn result_id(video_id: &str, start: f64, end: f64, separator_rev: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(
        format!(
            "{video_id}\0{:.2}\0{:.2}\0{separator_rev}\0{PIPELINE_VERSION}",
            start, end
        )
        .as_bytes(),
    );
    h.finalize()
        .iter()
        .take(12)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `id` is one of ours (hex, fixed length): never a path.
pub fn valid_id(id: &str) -> bool {
    id.len() == 24 && id.chars().all(|c| c.is_ascii_hexdigit())
}

/// `[start, end]` from a link and an optional range: the link's `t` (or 0)
/// and [`DEFAULT_SECS`] when no range is given.
pub fn default_range(url: &str, start: Option<f64>, end: Option<f64>) -> (f64, f64) {
    let t = start.unwrap_or_else(|| link_start(url).unwrap_or(0.0));
    let e = end.unwrap_or(t + DEFAULT_SECS);
    (t.max(0.0), e)
}

/// The `t` of a YouTube link (`t=47`, `t=47s`, `t=1m2s`, `start=`), seconds.
pub fn link_start(url: &str) -> Option<f64> {
    let q = url.split(['?', '#']).skip(1).collect::<Vec<_>>().join("&");
    for kv in q.split('&') {
        let (k, v) = kv.split_once('=')?;
        if k == "t" || k == "start" {
            let v = v.trim();
            if let Ok(n) = v.trim_end_matches('s').parse::<f64>() {
                return Some(n);
            }
            let (mut total, mut num) = (0.0, String::new());
            for c in v.chars() {
                if c.is_ascii_digit() {
                    num.push(c);
                } else {
                    let n: f64 = num.parse().ok()?;
                    num.clear();
                    total += n * match c {
                        'h' => 3600.0,
                        'm' => 60.0,
                        's' => 1.0,
                        _ => return None,
                    };
                }
            }
            if !num.is_empty() {
                total += num.parse::<f64>().ok()?;
            }
            return Some(total);
        }
    }
    None
}

/// The folder of result `id` (in the download memory).
pub fn cache_dir(root: &Path, id: &str) -> PathBuf {
    root.join(crate::downloads::DIR)
        .join(crate::downloads::ISOLATION_DIR)
        .join(id)
}

/// The cached result `id`, if it is there and of this pipeline's version.
pub fn load_cached(root: &Path, id: &str) -> Option<IsolationResult> {
    if !valid_id(id) {
        return None;
    }
    let dir = cache_dir(root, id);
    let r: IsolationResult =
        serde_json::from_slice(&std::fs::read(dir.join("result.json")).ok()?).ok()?;
    let files_ok = [r.original_file.as_str(), r.vocals_file.as_str()]
        .into_iter()
        .chain(
            r.voices
                .iter()
                .flat_map(|v| [v.excerpt.file.as_str(), v.reference.file.as_str()]),
        )
        .chain(r.voices.iter().filter_map(|v| {
            v.edit
                .as_ref()
                .and_then(|e| e.versions.last())
                .map(|x| x.clip.file.as_str())
        }))
        .all(|f| dir.join(f).is_file());
    (r.version == PIPELINE_VERSION && r.id == id && files_ok).then_some(r)
}

/// A file of result `id` by its name (from the result itself: never a
/// path a caller made up).
pub fn cached_file(root: &Path, id: &str, file: &str) -> Option<PathBuf> {
    let ok = valid_id(id)
        && !file.is_empty()
        && file
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
        && !file.starts_with('.');
    ok.then(|| cache_dir(root, id).join(file))
        .filter(|p| p.is_file())
}

/// Removes stored results older than `max_age` (`None`: all of them),
/// outside the download memory's records: for the trial example only.
/// Returns how many were removed. Blocking.
pub fn sweep_cache(root: &Path, max_age: Option<std::time::Duration>) -> usize {
    let dir = root
        .join(crate::downloads::DIR)
        .join(crate::downloads::ISOLATION_DIR);
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return 0;
    };
    let mut n = 0;
    for e in rd.flatten() {
        let old = match max_age {
            None => true,
            Some(age) => e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_none_or(|el| el > age),
        };
        if old && std::fs::remove_dir_all(e.path()).is_ok() {
            n += 1;
        }
    }
    n
}

pub(crate) fn restrict(path: &Path, dir: bool) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if dir { 0o700 } else { 0o600 };
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = (path, dir);
}

/// Writes 16-bit PCM (after the peak limit to -1 dBFS), owner-only.
pub(crate) fn write_wav(path: &Path, x: &[f32], rate: u32, channels: u16) -> Result<()> {
    let mut y = x.to_vec();
    diarise::limit_peak(&mut y);
    let spec = hound::WavSpec {
        channels,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let tmp = path.with_extension("tmp");
    {
        let mut w = hound::WavWriter::create(&tmp, spec)
            .map_err(|e| EngineError::Internal(format!("wav: {e}")))?;
        for s in &y {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)
                .map_err(|e| EngineError::Internal(format!("wav: {e}")))?;
        }
        w.finalize()
            .map_err(|e| EngineError::Internal(format!("wav: {e}")))?;
    }
    restrict(&tmp, false);
    std::fs::rename(&tmp, path).map_err(|e| EngineError::io(path, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_range_comes_from_the_link() {
        assert_eq!(link_start("https://youtu.be/LtzgAqzXAM8?t=47"), Some(47.0));
        assert_eq!(
            link_start("https://www.youtube.com/watch?v=x&t=1m2s"),
            Some(62.0)
        );
        assert_eq!(link_start("https://youtu.be/x?t=47s&si=a"), Some(47.0));
        assert_eq!(link_start("https://youtu.be/x"), None);
        assert_eq!(
            default_range("https://youtu.be/x?t=47", None, None),
            (47.0, 167.0)
        );
        assert_eq!(
            default_range("https://youtu.be/x", Some(10.0), Some(40.0)),
            (10.0, 40.0)
        );
        assert_eq!(
            default_range("https://youtu.be/x", None, None),
            (0.0, 120.0)
        );
    }

    #[test]
    fn ids_are_stable_and_never_paths() {
        let a = result_id("LtzgAqzXAM8", 47.0, 167.0, "rev");
        assert_eq!(a, result_id("LtzgAqzXAM8", 47.0, 167.0, "rev"));
        assert_ne!(a, result_id("LtzgAqzXAM8", 47.0, 168.0, "rev"));
        assert!(valid_id(&a));
        assert!(!valid_id("../etc"));
        let tmp = tempfile::tempdir().unwrap();
        assert!(cached_file(tmp.path(), &a, "../x").is_none());
        assert!(cached_file(tmp.path(), "..", "voice-1.wav").is_none());
    }

    #[test]
    fn a_voice_is_edited_undone_and_restored_in_its_result() {
        use crate::edit::{EditError, EditOp};
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let id = "abcdefabcdefabcdefabcdef";
        let d = cache_dir(root, id);
        std::fs::create_dir_all(&d).unwrap();
        let rate = 16_000u32;
        // 2 s + 0.25 s of silence + 3 s, as the pipeline joins them.
        let x: Vec<f32> = (0..(5.25 * rate as f64) as usize)
            .map(|i| 0.3 * ((i as f32) * 0.02).sin())
            .collect();
        for f in ["original.wav", "vocals.wav", "voice-1-excerpt.wav"] {
            write_wav(&d.join(f), &x[..1000], rate, 1).unwrap();
        }
        write_wav(&d.join("voice-1-reference.wav"), &x, rate, 1).unwrap();
        let clip = |file: &str, secs: f32, ranges: Vec<(f64, f64)>| IsolatedClip {
            file: file.into(),
            secs,
            ranges,
            transcript: Some("Bonjour.".into()),
        };
        let r = IsolationResult {
            id: id.into(),
            version: PIPELINE_VERSION,
            video: IsolatedVideo {
                url: "https://www.youtube.com/watch?v=LtzgAqzXAM8".into(),
                video_id: "LtzgAqzXAM8".into(),
                title: None,
                start_secs: 47.0,
                end_secs: 167.0,
            },
            method: IsolationMethod {
                separator: "s".into(),
                separator_revision: "r".into(),
                diarisation: METHOD_WINDOWS.into(),
            },
            duration_secs: 120.0,
            original_file: "original.wav".into(),
            vocals_file: "vocals.wav".into(),
            voices: vec![IsolatedVoice {
                number: 1,
                speech_secs: 5.0,
                ranges: vec![(53.7, 55.7), (61.1, 64.1)],
                words: 12,
                pitch_hz: None,
                pitch_hint: None,
                excerpt: clip("voice-1-excerpt.wav", 0.1, vec![(53.7, 55.7)]),
                reference: clip(
                    "voice-1-reference.wav",
                    5.25,
                    vec![(53.7, 55.7), (61.1, 64.1)],
                ),
                edit: None,
            }],
            discarded: Vec::new(),
            sortformer_speakers: None,
            overlap_secs: None,
            timings: IsolationTimings::default(),
            created_ms: 0,
        };
        save_result(root, &r).unwrap();
        let before = std::fs::read(d.join("voice-1-reference.wav")).unwrap();
        // "Enlève les 2 dernières secondes": 3.25 s, the second piece cut.
        let r = edit_voice(root, id, 1, VoiceEdit::Apply(EditOp::TrimEnd { secs: 2.0 })).unwrap();
        let c = r.voices[0].current_reference();
        assert!(c.edited && (c.secs - 3.25).abs() < 1e-9, "{c:?}");
        assert_eq!(c.ranges, vec![(53.7, 55.7), (61.1, 62.1)]);
        assert_eq!(c.transcript, None);
        assert!((c.speech_secs - 3.0).abs() < 1e-6);
        // Kept with the result: reopened from the download memory as is.
        assert_eq!(load_cached(root, id).unwrap(), r);
        let r = edit_voice(
            root,
            id,
            1,
            VoiceEdit::Apply(EditOp::TrimStart { secs: 1.0 }),
        )
        .unwrap();
        assert!((r.voices[0].current_reference().secs - 2.25).abs() < 1e-9);
        let r = edit_voice(root, id, 1, VoiceEdit::Undo).unwrap();
        assert!((r.voices[0].current_reference().secs - 3.25).abs() < 1e-9);
        let r = edit_voice(root, id, 1, VoiceEdit::Restore).unwrap();
        assert!(!r.voices[0].edited());
        assert_eq!(
            r.voices[0].current_reference().transcript.as_deref(),
            Some("Bonjour.")
        );
        assert!(matches!(
            edit_voice(root, id, 1, VoiceEdit::Undo),
            Err(EngineError::Edit(EditError::NothingToUndo))
        ));
        // Empty: refused, nothing changed.
        assert!(matches!(
            edit_voice(root, id, 1, VoiceEdit::Apply(EditOp::TrimEnd { secs: 6.0 })),
            Err(EngineError::Edit(EditError::Empty { .. }))
        ));
        assert!(!load_cached(root, id).unwrap().voices[0].edited());
        // The original reference was never written.
        assert_eq!(
            std::fs::read(d.join("voice-1-reference.wav")).unwrap(),
            before
        );
        let names: Vec<String> = std::fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".e"))
            .collect();
        assert!(names.is_empty(), "{names:?}");
    }

    #[test]
    fn the_sweep_removes_old_results_only_and_files_are_private() {
        let tmp = tempfile::tempdir().unwrap();
        let d = cache_dir(tmp.path(), "aaaaaaaaaaaaaaaaaaaaaaaa");
        std::fs::create_dir_all(&d).unwrap();
        write_wav(&d.join("a.wav"), &[0.5, 1.5, -2.0], 16_000, 1).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(d.join("a.wav"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(m & 0o777, 0o600);
        }
        let peak = hound::WavReader::open(d.join("a.wav"))
            .unwrap()
            .samples::<i16>()
            .map(|s| s.unwrap().unsigned_abs())
            .max()
            .unwrap();
        assert!(peak <= 29_200, "limited to -1 dBFS: {peak}");
        assert_eq!(
            sweep_cache(tmp.path(), Some(std::time::Duration::from_secs(3600))),
            0
        );
        assert_eq!(sweep_cache(tmp.path(), None), 1);
        assert!(!d.exists());
    }
}
