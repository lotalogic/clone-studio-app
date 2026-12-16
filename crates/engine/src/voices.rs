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

//! Voice store: one folder per cloned voice, `<root>/voices/<id>/` holding the
//! model's profile (`voice.pt` for OmniVoice, `voice.npy` for ZONOS3-Mini,
//! see [`ModelId::profile_file`]) and its metadata (`voice.json`).
//!
//! A voice is created in a hidden staging folder and renamed into place only
//! once both files are written, so a crash mid-creation never leaves a voice
//! that `list` would return. Re-cloning a voice in place builds the new
//! profile in a staging folder too, and swaps it in only once it is complete
//! (see [`VoiceStore::replace`]). Folders the store does not recognise (no valid
//! `voice.json`, no profile, id not matching the folder) are ignored.

use crate::error::{EngineError, Result};
use crate::media::parse_youtube_url;
use crate::registry::ModelId;
use serde::{Deserialize, Deserializer, Serialize};
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// OmniVoice's profile; the legacy language-keyed voices use it.
pub const PROFILE_FILE: &str = "voice.pt";
pub const META_FILE: &str = "voice.json";
/// Longest accepted voice name, in characters (after trimming).
pub const MAX_VOICE_NAME_CHARS: usize = 80;
pub(crate) const STAGING_PREFIX: &str = ".staging-";
/// Staging folders older than this are leftovers of a crash.
const STALE_STAGING: Duration = Duration::from_secs(3600);

/// Longest video title kept with a voice, in characters.
const MAX_TITLE_CHARS: usize = 300;

/// A cloned voice, as stored in `voice.json` and returned to the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceMeta {
    /// Engine-generated, filesystem-safe, unique; also the folder name.
    pub id: String,
    /// User-given display name (not necessarily unique).
    pub name: String,
    /// Language id used when generating with this voice ("fr").
    pub language: String,
    /// The model that created the voice and speaks with it. Absent from
    /// voices saved before models existed: those are OmniVoice voices.
    #[serde(default)]
    pub model: ModelId,
    /// Transcript of the reference recording, as stored in the profile.
    /// Empty for a model that clones without one.
    pub ref_text: String,
    /// Where the transcript came from.
    pub ref_text_source: RefTextSource,
    pub created_unix: u64,
    pub engine: String,
    /// The video or file range the reference was taken from, so that it
    /// can be edited later. Absent for a recorded reference and for voices
    /// saved before sources existed. Sources saved before files existed have
    /// no `kind`: they are videos.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_source"
    )]
    pub source: Option<ReferenceSource>,
    /// The reference was cleaned (music and noise removed) before cloning,
    /// and how. Absent when the original audio was used.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_cleaning"
    )]
    pub cleaning: Option<crate::clean::CleaningRecord>,
    /// ZONOS3-Mini's prompt conditions, measured on the reference when the
    /// voice was cloned (see `zonos::conditions`). Absent for OmniVoice
    /// voices and for ZONOS voices cloned before measurements existed: those
    /// keep every condition unknown.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_conditions"
    )]
    pub conditions: Option<crate::zonos::conditions::ReferenceConditions>,
    /// Per-voice tuning (`tuning.rs`): absent = speaks as cloned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tuning: Option<crate::tuning::VoiceTuning>,
    /// The reference's loudness as taken and the gain it got at clone time
    /// (`loudness`). Absent for voices cloned before, and for voices made
    /// without audio (default, preset).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_level: Option<crate::loudness::ReferenceLevel>,
    /// The voice's output gain, measured on speech it generated
    /// (`loudness`). Absent until measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_level: Option<crate::loudness::OutputLevel>,
    /// Wall-clock seconds the engine took to make this voice's profile
    /// (the clone or the latest re-clone). Absent for voices made before
    /// it was measured, and for ready-made voices adopted as they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone_secs: Option<f64>,
    /// The recording it was made from was not kept, by the user's choice
    /// (unticked at clone time, or deleted later): it cannot be made again
    /// with another model.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub original_dropped: bool,
    /// The reference audio as it was taken, kept in the voice's folder so
    /// that the voice can be made again with another model
    /// (`Engine::clone_from_original`). Absent for voices cloned before it
    /// was kept and for voices made without a recording (designed, preset,
    /// default).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_original"
    )]
    pub original: Option<KeptOriginal>,
}

/// The original recording kept with a voice (`original.wav`, and
/// `cleaned.wav` when the cleaned version is the one that was cloned).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptOriginal {
    /// Seconds of audio in `original.wav`.
    pub secs: f64,
    /// Its sample rate (the take's own; nothing was resampled).
    pub rate: u32,
    /// Which version was cloned. With `cleaned`, `cleaned.wav` is kept too.
    pub used: OriginalVersion,
    /// The transcript that goes with the audio, when there was one (checked
    /// by the user, or the speech-to-text model's), before the end was cut
    /// to a pause for a model that continues from its reference.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_source: Option<RefTextSource>,
    pub saved_unix: u64,
    /// The voices made from the same recording share it (the id of the
    /// first one made from it): the same person's take, several models.
    /// Empty in files written before it existed: the voice's own id.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
}

/// `used` of [`KeptOriginal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OriginalVersion {
    Original,
    Cleaned,
}

/// The audio as taken, in a voice's folder.
pub const ORIGINAL_FILE: &str = "original.wav";
/// The cleaned version that was cloned, beside [`ORIGINAL_FILE`].
pub const CLEANED_FILE: &str = "cleaned.wav";

fn lenient_original<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<KeptOriginal>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).ok())
}

/// Where a voice's reference came from: `source` in `voice.json`,
/// `ReferenceSource` in api.ts. Tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ReferenceSource {
    Video(VideoSource),
    File(FileSource),
    /// A ready-made voice (`design.rs`): written by the engine only, when
    /// it adopts a preview it generated.
    Designed(crate::design::DesignedSource),
    /// A ready-made voice of its model: nobody was cloned.
    Preset(PresetSource),
    /// A ZONOS3-Mini default voice shipped with the app
    /// (`default_voices.rs`): its embedding copied, nothing recorded or
    /// cloned by the app. Written by the engine only.
    Default(DefaultSource),
}

/// A voice made from one of the default voices shipped with the app
/// (`source.kind = "default"`): which one, and the credit its licence asks
/// for, kept with the voice so the Voices list can show it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultSource {
    /// The shipped voice's id ("default-fr-f").
    pub id: String,
    pub language: String,
    /// "female" or "male".
    pub gender: String,
    /// "CC BY 4.0", "CC0 1.0".
    pub licence: String,
    pub licence_url: String,
    pub attribution: String,
    /// Where the recording the embedding was computed from is published.
    pub url: String,
}

/// A voice that is one of its model's preset voices (`source.kind =
/// "preset"`): no recording, no consent, the profile only names the
/// preset. Kept as a source kind so that ready-made voices of every kind
/// (presets, designed voices) can be listed together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetSource {
    /// The model's id ("kokoro").
    pub model: String,
    /// Upstream's preset id ("ff_siwis").
    pub preset: String,
    /// Its display name in the manifest ("Siwis").
    pub preset_name: String,
}

impl ReferenceSource {
    /// Validates a source that came from the UI (see each kind's `checked`).
    /// A designed source never comes from outside: only
    /// `Engine::adopt_designed_voice` records one, so that no recording can
    /// be passed off as a synthetic voice (which needs no consent).
    pub fn checked(self) -> Result<Self> {
        Ok(match self {
            Self::Video(v) => Self::Video(v.checked()?),
            Self::File(f) => Self::File(f.checked()?),
            Self::Designed(_) | Self::Preset(_) | Self::Default(_) => {
                return Err(EngineError::InvalidReference(
                    "a ready-made voice can only be added from its preview".into(),
                ));
            }
        })
    }

    /// The range of the video or file; `None` for a designed voice.
    pub fn range(&self) -> Option<(f64, f64)> {
        match self {
            Self::Video(v) => Some((v.start_secs, v.end_secs)),
            Self::File(f) => Some((f.start_secs, f.end_secs)),
            Self::Designed(_) | Self::Preset(_) | Self::Default(_) => None,
        }
    }
}

impl From<VideoSource> for ReferenceSource {
    fn from(v: VideoSource) -> Self {
        Self::Video(v)
    }
}

impl From<FileSource> for ReferenceSource {
    fn from(f: FileSource) -> Self {
        Self::File(f)
    }
}

