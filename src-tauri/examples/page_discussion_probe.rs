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

//! The host's own "open the discussion, then collect" sequence
//! (`cs_server::page_steps`, used by `clone_voice`'s step asking whose
//! voice) in a real WKWebView, on a local two-pane messaging fixture, no
//! network, all content invented: the sequence once failed on a real page
//! (every click `target_obscured`) where only a fake host had been tested.
//!
//! Cases, each on a fresh page:
//! - a notice dialog over the page: a click without the pre-step is
//!   `target_obscured` (the run's cause); the sequence closes the notice
//!   and opens the row;
//! - a dialog that asks (`choice`): nothing is answered, the sequence
//!   stops with `Blocked` and the dialog's words;
//! - the view hidden (as while a step is in front of it): the sequence
//!   still opens the row (WebKit keeps the layout of a hidden view);
//! - the row below the fold of the list: scrolled into view and opened;
//! - a name as speech to text spells it: ranked, opened;
//!
//! then the open discussion's voice notes are inspected (`kind: audio`);
//! and the host's search for notes (`cs_server::page_notes`): a
//! conversation that draws its messages 1.5 s after its row is clicked
//! (waited for), one whose notes come only when older messages are
//! inserted on scrolling up (scrolled, the short one left), a page with
//! none (said so).
//!
//! ```sh
//! cargo run -p clone-studio --example page_discussion_probe
//! ```
//! macOS only. The window is off-screen at zero alpha; nothing shows.

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("page_discussion_probe: macOS only");
}

#[cfg(target_os = "macos")]
fn main() {
    probe::main();
}

#[cfg(target_os = "macos")]
mod probe {
    use std::sync::Mutex;
    use std::sync::mpsc::{Sender, channel};
    use std::time::{Duration, Instant};

    use cs_server::ApiResult;
    use cs_server::page::PageReport;
    use cs_server::page_steps::{self, Opened, PageDriver};
    use serde_json::{Value, json};
    use tao::event::Event;
    use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
    use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS, WindowExtMacOS};
    use tao::window::WindowBuilder;
    use wry::WebViewBuilder;

    const CONTROLS: &str = include_str!("../src/page_controls.js");

    /// A messaging site's login page: numbered steps and a QR code.
    const LOGIN: &str = r##"<!doctype html><html><head><meta charset="utf-8"><title>Chats</title></head><body>
<main><h1>Steps to log in</h1><ol><li>Open the app on your phone</li><li>Tap Menu, then Linked devices</li>
<li>Point your phone at this screen to scan the QR code</li></ol>
<ol><li><span>1</span></li><li><span>2</span></li><li><span>3</span></li></ol>
<canvas aria-label="Scan this QR code to link a device" width="264" height="264" style="width:264px;height:264px;background:#eee"></canvas>
</main></body></html>"##;

    /// A messaging composer shaped as a real one is (invented content):
    /// a footer row with an attach button (menu), an emoji button, the
    /// text box, and the record control drawn as two nested buttons with
    /// the same name; a hidden image-only file input.
    const COMPOSE: &str = r##"<!doctype html><html><head><meta charset="utf-8"><title>Chat</title>
