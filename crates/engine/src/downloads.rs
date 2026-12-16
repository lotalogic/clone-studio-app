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

//! The download memory (`<root>/downloads/`): what was fetched from a link and
//! what was computed from it, so the same link is not downloaded or processed
//! again without asking.
//!
//! ```text
//! downloads/index.json        the index below (0600, written atomically)
//! downloads/media/            the audio of each video (yt-dlp, whole track)
//! downloads/isolation/<id>/   an isolation result (`crate::isolate`)
//! ```
//!
//! A **video** (any item a media link names) is keyed by yt-dlp's extractor
//! and the item's id, `extractor:id` (`media::MediaKey`; a YouTube link's
//! id is read from the link itself, any other link's from yt-dlp's probe,
//! and the links it was asked by are remembered with it); its records: the whole audio track (so any
//! range of it is cut locally), the ranges taken as voice excerpts, and the
//! isolations made, each with the separator and pipeline version that made
//! it. A **web file** (the page view's downloads) is keyed by its URL,
//! normalised ([`normalise_url`]); the file stays where it was saved, in
//! the user's folder, and is never deleted from here.
//!
//! Records are checked against the disk before they are offered (present,
//! same size); a record whose files are gone is dropped. The whole thing is
//! bounded by a size cap, least recently used video first, never a video in
//! use, never below one video. Local only: no tool lists it to a model.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

pub const DIR: &str = "downloads";
pub const INDEX_FILE: &str = "index.json";
pub const MEDIA_DIR: &str = "media";
pub const ISOLATION_DIR: &str = "isolation";
/// Bumped when the index's shape changes; an older version is migrated
/// when it is read ([`migrate`]), an unknown one reads as empty.
pub const INDEX_VERSION: u32 = 2;
/// The default cap (`downloads.maxGb`).
pub const DEFAULT_MAX_BYTES: u64 = 5_000_000_000;
/// Web files remembered at most (records only: the files are the user's).
pub const MAX_WEB_FILES: usize = 500;
/// The page view's former history, read once then removed.
pub const LEGACY_WEB_HISTORY: &str = "web-downloads.json";
/// Two ranges closer than this are the same range.
const SAME_RANGE_SECS: f64 = 0.05;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Index {
    pub version: u32,
    #[serde(default)]
    pub videos: Vec<VideoEntry>,
    #[serde(default)]
    pub files: Vec<WebFile>,
}

impl Default for Index {
    fn default() -> Self {
        Self {
            version: INDEX_VERSION,
            videos: Vec::new(),
            files: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoEntry {
    /// `extractor:id` (`media::MediaKey::as_key`; version 1 held a bare
    /// YouTube id).
    pub video_id: String,
    /// The links it was asked by, normalised, so the same link is
    /// recognised before yt-dlp is asked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
    /// The site's title, cleaned (untrusted text: shown, never obeyed).
    pub title: Option<String>,
    pub duration_secs: Option<f64>,
    pub audio: Option<AudioRecord>,
    #[serde(default)]
    pub excerpts: Vec<ExcerptRecord>,
    #[serde(default)]
    pub isolations: Vec<IsolationRecord>,
    pub created_ms: u64,
    pub last_used_ms: u64,
}

impl VideoEntry {
    /// Bytes on disk, as recorded.
    pub fn bytes(&self) -> u64 {
        self.audio.as_ref().map_or(0, |a| a.bytes)
            + self.isolations.iter().map(|i| i.bytes).sum::<u64>()
    }
}

/// The whole audio track, in `downloads/media/`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioRecord {
    /// File name in the media folder (`<id>.m4a`).
    pub file: String,
    /// yt-dlp's format, e.g. "140 m4a mp4a.40.2 129 kbps".
    pub format: String,
    pub bytes: u64,
    pub created_ms: u64,
}

/// A range taken as a voice excerpt (`clone_voice`, video mode).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExcerptRecord {
    pub start_secs: f64,
    pub end_secs: f64,
    pub created_ms: u64,
}

/// An isolation of a range (`isolate_voices`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IsolationRecord {
    pub result_id: String,
    pub start_secs: f64,
    pub end_secs: f64,
    pub separator: String,
    pub separator_revision: String,
    pub pipeline_version: u32,
    pub diarisation: String,
    pub voices: u32,
    pub bytes: u64,
    pub created_ms: u64,
}

/// A file the page view downloaded, where it was saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebFile {
    /// The normalised URL (`None`: migrated from the old history, which
    /// kept paths only).
    pub url: Option<String>,
    pub path: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub created_ms: u64,
    pub last_used_ms: u64,
}

/// What a request finds for a video ([`DownloadMemory::recall_video`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VideoRecall {
    pub title: Option<String>,
    pub duration_secs: Option<f64>,
    /// When its audio was downloaded (present and checked): any range of
    /// it is cut from there, without asking.
    pub audio_ms: Option<u64>,
    /// This exact request was done: the user is asked.
    pub done: Option<Done>,
    /// The same range isolated by an older separator or pipeline: not
    /// offered as equivalent; redone (its date).
    pub older_ms: Option<u64>,
    /// Records of this video whose files were gone or changed: dropped (the
    /// date of the download they described).
    pub gone_ms: Option<u64>,
    /// Bytes of what is kept for the video.
    pub bytes: u64,
}

/// The exact request, done before.
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    pub at_ms: u64,
    /// Voices found (an isolation).
    pub voices: Option<u32>,
    /// The isolation result to reopen.
    pub result_id: Option<String>,
}

/// What is wanted of a video.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Want<'a> {
    /// A range as a voice excerpt.
    Excerpt,
    /// An isolation of the range with this separator revision.
    Isolation { separator_revision: &'a str },
}