/// A range of one of the user's own files: `FileSource` in api.ts. Only the
/// path and what tells the file apart are kept; the file itself is never
/// copied (only the range taken, as the voice's `original.wav`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSource {
    /// Absolute path, as the user picked it.
    pub path: String,
    /// Its last component, for display.
    pub file_name: String,
    /// Size and modification time (Unix ms) when it was imported: either
    /// changing means the file is not the one the voice came from.
    pub size_bytes: u64,
    pub modified_ms: u64,
    pub start_secs: f64,
    pub end_secs: f64,
}

/// `FileStatus` in api.ts: whether a file source can be edited again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FileStatus {
    /// Same size and modification time as at import.
    Unchanged,
    /// The file exists but is not the same any more.
    Changed,
    /// No regular file at that path (moved, renamed, deleted, unmounted).
    Missing,
}

/// The longest path kept with a voice, in bytes.
const MAX_PATH_BYTES: usize = 4096;

impl FileSource {
    /// The source of `[start, end]` of the file at `path` as it is now.
    /// Blocking (reads its metadata).
    pub fn new(path: &Path, start_secs: f64, end_secs: f64) -> Result<Self> {
        let stamp = crate::media::file_stamp(path)?;
        Self {
            path: path.to_string_lossy().into_owned(),
            file_name: String::new(),
            size_bytes: stamp.size_bytes,
            modified_ms: stamp.modified_ms,
            start_secs,
            end_secs,
        }
        .checked()
    }

    /// Validates a source that came from the UI: an absolute path without
    /// control characters, a valid range. The file name is recomputed from
    /// the path. The file need not exist (it may have been moved since).
    pub fn checked(mut self) -> Result<Self> {
        let bad = |why: &str| EngineError::InvalidReference(format!("the file source {why}"));
        if self.path.is_empty() || self.path.len() > MAX_PATH_BYTES {
            return Err(bad("has no usable path"));
        }
        if self.path.chars().any(char::is_control) {
            return Err(bad("path contains control characters"));
        }
        let path = Path::new(&self.path);
        if !path.is_absolute() {
            return Err(bad("path is not absolute"));
        }
        self.file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or_else(|| bad("path names no file"))?;
        let (s, e) = (self.start_secs, self.end_secs);
        if !(s.is_finite() && e.is_finite() && s >= 0.0 && e > s) {
            return Err(EngineError::InvalidRange(format!(
                "The range {s} s to {e} s of the file is not valid."
            )));
        }
        Ok(self)
    }

    /// Whether the file is still the one imported. Blocking.
    pub fn status(&self) -> FileStatus {
        match crate::media::file_stamp(Path::new(&self.path)) {
            Ok(st) if st.size_bytes == self.size_bytes && st.modified_ms == self.modified_ms => {
                FileStatus::Unchanged
            }
            Ok(_) => FileStatus::Changed,
            Err(_) => FileStatus::Missing,
        }
    }
}

/// Where a voice's reference came from when it was a range of a video or
/// audio link: `source` in `voice.json`, `VideoSource` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoSource {
    /// What the import used: YouTube's canonical watch link rebuilt from
    /// the id, else the link as normalised (`media::parse_media_link`).
    pub url: String,
    /// The item's id on its site.
    pub video_id: String,
    /// yt-dlp's extractor (`youtube` when absent: sources written before
    /// other sites were accepted).
    #[serde(
        default = "youtube_extractor",
        skip_serializing_if = "is_youtube_extractor"
    )]
    pub extractor: String,
    /// As yt-dlp reported it, when it did.
    pub title: Option<String>,
    /// The range the user chose; the reference is that range, whole. For
    /// a voice isolated from the video: the range the voices were isolated
    /// from (the reference is `ranges`).
    pub start_secs: f64,
    pub end_secs: f64,
    /// A voice isolated from the video (`isolate`): the pieces of that voice
    /// the reference joins, in seconds of the video. Empty for an ordinary
    /// excerpt (the reference is the range).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ranges: Vec<(f64, f64)>,
    /// How the voice was isolated: the separator and its revision, the
    /// diarisation method.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolation: Option<crate::isolate::IsolationMethod>,
}

fn youtube_extractor() -> String {
    crate::media::url_youtube().to_string()
}

fn is_youtube_extractor(e: &String) -> bool {
    e == crate::media::url_youtube()
}

impl VideoSource {
    /// From a YouTube link (its id read from the link); the link is stored
    /// canonical. Another site's link needs its key: [`VideoSource::for_item`].
    pub fn new(url: &str, start_secs: f64, end_secs: f64, title: Option<String>) -> Result<Self> {
        let id = parse_youtube_url(url)?;
        Self::for_item(
            url,
            &crate::media::MediaKey::youtube(&id),
            start_secs,
            end_secs,
            title,
        )
    }

    /// From a link the importer accepted and the item's key yt-dlp gave.
    pub fn for_item(
        url: &str,
        key: &crate::media::MediaKey,
        start_secs: f64,
        end_secs: f64,
        title: Option<String>,
    ) -> Result<Self> {
        Self {
            url: url.to_string(),
            video_id: key.id().to_string(),
            extractor: key.extractor().to_string(),
            title,
            start_secs,
            end_secs,
            ranges: Vec::new(),
            isolation: None,
        }
        .checked()
    }

    /// A voice isolated from the video: the range processed, the pieces the
    /// reference joins and the method.
    pub fn isolated(
        url: &str,
        key: &crate::media::MediaKey,
        start_secs: f64,
        end_secs: f64,
        title: Option<String>,
        ranges: Vec<(f64, f64)>,
        method: crate::isolate::IsolationMethod,
    ) -> Result<Self> {
        let mut v = Self::for_item(url, key, start_secs, end_secs, title)?;
        v.ranges = ranges;
        v.isolation = Some(method);
        v.checked()
    }

    /// The item's key.
    pub fn media_key(&self) -> Option<crate::media::MediaKey> {
        crate::media::MediaKey::new(&self.extractor, &self.video_id)
    }

    /// Validates a source that came from the UI: a YouTube link whose id is
    /// `video_id` (made canonical), or another site's link the importer
    /// accepts with a usable extractor and id (normalised); a range inside
    /// the video's possible bounds, a sane title (trimmed; blank becomes
    /// `None`).
    pub fn checked(mut self) -> Result<Self> {
        let key = self.media_key().ok_or(EngineError::InvalidVideoUrl)?;
        if let Some(id) = key.youtube_id() {
            if parse_youtube_url(&self.url)? != id {
                return Err(EngineError::InvalidVideoUrl);
            }
            self.url = id.canonical_url();
        } else {
            match crate::media::parse_media_link(&self.url)? {
                crate::media::MediaLink::Other(u) => self.url = u.to_string(),
                // A YouTube link named with another extractor's key.
                crate::media::MediaLink::YouTube(_) => return Err(EngineError::InvalidVideoUrl),
            }
        }
        self.extractor = key.extractor().to_string();
        self.video_id = key.id().to_string();
        let (s, e) = (self.start_secs, self.end_secs);
        if !(s.is_finite() && e.is_finite() && s >= 0.0 && e > s) {
            return Err(EngineError::InvalidRange(format!(
                "The range {s} s to {e} s of the video is not valid."
            )));
        }
        for (a, b) in &self.ranges {
            if !(a.is_finite() && b.is_finite() && *a >= 0.0 && b > a) {
                return Err(EngineError::InvalidRange(format!(
                    "The piece {a} s to {b} s of the video is not valid."
                )));
            }
        }
        if self.ranges.len() > 64 {
            return Err(EngineError::InvalidRange("Too many pieces.".into()));
        }
        self.title = self
            .title
            .map(|t| {
                t.chars()
                    .filter(|c| !c.is_control())
                    .take(MAX_TITLE_CHARS)
                    .collect::<String>()
                    .trim()
                    .to_string()
            })
            .filter(|t| !t.is_empty());
        Ok(self)
    }
}

/// A source this version cannot read (a newer version's shape) loads as no
/// source rather than hiding the whole voice. A source without `kind` was
/// written before file sources existed: a video.
fn lenient_source<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<ReferenceSource>, D::Error> {
    let mut value = serde_json::Value::deserialize(d)?;
    if let Some(obj) = value.as_object_mut()
        && !obj.contains_key("kind")
        && obj.contains_key("videoId")
    {
        obj.insert("kind".into(), "video".into());
    }
    Ok(serde_json::from_value(value).ok())
}

