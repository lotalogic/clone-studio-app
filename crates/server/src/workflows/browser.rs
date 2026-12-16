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

//! The file browser of a workflow step (`clone_voice`'s file step today):
//! a trusted `files` node the engine drives. The host lists folders
//! ([`super::WorkflowHost::list_dir`]); the page only ever sends the opaque
//! ids this module put in the node (an entry of the current listing, a
//! crumb, a place), never a path, so neither the page nor a model can name
//! a folder that was not shown.
//!
//! - Hidden entries (a leading dot, the macOS hidden flag) and system
//!   folders (`/System`, `/Library`… at the root, `~/Library`) are not
//!   listed. Symbolic links are followed: shown as what they point to, and
//!   opening one goes to its target (a broken link is not listed).
//! - By default only folders and the audio and video types the decoder
//!   reads are listed; "show all" lists the rest, greyed and not selectable.
//! - Folders first, then files, by name or by date (newest first); pages of
//!   [`PAGE_SIZE`].
//! - Spoken navigation is matched in code against the names on screen
//!   ([`FileBrowser::match_spoken`]); names are never given to the model.
//! - One block, several modes ([`Pick`]): an audio file (a reference, a
//!   voice note), any file, folders, or files and folders; one item or
//!   several ([`FileBrowser::picker`]). Several: a click selects one in the
//!   folder, Cmd/Ctrl toggles, Shift adds a range, a checkbox per row; the
//!   selection survives navigation (the tray is the truth) and is confirmed
//!   by the block's own button, or a double-click on a file alone.
//! - Navigation like a file explorer: back, forward (a history of the
//!   folders visited, a new navigation clears forward), up (pushed like
//!   any other move); each folder left keeps its page and the row it was
//!   left by, restored on return.

use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::voice::normalise;
use crate::stage::protocol::Node;
use cs_lang::lex::browser as w;
use cs_lang::{Lang, tr};

/// The browser's node id in a step's scene.
pub const NODE_ID: &str = "files";
/// Entries per page.
pub const PAGE_SIZE: usize = 150;
/// A folder with more entries lists these many (the rest is counted).
pub const MAX_ENTRIES: usize = 5000;
/// Durations probed per page shown, at most.
pub const MAX_PROBES: usize = 40;

/// The extensions the decoder reads: what can be picked.
pub fn playable_name(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .is_some_and(|e| cs_engine::media::SUPPORTED_EXTENSIONS.contains(&e.as_str()))
}

/// One entry of a folder, as listed.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    /// The entry's own path in the folder (a link's, not its target's).
    pub path: PathBuf,
    pub dir: bool,
    pub size: Option<u64>,
    /// Seconds since the Unix epoch.
    pub modified: Option<u64>,
    /// A symbolic link (followed).
    pub link: bool,
}

impl Entry {
    pub fn playable(&self) -> bool {
        !self.dir && playable_name(&self.name)
    }
}

/// A folder as the host listed it.
#[derive(Debug, Clone, PartialEq)]
pub struct Listing {
    /// The folder, resolved (no link, no `..`).
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
    /// Entries past [`MAX_ENTRIES`], not listed.
    pub more: usize,
}

/// Why a folder could not be listed.
#[derive(Debug, Clone, PartialEq)]
pub enum ListError {
    /// The system refused (macOS privacy, permissions).
    Denied,
    NotFound,
    NotAFolder,
    Other(String),
}

/// A shortcut: Home, Desktop, a mounted volume…
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub id: String,
    pub label: String,
    /// What the page draws: home, desktop, documents, downloads, music,
    /// movies, volume.
    pub kind: &'static str,
    pub path: PathBuf,
}

/// Names never listed in the root folder: the system's.
#[cfg(not(windows))]
const ROOT_SYSTEM: &[&str] = &[
    "System",
    "Library",
    "private",
    "bin",
    "sbin",
    "usr",
    "var",
    "etc",
    "dev",
    "cores",
    "opt",
    "tmp",
    "Volumes",
    "Network",
    "home",
    "Applications",
];

/// Names never listed at the root of a Windows drive: the system's folders
/// that carry neither the hidden nor the system attribute.
#[cfg(windows)]
const WINDOWS_ROOT_SYSTEM: &[&str] = &[
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "perflogs",
    "recovery",
    "$recycle.bin",
    "system volume information",
    "$windows.~bt",
    "$windows.~ws",
    "$winreagent",
    "msocache",
    "onedrivetemp",
];

fn is_hidden(dir: &Path, name: &str, meta: &std::fs::Metadata) -> bool {
    if name.starts_with('.') {
        return true;
    }
    #[cfg(not(windows))]
    {
        if dir.parent().is_none() && ROOT_SYSTEM.contains(&name) {
            return true;
        }
        if name == "Library" && std::env::var_os("HOME").is_some_and(|h| Path::new(&h) == dir) {
            return true;
        }
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        const UF_HIDDEN: u32 = 0x8000;
        if meta.st_flags() & UF_HIDDEN != 0 {
            return true;
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Explorer's own rule: hidden or system entries (AppData,
        // desktop.ini, the legacy "My Music" junctions…) are not shown.
        const HIDDEN: u32 = 0x2;
        const SYSTEM: u32 = 0x4;
        if meta.file_attributes() & (HIDDEN | SYSTEM) != 0 {
            return true;
        }
        if dir.parent().is_none() && WINDOWS_ROOT_SYSTEM.contains(&name.to_lowercase().as_str()) {
            return true;
        }
    }
    let _ = (dir, meta);
    false
}

/// `canonicalize` on Windows answers verbatim paths (`\\?\C:\…`,
/// `\\?\UNC\server\share\…`): shown in the crumbs and compared with the
/// places' plain paths, they would never match. Back to the plain form when
/// it means the same thing; elsewhere the path is unchanged.
pub fn plain_path(p: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let s = p.to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            let b = rest.as_bytes();
            // A drive path (`C:\…`) without what the plain form cannot hold
            // (a reserved name, a trailing dot, over MAX_PATH): kept verbatim.
            if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && rest.len() < 260 {
                return PathBuf::from(rest);
            }
        }
    }
    p
}

/// The label of a path's last component; a root has none: `/`, `C:`,
/// `\\server\share`.
fn component_label(p: &Path) -> String {
    match p.file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => {
            let s = p.to_string_lossy();
            let t = s.trim_end_matches(['\\', '/']);
            if t.is_empty() { "/".into() } else { t.into() }
        }
    }
}

fn unix_secs(t: std::io::Result<std::time::SystemTime>) -> Option<u64> {
    t.ok()?.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
}

/// Lists `dir` (blocking): resolved first, hidden and system entries left
/// out, links followed (broken ones left out), sorted by name.
pub fn read_listing(dir: &Path) -> Result<Listing, ListError> {
    let io = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::PermissionDenied => ListError::Denied,
        std::io::ErrorKind::NotFound => ListError::NotFound,
        _ => ListError::Other(e.to_string()),
    };
    let dir = plain_path(std::fs::canonicalize(dir).map_err(io)?);
    if !std::fs::metadata(&dir).map_err(io)?.is_dir() {
        return Err(ListError::NotAFolder);
    }
    let mut entries = Vec::new();
    let mut more = 0;
    for item in std::fs::read_dir(&dir).map_err(io)? {
        let Ok(item) = item else { continue };
        let name = item.file_name().to_string_lossy().into_owned();
        let path = item.path();
        let Ok(own) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if is_hidden(&dir, &name, &own) {
            continue;
        }
        let link = own.file_type().is_symlink();
        let meta = if link {
            match std::fs::metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            }
        } else {
            own
        };
        if !(meta.is_dir() || meta.is_file()) {
            continue;
        }
        if entries.len() >= MAX_ENTRIES {
            more += 1;
            continue;
        }
        entries.push(Entry {
            name,
            path,
            dir: meta.is_dir(),
            size: meta.is_file().then_some(meta.len()),
            modified: unix_secs(meta.modified()),
            link,
        });
    }
    entries.sort_by_key(|e| e.name.to_lowercase());
    Ok(Listing { dir, entries, more })
}

/// The usual shortcuts under `home` that exist, then the mounted volumes.
pub fn default_places(home: &Path, lang: Lang) -> Vec<Place> {
    places_from(home, lang, &|_| None)
}

