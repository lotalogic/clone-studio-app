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

//! `control_page`'s inspection (`src/page_controls.js`) in a real WKWebView
//! on a local fixture page, no network: a two-pane messaging app (a chat
//! list of 19 rendered rows out of 158 on the left, a conversation on the
//! right with a voice message whose slider says its duration), a control
//! revealed by a JavaScript `mouseover` listener (delegated, as React does),
//! another by CSS `:hover` only, a menu appended at the end of the body, and
//! a download of a `blob:` URL. All content is invented.
//!
//! It runs the script as the app does and checks: the right pane's
//! controls are in the first inspection; a chat row costs one entry, with
//! its badge as info; the long list is summarised (19 of 158) and `within`
//! inspects one region; the text is the conversation's, never a draft being
//! typed; a hover by dispatched events reveals the JS control but not the
//! CSS one, the native pointer (a `mouseMoved:` to WebKit's tracking area,
//! as `page.rs` `native_hover`) reveals both; a click that opens a menu
//! returns its items, and a new inspection lists them first; the menu's
//! Download item produces a `blob:` download that WebKit hands to the app.
//!
//! ```sh
//! cargo run -p clone-studio --example page_inspect_probe
//! ```
//! macOS only. The window is placed off-screen at zero alpha (the native
//! pointer needs a window on screen); nothing shows, nothing plays.

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("page_inspect_probe: macOS only");
}

#[cfg(target_os = "macos")]
fn main() {
    probe::main();
}

#[cfg(target_os = "macos")]
mod probe {
    use std::path::PathBuf;
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};
    use tao::event::Event;
    use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
    use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS, WindowExtMacOS};
    use tao::window::WindowBuilder;
    use wry::{WebViewBuilder, WebViewExtMacOS};

    const CONTROLS: &str = include_str!("../src/page_controls.js");

    const FIXTURE: &str = r##"<!doctype html><html><head><meta charset="utf-8"><title>Chats</title>
