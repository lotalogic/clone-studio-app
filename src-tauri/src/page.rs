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

//! A web page shown in place of the assistant view (`open_page`, "ouvre
//! lemonde.fr"; AGENTS.md, "A web page in place of the assistant view").
//!
//! The page is a webview of its own (`page`), a native child view of the
//! main window laid over the Conversation tab's area, which the UI reports
//! (`set_page_frame`): any site loads, including those that forbid being
//! framed. It is isolated from the app:
//!
//! - **No IPC.** Tauri refuses every command from a remote origin unless a
//!   capability names that origin (`webview/mod.rs`, `on_message`); ours
//!   name none (a test reads them). On top of that the invoke handler
//!   refuses any webview but `main` ([`only_main`]).
//! - **Its own store**: private or a separate persistent profile per kept
//!   site. No cookie or storage is shared with the app's webview.
//! - **No device**: every permission request is denied (microphone, camera;
//!   wry grants media capture by default on macOS). The one exception is
//!   not a device: the voice message's virtual microphone ([`MIC_SCRIPT`],
//!   main frame), armed by the host only, for one take of speech the app
//!   generated, after the user's click (`voice_message.rs`).
//! - **Downloads** use a native save dialog or an explicit assistant download action.
//! - **No pop-up windows**: links and scripts meant for a new tab or window
//!   navigate the same view, after the same checks. A script of ours
//!   ([`NEW_WINDOW_SCRIPT`], injected at document start in every frame)
//!   turns them into ordinary navigations in the page; what it misses
//!   reaches the platform's new-window delegate, which navigates the view
//!   too ([`native`]'s `on_new_window`).
//! - **Navigation**: every navigation the platform asks about (links,
//!   redirects, frames, forms) goes through [`allowed`]: public http(s)
//!   only, the shared SSRF rule, the name resolved first. WebKit asks for
//!   every frame; WebView2's `on_navigation` covers the top page only, so
//!   frames are checked by a `FrameNavigationStarting` handler of ours.
//!
//! Windows (WebView2) differs in two gestures: a hover dispatches the
//! pointer and mouse events to the item (what React's listeners need) but
//! no native pointer move, so a style shown by CSS `:hover` alone does not
//! appear (WebView2 in windowed mode has no input-injection API, and
//! moving the user's cursor is not ours to do); typing goes through
//! `execCommand('insertText')` and the value setter, not the input
//! method's `insertText:`.
//! - **No drag and drop to the app**: the view's drag-drop handler is off,
//!   so a file dropped on the page never reaches the app's listeners.
//!
//! User-requested inspection and clicks run in the external view only.

use cs_agent::web::page::{self as policy, PageRefused};
use cs_server::page::{
    OpenBudget, PageAction, PageHost, PageOpened, PageReport, PageRequest, clean_title,
};
use cs_server::page_sense::{self, PageEvidence, PageStateHint, PageStateKind};
use cs_server::page_tabs::{Actor, OpenAt, Owner, TabPage, TabSet, TabTask};
use cs_server::{ApiError, ApiResult};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Url};

use crate::commands::{self, now_ms};
use crate::settings::{Settings, StageSurface};
use crate::state::AppState;

/// The start of every page tab's webview label (`page-<tab id>`).
pub const PAGE_LABEL_PREFIX: &str = "page";
/// The app's own webview: the only one whose commands run.
pub const MAIN_LABEL: &str = "main";
pub const EV_PAGE_CHANGED: &str = "page://changed";

/// The platforms where the page is a view of the app's window (Tauri's
/// multi-webview, feature `unstable`, enabled for these targets only).
/// Elsewhere (Linux, where child webviews are packed in a GTK box rather
/// than placed), pages open in the default browser.
pub const EMBEDDED: bool = cfg!(any(target_os = "macos", target_os = "windows"));

/// Injected into every frame of the page's view at document start: links,
/// forms and `window.open` meant for a new window navigate the view itself
/// (`tests/page-new-window.mjs` checks it). An IIFE that defines no global
/// and calls no IPC; the navigations it starts go through [`allowed`].
pub const NEW_WINDOW_SCRIPT: &str = include_str!("page_new_window.js");

/// Injected into the page's main frame at document start, its name and key
/// filled in per view ([`mic_script`]): the voice message's virtual
/// microphone. Unarmed it passes every request to the platform (denied);
/// armed by the host for one take, the next audio-only request gets the
/// generated speech (`examples/page_mic_probe.rs` checks it in WebKit).
pub const MIC_SCRIPT: &str = include_str!("page_mic.js");

/// The webview label of tab `id`.
pub(crate) fn label(id: u64) -> String {
    format!("{PAGE_LABEL_PREFIX}-{id}")
}

/// The mic script with this view's hook name and key.
fn mic_script(name: &str, key: &str) -> String {
    MIC_SCRIPT
        .replace("__CS_MIC_NAME__", name)
        .replace("__CS_MIC_KEY__", key)
}

/// Longest wait for a name's resolution before a navigation.
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(3);
/// A name found public is not resolved again for this long.
const RESOLVE_CACHE: Duration = Duration::from_secs(30);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------- DTOs

/// `PageView` in api.ts.
// Made once per event and serialised at once: the size of its open variant
// costs nothing worth a box.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum PageViewDto {
    Closed,
    Unsupported,
    Open {
        url: String,
        address: AddressDto,
        title: String,
        loading: bool,
        notice: Option<NoticeDto>,
        /// The stage takes the page's place for now (a step, a question
        /// or an approval waits for the user): the page is hidden, not
        /// closed.
        stage_first: bool,
        /// Something on the stage waits for the user (with `stage_first`
        /// false: the user came back to the page; the bar offers the step).
        step_waiting: bool,
        /// This site's session: `kept` (a dedicated persistent store),
        /// `off` (private, the default), `unavailable` (this system cannot
        /// keep one apart: macOS before 14, Windows, Linux).
        session: &'static str,
        /// Every tab, in the strip's order (the one above among them).
        tabs: Vec<TabDto>,
    },
}

/// `PageTab` in api.ts: one tab of the strip.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabDto {
    pub id: u64,
    /// The site, as the bar shows it.
    pub host: String,
    /// The page's title (cleaned, the site's data).
    pub title: String,
    pub loading: bool,
    /// What the task holding this tab is busy with (the badge).
    pub task: Option<TabTask>,
    /// The tab shown.
    pub shown: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddressDto {
    pub host: String,
    pub ascii: String,
    pub idn: bool,
    pub secure: bool,
}

impl From<policy::PageAddress> for AddressDto {
    fn from(a: policy::PageAddress) -> Self {
        Self {
            host: a.host,
            ascii: a.ascii,
            idn: a.idn,
            secure: a.secure,
        }
    }
}

/// `PageNotice` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoticeDto {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub at: u64,
}

/// `PageFrame` in api.ts: CSS pixels of the window's content.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct FrameDto {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl FrameDto {
    /// A frame the view can take: finite, at least 1 px, not absurd.
    fn usable(self) -> Option<Self> {
        let ok = |v: f64, lo: f64| v.is_finite() && v >= lo && v < 100_000.0;
        (ok(self.x, 0.0) && ok(self.y, 0.0) && ok(self.width, 1.0) && ok(self.height, 1.0))
            .then_some(self)
    }
}

// ---------------------------------------------------------------- state

/// One tab's page: what the bar shows of it and what it was opened for.
struct Shown {
    url: Url,
    title: String,
    loading: bool,
    /// When the main frame finished its last navigation (`PageLoadEvent::Finished`).
    loaded_at: Option<Instant>,
    notice: Option<NoticeDto>,
    /// The last state seen (`sign_in`, `blocked_by_dialog`, `ready`), for
    /// the model's context; refreshed by [`watch_state`] while not ready.
    state: Option<&'static str>,
    /// What it was opened for: its life follows that.
    opener: Opener,
}

/// One tab: its page and its view's own facts.
struct TabState {
    shown: Shown,
    /// The site whose kept session the view uses (`None`: private).
    store: Option<String>,
    /// The view's virtual microphone: its hook's name and key (new with
    /// each view).
    mic: Option<(String, String)>,
}

impl TabPage for TabState {
    fn site(&self) -> Option<String> {
        Some(site_of(&self.shown.url))
    }
}

tokio::task_local! {
    /// The task a future runs for ([`in_tab`]): its page actions go to its
    /// own tab, shown or not, never to the tab shown in its place.
    static TASK_TAB: TaskTab;
}

/// A long-running task's hold on a tab (a discussion watch, an outreach
/// batch): its key and what it does (the tab's badge).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TaskTab {
    key: u64,
    task: TabTask,
}

impl TaskTab {
    /// The task's key (one per task run).
    pub(crate) fn key(self) -> u64 {
        self.key
    }

    fn owner(self) -> Owner {
        Owner {
            key: self.key,
            task: self.task,
        }
    }
}

/// Who acts now: the task this future runs for, else the tab shown.
fn actor() -> Actor {
    TASK_TAB
        .try_with(|t| Actor::Task(t.key))
        .unwrap_or(Actor::Front)
}

fn task_now() -> Option<TaskTab> {
    TASK_TAB.try_with(|t| *t).ok()
}

/// What a page was opened for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Opener {
    /// The user asked to see it ("ouvre lemonde.fr", a search): it stays
    /// until they close it, hidden while a workflow that does not use it
    /// runs.
    User,
    /// Opened for clone task `n` (a voice from a messaging site): it
    /// closes when the task ends or no longer needs it.
    Task(u64),
    /// Opened while a workflow ran (no clone task): it closes with it.
    Workflow,
}

/// What an assistant-requested download became.
#[derive(Debug)]
enum Saved {
    /// Saved at this path.
    Path(String),
    /// Already saved from this address (download memory): not downloaded
    /// again; the user is asked.
    Known {
        url: String,
        path: String,
        at_ms: u64,
    },
}

type DownloadResult = tokio::sync::oneshot::Sender<Result<Saved, String>>;

struct RequestedDownload {
    page: Url,
    since: Instant,
    result: DownloadResult,
}

/// The saved files, most recent first (the download memory; the former
/// `web-downloads.json` is migrated into it at launch).
fn read_download_history(app: &AppHandle) -> Vec<String> {
    let mem = app.state::<AppState>().engine.downloads().clone();
    mem.migrate_web_history();
    mem.file_paths()
}

/// The newest file the page view saved that still exists and that the
/// decoder reads (a voice note: Ogg/Opus, M4A…), for `clone_voice`'s
/// `download: "last"`.
pub(crate) fn recent_audio_download(app: &AppHandle) -> Option<std::path::PathBuf> {
    recent_audio_downloads(app, 1).into_iter().next()
}

/// The `n` newest such files, saved in the last [`CANDIDATE_WINDOW`] (the
/// voice notes just downloaded to choose from: `downloads: "last:N"`).
pub(crate) fn recent_audio_downloads(app: &AppHandle, n: usize) -> Vec<std::path::PathBuf> {
    let all = audio_downloads(app);
    if n <= 1 {
        return all.into_iter().take(1).collect();
    }
    let fresh = |p: &std::path::PathBuf| {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|e| e < CANDIDATE_WINDOW)
    };
    let mut out: Vec<_> = all.into_iter().filter(fresh).take(n).collect();
    if out.is_empty() {
        out = audio_downloads(app).into_iter().take(1).collect();
    }
    out
}

/// Notes downloaded within this are "just downloaded".
const CANDIDATE_WINDOW: Duration = Duration::from_secs(15 * 60);

fn audio_downloads(app: &AppHandle) -> Vec<std::path::PathBuf> {
    read_download_history(app)
        .into_iter()
        .map(std::path::PathBuf::from)
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase)
                    .is_some_and(|e| cs_engine::media::SUPPORTED_EXTENSIONS.contains(&e.as_str()))
        })
        .collect()
}

/// A saved file goes into the download memory (its hash computed in the
/// background); the file itself is the user's and is never deleted.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn remember_download(app: &AppHandle, url: Option<&Url>, path: &std::path::Path) {
    let mem = app.state::<AppState>().engine.downloads().clone();
    let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    mem.record_file(url.map(Url::as_str), path, bytes);
    let path = path.to_path_buf();
    tauri::async_runtime::spawn_blocking(move || {
        if let Ok(h) = cs_engine::downloads::file_sha256(&path) {
            mem.set_file_hash(&path, &h);
        }
    });
}

/// The file `url` saved before and still there, unless the user just chose
/// to download it again.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn known_download(app: &AppHandle, url: &Url) -> Option<Saved> {
    let v = views(app)?;
    let key = cs_engine::downloads::normalise_url(url.as_str())?;
    {
        let mut again = lock(&v.download_again);
        if again
            .as_ref()
            .is_some_and(|(k, at)| *k == key && at.elapsed() < Duration::from_secs(120))
        {
            *again = None;
            return None;
        }
    }
    let mem = app.state::<AppState>().engine.downloads().clone();
    let known = mem.recall_file(url.as_str())?;
    log::info!("page: a download saved before was not downloaded again");
    Some(Saved::Known {
        url: url.to_string(),
        path: known.path.to_string_lossy().into_owned(),
        at_ms: known.at_ms,
    })
}

/// The stage asks: open the saved file, or download it again.
fn ask_known(app: &AppHandle, url: String) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Some(h) = app.try_state::<crate::stage::StageHost>() else {
            return;
        };
        let mut args = serde_json::Map::new();
        args.insert("url".into(), url.into());
        if let Err(e) = h
            .workflows
            .start("web_download", &args, cs_server::workflows::Origin::Click)
            .await
        {
            log::info!("page: the download question was not shown: {}", e.message);
        }
    });
}

/// The download memory on the stage (`web_download`, `downloads_list`).
pub struct AppDownloads {
    pub app: AppHandle,
}

#[async_trait::async_trait]
impl cs_server::workflows::downloads::DownloadsHost for AppDownloads {
    async fn known_file(&self, url: &str) -> Option<cs_server::workflows::downloads::KnownFile> {
        let mem = self.app.state::<AppState>().engine.downloads().clone();
        let url = url.to_string();
        let k = commands::blocking(move || mem.recall_file(&url))
            .await
            .ok()
            .flatten()?;
        let name = |p: Option<&std::path::Path>| {
            p.and_then(|p| p.file_name())
                .map(|n| clean_title(&n.to_string_lossy()))
                .unwrap_or_default()
        };
        Some(cs_server::workflows::downloads::KnownFile {
            name: name(Some(&k.path)),
            folder: name(k.path.parent()),
            at_ms: k.at_ms,
            bytes: k.bytes,
        })
    }

    async fn reveal_file(&self, url: &str) -> ApiResult<()> {
        let mem = self.app.state::<AppState>().engine.downloads().clone();
        let url = url.to_string();
        let k = commands::blocking(move || mem.recall_file(&url))
            .await
            .map_err(|e| ApiError::failed(e.to_string()))?
            .ok_or_else(|| ApiError::not_found("The file is no longer where it was saved."))?;
        // Shown in its folder, never opened: a downloaded file could be a
        // program.
        tauri_plugin_opener::reveal_item_in_dir(&k.path)
            .map_err(|e| ApiError::failed(e.to_string()))
    }

    async fn download_again(&self, url: &str) -> ApiResult<()> {
        redo_download(&self.app, url).await
    }

    async fn remembered(&self) -> Vec<cs_engine::downloads::Remembered> {
        let mem = self.app.state::<AppState>().engine.downloads().clone();
        commands::blocking(move || mem.list())
            .await
            .unwrap_or_default()
    }
}

