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

//! `CLONE_STUDIO_SELFTEST=page` (debug builds): the page view on this
//! platform's webview, driven through this module's parent (`page.rs`) in
//! the running app, as the assistant's tools and the voice message drive
//! it. Written for WebView2, where the macOS probes (`examples/*_probe.rs`,
//! WKWebView through objc) do not run; it runs on macOS too.
//!
//! ```sh
//! CLONE_STUDIO_FIRST_RUN=1 CLONE_STUDIO_SELFTEST=page npm run tauri dev
//! ```
//!
//! It needs the network: the page is `https://example.com` (a public
//! address, since the page's own rule refuses loopback and private ones, so
//! a local fixture server cannot be used), into which the fixtures of
//! `examples/page_fixtures/` are inserted as DOM (the injected scripts and
//! their listeners stay; `document.write` would erase them). Checked: the
//! view's place against the frame the UI reported (Windows: in screen
//! pixels, from the WebView2 controllers), refused navigations (loopback and
//! private, top page and frame), an allowed one, new-window links and
//! `window.open` in place, permission requests denied, an assistant-style
//! download saved by our handler (then deleted from the Downloads folder),
//! inspection, typing into plain, controlled and `beforeinput` fields (and
//! a password field refused), and the virtual microphone: a 440 Hz tone of
//! 2.5 s recorded by the page through `MediaRecorder`, an `AudioWorklet` and
//! a `ScriptProcessor`, decoded there (frequency, length). Nothing plays
//! aloud (the tone reaches no output). Use first-run mode: the download
//! memory it writes is the test data's.

use super::*;
use serde_json::{Value, json};

const APP: &str = include_str!("../examples/page_fixtures/app.html");
const FIELDS: &str = include_str!("../examples/page_fixtures/fields.html");
const MIC: &str = include_str!("../examples/page_fixtures/mic.html");

type Res = Result<(), String>;

/// The frame the test asks for (CSS pixels of the window's content).
const FRAME: FrameDto = FrameDto {
    x: 40.0,
    y: 120.0,
    width: 520.0,
    height: 380.0,
};

fn msg(e: ApiError) -> String {
    e.message
}

fn shown_url(app: &AppHandle) -> Option<Url> {
    views(app).and_then(|v| v.page(|s| s.url.clone()))
}

/// The tab shown's view.
fn front_view(app: &AppHandle) -> Option<tauri::Webview> {
    views(app)
        .and_then(|v| v.front())
        .and_then(|id| app.get_webview(&label(id)))
}

fn loading(app: &AppHandle) -> bool {
    views(app)
        .and_then(|v| v.page(|s| s.loading))
        .unwrap_or(true)
}

fn notice(app: &AppHandle) -> Option<NoticeDto> {
    views(app).and_then(|v| v.page(|s| s.notice.clone()).flatten())
}

fn clear_notice(app: &AppHandle) {
    if let Some(v) = views(app) {
        v.page(|s| s.notice = None);
    }
}