/// A web file already saved and still there.
#[derive(Debug, Clone, PartialEq)]
pub struct FileRecall {
    pub path: PathBuf,
    pub at_ms: u64,
    pub bytes: u64,
}

/// One line of the listing ("qu'est-ce que j'ai déjà téléchargé ?").
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Remembered {
    pub kind: &'static str,
    /// The video's title or the file's name.
    pub title: String,
    pub at_ms: u64,
    pub bytes: u64,
    /// "3 voix isolées" facts: isolations and their voices, excerpts.
    pub isolations: usize,
    pub voices: u32,
    pub excerpts: usize,
}

/// The memory's size, for Artifacts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub sources: usize,
    pub bytes: u64,
    pub max_bytes: u64,
    /// One video alone is over the cap: kept until replaced.
    pub over_cap: bool,
}

/// What [`DownloadMemory::clear`] removed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cleared {
    pub sources: usize,
    pub bytes: u64,
    /// In use by a workflow on screen: kept.
    pub kept: usize,
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// A site's title as shown: no control or bidi characters, one line, 120
/// characters at most.
pub fn clean_title(s: &str) -> String {
    let one: String = s
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| {
            !c.is_control()
                && !matches!(*c as u32, 0x200B..=0x200F | 0x202A..=0x202E | 0x2066..=0x2069 | 0xFEFF)
        })
        .collect();
    let one = one.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = one.chars().take(120).collect();
    if one.chars().count() > 120 {
        out.push('…');
    }
    out
}

/// Query parameters that only track where a link came from: stripped from a
/// web file's key (a conservative list; anything else is kept).
const TRACKING: &[&str] = &[
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_term",
    "utm_content",
    "utm_id",
    "gclid",
    "fbclid",
    "msclkid",
    "mc_cid",
    "mc_eid",
    "igshid",
    "si",
    "ref_src",
];

/// A web file's key: http(s) only, no fragment, no user info, host in
/// lower case, default port dropped, tracking parameters stripped (the
/// others kept in their order). `None` for anything else.
pub fn normalise_url(input: &str) -> Option<String> {
    let mut u = url::Url::parse(input.trim()).ok()?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none() {
        return None;
    }
    u.set_fragment(None);
    let _ = u.set_username("");
    let _ = u.set_password(None);
    let kept: Vec<(String, String)> = u
        .query_pairs()
        .filter(|(k, _)| {
            let k = k.to_ascii_lowercase();
            !TRACKING.contains(&k.as_str()) && !k.starts_with("utm_")
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if kept.is_empty() {
        u.set_query(None);
    } else {
        u.query_pairs_mut().clear().extend_pairs(kept);
    }
    Some(u.to_string())
}

/// A video's key read from the link alone: a YouTube link (`None` for any
/// other link, whose key only yt-dlp knows; see
/// [`DownloadMemory::key_for_link`]).
pub fn video_key(url: &str) -> Option<String> {
    crate::media::parse_youtube_url(url)
        .ok()
        .map(|id| crate::media::MediaKey::youtube(&id).as_key())
}

/// Links remembered per video at most.
const MAX_LINKS: usize = 20;

/// An index read in an older version, brought to [`INDEX_VERSION`]:
/// version 1 keyed videos by their bare YouTube id. `None`: a version this
/// build does not know.
pub fn migrate(mut index: Index) -> Option<Index> {
    if index.version == 1 {
        for v in &mut index.videos {
            if let Some(k) = crate::media::MediaKey::from_stored(&v.video_id) {
                v.video_id = k.as_key();
            }
        }
        index.version = 2;
    }
    (index.version == INDEX_VERSION).then_some(index)
}

fn same_range(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < SAME_RANGE_SECS && (a.1 - b.1).abs() < SAME_RANGE_SECS
}

fn restrict(path: &Path, dir: bool) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if dir { 0o700 } else { 0o600 };
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = (path, dir);
}

/// The memory. One per data root; its methods block (small files), so
/// async callers run them on blocking threads.
pub struct DownloadMemory {
    root: PathBuf,
    lock: Mutex<()>,
    max_bytes: AtomicU64,
    held: Mutex<HashMap<String, usize>>,
}

/// A video in use (a running workflow, a result on screen): never evicted
/// or cleared while held.
pub struct Hold<'a> {
    memory: &'a DownloadMemory,
    video_id: String,
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        self.memory.release(&self.video_id);
    }
}

/// [`Hold`] without the borrow, for holders that live in app state.
pub struct OwnedHold {
    memory: std::sync::Arc<DownloadMemory>,
    video_id: String,
}

impl Drop for OwnedHold {
    fn drop(&mut self) {
        self.memory.release(&self.video_id);
    }
}

