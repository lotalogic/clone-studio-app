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

//! A real WKWebView, configured like the page view (`src/page.rs`), driven
//! by script, to diagnose how web pages behave in it without the app and
//! without showing anything: the window is never visible nor activated
//! (WebKit loads, lays out and runs scripts in a hidden window; `--offscreen`
//! places it off-screen at zero alpha instead, in case a future WebKit
//! stops doing so). macOS only; needs the network and a login session.
//!
//! It loads a page (Google News by default; accepts Google's consent page by
//! script), then for each method in `--methods` activates a different
//! article link (`a[href*="read/"]`) and prints: the page's event trail
//! (capture at `window`, bubble at `document`, bubble at `window` after the
//! app's script), `window.open` calls, invokes reaching the fake Tauri
//! bridge, the native callbacks (navigation, new window, page load) and
//! where the view ended, then goes back (`history.back()`) and reports
//! `pageshow`. Methods: `native` (mouse down/up posted to the WKWebView: a
//! trusted click, as the user's), `js` (`element.click()`, untrusted),
//! `events` (dispatched pointer and mouse events, as `control_page`).
//!
//! ```sh
//! R=$(ls -d ~/.cargo/registry/src/*/ | head -1)
//! cargo run -p clone-studio --example webview_probe -- \
//!   --plugin-script=$R/tauri-plugin-dialog-2.8.4/src/init-iife.js
//! ```
//!
//! Options: `--no-script` (without `page_new_window.js`: the platform's
//! path alone), `--plugin-script=FILE` (repeatable: a Tauri plugin's
//! `init-iife.js`, prepended like Tauri does for every webview, behind a fake
//! `__TAURI_INTERNALS__.invoke` that rejects as Tauri's ACL does for a remote
//! page), `--methods=native,js,events`, `--url=…`, `--offscreen`.
//! Google may answer automated clicks with its "sorry" (captcha) page after
//! a few runs: that is still a navigation, so it still says what happened.
//!
//! `--webcrypto` instead serves a local fixture on 127.0.0.1 that does what
//! a messenger does with its device keys (a non-extractable ECDSA key pair
//! stored in IndexedDB, read back, sign, verify), with the app's master key
//! attached to the view exactly as `page.rs` does (`src/page_webcrypto.rs`),
//! or without it (`--no-key`: WebKit's keychain path). Run it under the
//! keychain guard, which counts WebKit's master-key keychain calls and
//! answers them itself (the real keychain is never touched; `--no-key`
//! refuses to run without it):
//!
//! ```sh
//! clang -dynamiclib -framework Security -framework CoreFoundation \
//!   src-tauri/examples/keychain_guard.c -o target/keychain_guard.dylib
//! cargo build -p clone-studio --example webview_probe
//! DYLD_INSERT_LIBRARIES=target/keychain_guard.dylib \
//!   target/debug/examples/webview_probe --webcrypto [--no-key]
//! ```

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("webview_probe: macOS only");
}

#[cfg(target_os = "macos")]
fn main() {
    probe::main();
}

// The app's own module, the same code the page view runs.
#[cfg(target_os = "macos")]
#[path = "../src/page_webcrypto.rs"]
mod page_webcrypto;

