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

//! A reference taken from one of the user's own files (audio, or a video's
//! audio track): probe it (duration, format) without decoding it, then
//! decode only the range chosen, with the same decoder as the YouTube
//! import. The file is only read, never copied nor written. Blocking.

use super::decode::{self, DecodedRange, MediaProbe};
use super::info::{MAX_VIDEO_SECS, MIN_RANGE_SECS, validate_range_in};
use crate::error::{EngineError, RangeOf, RangeProblem, Result, ms};
use serde::Serialize;
use std::path::Path;
use std::time::UNIX_EPOCH;
use tokio_util::sync::CancellationToken;

/// Larger files are refused before anything is read: an hour of 1080p video
/// is 2 to 4 GB, and only one range is ever decoded from it.
pub const MAX_AUDIO_FILE_BYTES: u64 = 4_000_000_000;
/// The longest file accepted, as for videos.
pub const MAX_FILE_SECS: f64 = MAX_VIDEO_SECS;

/// Size and modification time: what tells a file apart from the one a voice
/// was cloned from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub size_bytes: u64,
    /// Unix time in ms; 0 when the system does not say.
    pub modified_ms: u64,
}

/// The stamp of the regular file at `path`; `AudioFileMissing` when there is
/// none.
pub fn file_stamp(path: &Path) -> Result<FileStamp> {
    let meta = std::fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => EngineError::AudioFileMissing(path.to_path_buf()),
        _ => EngineError::io(path, e),
    })?;
    if !meta.is_file() {
        return Err(EngineError::AudioFileMissing(path.to_path_buf()));
    }
    let modified_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Ok(FileStamp {
        size_bytes: meta.len(),
        modified_ms,
    })
}

/// `AudioFileInfo` in api.ts: what the file step shows once a file is picked.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioFileInfo {
    /// Absolute, as given.
    pub path: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub modified_ms: u64,
    pub duration_secs: f64,
    pub sample_rate: u32,
    /// Channels in the file (the reference is mixed down to mono).
    pub channels: usize,
    /// "MP3", "AAC", "Opus"...
    pub codec: String,
    /// The file is a video: only its audio is used.
    pub has_video: bool,
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// The format a file seems to be in, from its first bytes and its
/// extension, for the "cannot be used" message ("AMR voice notes").
fn known_unsupported(path: &Path) -> Option<&'static str> {
    let mut head = [0u8; 12];
    let n = std::fs::File::open(path)
        .ok()
        .and_then(|mut f| std::io::Read::read(&mut f, &mut head).ok())
        .unwrap_or(0);
    let head = &head[..n];
    if head.starts_with(b"#!AMR") {
        return Some("it is an AMR voice recording, which Clone Studio cannot decode");
    }
    if head.starts_with(&[0x30, 0x26, 0xb2, 0x75]) {
        return Some("it is a Windows Media (WMA/ASF) file, which Clone Studio cannot read");
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)?;
    match ext.as_str() {
        "amr" | "awb" => Some("it is an AMR voice recording, which Clone Studio cannot decode"),
        "wma" | "asf" | "wmv" => Some("Windows Media files cannot be read"),
        "ac3" | "eac3" | "dts" => Some("Dolby and DTS audio cannot be decoded"),
        "avi" => Some("AVI files cannot be read"),
        "ape" | "wv" | "tta" => Some("this lossless format cannot be decoded"),
        _ => None,
    }
}

/// Turns the decoder's "this video cannot be used" errors into errors that
/// name the file.
fn about_file(path: &Path, e: EngineError) -> EngineError {
    match e {
        EngineError::UnsupportedMedia(reason) => EngineError::UnsupportedAudioFile {
            name: file_name(path),
            reason: if reason.starts_with("it is in a format") {
                known_unsupported(path).map(Into::into).unwrap_or(reason)
            } else {
                reason
            },
        },
        EngineError::MediaDecode(reason) => match known_unsupported(path) {
            Some(r) => EngineError::UnsupportedAudioFile {
                name: file_name(path),
                reason: r.into(),
            },
            None => EngineError::MediaDecode(reason),
        },
        e => e,
    }
}

/// Checks `path` (absolute, a regular file, not too large) and returns it
/// with its stamp.
fn checked(path: &Path) -> Result<FileStamp> {
    if !path.is_absolute() {
        return Err(EngineError::InvalidReference(format!(
            "the path {} is not absolute",
            path.display()
        )));
    }
    let stamp = file_stamp(path)?;
    if stamp.size_bytes == 0 {
        return Err(EngineError::UnsupportedAudioFile {
            name: file_name(path),
            reason: "the file is empty".into(),
        });
    }
    if stamp.size_bytes > MAX_AUDIO_FILE_BYTES {
        return Err(EngineError::AudioFileTooLarge(stamp.size_bytes));
    }
    Ok(stamp)
}

fn info_of(path: &Path, stamp: FileStamp, p: MediaProbe) -> AudioFileInfo {
    AudioFileInfo {
        path: path.to_string_lossy().into_owned(),
        file_name: file_name(path),
        size_bytes: stamp.size_bytes,
        modified_ms: stamp.modified_ms,
        duration_secs: p.duration_secs,
        sample_rate: p.sample_rate,
        channels: p.channels,
        codec: p.codec,
        has_video: p.has_video,
    }
}

/// What the file step shows: duration, rate, channels, codec. Reads headers
/// (and, when they do not give the duration, the packets' timestamps), never
/// the whole audio decoded. Refuses files over 4 GB or 4 h.
pub fn probe_audio_file(path: &Path) -> Result<AudioFileInfo> {
    let stamp = checked(path)?;
    let probe = decode::probe_media(path).map_err(|e| about_file(path, e))?;
    if probe.duration_secs > MAX_FILE_SECS {
        return Err(EngineError::AudioFileTooLong(probe.duration_secs));
    }
    Ok(info_of(path, stamp, probe))
}