impl DownloadMemory {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            lock: Mutex::new(()),
            max_bytes: AtomicU64::new(DEFAULT_MAX_BYTES),
            held: Mutex::new(HashMap::new()),
        }
    }

    pub fn dir(&self) -> PathBuf {
        self.root.join(DIR)
    }

    pub fn media_dir(&self) -> PathBuf {
        self.dir().join(MEDIA_DIR)
    }

    pub fn isolation_dir(&self) -> PathBuf {
        self.dir().join(ISOLATION_DIR)
    }

    fn index_path(&self) -> PathBuf {
        self.dir().join(INDEX_FILE)
    }

    pub fn max_bytes(&self) -> u64 {
        self.max_bytes.load(Ordering::Relaxed)
    }

    /// The cap (`downloads.maxGb`); evicts at once if over it.
    pub fn set_max_bytes(&self, bytes: u64) {
        self.max_bytes.store(bytes.max(1), Ordering::Relaxed);
        self.enforce_cap();
    }

    pub fn hold(&self, video_id: &str) -> Hold<'_> {
        *self
            .held
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(video_id.to_string())
            .or_default() += 1;
        Hold {
            memory: self,
            video_id: video_id.to_string(),
        }
    }

    pub fn hold_owned(self: &std::sync::Arc<Self>, video_id: &str) -> OwnedHold {
        std::mem::forget(self.hold(video_id));
        OwnedHold {
            memory: self.clone(),
            video_id: video_id.to_string(),
        }
    }

    fn release(&self, video_id: &str) {
        let mut g = self.held.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = g.get_mut(video_id) {
            *n -= 1;
            if *n == 0 {
                g.remove(video_id);
            }
        }
    }

    fn is_held(&self, video_id: &str) -> bool {
        self.held
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(video_id)
    }

    fn guard(&self) -> std::sync::MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The index on disk; missing, unreadable, corrupt or of another
    /// version: empty (a warning, never a failure).
    pub fn load(&self) -> Index {
        let path = self.index_path();
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Index::default(),
            Err(e) => {
                log::warn!("download memory: unreadable index ({e}); starting empty");
                return Index::default();
            }
        };
        match serde_json::from_slice::<Index>(&bytes) {
            Ok(i) if i.version == INDEX_VERSION => i,
            Ok(i) => {
                let v = i.version;
                match migrate(i) {
                    Some(i) => {
                        log::info!("download memory: index version {v} migrated");
                        i
                    }
                    None => {
                        log::warn!("download memory: index version {v} unknown; starting empty");
                        Index::default()
                    }
                }
            }
            Err(e) => {
                log::warn!("download memory: corrupt index ({e}); starting empty");
                Index::default()
            }
        }
    }

    fn save(&self, index: &Index) -> std::io::Result<()> {
        let dir = self.dir();
        std::fs::create_dir_all(&dir)?;
        restrict(&dir, true);
        let tmp = dir.join(format!(".{INDEX_FILE}.tmp"));
        std::fs::write(&tmp, serde_json::to_vec_pretty(index)?)?;
        restrict(&tmp, false);
        std::fs::rename(&tmp, self.index_path())
    }

    fn update<T>(&self, f: impl FnOnce(&mut Index) -> T) -> T {
        let _g = self.guard();
        let mut index = self.load();
        let out = f(&mut index);
        if let Err(e) = self.save(&index) {
            log::warn!("download memory: could not save the index: {e}");
        }
        out
    }

    fn media_ok(&self, a: &AudioRecord) -> bool {
        let ok_name = !a.file.contains(['/', '\\']) && !a.file.starts_with('.');
        ok_name
            && std::fs::metadata(self.media_dir().join(&a.file))
                .is_ok_and(|m| m.is_file() && m.len() == a.bytes)
    }

    fn isolation_ok(&self, r: &IsolationRecord) -> bool {
        crate::isolate::load_cached(&self.root, &r.result_id).is_some()
    }

    /// What exists for `video_id` and the request: checked on disk first;
    /// records whose files are gone are dropped (their date in `gone_ms`).
    pub fn recall_video(
        &self,
        video_id: &str,
        start: f64,
        end: f64,
        want: Want<'_>,
    ) -> VideoRecall {
        self.update(|index| {
            let Some(e) = index.videos.iter_mut().find(|v| v.video_id == video_id) else {
                return VideoRecall::default();
            };
            let mut out = VideoRecall {
                title: e.title.clone(),
                duration_secs: e.duration_secs,
                ..Default::default()
            };
            if let Some(a) = &e.audio {
                if self.media_ok(a) {
                    out.audio_ms = Some(a.created_ms);
                } else {
                    out.gone_ms = Some(a.created_ms);
                    e.audio = None;
                    // Excerpts were cut from that audio: nothing of them
                    // stays to reuse.
                    e.excerpts.clear();
                }
            }
            let before = e.isolations.len();
            let mut gone = None;
            e.isolations.retain(|r| {
                let ok = self.isolation_ok(r);
                if !ok {
                    gone = Some(r.created_ms);
                }
                ok
            });
            if e.isolations.len() != before {
                out.gone_ms = out.gone_ms.or(gone);
            }
            match want {
                Want::Excerpt => {
                    if out.audio_ms.is_some()
                        && let Some(x) = e
                            .excerpts
                            .iter()
                            .rev()
                            .find(|x| same_range((x.start_secs, x.end_secs), (start, end)))
                    {
                        out.done = Some(Done {
                            at_ms: x.created_ms,
                            voices: None,
                            result_id: None,
                        });
                    }
                }
                Want::Isolation { separator_revision } => {
                    let current = |r: &&IsolationRecord| {
                        r.pipeline_version == crate::isolate::PIPELINE_VERSION
                            && r.separator_revision == separator_revision
                    };
                    let same: Vec<&IsolationRecord> = e
                        .isolations
                        .iter()
                        .filter(|r| same_range((r.start_secs, r.end_secs), (start, end)))
                        .collect();
                    if let Some(r) = same.iter().rev().find(|r| current(r)) {
                        out.done = Some(Done {
                            at_ms: r.created_ms,
                            voices: Some(r.voices),
                            result_id: Some(r.result_id.clone()),
                        });
                    } else if let Some(r) = same.last() {
                        out.older_ms = Some(r.created_ms);
                    }
                }
            }
            out.bytes = e.bytes();
            out
        })
    }

    fn entry<'a>(index: &'a mut Index, video_id: &str) -> &'a mut VideoEntry {
        let now = now_ms();
        if let Some(i) = index.videos.iter().position(|v| v.video_id == video_id) {
            let e = &mut index.videos[i];
            e.last_used_ms = now;
            return e;
        }
        index.videos.push(VideoEntry {
            video_id: video_id.to_string(),
            links: Vec::new(),
            title: None,
            duration_secs: None,
            audio: None,
            excerpts: Vec::new(),
            isolations: Vec::new(),
            created_ms: now,
            last_used_ms: now,
        });
        index.videos.last_mut().expect("just pushed")
    }

    /// The video's audio is in the media folder (new or replaced): the
    /// record follows. `downloaded` false: it was already there (a touch).
    #[allow(clippy::too_many_arguments)]
    pub fn record_audio(
        &self,
        video_id: &str,
        title: Option<&str>,
        duration_secs: f64,
        file: &str,
        format: &str,
        bytes: u64,
        downloaded: bool,
    ) {
        self.update(|index| {
            let e = Self::entry(index, video_id);
            if let Some(t) = title {
                e.title = Some(clean_title(t));
            }
            e.duration_secs = Some(duration_secs);
            let same = e
                .audio
                .as_ref()
                .is_some_and(|a| a.file == file && a.bytes == bytes);
            if downloaded || !same {
                e.audio = Some(AudioRecord {
                    file: file.to_string(),
                    format: format.to_string(),
                    bytes,
                    created_ms: now_ms(),
                });
            }
        });
        self.enforce_cap();
    }

    /// The video was asked by `link` (normalised): remembered, so the same
    /// link finds it again without asking yt-dlp.
    pub fn record_link(&self, video_id: &str, link: &str) {
        let Some(link) = normalise_url(link) else {
            return;
        };
        self.update(|index| {
            let e = Self::entry(index, video_id);
            if !e.links.contains(&link) {
                e.links.push(link);
                if e.links.len() > MAX_LINKS {
                    e.links.remove(0);
                }
            }
        });
    }

    /// The key of the video `url` names: read from a YouTube link, else
    /// found among the links remembered.
    pub fn key_for_link(&self, url: &str) -> Option<String> {
        if let Some(k) = video_key(url) {
            return Some(k);
        }
        let link = crate::media::parse_media_link(url).ok()?.remembered();
        let index = {
            let _g = self.guard();
            self.load()
        };
        index
            .videos
            .iter()
            .find(|v| v.links.contains(&link))
            .map(|v| v.video_id.clone())
    }

    /// A range of the video was taken as a voice excerpt.
    pub fn record_excerpt(&self, video_id: &str, start: f64, end: f64) {
        self.update(|index| {
            let e = Self::entry(index, video_id);
            e.excerpts
                .retain(|x| !same_range((x.start_secs, x.end_secs), (start, end)));
            e.excerpts.push(ExcerptRecord {
                start_secs: start,
                end_secs: end,
                created_ms: now_ms(),
            });
            if e.excerpts.len() > 50 {
                e.excerpts.remove(0);
            }
        });
    }

    /// An isolation of the video completed: it replaces any record of the
    /// same range (an older version, or the one redone), whose folder goes.
    pub fn record_isolation(&self, video_id: &str, r: IsolationRecord) {
        let removed = self.update(|index| {
            let e = Self::entry(index, video_id);
            let mut removed = Vec::new();
            e.isolations.retain(|x| {
                let replaced = same_range((x.start_secs, x.end_secs), (r.start_secs, r.end_secs))
                    && x.result_id != r.result_id;
                if replaced {
                    removed.push(x.result_id.clone());
                }
                !replaced && x.result_id != r.result_id
            });
            e.isolations.push(r);
            removed
        });
        for id in removed {
            self.remove_isolation_dir(&id);
        }
        self.enforce_cap();
    }

    /// The isolation result was opened again.
    pub fn touch_video(&self, video_id: &str) {
        self.update(|index| {
            if let Some(e) = index.videos.iter_mut().find(|v| v.video_id == video_id) {
                e.last_used_ms = now_ms();
            }
        });
    }

    fn remove_isolation_dir(&self, id: &str) {
        if crate::isolate::valid_id(id) {
            let d = self.isolation_dir().join(id);
            if let Err(e) = std::fs::remove_dir_all(&d)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                log::warn!("download memory: could not remove an isolation: {e}");
            }
        }
    }

    fn remove_entry_files(&self, e: &VideoEntry) {
        if let Some(a) = &e.audio
            && !a.file.contains(['/', '\\'])
            && !a.file.starts_with('.')
        {
            let _ = std::fs::remove_file(self.media_dir().join(&a.file));
            if let Some(id) = a.file.split('.').next() {
                let _ = std::fs::remove_file(self.media_dir().join(format!("{id}.json")));
            }
        }
        for r in &e.isolations {
            self.remove_isolation_dir(&r.result_id);
        }
    }

    /// Least recently used videos out, whole, until the total is under the
    /// cap; never one held, never the most recent one. Returns how many.
    pub fn enforce_cap(&self) -> usize {
        let max = self.max_bytes();
        let evicted = self.update(|index| {
            let mut total: u64 = index.videos.iter().map(VideoEntry::bytes).sum();
            if total <= max {
                return Vec::new();
            }
            let newest = index
                .videos
                .iter()
                .max_by_key(|v| v.last_used_ms)
                .map(|v| v.video_id.clone());
            let mut order: Vec<(u64, String)> = index
                .videos
                .iter()
                .filter(|v| Some(&v.video_id) != newest.as_ref() && !self.is_held(&v.video_id))
                .map(|v| (v.last_used_ms, v.video_id.clone()))
                .collect();
            order.sort();
            let mut out = Vec::new();
            for (_, id) in order {
                if total <= max {
                    break;
                }
                if let Some(i) = index.videos.iter().position(|v| v.video_id == id) {
                    let e = index.videos.remove(i);
                    total = total.saturating_sub(e.bytes());
                    out.push(e);
                }
            }
            out
        });
        for e in &evicted {
            self.remove_entry_files(e);
            log::info!("download memory: a video evicted ({} bytes)", e.bytes());
        }
        evicted.len()
    }

    /// Sources, size and cap, for Artifacts.
    pub fn summary(&self) -> Summary {
        let index = {
            let _g = self.guard();
            self.load()
        };
        let bytes: u64 = index.videos.iter().map(VideoEntry::bytes).sum();
        let max = self.max_bytes();
        Summary {
            sources: index.videos.len() + index.files.len(),
            bytes,
            max_bytes: max,
            over_cap: bytes > max,
        }
    }

    /// Everything remembered, most recent first (the listing scene).
    pub fn list(&self) -> Vec<Remembered> {
        let index = {
            let _g = self.guard();
            self.load()
        };
        let mut out: Vec<Remembered> = index
            .videos
            .iter()
            .map(|v| Remembered {
                kind: "video",
                title: v.title.clone().unwrap_or_else(|| v.video_id.clone()),
                at_ms: v.last_used_ms,
                bytes: v.bytes(),
                isolations: v.isolations.len(),
                voices: v.isolations.iter().map(|i| i.voices).max().unwrap_or(0),
                excerpts: v.excerpts.len(),
            })
            .chain(index.files.iter().map(|f| {
                Remembered {
                    kind: "file",
                    title: clean_title(
                        &Path::new(&f.path)
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                    ),
                    at_ms: f.last_used_ms,
                    bytes: f.bytes,
                    isolations: 0,
                    voices: 0,
                    excerpts: 0,
                }
            }))
            .collect();
        out.sort_by_key(|r| std::cmp::Reverse(r.at_ms));
        out
    }

    /// Empties the memory: the cached audio, the isolation results and the
    /// index. Never the files saved in the user's folders, never a voice
    /// cloned from them (a voice keeps its own profile and source). A video
    /// in use is kept.
    pub fn clear(&self) -> Cleared {
        let (gone, kept) = self.update(|index| {
            let (kept, gone): (Vec<VideoEntry>, Vec<VideoEntry>) =
                std::mem::take(&mut index.videos)
                    .into_iter()
                    .partition(|v| self.is_held(&v.video_id));
            let files = std::mem::take(&mut index.files).len();
            index.videos = kept;
            ((gone, files), index.videos.clone())
        });
        let (gone, files) = gone;
        let mut out = Cleared {
            sources: gone.len() + files,
            bytes: gone.iter().map(VideoEntry::bytes).sum(),
            kept: kept.len(),
        };
        for e in &gone {
            self.remove_entry_files(e);
        }
        // Whatever no record names (an import cut short, a stray file).
        out.bytes += self.remove_untracked(&kept);
        out
    }

    /// Files and folders under the memory that no record names: removed.
    fn remove_untracked(&self, videos: &[VideoEntry]) -> u64 {
        let mut freed = 0;
        let keep_media: Vec<String> = videos
            .iter()
            .filter_map(|v| v.audio.as_ref())
            .flat_map(|a| {
                let id = a.file.split('.').next().unwrap_or_default().to_string();
                [a.file.clone(), format!("{id}.json")]
            })
            .collect();
        if let Ok(rd) = std::fs::read_dir(self.media_dir()) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !keep_media.contains(&name) {
                    freed += crate::artifacts::disk_usage(&e.path()).unwrap_or(0);
                    let _ = if e.path().is_dir() {
                        std::fs::remove_dir_all(e.path())
                    } else {
                        std::fs::remove_file(e.path())
                    };
                }
            }
        }
        let keep_iso: Vec<&str> = videos
            .iter()
            .flat_map(|v| v.isolations.iter().map(|r| r.result_id.as_str()))
            .collect();
        if let Ok(rd) = std::fs::read_dir(self.isolation_dir()) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !keep_iso.contains(&name.as_str()) {
                    freed += crate::artifacts::disk_usage(&e.path()).unwrap_or(0);
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
        freed
    }

    /// At app start: the former session-only caches (`cache/media`,
    /// `cache/isolation`) go, the page view's old history is migrated once,
    /// records whose files are gone are dropped, files no record names are
    /// removed, and the cap is applied.
    pub fn startup(&self) {
        for legacy in ["media", crate::isolate::CACHE_DIR] {
            let d = self.root.join("cache").join(legacy);
            if d.exists() && std::fs::remove_dir_all(&d).is_ok() {
                log::info!("download memory: the former cache/{legacy} removed");
            }
        }
        self.migrate_web_history();
        let videos = self.update(|index| {
            for v in &mut index.videos {
                if v.audio.as_ref().is_some_and(|a| !self.media_ok(a)) {
                    v.audio = None;
                    v.excerpts.clear();
                }
                v.isolations.retain(|r| self.isolation_ok(r));
            }
            index
                .videos
                .retain(|v| v.audio.is_some() || !v.isolations.is_empty());
            index.videos.clone()
        });
        let freed = self.remove_untracked(&videos);
        if freed > 0 {
            log::info!("download memory: {freed} bytes no record named removed");
        }
        self.enforce_cap();
    }

    /// `web-downloads.json` (paths only, newest first) becomes records,
    /// then is removed: the registry is the one memory.
    pub fn migrate_web_history(&self) -> usize {
        let old = self.root.join(LEGACY_WEB_HISTORY);
        let Ok(bytes) = std::fs::read(&old) else {
            return 0;
        };
        let paths: Vec<String> = serde_json::from_slice(&bytes).unwrap_or_default();
        let n = self.update(|index| {
            let mut n = 0;
            for p in paths.iter().rev() {
                if index.files.iter().any(|f| &f.path == p) {
                    continue;
                }
                let meta = std::fs::metadata(p).ok();
                let at = meta
                    .as_ref()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_millis() as u64);
                index.files.insert(
                    0,
                    WebFile {
                        url: None,
                        path: p.clone(),
                        bytes: meta.map_or(0, |m| m.len()),
                        sha256: None,
                        created_ms: at,
                        last_used_ms: at,
                    },
                );
                n += 1;
            }
            index.files.truncate(MAX_WEB_FILES);
            n
        });
        if let Err(e) = std::fs::remove_file(&old) {
            log::warn!("download memory: could not remove {LEGACY_WEB_HISTORY}: {e}");
        }
        n
    }

    /// A web file saved: newest first; the same URL's older record goes
    /// (the old file stays where it is).
    pub fn record_file(&self, url: Option<&str>, path: &Path, bytes: u64) {
        let key = url.and_then(normalise_url);
        let path = path.to_string_lossy().into_owned();
        self.update(|index| {
            index
                .files
                .retain(|f| f.path != path && (key.is_none() || f.url != key));
            let now = now_ms();
            index.files.insert(
                0,
                WebFile {
                    url: key,
                    path,
                    bytes,
                    sha256: None,
                    created_ms: now,
                    last_used_ms: now,
                },
            );
            index.files.truncate(MAX_WEB_FILES);
        });
    }

    /// The content hash of a saved file, once computed (in the background).
    pub fn set_file_hash(&self, path: &Path, sha256: &str) {
        let path = path.to_string_lossy().into_owned();
        self.update(|index| {
            if let Some(f) = index.files.iter_mut().find(|f| f.path == path) {
                f.sha256 = Some(sha256.to_string());
            }
        });
    }

    /// The file saved from `url` before, if it is still where it was saved
    /// with the same size; a record whose file is gone or changed is
    /// dropped.
    pub fn recall_file(&self, url: &str) -> Option<FileRecall> {
        let key = normalise_url(url)?;
        self.update(|index| {
            let i = index
                .files
                .iter()
                .position(|f| f.url.as_ref() == Some(&key))?;
            let f = &index.files[i];
            let ok = std::fs::metadata(&f.path).is_ok_and(|m| m.is_file() && m.len() == f.bytes);
            if !ok {
                index.files.remove(i);
                return None;
            }
            Some(FileRecall {
                path: PathBuf::from(&f.path),
                at_ms: f.created_ms,
                bytes: f.bytes,
            })
        })
    }

    /// Saved files' paths, most recent first (the page view's history).
    pub fn file_paths(&self) -> Vec<String> {
        let _g = self.guard();
        self.load().files.into_iter().map(|f| f.path).collect()
    }
}