<style>body{margin:0;font:14px sans-serif} #main{display:flex;flex-direction:column;height:100vh}
#msgs{flex:1} footer{display:flex;align-items:center;gap:6px;padding:8px} footer button{width:40px;height:40px}
[role=textbox]{flex:1;min-height:22px;border:1px solid #ccc}</style></head><body>
<div id="main"><header><div role="button" tabindex="0" title="Alice Taylor">Alice Taylor</div></header>
<div id="msgs"><div role="row"><div>Hello</div></div></div>
<footer tabindex="-1"><div data-testid="compose-box" style="display:flex;flex:1;gap:6px;align-items:center">
<button type="button" tabindex="0" aria-label="Attach" aria-haspopup="menu" aria-expanded="false"><svg width="20" height="20"></svg></button>
<button type="button" tabindex="0" aria-label="Emoji, GIF, stickers"><svg width="20" height="20"></svg></button>
<div contenteditable="true" role="textbox" aria-label="Type a message to Alice Taylor" tabindex="10"><p></p></div>
<span id="slot"></span>
<input type="file" accept="image/*" style="width:0;height:0;position:absolute;opacity:0">
</div></footer></div>
<script>
// Nested by script, as a web app draws it (a parser would not nest them).
const outer = document.createElement('button');
outer.setAttribute('aria-label', 'Voice message');
outer.id = 'outer';
outer.style.cssText = 'width:auto;height:auto;padding:0;border:0';
const inner = document.createElement('button');
inner.type = 'button'; inner.tabIndex = 0; inner.id = 'inner';
inner.setAttribute('aria-label', 'Voice message');
inner.innerHTML = '<svg width="20" height="20"></svg>';
outer.append(inner);
document.getElementById('slot').replaceWith(outer);
</script></body></html>"##;

    /// A composer while recording, as a real one shows it (invented
    /// content): cancel, pause, a view-once toggle (`aria-pressed`), send,
    /// and an m:ss timer; before, the record control.
    const RECORDING: &str = r##"<!doctype html><html><head><meta charset="utf-8"><title>Chat</title>
<style>body{margin:0;font:14px sans-serif} footer{display:flex;gap:6px;align-items:center;padding:8px;position:fixed;bottom:0;left:0;right:0}
footer button{width:40px;height:40px}</style></head><body><main><div role="row">Hello</div></main>
<footer><div id="row" style="display:flex;gap:6px;align-items:center">
<div contenteditable="true" role="textbox" aria-label="Type a message"></div>
<button type="button" tabindex="0" aria-label="Voice message" id="rec"><svg width="20" height="20"></svg></button></div></footer>
<script>
window.clicks = {};
const row = document.getElementById('row');
const count = (id) => { window.clicks[id] = (window.clicks[id] || 0) + 1; };
document.getElementById('rec').addEventListener('click', () => {
  row.innerHTML = '<button type="button" aria-label="Cancel" id="cancel"></button>' +
    '<span id="timer">0:00</span>' +
    '<button type="button" aria-label="Pause the recording" id="pause"></button>' +
    '<button type="button" aria-label="Turn on view once" aria-pressed="false" id="once"></button>' +
    '<button type="button" aria-label="Send" id="send"></button>';
  for (const id of ['cancel', 'pause', 'once', 'send']) document.getElementById(id).addEventListener('click', () => count(id));
  let t = 0; window.tick = setInterval(() => { t++; document.getElementById('timer').textContent = '0:' + String(t).padStart(2, '0'); }, 1000);
});
</script></body></html>"##;

    /// A single-page app that shows a loading screen, then renders late.
    const LATE: &str = r##"<!doctype html><html><head><meta charset="utf-8"><title>Chats</title></head><body>
<div id="splash"><progress></progress><p>Loading your chats</p></div>
<script>setTimeout(() => {
  document.body.innerHTML = '<div role="grid" aria-label="Chat list">' +
    ['Alice Martin', 'Bertrand Leroy', 'Chloé Petit', 'David Moreau'].map(n =>
      `<div role="row"><div role="gridcell" tabindex="0"><div><span title="${n}">${n}</span></div><div>12:00</div></div></div>`).join('') + '</div>';
}, 2500);</script></body></html>"##;

    const FIXTURE: &str = r##"<!doctype html><html><head><meta charset="utf-8"><title>Chats</title>
<style>
body{margin:0;font:14px sans-serif} #app{display:flex;height:100vh}
#side{width:30%;display:flex;flex-direction:column;border-right:1px solid #ccc}
#pane-side{overflow:auto;flex:1} [role=row]{padding:10px 8px;height:40px}
#main{flex:1;display:flex;flex-direction:column} #msgs{flex:1;overflow:auto;padding:8px}
.bubble{display:inline-block;padding:6px 10px;margin:2px;background:#eef;min-width:200px}
.veil{position:fixed;inset:0;background:rgba(0,0,0,.4);display:flex;align-items:center;justify-content:center;z-index:10}
.veil [role=dialog]{background:#fff;padding:20px;width:320px}
</style></head><body><div id="app">
<div id="side"><header><h1>Chats</h1></header>
<div id="pane-side"><div role="grid" aria-label="Chat list" aria-rowcount="30"></div></div></div>
<div id="main"><header><div role="button" tabindex="0" id="head" aria-label="No chat" title="No chat">No chat</div></header>
<div id="msgs"></div></div>
</div>
<script>
const names = ['Alice Martin', 'Bertrand Leroy', 'Chloé Petit', 'David Moreau', 'Emma Roux'];
for (let i = 6; i <= 30; i++) names.push('Contact ' + i);
names[24] = 'Zoé Lambert';
const grid = document.querySelector('[role=grid]');
names.forEach((n, i) => grid.insertAdjacentHTML('beforeend', `<div role="row"><div role="gridcell" tabindex="0" data-i="${i}">
  <div tabindex="-1" aria-selected="false"><div><span title="${n}">${n}</span></div><div>12:${String(i).padStart(2, '0')}</div></div></div></div>`));
window.opened = [];
grid.addEventListener('click', (e) => {
  const cell = e.target.closest('[role=gridcell]');
  if (!cell) return;
  const n = names[+cell.dataset.i];
  window.opened.push(n);
  grid.querySelectorAll('[aria-selected]').forEach(x => x.setAttribute('aria-selected', 'false'));
  cell.querySelector('[aria-selected]').setAttribute('aria-selected', 'true');
  const head = document.getElementById('head');
  head.textContent = n; head.title = n; head.setAttribute('aria-label', n);
  const msgs = document.getElementById('msgs');
  msgs.innerHTML = '';
  for (const [len, at] of [['0:12', '14:02'], ['0:40', '14:10'], ['0:23', '14:12']]) {
    msgs.insertAdjacentHTML('beforeend', `<div role="row"><div class="bubble">
      <button aria-label="Play voice message">▶</button><span aria-label="Voice message"></span>
      <div role="slider" tabindex="0" aria-label="Voice message progress" aria-valuetext="0:00/${len}" style="display:inline-block;width:120px;height:8px;background:#99c"></div>
      <span>${len}</span> <span>${at}</span></div></div>`);
  }
});
window.dialog = (kind) => {
  const v = document.createElement('div');
  v.className = 'veil';
  v.innerHTML = kind === 'notice'
    ? '<div role="dialog" aria-modal="true" aria-label="What\'s new"><h2>What\'s new</h2><p>You can now pin up to five chats.</p><button>OK</button></div>'
    : '<div role="dialog" aria-modal="true" aria-label="Open in another window"><h2>Open in another window</h2><p>The app is open in another window. Use it here instead?</p><button>Close</button><button>Use here</button></div>';
  v.querySelectorAll('button').forEach(b => b.addEventListener('click', () => v.remove()));
  document.body.append(v);
};
</script></body></html>"##;

    /// A two-pane chat whose conversation draws its messages 1.5 s after
    /// its row is opened (invented content): three voice notes then.
    const LATE_CHAT: &str = r##"<!doctype html><html><head><meta charset="utf-8"><title>Chats</title>
<style>body{margin:0;font:14px sans-serif} #app{display:flex;height:100vh}
#side{width:30%;overflow:auto} [role=row]{padding:10px 8px;height:40px}
#main{flex:1;display:flex;flex-direction:column} #msgs{flex:1;overflow:auto;padding:8px}
.bubble{display:inline-block;padding:6px 10px;margin:2px;background:#eef;min-width:200px}</style></head><body>
<div id="app"><div id="side"><div role="grid" aria-label="Chat list">
<div role="row"><div role="gridcell" tabindex="0"><span title="Alice Taylor">Alice Taylor</span></div></div>
<div role="row"><div role="gridcell" tabindex="0"><span title="Bob Miller">Bob Miller</span></div></div>
<div role="row"><div role="gridcell" tabindex="0"><span title="Carol Smith">Carol Smith</span></div></div>
</div></div>
<div id="main"><header><div role="button" tabindex="0" id="head">No chat</div></header>
<div id="msgs"><p>Select a chat</p></div>
<footer><div contenteditable="true" role="textbox" aria-label="Type a message"></div></footer></div></div>
<script>
document.querySelector('[role=grid]').addEventListener('click', (e) => {
  const cell = e.target.closest('[role=gridcell]');
  if (!cell) return;
  document.getElementById('head').textContent = cell.innerText.trim();
  const msgs = document.getElementById('msgs');
  msgs.innerHTML = '<p>Loading messages</p>';
  setTimeout(() => {
    msgs.innerHTML = '';
    for (const [len, at] of [['0:12', '14:02'], ['0:40', '14:10'], ['0:23', '14:12']]) {
      msgs.insertAdjacentHTML('beforeend', `<div role="row"><div class="bubble">
        <button aria-label="Play voice message">▶</button>
        <div role="slider" tabindex="0" aria-label="Voice message progress" aria-valuetext="0:00/${len}" style="display:inline-block;width:120px;height:8px;background:#99c"></div>
        <span>${len}</span> <span>${at}</span></div></div>`);
    }
  }, 1500);
});
</script></body></html>"##;

    /// A conversation whose older messages are inserted only as it is
    /// scrolled up (a virtualised list, invented content): text only at
    /// first; the voice notes (0:02, 0:17, 1:05) come with the second
    /// older batch, two screens up.
    const OLDER: &str = r##"<!doctype html><html><head><meta charset="utf-8"><title>Chat</title>
<style>body{margin:0;font:14px sans-serif} #app{display:flex;height:100vh}
#side{width:30%;overflow:auto} #main{flex:1;display:flex;flex-direction:column}
#msgs{height:400px;overflow:auto;padding:0 8px} .m{height:60px;box-sizing:border-box;padding:6px}
.bubble{display:inline-block;padding:6px 10px;background:#eef;min-width:200px}</style></head><body>
<div id="app"><div id="side"><div role="grid" aria-label="Chat list">
<div role="row"><div role="gridcell" tabindex="0" aria-selected="true"><span title="Alice Taylor">Alice Taylor</span></div></div>
<div role="row"><div role="gridcell" tabindex="0"><span title="Bob Miller">Bob Miller</span></div></div>
<div role="row"><div role="gridcell" tabindex="0"><span title="Carol Smith">Carol Smith</span></div></div>
</div></div>
<div id="main"><header><div role="button" tabindex="0">Alice Taylor</div></header>
<div id="msgs" role="log"></div>
<footer><div contenteditable="true" role="textbox" aria-label="Type a message"></div></footer></div></div>
<script>
const msgs = document.getElementById('msgs');
const text = (n) => `<div class="m" role="row"><div class="bubble">Message ${n}</div></div>`;
const note = (len, at) => `<div class="m" role="row"><div class="bubble"><button aria-label="Play voice message">▶</button>
  <div role="slider" tabindex="0" aria-label="Voice message progress" aria-valuetext="0:00/${len}" style="display:inline-block;width:120px;height:8px;background:#99c"></div>
  <span>${len}</span> <span>${at}</span></div></div>`;
let html = '';
for (let i = 0; i < 10; i++) html += text(100 + i);
msgs.innerHTML = html;
msgs.scrollTop = msgs.scrollHeight;
const batches = [
  [1, 2, 3, 4, 5, 6].map(text).join(''),
  text(7) + note('0:02', '09:01') + text(8) + note('0:17', '09:05') + text(9) + note('1:05', '09:09'),
];
let loading = false;
window.batches = 0;
msgs.addEventListener('scroll', () => {
  if (loading || msgs.scrollTop >= 60 || !batches.length) return;
  loading = true;
  setTimeout(() => {
    const before = msgs.scrollHeight;
    msgs.insertAdjacentHTML('afterbegin', batches.shift());
    msgs.scrollTop += msgs.scrollHeight - before;
    window.batches++;
    loading = false;
  }, 300);
});
</script></body></html>"##;

    enum Ue {
        Eval(String, Sender<String>),
        Visible(bool),
        /// The view's width, as beside the assistant's side panel.
        Width(f64),
        Reload,
        /// Another page (the login page, a late single-page app).
        Load(&'static str),
        /// The view's state: hidden, alpha, frame, in front.
        ViewState(Sender<(bool, f64, f64, f64, bool)>),
        Quit,
    }

    pub fn main() {
        let mut el = EventLoopBuilder::<Ue>::with_user_event().build();
        el.set_activation_policy(ActivationPolicy::Prohibited);
        el.set_activate_ignoring_other_apps(false);
        let window = WindowBuilder::new()
            .with_title("page_discussion_probe")
            .with_inner_size(tao::dpi::LogicalSize::new(1200.0, 600.0))
            .with_focused(false)
            .with_position(tao::dpi::LogicalPosition::new(-6000.0, -6000.0))
            .with_visible(true)
            .build(&el)
            .expect("window");
        let w = window.ns_window() as *mut objc2_app_kit::NSWindow;
        // A live NSWindow owned by tao, on the main thread.
        unsafe { (*w).setAlphaValue(0.0) };
        let webview = WebViewBuilder::new()
            .with_incognito(true)
            .with_html(FIXTURE)
            .build(&window)
            .expect("webview");
        let proxy: EventLoopProxy<Ue> = el.create_proxy();
        std::thread::spawn(move || {
            let failures = run(&proxy);
            if failures > 0 {
                eprintln!("{failures} check(s) failed");
                std::process::exit(1);
            }
            println!("all checks passed");
            let _ = proxy.send_event(Ue::Quit);
        });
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
                Event::UserEvent(Ue::Visible(v)) => {
                    let _ = webview.set_visible(v);
                }
                Event::UserEvent(Ue::Width(w)) => {
                    let _ = webview.set_bounds(wry::Rect {
                        position: tao::dpi::LogicalPosition::new(0.0, 0.0).into(),
                        size: tao::dpi::LogicalSize::new(w, 600.0).into(),
                    });
                }
                Event::UserEvent(Ue::Reload) => {
                    let _ = webview.load_html(FIXTURE);
                }
                Event::UserEvent(Ue::Load(html)) => {
                    let _ = webview.load_html(html);
                }
                Event::UserEvent(Ue::ViewState(tx)) => {
                    use wry::WebViewExtMacOS;
                    let wk = webview.webview();
                    let v: &objc2_app_kit::NSView = &wk;
                    let f = v.frame();
                    // SAFETY: on the main thread; read only.
                    let front = unsafe { v.superview() }.is_some_and(|s| {
                        let subs = s.subviews();
                        subs.count() > 0 && std::ptr::eq(&*subs.objectAtIndex(subs.count() - 1), v)
                    });
                    let _ = tx.send((
                        v.isHidden(),
                        v.alphaValue(),
                        f.size.width,
                        f.size.height,
                        front,
                    ));
                }
                Event::UserEvent(Ue::Quit) => *flow = ControlFlow::Exit,
                _ => {}
            }
        });
    }

    fn eval(p: &EventLoopProxy<Ue>, js: &str) -> Value {
        let (tx, rx) = channel();
        let _ = p.send_event(Ue::Eval(js.to_string(), tx));
        let Ok(s) = rx.recv_timeout(Duration::from_secs(10)) else {
            return Value::String("eval timeout".into());
        };
        match serde_json::from_str(&s).unwrap_or(Value::String(s)) {
            Value::String(inner) => serde_json::from_str(&inner).unwrap_or(Value::String(inner)),
            other => other,
        }
    }

    /// The app's `HostDriver`, over this view.
    struct Driver<'a>(&'a EventLoopProxy<Ue>);

    #[async_trait::async_trait]
    impl PageDriver for Driver<'_> {
        async fn run(&self, args: Value) -> ApiResult<PageReport> {
            let v = eval(self.0, &format!("JSON.stringify(({CONTROLS})({args}))"));
            serde_json::from_value(v.clone())
                .map_err(|e| cs_server::ApiError::failed(format!("unreadable reply {e}: {v}")))
        }
        async fn pause(&self, d: Duration) {
            std::thread::sleep(d);
        }
    }

    /// Records what the search asks to save (no real download here).
    struct Saver(Mutex<Vec<String>>);

    #[async_trait::async_trait]
    impl cs_server::page_notes::NoteSaver for Saver {
        async fn save(&self, ids: Vec<String>) -> ApiResult<Vec<String>> {
            let mut g = self.0.lock().unwrap();
            g.extend(ids.iter().cloned());
            Ok(ids.iter().map(|i| format!("/tmp/probe-note-{i}")).collect())
        }
    }

    fn check(failures: &mut u32, ok: bool, what: &str) {
        println!("{} {what}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            *failures += 1;
        }
    }

    fn fresh(p: &EventLoopProxy<Ue>) {
        let _ = p.send_event(Ue::Reload);
        std::thread::sleep(Duration::from_millis(300));
        let until = Instant::now() + Duration::from_secs(10);
        while eval(p, "JSON.stringify(document.readyState)") != "complete" && Instant::now() < until
        {
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_millis(300));
    }

    fn opened(p: &EventLoopProxy<Ue>) -> Value {
        eval(p, "JSON.stringify(window.opened)")
    }

    fn run(p: &EventLoopProxy<Ue>) -> u32 {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let d = Driver(p);
        let mut f = 0;

        // The rows offered: the page's own first discussions.
        fresh(p);
        let rows = rt.block_on(page_steps::rows(&d, 6)).unwrap_or_default();
        println!("rows offered: {rows:?}");
        check(
            &mut f,
            rows.first().map(String::as_str) == Some("Alice Martin") && rows.len() == 6,
            "the first six discussions of the list, by their own titles",
        );

        // The view is shown: not hidden, opaque, sized, in front.
        let (tx, rx) = channel();
        let _ = p.send_event(Ue::ViewState(tx));
        if let Ok((hidden, alpha, w, h, front)) = rx.recv_timeout(Duration::from_secs(5)) {
            println!("view: hidden {hidden}, alpha {alpha}, {w} x {h}, in front {front}");
            check(
                &mut f,
                !hidden && alpha > 0.99 && w > 100.0 && h > 100.0 && front,
                "the view is visible, opaque, sized and in front",
            );
        }
        let painted = eval(
            p,
            "JSON.stringify((() => { const e = document.elementFromPoint(innerWidth * 0.15, 80); return !!e && e !== document.documentElement && e !== document.body; })())",
        );
        check(
            &mut f,
            painted == json!(true),
            "the page has content where it is drawn",
        );

        // The login page: sign-in, and no discussion to offer.
        let state = |d: &Driver<'_>| {
            rt.block_on(d.run(json!({"action": "assess"})))
                .ok()
                .and_then(|r| r.assess)
                .map(|e| cs_server::page_sense::assess(&e).state.as_str())
                .unwrap_or("?")
        };
        let _ = p.send_event(Ue::Load(LOGIN));
        std::thread::sleep(Duration::from_millis(900));
        let s = state(&d);
        let rows = rt.block_on(page_steps::rows(&d, 6)).unwrap_or_default();
        println!("login page: {s}, rows {rows:?}");
        check(&mut f, s == "sign_in", "the login page is sign_in");
        check(
            &mut f,
            rows.is_empty(),
            "its numbered steps are not discussions",
        );

        // The composer: one record control (the inner of two nested
        // buttons with one name), and the conversation's header.
        let _ = p.send_event(Ue::Load(COMPOSE));
        std::thread::sleep(Duration::from_millis(900));
        let r = eval(
            p,
            &format!(
                "JSON.stringify(({CONTROLS})({}))",
                json!({"action": "find_compose"})
            ),
        );
        let inner = eval(
            p,
            "JSON.stringify((() => { const s = window.__cloneStudioPageControls; const e = s && [...s.targets.values()].find(t => t.el && t.el.id === 'inner'); return !!e; })())",
        );
        println!(
            "composer: {} (named {}, boxes {}), inner pinned {inner}",
            r["status"], r["candidates"], r["boxes"]
        );
        check(
            &mut f,
            r["status"] == "found_compose" && r["candidates"] == 1 && inner == json!(true),
            "the composer's record control is found once (the inner of the nested pair)",
        );

        // Recording: the one send control (never the view-once toggle nor
        // pause), the cancel control, the timer advancing.
        let _ = p.send_event(Ue::Load(RECORDING));
        std::thread::sleep(Duration::from_millis(700));
        let c = |args: Value| eval(p, &format!("JSON.stringify(({CONTROLS})({args}))"));
        let found = c(json!({"action": "find_compose"}));
        let pin = c(json!({"action": "pin", "target": found["record"], "actionable": true}));
        let pin = pin["pin"].clone();
        c(json!({"action": "mark", "pin": pin}));
        c(json!({"action": "click", "pin": pin}));
        std::thread::sleep(Duration::from_millis(2300));
        let words = |k: &str| match k {
            "send" => "send|envoy",
            "cancel" => "delete|discard|cancel|annul",
            _ => "pause|resume",
        };
        let st = c(json!({"action": "recorder_state", "pin": pin,
            "send": words("send"), "cancel": words("cancel"), "pause": words("pause")}));
        println!(
            "recording: send {}, cancel {}, toggles {}, timer {}",
            st["send"], st["cancel"], st["toggles"], st["timer"]
        );
        check(
            &mut f,
            st["send"].as_array().map_or(0, Vec::len) == 1
                && st["cancel"].as_array().map_or(0, Vec::len) == 1
                && st["toggles"] == 1
                && st["timer"].as_u64().is_some_and(|t| t >= 1),
            "while recording: one send, one cancel, the toggle set aside, the timer advancing",
        );
        if let Some(id) = st["send"][0].as_str() {
            c(json!({"action": "click", "target": id}));
        }
        let clicks = eval(p, "JSON.stringify(window.clicks)");
        println!("clicks: {clicks}");
        check(
            &mut f,
            clicks["send"] == 1 && clicks["once"].is_null() && clicks["pause"].is_null(),
            "send pressed once; the view-once toggle and pause never",
        );

        // A late app: loading first, ready once it rendered.
        let _ = p.send_event(Ue::Load(LATE));
        std::thread::sleep(Duration::from_millis(700));
        let early = state(&d);
        std::thread::sleep(Duration::from_millis(3000));
        let late = state(&d);
        let rows = rt.block_on(page_steps::rows(&d, 6)).unwrap_or_default();
        println!("late app: {early} then {late}, rows {rows:?}");
        check(
            &mut f,
            early == "loading",
            "a loading screen is loading, not ready",
        );
        check(
            &mut f,
            late == "ready" && rows.len() == 4,
            "once rendered: ready, its four chats",
        );

        // (a) A notice over the page.
        fresh(p);
        eval(p, "dialog('notice'); JSON.stringify(1)");
        let found = rt.block_on(d.run(json!({"action": "find", "within": null})));
        let id = found.ok().and_then(|r| {
            r.items
                .iter()
                .find(|i| i.row && i.title == "Bertrand Leroy")
                .map(|i| i.id.clone())
        });
        let bare = id.map(|id| rt.block_on(d.run(json!({"action": "click", "target": id}))));
        let bare = bare
            .and_then(Result::ok)
            .map(|r| r.status)
            .unwrap_or_default();
        println!("a click under the notice, without the pre-step: {bare}");
        check(
            &mut f,
            bare == "target_obscured",
            "(a) without the pre-step the click is obscured (the run's failure)",
        );
        let r = rt.block_on(page_steps::open_row(&d, "Bertrand Leroy"));
        println!("(a) {r:?}, opened {}", opened(p));
        check(
            &mut f,
            matches!(r, Ok(Opened::Opened)) && opened(p) == json!(["Bertrand Leroy"]),
            "(a) the notice is closed and the row opens",
        );
        let notes =
            rt.block_on(d.run(json!({"action": "inspect", "kind": "audio", "min_secs": 3})));
        let lens: Vec<f64> = notes
            .map(|r| r.elements.iter().filter_map(|e| e.duration_secs).collect())
            .unwrap_or_default();
        println!("notes of the open discussion: {lens:?}");
        check(
            &mut f,
            lens.contains(&40.0) && lens.contains(&23.0),
            "the open discussion's notes are found (23 s and 40 s among them)",
        );

        // (b) A dialog that asks.
        fresh(p);
        eval(p, "dialog('choice'); JSON.stringify(1)");
        let r = rt.block_on(page_steps::open_row(&d, "Bertrand Leroy"));
        println!("(b) {r:?}");
        check(
            &mut f,
            matches!(&r, Ok(Opened::Blocked(b)) if b.asks().contains("another window"))
                && opened(p) == json!([]),
            "(b) stops with the dialog's words, nothing answered, nothing opened",
        );
        check(
            &mut f,
            eval(p, "JSON.stringify(!!document.querySelector('.veil'))") == json!(true),
            "(b) the dialog is still there for the user",
        );

        // (c) The view hidden.
        fresh(p);
        let _ = p.send_event(Ue::Visible(false));
        std::thread::sleep(Duration::from_millis(300));
        let r = rt.block_on(page_steps::open_row(&d, "Chloé Petit"));
        println!("(c) hidden: {r:?}, opened {}", opened(p));
        check(
            &mut f,
            matches!(r, Ok(Opened::Opened)) && opened(p) == json!(["Chloé Petit"]),
            "(c) a hidden view keeps its layout: the row opens",
        );
        let _ = p.send_event(Ue::Visible(true));

        // (d) Below the fold.
        fresh(p);
        let r = rt.block_on(page_steps::open_row(&d, "Zoé Lambert"));
        println!("(d) {r:?}, opened {}", opened(p));
        check(
            &mut f,
            matches!(r, Ok(Opened::Opened)) && opened(p) == json!(["Zoé Lambert"]),
            "(d) a row below the fold is scrolled into view and opened",
        );

        // Beside the assistant's panel (a step waiting there): the page
        // visible and narrower, the row opens.
        fresh(p);
        let _ = p.send_event(Ue::Width(1200.0 - 380.0));
        std::thread::sleep(Duration::from_millis(300));
        let r = rt.block_on(page_steps::open_row(&d, "Emma Roux"));
        println!("side by side: {r:?}, opened {}", opened(p));
        check(
            &mut f,
            matches!(r, Ok(Opened::Opened)) && opened(p) == json!(["Emma Roux"]),
            "beside the side panel (820 px wide), the row opens",
        );
        let _ = p.send_event(Ue::Width(1200.0));

        // A name as heard.
        fresh(p);
        let r = rt.block_on(page_steps::open_named(&d, "Bertran Leroi"));
        println!("named: {r:?}, opened {}", opened(p));
        check(
            &mut f,
            matches!(r, Ok(Opened::Opened)) && opened(p) == json!(["Bertrand Leroy"]),
            "a name as speech to text spells it opens the right row",
        );
        // A discussion not among the rows rendered (5 of 158): typed into
        // the page's search, opened, the search emptied again.
        let _ = p.send_event(Ue::Load(include_str!("page_fixtures/search.html")));
        std::thread::sleep(Duration::from_millis(900));
        let r = rt.block_on(page_steps::open_named(&d, "Alice Taylor Miller."));
        let left = eval(
            p,
            "JSON.stringify(document.getElementById('q').value.length)",
        );
        println!("search: {r:?}, opened {}, field length {left}", opened(p));
        check(
            &mut f,
            matches!(r, Ok(Opened::Opened)) && opened(p) == json!(["Alice Taylor Miller"]),
            "a discussion not rendered is opened through the page's search",
        );
        check(
            &mut f,
            left == json!(0),
            "the search field is emptied after",
        );
        let r = rt.block_on(page_steps::open_named(&d, "Carol Smith"));
        let left = eval(
            p,
            "JSON.stringify(document.getElementById('q').value.length)",
        );
        check(
            &mut f,
            matches!(r, Ok(Opened::NotFound)) && left == json!(0),
            "a name the search does not find: not found, the field emptied",
        );
        // A conversation drawn 1.5 s after its row is clicked: one look at
        // once sees nothing (the run of 2026-11-28); the search waits.
        let _ = p.send_event(Ue::Load(LATE_CHAT));
        std::thread::sleep(Duration::from_millis(900));
        let stop = tokio_util::sync::CancellationToken::new();
        let r = rt.block_on(d.run(json!({"action": "find", "within": null})));
        let id = r.ok().and_then(|r| {
            r.items
                .iter()
                .find(|i| i.row && i.title == "Bob Miller")
                .map(|i| i.id.clone())
        });
        let clicked = id.map(|id| rt.block_on(d.run(json!({"action": "click", "target": id}))));
        let at_once = rt
            .block_on(d.run(json!({"action": "inspect", "kind": "audio", "min_secs": 0})))
            .map(|r| r.elements.len())
            .unwrap_or(99);
        let t0 = Instant::now();
        let saver = Saver(Mutex::new(Vec::new()));
        let c = rt.block_on(cs_server::page_notes::collect(
            &d,
            &saver,
            3,
            false,
            Some(t0),
            &stop,
            &|_| {},
        ));
        println!(
            "late chat: clicked {:?}, at once {at_once} item(s); search {:?} in {} ms, saved {}",
            clicked.and_then(Result::ok).map(|r| r.status),
            c.as_ref().map(|c| &c.outcome),
            t0.elapsed().as_millis(),
            saver.0.lock().unwrap().len()
        );
        check(
            &mut f,
            at_once == 0,
            "right after the click the conversation shows no note yet",
        );
        check(
            &mut f,
            matches!(&c, Ok(c) if c.outcome == cs_server::page_notes::NotesOutcome::Found && c.paths.len() == 3),
            "the search waits for the messages and takes the three notes",
        );

        // Older messages inserted as the conversation scrolls up: the notes
        // two screens up.
        let _ = p.send_event(Ue::Load(OLDER));
        std::thread::sleep(Duration::from_millis(900));
        let first = rt
            .block_on(d.run(json!({"action": "inspect", "kind": "audio", "min_secs": 0})))
            .map(|r| r.elements.len())
            .unwrap_or(99);
        let saver = Saver(Mutex::new(Vec::new()));
        let t0 = Instant::now();
        let c = rt.block_on(cs_server::page_notes::collect(
            &d,
            &saver,
            3,
            false,
            Some(t0),
            &stop,
            &|ph| println!("  progress {ph:?}"),
        ));
        let batches = eval(p, "JSON.stringify(window.batches)");
        let lens: Vec<String> = saver.0.lock().unwrap().clone();
        println!(
            "older: {first} note(s) shown at first; search {:?} in {} ms, {} saved, batches loaded {batches}",
            c.as_ref().map(|c| &c.outcome),
            t0.elapsed().as_millis(),
            lens.len()
        );
        check(&mut f, first == 0, "no note is shown before scrolling");
        check(
            &mut f,
            matches!(&c, Ok(c) if c.outcome == cs_server::page_notes::NotesOutcome::Found && c.paths.len() == 2),
            "scrolled up, the 17 s and 65 s notes are taken (never the 2 s one)",
        );

        // Nothing at all: scrolled to the start, said so.
        let _ = p.send_event(Ue::Load(LOGIN));
        std::thread::sleep(Duration::from_millis(600));
        let c = rt.block_on(cs_server::page_notes::collect(
            &d,
            &Saver(Mutex::new(Vec::new())),
            3,
            false,
            None,
            &stop,
            &|_| {},
        ));
        println!("no notes: {:?}", c.as_ref().map(|c| &c.outcome));
        check(
            &mut f,
            matches!(&c, Ok(c) if matches!(c.outcome, cs_server::page_notes::NotesOutcome::NoneSeen { .. })),
            "a page without notes: none seen",
        );
        f
    }
}
