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

//! The voice message's file fallback (`voice_message::run_file`, the hook's
//! file ops in `src/page_mic.js`, `preview_state` in `src/page_controls.js`)
//! in a real WKWebView configured like the page view, on local fixture
//! composers served from 127.0.0.1: one takes a dropped file, one a pasted
//! file, one only a file through its own `input[type=file]` that accepts
//! audio (beside an image-only one, never used); each shows a preview with
//! a caption box, a "view once" toggle (a decoy), Cancel and Send. Then a
//! document (a PDF, sent as it is): set on the page's input that takes PDFs
//! beside an audio-only one (never used), and dropped. The last composer
//! takes nothing. Checks: the file the page sent equals the armed file
//! (size and SHA-256), Send pressed once and the toggle never, the caption
//! left empty; the composer that takes nothing: failure, nothing sent.
//!
//! ```sh
//! cargo run -p clone-studio --example page_file_probe
//! ```
//! macOS only. The window is never shown nor activated; nothing is played.

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("page_file_probe: macOS only");
}

#[cfg(target_os = "macos")]
fn main() {
    probe::main();
}

#[cfg(target_os = "macos")]
mod probe {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Mutex;
    use std::sync::mpsc::{Sender, channel};
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use tao::event::Event;
    use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
    use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
    use tao::window::WindowBuilder;
    use wry::{PermissionKind, PermissionResponse, WebViewBuilder};

    const CONTROLS: &str = include_str!("../src/page_controls.js");
    const MIC: &str = include_str!("../src/page_mic.js");
    const PACKETS: &[u8] = include_bytes!("../../crates/engine/testdata/opus/packets-440hz.bin");