#[cfg(target_os = "macos")]
mod probe {
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use serde_json::Value;
    use tao::event::Event;
    use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
    use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS, WindowExtMacOS};
    use tao::window::WindowBuilder;
    use wry::{NewWindowResponse, PageLoadEvent, WebViewBuilder, WebViewExtMacOS};

    use super::page_webcrypto;

    const PAGE_SCRIPT: &str = include_str!("../src/page_new_window.js");

    enum Ue {
        Eval(String, Sender<String>),
        Click(f64, f64, Sender<String>),
        Navigate(String),
        AttachKey,
        Insert(String, Sender<String>),
        Quit,
    }

    /// The probe's own recorder (main frame, after the app's script).
    const RECORDER: &str = r#"(() => {
  const H = window.__probe = {events: [], opens: [], pageshows: [], ours: false};
  const orig = window.open;
  H.ours = !/\[native code\]/.test(Function.prototype.toString.call(orig));
  window.open = function (...a) {
    H.opens.push(['call', ...a.map((x) => String(x).slice(0, 90))]);
    const r = orig.apply(this, a);
    H.opens.push(['returned', r === null ? 'null' : typeof r]);
    return r;
  };
  const link = (e) => {
    const a = (e.composedPath ? e.composedPath() : []).find((n) => n && n.tagName === 'A');
    return a ? (a.getAttribute('href') || '').slice(0, 40) + ' target=' + a.getAttribute('target') : null;
  };
  for (const type of ['pointerdown', 'mousedown', 'mouseup', 'click', 'auxclick']) {
    window.addEventListener(type, (e) => H.events.push([type, 'window-capture', e.defaultPrevented, e.isTrusted, link(e)]), true);
  }
  document.addEventListener('click', (e) => H.events.push(['click', 'document-bubble', e.defaultPrevented]), false);
  window.addEventListener('click', (e) => H.events.push(['click', 'window-bubble-last', e.defaultPrevented]), false);
  window.addEventListener('pageshow', (e) => H.pageshows.push(e.persisted));
})();"#;

    const FAKE_TAURI: &str = "window.__TAURI_INTERNALS__ = {invoke: (c) => { \
        (window.__probeInvokes ||= []).push(c); return Promise.reject('not allowed'); }};";

    const PICK: &str = r#"JSON.stringify((() => {
  const all = [...document.querySelectorAll('a[href*="read/"]')];
  const vis = all.filter((a) => { const r = a.getBoundingClientRect(); return r.width > 20 && r.height > 8 && a.textContent.trim().length > 10; });
  const a = vis[__K__];
  if (!a) return {count: all.length, visible: vis.length};
  a.scrollIntoView({block: 'center'});
  const r = a.getBoundingClientRect();
  window.__probePick = a;
  __probe.events = []; __probe.opens = []; window.__probeInvokes = [];
  const x = r.x + Math.min(30, r.width / 2), y = r.y + r.height / 2;
  const hit = document.elementFromPoint(x, y);
  const jsaction = [];
  for (let n = a; n && jsaction.length < 3; n = n.parentElement) if (n.getAttribute('jsaction')) jsaction.push(n.tagName + ':' + n.getAttribute('jsaction').slice(0, 50));
  return {count: all.length, visible: vis.length, href: a.getAttribute('href').slice(0, 40), target: a.getAttribute('target'),
    jsaction, x, y, hit: hit && hit.tagName + '.' + hit.className + ' target=' + hit.getAttribute('target'), oursInstalled: __probe.ours};
})())"#;

    const DISPATCH: &str = r#"JSON.stringify((() => { const a = window.__probePick; const r = a.getBoundingClientRect();
  const o = {bubbles: true, cancelable: true, composed: true, view: window, clientX: r.x + 5, clientY: r.y + 5, button: 0};
  for (const t of ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click']) a.dispatchEvent(t.startsWith('pointer') ? new PointerEvent(t, o) : new MouseEvent(t, o));
  return 'dispatched'; })())"#;

    /// A messenger's device keys: non-extractable, kept in IndexedDB.
    const WEBCRYPTO_FIXTURE: &str = r#"<!doctype html><meta charset=utf-8><title>webcrypto</title><script>
