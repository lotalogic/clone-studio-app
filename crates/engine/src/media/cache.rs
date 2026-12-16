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

//! `<root>/downloads/media/`: the audio of each item downloaded, so another
//! range of it is not downloaded again. Files are named by the item's
//! stem ([`MediaKey::stem`]: a YouTube id as before, else a hash of the
//! key).
//!
//! ```text
//! <stem>.json          CachedVideo, written last: its presence means complete
//! <stem>.<ext>         the downloaded audio (m4a, mp4, mp3, webm, ogg...)
//! <stem>.<ext>.part*   a download in progress (yt-dlp adds its own .part)
//! .<stem>.info.json    the probe JSON handed to yt-dlp, removed after use
//! ```

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::url::{MediaKey, is_stem};

/// Links remembered per item at most (the shapes it was asked by).
const MAX_LINKS: usize = 20;

/// What we remember about a cached item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedVideo {
    /// The file stem.
    pub id: String,
    /// `extractor:id`; absent in files written before other sites were
    /// accepted (a YouTube id then).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The links it was asked by (normalised), so the same link finds it
    /// without asking yt-dlp again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
    pub title: Option<String>,
    pub duration_secs: f64,
    /// The audio file's extension.
    pub ext: String,
    /// For logs, e.g. "140 m4a mp4a.40.2 129 kbps".
    pub format: String,
}

impl CachedVideo {
    /// Its key (a bare YouTube id for files written before).
    pub fn media_key(&self) -> Option<MediaKey> {
        MediaKey::from_stored(self.key.as_deref().unwrap_or(&self.id))
    }

    pub(crate) fn add_link(&mut self, link: &str) {
        if !self.links.iter().any(|l| l == link) {
            self.links.push(link.to_string());
            if self.links.len() > MAX_LINKS {
                self.links.remove(0);
            }
        }
    }
}

fn allowed_ext(ext: &str) -> bool {
    matches!(
        ext,
        "m4a" | "mp4" | "mp3" | "webm" | "ogg" | "oga" | "opus" | "flac" | "wav"
    )
}

pub(crate) fn meta_path(dir: &Path, stem: &str) -> PathBuf {
    dir.join(format!("{stem}.json"))
}

pub(crate) fn media_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    dir.join(format!("{stem}.{ext}"))
}

/// The cached audio of `key` and its metadata, if complete. Marks it as the
/// most recently used.
pub(crate) fn lookup(dir: &Path, key: &MediaKey) -> Option<(PathBuf, CachedVideo)> {
    let found = read(dir, &key.stem())?;
    (found.1.media_key().as_ref() == Some(key)).then_some(found)
}

/// The cached item a link was asked by before, if complete.
pub(crate) fn lookup_link(dir: &Path, link: &str) -> Option<(PathBuf, CachedVideo)> {
    let rd = std::fs::read_dir(dir).ok()?;
    rd.flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let stem = name.strip_suffix(".json")?.to_string();
            is_stem(&stem).then_some(stem)
        })
        .filter_map(|stem| {
            let m: CachedVideo =
                serde_json::from_slice(&std::fs::read(meta_path(dir, &stem)).ok()?).ok()?;
            m.links.iter().any(|l| l == link).then_some(stem)
        })
        .find_map(|stem| read(dir, &stem))
}

fn read(dir: &Path, stem: &str) -> Option<(PathBuf, CachedVideo)> {
    if !is_stem(stem) {
        return None;
    }
    let meta_file = meta_path(dir, stem);
    let meta: CachedVideo = serde_json::from_slice(&std::fs::read(&meta_file).ok()?).ok()?;
    if meta.id != stem || !allowed_ext(&meta.ext) {
        return None;
    }
    let media = media_path(dir, stem, &meta.ext);
    if !media.is_file() {
        return None;
    }
    touch(&meta_file);
    Some((media, meta))
}

fn touch(path: &Path) {
    if let Ok(f) = std::fs::File::options().append(true).open(path) {
        let _ = f.set_modified(SystemTime::now());
    }
}

/// Records a finished download (written atomically, after the media file).
pub(crate) fn store(dir: &Path, meta: &CachedVideo) -> std::io::Result<()> {
    let id = &meta.id;
    if !is_stem(id) {
        return Err(std::io::Error::other(format!("bad file stem {id:?}")));
    }
    let path = meta_path(dir, id);
    let tmp = dir.join(format!(".{id}.json.tmp"));
    std::fs::write(&tmp, serde_json::to_vec_pretty(meta)?)?;
    std::fs::rename(&tmp, &path)
}

/// The stem a cache file belongs to, from its name.
fn owner(name: &str) -> Option<&str> {
    let name = name.strip_prefix('.').unwrap_or(name);
    let (stem, _) = name.split_once('.')?;
    is_stem(stem).then_some(stem)
}