/// SHA-256 of a file, hex. Blocking.
pub fn file_sha256(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "aqz-KE-bpKQ";

    fn mem() -> (tempfile::TempDir, DownloadMemory) {
        let t = tempfile::tempdir().unwrap();
        let m = DownloadMemory::new(t.path());
        (t, m)
    }

    fn put_audio(m: &DownloadMemory, id: &str, bytes: usize) {
        std::fs::create_dir_all(m.media_dir()).unwrap();
        std::fs::write(m.media_dir().join(format!("{id}.m4a")), vec![1u8; bytes]).unwrap();
        std::fs::write(m.media_dir().join(format!("{id}.json")), b"{}").unwrap();
        m.record_audio(
            id,
            Some("Iron\u{202E} Man\n"),
            300.0,
            &format!("{id}.m4a"),
            "140",
            bytes as u64,
            true,
        );
    }

    fn put_isolation(m: &DownloadMemory, id: &str, rev: &str, start: f64, end: f64) -> String {
        let rid = crate::isolate::result_id(id, start, end, rev);
        let dir = m.isolation_dir().join(&rid);
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["original.wav", "vocals.wav"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        let r = crate::isolate::IsolationResult {
            id: rid.clone(),
            version: crate::isolate::PIPELINE_VERSION,
            video: crate::isolate::IsolatedVideo {
                url: format!("https://www.youtube.com/watch?v={id}"),
                video_id: id.into(),
                title: None,
                start_secs: start,
                end_secs: end,
            },
            method: crate::isolate::IsolationMethod {
                separator: "sep".into(),
                separator_revision: rev.into(),
                diarisation: crate::isolate::METHOD_WINDOWS.into(),
            },
            duration_secs: end - start,
            original_file: "original.wav".into(),
            vocals_file: "vocals.wav".into(),
            voices: vec![],
            discarded: vec![],
            sortformer_speakers: None,
            overlap_secs: None,
            timings: Default::default(),
            created_ms: 0,
        };
        std::fs::write(dir.join("result.json"), serde_json::to_vec(&r).unwrap()).unwrap();
        m.record_isolation(
            id,
            IsolationRecord {
                result_id: rid.clone(),
                start_secs: start,
                end_secs: end,
                separator: "sep".into(),
                separator_revision: rev.into(),
                pipeline_version: crate::isolate::PIPELINE_VERSION,
                diarisation: crate::isolate::METHOD_WINDOWS.into(),
                voices: 2,
                bytes: 100,
                created_ms: now_ms(),
            },
        );
        rid
    }

    #[test]
    fn video_links_map_to_one_key() {
        for s in [
            "https://youtu.be/aqz-KE-bpKQ",
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ&t=47s",
            "https://youtube.com/shorts/aqz-KE-bpKQ?feature=share",
            "https://music.youtube.com/watch?v=aqz-KE-bpKQ&list=RD",
            "https://m.youtube.com/watch?v=aqz-KE-bpKQ&utm_source=x&si=abc",
            "youtu.be/aqz-KE-bpKQ?si=xyz",
        ] {
            assert_eq!(
                video_key(s).as_deref(),
                Some(format!("youtube:{ID}").as_str()),
                "{s}"
            );
        }
        assert_eq!(video_key("https://vimeo.com/123"), None);
    }

    #[test]
    fn a_version_1_index_is_migrated_to_extractor_keys() {
        let (_t, m) = mem();
        std::fs::create_dir_all(m.dir()).unwrap();
        // As version 1 wrote it: a bare YouTube id.
        let v1 = serde_json::json!({
            "version": 1,
            "videos": [{
                "videoId": ID, "title": "t", "durationSecs": 300.0,
                "audio": {"file": format!("{ID}.m4a"), "format": "140", "bytes": 3, "createdMs": 1},
                "excerpts": [], "isolations": [], "createdMs": 1, "lastUsedMs": 2,
            }],
            "files": [],
        });
        std::fs::write(m.index_path(), serde_json::to_vec(&v1).unwrap()).unwrap();
        let i = m.load();
        assert_eq!(i.version, INDEX_VERSION);
        assert_eq!(i.videos[0].video_id, format!("youtube:{ID}"));
        assert_eq!(
            i.videos[0].audio.as_ref().unwrap().file,
            format!("{ID}.m4a"),
            "the file keeps its name"
        );
        // A YouTube link finds it by the migrated key.
        assert_eq!(
            m.key_for_link(&format!("https://youtu.be/{ID}")),
            Some(format!("youtube:{ID}"))
        );
    }

    #[test]
    fn another_sites_link_is_remembered_with_its_key() {
        let (_t, m) = mem();
        let link = "https://media.example.org/watch?v=abc&utm_source=x";
        assert_eq!(m.key_for_link(link), None, "only yt-dlp knows it yet");
        m.record_link("generic:abc", link);
        assert_eq!(m.key_for_link(link), Some("generic:abc".into()));
        assert_eq!(
            m.key_for_link("https://media.example.org/watch?v=abc#t=4"),
            Some("generic:abc".into()),
            "the same link, normalised"
        );
        assert_eq!(
            m.key_for_link("https://media.example.org/watch?v=xyz"),
            None
        );
    }

    #[test]
    fn web_urls_are_normalised_conservatively() {
        let n = |s: &str| normalise_url(s);
        assert_eq!(
            n("https://EXAMPLE.com:443/a/f.pdf?utm_source=x&id=3&fbclid=y#top").as_deref(),
            Some("https://example.com/a/f.pdf?id=3")
        );
        assert_eq!(
            n("https://example.com/f.zip?b=2&a=1").as_deref(),
            Some("https://example.com/f.zip?b=2&a=1"),
            "order and other parameters kept"
        );
        assert_eq!(
            n("https://user:pw@example.com/f").as_deref(),
            Some("https://example.com/f")
        );
        assert_eq!(
            n("http://example.com/x?gclid=1").as_deref(),
            Some("http://example.com/x")
        );
        assert_eq!(n("ftp://example.com/x"), None);
        assert_eq!(n("file:///etc/passwd"), None);
        assert_eq!(n("not a url"), None);
        assert_ne!(n("https://example.com/a"), n("https://example.com/b"));
    }

    #[test]
    fn titles_are_cleaned() {
        assert_eq!(clean_title("Iron\u{202E} Man\n\tpart 2"), "Iron Man part 2");
        assert_eq!(clean_title(&"x".repeat(200)).chars().count(), 121);
    }

    #[test]
    fn audio_then_excerpt_then_exact_range_is_done() {
        let (_t, m) = mem();
        assert_eq!(
            m.recall_video(ID, 10.0, 20.0, Want::Excerpt),
            VideoRecall::default()
        );
        put_audio(&m, ID, 1000);
        let r = m.recall_video(ID, 10.0, 20.0, Want::Excerpt);
        assert!(
            r.audio_ms.is_some() && r.done.is_none(),
            "contained: reused, not asked"
        );
        assert_eq!(r.title.as_deref(), Some("Iron Man"));
        m.record_excerpt(ID, 10.0, 20.0);
        let r = m.recall_video(ID, 10.01, 20.0, Want::Excerpt);
        assert!(r.done.is_some(), "the same range: asked");
        assert!(
            m.recall_video(ID, 11.0, 20.0, Want::Excerpt).done.is_none(),
            "another range of the same audio"
        );
        // The file is gone: the record is dropped, with its date.
        std::fs::remove_file(m.media_dir().join(format!("{ID}.m4a"))).unwrap();
        let r = m.recall_video(ID, 10.0, 20.0, Want::Excerpt);
        assert!(r.audio_ms.is_none() && r.done.is_none() && r.gone_ms.is_some());
        assert!(
            m.recall_video(ID, 10.0, 20.0, Want::Excerpt)
                .gone_ms
                .is_none(),
            "said once"
        );
    }

    #[test]
    fn a_changed_file_is_not_offered() {
        let (_t, m) = mem();
        put_audio(&m, ID, 1000);
        std::fs::write(m.media_dir().join(format!("{ID}.m4a")), b"short").unwrap();
        let r = m.recall_video(ID, 0.0, 10.0, Want::Excerpt);
        assert!(r.audio_ms.is_none() && r.gone_ms.is_some());
    }

    #[test]
    fn isolations_match_the_version_and_range() {
        let (_t, m) = mem();
        put_audio(&m, ID, 1000);
        let old = put_isolation(&m, ID, "rev-old", 47.0, 167.0);
        let want = Want::Isolation {
            separator_revision: "rev-new",
        };
        let r = m.recall_video(ID, 47.0, 167.0, want);
        assert!(
            r.done.is_none() && r.older_ms.is_some(),
            "an older version is not equivalent"
        );
        let new = put_isolation(&m, ID, "rev-new", 47.0, 167.0);
        let r = m.recall_video(ID, 47.0, 167.0, want);
        let d = r.done.unwrap();
        assert_eq!(
            (d.voices, d.result_id.as_deref()),
            (Some(2), Some(new.as_str()))
        );
        assert!(
            !m.isolation_dir().join(&old).exists(),
            "the replaced result's folder goes"
        );
        assert!(r.older_ms.is_none());
        // Another range: only the audio.
        let r = m.recall_video(ID, 0.0, 120.0, want);
        assert!(r.done.is_none() && r.audio_ms.is_some());
        // Its files gone: dropped.
        std::fs::remove_file(m.isolation_dir().join(&new).join("vocals.wav")).unwrap();
        let r = m.recall_video(ID, 47.0, 167.0, want);
        assert!(r.done.is_none() && r.gone_ms.is_some());
    }

    #[test]
    fn the_cap_evicts_least_recently_used_whole_videos_never_held_or_alone() {
        let (_t, m) = mem();
        m.max_bytes.store(2500, Ordering::Relaxed);
        put_audio(&m, "video000001", 1000);
        std::thread::sleep(std::time::Duration::from_millis(3));
        put_audio(&m, "video000002", 1000);
        std::thread::sleep(std::time::Duration::from_millis(3));
        // Video 1 used again: video 2 is now the least recent.
        m.record_excerpt("video000001", 1.0, 5.0);
        std::thread::sleep(std::time::Duration::from_millis(3));
        {
            let _held = m.hold("video000002");
            put_audio(&m, "video000003", 1000);
            // Over the cap, but video 2 is in use: video 1 goes instead.
            let ids: Vec<String> = m.load().videos.into_iter().map(|v| v.video_id).collect();
            assert_eq!(ids, ["video000002", "video000003"]);
        }
        assert!(!m.media_dir().join("video000001.m4a").exists());
        // One video bigger than the cap alone is kept until replaced.
        m.set_max_bytes(10);
        let ids: Vec<String> = m.load().videos.into_iter().map(|v| v.video_id).collect();
        assert_eq!(ids, ["video000003"]);
        let s = m.summary();
        assert!(s.over_cap && s.sources == 1 && s.bytes == 1000);
    }

    #[test]
    fn a_corrupt_or_foreign_index_reads_as_empty() {
        let (_t, m) = mem();
        std::fs::create_dir_all(m.dir()).unwrap();
        std::fs::write(m.index_path(), b"{not json").unwrap();
        assert_eq!(m.load(), Index::default());
        std::fs::write(m.index_path(), br#"{"version": 99, "videos": []}"#).unwrap();
        assert_eq!(m.load(), Index::default());
        // Recording over it works and is private.
        put_audio(&m, ID, 10);
        assert_eq!(m.load().videos.len(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(m.index_path())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn startup_drops_legacy_caches_untracked_files_and_migrates_the_web_history() {
        let (t, m) = mem();
        let root = t.path();
        std::fs::create_dir_all(root.join("cache/media")).unwrap();
        std::fs::create_dir_all(root.join("cache/isolation/x")).unwrap();
        put_audio(&m, ID, 10);
        std::fs::write(m.media_dir().join("stray.m4a.part"), b"x").unwrap();
        std::fs::create_dir_all(m.isolation_dir().join("orphan")).unwrap();
        let saved = root.join("song.ogg");
        std::fs::write(&saved, b"abc").unwrap();
        std::fs::write(
            root.join(LEGACY_WEB_HISTORY),
            serde_json::to_vec(&[saved.to_str().unwrap(), "/gone/old.pdf"]).unwrap(),
        )
        .unwrap();
        m.startup();
        assert!(!root.join("cache/media").exists() && !root.join("cache/isolation").exists());
        assert!(!m.media_dir().join("stray.m4a.part").exists());
        assert!(!m.isolation_dir().join("orphan").exists());
        assert!(m.media_dir().join(format!("{ID}.m4a")).exists());
        assert!(!root.join(LEGACY_WEB_HISTORY).exists(), "read once");
        assert_eq!(m.file_paths(), [saved.to_str().unwrap(), "/gone/old.pdf"]);
        assert_eq!(m.migrate_web_history(), 0);
    }

    #[test]
    fn web_files_are_recalled_while_unchanged_and_never_deleted() {
        let (t, m) = mem();
        let f = t.path().join("report.pdf");
        std::fs::write(&f, b"12345").unwrap();
        m.record_file(
            Some("https://example.com/report.pdf?utm_source=a#p2"),
            &f,
            5,
        );
        let r = m.recall_file("https://example.com/report.pdf").unwrap();
        assert_eq!((r.path.as_path(), r.bytes), (f.as_path(), 5));
        assert!(m.recall_file("https://example.com/other.pdf").is_none());
        // Clearing forgets it, the file stays.
        let c = m.clear();
        assert_eq!(c.sources, 1);
        assert!(f.exists());
        assert!(m.recall_file("https://example.com/report.pdf").is_none());
        // Recorded again, then changed on disk: dropped.
        m.record_file(Some("https://example.com/report.pdf"), &f, 5);
        std::fs::write(&f, b"changed!").unwrap();
        assert!(m.recall_file("https://example.com/report.pdf").is_none());
        assert!(m.file_paths().is_empty());
    }

    #[test]
    fn clear_removes_audio_and_isolations_but_keeps_what_is_held() {
        let (_t, m) = mem();
        put_audio(&m, ID, 100);
        put_isolation(&m, ID, "rev", 0.0, 60.0);
        put_audio(&m, "video000009", 50);
        let held = m.hold("video000009");
        let c = m.clear();
        assert_eq!((c.sources, c.kept), (1, 1));
        assert!(!m.media_dir().join(format!("{ID}.m4a")).exists());
        assert!(m.media_dir().join("video000009.m4a").exists());
        assert_eq!(std::fs::read_dir(m.isolation_dir()).unwrap().count(), 0);
        drop(held);
        let c = m.clear();
        assert_eq!(c.sources, 1);
        assert_eq!(m.summary().sources, 0);
        let listed = m.list();
        assert!(listed.is_empty());
    }
}