(async () => {
  const R = window.__wc = {done: false, steps: []};
  const req = (r) => new Promise((ok, ko) => { r.onsuccess = () => ok(r.result); r.onerror = () => ko(r.error); });
  try {
    await new Promise((ok) => setTimeout(ok, 500));
    const kp = await crypto.subtle.generateKey({name: 'ECDSA', namedCurve: 'P-256'}, false, ['sign', 'verify']);
    R.steps.push('generated');
    const open = indexedDB.open('probe', 1);
    open.onupgradeneeded = () => open.result.createObjectStore('keys');
    const db = await req(open);
    await new Promise((ok, ko) => {
      const t = db.transaction('keys', 'readwrite');
      t.objectStore('keys').put(kp, 'device');
      t.oncomplete = ok; t.onerror = () => ko(t.error); t.onabort = () => ko(t.error);
    });
    R.steps.push('stored');
    const back = await req(db.transaction('keys').objectStore('keys').get('device'));
    R.steps.push('read back, extractable=' + back.privateKey.extractable);
    const data = new TextEncoder().encode('hello');
    const sig = await crypto.subtle.sign({name: 'ECDSA', hash: 'SHA-256'}, back.privateKey, data);
    R.ok = await crypto.subtle.verify({name: 'ECDSA', hash: 'SHA-256'}, back.publicKey, sig, data);
    R.steps.push('verified=' + R.ok);
  } catch (e) { R.error = e && (e.name + ': ' + e.message); }
  R.done = true;
})();
</script>"#;

    /// Serves `html` for every request on a free loopback port.
    fn serve(html: &'static str) -> String {
        serve_pages(vec![("", html)])
    }

    /// Serves each page at its path (the first one for any other path).
    fn serve_pages(pages: Vec<(&'static str, &'static str)>) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut buf = [0u8; 4096];
                let mut got = Vec::new();
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => got.extend_from_slice(&buf[..n]),
                    }
                }
                let line = String::from_utf8_lossy(&got);
                let path = line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .trim_start_matches('/')
                    .split('?')
                    .next()
                    .unwrap_or("")
                    .to_string();
                let html = pages
                    .iter()
                    .find(|(p, _)| *p == path)
                    .unwrap_or(&pages[0])
                    .1;
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    html.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(html.as_bytes());
            }
        });
        format!("http://127.0.0.1:{port}/")
    }

    /// The keychain guard's call counter, when it is loaded.
    fn guard_calls() -> Option<i32> {
        unsafe extern "C" {
            fn dlsym(
                handle: *mut std::ffi::c_void,
                symbol: *const std::ffi::c_char,
            ) -> *mut std::ffi::c_void;
        }
        // RTLD_DEFAULT on macOS.
        let handle = -2isize as *mut std::ffi::c_void;
        // SAFETY: a NUL-terminated name; the symbol, when found, is the
        // guard's `int` counter, read on this thread while WebKit may write
        // it on the main thread (a racy read of a diagnostic counter).
        unsafe {
            let p = dlsym(handle, c"cs_keychain_guard_calls".as_ptr());
            (!p.is_null()).then(|| std::ptr::read_volatile(p.cast::<i32>()))
        }
    }

    /// `--pages`: the page tools' script on local fixtures (`examples/
    /// page_fixtures/`), the decisions made by the app's own Rust
    /// (`cs_server::page_sense`).
    mod pages {
        use super::*;

        pub const FIXTURES: [(&str, &str); 9] = [
            ("qr", include_str!("page_fixtures/qr.html")),
            ("login", include_str!("page_fixtures/login.html")),
            ("app", include_str!("page_fixtures/app.html")),
            ("notice", include_str!("page_fixtures/app.html")),
            ("cookies", include_str!("page_fixtures/cookies.html")),
            ("terms", include_str!("page_fixtures/terms.html")),
            ("news", include_str!("page_fixtures/news.html")),
            ("fields", include_str!("page_fixtures/fields.html")),
            ("single", include_str!("page_fixtures/single.html")),
        ];
        const CONTROLS: &str = include_str!("../src/page_controls.js");

        fn call(p: &EventLoopProxy<Ue>, args: Value) -> Value {
            eval(p, &format!("JSON.stringify({CONTROLS}({args}))"))
        }

        fn goto(p: &EventLoopProxy<Ue>, url: &str) {
            let _ = p.send_event(Ue::Navigate(url.to_string()));
            // The new document, not the old one still complete.
            let until = Instant::now() + Duration::from_secs(10);
            while Instant::now() < until
                && eval(p, "JSON.stringify(location.href)").as_str() != Some(url)
            {
                std::thread::sleep(Duration::from_millis(100));
            }
            wait_ready(p, 10);
        }

        /// The app's settle: the facts unchanged for 0.5 s, 4 s at most.
        fn settle(p: &EventLoopProxy<Ue>) -> (cs_server::page_sense::PageStateHint, f64) {
            let start = Instant::now();
            let facts = |p: &EventLoopProxy<Ue>| {
                call(p, serde_json::json!({"action": "assess"}))["assess"].clone()
            };
            let mut last = facts(p);
            let mut since = Instant::now();
            while start.elapsed() < Duration::from_secs(4)
                && since.elapsed() < Duration::from_millis(500)
            {
                std::thread::sleep(Duration::from_millis(200));
                let now = facts(p);
                if now != last {
                    since = Instant::now();
                }
                last = now;
            }
            let e: cs_server::page_sense::PageEvidence =
                serde_json::from_value(last).unwrap_or_default();
            (
                cs_server::page_sense::assess(&e),
                start.elapsed().as_secs_f64(),
            )
        }

        fn check(ok: &mut bool, what: &str, pass: bool, detail: impl std::fmt::Display) {
            println!("{} {what}: {detail}", if pass { "ok  " } else { "FAIL" });
            *ok &= pass;
        }

        pub fn run(p: EventLoopProxy<Ue>, base: String) {
            use cs_server::page_sense::{DialogKind, PageStateKind, rank, single_match};
            let mut ok = true;
            wait_ready(&p, 10);
            for (path, want, kind) in [
                ("qr", PageStateKind::SignIn, None),
                ("login", PageStateKind::SignIn, None),
                ("app", PageStateKind::Ready, None),
                (
                    "notice",
                    PageStateKind::BlockedByDialog,
                    Some(DialogKind::Notice),
                ),
                (
                    "cookies",
                    PageStateKind::BlockedByDialog,
                    Some(DialogKind::Choice),
                ),
                (
                    "terms",
                    PageStateKind::BlockedByDialog,
                    Some(DialogKind::Choice),
                ),
                // One pane at a time: the conversation laid over the list
                // is the page's main content, no dialog.
                ("single", PageStateKind::Ready, None),
                // A floating layer that leaves the composer free.
                ("single?banner", PageStateKind::Ready, None),
                // The same layer over the composer stops it.
                (
                    "single?cover",
                    PageStateKind::BlockedByDialog,
                    Some(DialogKind::Choice),
                ),
                ("news", PageStateKind::Ready, None),
            ] {
                goto(&p, &format!("{base}{path}"));
                let (h, secs) = settle(&p);
                if std::env::var_os("PROBE_DEBUG").is_some() {
                    println!(
                        "debug {path}: {}",
                        eval(
                            &p,
                            &format!(
                                "(() => {{ try {{ return JSON.stringify({CONTROLS}({{action: 'assess'}}).assess.dialog || 'none'); }} catch (e) {{ return JSON.stringify(String(e) + ' ' + e.stack); }} }})()"
                            )
                        )
                    );
                }
                let got_kind = h.dialog.as_ref().map(|d| d.kind.clone());
                check(
                    &mut ok,
                    &format!("state of /{path}"),
                    h.state == want && got_kind == kind,
                    format!(
                        "{} {:?} after {secs:.1} s, {}",
                        h.state.as_str(),
                        h.reason,
                        serde_json::to_string(&h.dialog).unwrap_or_default()
                    ),
                );
                if path == "cookies" {
                    let d = h.dialog.as_ref();
                    let refuses: Vec<_> = d
                        .map(|d| {
                            d.buttons
                                .iter()
                                .filter(|b| b.refuses)
                                .map(|b| b.label.clone())
                                .collect()
                        })
                        .unwrap_or_default();
                    check(
                        &mut ok,
                        "cookie refusal flagged",
                        refuses == ["Reject all"],
                        format!("{refuses:?}"),
                    );
                }
                if path == "notice" {
                    // The model's run: click the dismiss button, settle again.
                    let id = h
                        .dialog
                        .as_ref()
                        .and_then(|d| d.buttons.iter().find(|b| b.dismiss))
                        .map(|b| b.id.clone())
                        .unwrap_or_default();
                    let r = call(&p, serde_json::json!({"action": "click", "target": id}));
                    let (after, _) = settle(&p);
                    check(
                        &mut ok,
                        "notice dismissed, page ready",
                        r["status"] == "click_dispatched" && after.state == PageStateKind::Ready,
                        format!("{} -> {}", r["status"], after.state.as_str()),
                    );
                }
            }

            // Find, ids, open_item and audio on the two-pane app.
            goto(&p, &format!("{base}app"));
            let first = call(&p, serde_json::json!({"action": "inspect"}));
            let alice_id = first["elements"]
                .as_array()
                .and_then(|e| {
                    e.iter().find(|x| {
                        x["label"]
                            .as_str()
                            .is_some_and(|l| l.starts_with("Alice Taylor"))
                    })
                })
                .map(|x| x["id"].clone())
                .unwrap_or_default();
            let audio = call(
                &p,
                serde_json::json!({"action": "inspect", "kind": "audio", "min_secs": 3}),
            );
            check(
                &mut ok,
                "no audio while only the list shows",
                audio["durations_found"] == serde_json::json!([]),
                &audio["durations_found"],
            );
            let note = cs_server::page::clone_lengths_note(&[], Some(3.0));
            check(
                &mut ok,
                "audio note says to open the discussion",
                note.contains("open it first"),
                "",
            );
            let found = call(&p, serde_json::json!({"action": "find"}));
            let items: Vec<cs_server::page_sense::FindItem> =
                serde_json::from_value(found["items"].clone()).unwrap_or_default();
            let total = found["regions"][0]["total"].clone();
            check(
                &mut ok,
                "list rendered of total",
                total == 158,
                format!("{} items, total {total}", items.len()),
            );
            for (said, want) in [
                ("Halice Tailor", Some("Alice Taylor")),
                ("Tailer", Some("Alice Taylor")),
                ("Alice", None),
                ("Zoé Dupont", None),
            ] {
                let c = rank(said, &items);
                let one = single_match(&c).map(|c| c.label.clone());
                check(
                    &mut ok,
                    &format!("find {said:?}"),
                    one.as_deref() == want,
                    format!(
                        "{:?}",
                        c.iter().map(|c| (&c.label, c.band)).collect::<Vec<_>>()
                    ),
                );
            }
            // An id of the first inspection still clicks after others.
            let r = call(
                &p,
                serde_json::json!({"action": "click", "target": alice_id}),
            );
            check(
                &mut ok,
                "id from the first inspection clicks",
                r["status"] == "click_dispatched",
                &r["status"],
            );
            let (h, _) = settle(&p);
            let audio = call(
                &p,
                serde_json::json!({"action": "inspect", "kind": "audio", "min_secs": 3}),
            );
            let lens: Vec<f64> = audio["durations_found"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_f64).collect())
                .unwrap_or_default();
            check(
                &mut ok,
                "opened discussion: audio lengths",
                lens == [31.0, 2.0, 12.0],
                format!("{} {}", h.state.as_str(), audio["durations_found"]),
            );
            // Open already: the row (selected, and named by the header) wins
            // over the message menu that carries the name too.
            let again = call(&p, serde_json::json!({"action": "find"}));
            let items: Vec<cs_server::page_sense::FindItem> =
                serde_json::from_value(again["items"].clone()).unwrap_or_default();
            let c = rank("Alice Tayler", &items);
            let one = single_match(&c);
            check(
                &mut ok,
                "open conversation: one row, already open",
                one.is_some_and(|o| o.row && o.selected) && again["open_title"] == "Alice Taylor",
                format!(
                    "{:?} header {}",
                    c.iter()
                        .map(|c| (&c.label, c.band, c.row, c.selected))
                        .collect::<Vec<_>>(),
                    again["open_title"]
                ),
            );
            // The compose area: the record control and the header found
            // without ids.
            let comp = call(&p, serde_json::json!({"action": "find_compose"}));
            check(
                &mut ok,
                "record control and header found",
                comp["status"] == "found_compose" && comp["chat"].is_string(),
                format!("{} candidates {}", comp["status"], comp["candidates"]),
            );
            // Stale only when detached.
            let ids = call(&p, serde_json::json!({"action": "inspect"}));
            let gone = ids["elements"]
                .as_array()
                .and_then(|e| e.iter().find(|x| x["label"] == "Remove me"))
                .map(|x| x["id"].clone())
                .unwrap_or_default();
            let _ = eval(
                &p,
                "JSON.stringify((document.getElementById('removable').remove(), 1))",
            );
            let r = call(&p, serde_json::json!({"action": "click", "target": gone}));
            check(
                &mut ok,
                "detached element is stale",
                r["status"] == "stale_target",
                &r["status"],
            );

            // Typing: three kinds of fields, a password refused.
            goto(&p, &format!("{base}fields"));
            let els = call(
                &p,
                serde_json::json!({"action": "inspect", "selector": "input,[contenteditable]"}),
            );
            let id_of = |label: &str| {
                els["elements"]
                    .as_array()
                    .and_then(|e| e.iter().find(|x| x["label"] == label))
                    .map(|x| x["id"].clone())
                    .unwrap_or_default()
            };
            for (label, field) in [
                ("Plain", "plain"),
                ("Controlled", "controlled"),
                ("Editor", "editor"),
            ] {
                let f = call(
                    &p,
                    serde_json::json!({"action": "focus_field", "target": id_of(label)}),
                );
                let (tx, rx) = channel();
                let _ = p.send_event(Ue::Insert("Alice".into(), tx));
                let native = rx.recv_timeout(Duration::from_secs(3)).unwrap_or_default();
                std::thread::sleep(Duration::from_millis(300));
                let c = call(&p, serde_json::json!({"action": "typed_check"}));
                let model = eval(&p, &format!("JSON.stringify(window.__model.{field})"));
                check(
                    &mut ok,
                    &format!("type into {label} (native insertText)"),
                    f["status"] == "focused" && c["status"] == "typed" && model == "Alice",
                    format!(
                        "focus {}, native {native}, check {}, the page's model {model}",
                        f["status"], c["status"]
                    ),
                );
            }
            // The fallback alone (Windows, or a native input that did not
            // arrive): reported, not required.
            let _ = eval(
                &p,
                "JSON.stringify((__model.plain = '', __model.controlled = '', __model.editor = '', document.getElementById('editor').textContent = '', document.getElementById('plain').value = '', 1))",
            );
            let _ = eval(
                &p,
                "JSON.stringify((document.getElementById('controlled').value = '', 1))",
            );
            for (label, field) in [
                ("Plain", "plain"),
                ("Controlled", "controlled"),
                ("Editor", "editor"),
            ] {
                let _ = call(
                    &p,
                    serde_json::json!({"action": "focus_field", "target": id_of(label)}),
                );
                let _ = call(
                    &p,
                    serde_json::json!({"action": "type_fallback", "text": "Paul"}),
                );
                std::thread::sleep(Duration::from_millis(200));
                let model = eval(&p, &format!("JSON.stringify(window.__model.{field})"));
                println!("info fallback (execCommand) into {label}: the page's model {model}");
            }
            let f = call(
                &p,
                serde_json::json!({"action": "focus_field", "target": id_of("Password")}),
            );
            check(
                &mut ok,
                "password field refused",
                f["status"] == "refused_sensitive",
                &f["status"],
            );
            println!("{}", if ok { "PASS" } else { "FAIL" });
            let _ = p.send_event(Ue::Quit);
        }
    }

    fn webcrypto(p: EventLoopProxy<Ue>, attach: bool) {
        println!("== webcrypto, app master key attached: {attach}");
        if attach {
            // As the app: posted to the main thread once the view exists.
            let _ = p.send_event(Ue::AttachKey);
        }
        println!("ready: {}", wait_ready(&p, 20));
        let until = Instant::now() + Duration::from_secs(15);
        let result = loop {
            let v = eval(&p, "JSON.stringify(window.__wc || null)");
            if v["done"] == true || Instant::now() > until {
                break v;
            }
            std::thread::sleep(Duration::from_millis(200));
        };
        println!("page: {result}");
        let calls = guard_calls();
        match calls {
            Some(n) => println!("keychain calls for the WebCrypto master key: {n}"),
            None => println!("keychain guard not loaded: keychain calls not observed"),
        }
        let pass = result["ok"] == true && (!attach || calls.is_none_or(|n| n == 0));
        println!("{}", if pass { "PASS" } else { "FAIL" });
        let _ = p.send_event(Ue::Quit);
    }

    fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
        args.iter().find_map(|a| a.strip_prefix(name))
    }

    pub fn main() {
        let args: Vec<String> = std::env::args().collect();
        let with_script = !args.iter().any(|a| a == "--no-script");
        let offscreen = args.iter().any(|a| a == "--offscreen");
        let methods: Vec<String> = arg(&args, "--methods=")
            .unwrap_or("native,native,js,events")
            .split(',')
            .map(str::to_string)
            .collect();
        let crypto_mode = args.iter().any(|a| a == "--webcrypto");
        let pages_mode = args.iter().any(|a| a == "--pages");
        let attach_key = !args.iter().any(|a| a == "--no-key");
        if crypto_mode && !attach_key && guard_calls().is_none() {
            eprintln!(
                "webview_probe: --no-key reaches WebKit's keychain path; run it under \
                 DYLD_INSERT_LIBRARIES=keychain_guard.dylib (see the header)"
            );
            std::process::exit(2);
        }
        let url = if pages_mode {
            serve_pages(pages::FIXTURES.to_vec())
        } else if crypto_mode {
            serve(WEBCRYPTO_FIXTURE)
        } else {
            arg(&args, "--url=")
                .unwrap_or("https://news.google.com/home?hl=fr&gl=FR&ceid=FR:fr")
                .to_string()
        };
        let plugins: Vec<String> = args
            .iter()
            .filter_map(|a| a.strip_prefix("--plugin-script="))
            .map(|f| std::fs::read_to_string(f).expect("plugin script"))
            .collect();

        let mut el = EventLoopBuilder::<Ue>::with_user_event().build();
        // No Dock icon, never brought to the front.
        el.set_activation_policy(ActivationPolicy::Prohibited);
        el.set_activate_ignoring_other_apps(false);
        let wb = WindowBuilder::new()
            .with_title("webview_probe")
            .with_inner_size(tao::dpi::LogicalSize::new(1280.0, 900.0))
            .with_focused(false);
        let wb = if offscreen {
            wb.with_position(tao::dpi::LogicalPosition::new(-6000.0, -6000.0))
                .with_visible(true)
        } else {
            wb.with_visible(false)
        };
        let window = wb.build(&el).expect("window");
        if offscreen {
            let w = window.ns_window() as *mut objc2_app_kit::NSWindow;
            // A live NSWindow owned by tao, on the main thread.
            unsafe { (*w).setAlphaValue(0.0) };
        }

        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let proxy: EventLoopProxy<Ue> = el.create_proxy();
        let (l1, l2, l3, p2) = (log.clone(), log.clone(), log.clone(), proxy.clone());
        let mut b = WebViewBuilder::new().with_incognito(true).with_url(&url);
        if !plugins.is_empty() {
            b = b.with_initialization_script_for_main_only(FAKE_TAURI, true);
            for p in plugins {
                b = b.with_initialization_script_for_main_only(p, true);
            }
        }
        if with_script {
            b = b.with_initialization_script_for_main_only(PAGE_SCRIPT, false);
        }
        let webview = b
            .with_initialization_script_for_main_only(RECORDER, true)
            .with_navigation_handler(move |u| {
                push(&l1, format!("navigation {}", short(&u)));
                true
            })
            .with_new_window_req_handler(move |u, _| {
                push(&l2, format!("new_window {}", short(&u)));
                // As the app: no window, the same view.
                if !u.is_empty() && u != "about:blank" {
                    let _ = p2.send_event(Ue::Navigate(u));
                }
                NewWindowResponse::Deny
            })
            .with_on_page_load_handler(move |e, u| {
                let what = match e {
                    PageLoadEvent::Started => "load started",
                    PageLoadEvent::Finished => "load finished",
                };
                push(&l3, format!("{what} {}", short(&u)));
            })
            .build(&window)
            .expect("webview");

        let ctl = log.clone();
        if pages_mode {
            let base = url.clone();
            std::thread::spawn(move || pages::run(proxy, base));
        } else if crypto_mode {
            std::thread::spawn(move || webcrypto(proxy, attach_key));
        } else {
            std::thread::spawn(move || control(proxy, ctl, methods, with_script));
        }

        el.run(move |event, _, flow| {
            *flow = ControlFlow::Wait;
            match event {
                Event::UserEvent(Ue::Eval(js, tx)) => {
                    let tx = Mutex::new(tx);
                    let _ = webview.evaluate_script_with_callback(&js, move |r| {
                        if let Ok(tx) = tx.lock() {
                            let _ = tx.send(r);
                        }
                    });
                }
                Event::UserEvent(Ue::Navigate(u)) => {
                    let _ = webview.load_url(&u);
                }
                Event::UserEvent(Ue::Click(x, y, tx)) => {
                    let _ = tx.send(native_click(&webview, x, y));
                }
                Event::UserEvent(Ue::Insert(text, tx)) => {
                    // As the app's `native_insert_text`.
                    use objc2::msg_send;
                    use objc2_app_kit::NSView;
                    let wk = webview.webview();
                    let view: &NSView = &wk;
                    let ok = view.window().is_some_and(|w| {
                        w.makeFirstResponder(Some(view));
                        let s = objc2_foundation::NSString::from_str(&text);
                        unsafe {
                            let _: () = msg_send![view, insertText: &*s];
                        }
                        true
                    });
                    let _ = tx.send(ok.to_string());
                }
                Event::UserEvent(Ue::AttachKey) => {
                    let wk = webview.webview();
                    // SAFETY: wry's live WKWebView, on the main thread.
                    let ok = unsafe {
                        page_webcrypto::attach_key(
                            objc2::rc::Retained::as_ptr(&wk).cast_mut().cast(),
                            None,
                        )
                    };
                    println!("master key attached: {ok}");
                }
                Event::UserEvent(Ue::Quit) => *flow = ControlFlow::Exit,
                _ => {}
            }
        });
    }

    fn push(log: &Mutex<Vec<String>>, line: String) {
        if let Ok(mut l) = log.lock() {
            l.push(line);
        }
    }

    fn short(u: &str) -> String {
        u.chars().take(70).collect()
    }

    /// A left click posted to the WKWebView itself, as AppKit would deliver
    /// the user's: the page sees trusted events with a user gesture.
    fn native_click(webview: &wry::WebView, x: f64, y: f64) -> String {
        use objc2::msg_send;
        use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType, NSView};
        use objc2_foundation::NSPoint;
        let wk = webview.webview();
        let view: &NSView = &wk;
        let Some(window) = view.window() else {
            return "no window".into();
        };
        let bounds = view.bounds();
        let y = if view.isFlipped() {
            y
        } else {
            bounds.size.height - y
        };
        let at =
            view.convertPoint_toView(NSPoint::new(bounds.origin.x + x, bounds.origin.y + y), None);
        for down in [true, false] {
            let ty = if down {
                NSEventType::LeftMouseDown
            } else {
                NSEventType::LeftMouseUp
            };
            let Some(ev) = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                ty, at, NSEventModifierFlags::empty(), 0.0, window.windowNumber(), None, 0, 1, 1.0)
            else {
                return "no event".into();
            };
            // The WKWebView is an NSView and handles both selectors.
            unsafe {
                if down {
                    let _: () = msg_send![view, mouseDown: &*ev];
                } else {
                    let _: () = msg_send![view, mouseUp: &*ev];
                }
            }
        }
        format!("posted at {:.0},{:.0}", at.x, at.y)
    }

    fn eval(p: &EventLoopProxy<Ue>, js: &str) -> Value {
        let (tx, rx) = channel();
        let _ = p.send_event(Ue::Eval(js.to_string(), tx));
        let Ok(s) = rx.recv_timeout(Duration::from_secs(10)) else {
            return Value::String("eval timeout".into());
        };
        // The callback gets JSON; our scripts return JSON text inside it.
        match serde_json::from_str(&s).unwrap_or(Value::String(s)) {
            Value::String(inner) => serde_json::from_str(&inner).unwrap_or(Value::String(inner)),
            other => other,
        }
    }

    fn wait_ready(p: &EventLoopProxy<Ue>, secs: u64) -> Value {
        let until = Instant::now() + Duration::from_secs(secs);
        loop {
            let v = eval(
                p,
                "JSON.stringify({href: location.href.slice(0, 90), ready: document.readyState})",
            );
            if v["ready"] == "complete" || Instant::now() > until {
                return v;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    fn drain(log: &Mutex<Vec<String>>) -> Vec<String> {
        log.lock()
            .map(|mut l| std::mem::take(&mut *l))
            .unwrap_or_default()
    }

    fn control(
        p: EventLoopProxy<Ue>,
        log: Arc<Mutex<Vec<String>>>,
        methods: Vec<String>,
        with_script: bool,
    ) {
        println!("== page_new_window.js: {with_script}");
        println!("ready: {}", wait_ready(&p, 40));
        std::thread::sleep(Duration::from_secs(2));
        if eval(&p, "JSON.stringify(location.host)")
            .as_str()
            .is_some_and(|h| h.starts_with("consent."))
        {
            let r = eval(
                &p,
                r#"JSON.stringify((() => { const b = [...document.querySelectorAll('button, input[type=submit]')].find((b) => /accept/i.test(b.textContent || b.value)); if (b) { b.click(); return 'accepted'; } return 'no button'; })())"#,
            );
            println!("consent: {r}");
            std::thread::sleep(Duration::from_secs(5));
            println!("ready: {}", wait_ready(&p, 40));
            std::thread::sleep(Duration::from_secs(3));
        }
        println!("native: {:?}", drain(&log));
        for (k, m) in methods.iter().enumerate() {
            println!("\n-- link {k}, {m}");
            let pick = eval(&p, &PICK.replace("__K__", &k.to_string()));
            println!("link: {pick}");
            let (Some(x), Some(y)) = (pick["x"].as_f64(), pick["y"].as_f64()) else {
                continue;
            };
            drain(&log);
            let how = match m.as_str() {
                "native" => {
                    let (tx, rx) = channel();
                    let _ = p.send_event(Ue::Click(x, y, tx));
                    rx.recv_timeout(Duration::from_secs(5)).unwrap_or_default()
                }
                "events" => eval(&p, DISPATCH).to_string(),
                _ => eval(
                    &p,
                    "JSON.stringify((window.__probePick.click(), 'clicked'))",
                )
                .to_string(),
            };
            println!("click: {how}");
            std::thread::sleep(Duration::from_millis(250));
            println!(
                "page: {}",
                eval(
                    &p,
                    "JSON.stringify(window.__probe ? {events: __probe.events, opens: __probe.opens, invokes: window.__probeInvokes} : 'left')"
                )
            );
            std::thread::sleep(Duration::from_secs(5));
            println!("native: {:?}", drain(&log));
            println!(
                "now at: {}",
                eval(&p, "JSON.stringify(location.href.slice(0, 90))")
            );
            let _ = eval(&p, "JSON.stringify((history.back(), 'back'))");
            std::thread::sleep(Duration::from_secs(4));
            let _ = wait_ready(&p, 20);
            std::thread::sleep(Duration::from_secs(2));
            println!("back, native: {:?}", drain(&log));
            println!(
                "back: {}",
                eval(
                    &p,
                    "JSON.stringify({href: location.href.slice(0, 70), pageshowPersisted: window.__probe && __probe.pageshows})"
                )
            );
        }
        let _ = p.send_event(Ue::Quit);
    }
}