/// The places of this machine's user: [`default_places`], except that on
/// Windows Desktop, Documents, Downloads, Music and Videos are where the
/// shell says they are (often moved into OneDrive, or to another drive),
/// not necessarily under the profile folder.
pub fn system_places(home: &Path, lang: Lang) -> Vec<Place> {
    #[cfg(windows)]
    {
        places_from(home, lang, &windows_places::known_folder)
    }
    #[cfg(not(windows))]
    {
        default_places(home, lang)
    }
}

fn places_from(home: &Path, lang: Lang, known: &dyn Fn(&str) -> Option<PathBuf>) -> Vec<Place> {
    use cs_lang::texts::browser::places as p;
    // The folder names on disk are the system's (English on every macOS
    // and Windows; Windows' "Videos" is macOS's "Movies").
    let named: [(&str, cs_lang::Text, &str); 6] = [
        ("home", p::HOME, ""),
        ("desktop", p::DESKTOP, "Desktop"),
        ("documents", p::DOCUMENTS, "Documents"),
        ("downloads", p::DOWNLOADS, "Downloads"),
        ("music", p::MUSIC, "Music"),
        #[cfg(not(windows))]
        ("movies", p::MOVIES, "Movies"),
        #[cfg(windows)]
        ("movies", p::VIDEOS, "Videos"),
    ];
    let mut out: Vec<Place> = named
        .iter()
        .map(|(kind, label, sub)| Place {
            id: format!("p-{kind}"),
            label: cs_lang::text(lang, *label, &[]),
            kind,
            path: if sub.is_empty() {
                home.to_path_buf()
            } else {
                known(kind)
                    .filter(|p| p.is_dir())
                    .unwrap_or_else(|| home.join(sub))
            },
        })
        .filter(|p| p.path.is_dir())
        .collect();
    #[cfg(windows)]
    {
        // Listings are canonical (real case, plain form): the places must
        // be too, or a folder under one would not be seen as under it.
        for p in &mut out {
            if let Ok(c) = std::fs::canonicalize(&p.path) {
                p.path = plain_path(c);
            }
        }
        for (i, (label, path)) in windows_places::drives().into_iter().take(8).enumerate() {
            out.push(Place {
                id: format!("p-vol{i}"),
                label,
                kind: "volume",
                path,
            });
        }
    }
    // Windows lists its drives above; `/Volumes` there would be a folder of
    // the current drive.
    if !cfg!(windows)
        && let Ok(rd) = std::fs::read_dir("/Volumes")
    {
        let mut vols: Vec<(String, PathBuf)> = rd
            .flatten()
            .filter(|v| {
                // The boot volume is a link to "/".
                !v.file_type().is_ok_and(|t| t.is_symlink())
                    && !v.file_name().to_string_lossy().starts_with('.')
            })
            .map(|v| (v.file_name().to_string_lossy().into_owned(), v.path()))
            .collect();
        vols.sort();
        for (i, (name, path)) in vols.into_iter().take(8).enumerate() {
            out.push(Place {
                id: format!("p-vol{i}"),
                label: name,
                kind: "volume",
                path,
            });
        }
    }
    out
}

#[cfg(windows)]
mod windows_places {
    use std::path::PathBuf;

    use windows::Win32::Storage::FileSystem::{
        GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Videos,
        KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    };
    use windows::core::{HSTRING, PCWSTR};

    /// Where the shell keeps a place's folder (after any redirection).
    pub fn known_folder(kind: &str) -> Option<PathBuf> {
        let id = match kind {
            "desktop" => FOLDERID_Desktop,
            "documents" => FOLDERID_Documents,
            "downloads" => FOLDERID_Downloads,
            "music" => FOLDERID_Music,
            "movies" => FOLDERID_Videos,
            _ => return None,
        };
        // SAFETY: SHGetKnownFolderPath allocates the string with the COM
        // allocator; it is read once and freed here, also on a failed
        // conversion. It needs no COM initialisation.
        unsafe {
            let p = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None).ok()?;
            let s = p.to_string();
            CoTaskMemFree(Some(p.0 as *const _));
            s.ok().map(PathBuf::from)
        }
    }

    /// The drives, as Explorer names them ("Data (D:)"), in letter order.
    /// Optical drives are left out (nothing the decoder reads lives there,
    /// and an empty one answers slowly); network drives are listed without
    /// asking their volume name, which can stall on a disconnected share.
    pub fn drives() -> Vec<(String, PathBuf)> {
        const DRIVE_REMOVABLE: u32 = 2;
        const DRIVE_FIXED: u32 = 3;
        const DRIVE_REMOTE: u32 = 4;
        const DRIVE_RAMDISK: u32 = 6;
        // SAFETY: plain calls taking a root path ("C:\") and filling a
        // buffer of the stated length.
        unsafe {
            let mask = GetLogicalDrives();
            let mut out = Vec::new();
            for i in 0..26u32 {
                if mask & (1 << i) == 0 {
                    continue;
                }
                let letter = char::from(b'A' + i as u8);
                let root = format!("{letter}:\\");
                let wide = HSTRING::from(root.as_str());
                let kind = GetDriveTypeW(PCWSTR(wide.as_ptr()));
                let label = match kind {
                    DRIVE_FIXED | DRIVE_REMOVABLE | DRIVE_RAMDISK => {
                        let mut name = [0u16; 261];
                        let ok = GetVolumeInformationW(
                            PCWSTR(wide.as_ptr()),
                            Some(&mut name),
                            None,
                            None,
                            None,
                            None,
                        )
                        .is_ok();
                        if !ok && kind == DRIVE_REMOVABLE {
                            // A card reader with no card.
                            continue;
                        }
                        let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
                        String::from_utf16_lossy(&name[..end])
                    }
                    DRIVE_REMOTE => String::new(),
                    _ => continue,
                };
                let label = if label.trim().is_empty() {
                    format!("{letter}:")
                } else {
                    format!("{} ({letter}:)", label.trim())
                };
                out.push((label, PathBuf::from(root)));
            }
            out
        }
    }
}

/// What can be chosen in the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pick {
    /// One audio or video file the decoder reads (a reference, a note).
    #[default]
    Audio,
    /// Any file.
    Files,
    /// Folders only (files greyed): also the folder explorer, which
    /// only shows.
    Folders,
    /// Files and folders.
    Any,
}

impl Pick {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Audio => "audio",
            Self::Files => "files",
            Self::Folders => "folders",
            Self::Any => "any",
        }
    }
    pub fn from_id(s: &str) -> Option<Self> {
        Some(match s {
            "audio" => Self::Audio,
            "files" => Self::Files,
            "folders" => Self::Folders,
            "any" => Self::Any,
            _ => return None,
        })
    }
}

/// What the browser keeps of a folder it left: shown again as it was.
#[derive(Debug, Clone, Default, PartialEq)]
struct Memo {
    page: usize,
    focus: Option<PathBuf>,
}

/// The history kept, each way.
const HISTORY: usize = 50;
/// Items one selection holds at most.
pub const MAX_SELECTED: usize = 200;

/// What a press or a spoken command did to the browser.
#[derive(Debug, Clone, PartialEq)]
pub enum Browse {
    /// Something changed on screen (a folder, the sort, a highlight).
    Shown { say: Option<String> },
    /// A file was chosen.
    Picked(PathBuf),
    /// The selection was confirmed (several mode): these items, in order.
    Confirmed(Vec<Entry>),
    /// "Open in the Finder": the folder shown, in the system's manager.
    Native,
    /// Not done, with why (a stale id, a greyed file).
    Refused(String),
}

/// A spoken command, read in code against what is on screen.
#[derive(Debug, Clone, PartialEq)]
pub enum VoiceNav {
    Up,
    Back,
    Forward,
    /// Entries added to the selection (several mode).
    Select(Vec<usize>),
    Unselect(Vec<usize>),
    SelectAll,
    Clear,
    Confirm,
    Place(usize),
    /// An index into the visible entries.
    Open(usize),
    /// Several entries fit: they are highlighted and asked about.
    Ambiguous(Vec<usize>),
    ShowAll(bool),
    ByDate(bool),
}