fn lenient_cleaning<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<crate::clean::CleaningRecord>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).ok())
}

fn lenient_conditions<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<crate::zonos::conditions::ReferenceConditions>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).ok())
}

/// Where a voice's reference transcript came from: `refTextSource` in
/// `voice.json`. Stored as a plain string so that a value this version does
/// not know (written by a newer one) still loads, and survives a rename.
///
/// Voices created before `confirmed` existed say `script` even when the user
/// typed or corrected the transcript; nothing on disk tells them apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum RefTextSource {
    /// `"whisper"`: Whisper's transcription of the take, used without review
    /// (the user read the suggested script).
    Whisper,
    /// `"script"`: the script the user was asked to read, because Whisper
    /// failed or heard nothing.
    Script,
    /// `"confirmed"`: a transcript supplied by the caller as what was said.
    /// In the app, Whisper's text checked and possibly corrected by the user
    /// (free speech, video import).
    Confirmed,
    /// `"none"`: no transcript; the model clones from the audio alone.
    None,
    /// `"designed"`: the sentence the engine had a designed voice say.
    Designed,
    /// Any other stored value, kept verbatim.
    Other(String),
}

impl RefTextSource {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Whisper => "whisper",
            Self::Script => "script",
            Self::Confirmed => "confirmed",
            Self::None => "none",
            Self::Designed => "designed",
            Self::Other(s) => s,
        }
    }

    /// For logs: "transcript {describe()}".
    pub fn describe(&self) -> String {
        match self {
            Self::Whisper => "from Whisper (not reviewed)".into(),
            Self::Script => "from the script (Whisper heard nothing usable)".into(),
            Self::Confirmed => "confirmed by the user".into(),
            Self::None => "not used by the model".into(),
            Self::Designed => "the sentence of the designed voice".into(),
            Self::Other(s) => format!("from {s:?}"),
        }
    }
}

impl From<String> for RefTextSource {
    fn from(s: String) -> Self {
        match s.as_str() {
            "whisper" => Self::Whisper,
            "script" => Self::Script,
            "confirmed" => Self::Confirmed,
            "none" => Self::None,
            "designed" => Self::Designed,
            _ => Self::Other(s),
        }
    }
}

impl From<RefTextSource> for String {
    fn from(s: RefTextSource) -> Self {
        match s {
            RefTextSource::Other(s) => s,
            s => s.as_str().to_string(),
        }
    }
}

impl std::fmt::Display for RefTextSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Trims `name` and checks it: non-empty, at most [`MAX_VOICE_NAME_CHARS`]
/// characters, no control characters. Any other Unicode is fine.
pub fn normalize_voice_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(EngineError::InvalidVoiceName(
            "the name is empty".to_string(),
        ));
    }
    if name.chars().count() > MAX_VOICE_NAME_CHARS {
        return Err(EngineError::InvalidVoiceName(format!(
            "the name is longer than {MAX_VOICE_NAME_CHARS} characters"
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(EngineError::InvalidVoiceName(
            "the name contains control characters".to_string(),
        ));
    }
    Ok(name.to_string())
}

/// What two voice names are compared by: case, accents, punctuation and
/// spacing do not count (`cs_lang::fold`). A name with no letter or digit
/// at all (emoji only) is compared by its trimmed lower-case form.
pub fn voice_name_key(name: &str) -> String {
    let folded = cs_lang::fold(name);
    if folded.trim().is_empty() {
        name.trim().to_lowercase()
    } else {
        folded
    }
}

/// The name a voice is shown and grouped under: its stored name without
/// the " (<its own model's name>)" that voices made with several models
/// were given before the model became the sub-section of the name.
/// Anything else in parentheses stays.
pub fn base_voice_name(name: &str, model: ModelId) -> &str {
    let t = name.trim();
    let Some(open) = t.rfind(" (") else {
        return t;
    };
    let Some(inner) = t[open + 2..].strip_suffix(')') else {
        return t;
    };
    let base = t[..open].trim_end();
    if !base.is_empty() && voice_name_key(inner) == voice_name_key(model.display_name()) {
        base
    } else {
        t
    }
}

/// The voices among `voices` that a voice named `name` made with one of
/// `models` would collide with: same name (by [`voice_name_key`]) and same
/// model. `except`: a voice that does not count (the one being renamed).
pub fn name_conflicts<'a>(
    voices: &'a [VoiceMeta],
    name: &str,
    models: &[ModelId],
    except: &[&str],
) -> Vec<&'a VoiceMeta> {
    let key = voice_name_key(name);
    voices
        .iter()
        .filter(|v| {
            models.contains(&v.model)
                && !except.contains(&v.id.as_str())
                && voice_name_key(&v.name) == key
        })
        .collect()
}

/// Ids (and legacy language ids) become folder names: keep them boring.
pub(crate) fn checked_id(id: &str) -> Result<&str> {
    let ok = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(id)
    } else {
        Err(EngineError::VoiceNotFound(id.to_string()))
    }
}

/// 12 hex digits of milliseconds then 8 random hex digits: unique, sortable
/// by creation time, and safe as a folder name on every OS.
fn new_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    // Ids sort by creation order, so two ids made within the same millisecond
    // must not share their time prefix (the random suffix would decide the
    // order): each id takes a millisecond strictly after the previous one.
    static LAST_MS: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let now_ms = now.as_millis() as u64;
    // `fetch_update` rather than its newer name `try_update`, stable only
    // from Rust 1.95: the project builds with 1.91 and later (AGENTS.md).
    #[allow(deprecated)]
    let ms = LAST_MS
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |last| {
            Some(now_ms.max(last + 1))
        })
        .map_or(now_ms, |last| now_ms.max(last + 1));
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(now.as_nanos());
    h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    h.write_u32(std::process::id());
    format!("{:012x}{:08x}", ms & 0xffff_ffff_ffff, h.finish() as u32)
}

/// A group id for voices made from a new recording that took the place of
/// an existing voice (its own id is not new): unique like a voice id.
pub(crate) fn new_group_id() -> String {
    new_id()
}

pub(crate) fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// A voice being created: the engine writes the profile into `dir`, then
/// [`VoiceStore::commit`] moves it into place.
#[derive(Debug)]
pub(crate) struct Staging {
    pub id: String,
    pub dir: PathBuf,
}

impl Staging {
    pub fn profile_path(&self, model: ModelId) -> PathBuf {
        self.dir.join(model.profile_file())
    }
}

/// The kept audio of a voice: where its files are.
#[derive(Debug, Clone, PartialEq)]
pub struct OriginalAudio {
    pub record: KeptOriginal,
    /// `original.wav`: the audio as taken.
    pub original: PathBuf,
    /// `cleaned.wav`, when the cleaned version was cloned.
    pub cleaned: Option<PathBuf>,
}

impl OriginalAudio {
    /// The version that was cloned.
    pub fn used(&self) -> &Path {
        match (&self.record.used, &self.cleaned) {
            (OriginalVersion::Cleaned, Some(c)) => c,
            _ => &self.original,
        }
    }
}

/// Copies `from` to `to` readable by the user only (the recording of a
/// person's voice). Blocking.
pub(crate) fn copy_private(from: &Path, to: &Path) -> Result<()> {
    std::fs::copy(from, to).map_err(|e| EngineError::io(to, e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| EngineError::io(to, e))?;
    }
    Ok(())
}

/// Seconds and rate of a WAV file, from its header. Blocking.
pub(crate) fn wav_length(path: &Path) -> Result<(f64, u32)> {
    let r = hound::WavReader::open(path)
        .map_err(|e| EngineError::InvalidReference(format!("the reference is not a WAV: {e}")))?;
    let spec = r.spec();
    if spec.sample_rate == 0 || spec.channels == 0 {
        return Err(EngineError::InvalidReference(
            "the reference has no sample rate".into(),
        ));
    }
    let frames = r.duration() as f64;
    Ok((frames / f64::from(spec.sample_rate), spec.sample_rate))
}

pub struct VoiceStore {
    dir: PathBuf,
    /// Serialises the read-modify-write of `voice.json` (rename, re-clone),
    /// so that renaming a voice while it is re-cloned loses neither change.
    meta_lock: tokio::sync::Mutex<()>,
}