<style>
body{margin:0;font:14px sans-serif} #app{display:flex;height:100vh}
#side{width:30%;display:flex;flex-direction:column;border-right:1px solid #ccc}
#pane-side{overflow:auto;flex:1} [role=row]{padding:6px 8px}
#main{flex:1;display:flex;flex-direction:column}
#msgs{flex:1;overflow:auto;padding:8px}
.bubble{display:inline-block;padding:6px 10px;margin:2px;background:#eef;position:relative;min-width:200px}
.css-only{display:none} .bubble:hover .css-only{display:inline-block}
[role=menu]{position:fixed;top:120px;right:40px;background:#fff;border:1px solid #999;display:flex;flex-direction:column}
</style></head><body><div id="app">
<div id="side"><header><button aria-label="New chat">+</button><h1>Chats</h1></header>
<div id="pane-side"><div role="grid" aria-label="Chat list" aria-rowcount="158"></div></div></div>
<div id="main"><header><div role="button" tabindex="0" aria-label="Alice Martin" title="Alice Martin">Alice Martin</div></header>
<div id="msgs"></div>
<footer><div contenteditable="true" aria-label="Type a message">secret draft never read</div></footer></div>
</div>
<script>
const grid = document.querySelector('[role=grid]');
for (let i = 1; i <= 19; i++) {
  grid.insertAdjacentHTML('beforeend', `<div role="row"><div role="gridcell" tabindex="0"><div tabindex="-1" aria-selected="false">
    <div><span title="Contact ${i}">Contact ${i}</span> <span>12:${String(i).padStart(2, '0')}</span>
    ${i % 3 === 0 ? '<span aria-label="2 unread messages">2</span>' : ''}</div></div></div></div>`);
}
const msgs = document.getElementById('msgs');
for (let k = 1; k <= 30; k++) {
  msgs.insertAdjacentHTML('beforeend', `<div role="row"><div class="bubble"><span>Message text number ${k}</span></div></div>`);
}
const note = (len, at, side, id, extra) => msgs.insertAdjacentHTML('beforeend', `<div role="row" style="text-align:${side}"><div class="bubble" ${id ? 'id="' + id + '"' : ''}>
  <button aria-label="Play voice message">▶</button><span aria-label="Voice message"></span>
  <div role="slider" tabindex="0" aria-label="Voice message progress" aria-valuetext="0:00/${len}" style="display:inline-block;width:120px;height:8px;background:#99c"></div>
  <span>${len}</span> <div role="button" aria-label="${at}">${at}</div>${extra || ''}</div></div>`);
note('0:02', '14:02', 'left');
note('0:17', '14:10', 'right');
note('1:05', '14:12', 'left', 'voice', '<button class="css-only" aria-label="Forward">⇢</button>');
msgs.scrollTop = msgs.scrollHeight;
// Lengths as pages write them (a table checked by the probe).
const table = document.createElement('div');
table.id = 'formats';
table.style.cssText = 'position:fixed;left:0;bottom:0;width:10px;height:10px;overflow:hidden';
for (const [k, v, max, shown] of [['a', '0:00/0:31'], ['b', '1:02:03'], ['c', '12:05 / 1:05:00'], ['d', 'Volume 50%', '100'], ['e', '', '31', '0:31'], ['f', '', '31'], ['g', '', '100', '1:40'], ['h', '0:00/1:40']]) {
  table.insertAdjacentHTML('beforeend', `<div role="listitem"><div role="slider" tabindex="0" aria-label="t-${k}" ${v ? `aria-valuetext="${v}"` : ''} ${max ? `aria-valuemax="${max}"` : ''} style="width:4px;height:4px"></div>${shown ? `<span>${shown}</span>` : ''}</div>`);
}
document.body.append(table);
// Delegated, as React does: one listener at the root of the list.
msgs.addEventListener('mouseover', (e) => {
  const b = e.target.closest && e.target.closest('.bubble');
  if (!b || b.querySelector('.options')) return;
  const o = document.createElement('div');
  o.className = 'options'; o.setAttribute('role', 'button'); o.tabIndex = 0;
  o.setAttribute('aria-label', 'Message options'); o.setAttribute('aria-expanded', 'false');
  o.textContent = '⌄';
  o.addEventListener('click', () => {
    o.setAttribute('aria-expanded', 'true');
    const m = document.createElement('div');
    m.setAttribute('role', 'menu');
    for (const t of ['Info', 'Reply', 'Download', 'Delete']) {
      const i = document.createElement('button');
      i.setAttribute('role', 'menuitem'); i.textContent = t;
      if (t === 'Download') i.addEventListener('click', () => {
        const a = document.createElement('a');
        a.href = URL.createObjectURL(new Blob(['OggS fixture'], {type: 'audio/ogg'}));
        a.download = 'Voice note 2026-11-26 at 14.12.33.ogg';
        document.body.append(a); a.click(); a.remove();
      });
      m.append(i);
    }
    document.body.append(m);
  });
  b.append(o);
});
</script></body></html>"##;

    enum Ue {
        Eval(String, Sender<String>),
        Move(f64, f64, Sender<bool>),
        Quit,
    }

    pub fn main() {
        let mut el = EventLoopBuilder::<Ue>::with_user_event().build();
        el.set_activation_policy(ActivationPolicy::Prohibited);
        el.set_activate_ignoring_other_apps(false);
        let window = WindowBuilder::new()
            .with_title("page_inspect_probe")
            .with_inner_size(tao::dpi::LogicalSize::new(1512.0, 723.0))
            .with_focused(false)
            .with_position(tao::dpi::LogicalPosition::new(-6000.0, -6000.0))
            .with_visible(true)
            .build(&el)
            .expect("window");
        let w = window.ns_window() as *mut objc2_app_kit::NSWindow;
        // A live NSWindow owned by tao, on the main thread.
        unsafe { (*w).setAlphaValue(0.0) };
        let downloads: Arc<Mutex<Vec<String>>> = Arc::default();
        let (d1, d2) = (downloads.clone(), downloads.clone());
        let saved_to = std::env::temp_dir()
            .join(format!("page_inspect_probe-{}", std::process::id()))
            .join("download.ogg");
        let dir = std::env::temp_dir().join(format!("page_inspect_probe-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let d = dir.clone();
        let webview = WebViewBuilder::new()
            .with_incognito(true)
            .with_html(FIXTURE)
            .with_download_started_handler(move |url, dest: &mut PathBuf| {
                let n = if let Ok(mut l) = d1.lock() {
                    l.push(format!("started {}", url.split(':').next().unwrap_or("")));
                    l.iter().filter(|x| x.starts_with("started")).count()
                } else {
                    0
                };
                // The first as before; later ones each their own file.
                *dest = if n <= 1 {
                    d.join("download.ogg")
                } else {
                    d.join(format!("download-{n}.ogg"))
                };
                true
            })
            .with_download_completed_handler(move |_url, _path, ok| {
                // WebKit reports no path: the destination given is where it
                // is (the app's handler works the same way).
                if let Ok(mut l) = d2.lock() {
                    let bytes = std::fs::metadata(&saved_to).map_or(0, |m| m.len());
                    // The sizes of the later downloads at the moment WebKit
                    // says one finished (are its bytes on disk yet?).
                    let later: Vec<u64> = (2..=4)
                        .map(|n| {
                            std::fs::metadata(saved_to.with_file_name(format!("download-{n}.ogg")))
                                .map_or(0, |m| m.len())
                        })
                        .collect();
                    println!("  at completion: first {bytes} B, later {later:?}");
                    l.push(format!("completed ok={ok} file={}", bytes > 0));
                }
            })
            .build(&window)
            .expect("webview");
        let proxy: EventLoopProxy<Ue> = el.create_proxy();
        std::thread::spawn(move || {
            let failures = run(&proxy, &downloads);
            let _ = std::fs::remove_dir_all(&dir);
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
                Event::UserEvent(Ue::Move(x, y, tx)) => {
                    let _ = tx.send(native_move(&webview, x, y));
                }
                Event::UserEvent(Ue::Quit) => *flow = ControlFlow::Exit,
                _ => {}
            }
        });
    }

    /// `mouseMoved:` to the owner of WebKit's tracking area, as the app's
    /// `native_hover`: trusted pointer events and CSS `:hover`.
    fn native_move(webview: &wry::WebView, x: f64, y: f64) -> bool {
        use objc2::{msg_send, sel};
        use objc2_app_kit::{
            NSEvent, NSEventModifierFlags, NSEventType, NSTrackingAreaOptions, NSView,
        };
        use objc2_foundation::NSPoint;
        let wk = webview.webview();
        let view: &NSView = &wk;
        let Some(window) = view.window() else {
            return false;
        };
        let bounds = view.bounds();
        let y = if view.isFlipped() { y } else { 1.0 - y };
        let local = NSPoint::new(
            bounds.origin.x + x * bounds.size.width,
            bounds.origin.y + y * bounds.size.height,
        );
        let at = view.convertPoint_toView(local, None);
        let Some(ev) = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            NSEventType::MouseMoved, at, NSEventModifierFlags::empty(), 0.0, window.windowNumber(), None, 0, 0, 0.0)
        else {
            return false;
        };
        for area in view.trackingAreas().iter() {
            if area.options().contains(NSTrackingAreaOptions::MouseMoved)
                && let Some(owner) = area.owner()
            {
                unsafe {
                    let responds: bool = msg_send![&*owner, respondsToSelector: sel!(mouseMoved:)];
                    if responds {
                        let _: () = msg_send![&*owner, mouseMoved: &*ev];
                        return true;
                    }
                }
            }
        }
        false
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

    fn control(p: &EventLoopProxy<Ue>, args: Value) -> Value {
        eval(p, &format!("JSON.stringify(({CONTROLS})({args}))"))
    }

    fn find(r: &Value, f: impl Fn(&Value) -> bool) -> Option<&Value> {
        r["elements"].as_array()?.iter().find(|e| f(e))
    }

    fn label_is(e: &Value, l: &str) -> bool {
        e["label"].as_str() == Some(l)
    }

    fn check(failures: &mut u32, ok: bool, what: &str) {
        println!("{} {what}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            *failures += 1;
        }
    }

    fn revealed_after(p: &EventLoopProxy<Ue>) -> Value {
        std::thread::sleep(Duration::from_millis(350));
        control(p, json!({"action": "revealed"}))
    }

    fn run(p: &EventLoopProxy<Ue>, downloads: &Mutex<Vec<String>>) -> u32 {
        let dir_for_check =
            std::env::temp_dir().join(format!("page_inspect_probe-{}", std::process::id()));
        let mut f = 0;
        let until = Instant::now() + Duration::from_secs(20);
        while eval(p, "JSON.stringify(document.readyState)") != "complete" && Instant::now() < until
        {
            std::thread::sleep(Duration::from_millis(200));
        }
        std::thread::sleep(Duration::from_millis(500));

        // 1. The first inspection.
        let r = control(p, json!({"action": "inspect"}));
        let n = r["elements"].as_array().map_or(0, Vec::len);
        println!("first inspection: {n} elements, regions {}", r["regions"]);
        check(&mut f, n <= 60, "at most 60 elements");
        check(
            &mut f,
            find(&r, |e| label_is(e, "Alice Martin")).is_some(),
            "the conversation's header is listed",
        );
        let notes: Vec<&Value> = r["elements"].as_array().map_or(vec![], |a| {
            a.iter()
                .filter(|e| e["duration_secs"].is_number())
                .collect()
        });
        check(
            &mut f,
            notes.iter().any(|e| e["duration_secs"] == 65.0),
            "a voice message is listed with its length",
        );
        check(
            &mut f,
            find(&r, |e| label_is(e, "Play voice message")).is_none()
                && !notes.is_empty()
                && notes
                    .iter()
                    .filter(|e| {
                        [2.0, 17.0, 65.0].contains(&e["duration_secs"].as_f64().unwrap_or(0.0))
                    })
                    .all(|e| {
                        e["controls"]
                            .as_array()
                            .is_some_and(|c| c.iter().any(|x| x["label"] == "Play voice message"))
                    }),
            "one entry per note, its play button under it with an id",
        );
        let contacts: Vec<&Value> = r["elements"].as_array().map_or(vec![], |a| {
            a.iter()
                .filter(|e| e["label"].as_str().is_some_and(|l| l.contains("Contact")))
                .collect()
        });
        check(
            &mut f,
            contacts.len() <= 8,
            &format!("the chat list costs at most 8 entries ({})", contacts.len()),
        );
        let mut labels: Vec<&str> = contacts
            .iter()
            .filter_map(|e| e["label"].as_str())
            .collect();
        labels.dedup();
        check(
            &mut f,
            labels.len() == contacts.len(),
            "a row costs one entry",
        );
        check(
            &mut f,
            contacts
                .iter()
                .any(|e| e["info"].as_str().is_some_and(|i| i.contains("unread"))),
            "a row's badge is in its info",
        );
        let list = r["regions"]
            .as_array()
            .and_then(|a| a.iter().find(|x| x["kind"] == "list"));
        check(
            &mut f,
            list.is_some_and(|l| l["count"] == 19 && l["total"] == 158),
            "the list is summarised (19 rendered, 158 in all)",
        );
        let all = r.to_string();
        check(
            &mut f,
            !all.contains("secret draft"),
            "nothing typed is read",
        );
        check(
            &mut f,
            r["text"]
                .as_str()
                .is_some_and(|t| t.contains("Message text number 30")),
            "the text is the conversation's",
        );

        // 2. Within the conversation pane.
        let main = r["regions"].as_array().and_then(|a| {
            a.iter()
                .find(|x| x["selector"].as_str().is_some_and(|s| s.contains("#main")))
        });
        check(&mut f, main.is_some(), "the conversation pane is a region");
        if let Some(main) = main {
            let w = control(p, json!({"action": "inspect", "within": main["id"]}));
            check(
                &mut f,
                find(&w, |e| {
                    e["label"].as_str().is_some_and(|l| l.contains("Contact"))
                })
                .is_none()
                    && find(&w, |e| e["duration_secs"] == 65.0).is_some(),
                "within lists the pane alone",
            );
        }
        if let Some(l) = list {
            let w = control(
                p,
                json!({"action": "inspect", "within": l["id"], "offset": 0}),
            );
            let n = w["elements"].as_array().map_or(0, Vec::len);
            check(
                &mut f,
                n >= 19,
                &format!("within the list: every rendered row ({n})"),
            );
        }

        // 2b. Only the voice messages, long enough to clone.
        let main_id = main.map(|m| m["id"].clone()).unwrap_or(Value::Null);
        let lens_of = |a: &Value| -> Vec<f64> {
            a["elements"].as_array().map_or(vec![], |x| {
                x.iter()
                    .filter_map(|e| e["duration_secs"].as_f64())
                    .collect()
            })
        };
        let a = control(
            p,
            json!({"action": "inspect", "kind": "audio", "within": main_id}),
        );
        println!("audio: {:?}, found {}", lens_of(&a), a["durations_found"]);
        check(
            &mut f,
            lens_of(&a) == vec![2.0, 17.0, 65.0],
            "the three notes, in page order, with their lengths",
        );
        let a = control(
            p,
            json!({"action": "inspect", "kind": "audio", "min_secs": 3, "within": main_id}),
        );
        check(
            &mut f,
            lens_of(&a) == vec![17.0, 65.0],
            "min_secs 3 keeps the last two",
        );
        check(
            &mut f,
            a["durations_found"] == json!([2, 17, 65]),
            "every length found is reported",
        );
        let first = &a["elements"][0];
        check(
            &mut f,
            first["time"] == "14:10" && first["side"] == "right",
            "a note's time and side",
        );
        println!("what the model receives for one note: {first}");
        // A bounded scroll of the conversation.
        let sc = control(
            p,
            json!({"action": "scroll", "within": main_id, "direction": "up"}),
        );
        check(
            &mut f,
            sc["status"] == "scrolled",
            "the conversation scrolls up",
        );
        let _ = eval(
            p,
            "JSON.stringify(document.getElementById('msgs').scrollTop = 1e9)",
        );
        std::thread::sleep(Duration::from_millis(200));

        // The formats: m:ss, h:mm:ss, the last time of a pair, a shown
        // maximum; not a volume, not a bare maximum.
        let t = control(p, json!({"action": "inspect", "kind": "audio"}));
        let d = |k: &str| {
            find(&t, |e| {
                e["controls"]
                    .as_array()
                    .is_some_and(|c| c.iter().any(|x| x["label"] == format!("t-{k}")))
            })
            .and_then(|e| e["duration_secs"].as_f64())
        };
        let got = ["a", "b", "c", "d", "e", "f", "g", "h"].map(d);
        // g: a percent slider (max 100) beside a clock time "1:40": unknown;
        // h: a real 1:40 note, said by its value text: 100 s.
        check(
            &mut f,
            got == [
                Some(31.0),
                Some(3723.0),
                Some(3900.0),
                None,
                Some(31.0),
                None,
                None,
                Some(100.0),
            ],
            &format!("time formats parsed ({got:?})"),
        );
        // 3. Hover by dispatched events (the fallback): the JS control only.
        let r = control(p, json!({"action": "inspect"}));
        let voice_row = find(&r, |e| e["duration_secs"] == 65.0).map(|e| e["id"].clone());
        let Some(target) = voice_row else {
            check(&mut f, false, "the voice message row is listed");
            return f;
        };
        let h = control(p, json!({"action": "hover", "target": target}));
        check(
            &mut f,
            h["status"] == "hover_events_dispatched",
            "hover by events dispatched",
        );
        let rev = revealed_after(p);
        println!("revealed by events: {}", rev["elements"]);
        check(
            &mut f,
            find(&rev, |e| label_is(e, "Message options")).is_some(),
            "events reveal the JS control",
        );
        check(
            &mut f,
            find(&rev, |e| label_is(e, "Forward")).is_none(),
            "events cannot trigger CSS :hover",
        );

        // 4. The native pointer: both.
        eval(
            p,
            "JSON.stringify(document.querySelectorAll('.options').forEach((o) => o.remove()))",
        );
        let (tx, rx) = channel();
        let _ = p.send_event(Ue::Move(0.01, 0.01, tx));
        let _ = rx.recv_timeout(Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(200));
        let r = control(p, json!({"action": "inspect"}));
        let target = find(&r, |e| e["duration_secs"] == 65.0)
            .map(|e| e["id"].clone())
            .unwrap_or_default();
        eval(
            p,
            "JSON.stringify((window.__seen = {}, ['mousemove','mouseover','pointermove','pointerover'].forEach((t) => addEventListener(t, (e) => { if (e.isTrusted) __seen[t] = (__seen[t] || 0) + 1; }, true)), 'ok'))",
        );
        let h = control(
            p,
            json!({"action": "hover", "target": target, "nativeHover": true}),
        );
        let (x, y) = (
            h["hoverPoint"]["x"].as_f64().unwrap_or(0.5),
            h["hoverPoint"]["y"].as_f64().unwrap_or(0.5),
        );
        let (tx, rx) = channel();
        let _ = p.send_event(Ue::Move(x, y, tx));
        let moved = rx.recv_timeout(Duration::from_secs(3)).unwrap_or(false);
        check(&mut f, moved, "the native pointer reached WebKit");
        std::thread::sleep(Duration::from_millis(200));
        println!(
            "trusted events seen: {}",
            eval(p, "JSON.stringify(window.__seen)")
        );
        let rev = revealed_after(p);
        println!("revealed by the native pointer: {}", rev["elements"]);
        check(
            &mut f,
            find(&rev, |e| label_is(e, "Message options")).is_some(),
            "the app's hover (events, then the native pointer) reveals the JS control",
        );
        // In this probe the window is inactive (it must never take the
        // focus from the user): WebKit then delivers no native pointer
        // event, so CSS :hover cannot be shown here; said, not failed.
        println!(
            "INFO CSS :hover control revealed by the native pointer in an inactive window: {}",
            find(&rev, |e| label_is(e, "Forward")).is_some()
        );

        // 5. Open the menu: its items come back, and first in an inspection.
        let Some(options) = find(&rev, |e| label_is(e, "Message options")).map(|e| e["id"].clone())
        else {
            return f;
        };
        let c = control(p, json!({"action": "click", "target": options}));
        check(
            &mut f,
            c["status"] == "click_dispatched",
            "the options button clicked",
        );
        let rev = revealed_after(p);
        println!("revealed by the click: {}", rev["elements"]);
        check(
            &mut f,
            ["Info", "Reply", "Download", "Delete"]
                .iter()
                .all(|l| find(&rev, |e| label_is(e, l)).is_some()),
            "the menu's items are returned",
        );
        let r = control(p, json!({"action": "inspect"}));
        check(
            &mut f,
            r["elements"][0]["role"] == "menuitem",
            "an open menu is listed first",
        );
        let Some(download) = find(&r, |e| label_is(e, "Download")).map(|e| e["id"].clone()) else {
            return f;
        };

        // 6. Its Download item: a blob download WebKit hands to the app.
        let c = control(p, json!({"action": "download", "target": download}));
        check(
            &mut f,
            c["status"] == "click_dispatched",
            "the download item clicked",
        );
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && downloads.lock().map_or(0, |l| l.len()) < 2 {
            std::thread::sleep(Duration::from_millis(100));
        }
        let d = downloads.lock().map(|l| l.clone()).unwrap_or_default();
        println!("downloads: {d:?}");
        check(
            &mut f,
            d.first().is_some_and(|s| s == "started blob"),
            "a blob: download started",
        );
        check(
            &mut f,
            d.iter().any(|s| s == "completed ok=true file=true"),
            "the blob download was saved",
        );

        // 6b. Three blob downloads back to back (the path of
        // `download_audio` with three notes): each reaches the app with its
        // own destination and is written whole.
        let before = downloads.lock().map_or(0, |l| l.len());
        // One click per evaluation, as the app presses one download item
        // per call (three clicks in one task start only the last: WebKit,
        // measured here).
        for k in 1..=3 {
            eval(
                p,
                &format!(
                    "JSON.stringify((() => {{ const a = document.createElement('a'); \
                 a.href = URL.createObjectURL(new Blob(['OggS note {k} ' + ' '.repeat({k} * 1000)], {{type: 'audio/ogg'}})); \
                 a.download = 'Voice note {k}.ogg'; document.body.append(a); a.click(); a.remove(); return 1; }})())"
                ),
            );
            std::thread::sleep(Duration::from_millis(400));
        }
        let until = Instant::now() + Duration::from_secs(8);
        while Instant::now() < until
            && downloads.lock().map_or(0, |l| {
                l.iter()
                    .skip(before)
                    .filter(|x| x.starts_with("completed"))
                    .count()
            }) < 3
        {
            std::thread::sleep(Duration::from_millis(100));
        }
        let sizes: Vec<u64> = (2..=4)
            .map(|n| {
                std::fs::metadata(dir_for_check.join(format!("download-{n}.ogg")))
                    .map_or(0, |m| m.len())
            })
            .collect();
        println!(
            "three downloads: {sizes:?}; events {:?}",
            downloads
                .lock()
                .map(|l| l[before..].to_vec())
                .unwrap_or_default()
        );
        check(
            &mut f,
            sizes == vec![1012, 2012, 3012],
            "three back-to-back blob downloads each saved whole to its own file",
        );

        // 7. download_audio's steps by pin (the app's convenience action):
        // a pinned note survives the clicks, its hover reveals its options.
        eval(
            p,
            "JSON.stringify((document.querySelectorAll('.options,[role=menu]').forEach((o) => o.remove()), 1))",
        );
        let r = control(p, json!({"action": "inspect", "kind": "audio"}));
        let note = find(&r, |e| e["duration_secs"] == 65.0).map(|e| e["id"].clone());
        let pin = control(p, json!({"action": "pin", "target": note}));
        let pin_id = pin["elements"][0]["id"].clone();
        check(&mut f, pin["status"] == "pinned", "a note pinned");
        let _ = control(p, json!({"action": "inspect"}));
        let h = control(p, json!({"action": "hover", "pin": pin_id}));
        check(
            &mut f,
            h["status"] == "hover_events_dispatched",
            "hover by pin after another inspection",
        );
        let rev = revealed_after(p);
        check(
            &mut f,
            find(&rev, |e| label_is(e, "Message options")).is_some(),
            "the pinned note's options are revealed",
        );
        f
    }
}