/// The browser's state, held by the workflow; the engine drives it.
#[derive(Debug, Default)]
pub struct FileBrowser {
    pick: Pick,
    multiple: bool,
    ready: bool,
    lang: Lang,
    dir: PathBuf,
    /// Everything listed, sorted by name.
    all: Vec<Entry>,
    more: usize,
    /// Bumped by each listing (and filter change): ids carry it, so an id
    /// of an older listing is refused.
    listing: u64,
    show_all: bool,
    by_date: bool,
    page: usize,
    error: Option<String>,
    highlight: Vec<PathBuf>,
    places: Vec<Place>,
    durations: HashMap<PathBuf, f64>,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    memo: HashMap<PathBuf, Memo>,
    /// The row to show active: the folder this one was left by, the
    /// last one pressed.
    focus: Option<PathBuf>,
    /// The selection (several mode), across folders, in the order made.
    selected: Vec<Entry>,
    /// Bumped by each change of the selection: its chips' ids carry it.
    sel_rev: u64,
    /// Where a Shift range starts.
    anchor: Option<PathBuf>,
    /// An opaque key per folder seen (the page keeps its scroll by it).
    keys: HashMap<PathBuf, usize>,
    /// The toolbar's "open in the file manager", when offered.
    native: Option<String>,
}

impl FileBrowser {
    /// Standalone browser: start at the requested folder, including on error.
    pub async fn directory(
        host: &dyn super::WorkflowHost,
        lang: Lang,
        folder: Option<&str>,
    ) -> Result<Self, String> {
        let places = host.places(lang).await;
        let s = folder.unwrap_or("home");
        let dir = if Path::new(s).is_absolute() {
            PathBuf::from(s)
        } else {
            places
                .iter()
                .find(|p| p.kind.eq_ignore_ascii_case(s) || p.label.eq_ignore_ascii_case(s))
                .map(|p| p.path.clone())
                .ok_or_else(|| tr!(lang, browser::USE_PATH))?
        };
        let mut b = Self {
            pick: Pick::Folders,
            ready: true,
            show_all: true,
            lang,
            places,
            ..Self::default()
        };
        b.go(host, &dir).await;
        Ok(b)
    }

    /// A browser that picks `pick`, one item or several; listed when its
    /// step first shows ([`Self::begin`]).
    pub fn picker(pick: Pick, multiple: bool) -> Self {
        Self {
            pick,
            multiple,
            show_all: pick != Pick::Audio,
            ..Self::default()
        }
    }

    pub fn ready(&self) -> bool {
        self.ready
    }

    /// Offers "open in the file manager" in the toolbar, with this label.
    pub fn set_native(&mut self, label: String) {
        self.native = Some(label);
    }

    pub fn pick(&self) -> Pick {
        self.pick
    }

    pub fn multiple(&self) -> bool {
        self.multiple
    }

    /// The selection made (several mode), in order.
    pub fn selection(&self) -> &[Entry] {
        &self.selected
    }

    /// Starts again with `items` selected (back from the selected items).
    pub fn set_selection(&mut self, items: Vec<Entry>) {
        self.selected = items;
        self.selected.truncate(MAX_SELECTED);
        self.sel_rev += 1;
    }