/// The same download click again, the memory set aside for `url`: the new
/// file is saved beside the old one.
#[cfg(any(target_os = "macos", target_os = "windows"))]
async fn redo_download(app: &AppHandle, url: &str) -> ApiResult<()> {
    let v = views(app).ok_or_else(|| ApiError::unavailable("No embedded page."))?;
    let args = lock(&v.download_args)
        .clone()
        .ok_or_else(|| ApiError::not_found("There is no download to do again."))?;
    let view = v
        .target()
        .and_then(|id| app.get_webview(&label(id)))
        .ok_or_else(|| ApiError::unavailable("The page is closed."))?;
    let page = v
        .page(|s| s.url.clone())
        .ok_or_else(|| ApiError::unavailable("The page is closed."))?;
    let _serial = v.download_action.lock().await;
    if let Some(key) = cs_engine::downloads::normalise_url(url) {
        *lock(&v.download_again) = Some((key, Instant::now()));
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    *lock(&v.download_request) = Some(RequestedDownload {
        page,
        since: Instant::now(),
        result: tx,
    });
    let script = format!("{}({args})", include_str!("page_controls.js"));
    view.eval(script)
        .map_err(|e| ApiError::failed(e.to_string()))?;
    match tokio::time::timeout(Duration::from_secs(8), rx).await {
        Ok(Ok(Ok(Saved::Path(path)))) => {
            log::info!("page: a download was done again");
            let _ = path;
            Ok(())
        }
        Ok(Ok(Ok(Saved::Known { .. }))) => Err(ApiError::failed(
            "The page gave the same file again without downloading it.",
        )),
        Ok(Ok(Err(e))) => Err(ApiError::failed(e)),
        _ => {
            lock(&v.download_request).take();
            Err(ApiError::failed(
                "The page did not start the download; ask me to download it again from the page.",
            ))
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
async fn redo_download(_: &AppHandle, _: &str) -> ApiResult<()> {
    Err(ApiError::unavailable("No embedded page on this system."))
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn save_without_replacing(
    source: &std::path::Path,
    path: &std::path::Path,
) -> std::io::Result<std::path::PathBuf> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    let mut temp = tempfile::TempPath::try_from_path(source)?;
    for n in 0u32.. {
        let dest = if n == 0 {
            path.to_owned()
        } else {
            path.with_file_name(format!("{stem} ({n}){ext}"))
        };
        match temp.persist_noclobber(&dest) {
            Ok(()) => return Ok(dest),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => temp = e.path,
            Err(e) => return Err(e.error),
        }
    }
    Err(std::io::Error::other("No available download filename"))
}

/// Waits (at most `cap`) until the file at `path` has content and its size
/// holds for 300 ms.
fn wait_written(path: &std::path::Path, cap: Duration) {
    let start = Instant::now();
    let size = || std::fs::metadata(path).map_or(0, |m| m.len());
    let mut last = size();
    let mut since = Instant::now();
    while start.elapsed() < cap {
        std::thread::sleep(Duration::from_millis(100));
        let now = size();
        if now != last {
            last = now;
            since = Instant::now();
        } else if now > 0 && since.elapsed() >= Duration::from_millis(300) {
            return;
        }
    }
    log::info!("page: a download's size did not settle ({last} bytes)");
}

/// A file just saved as `saved` (`name (n).ext`) whose content is the same
/// as a copy already there (`name.ext`, `name (k).ext`): that copy, after
/// the new one is removed (each retry of the same voice notes made one more
/// copy, 2026-11-26). The user's existing copies are never touched.
fn reuse_identical(saved: &std::path::Path) -> std::path::PathBuf {
    let (Some(dir), Some(stem), ext) = (
        saved.parent(),
        saved.file_stem().map(|s| s.to_string_lossy().into_owned()),
        saved
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default(),
    ) else {
        return saved.to_path_buf();
    };
    // "name (3)" → "name".
    let base = match stem.rsplit_once(" (") {
        Some((b, n)) if n.ends_with(')') && n[..n.len() - 1].parse::<u32>().is_ok() => b,
        _ => return saved.to_path_buf(),
    };
    let Ok(new) = std::fs::read(saved) else {
        return saved.to_path_buf();
    };
    let mut copies: Vec<std::path::PathBuf> = vec![dir.join(format!("{base}{ext}"))];
    copies.extend((1..100).map(|k| dir.join(format!("{base} ({k}){ext}"))));
    for c in copies {
        if c == saved {
            break;
        }
        if std::fs::metadata(&c).is_ok_and(|m| m.len() == new.len() as u64)
            && std::fs::read(&c).is_ok_and(|b| b == new)
            && std::fs::remove_file(saved).is_ok()
        {
            return c;
        }
    }
    saved.to_path_buf()
}

/// Managed by Tauri.
pub struct PageViews {
    /// `assistant.web`: the tools are offered and a page may stay open.
    web: AtomicBool,
    budget: Mutex<OpenBudget>,
    download_request: Mutex<Option<RequestedDownload>>,
    download_action: tokio::sync::Mutex<()>,
    /// The last download action's arguments: "retélécharge" does the same
    /// click again.
    download_args: Mutex<Option<serde_json::Value>>,
    /// An address the user chose to download again, for a short while: the
    /// download memory does not stop it.
    download_again: Mutex<Option<(String, Instant)>>,
    /// The tabs and the one shown.
    tabs: Mutex<TabSet<TabState>>,
    /// The next task key ([`claim_tab`]).
    next_task: std::sync::atomic::AtomicU64,
    /// The last frame the UI reported (`None`: hidden).
    frame: Mutex<Option<FrameDto>>,
    /// The number of the newest frame the window sent (`accept_frame`).
    frame_seq: Mutex<u64>,
    /// The last usable frame: the size a tab not shown keeps, off screen.
    last_frame: Mutex<Option<FrameDto>>,
    /// The tab whose view is on screen now.
    on_screen: Mutex<Option<u64>>,
    /// Serialises creating, moving and closing the view.
    view: tokio::sync::Mutex<()>,
    /// Names found public lately.
    resolved: Mutex<HashMap<String, Instant>>,
    /// Something on the stage waits for the user ([`set_attention`]).
    attention: AtomicBool,
    /// The user chose the page while it waits (the shown page's tab).
    page_chosen: AtomicBool,
    /// The user chose the strip's first tab, the assistant: the stage in
    /// front of the page until a page tab is chosen or a page opens in front.
    stage_chosen: AtomicBool,
    /// A workflow that does not use the page runs: the user's page is
    /// hidden behind it (kept, not reloaded) until it ends.
    parked: AtomicBool,
    /// Sites asked "stay signed in?" and answered "not this time" during
    /// this app session.
    stay_later: Mutex<std::collections::HashSet<String>>,
    /// Sites asked "stay signed in?" during this app session: a question
    /// still unanswered once the sign-in page is gone waits in the stage's
    /// waiting list ([`stay_questions`]).
    stay_asked: Mutex<std::collections::HashSet<String>>,
    /// The window shows the page and the assistant side by side (wide
    /// enough): a waiting step never hides the page ([`set_page_side`]).
    side: AtomicBool,
    /// The dismiss buttons of the last notice reported to the model: a
    /// click on one counts against [`page_sense::DISMISSALS_PER_TURN`].
    dismiss_ids: Mutex<Vec<String>>,
    /// The page's state watcher runs ([`watch_state`]).
    watching: AtomicBool,
    /// A request interrupted by a wait on the page, to resume when it ends
    /// (`cs_server::resume`).
    resume: Mutex<cs_server::resume::Resume>,
    /// This turn's request (its id, the user's words, whether it is a
    /// continuation), and whether it used the page tools.
    request: Mutex<Option<(String, String, bool)>>,
    used_page: AtomicBool,
    /// The next turn is a continuation the host starts.
    continuing: AtomicBool,
    /// The latest audio inspection: the page, when, how many notes were
    /// long enough (`clone_voice` collects the others too).
    last_audio: Mutex<Option<(String, Instant, usize)>>,
}

impl PageViews {
    pub fn new(settings: &Settings) -> Self {
        Self {
            web: AtomicBool::new(settings.assistant_web),
            budget: Mutex::new(OpenBudget::default()),
            download_request: Mutex::new(None),
            download_action: tokio::sync::Mutex::new(()),
            download_args: Mutex::new(None),
            download_again: Mutex::new(None),
            tabs: Mutex::new(TabSet::default()),
            next_task: std::sync::atomic::AtomicU64::new(1),
            frame: Mutex::new(None),
            frame_seq: Mutex::new(0),
            last_frame: Mutex::new(None),
            on_screen: Mutex::new(None),
            view: tokio::sync::Mutex::new(()),
            resolved: Mutex::new(HashMap::new()),
            attention: AtomicBool::new(false),
            side: AtomicBool::new(false),
            parked: AtomicBool::new(false),
            stay_later: Mutex::new(std::collections::HashSet::new()),
            stay_asked: Mutex::new(std::collections::HashSet::new()),
            page_chosen: AtomicBool::new(false),
            stage_chosen: AtomicBool::new(false),
            dismiss_ids: Mutex::new(Vec::new()),
            watching: AtomicBool::new(false),
            resume: Mutex::new(Default::default()),
            request: Mutex::new(None),
            used_page: AtomicBool::new(false),
            continuing: AtomicBool::new(false),
            last_audio: Mutex::new(None),
        }
    }

    /// Runs `f` on the page `actor()` acts on (see [`actor`]).
    fn page<R>(&self, f: impl FnOnce(&mut Shown) -> R) -> Option<R> {
        self.tab(|t| f(&mut t.shown))
    }

    fn tab<R>(&self, f: impl FnOnce(&mut TabState) -> R) -> Option<R> {
        let mut g = lock(&self.tabs);
        let id = g.target(actor())?;
        g.get_mut(id).map(|t| f(&mut t.page))
    }

    /// Runs `f` on tab `id`'s page (a view's own callbacks).
    fn page_of<R>(&self, id: u64, f: impl FnOnce(&mut Shown) -> R) -> Option<R> {
        lock(&self.tabs).get_mut(id).map(|t| f(&mut t.page.shown))
    }

    fn tab_of<R>(&self, id: u64, f: impl FnOnce(&mut TabState) -> R) -> Option<R> {
        lock(&self.tabs).get_mut(id).map(|t| f(&mut t.page))
    }

    /// The tab `actor()` acts on.
    fn target(&self) -> Option<u64> {
        lock(&self.tabs).target(actor())
    }

    /// The tab shown.
    fn front(&self) -> Option<u64> {
        lock(&self.tabs).front()
    }

    /// A tab shown at `url`, as `open_page` leaves it once loaded.
    #[cfg(test)]
    fn open_for_test(&self, url: Url) -> u64 {
        let page = TabState {
            shown: Shown {
                url,
                title: String::new(),
                loading: false,
                loaded_at: None,
                notice: None,
                state: None,
                opener: Opener::User,
            },
            store: None,
            mic: None,
        };
        lock(&self.tabs).insert(page, None, true).unwrap_or(0)
    }

    fn dto(&self) -> PageViewDto {
        let g = lock(&self.tabs);
        let front = g.front();
        let tabs = g
            .tabs()
            .iter()
            .map(|t| TabDto {
                id: t.id,
                host: site_of(&t.page.shown.url),
                title: t.page.shown.title.clone(),
                loading: t.page.shown.loading,
                task: t.owner.map(|o| o.task),
                shown: Some(t.id) == front,
            })
            .collect();
        let shown = front.and_then(|id| g.get(id)).map(|t| &t.page);
        match shown.map(|t| (&t.shown, &t.store)) {
            Some((s, store)) => PageViewDto::Open {
                url: s.url.to_string(),
                address: policy::address(&s.url).into(),
                title: s.title.clone(),
                loading: s.loading,
                notice: s.notice.clone(),
                stage_first: assistant_shown(
                    self.attention.load(Ordering::SeqCst),
                    self.page_chosen.load(Ordering::SeqCst),
                    self.side.load(Ordering::SeqCst),
                    self.parked.load(Ordering::SeqCst),
                    self.stage_chosen.load(Ordering::SeqCst),
                ),
                step_waiting: self.attention.load(Ordering::SeqCst),
                session: if !sessions_supported() {
                    "unavailable"
                } else if store.as_deref() == Some(policy::address(&s.url).host.as_str()) {
                    "kept"
                } else {
                    "off"
                },
                tabs,
            },
            None if EMBEDDED => PageViewDto::Closed,
            None => PageViewDto::Unsupported,
        }
    }
}

fn views(app: &AppHandle) -> Option<tauri::State<'_, PageViews>> {
    app.try_state::<PageViews>()
}

fn changed(app: &AppHandle) {
    if let Some(v) = views(app) {
        commands::emit(app, EV_PAGE_CHANGED, v.dto());
    }
}

/// From the webview's callbacks (main thread): the event is sent from a
/// task, never inside the platform's delegate call.
fn changed_later(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move { changed(&app) });
}

/// A turn of the user starts: it may open one page.
pub fn begin_turn(app: &AppHandle, turn_id: &str) {
    if let Some(v) = views(app) {
        lock(&v.budget).begin_turn(turn_id);
    }
}

/// The turn ended: no page opens until the next one. A request that used
/// the page and ends while the page waits for the user (signing in, a
/// dialog of theirs) is recorded, to resume when the wait ends.
pub fn end_turn(app: &AppHandle) {
    if let Some(v) = views(app) {
        lock(&v.budget).end_turn();
        lock(&v.download_request).take();
        let req = lock(&v.request).take();
        let used = v.used_page.swap(false, Ordering::SeqCst);
        let at = v.page(|s| (s.state.unwrap_or(""), site_of(&s.url)));
        if let (Some((turn, words, continuation)), true, Some((state, site))) = (req, used, at)
            && lock(&v.resume).record(&turn, &words, state, &site, continuation, Instant::now())
        {
            log::info!("continuation: turn {turn} waits for the page ({state} on {site})");
        }
    }
}

/// A request of the user begins (`continuation`: the host's own, resuming
/// one): any other one waiting for the page is dropped, the user spoke.
pub fn note_request(app: &AppHandle, turn_id: &str, words: &str) -> bool {
    let Some(v) = views(app) else { return false };
    let continuation = v.continuing.swap(false, Ordering::SeqCst);
    if !continuation && let Some(p) = lock(&v.resume).cancel(cs_server::resume::Cancel::UserSpoke) {
        log::info!(
            "continuation: turn {} no longer waits (the user spoke)",
            p.turn_id
        );
    }
    *lock(&v.request) = Some((turn_id.to_string(), words.to_string(), continuation));
    v.used_page.store(false, Ordering::SeqCst);
    continuation
}

/// A cancel, or sleep: nothing resumes.
pub fn drop_resume(app: &AppHandle, why: cs_server::resume::Cancel) {
    if let Some(v) = views(app)
        && let Some(p) = lock(&v.resume).cancel(why)
    {
        log::info!("continuation: turn {} no longer waits ({why:?})", p.turn_id);
    }
}

/// Notes long enough the latest audio inspection of the page shown found
/// (within 10 minutes).
pub(crate) fn page_audio_count(app: &AppHandle) -> usize {
    let Some(v) = views(app) else { return 0 };
    let url = v.page(|s| s.url.to_string());
    match (&*lock(&v.last_audio), url) {
        (Some((u, at, n)), Some(now)) if *u == now && at.elapsed() < Duration::from_secs(600) => *n,
        _ => 0,
    }
}

/// The next turn is the host's continuation (see [`watch_state`]).
pub(crate) fn mark_continuation(app: &AppHandle) {
    if let Some(v) = views(app) {
        v.continuing.store(true, Ordering::SeqCst);
    }
}

fn used_page(app: &AppHandle) {
    if let Some(v) = views(app) {
        v.used_page.store(true, Ordering::SeqCst);
    }
}

/// `assistant.web` changed. Off: the tools go away and every tab closes
/// (the user turned the web off).
pub async fn web_changed(app: &AppHandle, on: bool) {
    let Some(v) = views(app) else { return };
    v.web.store(on, Ordering::SeqCst);
    if !on {
        close_all(app, "web access turned off").await;
    }
}

/// The page shown now, for the assistant's context.
pub fn context(app: &AppHandle) -> Option<cs_agent::PageBrief> {
    let v = views(app)?;
    v.page(|s| cs_agent::PageBrief {
        url: s.url.to_string(),
        title: s.title.clone(),
        state: s.state.map(str::to_string),
    })
}

/// The tools are offered (for the prompt).
pub fn offered(app: &AppHandle) -> bool {
    views(app).is_some_and(|v| v.web.load(Ordering::SeqCst))
}

// ---------------------------------------------------------------- policy

/// What a refusal says to the model.
fn refused(e: &PageRefused) -> ApiError {
    match e {
        PageRefused::Private | PageRefused::Scheme | PageRefused::Credentials => {
            ApiError::forbidden(format!("Not opened: {e}."))
        }
        _ => ApiError::invalid(format!("Not opened: {e}.")),
    }
}

/// Resolves `host` with the system's resolver, waiting at most
/// [`RESOLVE_TIMEOUT`]. Blocking: run off the async runtime, or on the
/// main thread inside a navigation decision (which must answer at once).
fn resolve_blocking(host: &str) -> Result<Vec<SocketAddr>, PageRefused> {
    let (tx, rx) = std::sync::mpsc::channel();
    let name = host.to_string();
    let spawned = std::thread::Builder::new()
        .name("cs-page-resolve".into())
        .spawn(move || {
            let _ = tx.send(
                (name.as_str(), 443)
                    .to_socket_addrs()
                    .map(Iterator::collect),
            );
        });
    if spawned.is_err() {
        return Err(PageRefused::Unresolved);
    }
    match rx.recv_timeout(RESOLVE_TIMEOUT) {
        Ok(Ok(addrs)) => Ok(addrs),
        _ => Err(PageRefused::Unresolved),
    }
}

impl PageViews {
    /// The full check of one address: the address itself, then every
    /// address its name resolves to (cached a little when public).
    fn check(&self, u: &Url) -> Result<(), PageRefused> {
        self.check_with(u, resolve_blocking)
    }

    /// [`Self::check`] with the resolver given (tests: a timeout, a private
    /// answer).
    fn check_with(
        &self,
        u: &Url,
        resolve: impl FnOnce(&str) -> Result<Vec<SocketAddr>, PageRefused>,
    ) -> Result<(), PageRefused> {
        policy::navigation_allowed(u)?;
        let Some(host) = policy::host_to_resolve(u) else {
            return Ok(());
        };
        if lock(&self.resolved)
            .get(&host)
            .is_some_and(|t| t.elapsed() < RESOLVE_CACHE)
        {
            return Ok(());
        }
        let addrs = resolve(&host)?;
        policy::resolution_allowed(&addrs)?;
        let mut cache = lock(&self.resolved);
        cache.retain(|_, t| t.elapsed() < RESOLVE_CACHE);
        cache.insert(host, Instant::now());
        Ok(())
    }

    /// A notice in tab `id`'s bar.
    fn note(
        &self,
        id: u64,
        kind: &'static str,
        reason: Option<&'static str>,
        host: Option<String>,
    ) {
        self.page_of(id, |s| {
            s.notice = Some(NoticeDto {
                kind,
                reason,
                host,
                at: now_ms(),
            })
        });
    }
}

/// What a refused navigation leaves: the bar's notice (kind, reason, host)
/// and the log line, which names the host (or the scheme: `mailto`, `tel`…)
/// and never the path or query.
fn refusal(u: &Url, e: &PageRefused) -> (Option<String>, String) {
    let host = u.host_str().map(str::to_string);
    let line = format!(
        "page: navigation refused ({}): {}",
        e.code(),
        host.as_deref().unwrap_or(u.scheme())
    );
    (host, line)
}

/// The navigation decision for tab `id`'s view, from the platform (main
/// thread): allowed or cancelled, with a notice in its bar when cancelled.
/// A name not yet resolved blocks here up to [`RESOLVE_TIMEOUT`]; past it
/// the navigation is refused as `unresolved`, with its notice.
fn allowed(app: &AppHandle, id: u64, u: &Url) -> bool {
    let Some(v) = views(app) else { return false };
    match v.check(u) {
        Ok(()) => true,
        Err(e) => {
            let (host, line) = refusal(u, &e);
            log::info!("{line}");
            v.note(id, "blocked", Some(e.code()), host);
            changed_later(app);
            false
        }
    }
}

// ---------------------------------------------------------------- open / close

async fn settings(app: &AppHandle) -> Settings {
    app.state::<AppState>().settings.lock().await.clone()
}

pub(crate) fn open_in_browser(url: &Url) -> ApiResult<()> {
    cs_server::stage::browser::open_url(url.as_str())
        .map_err(|e| ApiError::failed(format!("No browser could be opened: {e}")))
}

/// `open_page`: checks, then shows the page in the app (or the browser).
pub async fn open(app: &AppHandle, request: PageRequest) -> ApiResult<PageOpened> {
    open_with(app, request, true, None).await
}

/// A site the user gave on a trusted step of theirs (`clone_voice`'s
/// "what is its address?", typed or said): their own request, so no turn's
/// budget is needed; the same checks otherwise.
pub(crate) async fn open_for_user(app: &AppHandle, raw: &str) -> ApiResult<PageOpened> {
    open_with(app, PageRequest::Url(raw.to_string()), false, None).await
}

/// "Go to WhatsApp and open the discussion with Alice", or "open the
/// discussion with Alice" while a page is shown: read in code
/// (`open_discussion::read_request`), the workflow started on a task of its
/// own (the page may take minutes: a sign-in), its steps said by the
/// engine. `false`: not this request (the brain gets it).
pub(crate) async fn open_discussion_spoken(
    app: &AppHandle,
    text: &str,
    lang: cs_lang::Lang,
) -> bool {
    let Some(r) = cs_server::workflows::open_discussion::read_request(lang, text) else {
        return false;
    };
    if r.site.is_none() && shown_url(app).is_none() {
        return false;
    }
    let Some(h) = app.try_state::<crate::stage::StageHost>() else {
        return false;
    };
    if !app.state::<AppState>().settings.lock().await.stage_enabled {
        return false;
    }
    // A step asking whose discussion (the clone's, the voice message's):
    // the name answers it, nothing is left.
    if let Some(person) = r.person.as_deref()
        && h.workflows.waits_for_name().await
    {
        log::info!("page: the person named answers the step on screen");
        if let Some(out) = h.workflows.spoken(person).await
            && let Some(say) = out.say
        {
            crate::assistant::say_alone(app, &say).await;
        }
        return true;
    }
    let mut args = serde_json::Map::new();
    if let Some(s) = r.site {
        args.insert("site".into(), s.into());
    }
    match r.person {
        Some(p) => {
            args.insert("person".into(), p.into());
        }
        None => {
            args.insert("site_only".into(), true.into());
        }
    }
    let (wf, app, text) = (h.workflows.clone(), app.clone(), text.to_string());
    log::info!("page: open_discussion started from a spoken request");
    tauri::async_runtime::spawn(async move {
        crate::stage::window_command(&app, cs_agent::voice_commands::WindowCommand::Show).await;
        if let Err(e) = wf
            .start_for(
                "open_discussion",
                &args,
                cs_server::workflows::Origin::Click,
                &text,
            )
            .await
        {
            log::info!("page: open_discussion not started: {}", e.message);
            crate::assistant::say_alone(&app, &e.message).await;
        }
    });
    true
}

/// "Delete the last voice message" (`delete_message::read_request`): the
/// workflow started on a task of its own, its steps said by the engine;
/// it refuses itself, said, when no messaging discussion is open or the
/// site does not delete. `false`: not this request (the brain gets it).
pub(crate) async fn delete_message_spoken(
    app: &AppHandle,
    text: &str,
    lang: cs_lang::Lang,
) -> bool {
    use cs_server::workflows::delete_message;
    let Some(kind) = delete_message::read_request(lang, text) else {
        return false;
    };
    let Some(h) = app.try_state::<crate::stage::StageHost>() else {
        return false;
    };
    if !app.state::<AppState>().settings.lock().await.stage_enabled {
        return false;
    }
    let mut args = serde_json::Map::new();
    args.insert("kind".into(), kind.as_str().into());
    let (wf, app, text) = (h.workflows.clone(), app.clone(), text.to_string());
    log::info!("page: delete_sent_message started from a spoken request");
    tauri::async_runtime::spawn(async move {
        crate::stage::window_command(&app, cs_agent::voice_commands::WindowCommand::Show).await;
        if let Err(e) = wf
            .start_for(
                delete_message::NAME,
                &args,
                cs_server::workflows::Origin::Click,
                &text,
            )
            .await
        {
            log::info!("page: delete_sent_message not started");
            crate::assistant::say_alone(&app, &e.message).await;
        }
    });
    true
}

/// [`open_for_user`] for a page the user keeps: it stays when the workflow
/// that opened it ends (the site of "go to WhatsApp and open the
/// discussion with …", whose next request acts there).
pub(crate) async fn open_kept(app: &AppHandle, raw: &str) -> ApiResult<PageOpened> {
    open_with(
        app,
        PageRequest::Url(raw.to_string()),
        false,
        Some(Opener::User),
    )
    .await
}

pub(crate) async fn open_discord_portal(app: &AppHandle) -> Option<u64> {
    let opened = open_kept(app, cs_server::workflows::settings::discord::PORTAL_URL)
        .await
        .ok()?;
    if opened.shown_in != "app" {
        return None;
    }
    views(app)?.front()
}

pub(crate) async fn discord_portal_step(
    app: &AppHandle,
    portal: &cs_server::workflows::settings::discord::Portal,
) -> serde_json::Value {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    if let Some(v) = views(app)
        && v.web.load(Ordering::SeqCst)
        && let Some((loading, url)) = v.page_of(portal.tab, |s| (s.loading, s.url.clone()))
    {
        if loading
            || v.front() != Some(portal.tab)
            || lock(&v.frame).is_none()
            || url.origin().ascii_serialization() != "https://discord.com"
        {
            return serde_json::Value::Null;
        }
        return host_eval_in(app, Some(portal.tab), portal.script(), false)
            .await
            .unwrap_or_default();
    }
    let _ = (app, portal);
    serde_json::json!({"state":"closed"})
}

/// [`open_for_user`] for the clone task in progress (a voice from a
/// messaging site): the page is the task's, closed when it ends.
pub(crate) async fn open_for_task(app: &AppHandle, raw: &str) -> ApiResult<PageOpened> {
    open_with(app, PageRequest::Url(raw.to_string()), false, None).await
}

/// A page can be shown in place of the assistant view now: a page view
/// (embedded, the stage in the app) and web access on.
pub(crate) fn can_show(app: &AppHandle) -> bool {
    EMBEDDED && views(app).is_some_and(|v| v.web.load(Ordering::SeqCst))
}

async fn open_with(
    app: &AppHandle,
    request: PageRequest,
    budgeted: bool,
    opener: Option<Opener>,
) -> ApiResult<PageOpened> {
    let v = views(app).ok_or_else(|| ApiError::unavailable("No page view here."))?;
    if !v.web.load(Ordering::SeqCst) {
        return Err(ApiError::unavailable(
            "Web access is off in the assistant's settings.",
        ));
    }
    if budgeted {
        lock(&v.budget)
            .take()
            .map_err(|e| ApiError::busy(format!("Not opened: {e}.")))?;
    }
    let s = settings(app).await;
    let url = match &request {
        PageRequest::Url(raw) => policy::normalise_input(raw),
        PageRequest::Query(q) => policy::search_page(
            q,
            s.assistant_web_search_url.as_deref(),
            &crate::assistant::language_of(&s),
        ),
    };
    let checked = match url {
        Ok(u) => {
            let probe = u.clone();
            let app2 = app.clone();
            commands::blocking(move || app2.state::<PageViews>().check(&probe))
                .await
                .map_err(|e| ApiError::failed(e.to_string()))
                .and_then(|r| r.map(|()| u).map_err(|e| refused(&e)))
        }
        Err(e) => Err(refused(&e)),
    };
    let url = match checked {
        Ok(u) => u,
        Err(e) => {
            if budgeted {
                lock(&v.budget).refund();
            }
            return Err(e);
        }
    };
    let site = policy::address(&url).host;
    if !EMBEDDED || s.stage_surface == StageSurface::Browser {
        open_in_browser(&url)?;
        log::info!("page: opened {site} in the browser");
        return Ok(PageOpened::new(url.to_string(), site, "browser"));
    }
    // Choose the store before loading the page. A different store would
    // invalidate a QR code already displayed in a private view.
    let keep_default = sessions_supported()
        && !lock(&v.stay_later).contains(&site)
        && wants_default_session(&url, &s.web_sessions_never);
    if keep_default && !s.web_sessions.iter().any(|w| w.host == site) {
        let id = cs_server::token::random_hex(16).map_err(|e| ApiError::failed(e.to_string()))?;
        let state = app.state::<AppState>();
        commands::update_settings(&state, |settings| {
            add_default_session(settings, &site, id);
        })
        .await
        .map_err(|e| ApiError::failed(e.to_string()))?;
    }
    let (actor, task) = (actor(), task_now());
    let opener = match (opener, task) {
        // A task's page returns to the user when the task ends.
        (_, Some(_)) => Opener::User,
        (Some(o), None) => o,
        (None, None) => opener_now(app).await,
    };
    let fresh = Shown {
        url: url.clone(),
        title: String::new(),
        loading: true,
        loaded_at: None,
        notice: None,
        state: None,
        opener,
    };
    let full = || {
        ApiError::busy(format!(
            "Not opened: {} tabs are open and tasks hold them; the user closes one first.",
            cs_server::page_tabs::MAX_TABS
        ))
    };
    let placed = {
        let _g = v.view.lock().await;
        let mut tabs = lock(&v.tabs);
        let at = tabs.open_at(&site, actor);
        match at {
            OpenAt::Full => Err(full()),
            // Another task works in this site's tab: shown as it is, never
            // reloaded nor doubled (one session per site's store).
            OpenAt::Held { id } if actor == Actor::Front => {
                tabs.show(id);
                log::info!("page: {site} is in a task's tab: that tab shown, not reloaded");
                Ok((id, false))
            }
            OpenAt::Held { .. } => Err(ApiError::busy(
                "Not opened: another task works in this site's tab.",
            )),
            OpenAt::Into { id, claim } => {
                if claim && let Some(t) = task {
                    let _ = tabs.claim(id, t.owner());
                }
                if let Some(t) = tabs.get_mut(id) {
                    t.page.shown = fresh;
                }
                if actor == Actor::Front {
                    tabs.show(id);
                }
                Ok((id, true))
            }
            OpenAt::New => {
                let page = TabState {
                    shown: fresh,
                    store: None,
                    mic: None,
                };
                tabs.insert(page, task.map(TaskTab::owner), actor == Actor::Front)
                    .map(|id| (id, false))
                    .ok_or_else(full)
            }
        }
    };
    let (id, go) = match placed {
        Ok(p) => p,
        Err(e) => {
            if budgeted {
                lock(&v.budget).refund();
            }
            return Err(e);
        }
    };
    log::info!("page: showing {site} (tab {id})");
    if actor == Actor::Front {
        v.stage_chosen.store(false, Ordering::SeqCst);
    }
    if go && keep_default && v.tab_of(id, |t| t.store.as_deref() != Some(&site)) == Some(true) {
        recreate(app, id, &url).await;
    } else {
        if go {
            let _g = v.view.lock().await;
            native::navigate(app, id, &url);
        }
        relayout(app).await;
    }
    changed(app);
    if actor == Actor::Front {
        // The Conversation tab, in front: it reports where the page goes.
        crate::stage::show_in_app(app, cs_server::View::Voice);
    }
    let mut opened = PageOpened::new(url.to_string(), site, "app");
    if budgeted {
        // What the page shows once it settled, so the model knows a sign-in
        // wall or a dialog before it asks the user anything.
        match settle(app, OPEN_SETTLE).await {
            Ok(hint) => {
                opened.first_look = first_look(app).await.ok();
                opened.state = Some(hint);
            }
            Err(e) => log::info!("page: not settled after opening: {}", e.message),
        }
    }
    Ok(opened)
}

/// How long `open_page` waits for a page to settle once loaded, and a click
/// for the view it changes.
const OPEN_SETTLE: Duration = Duration::from_secs(4);
const CLICK_SETTLE: Duration = Duration::from_secs(2);
/// Unchanged this long: settled (single-page apps render after load).
const STABLE_FOR: Duration = Duration::from_millis(500);
/// Elements and text a first look keeps.
const FIRST_LOOK_ELEMENTS: usize = 15;
const FIRST_LOOK_TEXT: usize = 400;

/// The page's facts now, through `page_controls.js` (in a turn, or the
/// host's own check without one).
async fn evidence(app: &AppHandle, in_turn: bool) -> ApiResult<PageEvidence> {
    let args = serde_json::json!({"action": "assess"});
    let report: PageReport = if in_turn {
        observe(app, args).await?
    } else {
        // The host's own look works while the page is hidden behind a step.
        serde_json::from_value(
            host_eval_hidden_ok(app, format!("{}({args})", include_str!("page_controls.js")))
                .await?,
        )
        .map_err(|_| ApiError::failed("The page's reply was unreadable."))?
    };
    report
        .assess
        .ok_or_else(|| ApiError::failed("The page could not be assessed."))
}

/// Waits (at most `cap`, once the page is loaded and placed) until what the
/// page shows stops changing for [`STABLE_FOR`]; its state then, recorded
/// for the model's context (and watched while not ready).
async fn settle(app: &AppHandle, cap: Duration) -> ApiResult<PageStateHint> {
    let first = evidence(app, true).await?;
    let start = Instant::now();
    let key = |e: &PageEvidence| serde_json::to_string(e).unwrap_or_default();
    let (mut last, mut last_key, mut since) = (first.clone(), key(&first), Instant::now());
    while start.elapsed() < cap && since.elapsed() < STABLE_FOR {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let e = evidence(app, true).await?;
        let k = key(&e);
        if k != last_key {
            since = Instant::now();
            last_key = k;
        }
        last = e;
    }
    let hint = page_sense::assess(&last);
    record_state(app, &hint);
    Ok(hint)
}

/// The state for the model's context, the dismiss buttons it may click,
/// and the watcher while the page is not ready.
fn record_state(app: &AppHandle, hint: &PageStateHint) {
    let Some(v) = views(app) else { return };
    let now = hint.state.as_str();
    let was = v.page(|s| s.state.replace(now));
    if let Some(was) = was
        && was != Some(now)
    {
        log::info!("page: state {} -> {now}", was.unwrap_or("unknown"));
    }
    *lock(&v.dismiss_ids) = hint
        .dialog
        .iter()
        .flat_map(|d| d.buttons.iter().filter(|b| b.dismiss || b.refuses))
        .map(|b| b.id.clone())
        .collect();
    if hint.state != PageStateKind::Ready && !v.watching.swap(true, Ordering::SeqCst) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move { watch_state(app).await });
    }
}