impl VoiceStore {
    /// `dir` is `<root>/voices`.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            meta_lock: tokio::sync::Mutex::new(()),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `<dir>/<id>/<model's profile file>` (whether or not it exists).
    pub fn profile_path(&self, id: &str, model: ModelId) -> Result<PathBuf> {
        Ok(self.dir.join(checked_id(id)?).join(model.profile_file()))
    }

    /// Every valid voice, newest first. Blocking (directory scan).
    pub fn list_blocking(&self) -> Vec<VoiceMeta> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut out: Vec<VoiceMeta> = rd
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                if name.starts_with('.') || checked_id(&name).is_err() {
                    return None;
                }
                read_valid(&e.path(), &name)
            })
            .collect();
        out.sort_by(|a, b| {
            b.created_unix
                .cmp(&a.created_unix)
                .then_with(|| b.id.cmp(&a.id))
        });
        out
    }

    pub async fn list(&self) -> Vec<VoiceMeta> {
        let store = VoiceStore::new(self.dir.clone());
        tokio::task::spawn_blocking(move || store.list_blocking())
            .await
            .unwrap_or_default()
    }

    /// The voice `id` if it exists and is valid.
    pub async fn get(&self, id: &str) -> Option<VoiceMeta> {
        let id = checked_id(id).ok()?.to_string();
        let dir = self.dir.join(&id);
        tokio::task::spawn_blocking(move || read_valid(&dir, &id))
            .await
            .ok()
            .flatten()
    }

    /// Changes the display name. `VoiceNotFound` if there is no such voice.
    pub async fn rename(&self, id: &str, name: &str) -> Result<VoiceMeta> {
        self.rename_all(&[id], name)
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| EngineError::VoiceNotFound(id.to_string()))
    }

    /// Renames every voice of `ids` to `name` (a whole name section), all
    /// or nothing: `VoiceNameTaken` when another voice already has that
    /// name with the model of one of them (two voices of one name and one
    /// model would be the same line), `VoiceNotFound` when one is gone.
    pub async fn rename_all(&self, ids: &[&str], name: &str) -> Result<Vec<VoiceMeta>> {
        let name = normalize_voice_name(name)?;
        let _lock = self.meta_lock.lock().await;
        let mut metas = Vec::with_capacity(ids.len());
        for id in ids {
            metas.push(
                self.get(id)
                    .await
                    .ok_or_else(|| EngineError::VoiceNotFound(id.to_string()))?,
            );
        }
        let models: Vec<ModelId> = metas.iter().map(|m| m.model).collect();
        // Two of the renamed voices with one model would collide too.
        for (i, m) in models.iter().enumerate() {
            if models[..i].contains(m) {
                return Err(EngineError::VoiceNameTaken { name, model: *m });
            }
        }
        let all = self.list().await;
        if let Some(c) = name_conflicts(&all, &name, &models, ids).first() {
            return Err(EngineError::VoiceNameTaken {
                name,
                model: c.model,
            });
        }
        for meta in &mut metas {
            meta.name = name.clone();
            write_meta(&self.dir.join(&meta.id), meta).await?;
        }
        Ok(metas)
    }

    /// Changes the voice's tuning (`tuning.rs`): `patch` checked against the
    /// parameters of its model, all or nothing. Only `voice.json` changes:
    /// the reference and the profile are not touched.
    pub async fn set_tuning(
        &self,
        id: &str,
        patch: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<VoiceMeta> {
        let _lock = self.meta_lock.lock().await;
        let mut meta = self
            .get(id)
            .await
            .ok_or_else(|| EngineError::VoiceNotFound(id.to_string()))?;
        meta.tuning = crate::tuning::apply_patch(meta.model, meta.tuning, patch)
            .map_err(EngineError::InvalidTuning)?;
        write_meta(&self.dir.join(&meta.id), &meta).await?;
        Ok(meta)
    }

    /// Stores the voice's measured output gain (`loudness`).
    pub async fn set_output_level(
        &self,
        id: &str,
        level: Option<crate::loudness::OutputLevel>,
    ) -> Result<VoiceMeta> {
        let _lock = self.meta_lock.lock().await;
        let mut meta = self
            .get(id)
            .await
            .ok_or_else(|| EngineError::VoiceNotFound(id.to_string()))?;
        meta.output_level = level;
        write_meta(&self.dir.join(&meta.id), &meta).await?;
        Ok(meta)
    }

    /// Deletes the voice; succeeds if it does not exist.
    pub async fn delete(&self, id: &str) -> Result<()> {
        let dir = self.dir.join(checked_id(id)?);
        match tokio::fs::remove_dir_all(&dir).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(EngineError::io(dir, e)),
        }
    }

    /// Creates a hidden staging folder with a fresh id. `id` forces the id
    /// (legacy language-keyed voices).
    pub(crate) async fn stage(&self, id: Option<&str>) -> Result<Staging> {
        tokio::fs::create_dir_all(&self.dir)
            .await
            .map_err(|e| EngineError::io(&self.dir, e))?;
        self.clean_stale_staging().await;
        let id = match id {
            Some(id) => checked_id(id)?.to_string(),
            None => loop {
                let id = new_id();
                if !self.dir.join(&id).exists() {
                    break id;
                }
            },
        };
        let dir = self.dir.join(format!("{STAGING_PREFIX}{id}-{}", new_id()));
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| EngineError::io(&dir, e))?;
        Ok(Staging { id, dir })
    }

    /// Writes the metadata and moves the staging folder into place,
    /// replacing an existing voice with the same id (legacy path only).
    pub(crate) async fn commit(&self, staging: Staging, meta: &VoiceMeta) -> Result<()> {
        if !tokio::fs::try_exists(staging.profile_path(meta.model))
            .await
            .unwrap_or(false)
        {
            self.discard(staging).await;
            return Err(EngineError::Internal(
                "the engine did not write the voice profile".into(),
            ));
        }
        write_meta(&staging.dir, meta).await?;
        let dest = self.dir.join(&staging.id);
        if tokio::fs::try_exists(&dest).await.unwrap_or(false) {
            self.delete(&staging.id).await?;
        }
        tokio::fs::rename(&staging.dir, &dest)
            .await
            .map_err(|e| EngineError::io(&dest, e))
    }

    /// Re-clone in place: swaps the profile built in `staging` (whose id is
    /// the voice's, see [`VoiceStore::stage`]) for the voice's current one,
    /// then saves the metadata as `update` changes it (transcript, source,
    /// engine). Id, name, language, model and creation time stay as they are
    /// on disk at this point, whatever `update` does, so a rename made while
    /// the new profile was built is kept.
    ///
    /// The old profile stays until the new one is complete: the swap is one
    /// rename of a file over another, atomic on the same filesystem. A crash
    /// between the swap and the metadata write leaves the new profile with
    /// the old transcript and source in `voice.json`; the voice still works.
    /// `VoiceNotFound` if the voice is gone (deleted meanwhile); `staging` is
    /// removed whatever the outcome.
    #[cfg(test)]
    pub(crate) async fn replace(
        &self,
        staging: Staging,
        update: impl FnOnce(&mut VoiceMeta),
    ) -> Result<VoiceMeta> {
        self.replace_as(staging, None, update).await
    }

    /// [`Self::replace`] for a voice overwritten by a new one of the same
    /// name and model (`identity`: the new name as typed, and the new
    /// language); id, model and creation time stay, so whatever refers to
    /// the voice (settings, generated audio) still does.
    pub(crate) async fn replace_as(
        &self,
        staging: Staging,
        identity: Option<(String, String)>,
        update: impl FnOnce(&mut VoiceMeta),
    ) -> Result<VoiceMeta> {
        let _lock = self.meta_lock.lock().await;
        let result = self.swap(&staging, identity, update).await;
        self.discard(staging).await;
        result
    }

    async fn swap(
        &self,
        staging: &Staging,
        identity: Option<(String, String)>,
        update: impl FnOnce(&mut VoiceMeta),
    ) -> Result<VoiceMeta> {
        let current = self
            .get(&staging.id)
            .await
            .ok_or_else(|| EngineError::VoiceNotFound(staging.id.clone()))?;
        let mut meta = current.clone();
        update(&mut meta);
        // The voice's identity is not the caller's to change, except the
        // name and language an overwrite gives.
        let model = current.model;
        let (name, language) = identity.unwrap_or((current.name, current.language));
        meta.id = current.id;
        meta.name = name;
        meta.language = language;
        meta.model = model;
        meta.created_unix = current.created_unix;
        let new_profile = staging.profile_path(model);
        if !tokio::fs::try_exists(&new_profile).await.unwrap_or(false) {
            return Err(EngineError::Internal(
                "the engine did not write the voice profile".into(),
            ));
        }
        let dest = self.dir.join(&staging.id);
        let profile = dest.join(model.profile_file());
        tokio::fs::rename(&new_profile, &profile)
            .await
            .map_err(|e| EngineError::io(&profile, e))?;
        // The audio the new profile was made from replaces the old one; an
        // old file the new take has no counterpart for goes.
        for file in [ORIGINAL_FILE, CLEANED_FILE] {
            let (from, to) = (staging.dir.join(file), dest.join(file));
            if tokio::fs::try_exists(&from).await.unwrap_or(false) {
                tokio::fs::rename(&from, &to)
                    .await
                    .map_err(|e| EngineError::io(&to, e))?;
            } else {
                let _ = tokio::fs::remove_file(&to).await;
            }
        }
        write_meta(&dest, &meta).await?;
        Ok(meta)
    }

    /// Deletes the recording kept with voice `id` (`original.wav`,
    /// `cleaned.wav`, the transcript kept with them) and records that it is
    /// gone by the user's choice; the voice and its profile stay. Succeeds
    /// when nothing was kept.
    pub async fn forget_original(&self, id: &str) -> Result<VoiceMeta> {
        let _lock = self.meta_lock.lock().await;
        let mut meta = self
            .get(id)
            .await
            .ok_or_else(|| EngineError::VoiceNotFound(id.to_string()))?;
        let dir = self.dir.join(&meta.id);
        for f in [ORIGINAL_FILE, CLEANED_FILE] {
            let p = dir.join(f);
            match tokio::fs::remove_file(&p).await {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(EngineError::io(p, e)),
            }
        }
        meta.original = None;
        meta.original_dropped = true;
        write_meta(&dir, &meta).await?;
        Ok(meta)
    }

    /// The kept audio of voice `id`, when its record and files are there.
    pub async fn original(&self, id: &str) -> Option<OriginalAudio> {
        let meta = self.get(id).await?;
        let record = meta.original?;
        let dir = self.dir.join(&meta.id);
        let original = dir.join(ORIGINAL_FILE);
        let cleaned = dir.join(CLEANED_FILE);
        let has_original = tokio::fs::try_exists(&original).await.unwrap_or(false);
        let has_cleaned = tokio::fs::try_exists(&cleaned).await.unwrap_or(false);
        if !has_original || (record.used == OriginalVersion::Cleaned && !has_cleaned) {
            return None;
        }
        Some(OriginalAudio {
            cleaned: (record.used == OriginalVersion::Cleaned).then_some(cleaned),
            record,
            original,
        })
    }

    pub(crate) async fn discard(&self, staging: Staging) {
        let _ = tokio::fs::remove_dir_all(&staging.dir).await;
    }

    async fn clean_stale_staging(&self) {
        let Ok(mut rd) = tokio::fs::read_dir(&self.dir).await else {
            return;
        };
        while let Ok(Some(e)) = rd.next_entry().await {
            let stale = e.file_name().to_string_lossy().starts_with(STAGING_PREFIX)
                && e.metadata()
                    .await
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age > STALE_STAGING);
            if stale {
                let _ = tokio::fs::remove_dir_all(e.path()).await;
            }
        }
    }
}