    /// The shared part: the conversation, the composer, the preview (shown
    /// for a file), the hash of what Send sends.
    const BASE: &str = r##"<!doctype html><html><head><meta charset="utf-8"><title>Chat</title>
<style>body{margin:0;font:14px sans-serif} main{height:120px} footer{padding:8px}
#box{min-height:30px;border:1px solid #888} dialog{position:fixed;inset:40px}</style></head><body>
<header><div role="heading" aria-level="2">Alice Taylor</div></header>
<section id="pane"><main id="log"><div role="row">Hello</div></main>
<footer><button type="button" aria-label="Attach" aria-haspopup="menu">+</button>
<div id="box" contenteditable="true" role="textbox" aria-label="Type a message"></div>
<input type="file" accept="image/*" hidden id="img">__EXTRA__</footer></section>
<script>
window.__r = {sent: 0, toggled: 0, cancelled: 0, file: null, caption: null};
const hex = (b) => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, '0')).join('');
const preview = (f) => {
  const d = document.createElement('div');
  d.setAttribute('role', 'dialog');
  d.innerHTML = '<div contenteditable="true" aria-label="Add a caption" id="cap"></div>' +
    '<button type="button" aria-label="View once" aria-pressed="false" id="once">1</button>' +
    '<button type="button" aria-label="Cancel" id="cancel">x</button>' +
    '<button type="button" aria-label="Send" id="send">&gt;</button>';
  document.body.append(d);
  d.querySelector('#once').onclick = () => window.__r.toggled++;
  d.querySelector('#cancel').onclick = () => { window.__r.cancelled++; d.remove(); };
  d.querySelector('#send').onclick = async () => {
    window.__r.sent++;
    window.__r.caption = d.querySelector('#cap').textContent;
    const buf = await f.arrayBuffer();
    window.__r.file = {name: f.name, type: f.type, size: buf.byteLength, sha: hex(await crypto.subtle.digest('SHA-256', buf))};
    d.remove();
    const row = document.createElement('div');
    row.setAttribute('role', 'row');
    row.textContent = f.name;
    document.getElementById('log').append(row);
  };
};
__SCRIPT__
</script></body></html>"##;

    fn page(kind: &str) -> String {
        let (extra, script) = match kind {
            "drop" => (
                "",
                "const p = document.getElementById('pane');\n\
                 p.addEventListener('dragover', (e) => { if ([...e.dataTransfer.types].includes('Files')) e.preventDefault(); });\n\
                 p.addEventListener('drop', (e) => { e.preventDefault(); preview(e.dataTransfer.files[0]); });",
            ),
            "paste" => (
                "",
                "document.getElementById('box').addEventListener('paste', (e) => {\n\
                 const f = e.clipboardData && e.clipboardData.files[0]; if (f) { e.preventDefault(); preview(f); } });",
            ),
            "input" => (
                r#"<input type="file" accept="audio/*,.ogg" hidden id="aud">"#,
                "document.getElementById('aud').addEventListener('change', (e) => preview(e.target.files[0]));\n\
                 document.getElementById('img').addEventListener('change', () => { window.__r.image = true; });",
            ),
            // A document: the page's input that takes PDFs is the one set,
            // never the audio-only one beside it.
            "doc-input" => (
                r#"<input type="file" accept="audio/*" hidden id="aud"><input type="file" accept="application/pdf,.pdf" hidden id="doc">"#,
                "document.getElementById('doc').addEventListener('change', (e) => preview(e.target.files[0]));\n\
                 document.getElementById('aud').addEventListener('change', () => { window.__r.audioInput = true; });\n\
                 document.getElementById('img').addEventListener('change', () => { window.__r.image = true; });",
            ),
            "doc-drop" => (
                "",
                "const p = document.getElementById('pane');\n\
                 p.addEventListener('dragover', (e) => { if ([...e.dataTransfer.types].includes('Files')) e.preventDefault(); });\n\
                 p.addEventListener('drop', (e) => { e.preventDefault(); preview(e.dataTransfer.files[0]); });",
            ),
            _ => ("", ""),
        };
        BASE.replace("__EXTRA__", extra)
            .replace("__SCRIPT__", script)
    }

    enum Ue {
        Eval(String, Sender<String>),
        Load(String),
        Quit,
    }

    fn serve() -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = l.local_addr().expect("addr").port();
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                let kind = head
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .trim_start_matches('/')
                    .to_string();
                let body = page(&kind);
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        port
    }

    pub fn main() {
        let port = serve();
        let name = format!("__cs{}", cs_server::token::random_hex(16).expect("random"));
        let key = cs_server::token::random_hex(16).expect("random");
        let mic = MIC
            .replace("__CS_MIC_NAME__", &name)
            .replace("__CS_MIC_KEY__", &key);
        let mut el = EventLoopBuilder::<Ue>::with_user_event().build();
        el.set_activation_policy(ActivationPolicy::Prohibited);
        el.set_activate_ignoring_other_apps(false);
        let window = WindowBuilder::new()
            .with_visible(false)
            .with_focused(false)
            .build(&el)
            .expect("window");
        let webview = WebViewBuilder::new()
            .with_incognito(true)
            .with_initialization_script(mic)
            .with_permission_handler(|_: PermissionKind| PermissionResponse::Deny)
            .with_url(format!("http://127.0.0.1:{port}/none"))
            .build(&window)
            .expect("webview");
        let proxy = el.create_proxy();
        std::thread::spawn(move || {
            let f = run(&proxy, &name, &key, port);
            if f > 0 {
                eprintln!("{f} check(s) failed");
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
                Event::UserEvent(Ue::Load(url)) => {
                    let _ = webview.load_url(&url);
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

    fn control(p: &EventLoopProxy<Ue>, args: Value) -> Value {
        eval(p, &format!("JSON.stringify(({CONTROLS})({args}))"))
    }

    fn mic(p: &EventLoopProxy<Ue>, name: &str, key: &str, msg: Value) -> Value {
        eval(
            p,
            &format!(
                "JSON.stringify(window[{name:?}] ? window[{name:?}]({key:?}, {msg}) : 'no hook')"
            ),
        )
    }

    struct Ops<'a> {
        p: &'a EventLoopProxy<Ue>,
        name: &'a str,
        key: &'a str,
        url: String,
    }

    #[async_trait::async_trait]
    impl clone_studio_lib::voice_message_probe::PageOps for Ops<'_> {
        fn url(&self) -> Option<String> {
            Some(self.url.clone())
        }
        async fn controls(&self, args: Value) -> cs_server::ApiResult<Value> {
            Ok(control(self.p, args))
        }
        async fn mic(&self, msg: Value) -> cs_server::ApiResult<Value> {
            Ok(mic(self.p, self.name, self.key, msg))
        }
    }

    fn check(f: &mut u32, ok: bool, what: &str) {
        println!("{} {what}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            *f += 1;
        }
    }

    fn wait_loaded(p: &EventLoopProxy<Ue>) {
        let until = Instant::now() + Duration::from_secs(20);
        while eval(p, "JSON.stringify(document.readyState)") != "complete" && Instant::now() < until
        {
            std::thread::sleep(Duration::from_millis(150));
        }
        std::thread::sleep(Duration::from_millis(300));
    }

    /// The real Ogg file the app would attach: the web engine's packets
    /// (the cs-engine fixture), muxed by the app's muxer.
    fn ogg() -> Vec<u8> {
        let mut packets = Vec::new();
        let mut at = 0;
        while at + 2 <= PACKETS.len() {
            let n = usize::from(u16::from_le_bytes([PACKETS[at], PACKETS[at + 1]]));
            packets.push(PACKETS[at + 2..at + 2 + n].to_vec());
            at += 2 + n;
        }
        cs_engine::media::ogg_opus::mux(None, 1, 48_000, &packets, 72_000, 9, "probe").expect("mux")
    }

    fn run(p: &EventLoopProxy<Ue>, name: &str, key: &str, port: u16) -> u32 {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let audio = ogg();
        // A small PDF: sent as it is, never decoded.
        let pdf =
            b"%PDF-1.4\n1 0 obj << /Type /Catalog >> endobj\ntrailer << /Root 1 0 R >>\n%%EOF\n"
                .to_vec();
        let hex = |b: &[u8]| -> String {
            Sha256::digest(b)
                .iter()
                .map(|x| format!("{x:02x}"))
                .collect()
        };
        let mut f = 0;
        let env = {
            wait_loaded(p);
            eval(
                p,
                "JSON.stringify({dt: typeof DataTransfer, drag: typeof DragEvent, clip: typeof ClipboardEvent, \
                 dtAdd: (() => { try { const d = new DataTransfer(); d.items.add(new File(['x'], 'a.ogg', {type: 'audio/ogg'})); return d.files.length; } catch (e) { return String(e); } })(), \
                 dragData: (() => { try { const d = new DataTransfer(); return new DragEvent('drop', {dataTransfer: d}).dataTransfer === d; } catch (e) { return String(e); } })(), \
                 clipData: (() => { try { const d = new DataTransfer(); return new ClipboardEvent('paste', {clipboardData: d}).clipboardData === d; } catch (e) { return String(e); } })()})",
            )
        };
        println!("engine: {env}");
        for kind in ["drop", "paste", "input", "doc-input", "doc-drop", "none"] {
            let doc = kind.starts_with("doc-");
            let (bytes, fname, mime) = if doc {
                (pdf.clone(), "Notes.pdf", "application/pdf")
            } else {
                (audio.clone(), "Message.ogg", "audio/ogg")
            };
            let sha = hex(&bytes);
            let url = format!("http://127.0.0.1:{port}/{kind}");
            let _ = p.send_event(Ue::Load(url.clone()));
            let until = Instant::now() + Duration::from_secs(10);
            while eval(p, "JSON.stringify(location.href)") != url.as_str() && Instant::now() < until
            {
                std::thread::sleep(Duration::from_millis(100));
            }
            wait_loaded(p);
            let found = control(p, json!({"action": "find_compose"}));
            if found["box"].is_null() {
                println!(
                    "{kind}: layout {}",
                    eval(
                        p,
                        "JSON.stringify({h: innerHeight, w: innerWidth, url: location.href, r: document.getElementById('box') && document.getElementById('box').getBoundingClientRect()})"
                    )
                );
            }
            let pin = control(p, json!({"action": "pin", "target": found["box"]}));
            let target = cs_server::workflows::voice_message::MessageTarget {
                site: "127.0.0.1".into(),
                url: url.clone(),
                chat: None,
                record_pin: String::new(),
                chat_pin: None,
                box_pin: pin["pin"].as_str().map(String::from),
            };
            let ops = Ops { p, name, key, url };
            let file = clone_studio_lib::voice_message_probe::AudioFile {
                bytes: bytes.clone(),
                name: fname.into(),
                mime: mime.into(),
            };
            let r = rt.block_on(clone_studio_lib::voice_message_probe::run_file(
                &ops,
                &target,
                &file,
                1.5,
                &tokio_util::sync::CancellationToken::new(),
                cs_lang::Lang::English,
            ));
            std::thread::sleep(Duration::from_millis(500));
            let page = eval(p, "JSON.stringify(window.__r)");
            println!("{kind}: composer {}, {r:?}; page {page}", found["status"]);
            if kind == "none" {
                check(
                    &mut f,
                    r.is_err() && page["sent"] == 0,
                    "none: refused, nothing sent",
                );
                continue;
            }
            check(
                &mut f,
                r.as_ref().is_ok_and(|s| s.verified),
                &format!("{kind}: sent and seen to go"),
            );
            check(
                &mut f,
                page["file"]["size"] == bytes.len() && page["file"]["sha"] == sha.as_str(),
                &format!("{kind}: the page sent the armed file (size and SHA-256)"),
            );
            check(
                &mut f,
                page["file"]["type"] == mime && page["file"]["name"] == fname,
                &format!("{kind}: its name and type"),
            );
            check(
                &mut f,
                page["sent"] == 1 && page["toggled"] == 0 && page["cancelled"] == 0,
                &format!("{kind}: Send once, the toggle and Cancel never"),
            );
            check(
                &mut f,
                page["caption"] == "",
                &format!("{kind}: the caption left empty"),
            );
            let st = mic(p, name, key, json!({"op": "file_status"}));
            check(
                &mut f,
                st["armed"] == false,
                &format!("{kind}: disarmed after"),
            );
            if kind == "doc-input" {
                check(
                    &mut f,
                    page["audioInput"].is_null() && page["image"].is_null(),
                    "doc-input: the audio-only and image-only inputs untouched",
                );
            }
            if kind == "input" {
                check(
                    &mut f,
                    page["image"].is_null(),
                    "input: the image-only input untouched",
                );
            }
        }
        // One offer per arming; a reload disarms.
        let _ = mic(
            p,
            name,
            key,
            json!({"op": "file_arm", "name": "a.ogg", "type": "audio/ogg", "size": 4, "timeout_secs": 30}),
        );
        let again = mic(
            p,
            name,
            key,
            json!({"op": "file_arm", "name": "a.ogg", "type": "audio/ogg", "size": 4, "timeout_secs": 30}),
        );
        check(&mut f, again["ok"] == false, "a second arming is refused");
        let bad = mic(p, "x", "wrong", json!({"op": "file_status"}));
        check(
            &mut f,
            bad == "no hook" || bad.is_null(),
            "a call without the key does nothing",
        );
        eval(p, "JSON.stringify((location.reload(), 1))");
        std::thread::sleep(Duration::from_millis(500));
        wait_loaded(p);
        let st = mic(p, name, key, json!({"op": "file_status"}));
        check(&mut f, st["armed"] == false, "a navigation disarms");
        f
    }
}