/// While the page is not ready (the user signing in, a dialog), its state
/// is looked at every few seconds, without a turn and without saying
/// anything, then for [`AFTER_READY`] more (a dialog shown once signed in
/// is seen too). When a request waits for it ([`end_turn`]) and the wait
/// ends, the page is let settle, a notice it shows is dismissed in code,
/// and the request resumes by itself ([`resume_request`]).
async fn watch_state(app: AppHandle) {
    const EVERY: Duration = Duration::from_secs(3);
    const AT_MOST: Duration = Duration::from_secs(15 * 60);
    const AFTER_READY: Duration = Duration::from_secs(30);
    let start = Instant::now();
    let mut ready_since: Option<Instant> = None;
    loop {
        tokio::time::sleep(EVERY).await;
        let Some(v) = views(&app) else { return };
        let open = v.page(|s| (s.state, site_of(&s.url)));
        let Some((state, site)) = open else { break };
        if start.elapsed() > AT_MOST || ready_since.is_some_and(|t| t.elapsed() > AFTER_READY) {
            break;
        }
        // Hidden or loading: next time.
        let Ok(e) = evidence(&app, false).await else {
            continue;
        };
        let mut hint = page_sense::assess(&e);
        let now = hint.state.as_str();
        if state != Some(now) {
            log::info!("page: state {} -> {now}", state.unwrap_or("unknown"));
            v.page(|s| s.state = Some(now));
            let waiting = lock(&v.resume)
                .pending()
                .is_some_and(|p| p.site == site && now != "sign_in");
            if waiting {
                // Signed-in pages load in stages: let it settle, and close
                // a notice in code (the least committing button).
                hint = settle_host(&app).await.unwrap_or(hint);
                if let Some(h) = dismiss_notice(&app, &hint).await {
                    hint = h;
                }
                record_state(&app, &hint);
                let fired = lock(&v.resume).on_state(hint.state.as_str(), &site, Instant::now());
                if let Some(p) = fired {
                    resume_request(&app, p, &hint).await;
                }
            }
        }
        ready_since = match (hint.state == PageStateKind::Ready, ready_since) {
            (true, None) => Some(Instant::now()),
            (true, t) => t,
            (false, _) => None,
        };
    }
    if let Some(v) = views(&app) {
        v.watching.store(false, Ordering::SeqCst);
    }
}

/// [`settle`] for the host (no turn): unchanged for 1 s, 8 s at most.
async fn settle_host(app: &AppHandle) -> ApiResult<PageStateHint> {
    settle_host_evidence(app).await.map(|(hint, _)| hint)
}

async fn settle_host_evidence(app: &AppHandle) -> ApiResult<(PageStateHint, PageEvidence)> {
    let key = |e: &PageEvidence| serde_json::to_string(e).unwrap_or_default();
    let start = Instant::now();
    let mut last = evidence(app, false).await?;
    let (mut last_key, mut since) = (key(&last), Instant::now());
    while start.elapsed() < Duration::from_secs(8) && since.elapsed() < Duration::from_secs(1) {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let e = evidence(app, false).await?;
        let k = key(&e);
        if k != last_key {
            since = Instant::now();
            last_key = k;
        }
        last = e;
    }
    let hint = page_sense::assess(&last);
    Ok((hint, last))
}

/// A `notice` dialog (classified in code: informational, only dismiss-like
/// buttons, no field, not a consent banner) is closed by its dismiss
/// button; the state after. `choice` dialogs are never answered here.
async fn dismiss_notice(app: &AppHandle, hint: &PageStateHint) -> Option<PageStateHint> {
    let d = hint.dialog.as_ref()?;
    if d.kind != page_sense::DialogKind::Notice || d.consent {
        return None;
    }
    let b = d.buttons.iter().find(|b| b.dismiss)?;
    let r = host_controls(app, serde_json::json!({"action": "click", "target": b.id}))
        .await
        .ok()?;
    if r["status"] != "click_dispatched" {
        return None;
    }
    log::info!("continuation: a notice dismissed in code");
    tokio::time::sleep(Duration::from_millis(600)).await;
    settle_host(app).await.ok()
}

/// The wait is over: the request resumes in a turn the host starts, with
/// its state and a fresh inspection as data.
async fn resume_request(app: &AppHandle, p: cs_server::resume::Pending, hint: &PageStateHint) {
    let look = host_controls(app, serde_json::json!({"action": "inspect"}))
        .await
        .ok()
        .map(|mut r| {
            if let Some(a) = r["elements"].as_array_mut() {
                a.truncate(FIRST_LOOK_ELEMENTS);
            }
            if let Some(t) = r["text"].as_str() {
                let t: String = t.chars().take(FIRST_LOOK_TEXT).collect();
                r["text"] = t.into();
            }
            r
        });
    let data = serde_json::json!({"state": hint, "page": look});
    let line = cs_server::resume::continuation_line(&p.request, p.wait, &data.to_string());
    log::info!(
        "continuation: page {}, resuming request {}",
        hint.state.as_str(),
        p.turn_id
    );
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = crate::assistant::continuation_turn(&app, line).await {
            log::info!("continuation: not started ({e})");
        }
    });
}

/// A compact inspection: the first elements, a little text, the regions.
async fn first_look(app: &AppHandle) -> ApiResult<PageReport> {
    let mut r = observe(app, serde_json::json!({"action": "inspect"})).await?;
    r.elements.truncate(FIRST_LOOK_ELEMENTS);
    if r.text.chars().count() > FIRST_LOOK_TEXT {
        r.text = r.text.chars().take(FIRST_LOOK_TEXT - 1).collect::<String>() + "…";
    }
    r.next_offset = None;
    Ok(r)
}

/// Closes the tab shown (its view is destroyed: its sound stops, its
/// private store goes); the tab before it is shown, or, the last one, the
/// assistant view comes back. A task holding it stops.
pub async fn close(app: &AppHandle) -> String {
    let front = views(app).and_then(|v| v.front());
    match front {
        Some(id) => match close_tab(app, id, "closed").await {
            Some(s) => format!(
                "Closed {}; the assistant view is back.",
                policy::address(&s.url).host
            ),
            None => "No page was open.".into(),
        },
        None => "No page was shown in the app (a page opened in the browser stays there: the user closes it)."
            .into(),
    }
}

/// Closes tab `id`, saying why in the log; the task holding it stops (its
/// tab was its page). Its page, if it was open.
async fn close_tab(app: &AppHandle, id: u64, why: &str) -> Option<Shown> {
    let v = views(app)?;
    let was_front = v.front() == Some(id);
    let removed = lock(&v.tabs).remove(id)?;
    if let Some(o) = removed.owner {
        stop_task(app, o);
    }
    if was_front {
        v.page_chosen.store(false, Ordering::SeqCst);
        if let Some(p) = lock(&v.resume).cancel(cs_server::resume::Cancel::PageClosed) {
            log::info!(
                "continuation: turn {} no longer waits (page closed)",
                p.turn_id
            );
        }
    }
    if lock(&v.tabs).is_empty() {
        v.parked.store(false, Ordering::SeqCst);
        v.stage_chosen.store(false, Ordering::SeqCst);
    }
    {
        let _g = v.view.lock().await;
        native::destroy(app, id);
    }
    log::info!("page: tab {id} closed ({why})");
    relayout(app).await;
    changed(app);
    Some(removed.page.shown)
}

/// Closes every tab ("cancel everything", the web turned off), saying why
/// in the log.
pub(crate) async fn close_all(app: &AppHandle, why: &str) {
    let ids: Vec<u64> = views(app)
        .map(|v| lock(&v.tabs).tabs().iter().map(|t| t.id).collect())
        .unwrap_or_default();
    for id in ids {
        close_tab(app, id, why).await;
    }
}

/// The task holding a closed tab stops: its page is gone.
fn stop_task(app: &AppHandle, o: Owner) {
    let stopped = match o.task {
        TabTask::Watching | TabTask::AutoReplying => crate::watch_discussion::stop_key(app, o.key),
        TabTask::Outreach => crate::outreach::stop_key(app, o.key),
    };
    if stopped {
        log::info!("page: its tab closed, the task holding it stopped");
    }
}

/// Where a tab's view goes.
#[derive(Debug, Clone, Copy)]
enum Spot {
    /// On screen, at the frame the UI reported.
    Shown(FrameDto),
    /// Off screen at this size, still visible to the engine: its scripts,
    /// timers and rendering go on as when shown (a hidden WebView2 or
    /// WKWebView throttles them), and its layout stays for the host's
    /// clicks and reads.
    Away(FrameDto),
}

/// The size a tab gets before the UI ever reported a frame.
const DEFAULT_FRAME: FrameDto = FrameDto {
    x: 0.0,
    y: 0.0,
    width: 1280.0,
    height: 800.0,
};

/// Every tab's view where it belongs: the tab shown at the UI's frame (off
/// screen without one: the Conversation tab not shown, a dialog open), the
/// others off screen at the same size. A view not made yet is made there.
async fn relayout(app: &AppHandle) {
    let Some(v) = views(app) else { return };
    let frame = *lock(&v.frame);
    let size = (*lock(&v.last_frame)).unwrap_or(DEFAULT_FRAME);
    let (front, all): (Option<u64>, Vec<(u64, Url)>) = {
        let g = lock(&v.tabs);
        (
            g.front(),
            g.tabs()
                .iter()
                .map(|t| (t.id, t.page.shown.url.clone()))
                .collect(),
        )
    };
    let _g = v.view.lock().await;
    let mut moved_away = false;
    for (id, url) in all {
        let spot = match frame {
            Some(f) if Some(id) == front => Spot::Shown(f),
            _ => Spot::Away(size),
        };
        moved_away |= native::place(app, id, &url, spot).await;
    }
    if moved_away {
        // A view sent off screen may hold the keyboard focus: the app's
        // own view takes it back, so typing never goes to a page out of
        // sight.
        if let Some(w) = app.get_webview(MAIN_LABEL) {
            let _ = w.set_focus();
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
async fn observe(_: &AppHandle, _: serde_json::Value) -> ApiResult<PageReport> {
    Err(ApiError::unavailable(
        "Page control requires an embedded webview.",
    ))
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
async fn observe(app: &AppHandle, args: serde_json::Value) -> ApiResult<PageReport> {
    let v = views(app).ok_or_else(|| ApiError::unavailable("No embedded page."))?;
    // The open tool returns before React has placed the native view. Wait for
    // that view and its document, checking permission again before evaluation.
    let deadline = Instant::now() + Duration::from_secs(6);
    let view = loop {
        if !v.web.load(Ordering::SeqCst) || !lock(&v.budget).active() {
            return Err(ApiError::forbidden(
                "Page control needs an active request and web access.",
            ));
        }
        let ready = v
            .page(|s| !s.loading)
            .ok_or_else(|| ApiError::unavailable("No embedded page is open."))?;
        // A task's tab is off screen with its layout (`Spot::Away`): as
        // usable as the one shown.
        let placed = lock(&v.frame).is_some() || actor() != Actor::Front;
        if ready
            && placed
            && let Some(view) = v.target().and_then(|id| app.get_webview(&label(id)))
        {
            break view;
        }
        if Instant::now() >= deadline {
            return Err(ApiError::busy(
                "The page is loading or hidden. Inspect again when visible.",
            ));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let auto = args["action"] == "download";
    let _serial = if auto {
        Some(v.download_action.lock().await)
    } else {
        None
    };
    let completion = if auto {
        let page = v
            .page(|s| s.url.clone())
            .ok_or_else(|| ApiError::unavailable("The page closed."))?;
        if !lock(&v.budget).active() {
            return Err(ApiError::forbidden("The request ended."));
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        *lock(&v.download_request) = Some(RequestedDownload {
            page,
            since: Instant::now(),
            result: tx,
        });
        *lock(&v.download_args) = Some(args.clone());
        Some(rx)
    } else {
        None
    };
    // Drop also revokes an unused request on evaluation error or cancellation.
    struct Revoke<'a>(&'a Mutex<Option<RequestedDownload>>);
    impl Drop for Revoke<'_> {
        fn drop(&mut self) {
            lock(self.0).take();
        }
    }
    let _revoke = auto.then(|| Revoke(&v.download_request));
    let script = format!("{}({args})", include_str!("page_controls.js"));
    let (tx, rx) = tokio::sync::oneshot::channel();
    let sender = Mutex::new(Some(tx));
    view.eval_with_callback(script, move |result| {
        if let Some(tx) = lock(&sender).take() {
            let _ = tx.send(result);
        }
    })
    .map_err(|e| ApiError::failed(e.to_string()))?;
    let raw = tokio::time::timeout(Duration::from_secs(3), rx)
        .await
        .map_err(|_| ApiError::busy("The page did not respond."))?
        .map_err(|_| ApiError::failed("The page closed."))?;
    if raw.len() > 100_000 {
        return Err(ApiError::failed("Page reply too large."));
    }
    #[cfg(target_os = "macos")]
    if args.get("nativeHover").and_then(|v| v.as_bool()) == Some(true) {
        #[derive(Deserialize)]
        struct HoverReply {
            #[serde(rename = "hoverPoint")]
            point: Option<HoverPoint>,
            #[serde(flatten)]
            report: PageReport,
        }
        let mut reply: HoverReply = serde_json::from_str(&raw)
            .map_err(|_| ApiError::failed("Could not locate hover target."))?;
        if let Some(point) = reply.point {
            if !native_hover(&view, point).await? {
                return Err(ApiError::unavailable(
                    "The visible webview could not receive the pointer.",
                ));
            }
            reply.report.status = "hover_dispatched".into();
        }
        return Ok(reply.report);
    }
    let mut report: PageReport = serde_json::from_str(&raw)
        .map_err(|_| ApiError::failed("The page changed or could not be inspected."))?;
    if let Some(rx) = completion
        && report.status == "click_dispatched"
    {
        match tokio::time::timeout(Duration::from_secs(8), rx).await {
            Ok(Ok(Ok(Saved::Path(path)))) => {
                // The absolute path, host-side: the workflows read the file.
                // The model gets its name only ([`for_model`]).
                report.status = "download_saved".into();
                report.text = saved_note(&path);
                report.saved_paths.push(path);
            }
            Ok(Ok(Ok(Saved::Known { url, path, at_ms }))) => {
                // Not downloaded again: the stage asks the user (open it,
                // or download it again); the model is told not to ask.
                report.status = "download_known".into();
                report.text = format!(
                    "Already downloaded ({}); not downloaded again. The user is asked on screen whether to open it or download it again: do not ask, do not repeat it.",
                    crate::settings_doc::date_of(at_ms)
                );
                report.saved_paths.push(path);
                ask_known(app, url);
            }
            Ok(Ok(Err(error))) => return Err(ApiError::failed(error)),
            Err(_) if lock(&v.download_request).is_none() => {
                report.status = "download_in_progress".into()
            }
            _ => report.status = "download_unconfirmed".into(),
        }
    }
    Ok(report)
}

/// What the model is given of a page report: a saved download's name,
/// never its folder (it needs no local path; `clone_voice {download:
/// "last"}` and `{from_page}` find the file host-side).
fn for_model(mut r: PageReport) -> PageReport {
    if matches!(
        r.status.as_str(),
        "download_saved" | "download_known" | "downloads_saved" | "downloads_partial"
    ) {
        r.saved_paths = r.saved_paths.iter().map(|p| file_name(p)).collect();
    }
    r
}

/// The saved files handed to a workflow: absolute paths only. A bare name
/// (a path lost on the way) is refused here with a log line, never carried
/// to the workflow, which would find no file.
fn absolute_paths(saved: Vec<String>) -> Vec<std::path::PathBuf> {
    saved
        .into_iter()
        .filter_map(|p| {
            let path = std::path::PathBuf::from(&p);
            if path.is_absolute() {
                Some(path)
            } else {
                log::error!(
                    "page: a saved download has no folder ({} chars): dropped",
                    p.len()
                );
                None
            }
        })
        .collect()
}

/// A saved file's name, without its folder.
fn file_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// What a saved download tells the model: to clone from an audio file just
/// downloaded, the workflow takes it as `download: "last"` (never
/// `request_voice_clone` with a path).
fn saved_note(path: &str) -> String {
    let audio = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "ogg" | "opus" | "mp3" | "m4a" | "aac" | "wav" | "flac" | "webm" | "mp4" | "caf"
            )
        });
    if audio {
        "Saved. To clone a voice from it: workflow_start clone_voice with download \"last\" (the app checks its length and asks for consent); not request_voice_clone.".into()
    } else {
        "Saved.".into()
    }
}

// ---------------------------------------------------------------- kept sessions

// Except for shipped opt-ins, sites start private. A kept site gets a persistent WebKit
// store of its own, by an identifier kept in the settings (random, per
// data root, so first-run mode never reuses the real profile's stores),
// and a stable WebCrypto key under the app data directory. A top-level
// navigation to another site recreates the view in that site's store, or
// private: a kept store is never carried to another site.

fn wants_default_session(url: &Url, never: &[String]) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.host_str().is_some_and(|host| {
            cs_server::messaging_sites::keeps_session_by_default(host)
                && !never.iter().any(|h| h == host)
        })
}

// Recheck under the settings lock so concurrent opens share one store.
fn add_default_session(settings: &mut Settings, host: &str, id: String) {
    if !settings.web_sessions_never.iter().any(|h| h == host)
        && !settings.web_sessions.iter().any(|w| w.host == host)
    {
        settings.web_sessions.push(crate::settings::WebSession {
            host: host.to_string(),
            id,
        });
    }
}

/// Separate persistent stores need macOS 14 (`dataStoreForIdentifier:`);
/// without it wry would fall back to the default store, shared with the
/// app: never used then.
pub(crate) fn sessions_supported() -> bool {
    #[cfg(target_os = "macos")]
    {
        static MAJOR: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *MAJOR.get_or_init(|| {
            std::process::Command::new("/usr/bin/sw_vers")
                .arg("-productVersion")
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|v| v.trim().split('.').next().and_then(|m| m.parse().ok()))
                .unwrap_or(0)
        }) >= 14
    }
    // WebView2: a kept site gets a user data folder of its own (its own
    // browser profile and process), under the data root.
    #[cfg(windows)]
    {
        true
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        false
    }
}