/// Keeps the `keep` most recently used complete videos (and always
/// `current`); removes everything else, including stale partial downloads.
/// Only call it while no other download runs.
pub(crate) fn bound(dir: &Path, keep: usize, current: Option<&str>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut complete: Vec<(SystemTime, String)> = Vec::new();
    let mut files: Vec<(PathBuf, Option<String>)> = Vec::new();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let id = owner(&name).map(str::to_string);
        if let Some(id) = &id
            && name == format!("{id}.json")
        {
            let mtime = e
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            complete.push((mtime, id.clone()));
        }
        files.push((e.path(), id));
    }
    complete.sort_by(|a, b| b.cmp(a));
    let mut kept: Vec<String> = complete.into_iter().take(keep).map(|(_, id)| id).collect();
    if let Some(c) = current {
        kept.push(c.to_string());
    }
    for (path, id) in files {
        if id.is_some_and(|id| kept.contains(&id)) {
            continue;
        }
        let r = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        match r {
            Ok(()) => log::debug!("media cache: removed {}", path.display()),
            Err(e) => log::warn!("media cache: could not remove {}: {e}", path.display()),
        }
    }
}

/// Wipes the whole cache (at app start).
pub(crate) fn clear(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn id(n: usize) -> String {
        format!("video{n:06}")
    }

    fn key(n: usize) -> MediaKey {
        MediaKey::from_stored(&id(n)).unwrap()
    }

    fn put(dir: &Path, v: &str, age_secs: u64) {
        std::fs::write(media_path(dir, v, "m4a"), b"audio").unwrap();
        let meta = CachedVideo {
            id: v.to_string(),
            key: None,
            links: Vec::new(),
            title: Some("t".into()),
            duration_secs: 60.0,
            ext: "m4a".into(),
            format: "140".into(),
        };
        store(dir, &meta).unwrap();
        let f = std::fs::File::options()
            .append(true)
            .open(meta_path(dir, v))
            .unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(age_secs))
            .unwrap();
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn lookup_needs_meta_and_media() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let v = id(1);
        assert!(lookup(d, &key(1)).is_none());
        put(d, &v, 100);
        let (media, meta) = lookup(d, &key(1)).unwrap();
        assert_eq!(media, d.join("video000001.m4a"));
        assert_eq!(meta.duration_secs, 60.0);
        std::fs::remove_file(&media).unwrap();
        assert!(lookup(d, &key(1)).is_none(), "media gone");
        // A meta naming an unexpected extension is ignored.
        put(d, &v, 0);
        let mut m: CachedVideo =
            serde_json::from_slice(&std::fs::read(meta_path(d, &v)).unwrap()).unwrap();
        m.ext = "../../x".into();
        std::fs::write(meta_path(d, &v), serde_json::to_vec(&m).unwrap()).unwrap();
        assert!(lookup(d, &key(1)).is_none());
    }

    #[test]
    fn keeps_the_most_recent_videos() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        for (n, age) in [(1, 400), (2, 300), (3, 200), (4, 100)] {
            put(d, &id(n), age);
        }
        // A lookup makes video 1 the most recent.
        assert!(lookup(d, &key(1)).is_some());
        // Leftovers: a partial download, a probe file, a foreign file.
        std::fs::write(d.join("video000009.m4a.part.part"), b"x").unwrap();
        std::fs::write(d.join(".video000009.info.json"), b"{}").unwrap();
        std::fs::write(d.join("README"), b"x").unwrap();
        std::fs::write(d.join("video000005.m4a.part"), b"x").unwrap();
        bound(d, 2, Some(id(5).as_str()));
        assert_eq!(
            names(d),
            [
                "video000001.json",
                "video000001.m4a",
                "video000004.json",
                "video000004.m4a",
                "video000005.m4a.part",
            ]
        );
        bound(d, 1, None);
        assert_eq!(names(d), ["video000001.json", "video000001.m4a"]);
    }

    #[test]
    fn another_site_is_found_by_key_and_by_link() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let k = MediaKey::new("vimeo", "12345").unwrap();
        let stem = k.stem();
        std::fs::write(media_path(d, &stem, "mp3"), b"audio").unwrap();
        let mut meta = CachedVideo {
            id: stem.clone(),
            key: Some(k.as_key()),
            links: Vec::new(),
            title: None,
            duration_secs: 30.0,
            ext: "mp3".into(),
            format: "x".into(),
        };
        meta.add_link("https://media.example.org/v/12345");
        store(d, &meta).unwrap();
        assert!(lookup(d, &k).is_some());
        let (_, m) = lookup_link(d, "https://media.example.org/v/12345").unwrap();
        assert_eq!(m.media_key(), Some(k));
        assert!(lookup_link(d, "https://media.example.org/v/9").is_none());
        // Another key with the same stem is not taken for it.
        assert!(lookup(d, &MediaKey::new("vimeo", "9").unwrap()).is_none());
        assert_eq!(owner(&format!("{stem}.mp3.part")), Some(stem.as_str()));
    }

    #[test]
    fn owners() {
        assert_eq!(owner("aqz-KE-bpKQ.json"), Some("aqz-KE-bpKQ"));
        assert_eq!(owner(".aqz-KE-bpKQ.info.json"), Some("aqz-KE-bpKQ"));
        assert_eq!(owner("aqz-KE-bpKQ.m4a.part.part"), Some("aqz-KE-bpKQ"));
        assert_eq!(owner("aqz-KE-bpKQx.json"), None);
        assert_eq!(owner("../x.json"), None);
        assert_eq!(owner("short.json"), None);
        assert_eq!(owner("README"), None);
    }

    #[test]
    fn clear_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().join("media");
        std::fs::create_dir_all(&d).unwrap();
        put(&d, &id(1), 0);
        clear(&d).unwrap();
        assert!(!d.exists());
        clear(&d).unwrap();
    }
}