async fn until(what: &str, secs: u64, f: impl Fn() -> bool) -> Res {
    let end = Instant::now() + Duration::from_secs(secs);
    while !f() {
        if Instant::now() >= end {
            return Err(format!("timed out: {what}"));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(())
}

/// The UI reports its own frames (or none while the Conversation tab is not
/// shown): the test's frame is set again where it needs the view.
async fn place(app: &AppHandle) -> Res {
    set_page_frame(app.clone(), Some(FRAME), None)
        .await
        .map_err(|e| e.to_string())
}

async fn eval(app: &AppHandle, js: &str) -> Result<Value, String> {
    if views(app).is_some_and(|v| lock(&v.frame).is_none()) {
        place(app).await?;
    }
    host_eval(app, js.to_string()).await.map_err(msg)
}

async fn controls(app: &AppHandle, args: Value) -> Result<PageReport, String> {
    let v = host_controls(app, args).await.map_err(msg)?;
    serde_json::from_value(v).map_err(|e| e.to_string())
}

/// The view goes to `url` (with a fresh query, so a page already there is
/// loaded again: a new document, new injected scripts) and finishes loading.
async fn goto(app: &AppHandle, url: &str) -> Res {
    let mut u = Url::parse(url).map_err(|e| e.to_string())?;
    let n = cs_server::token::random_hex(4).map_err(|e| e.to_string())?;
    u.set_query(Some(&format!("cs={n}")));
    if let Some(id) = views(app).and_then(|v| v.front()) {
        native::navigate(app, id, &u);
    }
    until(&format!("load of {u}"), 20, || {
        shown_url(app).is_some_and(|s| s == u) && !loading(app)
    })
    .await
}

/// `html` as the page's content: a fragment, so its scripts run and the
/// injected scripts keep their listeners.
async fn insert(app: &AppHandle, html: &str) -> Res {
    let html = serde_json::to_string(html).map_err(|e| e.to_string())?;
    let r = eval(
        app,
        &format!(
            "(() => {{ const f = document.createRange().createContextualFragment({html}); \
             document.body.replaceChildren(f); return true; }})()"
        ),
    )
    .await?;
    (r == json!(true))
        .then_some(())
        .ok_or_else(|| format!("fixture not inserted: {r}"))
}

/// `window.__st` once the page's async check set it.
async fn poll(app: &AppHandle, what: &str) -> Result<Value, String> {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let v = eval(app, "(window.__st === undefined ? null : window.__st)").await?;
        if !v.is_null() {
            return Ok(v);
        }
        if Instant::now() >= end {
            return Err(format!("timed out: {what}"));
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

macro_rules! check {
    ($failed:ident, $name:expr, $e:expr) => {{
        let t = Instant::now();
        match $e.await {
            Ok(()) => log::info!(
                "selftest page: {} ok ({:.1} s)",
                $name,
                t.elapsed().as_secs_f32()
            ),
            Err(e) => {
                log::error!("selftest page: {} FAILED: {e}", $name);
                $failed.push(format!("{}: {e}", $name));
            }
        }
    }};
}

pub(crate) async fn run(app: &AppHandle) -> Res {
    let v = views(app).ok_or("no page views")?;
    if !v.web.load(Ordering::SeqCst) {
        return Err("web access is off (assistant.web)".into());
    }
    open_for_user(app, "https://example.com/")
        .await
        .map_err(msg)?;
    place(app).await?;
    until("first load", 30, || {
        front_view(app).is_some() && !loading(app)
    })
    .await?;
    let mut failed: Vec<String> = Vec::new();
    check!(failed, "placement", placement(app));
    check!(failed, "refused navigations", refused(app));
    check!(
        failed,
        "allowed navigation and new windows",
        new_windows(app)
    );
    check!(failed, "permissions denied", permissions(app));
    begin_turn(app, "selftest-page");
    check!(failed, "inspection", inspection(app));
    check!(failed, "typing", typing(app));
    check!(failed, "download", download(app));
    end_turn(app);
    check!(failed, "virtual microphone", microphone(app));
    check!(failed, "localhost refused", localhost(app));
    close(app).await;
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

// ---------------------------------------------------------------- placement

async fn placement(app: &AppHandle) -> Res {
    place(app).await?;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let frame = views(app).and_then(|v| *lock(&v.frame)).ok_or("no frame")?;
    let window = app.get_window(MAIN_LABEL).ok_or("no main window")?;
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let page = front_view(app).ok_or("no page view")?;
    let main = app.get_webview(MAIN_LABEL).ok_or("no main view")?;
    let (pb, mb) = (
        page.bounds().map_err(|e| e.to_string())?,
        main.bounds().map_err(|e| e.to_string())?,
    );
    log::info!(
        "selftest page: scale {scale}, outer {:?}, inner {:?}, main view {:?}, page view {:?}, frame {frame:?}",
        window.outer_size().ok(),
        window.inner_size().ok(),
        mb,
        pb
    );
    #[cfg(windows)]
    {
        let p = screen_rect(&page).await?;
        let m = screen_rect(&main).await?;
        log::info!("selftest page: on screen: main view {m:?}, page view {p:?}");
        let want = [
            (frame.x * scale).round() as i32,
            (frame.y * scale).round() as i32,
            (frame.width * scale).round() as i32,
            (frame.height * scale).round() as i32,
        ];
        let got = [p.0 - m.0, p.1 - m.1, p.2, p.3];
        if got.iter().zip(want).any(|(g, w)| (g - w).abs() > 1) {
            return Err(format!(
                "the page view sits at {got:?} (physical px from the app's view), the UI asked {want:?}"
            ));
        }
    }
    Ok(())
}

/// A webview's rectangle on the screen (left, top, width, height in
/// physical pixels), from its WebView2 controller: its bounds within its
/// parent window's client area, that area's place on the screen.
#[cfg(windows)]
async fn screen_rect(view: &tauri::Webview) -> Result<(i32, i32, i32, i32), String> {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowInfo, WINDOWINFO};
    let (tx, rx) = tokio::sync::oneshot::channel();
    view.with_webview(move |h| {
        // SAFETY: COM and Win32 reads on the view's own controller and its
        // parent window, on the main thread where `with_webview` runs.
        let r = unsafe {
            (|| -> windows::core::Result<(i32, i32, i32, i32)> {
                let c = h.controller();
                let mut b = RECT::default();
                c.Bounds(&mut b)?;
                let mut parent = HWND::default();
                c.ParentWindow(&mut parent)?;
                let mut info = WINDOWINFO {
                    cbSize: std::mem::size_of::<WINDOWINFO>() as u32,
                    ..Default::default()
                };
                GetWindowInfo(parent, &mut info)?;
                Ok((
                    info.rcClient.left + b.left,
                    info.rcClient.top + b.top,
                    b.right - b.left,
                    b.bottom - b.top,
                ))
            })()
        };
        let _ = tx.send(r.map_err(|e| e.to_string()));
    })
    .map_err(|e| e.to_string())?;
    tokio::time::timeout(Duration::from_secs(3), rx)
        .await
        .map_err(|_| "the view did not answer".to_string())?
        .map_err(|_| "the view went away".to_string())?
}

// ---------------------------------------------------------------- navigation

async fn refused(app: &AppHandle) -> Res {
    goto(app, "https://example.com/").await?;
    for target in ["http://127.0.0.1:9/", "http://192.168.0.1/"] {
        clear_notice(app);
        // Started after the evaluation answered: the navigation's decision
        // may hold the page's script (seen with `localhost`, about 6 s).
        eval(
            app,
            &format!(
                "(() => {{ setTimeout(() => {{ location.href = {}; }}, 0); return true; }})()",
                json!(target)
            ),
        )
        .await
        // `localhost`: WebView2 holds the page (its evaluations too) about
        // 6 s before it asks for the navigation (measured 2026-11-26); the
        // refusal is what counts.
        .or_else(|e| {
            if target.contains("localhost") {
                Ok(Value::Null)
            } else {
                Err(e)
            }
        })?;
        let t = Instant::now();
        until(&format!("refusal of {target}"), 15, || {
            notice(app).is_some_and(|n| n.kind == "blocked")
        })
        .await?;
        log::info!(
            "selftest page: {target} refused after {:.2} s",
            t.elapsed().as_secs_f32()
        );
        tokio::time::sleep(Duration::from_millis(300)).await;
        until("the page after the refusal", 30, || !loading(app)).await?;
        let at = shown_url(app).ok_or("no page")?;
        if at.host_str() != Some("example.com") {
            return Err(format!("the view left for {at} after {target}"));
        }
    }
    // A frame: WebView2 asks only `FrameNavigationStarting` (our guard).
    // https, so mixed-content blocking cannot be what stops it.
    for target in ["https://127.0.0.1:9/frame", "https://10.0.0.1/frame"] {
        // A fresh document: after refused top navigations WebView2 may hold
        // the next evaluation for seconds.
        goto(app, "https://example.com/").await?;
        clear_notice(app);
        eval(
            app,
            &format!(
                "(() => {{ const f = document.createElement('iframe'); f.src = {}; \
                 document.body.append(f); return true; }})()",
                json!(target)
            ),
        )
        .await?;
        until(&format!("frame refusal of {target}"), 15, || {
            notice(app).is_some_and(|n| n.kind == "blocked")
        })
        .await?;
    }
    Ok(())
}

/// `localhost` by name, last: WebView2 delivers its navigation decision
/// late (about 20 s in the runs of 2026-11-26, the view stuck meanwhile,
/// while 127.0.0.1 and private addresses are decided in 0.1 s). What counts
/// is that it is refused and never loads.
async fn localhost(app: &AppHandle) -> Res {
    goto(app, "https://example.com/").await?;
    clear_notice(app);
    let _ = eval(
        app,
        "(() => { setTimeout(() => { location.href = 'http://localhost:9/'; }, 0); return true; })()",
    )
    .await;
    let t = Instant::now();
    until("refusal of localhost", 60, || {
        notice(app).is_some_and(|n| n.kind == "blocked")
    })
    .await?;
    log::info!(
        "selftest page: localhost refused after {:.1} s",
        t.elapsed().as_secs_f32()
    );
    let at = shown_url(app).ok_or("no page")?;
    if at.host_str() != Some("example.com") {
        return Err(format!("the view left for {at}"));
    }
    Ok(())
}

async fn new_windows(app: &AppHandle) -> Res {
    // A plain link, clicked as the assistant clicks.
    goto(app, "https://example.com/").await?;
    insert(
        app,
        "<a id=plain href=\"https://example.org/\">Plain link</a><br>\
         <a id=blank href=\"https://example.org/?blank\" target=\"_blank\">New tab link</a>",
    )
    .await?;
    let r = controls(app, json!({"action": "inspect"})).await?;
    let id = |label: &str| {
        r.elements
            .iter()
            .find(|e| e.label == label)
            .map(|e| e.id.clone())
            .ok_or_else(|| format!("{label} not inspected: {:?}", r.elements))
    };
    let (plain, blank) = (id("Plain link")?, id("New tab link")?);
    let c = controls(app, json!({"action": "click", "target": plain})).await?;
    if c.status != "click_dispatched" {
        return Err(format!("click: {}", c.status));
    }
    until("example.org after a link", 20, || {
        shown_url(app).is_some_and(|u| u.host_str() == Some("example.org")) && !loading(app)
    })
    .await?;
    // `target=_blank`: the same view, no window (a `popup` notice would
    // say the platform's new-window request was reached).
    goto(app, "https://example.com/").await?;
    insert(
        app,
        "<a id=blank href=\"https://example.org/?blank\" target=\"_blank\">New tab link</a>",
    )
    .await?;
    let r = controls(app, json!({"action": "inspect"})).await?;
    let blank = r
        .elements
        .iter()
        .find(|e| e.label == "New tab link")
        .map(|e| e.id.clone())
        .unwrap_or(blank);
    clear_notice(app);
    controls(app, json!({"action": "click", "target": blank})).await?;
    until("example.org after a target=_blank link", 20, || {
        shown_url(app).is_some_and(|u| u.query() == Some("blank")) && !loading(app)
    })
    .await?;
    if notice(app).is_some_and(|n| n.kind == "popup") {
        log::info!("selftest page: target=_blank reached the platform's new-window request");
    }
    if app.webviews().len() > 2 {
        return Err("a window was opened".into());
    }
    // `window.open`.
    goto(app, "https://example.com/").await?;
    eval(
        app,
        "(() => { window.__st = String(window.open('https://example.org/?open')); return true; })()",
    )
    .await?;
    until("example.org after window.open", 20, || {
        shown_url(app).is_some_and(|u| u.query() == Some("open")) && !loading(app)
    })
    .await
}

async fn permissions(app: &AppHandle) -> Res {
    goto(app, "https://example.com/").await?;
    eval(
        app,
        "(() => { const out = {}; const done = () => { if (Object.keys(out).length === 3) window.__st = out; };\n\
         const gum = (k, c) => navigator.mediaDevices.getUserMedia(c)\n\
           .then((s) => { s.getTracks().forEach((t) => t.stop()); out[k] = 'granted'; done(); },\n\
                 (e) => { out[k] = e.name; done(); });\n\
         gum('camera', {video: true}); gum('microphone', {audio: true});\n\
         navigator.geolocation.getCurrentPosition(() => { out.geo = 'granted'; done(); },\n\
           (e) => { out.geo = 'error ' + e.code; done(); }, {timeout: 5000});\n\
         return true; })()",
    )
    .await?;
    let r = poll(app, "permission answers").await?;
    log::info!("selftest page: permissions {r}");
    for k in ["camera", "microphone", "geo"] {
        if r[k].as_str().is_none_or(|s| s == "granted") {
            return Err(format!("{k}: {}", r[k]));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- inspection, typing

async fn inspection(app: &AppHandle) -> Res {
    goto(app, "https://example.com/").await?;
    insert(app, APP).await?;
    let r = observe(app, json!({"action": "inspect"}))
        .await
        .map_err(msg)?;
    log::info!(
        "selftest page: inspected {} elements, {} regions, status {}",
        r.elements.len(),
        r.regions.len(),
        r.status
    );
    if r.elements.len() < 5 || !r.elements.iter().any(|e| e.label.contains("Alice Taylor")) {
        return Err(format!("too little inspected: {:?}", r.elements));
    }
    Ok(())
}

async fn typing(app: &AppHandle) -> Res {
    goto(app, "https://example.com/").await?;
    insert(app, FIELDS).await?;
    let r = observe(app, json!({"action": "inspect"}))
        .await
        .map_err(msg)?;
    let id = |label: &str| {
        r.elements
            .iter()
            .find(|e| e.label == label)
            .map(|e| e.id.clone())
            .ok_or_else(|| format!("no field {label}: {:?}", r.elements))
    };
    for (field, key) in [
        ("Plain", "plain"),
        ("Controlled", "controlled"),
        ("Editor", "editor"),
    ] {
        let t = type_text(app, &id(field)?, "Bonjour 42")
            .await
            .map_err(msg)?;
        // The page's model (what it would send), read by the test only.
        let model = eval(app, &format!("window.__model.{key}")).await?;
        log::info!(
            "selftest page: typed into {field}: {}, model {model}",
            t.status
        );
        if t.status != "typed" || model != json!("Bonjour 42") {
            return Err(format!("{field}: {} / {model}", t.status));
        }
    }
    match type_text(app, &id("Password")?, "secret").await {
        Err(e) if e.code == cs_server::ErrorCode::Forbidden => Ok(()),
        other => Err(format!("the password field was not refused: {other:?}")),
    }
}

// ---------------------------------------------------------------- download

async fn download(app: &AppHandle) -> Res {
    goto(app, "https://example.com/").await?;
    let name = format!(
        "clone-studio-selftest-{}.txt",
        cs_server::token::random_hex(4).map_err(|e| e.to_string())?
    );
    insert(
        app,
        &format!(
            "<a id=dl download=\"{name}\">Get the file</a>\
             <script>document.getElementById('dl').href = URL.createObjectURL(\
             new Blob(['Clone Studio self-test\\n'], {{type: 'text/plain'}}));</script>"
        ),
    )
    .await?;
    let r = observe(app, json!({"action": "inspect"}))
        .await
        .map_err(msg)?;
    let id = r
        .elements
        .iter()
        .find(|e| e.label == "Get the file")
        .map(|e| e.id.clone())
        .ok_or_else(|| format!("no link: {:?}", r.elements))?;
    let d = observe(app, json!({"action": "download", "target": id}))
        .await
        .map_err(msg)?;
    log::info!("selftest page: download {} {:?}", d.status, d.saved_paths);
    let folder = app
        .path()
        .download_dir()
        .map_err(|e| e.to_string())?
        .join("Clone Studio");
    let path = folder.join(&name);
    let body = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()));
    let _ = std::fs::remove_file(&path);
    // The folder only if this test made it.
    let _ = std::fs::remove_dir(&folder);
    if d.status != "download_saved" {
        return Err(d.status);
    }
    (body? == "Clone Studio self-test\n")
        .then_some(())
        .ok_or_else(|| "the saved file differs".into())
}

// ---------------------------------------------------------------- microphone

async fn microphone(app: &AppHandle) -> Res {
    use base64::Engine as _;
    goto(app, "https://example.com/").await?;
    insert(app, MIC).await?;
    const RATE: u32 = 48_000;
    const SECS: f64 = 2.5;
    let n = (f64::from(RATE) * SECS) as usize;
    let pcm: Vec<i16> = (0..n)
        .map(|i| {
            let t = i as f64 / f64::from(RATE);
            ((2.0 * std::f64::consts::PI * 440.0 * t).sin() * 0.3 * 32767.0) as i16
        })
        .collect();
    let armed = mic_call(
        app,
        json!({"op": "arm", "rate": RATE, "samples": n, "timeout_secs": 60}),
    )
    .await
    .map_err(msg)?;
    log::info!("selftest page: mic armed {armed}");
    if armed["ok"] != json!(true) {
        return Err(format!("arm: {armed}"));
    }
    for (k, chunk) in pcm.chunks(96_000).enumerate() {
        let bytes: Vec<u8> = chunk.iter().flat_map(|s| s.to_le_bytes()).collect();
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        let r = mic_call(app, json!({"op": "chunk", "at": k * 96_000, "b64": b64}))
            .await
            .map_err(msg)?;
        if r["ok"] != json!(true) {
            return Err(format!("chunk {k}: {r}"));
        }
    }
    eval(
        app,
        "(() => { document.getElementById('rec').click(); return true; })()",
    )
    .await?;
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let s = mic_call(app, json!({"op": "status"})).await.map_err(msg)?;
        if s["ended"] == json!(true) {
            log::info!("selftest page: mic status {s}");
            break;
        }
        if Instant::now() >= end {
            let r = eval(app, "window.__r").await?;
            return Err(format!("the speech did not end: {s}, page {r}"));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    tokio::time::sleep(Duration::from_millis(600)).await;
    eval(
        app,
        "(() => { const b = document.querySelector('[aria-label=Send]'); if (b) b.click(); return !!b; })()",
    )
    .await?;
    let end = Instant::now() + Duration::from_secs(10);
    let r = loop {
        let r = eval(app, "window.__r").await?;
        if r["done"] == json!(true) {
            break r;
        }
        if Instant::now() >= end {
            return Err(format!("the page did not finish: {r}"));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    let _ = mic_call(app, json!({"op": "disarm"})).await;
    log::info!("selftest page: mic page {r}");
    for k in ["recorded", "worklet", "processor"] {
        let hz = r[k]["hz"].as_f64().unwrap_or(0.0);
        let voiced = r[k]["voiced_secs"].as_f64().unwrap_or(0.0);
        if !(430.0..=450.0).contains(&hz) || !(2.3..=2.7).contains(&voiced) {
            return Err(format!(
                "{k}: {} Hz over {} s voiced ({})",
                hz, voiced, r[k]
            ));
        }
    }
    Ok(())
}