/// The metadata of `dir` if it is a complete voice whose id matches: its
/// model's profile must be there. A model this version does not know (a
/// newer version's) makes the voice invalid.
fn read_valid(dir: &Path, id: &str) -> Option<VoiceMeta> {
    let data = std::fs::read(dir.join(META_FILE)).ok()?;
    let mut meta: VoiceMeta = match serde_json::from_slice(&data) {
        Ok(m) => m,
        Err(e) => {
            // A voice of a model removed from the catalogue (`RETIRED`)
            // cannot speak: it is left out of the lists, and its folder
            // stays where it is (the voices row of the Artifacts screen).
            let model = serde_json::from_slice::<serde_json::Value>(&data)
                .ok()
                .and_then(|v| v.get("model")?.as_str().map(String::from));
            // Once per voice and run: the lists are read often.
            static SAID: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
            let mut said = SAID.lock().unwrap_or_else(|p| p.into_inner());
            if !said.iter().any(|s| s == id) {
                said.push(id.to_string());
                match model.filter(|m| crate::ModelId::retired(m).is_some()) {
                    Some(m) => {
                        log::warn!("voice {id}: its model {m} is no longer shipped; not listed")
                    }
                    None => log::warn!("voice {id}: unreadable metadata ({e}); not listed"),
                }
            }
            return None;
        }
    };
    // A voice named after its own model by an earlier build ("Alice
    // (ZONOS3-Mini)") is shown under its base name; the model is the
    // sub-section. Written back only with the next change of `voice.json`.
    let base = base_voice_name(&meta.name, meta.model);
    if base.len() != meta.name.len() {
        meta.name = base.to_string();
    }
    (meta.id == id && dir.join(meta.model.profile_file()).is_file()).then_some(meta)
}