/// One range of a user's file, decoded.
#[derive(Debug, Clone)]
pub struct ImportedFile {
    pub info: AudioFileInfo,
    pub audio: DecodedRange,
}

/// Decodes `[start, end]` of the file at `path` to mono at its own rate,
/// after checking the range against the file's duration (3 to 20 s, inside
/// the file). Only that range is decoded: the decoder seeks to it (from the
/// start only when the file has no index), and keeps nothing else in memory.
pub fn import_file_range(
    path: &Path,
    start: f64,
    end: f64,
    cancel: &CancellationToken,
) -> Result<ImportedFile> {
    validate_range_in(start, end, None, RangeOf::File)?;
    let info = probe_audio_file(path)?;
    validate_range_in(start, end, Some(info.duration_secs), RangeOf::File)?;
    let audio = decode_range_checked(path, start, end, cancel)?;
    if audio.duration_secs() < MIN_RANGE_SECS - 0.05 {
        return Err(EngineError::Range(RangeProblem::TooLittleAudio {
            found_ms: ms(audio.duration_secs()),
            start_ms: ms(start),
            end_ms: ms(end),
            what: RangeOf::File,
        }));
    }
    Ok(ImportedFile { info, audio })
}

/// Decodes `[start, end]` of a file for listening before import: same rules
/// as [`import_file_range`] but any length from 0.1 s to 20 s.
pub fn preview_file_range(
    path: &Path,
    start: f64,
    end: f64,
    cancel: &CancellationToken,
) -> Result<DecodedRange> {
    if !(start.is_finite() && end.is_finite() && start >= 0.0 && end - start >= 0.1)
        || end - start > super::MAX_RANGE_SECS + 1e-3
    {
        return Err(EngineError::Range(RangeProblem::ListenTooLong {
            max_secs: super::MAX_RANGE_SECS as u32,
        }));
    }
    checked(path)?;
    decode_range_checked(path, start, end, cancel)
}

/// Longest part of a whole file played to choose it (a voice note among
/// those collected): its first two minutes.
pub const MAX_WHOLE_LISTEN_SECS: f64 = 120.0;

/// Decodes a whole file from its start to listen to it, at most
/// [`MAX_WHOLE_LISTEN_SECS`]: choosing which note to use is not choosing
/// the 3 to 20 s to clone ([`preview_file_range`] keeps that cap).
pub fn listen_whole_file(path: &Path, cancel: &CancellationToken) -> Result<DecodedRange> {
    let info = probe_audio_file(path)?;
    let end = info.duration_secs.clamp(0.1, MAX_WHOLE_LISTEN_SECS);
    decode_range_checked(path, 0.0, end, cancel)
}

/// The files decoded last to listen to, newest last: a few voice notes
/// (two minutes of mono audio each, about 23 MB at 48 kHz).
#[derive(Default)]
pub struct ListenCache {
    entries: Vec<(ListenKey, DecodedRange)>,
}

/// A file as decoded: its path, length and change time, so a file replaced
/// under the same name is decoded again.
#[derive(Clone, PartialEq, Eq)]
struct ListenKey {
    path: std::path::PathBuf,
    len: u64,
    modified: Option<std::time::SystemTime>,
}

/// Files kept decoded: the voice notes offered at once.
const LISTEN_CACHE_ENTRIES: usize = 4;

impl ListenKey {
    fn of(path: &Path) -> Option<Self> {
        let m = std::fs::metadata(path).ok()?;
        Some(Self {
            path: path.to_path_buf(),
            len: m.len(),
            modified: m.modified().ok(),
        })
    }
}

impl ListenCache {
    fn get(&mut self, key: &ListenKey) -> Option<DecodedRange> {
        let i = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(i);
        let audio = entry.1.clone();
        self.entries.push(entry);
        Some(audio)
    }

    fn put(&mut self, key: ListenKey, audio: DecodedRange) {
        // A file replaced under the same name drops its older audio.
        self.entries.retain(|(k, _)| k.path != key.path);
        self.entries.push((key, audio));
        let over = self.entries.len().saturating_sub(LISTEN_CACHE_ENTRIES);
        self.entries.drain(..over);
    }
}

/// [`listen_whole_file`] through `cache`: a file decoded before (same
/// path, length and change time) is not decoded again.
pub fn listen_whole_file_cached(
    cache: &std::sync::Mutex<ListenCache>,
    path: &Path,
    cancel: &CancellationToken,
) -> Result<DecodedRange> {
    let lock = || cache.lock().unwrap_or_else(|e| e.into_inner());
    let key = ListenKey::of(path);
    if let Some(k) = &key
        && let Some(audio) = lock().get(k)
    {
        return Ok(audio);
    }
    let audio = listen_whole_file(path, cancel)?;
    if let Some(k) = key {
        lock().put(k, audio.clone());
    }
    Ok(audio)
}

fn decode_range_checked(
    path: &Path,
    start: f64,
    end: f64,
    cancel: &CancellationToken,
) -> Result<DecodedRange> {
    let d = decode::decode_range_cancellable(path, start, end, cancel)
        .map_err(|e| about_file(path, e))?;
    if d.samples.is_empty() {
        return Err(EngineError::Range(RangeProblem::NoAudio {
            start_ms: ms(start),
            end_ms: ms(end),
        }));
    }
    Ok(d)
}

#[cfg(test)]
mod tests;