    /// Can entry `e` be chosen in this mode?
    pub fn selectable(&self, e: &Entry) -> bool {
        match self.pick {
            Pick::Audio => e.playable(),
            Pick::Files => !e.dir,
            Pick::Folders => e.dir,
            Pick::Any => true,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The first listing: `start` if it is a folder, else Downloads, else
    /// Home, else the root.
    pub async fn begin(
        &mut self,
        host: &dyn super::WorkflowHost,
        lang: Lang,
        start: Option<PathBuf>,
    ) {
        self.lang = lang;
        self.ready = true;
        self.places = host.places(lang).await;
        let by_kind = |k: &str| {
            self.places
                .iter()
                .find(|p| p.kind == k)
                .map(|p| p.path.clone())
        };
        let candidates: Vec<PathBuf> = start
            .into_iter()
            .chain(by_kind("downloads"))
            .chain(by_kind("home"))
            .chain(std::iter::once(PathBuf::from("/")))
            .collect();
        for c in &candidates {
            if host.list_dir(c).await.is_ok() {
                self.go(host, c).await;
                return;
            }
        }
        let first = candidates.first().cloned().unwrap_or_default();
        self.go(host, &first).await;
    }

    /// Lists `dir`; an unreadable folder shows why, with nothing in it.
    pub async fn go(&mut self, host: &dyn super::WorkflowHost, dir: &Path) {
        self.listing += 1;
        self.page = 0;
        self.highlight.clear();
        self.focus = None;
        self.anchor = None;
        match host.list_dir(dir).await {
            Ok(l) => {
                self.dir = l.dir;
                self.all = l.entries;
                self.more = l.more;
                self.error = None;
            }
            Err(e) => {
                self.dir = dir.to_path_buf();
                self.all.clear();
                self.more = 0;
                let lang = self.lang;
                self.error = Some(match e {
                    ListError::Denied if cfg!(target_os = "macos") => {
                        tr!(lang, browser::DENIED_MACOS)
                    }
                    ListError::Denied => tr!(lang, browser::DENIED),
                    ListError::NotFound => tr!(lang, browser::NOT_FOUND),
                    ListError::NotAFolder => tr!(lang, browser::NOT_A_FOLDER),
                    ListError::Other(m) => tr!(lang, browser::UNREADABLE, error = m),
                });
            }
        }
        let n = self.keys.len();
        self.keys.entry(self.dir.clone()).or_insert(n);
    }

    /// The folder shown is left: its page and active row are kept.
    fn leave(&mut self) {
        if !self.dir.as_os_str().is_empty() {
            self.memo.insert(
                self.dir.clone(),
                Memo {
                    page: self.page,
                    focus: self.focus.clone(),
                },
            );
        }
    }

    /// The folder just listed as it was left, if it was.
    fn restore(&mut self) {
        if let Some(m) = self.memo.get(&self.dir).cloned() {
            let pages = self.pages(self.visible().len());
            self.page = m.page.min(pages - 1);
            self.focus = m.focus;
        }
    }

    /// A move to `dir` (a folder opened, a place, a crumb, up): the folder
    /// left goes on the back history, forward is cleared.
    pub async fn navigate(&mut self, host: &dyn super::WorkflowHost, dir: &Path) {
        let from = self.dir.clone();
        self.leave();
        if !from.as_os_str().is_empty() && from != dir {
            self.back.push(from);
            if self.back.len() > HISTORY {
                self.back.remove(0);
            }
            self.forward.clear();
        }
        self.go(host, dir).await;
        self.restore();
    }

    /// Back (or forward) one folder of the history, without pushing.
    async fn step_history(&mut self, host: &dyn super::WorkflowHost, forward: bool) -> Browse {
        let popped = if forward {
            self.forward.pop()
        } else {
            self.back.pop()
        };
        let Some(dir) = popped else {
            return Browse::Refused(if forward {
                tr!(self.lang, browser::NO_FORWARD)
            } else {
                tr!(self.lang, browser::NO_BACK)
            });
        };
        let here = self.dir.clone();
        if forward {
            self.back.push(here);
        } else {
            self.forward.push(here);
        }
        self.leave();
        self.go(host, &dir).await;
        self.restore();
        Browse::Shown {
            say: Some(format!("{}.", self.name_of_dir())),
        }
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// The entries shown under the filter, in order (folders first).
    pub fn visible(&self) -> Vec<&Entry> {
        let mut v: Vec<&Entry> = self
            .all
            .iter()
            .filter(|e| self.show_all || e.dir || e.playable())
            .collect();
        v.sort_by(|a, b| {
            b.dir.cmp(&a.dir).then_with(|| {
                if self.by_date {
                    b.modified.cmp(&a.modified)
                } else {
                    a.name.to_lowercase().cmp(&b.name.to_lowercase())
                }
            })
        });
        v
    }

    fn pages(&self, n: usize) -> usize {
        n.div_ceil(PAGE_SIZE).max(1)
    }

    fn page_range(&self, n: usize) -> std::ops::Range<usize> {
        let start = (self.page * PAGE_SIZE).min(n);
        start..(start + PAGE_SIZE).min(n)
    }

    fn entry_id(&self, i: usize) -> String {
        format!("e{}-{i}", self.listing)
    }

    /// The index an id names in the current listing, or why not.
    fn parse_id(&self, prefix: char, id: &str) -> Option<usize> {
        let rest = id.strip_prefix(prefix)?;
        let (l, i) = rest.split_once('-')?;
        (l.parse::<u64>().ok()? == self.listing)
            .then(|| i.parse().ok())
            .flatten()
    }

    /// The index a selection chip's id names, of the selection shown.
    fn parse_chip(&self, id: &str) -> Option<usize> {
        let (r, i) = id.strip_prefix('s')?.split_once('-')?;
        (r.parse::<u64>().ok()? == self.sel_rev)
            .then(|| i.parse().ok())
            .flatten()
            .filter(|i| *i < self.selected.len())
    }

    fn is_selected(&self, e: &Entry) -> bool {
        self.selected.iter().any(|s| s.path == e.path)
    }

    fn crumbs(&self) -> Vec<(String, PathBuf)> {
        let mut out: Vec<(String, PathBuf)> = self
            .dir
            .ancestors()
            .map(|a| (component_label(a), a.to_path_buf()))
            .collect();
        out.reverse();
        // Under a place (Home…), the crumbs start at it, with its name.
        if let Some(p) = self
            .places
            .iter()
            .filter(|p| self.dir.starts_with(&p.path))
            .max_by_key(|p| p.path.components().count())
        {
            // Counted as the crumbs are, by ancestors: a Windows root is two
            // components (`C:` and `\`) but one crumb.
            let depth = p.path.ancestors().count();
            let home = self
                .places
                .iter()
                .find(|h| h.kind == "home" && p.path.starts_with(&h.path) && p.kind != "home");
            let mut v: Vec<(String, PathBuf)> = Vec::new();
            if let Some(h) = home {
                v.push((h.label.clone(), h.path.clone()));
            }
            v.push((p.label.clone(), p.path.clone()));
            v.extend(out.into_iter().skip(depth));
            return v;
        }
        out
    }

    /// The trusted node to show.
    pub fn node(&self) -> Node {
        let vis = self.visible();
        let total = vis.len();
        let range = self.page_range(total);
        let mut focus = None;
        let entries: Vec<Value> = vis[range.clone()]
            .iter()
            .enumerate()
            .map(|(k, e)| {
                let i = range.start + k;
                let mut m = Map::new();
                m.insert("id".into(), self.entry_id(i).into());
                m.insert("name".into(), e.name.clone().into());
                m.insert("kind".into(), if e.dir { "dir" } else { "file" }.into());
                if let Some(s) = e.size {
                    m.insert("size".into(), s.into());
                }
                if let Some(s) = e.modified {
                    m.insert("modified".into(), s.into());
                }
                if let Some(d) = self.durations.get(&e.path) {
                    m.insert("duration".into(), json!((d * 10.0).round() / 10.0));
                }
                if !e.dir && !self.selectable(e) {
                    m.insert("disabled".into(), true.into());
                }
                if e.link {
                    m.insert("link".into(), true.into());
                }
                if self.highlight.contains(&e.path) {
                    m.insert("highlight".into(), true.into());
                }
                if self.multiple && self.is_selected(e) {
                    m.insert("selected".into(), true.into());
                }
                if self.focus.as_ref() == Some(&e.path) {
                    focus = Some(self.entry_id(i));
                }
                Value::Object(m)
            })
            .collect();
        let crumbs: Vec<Value> = self
            .crumbs()
            .into_iter()
            .enumerate()
            .map(|(i, (label, _))| json!({"id": format!("c{}-{i}", self.listing), "label": label}))
            .collect();
        let places: Vec<Value> = self
            .places
            .iter()
            .map(|p| json!({"id": p.id, "label": p.label, "kind": p.kind}))
            .collect();
        let hidden = self.all.len() - self.all.iter().filter(|e| e.dir || e.playable()).count();
        let mut n = Node::trusted(NODE_ID, "files")
            .prop("crumbs", Value::Array(crumbs))
            .prop("places", Value::Array(places))
            .prop("entries", Value::Array(entries))
            .prop("showAll", self.show_all)
            .prop("sort", if self.by_date { "date" } else { "name" })
            .prop("page", self.page as u64)
            .prop("pages", self.pages(total) as u64)
            .prop("total", (total + self.more) as u64)
            .prop("hidden", if self.show_all { 0 } else { hidden as u64 })
            .prop("canUp", self.dir.parent().is_some())
            .prop("canBack", self.can_back())
            .prop("canForward", self.can_forward())
            .prop("pick", self.pick.as_str())
            .prop("multiple", self.multiple)
            .prop(
                "folder",
                format!("d{}", self.keys.get(&self.dir).copied().unwrap_or(0)),
            );
        if self.multiple {
            let chips: Vec<Value> = self
                .selected
                .iter()
                .enumerate()
                .map(|(i, e)| {
                    json!({
                        "id": format!("s{}-{i}", self.sel_rev),
                        "name": e.name,
                        "kind": if e.dir { "dir" } else { "file" },
                    })
                })
                .collect();
            n = n.prop("selection", Value::Array(chips));
        }
        if let Some(f) = focus {
            n = n.prop("focus", f);
        }
        if let Some(l) = &self.native {
            n = n.prop("nativeLabel", l.clone());
        }
        if let Some(e) = &self.error {
            n = n.prop("error", e.clone());
        }
        n
    }

    /// The playable files of the page shown whose duration is not known
    /// yet (at most [`MAX_PROBES`]).
    pub fn to_probe(&self) -> (u64, Vec<PathBuf>) {
        if self.pick == Pick::Folders {
            return (self.listing, Vec::new());
        }
        let vis = self.visible();
        let range = self.page_range(vis.len());
        let paths = vis[range]
            .iter()
            .filter(|e| e.playable() && !self.durations.contains_key(&e.path))
            .filter(|e| e.size.is_some_and(|s| s <= 4 * 1024 * 1024 * 1024))
            .take(MAX_PROBES)
            .map(|e| e.path.clone())
            .collect();
        (self.listing, paths)
    }

    /// Durations probed for listing `listing`; false if it is gone.
    pub fn set_durations(&mut self, listing: u64, found: Vec<(PathBuf, f64)>) -> bool {
        self.durations.extend(found);
        listing == self.listing
    }

    /// The duration probed for `path`, if any.
    pub fn duration_of(&self, path: &Path) -> Option<f64> {
        self.durations.get(path).copied()
    }

    /// A press on the node (already checked against its props by the
    /// stage): `{action, entry|crumb|place|by|all|page|item|how}`.
    pub async fn press(&mut self, host: &dyn super::WorkflowHost, v: &Value) -> Browse {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
        let stale = || Browse::Refused(cs_lang::mt!(workflows::browser::STALE_ID));
        match s("action") {
            "open" => match self.parse_id('e', s("entry")) {
                Some(i) => self.open(host, i).await,
                None => stale(),
            },
            "select" if self.multiple => match self.parse_id('e', s("entry")) {
                Some(i) => self.select(i, s("how")),
                None => stale(),
            },
            "unselect" if self.multiple => match self.parse_chip(s("item")) {
                Some(i) => {
                    self.selected.remove(i);
                    self.sel_rev += 1;
                    Browse::Shown { say: None }
                }
                None => stale(),
            },
            "clear" if self.multiple => self.clear(),
            "all" if self.multiple => self.select_all(),
            "confirm" if self.multiple => self.confirm(),
            "up" => self.up(host).await,
            "back" => self.step_history(host, false).await,
            "forward" => self.step_history(host, true).await,
            "native" => Browse::Native,
            "crumb" => {
                let Some(i) = self.parse_id('c', s("crumb")) else {
                    return stale();
                };
                match self.crumbs().get(i).map(|c| c.1.clone()) {
                    Some(p) => {
                        self.navigate(host, &p).await;
                        Browse::Shown { say: None }
                    }
                    None => stale(),
                }
            }
            "place" => match self.places.iter().position(|p| p.id == s("place")) {
                Some(i) => self.place(host, i).await,
                None => stale(),
            },
            "sort" => self.sort(s("by") == "date"),
            "filter" => self.filter(v.get("all").and_then(Value::as_bool).unwrap_or(false)),
            "page" => {
                let n = v.get("page").and_then(Value::as_u64).unwrap_or(0) as usize;
                if n < self.pages(self.visible().len()) {
                    self.page = n;
                    Browse::Shown { say: None }
                } else {
                    stale()
                }
            }
            _ => Browse::Refused("unknown action".into()),
        }
    }

    /// A click on entry `i` (several mode): `one` selects it alone in this
    /// folder (what other folders hold stays), `toggle` adds or removes it
    /// (Cmd/Ctrl, the checkbox), `range` adds every entry from the last one
    /// clicked to it (Shift).
    fn select(&mut self, i: usize, how: &str) -> Browse {
        let vis: Vec<Entry> = self.visible().into_iter().cloned().collect();
        let Some(e) = vis.get(i).cloned() else {
            return Browse::Refused(cs_lang::mt!(workflows::browser::STALE_ID));
        };
        self.focus = Some(e.path.clone());
        if !self.selectable(&e) {
            return Browse::Refused(self.not_selectable());
        }
        match how {
            "toggle" => {
                if let Some(k) = self.selected.iter().position(|s| s.path == e.path) {
                    self.selected.remove(k);
                } else {
                    self.add(e.clone());
                }
            }
            "range" => {
                let from = self
                    .anchor
                    .as_ref()
                    .and_then(|a| vis.iter().position(|x| &x.path == a))
                    .unwrap_or(i);
                let (a, b) = (from.min(i), from.max(i));
                for x in &vis[a..=b] {
                    if self.selectable(x) && !self.is_selected(x) {
                        self.add(x.clone());
                    }
                }
                self.sel_rev += 1;
                return Browse::Shown { say: None };
            }
            _ => {
                let dir = self.dir.clone();
                self.selected
                    .retain(|s| s.path.parent() != Some(dir.as_path()));
                self.add(e.clone());
            }
        }
        self.anchor = Some(e.path);
        self.sel_rev += 1;
        Browse::Shown { say: None }
    }

    fn add(&mut self, e: Entry) {
        if self.selected.len() < MAX_SELECTED {
            self.selected.push(e);
        }
    }

    fn clear(&mut self) -> Browse {
        self.selected.clear();
        self.sel_rev += 1;
        Browse::Shown {
            say: Some(tr!(self.lang, browser::CLEARED)),
        }
    }

    fn select_all(&mut self) -> Browse {
        let vis: Vec<Entry> = self
            .visible()
            .into_iter()
            .filter(|e| self.selectable(e))
            .cloned()
            .collect();
        for e in vis {
            if !self.is_selected(&e) {
                self.add(e);
            }
        }
        self.sel_rev += 1;
        let n = self.selected.len();
        Browse::Shown {
            say: Some(cs_lang::trn!(self.lang, browser::SELECTED, n)),
        }
    }

    fn confirm(&mut self) -> Browse {
        if self.selected.is_empty() {
            return Browse::Refused(tr!(self.lang, browser::NOTHING_SELECTED));
        }
        Browse::Confirmed(self.selected.clone())
    }

    fn not_selectable(&self) -> String {
        match self.pick {
            Pick::Folders => tr!(self.lang, browser::DISPLAY_ONLY),
            _ => tr!(self.lang, browser::UNPLAYABLE),
        }
    }

    fn name_of_dir(&self) -> String {
        self.crumbs()
            .last()
            .map(|c| c.0.clone())
            .unwrap_or_else(|| "/".into())
    }

    async fn open(&mut self, host: &dyn super::WorkflowHost, i: usize) -> Browse {
        let Some(e) = self.visible().get(i).map(|e| (*e).clone()) else {
            return Browse::Refused(cs_lang::mt!(workflows::browser::STALE_ID));
        };
        if e.dir {
            self.focus = Some(e.path.clone());
            self.navigate(host, &e.path).await;
            return Browse::Shown {
                say: Some(format!("{}.", self.name_of_dir())),
            };
        }
        if !self.selectable(&e) {
            return Browse::Refused(self.not_selectable());
        }
        host.remember_dir(&self.dir).await;
        if self.multiple {
            // A double-click on a file: that file alone.
            return Browse::Confirmed(vec![e]);
        }
        Browse::Picked(e.path)
    }

    async fn up(&mut self, host: &dyn super::WorkflowHost) -> Browse {
        match self.dir.parent().map(Path::to_path_buf) {
            Some(p) => {
                let child = self.dir.clone();
                self.navigate(host, &p).await;
                // The folder just left is the row shown active.
                self.focus = Some(child);
                Browse::Shown {
                    say: Some(format!("{}.", self.name_of_dir())),
                }
            }
            None => Browse::Refused(tr!(self.lang, browser::AT_ROOT)),
        }
    }

    async fn place(&mut self, host: &dyn super::WorkflowHost, i: usize) -> Browse {
        let p = self.places[i].path.clone();
        self.navigate(host, &p).await;
        Browse::Shown {
            say: Some(format!("{}.", self.places[i].label)),
        }
    }

    /// Shows the place of kind `kind` ("downloads"), if there is one.
    pub async fn go_place(&mut self, host: &dyn super::WorkflowHost, kind: &str) -> bool {
        match self.places.iter().position(|p| p.kind == kind) {
            Some(i) => {
                self.place(host, i).await;
                true
            }
            None => false,
        }
    }

    fn sort(&mut self, by_date: bool) -> Browse {
        self.by_date = by_date;
        self.listing += 1;
        self.page = 0;
        Browse::Shown { say: None }
    }

    fn filter(&mut self, all: bool) -> Browse {
        self.show_all = all;
        self.listing += 1;
        self.page = 0;
        Browse::Shown { say: None }
    }

    // ------------------------------------------------------------ voice

    /// A spoken command against what is on screen, or `None` (the
    /// utterance then goes on to the other readings, then to the model).
    pub fn match_spoken(&self, text: &str) -> Option<VoiceNav> {
        let u = normalise(text);
        if u.is_empty() {
            return None;
        }
        let lex = cs_lang::lexicon(self.lang);
        let words: Vec<&str> = u.split(' ').collect();
        let short = words.len() <= 6;
        if short && lex.has(w::UP, &u) {
            return Some(VoiceNav::Up);
        }
        if short && lex.is(w::BACK, &u) {
            return Some(VoiceNav::Back);
        }
        if short && lex.is(w::FORWARD, &u) {
            return Some(VoiceNav::Forward);
        }
        if self.multiple {
            if short && lex.has(w::SELECT_NONE, &u) {
                return Some(VoiceNav::Clear);
            }
            if short && lex.has(w::SELECT_ALL, &u) {
                return Some(VoiceNav::SelectAll);
            }
            if short && lex.is(w::CONFIRM, &u) {
                return Some(VoiceNav::Confirm);
            }
            let unselect = words.iter().any(|x| lex.word(w::UNSELECT_WORDS, x));
            let select = !unselect && words.iter().any(|x| lex.word(w::SELECT_WORDS, x));
            if (select || unselect)
                && let Some(is) = self.spoken_entries(&lex, &words)
            {
                return Some(if unselect {
                    VoiceNav::Unselect(is)
                } else {
                    VoiceNav::Select(is)
                });
            }
        }
        if short && lex.has(w::SHOW_ALL, &u) {
            return Some(VoiceNav::ShowAll(true));
        }
        if short && lex.has(w::AUDIO_ONLY, &u) {
            return Some(VoiceNav::ShowAll(false));
        }
        if short && lex.has(w::BY_DATE, &u) {
            return Some(VoiceNav::ByDate(true));
        }
        if short && lex.has(w::BY_NAME, &u) {
            return Some(VoiceNav::ByDate(false));
        }
        let vis = self.visible();
        let range = self.page_range(vis.len());
        if short && lex.has(w::NEWEST, &u) {
            return vis
                .iter()
                .enumerate()
                .filter(|(_, e)| e.playable())
                .max_by_key(|(_, e)| e.modified)
                .map(|(i, _)| VoiceNav::Open(i));
        }
        // What kind is named, and the words left once the verbs, articles
        // and kind words are gone.
        let wants_dir = words.iter().any(|x| lex.word(w::DIR_WORDS, x));
        let wants_file = words.iter().any(|x| lex.word(w::FILE_WORDS, x));
        let rest: Vec<&str> = words
            .iter()
            .copied()
            .filter(|x| {
                !lex.word(w::FILLER, x) && !lex.word(w::DIR_WORDS, x) && !lex.word(w::FILE_WORDS, x)
            })
            .collect();
        let pool: Vec<usize> = if self.highlight.is_empty() {
            range.clone().collect()
        } else {
            (0..vis.len())
                .filter(|i| self.highlight.contains(&vis[*i].path))
                .collect()
        };
        let kind_ok = |e: &Entry| (!wants_dir || e.dir) && (!wants_file || !e.dir);
        // "le troisième", "the second file".
        if rest.len() <= 1 && words.len() <= 6 {
            let ord = rest.first().and_then(|x| ordinal(&lex, x));
            let ord = ord.or_else(|| {
                (rest.is_empty() && words.iter().any(|x| lex.is_last(x))).then_some(usize::MAX)
            });
            if let Some(n) = ord {
                let fitting: Vec<usize> =
                    pool.iter().copied().filter(|i| kind_ok(vis[*i])).collect();
                let pick = if n == usize::MAX {
                    fitting.last().copied()
                } else {
                    fitting.get(n.wrapping_sub(1)).copied()
                };
                return pick.map(VoiceNav::Open);
            }
        }
        if rest.is_empty() {
            return None;
        }
        let q = rest.join(" ");
        // Entries whose name is the words, then those that hold each word.
        let named: Vec<(usize, Vec<String>, String)> = vis
            .iter()
            .enumerate()
            .filter(|(_, e)| kind_ok(e))
            .map(|(i, e)| {
                let n = normalise(&stem(e));
                (i, n.split(' ').map(String::from).collect(), n)
            })
            .collect();
        let exact: Vec<usize> = named
            .iter()
            .filter(|(_, _, n)| *n == q)
            .map(|x| x.0)
            .collect();
        if exact.len() == 1 {
            return Some(VoiceNav::Open(exact[0]));
        }
        if let Some(i) = self
            .places
            .iter()
            .position(|p| normalise(&p.label) == q || place_said(&lex, p.kind, &q))
            && exact.is_empty()
        {
            return Some(VoiceNav::Place(i));
        }
        let fuzzy: Vec<usize> = if exact.len() > 1 {
            exact
        } else {
            named
                .iter()
                .filter(|(_, ws, _)| rest.iter().all(|w| ws.iter().any(|n| word_fits(n, w))))
                .map(|x| x.0)
                .collect()
        };
        match fuzzy.len() {
            0 => None,
            1 => Some(VoiceNav::Open(fuzzy[0])),
            _ => Some(VoiceNav::Ambiguous(fuzzy.into_iter().take(6).collect())),
        }
    }

    /// Does what a spoken command said.
    pub async fn apply_voice(&mut self, host: &dyn super::WorkflowHost, nav: VoiceNav) -> Browse {
        let lang = self.lang;
        match nav {
            VoiceNav::Up => self.up(host).await,
            VoiceNav::Back => self.step_history(host, false).await,
            VoiceNav::Forward => self.step_history(host, true).await,
            VoiceNav::SelectAll => self.select_all(),
            VoiceNav::Clear => self.clear(),
            VoiceNav::Confirm => self.confirm(),
            VoiceNav::Select(is) => {
                let vis: Vec<Entry> = self.visible().into_iter().cloned().collect();
                for i in is {
                    if let Some(e) = vis.get(i)
                        && self.selectable(e)
                        && !self.is_selected(e)
                    {
                        self.add(e.clone());
                    }
                }
                self.sel_rev += 1;
                let n = self.selected.len();
                Browse::Shown {
                    say: Some(cs_lang::trn!(lang, browser::SELECTED, n)),
                }
            }
            VoiceNav::Unselect(is) => {
                let vis: Vec<Entry> = self.visible().into_iter().cloned().collect();
                let gone: Vec<PathBuf> = is
                    .iter()
                    .filter_map(|i| vis.get(*i).map(|e| e.path.clone()))
                    .collect();
                self.selected.retain(|s| !gone.contains(&s.path));
                self.sel_rev += 1;
                let n = self.selected.len();
                Browse::Shown {
                    say: Some(cs_lang::trn!(lang, browser::SELECTED, n)),
                }
            }
            VoiceNav::Place(i) => self.place(host, i).await,
            VoiceNav::Open(i) => {
                self.highlight.clear();
                self.open(host, i).await
            }
            VoiceNav::Ambiguous(is) => {
                let vis = self.visible();
                let names: Vec<String> = is.iter().map(|i| stem(vis[*i])).collect();
                self.highlight = is.iter().map(|i| vis[*i].path.clone()).collect();
                // The first candidate's page is shown.
                if let Some(first) = is.first() {
                    self.page = first / PAGE_SIZE;
                }
                let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                let list = cs_lang::or_list(lang, &refs);
                Browse::Shown {
                    say: Some(tr!(lang, browser::WHICH, count = names.len(), list = list)),
                }
            }
            VoiceNav::ShowAll(all) => {
                self.filter(all);
                Browse::Shown {
                    say: Some(if all {
                        tr!(lang, browser::SHOW_ALL)
                    } else {
                        tr!(lang, browser::AUDIO_ONLY)
                    }),
                }
            }
            VoiceNav::ByDate(d) => {
                self.sort(d);
                Browse::Shown {
                    say: Some(if d {
                        tr!(lang, browser::BY_DATE)
                    } else {
                        tr!(lang, browser::BY_NAME)
                    }),
                }
            }
        }
    }
}

impl FileBrowser {
    /// The entries a selection command names: positions ("le premier et
    /// le troisième") or one name on screen, once the command's own words
    /// are off. `None`: nothing fits.
    fn spoken_entries(&self, lex: &cs_lang::Lexicon, words: &[&str]) -> Option<Vec<usize>> {
        // "Sélectionne celui-là aussi": the row last pressed or opened by.
        let core: Vec<&str> = words
            .iter()
            .copied()
            .filter(|x| {
                !lex.word(w::SELECT_WORDS, x)
                    && !lex.word(w::UNSELECT_WORDS, x)
                    && !lex.word(w::ALSO, x)
            })
            .collect();
        if !core.is_empty() && lex.is(w::THAT_ONE, &core.join(" ")) {
            let focus = self.focus.as_ref()?;
            return self
                .visible()
                .iter()
                .position(|e| &e.path == focus)
                .map(|i| vec![i]);
        }
        let rest: Vec<&str> = words
            .iter()
            .copied()
            .filter(|x| {
                !lex.word(w::SELECT_WORDS, x)
                    && !lex.word(w::UNSELECT_WORDS, x)
                    && !lex.word(w::ALSO, x)
                    && !lex.word(w::FILLER, x)
                    && !lex.word(w::DIR_WORDS, x)
                    && !lex.word(w::FILE_WORDS, x)
            })
            .collect();
        if rest.is_empty() {
            return None;
        }
        let vis = self.visible();
        let range = self.page_range(vis.len());
        let parts: Vec<&str> = rest
            .iter()
            .copied()
            .filter(|x| !lex.word(w::AND_WORDS, x))
            .collect();
        let ords: Vec<Option<usize>> = parts.iter().map(|x| ordinal(lex, x)).collect();
        if ords.iter().all(Option::is_some) {
            let idx: Vec<usize> = ords
                .into_iter()
                .flatten()
                .filter_map(|n| range.clone().nth(n.wrapping_sub(1)))
                .collect();
            return (!idx.is_empty()).then_some(idx);
        }
        let q = rest.join(" ");
        let fits: Vec<usize> = vis
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                let n = normalise(&stem(e));
                let ws: Vec<&str> = n.split(' ').collect();
                n == q || rest.iter().all(|w| ws.iter().any(|x| word_fits(x, w)))
            })
            .map(|(i, _)| i)
            .collect();
        (fits.len() == 1).then_some(fits)
    }
}

fn stem(e: &Entry) -> String {
    if e.dir {
        return e.name.clone();
    }
    Path::new(&e.name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| e.name.clone())
}

/// A position said: an ordinal word of the language, or digits.
fn ordinal(lex: &cs_lang::Lexicon, x: &str) -> Option<usize> {
    lex.ordinal(x)
        .map(|n| n as usize)
        .or_else(|| x.parse::<usize>().ok().filter(|n| (1..=99).contains(n)))
}

/// A shortcut of kind `kind` said in other words ("maison", "docs").
fn place_said(lex: &cs_lang::Lexicon, kind: &str, q: &str) -> bool {
    use cs_lang::lex::browser::places as p;
    let c = match kind {
        "home" => p::HOME,
        "desktop" => p::DESKTOP,
        "documents" => p::DOCUMENTS,
        "downloads" => p::DOWNLOADS,
        "music" => p::MUSIC,
        "movies" => p::MOVIES,
        _ => return false,
    };
    lex.is(c, q)
}

/// A name's word `n` fits a spoken word `w`: equal, a prefix of 3 letters
/// or more, or within a small edit distance (0 up to 3 letters, 1 up to
/// 7, 2 beyond).
fn word_fits(n: &str, w: &str) -> bool {
    if n == w || (w.len() >= 3 && n.starts_with(w)) {
        return true;
    }
    let tol = match w.chars().count() {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    };
    tol > 0 && edit_distance(n, w) <= tol
}

pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(ca != cb))
                .min(prev[j + 1] + 1)
                .min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(name: &str, dir: bool, modified: u64) -> Entry {
        Entry {
            name: name.into(),
            path: PathBuf::from(format!("/t/{name}")),
            dir,
            size: Some(10),
            modified: Some(modified),
            link: false,
        }
    }

    fn browser(entries: Vec<Entry>) -> FileBrowser {
        FileBrowser {
            ready: true,
            lang: Lang::French,
            dir: PathBuf::from("/t"),
            all: entries,
            listing: 3,
            places: vec![Place {
                id: "p-downloads".into(),
                label: "Téléchargements".into(),
                kind: "downloads",
                path: PathBuf::from("/u/Downloads"),
            }],
            ..FileBrowser::default()
        }
    }

    fn sample() -> FileBrowser {
        browser(vec![
            e("Interview Marie.m4a", false, 50),
            e("interview-paul.mp3", false, 70),
            e("Musique", true, 10),
            e("notes.txt", false, 99),
            e("Vacances 2024", true, 20),
            e("message vocal.opus", false, 90),
        ])
    }

    fn name_of(b: &FileBrowser, nav: Option<VoiceNav>) -> Option<String> {
        match nav? {
            VoiceNav::Open(i) => Some(b.visible()[i].name.clone()),
            VoiceNav::Place(i) => Some(format!("place {}", b.places[i].label)),
            VoiceNav::Ambiguous(is) => Some(format!(
                "ambiguous {}",
                is.iter()
                    .map(|i| b.visible()[*i].name.clone())
                    .collect::<Vec<_>>()
                    .join("|")
            )),
            other => Some(format!("{other:?}")),
        }
    }

    #[test]
    fn folders_first_and_only_what_can_be_read() {
        let mut b = sample();
        let names: Vec<_> = b.visible().iter().map(|e| e.name.clone()).collect();
        assert_eq!(
            names,
            [
                "Musique",
                "Vacances 2024",
                "Interview Marie.m4a",
                "interview-paul.mp3",
                "message vocal.opus"
            ]
        );
        b.by_date = true;
        let names: Vec<_> = b.visible().iter().map(|e| e.name.clone()).collect();
        assert_eq!(names[2], "message vocal.opus", "newest file first");
        b.show_all = true;
        let n = b.node();
        let notes = n.props["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["name"] == "notes.txt")
            .unwrap()
            .clone();
        assert_eq!(notes["disabled"], true, "shown greyed, not selectable");
    }

    #[test]
    fn spoken_navigation_table() {
        let b = sample();
        let cases: &[(&str, Option<&str>)] = &[
            ("ouvre Musique", Some("Musique")),
            ("le dossier vacances", Some("Vacances 2024")),
            ("Va dans le dossier Vacance", Some("Vacances 2024")),
            ("le fichier message vocal", Some("message vocal.opus")),
            ("le troisième", Some("Interview Marie.m4a")),
            ("le premier fichier", Some("Interview Marie.m4a")),
            ("le plus récent", Some("message vocal.opus")),
            (
                "interview",
                Some("ambiguous Interview Marie.m4a|interview-paul.mp3"),
            ),
            ("l'interview de Paul", Some("interview-paul.mp3")),
            ("ouvre Téléchargements", Some("place Téléchargements")),
            ("remonte", Some("Up")),
            ("affiche tous les fichiers", Some("ShowAll(true)")),
            // Not on screen, or not a command: the model's.
            ("ouvre le dossier Photos", None),
            ("qu'est-ce que tu fais", None),
            ("notes", None),
        ];
        for (said, want) in cases {
            assert_eq!(
                name_of(&b, b.match_spoken(said)).as_deref(),
                *want,
                "{said}"
            );
        }
    }

    #[test]
    fn ids_are_of_the_current_listing() {
        let b = sample();
        assert_eq!(b.parse_id('e', "e3-1"), Some(1));
        assert_eq!(b.parse_id('e', "e2-1"), None, "an older listing");
        assert_eq!(b.parse_id('e', "../etc"), None);
        assert_eq!(b.parse_id('e', "e3-x"), None);
    }

    #[test]
    fn root_labels_and_plain_paths() {
        assert_eq!(component_label(Path::new("/")), "/");
        assert_eq!(component_label(Path::new("/a/Musique")), "Musique");
        #[cfg(windows)]
        {
            assert_eq!(component_label(Path::new(r"C:\")), "C:");
            assert_eq!(component_label(Path::new(r"\\nas\share\")), r"\\nas\share");
            let p = |s: &str| plain_path(PathBuf::from(s));
            assert_eq!(p(r"\\?\C:\Users\me"), PathBuf::from(r"C:\Users\me"));
            assert_eq!(p(r"\\?\UNC\nas\share\x"), PathBuf::from(r"\\nas\share\x"));
            assert_eq!(p(r"\\?\GLOBALROOT\x"), PathBuf::from(r"\\?\GLOBALROOT\x"));
            assert_eq!(p(r"C:\a"), PathBuf::from(r"C:\a"));
        }
    }

    /// This machine's places and its profile folder's listing:
    /// `cargo test -p cs-server system_places -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn system_places_of_this_machine() {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(PathBuf::from)
            .unwrap();
        let places = system_places(&home, Lang::French);
        for p in &places {
            eprintln!("{:10} {:28} {}", p.kind, p.label, p.path.display());
        }
        assert!(places.iter().any(|p| p.kind == "home"));
        let l = read_listing(&home).unwrap();
        eprintln!("{} -> {} entries:", l.dir.display(), l.entries.len());
        for e in &l.entries {
            eprintln!("  {}{}", e.name, if e.link { " (link)" } else { "" });
        }
        assert!(!l.dir.to_string_lossy().starts_with(r"\\?\"));
        assert!(
            l.entries
                .iter()
                .all(|e| e.name != "AppData" && e.name != "NTUSER.DAT")
        );
        #[cfg(windows)]
        {
            let root = read_listing(Path::new("C:\\")).unwrap();
            let names: Vec<&str> = root.entries.iter().map(|e| e.name.as_str()).collect();
            eprintln!("C:\\ -> {names:?}");
            assert!(!names.iter().any(|n| n.eq_ignore_ascii_case("Windows")));
        }
    }

    /// A fixed tree on a scratch disk: `root/{Alpha/{one.ogg, two.ogg,
    /// three.ogg}, Beta/{notes.txt}, top.ogg}`.
    fn tree() -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        std::fs::create_dir_all(root.join("Alpha")).unwrap();
        std::fs::create_dir_all(root.join("Beta")).unwrap();
        for f in [
            "Alpha/one.ogg",
            "Alpha/two.ogg",
            "Alpha/three.ogg",
            "Beta/notes.txt",
            "top.ogg",
        ] {
            std::fs::write(root.join(f), b"x").unwrap();
        }
        let root = plain_path(root.canonicalize().unwrap());
        (d, root)
    }

    fn id_of(b: &FileBrowser, name: &str) -> String {
        let n = b.node();
        n.props["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == name)
            .unwrap_or_else(|| panic!("{name} not listed"))["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn here(b: &FileBrowser) -> String {
        b.dir().file_name().unwrap().to_string_lossy().into_owned()
    }

    #[tokio::test]
    async fn history_back_forward_and_up() {
        let (_d, root) = tree();
        let host = crate::workflows::fake::FakeHost::default();
        let mut b = FileBrowser::picker(Pick::Any, true);
        b.begin(&host, Lang::French, Some(root.clone())).await;
        let n = b.node();
        assert_eq!(n.props["canBack"], false);
        assert_eq!(n.props["canForward"], false);
        // Into Alpha (a double-click), then up: two moves on the history.
        let alpha = id_of(&b, "Alpha");
        b.press(&host, &json!({"action": "open", "entry": alpha}))
            .await;
        assert_eq!(here(&b), "Alpha");
        b.press(&host, &json!({"action": "up"})).await;
        assert_eq!(here(&b), "root");
        // The folder just left is the active row.
        let n = b.node();
        assert_eq!(n.props["focus"], json!(id_of(&b, "Alpha")));
        // Back: Alpha; back again: root; forward: Alpha.
        b.press(&host, &json!({"action": "back"})).await;
        assert_eq!(here(&b), "Alpha");
        b.press(&host, &json!({"action": "back"})).await;
        assert_eq!(here(&b), "root");
        assert!(!b.can_back() && b.can_forward());
        b.press(&host, &json!({"action": "forward"})).await;
        assert_eq!(here(&b), "Alpha");
        // A new move clears forward.
        b.press(&host, &json!({"action": "back"})).await;
        let beta = id_of(&b, "Beta");
        b.press(&host, &json!({"action": "open", "entry": beta}))
            .await;
        assert_eq!(here(&b), "Beta");
        assert!(!b.can_forward());
        // Back at root: the row it was left by (Beta) is active again.
        b.press(&host, &json!({"action": "back"})).await;
        assert_eq!(b.node().props["focus"], json!(id_of(&b, "Beta")));
        assert!(matches!(
            b.press(&host, &json!({"action": "back"})).await,
            Browse::Refused(_)
        ));
        // Said: "précédent", "suivant", "remonte".
        assert_eq!(b.match_spoken("suivant"), Some(VoiceNav::Forward));
        assert_eq!(b.match_spoken("dossier précédent"), Some(VoiceNav::Back));
        assert_eq!(b.match_spoken("remonte"), Some(VoiceNav::Up));
    }

    fn names(b: &FileBrowser) -> Vec<String> {
        b.selection().iter().map(|e| e.name.clone()).collect()
    }

    #[tokio::test]
    async fn several_items_across_folders() {
        let (_d, root) = tree();
        let host = crate::workflows::fake::FakeHost::default();
        let mut b = FileBrowser::picker(Pick::Any, true);
        b.begin(&host, Lang::French, Some(root.join("Alpha"))).await;
        let sel = |b: &FileBrowser, name: &str, how: &str| json!({"action": "select", "entry": id_of(b, name), "how": how});
        // Click, Cmd-click, Shift-click.
        let v = sel(&b, "one.ogg", "one");
        b.press(&host, &v).await;
        let v = sel(&b, "two.ogg", "toggle");
        b.press(&host, &v).await;
        assert_eq!(names(&b), ["one.ogg", "two.ogg"]);
        let v = sel(&b, "one.ogg", "toggle");
        b.press(&host, &v).await;
        assert_eq!(names(&b), ["two.ogg"]);
        let v = sel(&b, "one.ogg", "range");
        b.press(&host, &v).await;
        // From the last one clicked (one.ogg) to it: sorted one, three, two.
        assert_eq!(names(&b), ["two.ogg", "one.ogg"]);
        // Another folder: the selection stays; a plain click there keeps
        // what Alpha holds.
        b.press(&host, &json!({"action": "up"})).await;
        let v = sel(&b, "top.ogg", "one");
        b.press(&host, &v).await;
        let v = sel(&b, "Beta", "toggle");
        b.press(&host, &v).await;
        assert_eq!(names(&b), ["two.ogg", "one.ogg", "top.ogg", "Beta"]);
        let n = b.node();
        let chips = n.props["selection"].as_array().unwrap().clone();
        assert_eq!(chips.len(), 4);
        let top = n.props["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == "top.ogg")
            .unwrap()
            .clone();
        assert_eq!(top["selected"], true);
        // A chip removed; a stale chip refused.
        b.press(
            &host,
            &json!({"action": "unselect", "item": chips[0]["id"]}),
        )
        .await;
        assert_eq!(names(&b), ["one.ogg", "top.ogg", "Beta"]);
        assert!(matches!(
            b.press(
                &host,
                &json!({"action": "unselect", "item": chips[1]["id"]})
            )
            .await,
            Browse::Refused(_)
        ));
        // Confirmed: the tray, in order.
        match b.press(&host, &json!({"action": "confirm"})).await {
            Browse::Confirmed(items) => assert_eq!(items.len(), 3),
            other => panic!("{other:?}"),
        }
        // A double-click on a file: that file alone.
        let top = id_of(&b, "top.ogg");
        match b
            .press(&host, &json!({"action": "open", "entry": top}))
            .await
        {
            Browse::Confirmed(items) => assert_eq!(items[0].name, "top.ogg"),
            other => panic!("{other:?}"),
        }
        b.press(&host, &json!({"action": "clear"})).await;
        assert!(b.selection().is_empty());
        assert!(matches!(
            b.press(&host, &json!({"action": "confirm"})).await,
            Browse::Refused(_)
        ));
    }

    #[tokio::test]
    async fn selection_by_voice_and_modes() {
        let (_d, root) = tree();
        let host = crate::workflows::fake::FakeHost::default();
        let mut b = FileBrowser::picker(Pick::Files, true);
        b.begin(&host, Lang::French, Some(root.join("Alpha"))).await;
        // Sorted by name: one, three, two.
        let nav = b
            .match_spoken("sélectionne le premier et le troisième")
            .unwrap();
        assert_eq!(nav, VoiceNav::Select(vec![0, 2]));
        b.apply_voice(&host, nav).await;
        assert_eq!(names(&b), ["one.ogg", "two.ogg"]);
        let nav = b.match_spoken("sélectionne three aussi").unwrap();
        b.apply_voice(&host, nav).await;
        assert_eq!(names(&b).len(), 3);
        let nav = b.match_spoken("désélectionne le premier").unwrap();
        b.apply_voice(&host, nav).await;
        assert_eq!(names(&b), ["two.ogg", "three.ogg"]);
        // "Celui-là aussi": the row last pressed.
        let one = id_of(&b, "one.ogg");
        b.press(
            &host,
            &json!({"action": "select", "entry": one, "how": "toggle"}),
        )
        .await;
        b.press(
            &host,
            &json!({"action": "select", "entry": id_of(&b, "one.ogg"), "how": "toggle"}),
        )
        .await;
        assert_eq!(names(&b), ["two.ogg", "three.ogg"]);
        let nav = b.match_spoken("sélectionne celui-là aussi").unwrap();
        b.apply_voice(&host, nav).await;
        assert_eq!(names(&b), ["two.ogg", "three.ogg", "one.ogg"]);
        assert_eq!(
            b.match_spoken("tout sélectionner"),
            Some(VoiceNav::SelectAll)
        );
        assert_eq!(b.match_spoken("désélectionne tout"), Some(VoiceNav::Clear));
        assert_eq!(b.match_spoken("ouvre-les"), Some(VoiceNav::Confirm));
        assert_eq!(b.match_spoken("select all"), Some(VoiceNav::SelectAll));
        // Near misses: not selection commands.
        assert_eq!(b.match_spoken("sélectionne"), None);
        assert_eq!(b.match_spoken("sélectionne le fichier photo"), None);
        // Folders mode: files greyed, folders not selectable as files.
        let mut f = FileBrowser::picker(Pick::Folders, false);
        f.begin(&host, Lang::French, Some(root.clone())).await;
        let n = f.node();
        let top = n.props["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == "top.ogg")
            .unwrap()
            .clone();
        assert_eq!(top["disabled"], true);
        assert_eq!(n.props["pick"], "folders");
        assert!(n.props.get("selection").is_none(), "one item: no tray");
        // Audio mode (the reference pickers): one file, the text greyed.
        let mut a = FileBrowser::picker(Pick::Audio, false);
        a.begin(&host, Lang::French, Some(root.join("Beta"))).await;
        assert!(a.visible().is_empty(), "the text is filtered out");
    }

    #[test]
    fn distances() {
        assert_eq!(edit_distance("vacance", "vacances"), 1);
        assert!(word_fits("vacances", "vacance"));
        assert!(!word_fits("paul", "marie"));
    }
}
