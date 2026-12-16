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

//! The files and folders the user chose in the file picker (`open_files`),
//! kept for the session of the app: held by the stage ([`Stage::selection`]
//! (crate::stage::Stage::selection)) until replaced, forgotten or the app
//! closes. Workflows take it with `selection: true` ("send this file",
//! "clone this voice"); the model only ever learns how many items of which
//! kinds, never a name or a path ([`Selection::model_view`]).

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::browser::Entry;

/// What an item is, by its extension (a folder by itself): what icon it
/// shows, what preview fits and what can be done with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Audio,
    Video,
    Image,
    Text,
    Folder,
    Other,
}

/// Extensions of video containers among those the decoder reads (their
/// sound is used); the rest of [`cs_engine::media::SUPPORTED_EXTENSIONS`]
/// is audio.
const VIDEO: &[&str] = &["mp4", "m4v", "mov", "3gp", "3g2", "mkv", "webm"];
const IMAGE: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "bmp", "tif", "tiff",
];
const TEXT: &[&str] = &[
    "txt", "md", "csv", "tsv", "json", "log", "srt", "vtt", "xml", "yaml", "yml", "toml", "ini",
    "rs", "py", "js", "ts", "html", "css", "sh",
];

impl Kind {
    pub fn of(name: &str, dir: bool) -> Self {
        if dir {
            return Self::Folder;
        }
        let ext = Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let e = ext.as_str();
        if VIDEO.contains(&e) {
            Self::Video
        } else if cs_engine::media::SUPPORTED_EXTENSIONS.contains(&e) {
            Self::Audio
        } else if IMAGE.contains(&e) {
            Self::Image
        } else if TEXT.contains(&e) {
            Self::Text
        } else {
            Self::Other
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Audio => "audio",
            Self::Video => "video",
            Self::Image => "image",
            Self::Text => "text",
            Self::Folder => "folder",
            Self::Other => "other",
        }
    }

    /// The page's icon for it (`scene::ICONS`).
    pub fn icon(self) -> &'static str {
        match self {
            Self::Audio => "audio",
            Self::Video => "video",
            Self::Image => "image",
            Self::Text => "file",
            Self::Folder => "folder",
            Self::Other => "file",
        }
    }

    /// Its sound can be played, sent, cloned, edited and transcribed.
    pub fn has_sound(self) -> bool {
        matches!(self, Self::Audio | Self::Video)
    }
}

/// One item chosen.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub path: PathBuf,
    /// Shown to the user only.
    pub name: String,
    pub kind: Kind,
    pub size: Option<u64>,
    /// Seconds, once probed.
    pub duration: Option<f64>,
}

impl Item {
    /// The browser's entry for it (the picker opened again, still ticked).
    pub fn entry(&self) -> Entry {
        Entry {
            name: self.name.clone(),
            path: self.path.clone(),
            dir: self.kind == Kind::Folder,
            size: self.size,
            modified: None,
            link: false,
        }
    }

    pub fn from_entry(e: &Entry, duration: Option<f64>) -> Self {
        Self {
            path: e.path.clone(),
            name: e.name.clone(),
            kind: Kind::of(&e.name, e.dir),
            size: e.size,
            duration,
        }
    }
}

/// The selection recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct Selection {
    pub items: Vec<Item>,
    pub at: Instant,
}

impl Selection {
    pub fn new(items: Vec<Item>) -> Self {
        Self {
            items,
            at: Instant::now(),
        }
    }

    /// The items whose sound can be used, in order.
    pub fn sound_files(&self) -> Vec<&Item> {
        self.items.iter().filter(|i| i.kind.has_sound()).collect()
    }

    /// The items that are files (not folders), in order: what a send can
    /// attach as they are.
    pub fn files(&self) -> Vec<&Item> {
        self.items
            .iter()
            .filter(|i| i.kind != Kind::Folder)
            .collect()
    }

    /// How many of each kind, for the model: never a name or a path.
    pub fn model_view(&self) -> Value {
        let mut m = serde_json::Map::new();
        for i in &self.items {
            let n = m.entry(i.kind.as_str()).or_insert(json!(0));
            *n = json!(n.as_u64().unwrap_or(0) + 1);
        }
        json!({"count": self.items.len(), "kinds": m})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_extension() {
        for (name, dir, kind) in [
            ("note.ogg", false, Kind::Audio),
            ("clip.MP4", false, Kind::Video),
            ("photo.jpeg", false, Kind::Image),
            ("readme.md", false, Kind::Text),
            ("archive.zip", false, Kind::Other),
            ("Projects", true, Kind::Folder),
            ("no extension", false, Kind::Other),
        ] {
            assert_eq!(Kind::of(name, dir), kind, "{name}");
        }
        assert!(Kind::Video.has_sound() && !Kind::Image.has_sound());
    }

    #[test]
    fn the_model_sees_counts_only() {
        let item = |n: &str, k| Item {
            path: PathBuf::from(format!("/t/{n}")),
            name: n.into(),
            kind: k,
            size: Some(1),
            duration: None,
        };
        let s = Selection::new(vec![
            item("a.ogg", Kind::Audio),
            item("b.ogg", Kind::Audio),
            item("Docs", Kind::Folder),
        ]);
        let v = s.model_view();
        assert_eq!(v["count"], 3);
        assert_eq!(v["kinds"]["audio"], 2);
        assert_eq!(v["kinds"]["folder"], 1);
        let text = v.to_string();
        assert!(!text.contains("a.ogg") && !text.contains("/t/"), "{text}");
        assert_eq!(s.sound_files().len(), 2);
    }
}