pub(crate) async fn write_meta(dir: &Path, meta: &VoiceMeta) -> Result<()> {
    let data = serde_json::to_vec_pretty(meta).map_err(|e| EngineError::Internal(e.to_string()))?;
    crate::pyenv::write_atomic(&dir.join(META_FILE), &data).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(id: &str, name: &str, created: u64) -> VoiceMeta {
        VoiceMeta {
            id: id.into(),
            name: name.into(),
            language: "fr".into(),
            model: ModelId::Omnivoice,
            ref_text: "Bonjour.".into(),
            ref_text_source: RefTextSource::Script,
            created_unix: created,
            engine: "omnivoice-0.2.1".into(),
            source: None,
            cleaning: None,
            conditions: None,
            tuning: None,
            reference_level: None,
            output_level: None,
            original: None,
            clone_secs: None,
            original_dropped: false,
        }
    }

    fn video() -> VideoSource {
        VideoSource::new(
            "https://youtu.be/dQw4w9WgXcQ?t=42",
            42.0,
            53.5,
            Some(" Une interview\n".into()),
        )
        .unwrap()
    }

    async fn add(store: &VoiceStore, name: &str, created: u64) -> VoiceMeta {
        let st = store.stage(None).await.unwrap();
        std::fs::write(st.profile_path(ModelId::Omnivoice), b"profile").unwrap();
        let m = meta(&st.id, name, created);
        store.commit(st, &m).await.unwrap();
        m
    }

    #[test]
    fn a_name_made_with_several_models_is_shown_under_its_base_name() {
        let z = ModelId::Zonos3Mini;
        let zonos = z.display_name();
        assert_eq!(base_voice_name(&format!("Alice ({zonos})"), z), "Alice");
        assert_eq!(
            base_voice_name(&format!("Alice ({})", zonos.to_uppercase()), z),
            "Alice"
        );
        // Another model's name, or anything else in parentheses, stays.
        let other = format!("Alice ({})", ModelId::Omnivoice.display_name());
        assert_eq!(base_voice_name(&other, z), other);
        assert_eq!(base_voice_name("Alice (work)", z), "Alice (work)");
        assert_eq!(
            base_voice_name(&format!("({zonos})"), z),
            format!("({zonos})")
        );
        assert_eq!(voice_name_key(" Élodie  "), voice_name_key("elodie"));
        assert_ne!(voice_name_key("🎙️"), voice_name_key("🎧"));
    }

    #[tokio::test]
    async fn a_legacy_model_suffix_is_read_as_the_base_name() {
        let tmp = tempfile::tempdir().unwrap();
        let store = VoiceStore::new(tmp.path());
        let name = format!("Bob ({})", ModelId::Omnivoice.display_name());
        let m = add(&store, &name, 1).await;
        assert_eq!(store.get(&m.id).await.unwrap().name, "Bob");
    }

    #[test]
    fn names_are_trimmed_and_checked() {
        assert_eq!(
            normalize_voice_name("  Grand-père 🎙️ ").unwrap(),
            "Grand-père 🎙️"
        );
        assert!(normalize_voice_name("   ").is_err());
        assert!(normalize_voice_name("a\nb").is_err());
        let long: String = "é".repeat(MAX_VOICE_NAME_CHARS);
        assert!(normalize_voice_name(&long).is_ok());
        assert!(normalize_voice_name(&format!("{long}x")).is_err());
    }

    #[test]
    fn ids_are_unique_and_safe() {
        let ids: std::collections::HashSet<String> = (0..1000).map(|_| new_id()).collect();
        assert_eq!(ids.len(), 1000);
        assert!(ids.iter().all(|i| i.len() == 20 && checked_id(i).is_ok()));
        assert!(checked_id("../x").is_err());
        assert!(checked_id("").is_err());
    }

    #[test]
    fn metadata_is_camel_case() {
        let v = serde_json::to_value(meta("a", "b", 1)).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"id":"a","name":"b","language":"fr","model":"omnivoice",
                "refText":"Bonjour.","refTextSource":"script","createdUnix":1,
                "engine":"omnivoice-0.2.1"})
        );
    }

    #[test]
    fn ref_text_sources_round_trip() {
        for (source, stored) in [
            (RefTextSource::Whisper, "whisper"),
            (RefTextSource::Script, "script"),
            (RefTextSource::Confirmed, "confirmed"),
            (RefTextSource::None, "none"),
        ] {
            let json = serde_json::to_value(&source).unwrap();
            assert_eq!(json, serde_json::json!(stored));
            assert_eq!(
                serde_json::from_value::<RefTextSource>(json).unwrap(),
                source
            );
            assert_eq!(source.as_str(), stored);
        }
        // An unknown value (a newer version's) loads and is written back as is.
        let other: RefTextSource = serde_json::from_str(r#""asr-v2""#).unwrap();
        assert_eq!(other, RefTextSource::Other("asr-v2".into()));
        assert_eq!(serde_json::to_string(&other).unwrap(), r#""asr-v2""#);
        // Not a string: refused, like any malformed voice.json.
        assert!(serde_json::from_str::<RefTextSource>("1").is_err());
    }

    #[test]
    fn existing_voice_json_still_loads() {
        // As written before `confirmed` existed.
        for (stored, source) in [
            ("script", RefTextSource::Script),
            ("whisper", RefTextSource::Whisper),
        ] {
            let json = format!(
                r#"{{"id":"019a3b4c5d6e7f8091a2","name":"Ma voix","language":"fr",
                "refText":"Bonjour","refTextSource":"{stored}","createdUnix":1,
                "engine":"omnivoice-0.2.1"}}"#
            );
            let m: VoiceMeta = serde_json::from_str(&json).unwrap();
            assert_eq!(m.ref_text_source, source);
            // Saved before models existed: an OmniVoice voice.
            assert_eq!(m.model, ModelId::Omnivoice);
        }
    }

    #[test]
    fn video_sources_are_checked_and_canonical() {
        let v = video();
        assert_eq!(v.url, "https://www.youtube.com/watch?v=dQw4w9WgXcQ");
        assert_eq!(v.video_id, "dQw4w9WgXcQ");
        assert_eq!(v.title.as_deref(), Some("Une interview"));
        // Shape of `VideoSource` in api.ts.
        assert_eq!(
            serde_json::to_value(&v).unwrap(),
            serde_json::json!({"url":"https://www.youtube.com/watch?v=dQw4w9WgXcQ",
                "videoId":"dQw4w9WgXcQ","title":"Une interview","startSecs":42.0,"endSecs":53.5})
        );
        // A voice isolated from the video keeps its pieces and the method;
        // an older single-range source loads without them.
        let yt = crate::media::MediaKey::new("youtube", "dQw4w9WgXcQ").unwrap();
        let iso = VideoSource::isolated(
            "https://youtu.be/dQw4w9WgXcQ?t=47",
            &yt,
            47.0,
            167.0,
            None,
            vec![(53.7, 56.9), (61.1, 63.8)],
            crate::isolate::IsolationMethod {
                separator: "melband-roformer-vocals".into(),
                separator_revision: "ac9b0614".into(),
                diarisation: "campplus-windows".into(),
            },
        )
        .unwrap();
        let j = serde_json::to_value(ReferenceSource::Video(iso.clone())).unwrap();
        assert_eq!(j["ranges"], serde_json::json!([[53.7, 56.9], [61.1, 63.8]]));
        assert_eq!(j["isolation"]["diarisation"], "campplus-windows");
        let back: ReferenceSource = serde_json::from_value(j).unwrap();
        assert_eq!(back, ReferenceSource::Video(iso));
        let old: VideoSource = serde_json::from_value(serde_json::json!({
            "url":"https://www.youtube.com/watch?v=dQw4w9WgXcQ","videoId":"dQw4w9WgXcQ",
            "title":null,"startSecs":42.0,"endSecs":53.5}))
        .unwrap();
        assert!(old.ranges.is_empty() && old.isolation.is_none());
        // As the UI sends it back: any accepted link, made canonical.
        let back = VideoSource {
            url: "youtube.com/shorts/dQw4w9WgXcQ".into(),
            title: Some("   ".into()),
            ..v.clone()
        }
        .checked()
        .unwrap();
        assert_eq!(back.url, v.url);
        assert_eq!(back.title, None);
        for bad in [
            VideoSource {
                video_id: "aaaaaaaaaaa".into(),
                ..v.clone()
            },
            VideoSource {
                url: "https://example.com/watch?v=dQw4w9WgXcQ".into(),
                ..v.clone()
            },
            VideoSource {
                end_secs: 42.0,
                ..v.clone()
            },
            VideoSource {
                start_secs: -1.0,
                ..v.clone()
            },
            VideoSource {
                end_secs: f64::NAN,
                ..v.clone()
            },
        ] {
            assert!(bad.checked().is_err());
        }
    }

    #[test]
    fn another_sites_source_keeps_its_extractor_and_link() {
        let key = crate::media::MediaKey::new("Vimeo", "12345").unwrap();
        let v = VideoSource::for_item(
            "https://media.example.org/v/12345?utm_source=x",
            &key,
            3.0,
            13.0,
            Some("A talk".into()),
        )
        .unwrap();
        assert_eq!(v.url, "https://media.example.org/v/12345");
        let j = serde_json::to_value(ReferenceSource::Video(v.clone())).unwrap();
        assert_eq!(j["extractor"], "vimeo");
        assert_eq!(j["videoId"], "12345");
        let back: ReferenceSource = serde_json::from_value(j).unwrap();
        assert_eq!(back, ReferenceSource::Video(v.clone()));
        assert_eq!(v.media_key(), Some(key));
        // Refused: a local link, a YouTube link under another extractor, an
        // extractor that is not a plain word.
        for bad in [
            VideoSource {
                url: "https://192.168.1.2/v/12345".into(),
                ..v.clone()
            },
            VideoSource {
                url: "https://youtu.be/dQw4w9WgXcQ".into(),
                ..v.clone()
            },
            VideoSource {
                extractor: "vi meo".into(),
                ..v.clone()
            },
        ] {
            assert!(bad.clone().checked().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn source_round_trips_and_old_voices_have_none() {
        let with = VoiceMeta {
            source: Some(video().into()),
            ..meta("a", "b", 1)
        };
        let json = serde_json::to_string(&with).unwrap();
        assert_eq!(serde_json::from_str::<VoiceMeta>(&json).unwrap(), with);
        // A voice.json of the previous version: no source.
        let old = r#"{"id":"a","name":"b","language":"fr","model":"omnivoice",
            "refText":"Bonjour.","refTextSource":"script","createdUnix":1,
            "engine":"omnivoice-0.2.1"}"#;
        assert_eq!(serde_json::from_str::<VoiceMeta>(old).unwrap().source, None);
        // null, or a shape this version does not know, loads as no source.
        for odd in [r#"null"#, r#"{"kind":"podcast","feed":"x"}"#, r#"7"#] {
            let json = old.replace(
                r#""engine":"omnivoice-0.2.1""#,
                &format!(r#""engine":"omnivoice-0.2.1","source":{odd}"#),
            );
            let m: VoiceMeta = serde_json::from_str(&json).unwrap();
            assert_eq!(m.source, None, "{odd}");
        }
    }

    #[test]
    fn the_kept_original_is_optional_in_voice_json() {
        // Saved before the audio was kept: none.
        let old = r#"{"id":"a","name":"b","language":"fr","model":"omnivoice",
            "refText":"Bonjour.","refTextSource":"script","createdUnix":1,
            "engine":"omnivoice-0.2.1"}"#;
        let m: VoiceMeta = serde_json::from_str(old).unwrap();
        assert_eq!(m.original, None);
        assert!(serde_json::to_value(&m).unwrap().get("original").is_none());
        let with = VoiceMeta {
            original: Some(KeptOriginal {
                secs: 8.5,
                rate: 48_000,
                used: OriginalVersion::Cleaned,
                text: "Bonjour.".into(),
                text_source: Some(RefTextSource::Confirmed),
                saved_unix: 7,
                group: String::new(),
            }),
            ..m
        };
        let v = serde_json::to_value(&with).unwrap();
        assert_eq!(
            v["original"],
            serde_json::json!({"secs":8.5,"rate":48000,"used":"cleaned",
                "text":"Bonjour.","textSource":"confirmed","savedUnix":7})
        );
        assert_eq!(
            serde_json::from_value::<VoiceMeta>(v.clone()).unwrap(),
            with
        );
        // A shape this version cannot read loads as none, not a lost voice.
        let mut odd = v;
        odd["original"] = serde_json::json!({"secs":"long"});
        assert_eq!(
            serde_json::from_value::<VoiceMeta>(odd).unwrap().original,
            None
        );
    }

    #[test]
    fn video_sources_of_earlier_versions_still_load() {
        // A voice.json written before file sources existed: no `kind`.
        let old = r#"{"id":"a","name":"b","language":"fr","model":"omnivoice",
            "refText":"Bonjour.","refTextSource":"confirmed","createdUnix":1,
            "engine":"omnivoice-0.2.1","source":{"url":"https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "videoId":"dQw4w9WgXcQ","title":"Une interview","startSecs":42.0,"endSecs":53.5}}"#;
        let m: VoiceMeta = serde_json::from_str(old).unwrap();
        assert_eq!(m.source, Some(ReferenceSource::Video(video())));
        assert_eq!(m.cleaning, None);
        // Written back with its kind; read again the same.
        let v = serde_json::to_value(&m).unwrap();
        assert_eq!(v["source"]["kind"], "video");
        assert_eq!(v["source"]["videoId"], "dQw4w9WgXcQ");
        assert!(v.get("cleaning").is_none());
        assert_eq!(serde_json::from_value::<VoiceMeta>(v).unwrap(), m);
    }

    #[test]
    fn zonos_conditions_are_optional_in_voice_json() {
        use crate::zonos::conditions::ReferenceConditions;
        // A ZONOS voice saved before conditions were measured: none, so its
        // requests stay as they were (every condition unknown).
        let old = r#"{"id":"z","name":"Z","language":"fr","model":"zonos3-mini",
            "refText":"","refTextSource":"none","createdUnix":1,"engine":"zonos3-mini"}"#;
        let m: VoiceMeta = serde_json::from_str(old).unwrap();
        assert_eq!(m.conditions, None);
        assert!(
            serde_json::to_value(&m)
                .unwrap()
                .get("conditions")
                .is_none()
        );
        let with = VoiceMeta {
            conditions: Some(ReferenceConditions {
                speaking_rate: Some(17.389),
                fmax_hz: Some(15_924.0),
                loudness_lufs: Some(-16.25),
            }),
            ..m
        };
        let v = serde_json::to_value(&with).unwrap();
        assert_eq!(
            v["conditions"],
            serde_json::json!({"speakingRate":17.389,"fmaxHz":15924.0,"loudnessLufs":-16.25})
        );
        assert_eq!(
            serde_json::from_value::<VoiceMeta>(v.clone()).unwrap(),
            with
        );
        // A shape this version cannot read loads as none, not a lost voice.
        let mut odd = v;
        odd["conditions"] = serde_json::json!({"speakingRate":"fast"});
        assert_eq!(
            serde_json::from_value::<VoiceMeta>(odd).unwrap().conditions,
            None
        );
    }

    #[test]
    fn file_sources_round_trip_and_are_checked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Interview été.mp3");
        std::fs::write(&path, b"0123456789").unwrap();
        let f = FileSource::new(&path, 12.0, 22.0).unwrap();
        assert_eq!(f.file_name, "Interview été.mp3");
        assert_eq!(f.size_bytes, 10);
        assert!(f.modified_ms > 0);
        assert_eq!(f.status(), FileStatus::Unchanged);
        let with = VoiceMeta {
            source: Some(f.clone().into()),
            cleaning: Some(crate::clean::CleaningRecord {
                stages: vec![crate::clean::CleaningStage {
                    cleaner: "x".into(),
                    name: "X".into(),
                    removes: vec![crate::clean::CleanTarget::Music],
                    secs: 1.5,
                }],
            }),
            ..meta("a", "b", 1)
        };
        let v = serde_json::to_value(&with).unwrap();
        // Shapes of `FileSource` and `CleaningRecord` in api.ts.
        assert_eq!(
            v["source"],
            serde_json::json!({"kind":"file","path":path.to_str().unwrap(),
                "fileName":"Interview été.mp3","sizeBytes":10,"modifiedMs":f.modified_ms,
                "startSecs":12.0,"endSecs":22.0})
        );
        assert_eq!(
            v["cleaning"],
            serde_json::json!({"stages":[{"cleaner":"x","name":"X","removes":["music"],"secs":1.5}]})
        );
        assert_eq!(serde_json::from_value::<VoiceMeta>(v).unwrap(), with);
        // An unknown cleaning shape loads as none, not as a broken voice.
        let mut odd = serde_json::to_value(&with).unwrap();
        odd["cleaning"] = serde_json::json!({"model":"v9"});
        assert_eq!(
            serde_json::from_value::<VoiceMeta>(odd).unwrap().cleaning,
            None
        );

        // From the UI: the name is recomputed, the path must be absolute.
        let back = FileSource {
            file_name: "forged.wav".into(),
            ..f.clone()
        }
        .checked()
        .unwrap();
        assert_eq!(back.file_name, "Interview été.mp3");
        for bad in [
            FileSource {
                path: "relative.mp3".into(),
                ..f.clone()
            },
            FileSource {
                path: String::new(),
                ..f.clone()
            },
            FileSource {
                path: format!("{}\n", f.path),
                ..f.clone()
            },
            FileSource {
                end_secs: 12.0,
                ..f.clone()
            },
        ] {
            assert!(bad.clone().checked().is_err(), "{bad:?}");
        }
        assert!(ReferenceSource::File(f.clone()).checked().is_ok());
    }

    #[test]
    fn a_changed_or_vanished_file_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        std::fs::write(&path, b"abc").unwrap();
        let f = FileSource::new(&path, 0.0, 5.0).unwrap();
        assert_eq!(f.status(), FileStatus::Unchanged);
        // Same size, other modification time.
        let older = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(older)
            .unwrap();
        assert_eq!(f.status(), FileStatus::Changed);
        let g = FileSource::new(&path, 0.0, 5.0).unwrap();
        assert_eq!(g.status(), FileStatus::Unchanged);
        // Other size.
        std::fs::write(&path, b"abcd").unwrap();
        assert_eq!(g.status(), FileStatus::Changed);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(g.status(), FileStatus::Missing);
        assert!(matches!(
            FileSource::new(&path, 0.0, 5.0),
            Err(EngineError::AudioFileMissing(_))
        ));
        // A folder is not a file.
        let folder = FileSource {
            path: dir.path().to_string_lossy().into_owned(),
            ..g
        };
        assert_eq!(folder.status(), FileStatus::Missing);
        assert_eq!(
            serde_json::to_value(FileStatus::Changed).unwrap(),
            serde_json::json!("changed")
        );
    }

    #[tokio::test]
    async fn replace_swaps_the_profile_and_keeps_the_identity() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("voices");
        let store = VoiceStore::new(&dir);
        let a = add(&store, "Alice", 100).await;
        let profile = store.profile_path(&a.id, ModelId::Omnivoice).unwrap();
        // Renamed while the new profile is built: the rename is kept.
        let st = store.stage(Some(&a.id)).await.unwrap();
        assert_eq!(st.id, a.id);
        std::fs::write(st.profile_path(ModelId::Omnivoice), b"new").unwrap();
        store.rename(&a.id, "Alice 2").await.unwrap();
        let staging_dir = st.dir.clone();
        let m = store
            .replace(st, |m| {
                m.ref_text = "Salut.".into();
                m.source = Some(video().into());
                // Not the caller's to change: ignored.
                m.name = "Bob".into();
                m.model = ModelId::Zonos3Mini;
                m.created_unix = 5;
            })
            .await
            .unwrap();
        assert_eq!(
            (m.name.as_str(), m.model, m.created_unix),
            ("Alice 2", ModelId::Omnivoice, 100)
        );
        assert_eq!(m.ref_text, "Salut.");
        assert_eq!(std::fs::read(&profile).unwrap(), b"new");
        assert!(!staging_dir.exists());
        let stored = store.get(&a.id).await.unwrap();
        assert_eq!(stored, m);
        assert_eq!(stored.source, Some(video().into()));
        assert_eq!(store.list().await.len(), 1);

        // No profile written: refused, the voice is untouched.
        let st = store.stage(Some(&a.id)).await.unwrap();
        let staging_dir = st.dir.clone();
        assert!(
            store
                .replace(st, |m| m.ref_text = "x".into())
                .await
                .is_err()
        );
        assert!(!staging_dir.exists());
        assert_eq!(std::fs::read(&profile).unwrap(), b"new");
        assert_eq!(store.get(&a.id).await.unwrap(), stored);

        // The voice was deleted meanwhile: not resurrected.
        let st = store.stage(Some(&a.id)).await.unwrap();
        std::fs::write(st.profile_path(ModelId::Omnivoice), b"newer").unwrap();
        store.delete(&a.id).await.unwrap();
        assert!(matches!(
            store.replace(st, |_| {}).await,
            Err(EngineError::VoiceNotFound(_))
        ));
        assert!(store.list().await.is_empty());
        let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[tokio::test]
    async fn voices_of_both_models() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("voices");
        let store = VoiceStore::new(&dir);
        // A voice.json written by the previous version, untouched.
        std::fs::create_dir_all(dir.join("old")).unwrap();
        std::fs::write(dir.join("old/voice.pt"), b"x").unwrap();
        std::fs::write(
            dir.join("old/voice.json"),
            r#"{"id":"old","name":"Old","language":"fr","refText":"Bonjour",
            "refTextSource":"script","createdUnix":1,"engine":"omnivoice-0.2.1"}"#,
        )
        .unwrap();
        let st = store.stage(None).await.unwrap();
        std::fs::write(st.profile_path(ModelId::Zonos3Mini), b"emb").unwrap();
        let z = VoiceMeta {
            model: ModelId::Zonos3Mini,
            ref_text: String::new(),
            ref_text_source: RefTextSource::None,
            ..meta(&st.id, "Z", 2)
        };
        store.commit(st, &z).await.unwrap();
        assert!(dir.join(&z.id).join("voice.npy").is_file());
        assert!(!dir.join(&z.id).join("voice.pt").exists());
        let listed = store.list().await;
        assert_eq!(
            listed
                .iter()
                .map(|v| (v.id.as_str(), v.model))
                .collect::<Vec<_>>(),
            vec![
                (z.id.as_str(), ModelId::Zonos3Mini),
                ("old", ModelId::Omnivoice)
            ]
        );
        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join(&z.id).join(META_FILE)).unwrap())
                .unwrap();
        assert_eq!(raw["model"], "zonos3-mini");
        assert_eq!(raw["refTextSource"], "none");
        assert_eq!(
            store.profile_path(&z.id, z.model).unwrap(),
            dir.join(&z.id).join("voice.npy")
        );

        // Renaming keeps the model; renaming an old voice adds the field.
        assert_eq!(
            store.rename(&z.id, "Zed").await.unwrap().model,
            ModelId::Zonos3Mini
        );
        store.rename("old", "Old 2").await.unwrap();
        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("old").join(META_FILE)).unwrap())
                .unwrap();
        assert_eq!(raw["model"], "omnivoice");

        // A ZONOS voice whose profile is the other model's is not valid, nor
        // is a model this version does not know.
        std::fs::remove_file(dir.join(&z.id).join("voice.npy")).unwrap();
        std::fs::write(dir.join(&z.id).join("voice.pt"), b"x").unwrap();
        let mut future = serde_json::to_value(meta("future", "F", 3)).unwrap();
        future["model"] = "some-model-v9".into();
        std::fs::create_dir_all(dir.join("future")).unwrap();
        std::fs::write(dir.join("future/voice.pt"), b"x").unwrap();
        std::fs::write(dir.join("future/voice.json"), future.to_string()).unwrap();
        // Nor one of a model removed from the catalogue: left out, its
        // folder kept, the rest listed.
        let mut retired = serde_json::to_value(meta("retired", "R", 4)).unwrap();
        retired["model"] = crate::tts_models::RETIRED[0].into();
        std::fs::create_dir_all(dir.join("retired")).unwrap();
        std::fs::write(dir.join("retired/voice.pt"), b"x").unwrap();
        std::fs::write(dir.join("retired/voice.json"), retired.to_string()).unwrap();
        let ids: Vec<_> = store.list().await.into_iter().map(|v| v.id).collect();
        assert_eq!(ids, vec!["old".to_string()]);
        assert!(dir.join("retired/voice.json").is_file());

        store.delete(&z.id).await.unwrap();
        assert!(!dir.join(&z.id).exists());
    }

    #[tokio::test]
    async fn create_list_rename_delete() {
        let tmp = tempfile::tempdir().unwrap();
        let store = VoiceStore::new(tmp.path().join("voices"));
        assert!(store.list().await.is_empty());
        let a = add(&store, "Alice", 100).await;
        let b = add(&store, "Bob", 200).await;
        let c = add(&store, "Alice", 200).await; // same second as b, created later
        let ids: Vec<_> = store.list().await.into_iter().map(|m| m.id).collect();
        assert_eq!(ids, vec![c.id.clone(), b.id.clone(), a.id.clone()]);

        let renamed = store.rename(&a.id, "  Alice (old) ").await.unwrap();
        assert_eq!(renamed.name, "Alice (old)");
        assert_eq!(store.get(&a.id).await.unwrap().name, "Alice (old)");
        assert!(matches!(
            store.rename("nope", "x").await,
            Err(EngineError::VoiceNotFound(_))
        ));
        assert!(matches!(
            store.rename(&a.id, " ").await,
            Err(EngineError::InvalidVoiceName(_))
        ));

        store.delete(&b.id).await.unwrap();
        store.delete(&b.id).await.unwrap(); // idempotent
        assert!(store.get(&b.id).await.is_none());
        assert_eq!(store.list().await.len(), 2);
    }

    #[tokio::test]
    async fn skips_broken_and_unknown_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("voices");
        let store = VoiceStore::new(&dir);
        let good = add(&store, "Good", 1).await;
        // Profile without metadata.
        std::fs::create_dir_all(dir.join("noMeta")).unwrap();
        std::fs::write(dir.join("noMeta").join(PROFILE_FILE), b"x").unwrap();
        // Metadata without profile.
        std::fs::create_dir_all(dir.join("noProfile")).unwrap();
        std::fs::write(
            dir.join("noProfile").join(META_FILE),
            serde_json::to_vec(&meta("noProfile", "x", 5)).unwrap(),
        )
        .unwrap();
        // Unreadable metadata, an old language-keyed folder, a mismatched id.
        for (folder, json) in [
            ("garbage", "{not json".to_string()),
            ("fr", r#"{"language":"fr","ref_text":"x","ref_text_source":"script","created_unix":1,"engine":"e"}"#.into()),
            ("other", serde_json::to_string(&meta("different", "x", 5)).unwrap()),
        ] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
            std::fs::write(dir.join(folder).join(PROFILE_FILE), b"x").unwrap();
            std::fs::write(dir.join(folder).join(META_FILE), json).unwrap();
        }
        std::fs::write(dir.join("stray-file"), b"x").unwrap();
        let listed = store.list().await;
        assert_eq!(listed, vec![good]);
    }

    #[tokio::test]
    async fn unfinished_creations_are_invisible() {
        let tmp = tempfile::tempdir().unwrap();
        let store = VoiceStore::new(tmp.path().join("voices"));
        let st = store.stage(None).await.unwrap();
        std::fs::write(st.profile_path(ModelId::Omnivoice), b"half").unwrap();
        // Crash here: profile written, no metadata, never committed.
        assert!(store.list().await.is_empty());
        assert!(store.get(&st.id).await.is_none());
        // Commit without a profile is refused and cleans up.
        let st2 = store.stage(None).await.unwrap();
        let dir2 = st2.dir.clone();
        let m = meta(&st2.id, "x", 1);
        assert!(store.commit(st2, &m).await.is_err());
        assert!(!dir2.exists());
        assert!(store.list().await.is_empty());
    }
}