/// The WebView2 user data folder of kept session `id` (Windows): cookies
/// and site storage of that site only, encrypted for this Windows user by
/// WebView2 itself.
#[cfg_attr(not(windows), allow(dead_code))]
fn session_profile(id: &str) -> Option<std::path::PathBuf> {
    // `id` is 32 hex characters (`WebSession::uuid` checks it): no path
    // separator can reach the folder name.
    sessions_dir().map(|d| d.join("profiles").join(id))
}

/// A store identifier as the settings keep it (32 lowercase hex).
#[cfg(windows)]
fn hex_id(b: &[u8; 16]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Where kept sessions' WebCrypto keys live (0700), under the data root.
fn sessions_dir() -> Option<std::path::PathBuf> {
    crate::first_run::root().map(|r| r.dir.join("web-sessions"))
}

/// The stable WebCrypto key of session `id`, made once (0600).
pub(crate) fn session_key(id: &str) -> Option<[u8; crate::page_webcrypto::KEY_BYTES]> {
    let dir = sessions_dir()?;
    session_key_in(&dir, id).ok()
}

pub(crate) fn session_key_in(
    dir: &std::path::Path,
    id: &str,
) -> std::io::Result<[u8; crate::page_webcrypto::KEY_BYTES]> {
    crate::page_session::session_key_in(dir, id)
}

/// The kept session for `host`, if the user chose one.
async fn session_for(app: &AppHandle, host: &str) -> Option<crate::settings::WebSession> {
    if !sessions_supported() {
        return None;
    }
    settings(app)
        .await
        .web_sessions
        .into_iter()
        .find(|w| w.host == host)
}

/// Tab `id`'s view is made again for `url` (its store follows the site).
async fn recreate(app: &AppHandle, id: u64, url: &Url) {
    let Some(v) = views(app) else { return };
    v.page_of(id, |s| s.url = url.clone());
    {
        let _g = v.view.lock().await;
        native::destroy(app, id);
    }
    // The destroyed view goes on the main thread: give it a moment.
    tokio::time::sleep(Duration::from_millis(150)).await;
    relayout(app).await;
}

/// A top-level page of `url` committed in tab `id`: if its site's store is
/// not the view's (a kept session to use, or a kept one to leave), the view
/// is made again there.
fn follow_site(app: &AppHandle, id: u64, url: &Url) {
    let Some(v) = views(app) else { return };
    if !sessions_supported() || !matches!(url.scheme(), "http" | "https") {
        return;
    }
    let host = policy::address(url).host;
    let Some(store) = v.tab_of(id, |t| t.store.clone()) else {
        return;
    };
    let app = app.clone();
    let url = url.clone();
    tauri::async_runtime::spawn(async move {
        let kept = session_for(&app, &host).await.is_some();
        let wrong = match &store {
            Some(h) => *h != host,
            None => kept,
        };
        if wrong {
            log::info!(
                "page: the view follows the site's session ({})",
                if kept { "kept" } else { "private" }
            );
            recreate(&app, id, &url).await;
        }
    });
}

/// The app's side of a kept session ([`crate::page_session`]).
struct AppSessions {
    app: AppHandle,
}

#[async_trait::async_trait]
impl crate::page_session::SessionHost for AppSessions {
    fn supported(&self) -> bool {
        sessions_supported()
    }
    fn shown_host(&self) -> Option<String> {
        views(&self.app).and_then(|v| v.page(|s| policy::address(&s.url).host))
    }
    fn using(&self) -> Vec<String> {
        views(&self.app)
            .map(|v| {
                lock(&v.tabs)
                    .tabs()
                    .iter()
                    .filter_map(|t| t.page.store.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
    async fn kept(&self) -> crate::page_session::Kept {
        let s = settings(&self.app).await;
        crate::page_session::Kept {
            sessions: s.web_sessions,
            never: s.web_sessions_never,
        }
    }
    async fn save(&self, k: crate::page_session::Kept) -> Result<(), String> {
        let st = self.app.state::<AppState>();
        crate::commands::update_settings(&st, |s| {
            s.web_sessions = k.sessions.clone();
            s.web_sessions_never = k.never.clone();
        })
        .await
        .map_err(|e| e.to_string())
    }
    fn keys_dir(&self) -> Option<std::path::PathBuf> {
        sessions_dir()
    }
    async fn recreate(&self, store: Option<&crate::settings::WebSession>) {
        let Some(v) = views(&self.app) else { return };
        let redo: Vec<(u64, Url)> = match store {
            // Kept: the tab shown, made again in its site's store.
            Some(_) => v
                .target()
                .and_then(|id| v.page_of(id, |s| (id, s.url.clone())))
                .into_iter()
                .collect(),
            // Forgotten: every tab whose store is no longer kept, made
            // private again (the store is deleted once no view uses it);
            // the others, a watched discussion among them, stay as they are.
            None => {
                let kept: Vec<String> = settings(&self.app)
                    .await
                    .web_sessions
                    .into_iter()
                    .map(|w| w.host)
                    .collect();
                let mut g = lock(&v.tabs);
                let ids: Vec<u64> = g
                    .tabs()
                    .iter()
                    .filter(|t| t.page.store.as_ref().is_some_and(|h| !kept.contains(h)))
                    .map(|t| t.id)
                    .collect();
                ids.into_iter()
                    .filter_map(|id| {
                        g.get_mut(id).map(|t| {
                            t.page.store = None;
                            (id, t.page.shown.url.clone())
                        })
                    })
                    .collect()
            }
        };
        for (id, u) in redo {
            recreate(&self.app, id, &u).await;
        }
    }
    async fn remove_store(&self, g: &crate::settings::WebSession) {
        // Only macOS has separate persistent stores to delete.
        #[cfg(target_os = "macos")]
        if let Some(uuid) = g.uuid()
            && let Err(e) = self.app.remove_data_store(uuid).await
        {
            log::warn!("page: a site's store could not be deleted: {e}");
        }
        // The site's WebView2 profile: the view using it was made private
        // again first; its browser process may hold the files a moment.
        #[cfg(windows)]
        if g.uuid().is_some()
            && let Some(dir) = session_profile(&g.id)
        {
            let mut left = true;
            for _ in 0..20 {
                if !dir.exists() || std::fs::remove_dir_all(&dir).is_ok() {
                    left = false;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            if left {
                log::warn!("page: a site's profile could not be deleted yet");
            }
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = g;
    }
    fn later(&self, host: &str) {
        if let Some(v) = views(&self.app) {
            lock(&v.stay_later).insert(host.to_string());
        }
    }
}

/// "Stay signed in" on the site shown (`keep`), or forget its session.
#[tauri::command]
pub async fn set_site_session(app: AppHandle, keep: bool) -> crate::error::Result<()> {
    let h = AppSessions { app: app.clone() };
    let Some(host) = crate::page_session::SessionHost::shown_host(&h) else {
        log::info!("page: keep a session: no page shown");
        return Ok(());
    };
    if keep {
        crate::page_session::keep(&h, &host)
            .await
            .map_err(crate::error::Error::InvalidArgument)?;
    } else {
        let n = crate::page_session::forget(&h, Some(&host))
            .await
            .map_err(crate::error::Error::Internal)?;
        log::info!("page: session forgotten for a site ({n})");
    }
    changed(&app);
    Ok(())
}

/// Whether to ask "stay signed in?" now: the page asks to sign in, this
/// system can keep a session, the site's is not kept, and the user has not
/// said never nor "not this time" in this session.
pub(crate) fn stay_wanted(
    state: Option<&str>,
    supported: bool,
    kept: bool,
    never: bool,
    later: bool,
) -> bool {
    state == Some("sign_in") && supported && !kept && !never && !later
}

/// The "stay signed in?" questions: the site to ask about now (shown over
/// the stage), if any, and the sites asked earlier in this app session and
/// still unanswered (`answered`: kept, never, or not this time), which wait
/// in the stage's waiting list.
pub(crate) fn stay_questions(
    now: Option<&str>,
    asked: &std::collections::HashSet<String>,
    answered: impl Fn(&str) -> bool,
) -> (Option<String>, Vec<String>) {
    let mut waiting: Vec<String> = asked
        .iter()
        .filter(|h| Some(h.as_str()) != now && !answered(h))
        .cloned()
        .collect();
    waiting.sort();
    (now.map(String::from), waiting)
}

/// [`stay_questions`] for the page shown now; the site asked about now is
/// remembered as asked.
pub(crate) async fn stay_question(app: &AppHandle) -> (Option<String>, Vec<String>) {
    let Some(v) = views(app) else {
        return (None, Vec::new());
    };
    let s = settings(app).await;
    let answered = |host: &str| {
        s.web_sessions.iter().any(|w| w.host == host)
            || s.web_sessions_never.iter().any(|h| h == host)
            || lock(&v.stay_later).contains(host)
    };
    let now = v
        .page(|p| (policy::address(&p.url).host, p.state))
        .and_then(|(host, state)| {
            stay_wanted(state, sessions_supported(), answered(&host), false, false).then_some(host)
        });
    if !sessions_supported() {
        return (None, Vec::new());
    }
    let mut asked = lock(&v.stay_asked);
    if let Some(h) = &now {
        asked.insert(h.clone());
    }
    stay_questions(now.as_deref(), &asked, answered)
}

/// The answer to "stay signed in?" for `host`: yes keeps its session (the
/// page reloads in its store), "not this time" until the app restarts,
/// never is remembered.
pub(crate) async fn answer_stay(
    app: &AppHandle,
    host: &str,
    answer: &str,
) -> crate::error::Result<()> {
    let h = AppSessions { app: app.clone() };
    crate::page_session::answer(&h, host, answer)
        .await
        .map_err(crate::error::Error::InvalidArgument)?;
    changed(app);
    Ok(())
}

/// Forgets kept sessions (`host`, or all): the store, its data and its
/// key are deleted; a view using one is made again, private. How many.
pub(crate) async fn forget_sessions(
    app: &AppHandle,
    host: Option<&str>,
) -> crate::error::Result<usize> {
    let h = AppSessions { app: app.clone() };
    let n = crate::page_session::forget(&h, host)
        .await
        .map_err(crate::error::Error::Internal)?;
    if n > 0 {
        changed(app);
    }
    Ok(n)
}

// ---------------------------------------------------------------- the host's own steps

// A voice message (`voice_message.rs`) acts on the page from the host's
// own confirmed steps, after the request that started it has ended: these
// do not need a turn, only the web on and the page shown. What they
// evaluate is fixed (`page_controls.js`, the mic hook); what comes back is
// the page's data.

/// The stage is in front of the page while something there waits for the
/// user, unless the user chose the page meanwhile, or the window shows the
/// two side by side (then the page is never hidden for a step: the user and
/// the host act on it while the step waits beside it).
pub(crate) fn stage_first(attention: bool, page_chosen: bool, side: bool) -> bool {
    attention && !page_chosen && !side
}

/// Whether the strip's assistant tab is the one shown (the stage takes the
/// page's place): the user chose it, a step waits ([`stage_first`]), or a
/// workflow that does not use the page runs (`parked`) and the user has not
/// gone back to the page.
pub(crate) fn assistant_shown(
    attention: bool,
    page_chosen: bool,
    side: bool,
    parked: bool,
    stage_chosen: bool,
) -> bool {
    stage_chosen || stage_first(attention, page_chosen, side) || (parked && !page_chosen)
}

/// What a page opened now is for: the clone task in progress, else a
/// running workflow, else the user.
async fn opener_now(app: &AppHandle) -> Opener {
    let Some(h) = app.try_state::<crate::stage::StageHost>() else {
        return Opener::User;
    };
    if let Some(t) = h.workflows.current_task() {
        return Opener::Task(t.id);
    }
    // Never waits on the engine: a workflow's own step may be opening it.
    if h.workflows.busy() {
        return Opener::Workflow;
    }
    Opener::User
}

/// The site's own words in a request ("depuis WhatsApp" for
/// web.whatsapp.com): a label of its host of four letters or more, other
/// than the usual prefixes.
pub(crate) fn names_site(host: &str, said: &str) -> bool {
    let said = cs_lang::fold(said);
    host.split('.')
        .filter(|l| l.len() >= 4 && !matches!(*l, "www" | "web" | "mobile" | "app"))
        .any(|l| said.contains(&cs_lang::fold(l)))
}

/// Closes every tab, saying why in the log ("cancel everything": the
/// page goes whoever opened it).
pub(crate) async fn close_because(app: &AppHandle, why: &str) {
    let open = views(app).is_some_and(|v| !lock(&v.tabs).is_empty());
    if open {
        log::info!("page: closed ({why})");
        close_all(app, why).await;
    }
}

/// The tabs opened for `opener`.
fn tabs_for(v: &PageViews, opener: Opener) -> Vec<u64> {
    lock(&v.tabs)
        .tabs()
        .iter()
        .filter(|t| t.page.shown.opener == opener)
        .map(|t| t.id)
        .collect()
}

fn close_later(app: &AppHandle, ids: Vec<u64>, why: &'static str) {
    if ids.is_empty() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        for id in ids {
            close_tab(&app, id, why).await;
        }
    });
}

/// A workflow shows a step (`Some((task, uses_page))`) or none runs: the
/// page beside a step that acts on it; hidden behind one that does not
/// (the user's page, kept); a tab closed when it was this task's and the
/// task no longer needs it, or a workflow's that ended.
pub(crate) fn page_use(app: &AppHandle, running: cs_server::workflows::PageUse) {
    let Some(v) = views(app) else { return };
    if lock(&v.tabs).is_empty() {
        v.parked.store(false, Ordering::SeqCst);
        return;
    }
    // The guard of `lock(&v.tabs)` must be gone before `page_of` locks the
    // same mutex: a temporary lives to the end of its statement.
    let front_id = lock(&v.tabs).front();
    let front = front_id.and_then(|id| v.page_of(id, |s| (id, s.opener)));
    match running {
        Some((_, true)) => {
            if v.parked.swap(false, Ordering::SeqCst) {
                changed(app);
            }
        }
        Some((task, false)) => {
            let done: Vec<u64> = match task {
                Some(t) => tabs_for(&v, Opener::Task(t)),
                None => Vec::new(),
            };
            let front_stays = front.is_some_and(|(id, _)| !done.contains(&id));
            close_later(app, done, "its task no longer needs it");
            if front_stays && !v.parked.swap(true, Ordering::SeqCst) {
                v.page_chosen.store(false, Ordering::SeqCst);
                log::info!("page: hidden behind a workflow that does not use it");
                changed(app);
            }
        }
        None => {
            close_later(app, tabs_for(&v, Opener::Workflow), "its workflow ended");
            if v.parked.swap(false, Ordering::SeqCst) {
                log::info!("page: back (the workflow ended)");
                changed(app);
            }
        }
    }
}

/// Clone task `old` ended or was replaced: its tab closes, unless the new
/// request names the same site (the tab goes on for the new task).
pub(crate) fn clone_task_changed(app: &AppHandle, old: u64, new: Option<(u64, &str)>) {
    let Some(v) = views(app) else { return };
    let ids = tabs_for(&v, Opener::Task(old));
    let mut done = Vec::new();
    for id in ids {
        let kept = v
            .page_of(id, |s| match new {
                Some((n, said)) if names_site(&policy::address(&s.url).host, said) => {
                    s.opener = Opener::Task(n);
                    true
                }
                _ => false,
            })
            .unwrap_or(false);
        if kept {
            log::info!("page: kept for the new clone request (same site)");
        } else {
            done.push(id);
        }
    }
    let why = if new.is_some() {
        "its task ended: replaced"
    } else {
        "its task ended: cancelled or done"
    };
    close_later(app, done, why);
}

/// The window lays the page and the assistant side by side (`true`), or,
/// too narrow, the page alone with the step in front when one waits.
#[tauri::command]
pub async fn set_page_side(app: AppHandle, side: bool) -> crate::error::Result<()> {
    if let Some(v) = views(&app)
        && v.side.swap(side, Ordering::SeqCst) != side
    {
        log::info!(
            "page: {}",
            if side {
                "side by side"
            } else {
                "the step in front"
            }
        );
        changed(&app);
    }
    Ok(())
}

/// Something on the stage waits for the user (`on`) or no longer does. A
/// new wait brings the stage in front again, whatever was chosen before.
pub(crate) fn set_attention(app: &AppHandle, on: bool) {
    let Some(v) = views(app) else { return };
    if v.attention.swap(on, Ordering::SeqCst) != on {
        if on {
            v.page_chosen.store(false, Ordering::SeqCst);
        }
        changed(app);
    }
}

/// The user's choice in the strip: the shown page's tab (`page` true) or
/// the assistant's tab (false), also the notice's "back to the step".
/// Neither reloads the page: it is only hidden or shown.
#[tauri::command]
pub async fn set_page_in_front(app: AppHandle, page: bool) -> crate::error::Result<()> {
    if let Some(v) = views(&app) {
        let was_page = v.page_chosen.swap(page, Ordering::SeqCst);
        let was_stage = v.stage_chosen.swap(!page, Ordering::SeqCst);
        if was_page != page || was_stage == page {
            changed(&app);
        }
    }
    Ok(())
}

/// The page a voice message goes into: the web on and a page shown in the
/// app. Not rationed: the user's own steps reach it (see
/// [`take_model_voice_message`] for the model's starts).
pub(crate) fn voice_message_page(app: &AppHandle) -> ApiResult<Url> {
    let v = views(app).ok_or_else(|| ApiError::unavailable("No page view here."))?;
    if !v.web.load(Ordering::SeqCst) {
        return Err(ApiError::unavailable(
            "Web access is off in the assistant's settings.",
        ));
    }
    v.page(|s| s.url.clone())
        .ok_or_else(|| ApiError::unavailable("No page is shown in the app."))
}

/// A model starts a voice message: one per request of the user, none
/// outside one (`OpenBudget::take_voice_message`).
pub(crate) fn take_model_voice_message(app: &AppHandle) -> ApiResult<()> {
    let v = views(app).ok_or_else(|| ApiError::unavailable("No page view here."))?;
    lock(&v.budget)
        .take_voice_message()
        .map_err(|e| ApiError::forbidden(e.to_string()))
}

/// The page's address now (`None`: no page, or the web went off): the
/// task's own tab inside a task ([`in_tab`]), else the tab shown.
pub(crate) fn shown_url(app: &AppHandle) -> Option<Url> {
    let v = views(app)?;
    if !v.web.load(Ordering::SeqCst) {
        return None;
    }
    v.page(|s| s.url.clone())
}

// ---------------------------------------------------------------- tasks' tabs

/// A task without a tab yet: its page opens in a tab of its own
/// ([`open_kept`] inside [`in_tab`]).
pub(crate) fn task_key(app: &AppHandle, task: TabTask) -> TaskTab {
    let key = views(app).map_or(0, |v| v.next_task.fetch_add(1, Ordering::SeqCst));
    TaskTab { key, task }
}

/// A task takes the tab of `site` (any site: the tab shown), which then
/// shows its badge; `Err` when there is no such tab or another task holds
/// it.
pub(crate) fn claim_tab(app: &AppHandle, task: TabTask, site: &str) -> ApiResult<TaskTab> {
    let v = views(app).ok_or_else(|| ApiError::unavailable("No page view here."))?;
    let t = task_key(app, task);
    {
        let mut g = lock(&v.tabs);
        let id = if site.is_empty() {
            g.front()
        } else {
            g.by_site(site)
        }
        .ok_or_else(|| ApiError::unavailable("No page of that site is open."))?;
        g.claim(id, t.owner())
            .map_err(|_| ApiError::busy("Another task works in that page's tab."))?;
        log::info!("page: tab {id} held by a task ({:?})", t.task);
    }
    changed(app);
    Ok(t)
}

/// The task ended: its tab returns to the user (the badge goes; the page
/// stays, as its opener's rule says).
pub(crate) fn release_tab(app: &AppHandle, t: TaskTab) {
    let Some(v) = views(app) else { return };
    let released = lock(&v.tabs).release(t.key);
    if let Some(id) = released {
        log::info!("page: tab {id} back to the user (its task ended)");
        changed(app);
    }
}

/// Runs `f` for the task `t`: every page action in it (reads, clicks,
/// typing, the microphone, opening its site) goes to the task's own tab,
/// shown or not; with no tab of its own it acts on none, never on the tab
/// shown in its place.
pub(crate) async fn in_tab<F: std::future::Future>(t: TaskTab, f: F) -> F::Output {
    TASK_TAB.scope(t, f).await
}

/// The site of `u`, as the bar shows it.
pub(crate) fn site_of(u: &Url) -> String {
    policy::address(u).host
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) async fn host_eval(_: &AppHandle, _: String) -> ApiResult<serde_json::Value> {
    Err(ApiError::unavailable("No embedded page on this platform."))
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
async fn host_eval_hidden_ok(_: &AppHandle, _: String) -> ApiResult<serde_json::Value> {
    Err(ApiError::unavailable("No embedded page on this platform."))
}

/// Evaluates a fixed script of the host's in the page, once the page is
/// shown, loaded and visible (waiting up to 3 s for the UI to place it);
/// its result as JSON.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) async fn host_eval(app: &AppHandle, script: String) -> ApiResult<serde_json::Value> {
    host_eval_in(app, None, script, false).await
}

/// [`host_eval`], also while the view is hidden by the app (a step in
/// front of it): a hidden view keeps its layout, so the page's script
/// finds, hit-tests and clicks as when shown (`page_discussion_probe`,
/// case c). Only a view never placed (no layout yet) is waited for.
#[cfg(any(target_os = "macos", target_os = "windows"))]
async fn host_eval_hidden_ok(app: &AppHandle, script: String) -> ApiResult<serde_json::Value> {
    host_eval_in(app, None, script, true).await
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
/// `tab`: that tab's view; `None`: the tab [`actor`] acts on.
async fn host_eval_in(
    app: &AppHandle,
    tab: Option<u64>,
    script: String,
    hidden_ok: bool,
) -> ApiResult<serde_json::Value> {
    let v = views(app).ok_or_else(|| ApiError::unavailable("No embedded page."))?;
    let deadline = Instant::now() + Duration::from_secs(3);
    let view = loop {
        if !v.web.load(Ordering::SeqCst) {
            return Err(ApiError::forbidden("Web access was turned off."));
        }
        let id = tab.or_else(|| v.target());
        let ready = id
            .and_then(|id| v.page_of(id, |s| !s.loading))
            .ok_or_else(|| ApiError::unavailable("The page was closed."))?;
        // A tab not shown is off screen with its layout (see `Spot::Away`):
        // as usable as the one shown.
        let placed = hidden_ok || lock(&v.frame).is_some() || id != v.front();
        if ready
            && placed
            && let Some(view) = id.and_then(|id| app.get_webview(&label(id)))
        {
            break view;
        }
        if Instant::now() >= deadline {
            return Err(ApiError::busy("The page is loading or hidden."));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let sender = Mutex::new(Some(tx));
    view.eval_with_callback(script, move |result| {
        if let Some(tx) = lock(&sender).take() {
            let _ = tx.send(result);
        }
    })
    .map_err(|e| ApiError::failed(e.to_string()))?;
    let raw = tokio::time::timeout(Duration::from_secs(5), rx)
        .await
        .map_err(|_| ApiError::busy("The page did not respond."))?
        .map_err(|_| ApiError::failed("The page closed."))?;
    if raw.len() > 100_000 {
        return Err(ApiError::failed("Page reply too large."));
    }
    serde_json::from_str(&raw).map_err(|_| ApiError::failed("The page's reply was unreadable."))
}

/// [`host_controls`], also while the stage is in front of the page (a
/// step waits): a hidden view keeps its layout, so finding and pinning
/// the composer's controls works as when shown.
pub(crate) async fn host_controls_hidden_ok(
    app: &AppHandle,
    args: serde_json::Value,
) -> ApiResult<serde_json::Value> {
    host_eval_hidden_ok(app, format!("{}({args})", include_str!("page_controls.js"))).await
}

/// `page_controls.js` with the host's arguments (`pin`, `pin_state`,
/// `mark`, `find_new`, `click` by pin or id).
pub(crate) async fn host_controls(
    app: &AppHandle,
    args: serde_json::Value,
) -> ApiResult<serde_json::Value> {
    host_eval(app, format!("{}({args})", include_str!("page_controls.js"))).await
}

/// One message to this view's virtual microphone (`page_mic.js`); `null`
/// when the page has no hook (a frame that is not ours, an old view).
pub(crate) async fn mic_call(
    app: &AppHandle,
    msg: serde_json::Value,
) -> ApiResult<serde_json::Value> {
    let (name, key) = views(app)
        .and_then(|v| v.tab(|t| t.mic.clone()).flatten())
        .ok_or_else(|| ApiError::unavailable("The page has no microphone hook."))?;
    let name = serde_json::Value::String(name);
    let key = serde_json::Value::String(key);
    host_eval(
        app,
        format!("(typeof window[{name}] === 'function' ? window[{name}]({key}, {msg}) : null)"),
    )
    .await
}

#[cfg(target_os = "macos")]
#[derive(Deserialize)]
struct HoverPoint {
    x: f64,
    y: f64,
}

#[cfg(target_os = "macos")]
async fn native_hover(view: &tauri::Webview, point: HoverPoint) -> ApiResult<bool> {
    use objc2::{msg_send, sel};
    use objc2_app_kit::{
        NSEvent, NSEventModifierFlags, NSEventType, NSTrackingAreaOptions, NSView,
    };
    use objc2_foundation::NSPoint;
    if !(0.0..1.0).contains(&point.x) || !(0.0..1.0).contains(&point.y) {
        return Err(ApiError::invalid("Hover target is outside the page."));
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    view.with_webview(move |handle| {
        // Tauri supplies a live WKWebView (an NSView subclass) on the main thread.
        let native: &NSView = unsafe { &*handle.inner().cast() };
        let delivered = (|| {
            let window = native.window()?;
            if native.isHiddenOrHasHiddenAncestor() || !window.isVisible() {
                return None;
            }
            let bounds = native.bounds();
            let y = if native.isFlipped() { point.y } else { 1.0 - point.y };
            let local = NSPoint::new(bounds.origin.x + point.x * bounds.size.width,
                bounds.origin.y + y * bounds.size.height);
            let location = native.convertPoint_toView(local, None);
            let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                NSEventType::MouseMoved, location, NSEventModifierFlags::empty(), 0.0,
                window.windowNumber(), None, 0, 0, 0.0)?;
            // WebKit registers a tracking-area owner to receive mouseMoved:.
            for area in native.trackingAreas().iter() {
                if area.options().contains(NSTrackingAreaOptions::MouseMoved)
                    && let Some(owner) = area.owner()
                {
                    unsafe {
                        let responds: bool = msg_send![&*owner, respondsToSelector: sel!(mouseMoved:)];
                        if responds {
                            let _: () = msg_send![&*owner, mouseMoved: &*event];
                            return Some(());
                        }
                    }
                }
            }
            None
        })().is_some();
        let _ = tx.send(delivered);
    }).map_err(|e| ApiError::failed(e.to_string()))?;
    tokio::time::timeout(Duration::from_secs(3), rx)
        .await
        .map_err(|_| ApiError::busy("The page did not respond."))?
        .map_err(|_| ApiError::failed("The page closed."))
}

/// The host's own page actions (`cs_server::page_steps`) through the
/// page's fixed script, once the page is shown and placed.
struct HostDriver(AppHandle);

/// Shares [`HostDriver`] with other host modules (such as discussion watching).
pub(crate) fn host_driver(
    app: &AppHandle,
) -> std::sync::Arc<dyn cs_server::page_steps::PageDriver> {
    std::sync::Arc::new(HostDriver(app.clone()))
}

/// Shares the host [`cs_server::page_notes::NoteSaver`] (`AppPages::download_audio`).
pub(crate) fn note_saver(app: &AppHandle) -> std::sync::Arc<dyn cs_server::page_notes::NoteSaver> {
    std::sync::Arc::new(AppPages { app: app.clone() })
}

#[async_trait::async_trait]
impl cs_server::page_steps::PageDriver for HostDriver {
    async fn run(&self, args: serde_json::Value) -> ApiResult<PageReport> {
        let v = host_eval_hidden_ok(
            &self.0,
            format!("{}({args})", include_str!("page_controls.js")),
        )
        .await?;
        serde_json::from_value(v).map_err(|_| ApiError::failed("The page's reply was unreadable."))
    }
    async fn pause(&self, d: Duration) {
        tokio::time::sleep(d).await;
    }
    /// The page's typing path, as `control_page type` takes it: the input
    /// method's `insertText:` first on macOS, then the script's editing
    /// command; only whether the field grew is read.
    async fn type_into(&self, target: &str, text: &str) -> ApiResult<bool> {
        let f = self
            .run(serde_json::json!({"action": "focus_field", "target": target}))
            .await?;
        if f.status != "focused" {
            log::info!("page: the search field could not be focused ({})", f.status);
            return Ok(false);
        }
        #[cfg(target_os = "macos")]
        let native = native_insert_text(&self.0, text).await;
        #[cfg(not(target_os = "macos"))]
        let native = false;
        let mut check = self
            .run(serde_json::json!({"action": "typed_check"}))
            .await?;
        if !native || check.status != "typed" {
            self.run(serde_json::json!({"action": "type_fallback", "text": text}))
                .await?;
            check = self
                .run(serde_json::json!({"action": "typed_check"}))
                .await?;
        }
        Ok(check.status == "typed")
    }
}

/// The developer driver's look at the page shown (debug builds only;
/// `dev_driver`): its host and last state, and counts read by the page's
/// own script: rows rendered of its lists (and what the lists say they
/// hold), the open discussion or not, audio items. Never its text.
#[cfg(debug_assertions)]
pub async fn dev_counts(app: &AppHandle) -> serde_json::Value {
    use cs_server::page_steps::PageDriver as _;
    let Some(p) = context(app) else {
        return serde_json::json!({"page": null});
    };
    let host = Url::parse(&p.url).ok().map(|u| site_of(&u));
    let d = HostDriver(app.clone());
    let found = d
        .run(serde_json::json!({"action": "find", "within": null}))
        .await;
    let audio = d
        .run(serde_json::json!({"action": "inspect", "kind": "audio", "min_secs": 0}))
        .await;
    let (rows, rendered, total, open) = match &found {
        Ok(r) => (
            r.items.iter().filter(|i| i.row && !i.offscreen).count(),
            r.regions.iter().map(|g| g.count).max().unwrap_or(0),
            r.regions.iter().filter_map(|g| g.total).max(),
            r.open_title.is_some(),
        ),
        Err(_) => (0, 0, None, false),
    };
    serde_json::json!({
        "page": {
            "host": host,
            "state": p.state,
            "rows_in_view": rows,
            "list_rendered": rendered,
            "list_total": total,
            "discussion_open": open,
            "audio_items": audio.as_ref().map(|r| r.elements.len()).ok(),
            "read": found.is_ok(),
        }
    })
}

/// The notes a search of the page found, saved while they are rendered
/// (`download_audio`).
#[async_trait::async_trait]
impl cs_server::page_notes::NoteSaver for AppPages {
    async fn save(&self, ids: Vec<String>) -> ApiResult<Vec<String>> {
        Ok(self.download_audio(ids).await?.saved_paths)
    }
}

/// One word for the log (never the site's words).
fn discussion_log(d: &cs_server::workflows::Discussion) -> String {
    use cs_server::workflows::Discussion as D;
    match d {
        D::Opened => "opened".into(),
        D::Several(l) => format!("{} matches", l.len()),
        D::NotFound => "not found".into(),
        D::Near(_) => "one near, asked".into(),
        D::Blocked(_) => "a dialog over the page".into(),
        D::Failed(why) => format!("not opened ({why})"),
    }
}

/// The in-app assistant's page tools.
pub struct AppPages {
    pub app: AppHandle,
}

impl AppPages {
    /// A notice the page shows now (classified in code) is dismissed before
    /// the action, within the request's dismissals: the model does not
    /// spend a round trip on it (it appeared after a continuation began,
    /// 2026-11-26).
    async fn dismiss_first(&self) {
        let Some(v) = views(&self.app) else { return };
        let blocked = v
            .page(|s| s.state == Some("blocked_by_dialog"))
            .unwrap_or(false);
        if !blocked {
            return;
        }
        let Ok(e) = evidence(&self.app, true).await else {
            return;
        };
        let hint = page_sense::assess(&e);
        let notice = hint
            .dialog
            .as_ref()
            .is_some_and(|d| d.kind == page_sense::DialogKind::Notice && !d.consent);
        if !notice || lock(&v.budget).take_dismissal().is_err() {
            record_state(&self.app, &hint);
            return;
        }
        if let Some(h) = dismiss_notice(&self.app, &hint).await {
            record_state(&self.app, &h);
        }
    }

    /// `clone_voice`'s notes from the page: the audio items of what is
    /// shown, chosen by `pick_candidates`, downloaded. Outside a request
    /// (the user said "un autre vocal" to a step) a host request covers it.
    /// A web page is shown in place of the assistant view.
    pub(crate) fn shown(&self) -> bool {
        views(&self.app).is_some_and(|v| v.page(|_| ()).is_some())
    }

    /// The title of the discussion open on the page shown (its header):
    /// the site's data, the recipient of a send made there; `None` without
    /// a page or a discussion open. Read by the host's own script, never
    /// sent to a model.
    pub(crate) async fn open_chat(&self) -> Option<String> {
        if !self.shown() {
            return None;
        }
        let d = HostDriver(self.app.clone());
        match cs_server::page_steps::open_title(&d).await {
            Ok(t) => t,
            Err(e) => {
                log::info!("page: the discussion open could not be read: {}", e.message);
                None
            }
        }
    }

    /// The text waiting in the composer of the discussion open on the page
    /// shown (the site's data, never sent to a model); `clear`: emptied
    /// first, the text it held returned.
    pub(crate) async fn composer(&self, clear: bool) -> Option<String> {
        if !self.shown() {
            return None;
        }
        let v = host_controls_hidden_ok(
            &self.app,
            serde_json::json!({"action": "composer", "clear": clear}),
        )
        .await
        .ok()?;
        if clear {
            log::info!(
                "page: the composer emptied: {}",
                v["cleared"].as_bool().unwrap_or(false)
            );
        }
        v["text"]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    }

    /// The titles of the rows the page lists (its discussions), the first
    /// `max` in view: shown on the stage for the user to pick (the site's
    /// data, never sent to a model). A notice over the page is closed
    /// first (the same pre-step as every host action on the page).
    pub(crate) async fn rows(&self, max: usize) -> Vec<String> {
        let d = HostDriver(self.app.clone());
        // Behind the step: the page stays hidden (its layout is kept).
        if let Ok(Err(_)) = cs_server::page_steps::prepare(&d).await {
            log::info!("page: a dialog over the page: discussions listed behind it");
        }
        let host = shown_url(&self.app).and_then(|u| u.host_str().map(str::to_string));
        let out = cs_server::page_steps::rows_for_host(&d, host.as_deref(), max)
            .await
            .unwrap_or_default();
        log::info!("page: {} discussions offered", out.len());
        out
    }

    /// Opens the discussion the user named (typed or said), matched by the
    /// page's ranking, after the pre-step (a notice closed, a dialog that
    /// asks stops it).
    pub(crate) async fn open_discussion(
        &self,
        name: &str,
    ) -> ApiResult<cs_server::workflows::Discussion> {
        let (d, name) = (HostDriver(self.app.clone()), name.to_string());
        views(&self.app).ok_or_else(|| ApiError::unavailable("No page view here."))?;
        let r = cs_server::page_steps::open_named(&d, &name).await?;
        log::info!("page: the discussion asked for: {}", discussion_log(&r));
        // A name the user said or typed with one listed discussion near it,
        // and no other: opened at once, with no confirmation since nothing
        // is ambiguous (`docs/decisions/messaging.md`). Several near ones
        // are still offered. A contacts file's names never come this way
        // (`outreach` calls `open_named` itself and never opens a near one).
        if let cs_server::workflows::Discussion::Near(title) = &r {
            let opened = cs_server::page_steps::open_row(&d, title).await?;
            log::info!(
                "page: the one discussion near the name: {}",
                discussion_log(&opened)
            );
            return Ok(opened);
        }
        Ok(r)
    }

    /// Opens the row the user pressed (one of [`Self::rows`]), by that row.
    pub(crate) async fn open_row(
        &self,
        title: &str,
    ) -> ApiResult<cs_server::workflows::Discussion> {
        let (d, title) = (HostDriver(self.app.clone()), title.to_string());
        views(&self.app).ok_or_else(|| ApiError::unavailable("No page view here."))?;
        let r = cs_server::page_steps::open_row(&d, &title).await?;
        log::info!("page: the discussion pressed: {}", discussion_log(&r));
        Ok(r)
    }

    /// Whether the page can be acted on: never ready while it loads or
    /// still changes (settled for 1 s, 8 s at most); a notice over it is
    /// closed, a dialog that asks stops with its words.
    pub(crate) async fn readiness(&self) -> cs_server::workflows::PageReadiness {
        use cs_server::workflows::PageReadiness as R;
        let Some(v) = views(&self.app) else {
            return R::Ready;
        };
        let (loading, loaded_at, host) = match v.page(|s| (s.loading, s.loaded_at, site_of(&s.url)))
        {
            None => return R::Ready,
            Some(info) => info,
        };
        if loading {
            return R::Loading;
        }
        let Ok((hint, ev)) = settle_host_evidence(&self.app).await else {
            return R::Loading;
        };
        // A messaging SPA (e.g. WhatsApp Web) can sit briefly after document
        // load with zero content items before rendering either its chat list
        // or its QR sign-in screen: keep reporting Loading during that boot
        // window so workflows wait for the sign-in screen instead of asking
        // for a discussion prematurely.
        let messaging_boot = hint.state == PageStateKind::Ready
            && ev.content_items == 0
            && cs_server::messaging_sites::by_host(&host).is_some()
            && loaded_at.is_some_and(|t| t.elapsed() < Duration::from_secs(15));
        if messaging_boot {
            log::info!(
                "page: messaging site still booting (nodes={}, text={}, headings={}, buttons={}, qr={}, items=0, busy={})",
                ev.nodes,
                ev.text.chars().count(),
                ev.headings.len(),
                ev.buttons.len(),
                ev.qr,
                ev.busy,
            );
            return R::Loading;
        }
        log::info!(
            "page: readiness {:?} (nodes={}, text={}, headings={}, buttons={}, qr={}, items={}, busy={})",
            hint.state,
            ev.nodes,
            ev.text.chars().count(),
            ev.headings.len(),
            ev.buttons.len(),
            ev.qr,
            ev.content_items,
            ev.busy,
        );
        record_state(&self.app, &hint);
        match hint.state {
            PageStateKind::Loading => R::Loading,
            PageStateKind::SignIn => R::SignIn,
            PageStateKind::Ready => R::Ready,
            PageStateKind::BlockedByDialog => {
                let d = HostDriver(self.app.clone());
                match cs_server::page_steps::prepare(&d).await {
                    // Closed: looked at again on the next round.
                    Ok(Ok(())) => R::Loading,
                    Ok(Err(b)) => R::Blocked(b),
                    Err(_) => R::Loading,
                }
            }
        }
    }

    /// The page in front of the stage, for the user to act on it.
    pub(crate) fn show_page(&self) {
        if let Some(v) = views(&self.app) {
            let was_stage = v.stage_chosen.swap(false, Ordering::SeqCst);
            if !v.page_chosen.swap(true, Ordering::SeqCst) || was_stage {
                changed(&self.app);
            }
        }
    }

    pub(crate) async fn collect_audio(
        &self,
        search: cs_server::workflows::NotesSearch,
    ) -> ApiResult<cs_server::workflows::NotesFound> {
        let v = views(&self.app).ok_or_else(|| ApiError::unavailable("No page view here."))?;
        let own = !lock(&v.budget).active();
        if own {
            lock(&v.budget).begin_turn("host-collect");
        }
        // A step waits on the stage, in front of the page: the page comes
        // back while its notes are fetched (a hidden view cannot be read).
        let front = !v.page_chosen.swap(true, Ordering::SeqCst);
        if front {
            changed(&self.app);
        }
        let d = HostDriver(self.app.clone());
        let r = cs_server::page_notes::collect(
            &d,
            self,
            search.max,
            search.further_up,
            search.opened,
            &search.stop,
            &*search.progress,
        )
        .await;
        if front {
            v.page_chosen.store(false, Ordering::SeqCst);
            changed(&self.app);
        }
        if own {
            lock(&v.budget).end_turn();
        }
        let c = r?;
        Ok(cs_server::workflows::NotesFound {
            paths: absolute_paths(c.paths),
            outcome: c.outcome,
        })
    }

    /// `download_audio`: for each media item, hover it, open its options
    /// and press the download item (or its own download control), in one
    /// call: fewer round trips of the model for several voice notes.
    async fn download_audio(&self, targets: Vec<String>) -> ApiResult<PageReport> {
        use cs_server::page::{pick_download, pick_options};
        // Pinned first: the ids of an inspection are cleared by each click.
        let mut pins = Vec::new();
        let mut notes = Vec::new();
        for (n, t) in targets.iter().enumerate() {
            let r = observe(&self.app, serde_json::json!({"action": "pin", "target": t})).await?;
            match (r.status.as_str(), r.elements.first()) {
                ("pinned", Some(e)) => pins.push(e.id.clone()),
                // Gone since it was listed (a list that draws again as it
                // scrolls): the others are still saved.
                (status, _) => {
                    log::info!("download_audio: item {}: {status}", n + 1);
                    notes.push(format!("item {}: {status}", n + 1));
                }
            }
        }
        if pins.is_empty() {
            return Err(ApiError::invalid(format!(
                "{} is not an item of your latest inspection: inspect again.",
                targets.join(", ")
            )));
        }
        let mut saved = Vec::new();
        for (n, pin) in pins.iter().enumerate() {
            #[cfg(target_os = "macos")]
            let hover = serde_json::json!({"action": "hover", "pin": pin, "nativeHover": true});
            #[cfg(not(target_os = "macos"))]
            let hover = serde_json::json!({"action": "hover", "pin": pin});
            let h = observe(&self.app, hover).await?;
            if !matches!(
                h.status.as_str(),
                "hover_dispatched" | "hover_events_dispatched"
            ) {
                notes.push(format!("item {}: {}", n + 1, h.status));
                continue;
            }
            tokio::time::sleep(Duration::from_millis(350)).await;
            let shown = observe(&self.app, serde_json::json!({"action": "revealed"})).await?;
            let item = match pick_download(&shown.elements) {
                Some(d) => Some(d.id.clone()),
                None => match pick_options(&shown.elements) {
                    Some(o) => {
                        let menu = self
                            .control_inner(PageAction::Click {
                                target: o.id.clone(),
                            })
                            .await?;
                        pick_download(&menu.elements).map(|d| d.id.clone())
                    }
                    None => None,
                },
            };
            let Some(item) = item else {
                notes.push(format!("item {}: no download control found", n + 1));
                continue;
            };
            let r = self
                .control_inner(PageAction::Download { target: item })
                .await?;
            log::info!(
                "download_audio: item {}: {} ({} file(s), exist: {:?})",
                n + 1,
                r.status,
                r.saved_paths.len(),
                r.saved_paths
                    .iter()
                    .map(|p| std::path::Path::new(p).is_file())
                    .collect::<Vec<_>>()
            );
            match r.status.as_str() {
                "download_saved" | "download_known" => saved.extend(r.saved_paths),
                other => notes.push(format!("item {}: {other}", n + 1)),
            }
        }
        Ok(PageReport {
            status: if saved.len() == targets.len() {
                "downloads_saved".into()
            } else {
                "downloads_partial".into()
            },
            text: format!(
                "{} of {} saved.{} Then start clone_voice with downloads \"last:{}\" (or download \"last\" for one).",
                saved.len(),
                targets.len(),
                if notes.is_empty() {
                    String::new()
                } else {
                    format!(" {}.", notes.join("; "))
                },
                saved.len().max(1)
            ),
            saved_paths: saved,
            ..Default::default()
        })
    }

    /// The page tool as the host runs it: saved downloads keep their
    /// absolute paths (the workflows read the files). What the model sees
    /// goes through [`for_model`].
    pub(crate) async fn control_inner(&self, action: PageAction) -> ApiResult<PageReport> {
        used_page(&self.app);
        self.dismiss_first().await;
        if let PageAction::Downloads { name, limit } = action {
            let app = self.app.clone();
            let paths = tauri::async_runtime::spawn_blocking(move || {
                let views =
                    views(&app).ok_or_else(|| ApiError::unavailable("Page tools unavailable."))?;
                if !views.web.load(Ordering::SeqCst) || !lock(&views.budget).active() {
                    return Err(ApiError::forbidden(
                        "Download history needs an active request.",
                    ));
                }
                Ok(read_download_history(&app))
            })
            .await
            .map_err(|e| ApiError::failed(e.to_string()))??;
            return Ok(PageReport {
                address: String::new(),
                title: String::new(),
                text: String::new(),
                elements: vec![],
                media: None,
                next_offset: None,
                regions: vec![],
                durations_found: None,
                status: "download_history".into(),
                saved_paths: paths
                    .into_iter()
                    .filter(|path| {
                        name.as_ref().is_none_or(|needle| {
                            std::path::Path::new(path).file_name().is_some_and(|n| {
                                n.to_string_lossy()
                                    .to_lowercase()
                                    .contains(&needle.to_lowercase())
                            })
                        })
                    })
                    .take(usize::from(limit.unwrap_or(1).clamp(1, 100)))
                    .collect(),
                ..Default::default()
            });
        }
        if let PageAction::DownloadAudio { target, targets } = &action {
            let mut list: Vec<String> = target.iter().chain(targets.iter()).cloned().collect();
            list.dedup();
            list.truncate(cs_server::page::DOWNLOAD_AUDIO_MAX);
            if list.is_empty() {
                return Err(ApiError::invalid("Give target or targets."));
            }
            return Box::pin(self.download_audio(list)).await;
        }
        match &action {
            PageAction::Find { text, within } => {
                return find(&self.app, text, within.clone(), false).await;
            }
            PageAction::OpenItem { text, within } => {
                return find(&self.app, text, within.clone(), true).await;
            }
            PageAction::Type { target, text } => return type_text(&self.app, target, text).await,
            PageAction::Click { target } => {
                if let Some(v) = views(&self.app)
                    && lock(&v.dismiss_ids).contains(target)
                {
                    lock(&v.budget)
                        .take_dismissal()
                        .map_err(|e| ApiError::forbidden(e.to_string()))?;
                }
            }
            _ => {}
        }
        let play = matches!(action, PageAction::Play);
        let click = matches!(action, PageAction::Click { .. });
        let args = serde_json::to_value(&action).map_err(|e| ApiError::invalid(e.to_string()))?;
        #[cfg(target_os = "macos")]
        let args = {
            let mut args = args;
            if matches!(action, PageAction::Hover { .. }) {
                args["nativeHover"] = true.into();
            }
            args
        };
        let gesture = matches!(action, PageAction::Hover { .. } | PageAction::Click { .. });
        // A plain inspection of the whole page also says its state.
        let whole = matches!(
            action,
            PageAction::Inspect {
                selector: None,
                text: None,
                within: None,
                kind: None,
                ..
            }
        );
        let scroll = matches!(action, PageAction::Scroll { .. });
        let audio = match &action {
            PageAction::Inspect {
                kind: Some(_),
                min_secs,
                ..
            } => Some(*min_secs),
            _ => None,
        };
        if scroll && let Some(v) = views(&self.app) {
            lock(&v.budget)
                .take_scroll()
                .map_err(|e| ApiError::forbidden(e.to_string()))?;
        }
        let mut report = observe(&self.app, args).await?;
        if gesture
            && matches!(
                report.status.as_str(),
                "hover_dispatched" | "hover_events_dispatched" | "click_dispatched"
            )
        {
            // What the hover or the click revealed (controls shown on hover,
            // a menu opened), with fresh ids: no blind inspection after.
            tokio::time::sleep(Duration::from_millis(350)).await;
            let r = observe(&self.app, serde_json::json!({"action": "revealed"})).await?;
            if !r.elements.is_empty() {
                report.text =
                    "Controls that appeared are listed in elements, with fresh ids.".into();
                report.elements = r.elements;
                report.state = settle(&self.app, CLICK_SETTLE).await.ok();
            } else if click {
                // A click that changed the view (a discussion opened): what
                // it shows now, settled, with its audio items.
                let status = std::mem::take(&mut report.status);
                report = settled_look(&self.app, CLICK_SETTLE).await?;
                report.status = status;
            } else {
                report.state = settle(&self.app, CLICK_SETTLE).await.ok();
            }
        }
        if report.status == "stale_target" {
            // The element is gone (the page drew it again): the page now,
            // with fresh ids, so the model can retry at once.
            let mut look = first_look(&self.app).await?;
            look.status = "stale_target".into();
            look.text = format!(
                "That id is gone from the page; this is the page now, with fresh ids. {}",
                look.text
            );
            return Ok(look);
        }
        if whole && report.status == "inspected" {
            report.state = evidence(&self.app, true)
                .await
                .ok()
                .map(|e| page_sense::assess(&e));
            if let Some(h) = &report.state {
                record_state(&self.app, h);
            }
        }
        if audio.is_some()
            && let Some(v) = views(&self.app)
        {
            let n = cs_server::page::pick_candidates(&report.elements, 9).len();
            let url = v.page(|s| s.url.to_string()).unwrap_or_default();
            *lock(&v.last_audio) = Some((url, Instant::now(), n));
        }
        if let Some(min) = audio {
            report.text = cs_server::page::clone_lengths_note(
                report.durations_found.as_deref().unwrap_or(&[]),
                min,
            );
        }
        if scroll && report.status == "scrolled" {
            // A list that loads older items on scroll: give it a moment.
            tokio::time::sleep(Duration::from_millis(600)).await;
        }
        if play && let Some(first) = report.media.take() {
            for _ in 0..6 {
                tokio::time::sleep(Duration::from_millis(450)).await;
                report = observe(&self.app, serde_json::json!({"action":"sample"})).await?;
                if let Some(current) = &report.media
                    && current.id == first.id
                    && !current.paused
                    && !current.ended
                    && current.time > first.time + 0.1
                {
                    report.status = if current.muted {
                        "playing_muted"
                    } else if current.advertisement {
                        "playing_ad"
                    } else {
                        "playing"
                    }
                    .into();
                    return Ok(report);
                }
            }
            report.status = "playback_unconfirmed".into();
        }
        Ok(report)
    }
}

#[async_trait::async_trait]
impl PageHost for AppPages {
    fn enabled(&self) -> bool {
        offered(&self.app)
    }

    async fn open(&self, request: PageRequest) -> ApiResult<PageOpened> {
        used_page(&self.app);
        open(&self.app, request).await
    }

    async fn control(&self, action: PageAction) -> ApiResult<PageReport> {
        self.control_inner(action).await.map(for_model)
    }

    async fn close(&self) -> ApiResult<String> {
        Ok(close(&self.app).await)
    }
}

/// The page once settled after a change: its state, a compact inspection
/// and the lengths of the audio items it shows.
async fn settled_look(app: &AppHandle, cap: Duration) -> ApiResult<PageReport> {
    let hint = settle(app, cap).await?;
    // Audio first: an inspection renews the regions' ids, the look's must
    // be the last.
    let audio = observe(
        app,
        serde_json::json!({"action": "inspect", "kind": "audio"}),
    )
    .await
    .ok()
    .and_then(|a| a.durations_found)
    .unwrap_or_default();
    let mut look = first_look(app).await?;
    let lens: Vec<String> = audio.iter().map(|s| format!("{s:.0} s")).collect();
    look.text = format!(
        "Audio items shown here: {}. Page text: {}",
        if lens.is_empty() {
            "none in view (scroll up to look further back)".to_string()
        } else {
            lens.join(", ")
        },
        look.text
    );
    look.durations_found = Some(audio);
    look.state = Some(hint);
    Ok(look)
}

/// `find` and `open_item`: the page's rows and links, ranked in code
/// against the name as heard; `open_item` clicks a single good match and
/// returns the settled page.
async fn find(
    app: &AppHandle,
    text: &str,
    within: Option<String>,
    open: bool,
) -> ApiResult<PageReport> {
    if text.trim().is_empty() {
        return Err(ApiError::invalid("Give the name to find."));
    }
    let mut r = observe(app, serde_json::json!({"action": "find", "within": within})).await?;
    let items = std::mem::take(&mut r.items);
    r.candidates = page_sense::rank(text, &items);
    log::info!(
        "page: find among {} items: {} candidates",
        items.len(),
        r.candidates.len()
    );
    let open_title = r.open_title.take();
    // The conversation open (its header) is the one named, as heard, even
    // when others are named alike ("Alice" for the open "Alice Taylor" and
    // a group with Alice): nothing to click.
    if open
        && let Some(t) = open_title
            .as_deref()
            .map(cs_server::page::clean_title)
            .filter(|t| page_sense::fits(text, t))
    {
        let mut look = settled_look(app, CLICK_SETTLE).await?;
        look.status = "already_open".into();
        look.text = format!("\"{t}\" is already open. {}", look.text);
        log::info!("page: the item named is the conversation open (as heard)");
        return Ok(look);
    }
    if open && let Some(one) = page_sense::single_match(&r.candidates) {
        let (id, label) = (one.id.clone(), one.label.clone());
        // Already the one open (selected, or the conversation's header
        // names it): nothing to click, the page as it is.
        let same =
            |t: &str| cs_engine::stt::junk::normalise(t) == cs_engine::stt::junk::normalise(&label);
        if one.selected || open_title.as_deref().is_some_and(same) {
            let mut look = settled_look(app, CLICK_SETTLE).await?;
            look.status = "already_open".into();
            look.text = format!("\"{label}\" is already open. {}", look.text);
            return Ok(look);
        }
        let clicked = observe(app, serde_json::json!({"action": "click", "target": id})).await?;
        if clicked.status == "click_dispatched" {
            let mut look = settled_look(app, CLICK_SETTLE).await?;
            look.status = "opened".into();
            look.text = format!("Opened \"{label}\" ({id}). {}", look.text);
            look.candidates = r.candidates;
            return Ok(look);
        }
        r.status = clicked.status;
    }
    r.text = cs_server::page::find_note(&r.candidates, &r.regions);
    Ok(r)
}

/// `type`: into a text field the model named, never a sensitive one, never
/// a line break (it could send a message); the field is not read back,
/// only whether it grew.
async fn type_text(app: &AppHandle, target: &str, text: &str) -> ApiResult<PageReport> {
    if text.trim().is_empty() || text.chars().count() > cs_server::page::MAX_TYPED_CHARS {
        return Err(ApiError::invalid(format!(
            "Type 1 to {} characters.",
            cs_server::page::MAX_TYPED_CHARS
        )));
    }
    if text.chars().any(char::is_control) {
        return Err(ApiError::invalid("No line breaks or control characters."));
    }
    let mut r = observe(
        app,
        serde_json::json!({"action": "focus_field", "target": target}),
    )
    .await?;
    match r.status.as_str() {
        "focused" => {}
        "refused_sensitive" => {
            return Err(ApiError::forbidden(
                "That field takes a password, a code or a card number: only the user types it.",
            ));
        }
        _ => return Ok(r),
    }
    #[cfg(target_os = "macos")]
    let native = native_insert_text(app, text).await;
    #[cfg(not(target_os = "macos"))]
    let native = false;
    let mut check = observe(app, serde_json::json!({"action": "typed_check"})).await?;
    if !native || check.status != "typed" {
        observe(
            app,
            serde_json::json!({"action": "type_fallback", "text": text}),
        )
        .await?;
        check = observe(app, serde_json::json!({"action": "typed_check"})).await?;
    }
    r.status = check.status;
    r.text = if r.status == "typed" {
        "Typed into the field (its content is not read back). Find or inspect again to see the \
         result."
            .into()
    } else {
        "The field did not take the text.".into()
    };
    Ok(r)
}

/// Text into the page view as the keyboard's input method would deliver
/// it (`insertText:` on the WKWebView, which made first responder): editors
/// that ignore synthetic events (Lexical, ProseMirror) take it.
#[cfg(target_os = "macos")]
async fn native_insert_text(app: &AppHandle, text: &str) -> bool {
    use objc2::msg_send;
    use objc2_app_kit::NSView;
    use objc2_foundation::NSString;
    let Some(view) = views(app)
        .and_then(|v| v.target())
        .and_then(|id| app.get_webview(&label(id)))
    else {
        return false;
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let text = text.to_string();
    let sent = view.with_webview(move |h| {
        // Tauri hands a live WKWebView (an NSView), on the main thread.
        let native: &NSView = unsafe { &*h.inner().cast() };
        let ok = native.window().is_some_and(|window| {
            window.makeFirstResponder(Some(native));
            let s = NSString::from_str(&text);
            // SAFETY: WKWebView implements NSResponder's insertText:.
            unsafe {
                let _: () = msg_send![native, insertText: &*s];
            }
            true
        });
        let _ = tx.send(ok);
    });
    if sent.is_err() {
        return false;
    }
    let ok = tokio::time::timeout(Duration::from_secs(2), rx)
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or(false);
    // The page's own handlers run after the input arrives.
    tokio::time::sleep(Duration::from_millis(150)).await;
    ok
}

// ---------------------------------------------------------------- commands

#[tauri::command]
pub async fn get_page_view(app: AppHandle) -> crate::error::Result<PageViewDto> {
    Ok(views(&app).map(|v| v.dto()).unwrap_or(PageViewDto::Closed))
}

/// Where the page goes, or `None` to hide it (tab not shown, a dialog open).
#[tauri::command]
pub async fn set_page_frame(
    app: AppHandle,
    frame: Option<FrameDto>,
    seq: Option<u64>,
) -> crate::error::Result<()> {
    let Some(v) = views(&app) else { return Ok(()) };
    let frame = frame.and_then(FrameDto::usable);
    {
        // Checked and written under one lock: two frames handled at once
        // must not leave the older one in place.
        let mut last = lock(&v.frame_seq);
        if !accept_frame(&mut last, seq) {
            log::debug!("page: a frame older than the last one ignored");
            return Ok(());
        }
        *lock(&v.frame) = frame;
        if frame.is_some() {
            *lock(&v.last_frame) = frame;
        }
    }
    relayout(&app).await;
    Ok(())
}

/// Whether a frame numbered `seq` replaces the one numbered `last`. Tauri
/// runs async commands concurrently, so a page hidden by a panel that
/// leaves and shown by the one that replaces it may arrive in either
/// order; the window numbers them and the older one is dropped. A frame
/// without a number (an older window) is always taken.
fn accept_frame(last: &mut u64, seq: Option<u64>) -> bool {
    match seq {
        Some(n) if n < *last => false,
        Some(n) => {
            *last = n;
            true
        }
        None => true,
    }
}

/// The bar's back, forward and reload, on the tab shown (the user's own
/// gesture: on a task's tab it may end the task by its own rule, as a click
/// in the page would).
#[tauri::command]
pub async fn page_go(app: AppHandle, action: String) -> crate::error::Result<()> {
    let script = match action.as_str() {
        "back" => "history.back()",
        "forward" => "history.forward()",
        "reload" => "location.reload()",
        _ => {
            return Err(crate::error::Error::InvalidArgument(format!(
                "unknown action {action:?}"
            )));
        }
    };
    if let Some(v) = views(&app)
        && let Some(id) = v.front()
    {
        let _g = v.view.lock().await;
        native::run(&app, id, script);
    }
    Ok(())
}

/// Closes the tab shown.
#[tauri::command]
pub async fn close_page_view(app: AppHandle) -> crate::error::Result<()> {
    close(&app).await;
    Ok(())
}

/// The user shows tab `id` (the strip): the page comes on screen as it is,
/// never reloaded; the one shown before goes off screen, alive.
#[tauri::command]
pub async fn show_page_tab(app: AppHandle, id: u64) -> crate::error::Result<()> {
    let Some(v) = views(&app) else { return Ok(()) };
    if !lock(&v.tabs).show(id) {
        return Err(crate::error::Error::InvalidArgument(format!("no tab {id}")));
    }
    // A page's tab chosen: that page in front, also while a step waits.
    v.page_chosen.store(true, Ordering::SeqCst);
    v.stage_chosen.store(false, Ordering::SeqCst);
    relayout(&app).await;
    changed(&app);
    Ok(())
}

/// The user closes tab `id` (the strip): the task holding it, if any,
/// stops with it.
#[tauri::command]
pub async fn close_page_tab(app: AppHandle, id: u64) -> crate::error::Result<()> {
    close_tab(&app, id, "closed by the user").await;
    Ok(())
}

#[tauri::command]
pub async fn open_page_in_browser(app: AppHandle) -> crate::error::Result<()> {
    let url = views(&app).and_then(|v| v.page(|s| s.url.clone()));
    if let Some(u) = url {
        open_in_browser(&u).map_err(|e| crate::error::Error::Internal(e.to_string()))?;
    }
    Ok(())
}

/// Opens a known messaging site (e.g. `web.whatsapp.com`) in the assistant's
/// embedded page view, keeping its session alive without leaving the assistant.
#[tauri::command]
pub async fn open_messaging_site(app: AppHandle, host: String) -> crate::error::Result<()> {
    let Some(site) = cs_server::messaging_sites::by_host(&host) else {
        return Err(crate::error::Error::InvalidArgument(format!(
            "unsupported messaging site {host:?}"
        )));
    };
    let canonical = site.host().to_owned();
    let shown = shown_url(&app).and_then(|u| u.host_str().map(String::from));
    if shown.as_deref() == Some(canonical.as_str()) {
        if let Some(v) = views(&app) {
            v.page_chosen.store(true, Ordering::SeqCst);
            v.stage_chosen.store(false, Ordering::SeqCst);
            relayout(&app).await;
            changed(&app);
        }
        return Ok(());
    }
    open_kept(&app, &cs_server::messaging_sites::open_url(&canonical))
        .await
        .map(|_| ())
        .map_err(|e| crate::error::Error::Internal(e.message))
}

/// Wraps the app's command handler: only the app's own webview runs
/// commands. Tauri already refuses remote origins without a capability
/// (and ours name none); this holds even if one were added by mistake.
pub fn only_main<R: tauri::Runtime>(
    handler: impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static,
) -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    move |invoke| {
        if invoke.message.webview_ref().label() != MAIN_LABEL {
            log::warn!(
                "command {:?} from webview {:?} refused",
                invoke.message.command(),
                invoke.message.webview_ref().label()
            );
            invoke.resolver.reject("Not allowed.");
            return true;
        }
        handler(invoke)
    }
}

// ---------------------------------------------------------------- the view

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod native {
    use super::*;
    use tauri::webview::{
        DownloadEvent, NewWindowResponse, PageLoadEvent, PermissionResponse, WebviewBuilder,
    };
    use tauri::{LogicalPosition, LogicalSize, WebviewUrl};

    fn view(app: &AppHandle, id: u64) -> Option<tauri::Webview> {
        app.get_webview(&label(id))
    }

    /// Tab `id`'s view, if made, goes to `url` (a new page in that tab).
    pub fn navigate(app: &AppHandle, id: u64, url: &Url) {
        if let Some(w) = view(app, id)
            && let Err(e) = w.navigate(url.clone())
        {
            log::warn!("page: could not navigate: {e}");
        }
    }

    pub fn destroy(app: &AppHandle, id: u64) {
        if let Some(g) = app.try_state::<crate::media_gate::MediaGate>() {
            g.forget(id);
        }
        if let Some(w) = view(app, id)
            && let Err(e) = w.close()
        {
            log::warn!("page: could not close the view: {e}");
        }
    }

    pub fn run(app: &AppHandle, id: u64, script: &'static str) {
        // A fixed script of ours (history, reload): nothing of the page is
        // read back.
        if let Some(w) = view(app, id) {
            let _ = w.eval(script);
        }
    }

    /// Puts tab `id`'s view at `spot` (making it there the first time).
    /// `true` when the view left the screen (it was the one shown).
    pub async fn place(app: &AppHandle, id: u64, url: &Url, spot: Spot) -> bool {
        let Some(v) = views(app) else { return false };
        let existing = view(app, id);
        let (x, y, f) = match spot {
            Spot::Shown(f) => (f.x, f.y + title_bar(app), f),
            // Left of the window, whole: a child view is clipped by its
            // window, so nothing of it shows, and its size (its layout)
            // is the one it has when shown.
            Spot::Away(f) => (-(f.width + 200.0), 0.0, f),
        };
        let shown = matches!(spot, Spot::Shown(_));
        let left = {
            let mut on = lock(&v.on_screen);
            let left = !shown && *on == Some(id);
            if shown {
                *on = Some(id);
            } else if left {
                *on = None;
            }
            left
        };
        if shown {
            log::info!(
                "page: tab {id} placed at {}, {} ({} x {})",
                x,
                y,
                f.width,
                f.height
            );
        } else if left {
            log::info!("page: tab {id} off screen, kept running");
        }
        let rect = tauri::Rect {
            position: LogicalPosition::new(x, y).into(),
            size: LogicalSize::new(f.width, f.height).into(),
        };
        if let Some(w) = existing {
            if let Err(e) = w.set_bounds(rect) {
                log::warn!("page: could not move the view: {e}");
            }
            if shown {
                let _ = w.show();
                view_state(&w);
            }
            return left;
        }
        let app2 = app.clone();
        let url = url.clone();
        // The site's kept session, if the user chose one (else private).
        let session = match session_for(app, &policy::address(&url).host).await {
            Some(w) => w
                .uuid()
                .zip(session_key(&w.id))
                .map(|(id, key)| (w.host, id, key)),
            None => None,
        };
        if session.is_none()
            && let Some(w) = session_for(app, &policy::address(&url).host).await
        {
            log::warn!(
                "page: the site's kept session could not be used (store {}, key {}): private",
                if w.uuid().is_some() { "ok" } else { "missing" },
                if session_key(&w.id).is_some() {
                    "ok"
                } else {
                    "missing"
                }
            );
        }
        let made = commands::blocking(move || create(&app2, id, url, (x, y, f), session)).await;
        match made {
            Ok(Ok(())) => {}
            Ok(Err(e)) | Err(e) => log::warn!("page: the view could not be created: {e}"),
        }
        left
    }

    /// One line per placement: whether the page's native view is hidden,
    /// its alpha, its frame in its superview, and its place among the
    /// window's views (the last is in front); shown, not in front: brought
    /// in front of the app's own content (a blank page area, 2026-11-27).
    #[cfg(target_os = "macos")]
    fn view_state(w: &tauri::Webview) {
        use objc2_app_kit::{NSView, NSWindowOrderingMode};
        let _ = w.with_webview(|h| {
            // SAFETY: Tauri hands a live WKWebView (an NSView), on the main thread.
            let v: &NSView = unsafe { &*h.inner().cast() };
            let f = v.frame();
            // SAFETY: on the main thread, the view live; its superview is
            // the window's content view, read only.
            let place = unsafe { v.superview() }.map(|sup| {
                let subs = sup.subviews();
                let n = subs.count();
                let i = (0..n).find(|&i| std::ptr::eq(&*subs.objectAtIndex(i), v));
                (sup, i, n)
            });
            let (index, count) = place.as_ref().map_or((None, 0), |p| (p.1, p.2));
            let front = index.is_some_and(|i| i + 1 == count);
            log::info!(
                "page: view hidden {}, alpha {:.2}, frame {:.0},{:.0} {:.0} x {:.0}, {} of {} views{}",
                v.isHidden(),
                v.alphaValue(),
                f.origin.x,
                f.origin.y,
                f.size.width,
                f.size.height,
                index.map_or("?".to_string(), |i| (i + 1).to_string()),
                count,
                if front { " (in front)" } else { "" }
            );
            if !front
                && !v.isHidden()
                && let Some((sup, _, _)) = place
            {
                // Re-adding a subview to its own superview only changes its
                // order (AppKit retains it meanwhile).
                sup.addSubview_positioned_relativeTo(v, NSWindowOrderingMode::Above, None);
                log::info!("page: the view brought in front of the window's content");
            }
        });
    }

    #[cfg(not(target_os = "macos"))]
    fn view_state(_: &tauri::Webview) {}

    /// The page's document, 2 s and 8 s after a navigation in tab `id`:
    /// whether it loaded and drew anything (counts only, never its text).
    fn document_later(app: &AppHandle, id: u64) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            for secs in [2u64, 6] {
                tokio::time::sleep(Duration::from_secs(secs)).await;
                let r = host_eval_in(
                    &app,
                    Some(id),
                    "JSON.stringify({rs: document.readyState, vis: document.visibilityState, \
                     w: innerWidth, h: innerHeight, nodes: document.body ? document.body.getElementsByTagName('*').length : 0, \
                     text: document.body ? (document.body.innerText || '').length : 0, \
                     bg: document.body ? getComputedStyle(document.body).backgroundColor : ''})"
                        .into(),
                    true,
                )
                .await;
                match r {
                    Ok(v) => log::info!("page: document {v}"),
                    Err(e) => log::info!("page: document not readable ({})", e.message),
                }
            }
        });
    }

    /// The height of the window's title bar, in logical pixels. The UI
    /// measures the page's place from the top of its own content; on macOS
    /// a child view is placed from the top of the window's frame, title bar
    /// included, so without this the page sat a title bar too high and
    /// covered the app's bar (seen on 2026-11-21). Zero in full screen.
    fn title_bar(app: &AppHandle) -> f64 {
        if !cfg!(target_os = "macos") {
            return 0.0;
        }
        let Some(w) = app.get_window(MAIN_LABEL) else {
            return 0.0;
        };
        if w.is_fullscreen().unwrap_or(false) {
            return 0.0;
        }
        let scale = w.scale_factor().unwrap_or(1.0).max(0.1);
        let outer = w.outer_size().map(|s| f64::from(s.height)).unwrap_or(0.0);
        // The window's inner size equals its outer size once the app's own
        // webview is a child view (seen: the difference was 0), so the
        // content's height is read from that webview instead.
        let content = app
            .get_webview(MAIN_LABEL)
            .and_then(|v| v.size().ok())
            .map(|s| f64::from(s.height))
            .unwrap_or(0.0);
        let bar = (outer - content) / scale;
        // A standard macOS title bar when the sizes say nothing usable.
        if (1.0..=80.0).contains(&bar) {
            bar
        } else {
            28.0
        }
    }

    #[cfg(target_os = "macos")]
    fn safari_user_agent() -> Option<String> {
        let info = plist::Value::from_file("/Applications/Safari.app/Contents/Info.plist").ok()?;
        let version = info
            .as_dictionary()?
            .get("CFBundleShortVersionString")?
            .as_string()?;
        if !version
            .split('.')
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        // Safari uses these compatibility tokens on Intel and Apple Silicon alike.
        Some(format!(
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/{version} Safari/605.1.15"
        ))
    }

    /// Makes tab `id`'s view at `(x, y)` (logical, title bar included)
    /// and `f`'s size. Every tab's view is made here, with the same
    /// isolation.
    fn create(
        app: &AppHandle,
        id: u64,
        url: Url,
        (x, y, f): (f64, f64, FrameDto),
        session: Option<(String, [u8; 16], [u8; crate::page_webcrypto::KEY_BYTES])>,
    ) -> crate::error::Result<()> {
        let Some(v) = views(app) else {
            return Err(crate::error::Error::Internal("no page views".into()));
        };
        if v.tab_of(id, |t| t.store = session.as_ref().map(|s| s.0.clone()))
            .is_none()
        {
            // Closed meanwhile.
            return Ok(());
        }
        // Only macOS hands the page view a WebCrypto key.
        #[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
        let key = session.as_ref().map(|s| s.2);
        let window = app
            .get_window(MAIN_LABEL)
            .ok_or_else(|| crate::error::Error::Internal("no main window".into()))?;
        let (nav, popup, download, load, title) = (
            app.clone(),
            app.clone(),
            app.clone(),
            app.clone(),
            app.clone(),
        );
        // WebKit reports the original URL on completion, without the destination.
        let downloads = Mutex::new(HashMap::<
            Url,
            (
                tempfile::TempDir,
                std::path::PathBuf,
                Option<DownloadResult>,
            ),
        >::new());
        // A new name and key per view: what an earlier page learned of the
        // last one is worth nothing.
        let mic = (
            format!(
                "__cs{}",
                cs_server::token::random_hex(12)
                    .map_err(|e| crate::error::Error::Internal(e.to_string()))?
            ),
            cs_server::token::random_hex(16)
                .map_err(|e| crate::error::Error::Internal(e.to_string()))?,
        );
        v.tab_of(id, |t| t.mic = Some(mic.clone()));
        let builder = WebviewBuilder::new(label(id), WebviewUrl::External(url));
        #[cfg(target_os = "macos")]
        let builder = match safari_user_agent() {
            Some(agent) => builder.user_agent(&agent),
            None => builder,
        };
        // Private (its own store, kept for nothing: closing the page forgets
        // it), unless the user chose to stay signed in on this site: then
        // that site's own persistent store, never another's.
        #[cfg(target_os = "macos")]
        let builder = match &session {
            Some((_, id, _)) => builder.incognito(false).data_store_identifier(*id),
            None => builder.incognito(true),
        };
        #[cfg(windows)]
        let builder = match session
            .as_ref()
            .and_then(|s| session_profile(&hex_id(&s.1)))
        {
            Some(dir) => builder.incognito(false).data_directory(dir),
            None => builder.incognito(true),
        };
        #[cfg(not(any(target_os = "macos", windows)))]
        let builder = builder.incognito(true);
        // Its timers and rendering are not throttled while it is off
        // screen (macOS 14+; WebView2 has no such setting: there the view
        // stays visible to the engine off screen, see `Spot::Away`).
        let builder = builder
            .background_throttling(tauri::utils::config::BackgroundThrottlingPolicy::Disabled);
        let builder = builder
            // A file dropped on the page is the page's, never the app's.
            .disable_drag_drop_handler()
            .on_navigation(move |u| allowed(&nav, id, u))
            // Links, forms and `window.open` meant for a new window navigate
            // this view (every frame: a same-origin frame's link moves the
            // top page). Ours, fixed, with nothing of the app in it.
            .initialization_script_for_all_frames(NEW_WINDOW_SCRIPT)
            // The voice message's microphone: main frame only, unarmed.
            .initialization_script(mic_script(&mic.0, &mic.1))
            // Which media elements play, where the engine does not say it
            // (`media_gate`; WebView2 does, `follow_sound`).
            .initialization_script(crate::media_gate::PAGE_MEDIA_SCRIPT)
            .on_new_window(move |u, _features| {
                // What the script did not catch (a page that replaced
                // `window.open` back, a cross-origin frame): no window, the
                // same view instead, after the same checks (the navigation
                // decision runs for it). The opener gets `null`.
                if u.scheme() == "about" {
                    // `window.open('')`, then a script writes to it: without
                    // a window there is nothing to load (the script handles
                    // that pattern where it runs).
                    log::debug!("page: empty new-window request refused");
                    return NewWindowResponse::Deny;
                }
                log::info!(
                    "page: new-window request for {} opened in place",
                    u.host_str().unwrap_or(u.scheme())
                );
                if let Some(v) = views(&popup) {
                    v.note(id, "popup", None, u.host_str().map(str::to_string));
                }
                let app = popup.clone();
                // Not inside the delegate call: the navigation is posted to
                // the event loop, which runs it on the main thread.
                tauri::async_runtime::spawn(async move {
                    if let Some(w) = app.get_webview(&label(id))
                        && let Err(e) = w.navigate(u)
                    {
                        log::warn!("page: could not open a new-window link in place: {e}");
                    }
                    changed(&app);
                });
                NewWindowResponse::Deny
            })
            .on_download(move |_, event| {
                let Some(v) = views(&download) else {
                    return false;
                };
                let saved = match event {
                    DownloadEvent::Requested { url, destination } => {
                        // The page's own download (a save dialog) only from
                        // the tab on screen; one the host asked for (an
                        // assistant's download, a task's voice note) from
                        // any tab.
                        let asked = lock(&v.download_request).is_some();
                        if !v.web.load(Ordering::SeqCst)
                            || (!asked && *lock(&v.on_screen) != Some(id))
                            || !allowed(&download, id, &url)
                            || lock(&downloads).contains_key(&url)
                        {
                            return false;
                        }
                        let page = v.page_of(id, |s| s.url.clone());
                        let result = lock(&v.download_request)
                            .take()
                            .filter(|r| {
                                Some(&r.page) == page.as_ref()
                                    && r.since.elapsed() < Duration::from_secs(8)
                            })
                            .map(|r| r.result);
                        // Asked by the assistant: a file saved before from
                        // this address is not downloaded again without the
                        // user's say (the download memory).
                        if let Some(reply) = result
                            .as_ref()
                            .map(|_| ())
                            .and_then(|()| known_download(&download, &url))
                        {
                            if let Some(tx) = result {
                                let _ = tx.send(Ok(reply));
                            }
                            return false;
                        }
                        let name = destination
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("download");
                        let path = if result.is_some() {
                            let folder = download
                                .path()
                                .download_dir()
                                .map(|dir| dir.join("Clone Studio"));
                            let Ok(folder) = folder else { return false };
                            if std::fs::create_dir_all(&folder).is_err() {
                                return false;
                            }
                            let safe = clean_title(name)
                                .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
                            let safe = safe.trim_matches([' ', '.']);
                            folder.join(if safe.is_empty() { "download" } else { safe })
                        } else {
                            let Some(path) = rfd::FileDialog::new().set_file_name(name).save_file()
                            else {
                                return false;
                            };
                            path
                        };
                        // WKDownload needs a new file. Keep the prior file intact through a
                        // cancelled or failed replacement, then rename on the same volume.
                        let Some(parent) = path.parent() else {
                            return false;
                        };
                        match tempfile::Builder::new()
                            .prefix(".clone-studio-")
                            .tempdir_in(parent)
                        {
                            Ok(dir) => {
                                *destination = dir.path().join("download");
                                lock(&downloads).insert(url, (dir, path, result));
                                return true;
                            }
                            Err(_) => false,
                        }
                    }
                    DownloadEvent::Finished { url, success, .. } => {
                        let Some((dir, path, reply)) = lock(&downloads).remove(&url) else {
                            return false;
                        };
                        let saved = (|| -> Result<std::path::PathBuf, String> {
                            if !success {
                                return Err("Download failed.".into());
                            }
                            let source = dir.path().join("download");
                            if reply.is_some() {
                                save_without_replacing(&source, &path)
                            } else {
                                std::fs::rename(source, &path).map(|()| path)
                            }
                            .map_err(|e| e.to_string())
                        })();
                        let ok = saved.is_ok();
                        // Used, compared with earlier copies and remembered
                        // once its size holds (defensive: in the probe and
                        // in the download memory of 2026-11-26 the bytes
                        // were already there at WebKit's end).
                        let app = download.clone();
                        tauri::async_runtime::spawn(async move {
                            let saved = match saved {
                                Ok(p) => {
                                    let p2 = p.clone();
                                    let p = commands::blocking(move || {
                                        wait_written(&p2, Duration::from_secs(5));
                                        reuse_identical(&p2)
                                    })
                                    .await
                                    .unwrap_or(p);
                                    remember_download(&app, Some(&url), &p);
                                    Ok(Saved::Path(p.to_string_lossy().into_owned()))
                                }
                                Err(e) => Err(e),
                            };
                            drop(dir);
                            if let Some(reply) = reply {
                                let _ = reply.send(saved);
                            }
                        });
                        ok
                    }
                    _ => return false,
                };
                v.note(
                    id,
                    "download",
                    if saved { None } else { Some("failed") },
                    None,
                );
                changed_later(&download);
                true
            })
            .on_permission_request(|_, kind| {
                log::info!("page: permission {kind:?} denied");
                PermissionResponse::Deny
            })
            .on_page_load(move |_, payload| {
                if matches!(payload.event(), PageLoadEvent::Started) {
                    // One line per page committed (the main frame), host
                    // only: a user's report can be read from the log.
                    let u = payload.url();
                    log::info!("page: at {}", u.host_str().unwrap_or(u.scheme()));
                    follow_site(&load, id, u);
                    document_later(&load, id);
                } else {
                    let u = payload.url();
                    log::info!("page: loaded {}", u.host_str().unwrap_or(u.scheme()));
                }
                let Some(v) = views(&load) else { return };
                v.page_of(id, |s| {
                    s.url = payload.url().clone();
                    s.loading = matches!(payload.event(), PageLoadEvent::Started);
                    if s.loading {
                        s.loaded_at = None;
                        s.title.clear();
                    } else {
                        s.loaded_at = Some(Instant::now());
                    }
                });
                changed_later(&load);
            })
            .on_document_title_changed(move |_, t| {
                let Some(v) = views(&title) else { return };
                v.page_of(id, |s| s.title = clean_title(&t));
                changed_later(&title);
            });
        let view = window
            .add_child(
                builder,
                LogicalPosition::new(x, y),
                LogicalSize::new(f.width, f.height),
            )
            .map_err(|e| crate::error::Error::Internal(e.to_string()))?;
        log::info!("page: view of tab {id} created");
        view_state(&view);
        // The page's WebCrypto master key comes from us, never the keychain
        // (`page_webcrypto`). Posted to the main thread right after the view
        // exists: WebKit asks only when a page stores a CryptoKey, which
        // needs the first response's scripts to run first.
        #[cfg(target_os = "macos")]
        if let Err(e) = view.with_webview(move |h| {
            // SAFETY: Tauri hands a live WKWebView, on the main thread.
            if !unsafe { crate::page_webcrypto::attach_key(h.inner(), key) } {
                log::warn!("page: no WebCrypto key hook in this WebKit (keychain fallback)");
            }
        }) {
            log::warn!("page: could not set the WebCrypto key: {e}");
        }
        // WebView2 asks `on_navigation` (wry's `NavigationStarting`) for
        // top-level navigations only, redirects included; WebKit asks for
        // every frame. Frames get the same decision here.
        #[cfg(windows)]
        {
            let frames = app.clone();
            if let Err(e) = view.with_webview(move |h| {
                if let Err(e) = guard_frames(&h, frames, id) {
                    log::warn!("page: frame navigations are not checked: {e}");
                }
            }) {
                log::warn!("page: frame navigations are not checked: {e}");
            }
            let sound = app.clone();
            if let Err(e) = view.with_webview(move |h| {
                if let Err(e) = follow_sound(&h, sound, id) {
                    log::warn!("page: the page's sound is not followed: {e}");
                }
            }) {
                log::warn!("page: the page's sound is not followed: {e}");
            }
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = view;
        Ok(())
    }

    /// Whether the page plays sound (WebView2 `IsDocumentPlayingAudio`, the
    /// engine's own signal: every kind of page audio, nothing the page can
    /// fake), into the media gate the hands-free listener reads.
    #[cfg(windows)]
    fn follow_sound(
        h: &tauri::webview::PlatformWebview,
        app: AppHandle,
        id: u64,
    ) -> windows::core::Result<()> {
        use webview2_com::IsDocumentPlayingAudioChangedEventHandler;
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_8;
        use windows::core::Interface;
        // SAFETY: COM calls on the view's own controller, on the main thread
        // where Tauri runs `with_webview`; the handler object is owned by
        // WebView2 once registered and lives as long as the view.
        unsafe {
            let core = h.controller().CoreWebView2()?.cast::<ICoreWebView2_8>()?;
            let mut token = 0;
            core.add_IsDocumentPlayingAudioChanged(
                &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |sender, _| {
                    let Some(sender) = sender else { return Ok(()) };
                    let mut playing = windows::core::BOOL::default();
                    sender
                        .cast::<ICoreWebView2_8>()?
                        .IsDocumentPlayingAudio(&mut playing)?;
                    if let Some(g) = app.try_state::<crate::media_gate::MediaGate>() {
                        g.report(id, playing.as_bool());
                    }
                    Ok(())
                })),
                &mut token,
            )
        }
    }

    /// Every frame's navigation (WebView2 `FrameNavigationStarting`) goes
    /// through [`allowed`], as the top page's does. Registered right after
    /// the view is made, before its first document can have frames (the
    /// closure is posted to the main thread, ahead of the page's parsing).
    #[cfg(windows)]
    fn guard_frames(
        h: &tauri::webview::PlatformWebview,
        app: AppHandle,
        id: u64,
    ) -> windows::core::Result<()> {
        use webview2_com::{NavigationStartingEventHandler, take_pwstr};
        use windows::core::PWSTR;
        // SAFETY: COM calls on the view's own controller, on the main thread
        // where Tauri runs `with_webview`; the handler object is owned by
        // WebView2 once registered and lives as long as the view.
        unsafe {
            let core = h.controller().CoreWebView2()?;
            let mut token = 0;
            core.add_FrameNavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut uri = PWSTR::null();
                    args.Uri(&mut uri)?;
                    let uri = take_pwstr(uri);
                    if !Url::parse(&uri).is_ok_and(|u| allowed(&app, id, &u)) {
                        args.SetCancel(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )
        }
    }
}

/// Where the engine does not report a page's sound (WebKit), the media
/// gate asks each tab's [`crate::media_gate::PAGE_MEDIA_SCRIPT`] what plays,
/// every [`MEDIA_POLL`]. A tab that does not answer counts as silent.
#[cfg(target_os = "macos")]
pub(crate) fn follow_media(app: AppHandle) {
    const MEDIA_POLL: Duration = Duration::from_millis(400);
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(MEDIA_POLL).await;
            let ids: Vec<u64> = match views(&app) {
                Some(v) => lock(&v.tabs).tabs().iter().map(|t| t.id).collect(),
                None => continue,
            };
            for id in ids {
                let Some(view) = app.get_webview(&label(id)) else {
                    continue;
                };
                let (tx, rx) = tokio::sync::oneshot::channel();
                let sender = Mutex::new(Some(tx));
                let asked =
                    view.eval_with_callback(crate::media_gate::PAGE_MEDIA_QUERY, move |r| {
                        if let Some(tx) = lock(&sender).take() {
                            let _ = tx.send(r);
                        }
                    });
                let playing = asked.is_ok()
                    && matches!(
                        tokio::time::timeout(MEDIA_POLL, rx).await,
                        Ok(Ok(r)) if r.trim() == "true"
                    );
                if let Some(g) = app.try_state::<crate::media_gate::MediaGate>() {
                    g.report(id, playing);
                }
            }
        }
    });
}

#[cfg(all(debug_assertions, any(target_os = "macos", target_os = "windows")))]
#[path = "page_selftest.rs"]
pub(crate) mod selftest;

/// No embedded view on this platform: `open` sends pages to the browser.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod native {
    use super::*;

    pub fn navigate(_: &AppHandle, _: u64, _: &Url) {}
    pub fn destroy(_: &AppHandle, _: u64) {}
    pub fn run(_: &AppHandle, _: u64, _: &'static str) {}
    pub async fn place(_: &AppHandle, _: u64, _: &Url, _: Spot) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_frame_arriving_late_is_dropped() {
        let mut last = 0;
        assert!(accept_frame(&mut last, Some(2)));
        assert!(!accept_frame(&mut last, Some(1)));
        assert!(accept_frame(&mut last, Some(2)));
        assert!(accept_frame(&mut last, Some(3)));
        assert!(accept_frame(&mut last, None));
        assert_eq!(last, 3);
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[test]
    fn completed_downloads_keep_both_files_and_the_memory_recalls_the_latest() {
        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("vocal.ogg");
        let staging = root.path().join("staging");
        let mem = cs_engine::downloads::DownloadMemory::new(root.path().join("data"));
        for bytes in [b"first".as_slice(), b"second".as_slice()] {
            std::fs::write(&staging, bytes).unwrap();
            let saved = save_without_replacing(&staging, &original).unwrap();
            let len = std::fs::metadata(&saved).unwrap().len();
            mem.record_file(
                Some("https://example.com/vocal.ogg?utm_source=x"),
                &saved,
                len,
            );
        }
        let second = root.path().join("vocal (1).ogg");
        assert_eq!(std::fs::read(&original).unwrap(), b"first");
        assert_eq!(std::fs::read(&second).unwrap(), b"second");
        // One record per address: the latest file is the one recalled.
        assert_eq!(mem.file_paths(), vec![second.to_str().unwrap()]);
        let k = mem.recall_file("https://example.com/vocal.ogg").unwrap();
        assert_eq!(k.path, second);
    }

    #[test]
    fn page_view_matches_api_ts() {
        assert_eq!(EV_PAGE_CHANGED, "page://changed");
        assert_eq!(
            serde_json::to_value(PageViewDto::Closed).unwrap(),
            serde_json::json!({"state": "closed"})
        );
        let u = Url::parse("https://xn--80ak6aa92e.com/login").unwrap();
        let v = serde_json::to_value(PageViewDto::Open {
            url: u.to_string(),
            address: policy::address(&u).into(),
            title: "t".into(),
            loading: false,
            notice: Some(NoticeDto {
                kind: "blocked",
                reason: Some("private"),
                host: Some("127.0.0.1".into()),
                at: 1,
            }),
            stage_first: true,
            step_waiting: true,
            session: "off",
            tabs: vec![TabDto {
                id: 2,
                host: "web.whatsapp.com".into(),
                title: "t".into(),
                loading: false,
                task: Some(TabTask::AutoReplying),
                shown: false,
            }],
        })
        .unwrap();
        assert_eq!(
            v["tabs"][0],
            serde_json::json!({"id": 2, "host": "web.whatsapp.com", "title": "t",
                "loading": false, "task": "auto-replying", "shown": false})
        );
        assert_eq!(v["stageFirst"], true);
        assert_eq!(v["stepWaiting"], true);
        // In front while something waits, unless the user chose the page.
        assert!(stage_first(true, false, false));
        assert!(!stage_first(true, true, false));
        assert!(!stage_first(false, false, false));
        // Side by side: a waiting step never hides the page.
        assert!(!stage_first(true, false, true));
        assert_eq!(v["state"], "open");
        assert_eq!(v["address"]["ascii"], "xn--80ak6aa92e.com");
        assert_eq!(v["address"]["idn"], true);
        assert_eq!(v["address"]["secure"], true);
        assert_eq!(v["notice"]["reason"], "private");
        let f: FrameDto = serde_json::from_value(
            serde_json::json!({"x": 0, "y": 64.5, "width": 800, "height": 600}),
        )
        .unwrap();
        assert_eq!(f.usable(), Some(f));
        let bad = FrameDto {
            width: f64::NAN,
            ..f
        };
        assert_eq!(bad.usable(), None);
        assert_eq!(FrameDto { height: 0.0, ..f }.usable(), None);
    }

    #[test]
    fn the_assistant_tab_is_shown_when_chosen_when_a_step_waits_or_a_workflow_parks_the_page() {
        // attention, page_chosen, side, parked, stage_chosen
        assert!(!assistant_shown(false, false, false, false, false));
        // The user's click on the assistant's tab, whatever else holds.
        assert!(assistant_shown(false, false, true, false, true));
        assert!(assistant_shown(false, true, false, false, true));
        // A waiting step brings it in front in a narrow window, not beside.
        assert!(assistant_shown(true, false, false, false, false));
        assert!(!assistant_shown(true, false, true, false, false));
        // The page's tab chosen while the step waits or a workflow parks it.
        assert!(!assistant_shown(true, true, false, false, false));
        assert!(assistant_shown(false, false, false, true, false));
        assert!(!assistant_shown(false, true, false, true, false));
    }

    #[test]
    fn the_checks_refuse_the_app_and_the_local_network() {
        let v = PageViews::new(&Settings::default());
        for u in [
            "http://127.0.0.1:47616/stage/",
            "http://localhost:1420/",
            "tauri://localhost/",
            "http://192.168.1.1/",
            "file:///etc/hosts",
        ] {
            assert!(v.check(&Url::parse(u).unwrap()).is_err(), "{u}");
        }
        // No network needed for these.
        assert_eq!(v.check(&Url::parse("about:blank").unwrap()), Ok(()));
        assert_eq!(
            v.check(&Url::parse("https://93.184.215.14/").unwrap()),
            Ok(())
        );
    }

    #[test]
    fn navigation_decisions_for_links_redirects_and_slow_names() {
        let v = PageViews::new(&Settings::default());
        let public = |_: &str| Ok(vec!["142.250.75.238:443".parse().unwrap()]);
        // A Google News article, as WebKit hands it (resolved, absolute),
        // and the publisher it redirects to: each hop is checked.
        let chain = [
            "https://news.google.com/read/CBMiABC?hl=fr&gl=FR&ceid=FR%3Afr",
            "https://www.rfi.fr/fr/france/20261125-article",
        ];
        for u in chain {
            assert_eq!(v.check_with(&Url::parse(u).unwrap(), public), Ok(()), "{u}");
        }
        // Cached: no second lookup within RESOLVE_CACHE.
        assert_eq!(
            v.check_with(&Url::parse(chain[0]).unwrap(), |_| panic!("resolved again")),
            Ok(())
        );
        // A redirect to the local network, by name or literally.
        let private = |_: &str| Ok(vec!["192.168.1.1:443".parse().unwrap()]);
        assert_eq!(
            v.check_with(&Url::parse("https://router.example/").unwrap(), private),
            Err(PageRefused::Private)
        );
        assert_eq!(
            v.check(&Url::parse("http://127.0.0.1:47615/mcp").unwrap()),
            Err(PageRefused::Private)
        );
        // A name that does not answer in time: refused, not left hanging,
        // and not cached.
        let slow = Url::parse("https://slow.example/").unwrap();
        assert_eq!(
            v.check_with(&slow, |_| Err(PageRefused::Unresolved)),
            Err(PageRefused::Unresolved)
        );
        assert_eq!(v.check_with(&slow, public), Ok(()));
        // Other schemes are refused before any lookup.
        for u in ["mailto:a@example.org", "tel:+33100000000", "itms-apps://x"] {
            assert_eq!(
                v.check_with(&Url::parse(u).unwrap(), |_| panic!("looked up {u}")),
                Err(PageRefused::Scheme)
            );
        }
    }

    #[test]
    fn a_refusal_names_the_host_never_the_path() {
        let u = Url::parse("https://slow.example/private/path?token=secret").unwrap();
        let (host, line) = refusal(&u, &PageRefused::Unresolved);
        assert_eq!(host.as_deref(), Some("slow.example"));
        assert_eq!(line, "page: navigation refused (unresolved): slow.example");
        let (host, line) = refusal(
            &Url::parse("mailto:me@example.org?subject=x").unwrap(),
            &PageRefused::Scheme,
        );
        assert_eq!(host, None);
        assert_eq!(line, "page: navigation refused (scheme): mailto");
        // The notice the bar receives.
        let v = PageViews::new(&Settings::default());
        let id = v.open_for_test(u.clone());
        v.note(id, "blocked", Some(PageRefused::Scheme.code()), None);
        let PageViewDto::Open { notice, .. } = v.dto() else {
            panic!("closed")
        };
        let n = notice.unwrap();
        assert_eq!(
            (n.kind, n.reason, n.host),
            ("blocked", Some("scheme"), None)
        );
    }

    /// The opener plugin's link script would reach the page view (plugins'
    /// scripts go to every webview) and swallow its `target=_blank` clicks.
    #[test]
    fn the_opener_plugin_leaves_page_links_alone() {
        let lib = include_str!("lib.rs");
        assert!(lib.contains(".open_js_links_on_click(false)"));
        assert!(!lib.contains("tauri_plugin_opener::init()"));
    }

    /// Windows: a kept session's profile folder is named by its store id,
    /// the same one the settings keep (32 lowercase hex), so forgetting it
    /// deletes the folder the view used.
    #[cfg(windows)]
    #[test]
    fn a_kept_session_profile_is_named_by_its_settings_id() {
        let w = crate::settings::WebSession {
            host: "chat.example.org".into(),
            id: cs_server::token::random_hex(16).unwrap(),
        };
        assert_eq!(hex_id(&w.uuid().unwrap()), w.id);
        assert!(sessions_supported());
    }

    /// The injected script: an IIFE, nothing of the app in it.
    #[test]
    fn a_kept_session_has_a_stable_private_key_and_its_own_store() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("web-sessions");
        let id = "0123456789abcdef0123456789abcdef";
        let k1 = session_key_in(&dir, id).unwrap();
        let k2 = session_key_in(&dir, id).unwrap();
        assert_eq!(k1, k2, "the same key at every launch");
        let other = session_key_in(&dir, "fedcba9876543210fedcba9876543210").unwrap();
        assert_ne!(k1, other);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode =
                |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&dir.join(format!("{id}.key"))), 0o600);
            assert_eq!(mode(&dir), 0o700);
        }
        assert!(session_key_in(&dir, "../evil").is_err());
        let w = crate::settings::WebSession {
            host: "web.whatsapp.com".into(),
            id: id.into(),
        };
        assert_eq!(w.uuid().unwrap()[0], 0x01);
        assert!(
            crate::settings::WebSession {
                host: "x".into(),
                id: "zz".into()
            }
            .uuid()
            .is_none()
        );
        // Default: no site keeps a session.
        assert!(crate::settings::Settings::default().web_sessions.is_empty());
    }

    /// 2026-11-26: three voice notes saved, all "unreadable" because the
    /// workflow got their names, not their paths. The host keeps the
    /// absolute paths (a reused identical copy included); only the model's
    /// report is cut to names; a bare name never reaches a workflow.
    #[test]
    fn collected_notes_reach_the_workflow_as_absolute_paths() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("Clone Studio");
        std::fs::create_dir_all(&dir).unwrap();
        let mut saved = Vec::new();
        for i in 1..=3 {
            let p = dir.join(format!("Voice note 2026-01-01 at 14.4{i}.ogg"));
            std::fs::write(&p, format!("OggS {i}")).unwrap();
            saved.push(p.display().to_string());
        }
        // A retry saved one again: the kept copy's path is what is reported.
        let dup = dir.join("Voice note 2026-01-01 at 14.41 (1).ogg");
        std::fs::write(&dup, "OggS 1").unwrap();
        let kept = reuse_identical(&dup);
        assert_eq!(kept.display().to_string(), saved[0]);
        let report = PageReport {
            status: "downloads_saved".into(),
            saved_paths: saved.clone(),
            ..Default::default()
        };
        let paths = absolute_paths(report.saved_paths.clone());
        assert_eq!(paths.len(), 3);
        assert!(paths.iter().all(|p| p.is_absolute() && p.is_file()));
        // The model sees names only.
        let shown = for_model(report);
        assert_eq!(shown.saved_paths[0], "Voice note 2026-01-01 at 14.41.ogg");
        assert!(shown.saved_paths.iter().all(|p| !p.contains('/')));
        // A bare name is refused, never carried.
        assert!(absolute_paths(vec!["Voice note.ogg".into()]).is_empty());
        // Other reports are left as they are.
        let history = PageReport {
            status: "download_history".into(),
            saved_paths: saved.clone(),
            ..Default::default()
        };
        assert_eq!(for_model(history).saved_paths, saved);
    }

    #[test]
    fn a_second_identical_download_reuses_the_first_copy() {
        let d = tempfile::tempdir().unwrap();
        let first = d.path().join("Note.ogg");
        std::fs::write(&first, b"OggS same").unwrap();
        let other = d.path().join("Note (1).ogg");
        std::fs::write(&other, b"OggS different").unwrap();
        let again = d.path().join("Note (2).ogg");
        std::fs::write(&again, b"OggS same").unwrap();
        assert_eq!(reuse_identical(&again), first);
        assert!(!again.exists(), "the new copy goes");
        assert!(other.exists() && first.exists(), "the user's copies stay");
        // A different content is kept as saved.
        let third = d.path().join("Note (3).ogg");
        std::fs::write(&third, b"OggS new").unwrap();
        assert_eq!(reuse_identical(&third), third);
        assert!(third.exists());
        // The first copy of a name is never compared.
        assert_eq!(reuse_identical(&first), first);
    }

    #[test]
    fn a_download_is_used_once_its_last_bytes_are_written() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("note.ogg");
        std::fs::write(&p, b"").unwrap();
        let q = p.clone();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            std::fs::write(&q, vec![1u8; 42_255]).unwrap();
        });
        wait_written(&p, Duration::from_secs(5));
        assert_eq!(std::fs::metadata(&p).unwrap().len(), 42_255);
        writer.join().unwrap();
    }

    #[test]
    fn the_mic_script_is_unarmed_ours_and_keyed_per_view() {
        assert_eq!(MIC_SCRIPT.matches("__CS_MIC_NAME__").count(), 1);
        assert_eq!(MIC_SCRIPT.matches("__CS_MIC_KEY__").count(), 1);
        for banned in [
            "__TAURI",
            "invoke",
            "ipc",
            "fetch(",
            "XMLHttpRequest",
            "WebSocket",
        ] {
            assert!(!MIC_SCRIPT.contains(banned), "{banned}");
        }
        let s = mic_script("__csabc", "k123");
        assert!(s.contains("'__csabc'") && s.contains("'k123'"));
        // Unarmed it hands the request to the platform (which the host
        // denies), and one arming serves one request.
        assert!(MIC_SCRIPT.contains("return Reflect.apply(target, self, args);"));
        assert!(MIC_SCRIPT.contains("armed && !armed.used && audioOnly(args[0])"));
    }

    #[test]
    fn the_new_window_script_exposes_nothing() {
        let s = NEW_WINDOW_SCRIPT.trim();
        assert!(s.contains("(() => {\n  'use strict';"));
        assert!(s.ends_with("})();"));
        for word in [
            "__TAURI",
            "invoke",
            "messageHandlers",
            "ipc",
            "localStorage",
            "fetch(",
        ] {
            assert!(!s.contains(word), "{word}");
        }
    }

    /// No capability grants anything to a remote origin, nor names the
    /// page's webview: the page's commands are refused by Tauri's ACL. And
    /// Tauri's global API object is not injected (`withGlobalTauri`).
    #[test]
    fn no_capability_reaches_a_remote_page() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
        let mut seen = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let cap: serde_json::Value = match path.extension().and_then(|e| e.to_str()) {
                Some("json") => serde_json::from_str(&text).unwrap(),
                other => panic!("{path:?}: capability format {other:?} is not checked here"),
            };
            seen += 1;
            assert!(
                cap.get("remote").is_none(),
                "{path:?} grants a remote origin"
            );
            assert_ne!(cap["local"], false, "{path:?}");
            for key in ["windows", "webviews"] {
                for label in cap[key].as_array().into_iter().flatten() {
                    let l = label.as_str().unwrap();
                    assert!(
                        !l.starts_with(PAGE_LABEL_PREFIX) && !l.contains('*'),
                        "{path:?}: {key} {l}"
                    );
                }
            }
        }
        assert!(seen > 0);
        let conf: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tauri.conf.json"),
            )
            .unwrap(),
        )
        .unwrap();
        assert_ne!(conf["app"]["withGlobalTauri"], true);
        assert!(conf["app"]["security"]["capabilities"].is_null());
        assert!(
            conf["app"]["windows"]
                .as_array()
                .unwrap()
                .iter()
                .all(|w| w.get("label").is_none_or(|l| l == MAIN_LABEL))
        );
    }

    /// A page's life follows what it was opened for: a new clone request
    /// about the same site keeps it ("depuis WhatsApp" for
    /// web.whatsapp.com), another closes it; a user's page hidden behind a
    /// workflow that does not use it comes back on "Revenir à la page".
    #[test]
    fn a_page_is_kept_for_its_site_and_hidden_behind_other_work() {
        assert!(names_site(
            "web.whatsapp.com",
            "je veux cloner depuis WhatsApp"
        ));
        assert!(names_site(
            "web.telegram.org",
            "clone la voix de Paul sur Telegram"
        ));
        assert!(!names_site(
            "web.whatsapp.com",
            "je veux cloner à partir d'un fichier"
        ));
        assert!(!names_site("www.lemonde.fr", "clone la voix du web"));
        let v = PageViews::new(&Settings::default());
        v.open_for_test(Url::parse("https://www.lemonde.fr/").unwrap());
        let first = |v: &PageViews| match v.dto() {
            PageViewDto::Open { stage_first, .. } => stage_first,
            _ => panic!("closed"),
        };
        v.side.store(true, Ordering::SeqCst);
        v.attention.store(true, Ordering::SeqCst);
        assert!(!first(&v), "side by side: a step waits beside the page");
        v.parked.store(true, Ordering::SeqCst);
        assert!(first(&v), "a workflow that does not use it: hidden behind");
        v.page_chosen.store(true, Ordering::SeqCst);
        assert!(!first(&v), "back to the page, by the user's choice");
    }

    /// A task acts on its own tab, shown or not; the bar shows the tab
    /// shown with every tab and the task's badge; without a tab of its own
    /// a task acts on none, never on the tab shown in its place.
    #[tokio::test]
    async fn a_task_acts_on_its_own_tab_whichever_is_shown() {
        let v = PageViews::new(&Settings::default());
        let wa = v.open_for_test(Url::parse("https://web.whatsapp.com/").unwrap());
        let t = TaskTab {
            key: 5,
            task: TabTask::Watching,
        };
        lock(&v.tabs).claim(wa, t.owner()).unwrap();
        let news = v.open_for_test(Url::parse("https://news.example.org/").unwrap());
        assert_eq!(v.front(), Some(news));
        let host = |v: &PageViews| v.page(|s| site_of(&s.url));
        assert_eq!(host(&v).as_deref(), Some("news.example.org"));
        let inside = TASK_TAB.scope(t, async { host(&v) }).await;
        assert_eq!(inside.as_deref(), Some("web.whatsapp.com"));
        let PageViewDto::Open { url, tabs, .. } = v.dto() else {
            panic!("closed")
        };
        assert_eq!(url, "https://news.example.org/");
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].task, Some(TabTask::Watching));
        assert!(!tabs[0].shown && tabs[1].shown);
        // Its tab let go (or closed): it reaches no page at all.
        lock(&v.tabs).release(t.key);
        let none = TASK_TAB.scope(t, async { host(&v) }).await;
        assert_eq!(none, None);
    }

    #[test]
    fn whatsapp_starts_in_one_kept_store_unless_declined() {
        let host = "web.whatsapp.com";
        let url = Url::parse("https://web.whatsapp.com/").unwrap();
        let mut settings = Settings::default();
        assert!(wants_default_session(&url, &[]));
        for other in [
            "http://web.whatsapp.com/",
            "https://web.whatsapp.com:8443/",
            "https://web.whatsapp.com.example.org/",
            "https://discord.com/",
        ] {
            assert!(!wants_default_session(&Url::parse(other).unwrap(), &[]));
        }
        add_default_session(&mut settings, host, "a".repeat(32));
        add_default_session(&mut settings, host, "b".repeat(32));
        assert_eq!(settings.web_sessions.len(), 1);
        assert_eq!(settings.web_sessions[0].id, "a".repeat(32));
        let mut kept = crate::page_session::Kept {
            sessions: settings.web_sessions,
            never: Vec::new(),
        };
        let mut all = kept.clone();
        assert_eq!(kept.take_forgotten(Some(host)).len(), 1);
        assert_eq!(all.take_forgotten(None).len(), 1);
        assert_eq!(kept, all);
        settings.web_sessions = kept.sessions;
        settings.web_sessions_never = kept.never;
        // Forgetting signs out; the site is kept again by default.
        assert!(wants_default_session(&url, &settings.web_sessions_never));
        add_default_session(&mut settings, host, "c".repeat(32));
        assert_eq!(settings.web_sessions.len(), 1);
        // Only an explicit "never" stops the default.
        settings.web_sessions.clear();
        settings.web_sessions_never = vec![host.to_string()];
        assert!(!wants_default_session(&url, &settings.web_sessions_never));
    }

    /// "Stay signed in?" is asked at a sign-in, once per site: not for a
    /// kept site, not after "never", not again after "not this time" in
    /// this session, never where sessions cannot be kept apart.
    #[test]
    fn staying_signed_in_is_asked_once_per_site_at_sign_in() {
        assert!(stay_wanted(Some("sign_in"), true, false, false, false));
        assert!(!stay_wanted(Some("ready"), true, false, false, false));
        assert!(!stay_wanted(Some("loading"), true, false, false, false));
        assert!(!stay_wanted(Some("sign_in"), false, false, false, false));
        assert!(!stay_wanted(Some("sign_in"), true, true, false, false));
        assert!(!stay_wanted(Some("sign_in"), true, false, true, false));
        assert!(!stay_wanted(Some("sign_in"), true, false, false, true));
    }

    /// A question asked at a sign-in and left unanswered waits once the
    /// page has moved on, until it is answered; the one asked now is shown,
    /// not listed twice.
    #[test]
    fn an_unanswered_stay_question_waits_after_the_sign_in() {
        let asked: std::collections::HashSet<String> = [
            "web.example.org".to_string(),
            "chat.example.org".to_string(),
        ]
        .into();
        let none = |_: &str| false;
        assert_eq!(
            stay_questions(None, &asked, none),
            (
                None,
                vec![
                    "chat.example.org".to_string(),
                    "web.example.org".to_string()
                ]
            )
        );
        assert_eq!(
            stay_questions(Some("web.example.org"), &asked, none),
            (
                Some("web.example.org".to_string()),
                vec!["chat.example.org".to_string()]
            )
        );
        let kept = |h: &str| h == "chat.example.org";
        assert_eq!(
            stay_questions(None, &asked, kept).1,
            vec!["web.example.org".to_string()]
        );
    }
}
