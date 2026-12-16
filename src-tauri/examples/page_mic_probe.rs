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

//! The voice message's virtual microphone (`src/page_mic.js`) in a real
//! WKWebView configured like the page view (incognito, every microphone and
//! camera request denied by the host), on a local fixture page that records
//! like a web messenger: a "Voice message" button asks for the microphone,
//! records with `MediaRecorder` and, in parallel, with its own
//! `AudioContext` through an `AudioWorklet` and a `ScriptProcessor` (the two
//! ways web messengers feed their own encoders), shows a "Send" button, and
//! on Send keeps the recording as a blob. All of it served from 127.0.0.1
//! (a secure context, as the https sites are), no network, nothing
//! invented beyond a tone.
//!
//! The host side is the app's: the mic script injected at document start
//! with a random name and key, the speech (here a 440 Hz tone of 2.5 s at
//! 24 kHz) sent in base64 chunks by evaluated scripts, the controls pressed
//! with `page_controls.js` (`pin`, then `click` by pin; `mark`, then
//! `find_new` for the Send control that appears while recording). Checks:
//! the page view has `navigator.mediaDevices` in a secure context; unarmed,
//! the page's request is denied (the real microphone is never given);
//! armed, the recording (`MediaRecorder` blob decoded, worklet and
//! processor samples) holds the tone (frequency, voiced length within
//! 0.25 s), the track's settings look like a microphone; a second arming
//! is refused; one arming serves one request; a navigation disarms; a call
//! without the key does nothing.
//!
//! ```sh
//! cargo run -p clone-studio --example page_mic_probe
//! ```
//! macOS only. The window is never shown nor activated; nothing reaches
//! the speakers (the fixture's own graph ends in a gain of 0, the
//! microphone's graph is not connected to any output).

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("page_mic_probe: macOS only");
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

    use base64::Engine as _;
    use serde_json::{Value, json};
    use tao::event::Event;
    use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
    use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
    use tao::window::WindowBuilder;
    use wry::{PermissionKind, PermissionResponse, WebViewBuilder};

    const CONTROLS: &str = include_str!("../src/page_controls.js");
    const MIC: &str = include_str!("../src/page_mic.js");

    const FIXTURE: &str = r##"<!doctype html><html><head><meta charset="utf-8"><title>Messenger</title></head>
<body><header><div role="button" tabindex="0" aria-label="Alice Martin">Alice Martin</div></header>
<footer id="composer"><button id="rec" aria-label="Voice message">mic</button></footer>
<script>
window.__r = {log: [], done: false};
const analyse = (x, rate) => {
  // Voiced length (20 ms frames over 0.05 RMS) and the frequency by zero
  // crossings over the voiced frames.
  const n = Math.round(rate * 0.02);
  let voiced = 0, crossings = 0, voicedSamples = 0, peak = 0;
  for (let i = 0; i + n <= x.length; i += n) {
    let s = 0;
    for (let j = i; j < i + n; j++) s += x[j] * x[j];
    if (Math.sqrt(s / n) > 0.05) {
      voiced++;
      voicedSamples += n;
      for (let j = i + 1; j < i + n; j++) if ((x[j - 1] < 0) !== (x[j] < 0)) crossings++;
    }
  }
  for (const v of x) peak = Math.max(peak, Math.abs(v));
  return {secs: +(x.length / rate).toFixed(2), voiced_secs: +(voiced * 0.02).toFixed(2),
    hz: voicedSamples ? Math.round(crossings / 2 / (voicedSamples / rate)) : 0, peak: +peak.toFixed(3)};
};
const join = (parts) => {
  const out = new Float32Array(parts.reduce((a, p) => a + p.length, 0));
  let at = 0;
  for (const p of parts) { out.set(p, at); at += p.length; }
  return out;
};
document.getElementById('rec').addEventListener('click', async (ev) => {
  const R = window.__r;
  R.log.push('record clicked, trusted=' + ev.isTrusted);
  try {
    try { R.perm = (await navigator.permissions.query({name: 'microphone'})).state; } catch (e) { R.perm = 'error ' + e.name; }
    R.devices = (await navigator.mediaDevices.enumerateDevices()).map((d) => d.kind);
    const s = await navigator.mediaDevices.getUserMedia({audio: {echoCancellation: true, noiseSuppression: true}});
    R.gum = 'ok';
    const t = s.getAudioTracks()[0];
    R.label = t.label; R.settings = t.getSettings(); R.kind = t.kind; R.state = t.readyState;
    const chunks = [];
    const mr = new MediaRecorder(s);
    R.mime = mr.mimeType;
    mr.ondataavailable = (e) => { if (e.data.size) chunks.push(e.data); };
    mr.start(250);
    const ctx = new AudioContext();
    R.page_ctx = ctx.state;
    const mod = URL.createObjectURL(new Blob([`registerProcessor('cap', class extends AudioWorkletProcessor {
      process(i) { const c = i[0] && i[0][0]; if (c) this.port.postMessage(c.slice(0)); return true; } })`],
      {type: 'application/javascript'}));
    await ctx.audioWorklet.addModule(mod);
    const src = ctx.createMediaStreamSource(s);
    const node = new AudioWorkletNode(ctx, 'cap');
    const wk = [];
    node.port.onmessage = (e) => wk.push(e.data);
    const sp = ctx.createScriptProcessor(4096, 1, 1);
    const spk = [];
    sp.onaudioprocess = (e) => spk.push(e.inputBuffer.getChannelData(0).slice(0));
    const mute = ctx.createGain();
    mute.gain.value = 0;
    src.connect(node); node.connect(mute);
    src.connect(sp); sp.connect(mute);
    mute.connect(ctx.destination);
    R.page_ctx_after = ctx.state;
    const send = document.createElement('button');
    send.setAttribute('aria-label', 'Send');
    send.textContent = '>';
    send.addEventListener('click', () => {
      R.log.push('send clicked');
      mr.onstop = async () => {
        const blob = new Blob(chunks, {type: mr.mimeType});
        R.blob = {size: blob.size, type: blob.type};
        try {
          const dec = await ctx.decodeAudioData(await blob.arrayBuffer());
          R.recorded = analyse(dec.getChannelData(0), dec.sampleRate);
        } catch (e) { R.recorded = 'decode error ' + e.name; }
        R.worklet = analyse(join(wk), ctx.sampleRate);
        R.processor = analyse(join(spk), ctx.sampleRate);
        t.stop();
        ctx.close();
        R.done = true;
      };
      mr.stop();
      send.remove();
    });
    document.getElementById('composer').append(send);
  } catch (e) {
    R.gum = 'error ' + e.name;
    R.done = true;
  }
});
</script></body></html>"##;

    /// The shared part of the two recorder fixtures: the recording
    /// analysed (MediaRecorder blob decoded: its length and its voiced span).
    const ANALYSE: &str = r#"
window.__r = {done: false, clicks: {}};
const count = (id) => { window.__r.clicks[id] = (window.__r.clicks[id] || 0) + 1; };
const voiced = (x, rate) => {
  const n = Math.round(rate * 0.01);
  let first = -1, last = -1;
  for (let i = 0; i + n <= x.length; i += n) {
    let s = 0;
    for (let j = i; j < i + n; j++) s += x[j] * x[j];
    if (Math.sqrt(s / n) > 0.05) { if (first < 0) first = i; last = i + n; }
  }
  return {secs: +(x.length / rate).toFixed(3), voiced_secs: first < 0 ? 0 : +((last - first) / rate).toFixed(3)};
};
let rec = null;
const start = async () => {
  const s = await navigator.mediaDevices.getUserMedia({audio: true});
  const chunks = [];
  const mr = new MediaRecorder(s);
  mr.ondataavailable = (e) => { if (e.data.size) chunks.push(e.data); };
  mr.start(100);
  rec = {s, mr, chunks, at: performance.now()};
};
const finish = () => new Promise((done) => {
  const r = rec; rec = null;
  if (!r) return done();
  r.mr.onstop = async () => {
    const blob = new Blob(r.chunks, {type: r.mr.mimeType});
    const ctx = new AudioContext();
    try { window.__r.recorded = voiced((await ctx.decodeAudioData(await blob.arrayBuffer())).getChannelData(0), ctx.sampleRate); }
    catch (e) { window.__r.recorded = 'decode error ' + e.name; }
    r.s.getTracks().forEach((t) => t.stop());
    window.__r.done = true;
    done();
  };
  r.mr.stop();
});
"#;

    /// Click to start, as the real messenger records (measured): a click
    /// on the record control asks for the microphone; the row becomes
    /// cancel, an m:ss timer, pause, a view-once toggle and send; send or
    /// cancel bring the row back (drawn again).
    const CLICK: &str = r##"<!doctype html><html><head><meta charset="utf-8"><title>Chat</title></head><body>
<main><div role="row">Hello</div></main><footer><div id="row"></div></footer><script>__ANALYSE__
const row = document.getElementById('row');
const rest = () => {
  row.innerHTML = '<div contenteditable="true" role="textbox" aria-label="Type a message"></div><span id="slot"></span>';
  const outer = document.createElement('button');
  outer.setAttribute('aria-label', 'Voice message');
  const inner = document.createElement('button');
  inner.type = 'button'; inner.tabIndex = 0; inner.setAttribute('aria-label', 'Voice message'); inner.textContent = 'mic';
  outer.append(inner);
  document.getElementById('slot').replaceWith(outer);
  inner.addEventListener('click', async () => {
    count('record');
    await start();
    row.innerHTML = '<button type="button" aria-label="Cancel" id="cancel">x</button><span id="timer">0:00</span>' +
      '<button type="button" aria-label="Pause the recording" id="pause">||</button>' +
      '<button type="button" aria-label="Turn on view once" aria-pressed="false" id="once">1</button>' +
      '<button type="button" aria-label="Send" id="send">&gt;</button>';
    const t0 = performance.now();
    const tick = setInterval(() => { const t = Math.floor((performance.now() - t0) / 1000);
      const el = document.getElementById('timer'); if (el) el.textContent = Math.floor(t / 60) + ':' + String(t % 60).padStart(2, '0'); }, 200);
    for (const id of ['pause', 'once']) document.getElementById(id).addEventListener('click', () => count(id));
    document.getElementById('cancel').addEventListener('click', () => { count('cancel'); clearInterval(tick); rec.s.getTracks().forEach((t) => t.stop()); rec = null; rest(); });
    document.getElementById('send').addEventListener('click', async () => {
      count('send'); clearInterval(tick);
      // Uploading for a while, a transitional control at the end, before
      // the composer comes back.
      row.innerHTML = '<span>Sending</span><button type="button" aria-label="Sending" disabled>...</button>';
      await finish();
      setTimeout(rest, 2500);
    });
  });
};
rest();
</script></body></html>"##;

    /// Press and hold: records while the control is pressed, sends on
    /// release; a timer while held.
    const HOLD: &str = r##"<!doctype html><html><head><meta charset="utf-8"><title>Chat</title></head><body>
<main><div role="row">Hello</div></main><footer><div id="row">
<div contenteditable="true" role="textbox" aria-label="Type a message"></div>
<button type="button" tabindex="0" aria-label="Hold to record a voice message" id="rec">mic</button><span id="timer"></span>
</div></footer><script>__ANALYSE__
const b = document.getElementById('rec');
let tick = null;
let pressed = false;
b.addEventListener('pointerdown', async () => {
  count('down');
  pressed = true;
  await start();
  // Released while the microphone was being opened: nothing to keep.
  if (!pressed) { rec.s.getTracks().forEach((t) => t.stop()); rec = null; return; }
  const t0 = performance.now();
  tick = setInterval(() => { const t = Math.floor((performance.now() - t0) / 1000); document.getElementById('timer').textContent = '0:' + String(t).padStart(2, '0'); }, 200);
});
b.addEventListener('pointerup', async () => {
  count('up');
  pressed = false;
  clearInterval(tick);
  document.getElementById('timer').textContent = '';
  // Released at once: nothing worth sending (the click's release).
  if (rec && performance.now() - rec.at < 400) { rec.s.getTracks().forEach((t) => t.stop()); rec = null; return; }
  await finish();
});
</script></body></html>"##;

    /// Async WebAudio recorder (no MediaRecorder, AudioContext created after
    /// an async gap as an Opus WASM worker initialises, and worklet capture
    /// with and without a connection to ctx.destination).
    const ASYNC_WORKLET: &str = r##"<!doctype html><html><head><meta charset="utf-8"><title>Chat</title></head><body>
<main><div role="row">Hello</div></main><footer><div id="row"></div></footer><script>
window.__r = {done: false};
const analyse = (x, rate) => {
  const n = Math.round(rate * 0.02);
  let voiced = 0, peak = 0;
  for (let i = 0; i + n <= x.length; i += n) {
    let s = 0;
    for (let j = i; j < i + n; j++) s += x[j] * x[j];
    if (Math.sqrt(s / n) > 0.05) voiced++;
  }
  for (const v of x) peak = Math.max(peak, Math.abs(v));
  return {secs: +(x.length / rate).toFixed(2), voiced_secs: +(voiced * 0.02).toFixed(2), peak: +peak.toFixed(3)};
};
const join = (parts) => {
  const out = new Float32Array(parts.reduce((a, p) => a + p.length, 0));
  let at = 0;
  for (const p of parts) { out.set(p, at); at += p.length; }
  return out;
};
const row = document.getElementById('row');
row.innerHTML = '<div contenteditable="true" role="textbox" aria-label="Type a message"></div><button id="rec" type="button" aria-label="Voice message">mic</button>';
document.getElementById('rec').addEventListener('click', async () => {
  const s = await navigator.mediaDevices.getUserMedia({audio: true});
  // Simulate async worker/encoder initialisation after getUserMedia.
  await new Promise((r) => setTimeout(r, 80));
  // Test 16 kHz AudioContext (WhatsApp Web's Opus voice-note rate) + ScriptProcessor + AudioWorklet
  // + pre-created AudioContext + MediaRecorder(audio/webm;codecs=opus).
  const webmSupported = typeof MediaRecorder !== 'undefined' && MediaRecorder.isTypeSupported('audio/webm;codecs=opus');
  window.__r.webm_supported = webmSupported;
  let webmRec = null, webmChunks = [];
  if (webmSupported) {
    webmRec = new MediaRecorder(s, {mimeType: 'audio/webm;codecs=opus'});
    webmRec.ondataavailable = (e) => { if (e.data.size) webmChunks.push(e.data); };
    webmRec.start(250);
  }
  const ctx = new AudioContext({sampleRate: 16000});
  window.__r.ctx_rate = ctx.sampleRate;
  window.__r.ctx_before = ctx.state;
  const mod = URL.createObjectURL(new Blob([`registerProcessor('cap', class extends AudioWorkletProcessor {
    process(i) { const c = i[0] && i[0][0]; if (c) this.port.postMessage(c.slice(0)); return true; } })`],
    {type: 'application/javascript'}));
  await ctx.audioWorklet.addModule(mod);
  const src = ctx.createMediaStreamSource(s);
  const node = new AudioWorkletNode(ctx, 'cap');
  const wk = [];
  node.port.onmessage = (e) => wk.push(e.data);
  const sp = ctx.createScriptProcessor(4096, 1, 1);
  const spk = [];
  sp.onaudioprocess = (e) => spk.push(e.inputBuffer.getChannelData(0).slice(0));
  const mute = ctx.createGain();
  mute.gain.value = 0;
  src.connect(node); node.connect(mute);
  src.connect(sp); sp.connect(mute);
  mute.connect(ctx.destination);
  const node2 = new AudioWorkletNode(ctx, 'cap');
  const wk2 = [];
  node2.port.onmessage = (e) => wk2.push(e.data);
  src.connect(node2);
  window.__r.ctx_after = ctx.state;
  row.innerHTML = '<button type="button" aria-label="Cancel" id="cancel">x</button><span id="timer">0:00</span>' +
    '<button type="button" aria-label="Send" id="send">&gt;</button>';
  const t0 = performance.now();
  const tick = setInterval(() => { const t = Math.floor((performance.now() - t0) / 1000);
    const el = document.getElementById('timer'); if (el) el.textContent = Math.floor(t / 60) + ':' + String(t % 60).padStart(2, '0'); }, 200);
  document.getElementById('send').addEventListener('click', async () => {
    clearInterval(tick);
    if (webmRec && webmRec.state !== 'inactive') {
      await new Promise((res) => { webmRec.onstop = res; webmRec.stop(); });
      const blob = new Blob(webmChunks, {type: webmRec.mimeType});
      window.__r.webm_blob = {size: blob.size, type: blob.type};
      try {
        const dec = await ctx.decodeAudioData(await blob.arrayBuffer());
        window.__r.webm_decoded = analyse(dec.getChannelData(0), dec.sampleRate);
      } catch (e) { window.__r.webm_decoded = 'err:' + e.name; }
    }
    window.__r.ctx_end = ctx.state;
    window.__r.worklet_connected = analyse(join(wk), ctx.sampleRate);
    window.__r.worklet_unconnected = analyse(join(wk2), ctx.sampleRate);
    window.__r.processor_16k = analyse(join(spk), ctx.sampleRate);
    s.getTracks().forEach((t) => t.stop());
    ctx.close();
    row.innerHTML = '<div contenteditable="true" role="textbox" aria-label="Type a message"></div><button id="rec" type="button" aria-label="Voice message">mic</button>';
    window.__r.done = true;
  });
});
</script></body></html>"##;

    enum Ue {
        Eval(String, Sender<String>),
        Load(String),
        Quit,
    }

    fn serve() -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = l.local_addr().expect("addr").port();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let mut s = s;
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                let page = if head.starts_with("GET /click") {
                    CLICK.replace("__ANALYSE__", ANALYSE)
                } else if head.starts_with("GET /hold") {
                    HOLD.replace("__ANALYSE__", ANALYSE)
                } else if head.starts_with("GET /async") {
                    ASYNC_WORKLET.to_string()
                } else {
                    FIXTURE.to_string()
                };
                let body = page.as_bytes();
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(body);
            }
        });
        port
    }

    fn random_hex() -> String {
        cs_server::token::random_hex(16).expect("random")
    }

    pub fn main() {
        let port = serve();
        let name = format!("__cs{}", random_hex());
        let key = random_hex();
        let mic = MIC
            .replace("__CS_MIC_NAME__", &name)
            .replace("__CS_MIC_KEY__", &key);
        let mut el = EventLoopBuilder::<Ue>::with_user_event().build();
        el.set_activation_policy(ActivationPolicy::Prohibited);
        el.set_activate_ignoring_other_apps(false);
        let window = WindowBuilder::new()
            .with_title("page_mic_probe")
            .with_visible(false)
            .with_focused(false)
            .build(&el)
            .expect("window");
        let webview = WebViewBuilder::new()
            .with_incognito(true)
            .with_initialization_script(mic)
            .with_permission_handler(|kind: PermissionKind| {
                println!("host: permission {kind:?} denied");
                PermissionResponse::Deny
            })
            .with_url(format!("http://127.0.0.1:{port}/"))
            .build(&window)
            .expect("webview");
        let proxy: EventLoopProxy<Ue> = el.create_proxy();
        std::thread::spawn(move || {
            let mut failures = run(&proxy, &name, &key);
            failures += recorders(&proxy, &name, &key, port);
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

    fn check(failures: &mut u32, ok: bool, what: &str) {
        println!("{} {what}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            *failures += 1;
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

    /// The platform's own answer: refused, or (a window never shown: WebKit
    /// holds capture requests of a hidden page) still pending. Either way
    /// no stream.
    fn not_given(r: &Value) -> bool {
        r["gum"] != "ok" && r["log"].as_array().is_some_and(|l| !l.is_empty())
    }

    fn wait_done(p: &EventLoopProxy<Ue>, secs: u64) -> Value {
        let until = Instant::now() + Duration::from_secs(secs);
        loop {
            let r = eval(p, "JSON.stringify(window.__r)");
            if r["done"] == true || Instant::now() > until {
                return r;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    /// The record button pressed as the app does: pinned once, clicked by
    /// its pin.
    fn press_record(p: &EventLoopProxy<Ue>) -> Value {
        let r = control(p, json!({"action": "inspect", "text": "voice message"}));
        let Some(id) = r["elements"][0]["id"].as_str() else {
            return json!({"status": "not found"});
        };
        let pin = control(p, json!({"action": "pin", "target": id}));
        let _ = control(p, json!({"action": "mark"}));
        control(p, json!({"action": "click", "pin": pin["pin"]}))
    }

    /// 2.5 s of 440 Hz at 24 kHz, 0.5 of full scale, as base64 chunks of
    /// 16-bit little-endian samples.
    fn tone() -> (u32, usize, Vec<String>) {
        let rate = 24_000u32;
        let n = (rate as f64 * 2.5) as usize;
        let bytes: Vec<u8> = (0..n)
            .flat_map(|i| {
                let v = (0.5
                    * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / rate as f64).sin()
                    * 32767.0) as i16;
                v.to_le_bytes()
            })
            .collect();
        let chunks = bytes
            .chunks(96_000)
            .map(|c| base64::engine::general_purpose::STANDARD.encode(c))
            .collect();
        (rate, n, chunks)
    }

    fn arm(p: &EventLoopProxy<Ue>, name: &str, key: &str) -> Value {
        let (rate, n, chunks) = tone();
        let a = mic(
            p,
            name,
            key,
            json!({"op": "arm", "rate": rate, "samples": n, "timeout_secs": 30}),
        );
        if a["ok"] != true {
            return a;
        }
        let mut at = 0usize;
        for c in chunks {
            let r = mic(p, name, key, json!({"op": "chunk", "at": at, "b64": c}));
            if r["ok"] != true {
                return r;
            }
            at += c.len() / 4 * 3 / 2;
        }
        a
    }

    fn run(p: &EventLoopProxy<Ue>, name: &str, key: &str) -> u32 {
        let mut f = 0;
        wait_loaded(p);
        let env = eval(
            p,
            "JSON.stringify({secure: isSecureContext, md: !!navigator.mediaDevices, mr: typeof MediaRecorder, \
             worklet: typeof AudioWorkletNode, ua: navigator.userAgent, \
             gum: Function.prototype.toString.call(navigator.mediaDevices.getUserMedia), \
             hookVisible: Object.getOwnPropertyNames(window).filter((n) => n.startsWith('__cs')).length})",
        );
        println!("environment: {env}");
        check(
            &mut f,
            env["secure"] == true && env["md"] == true,
            "secure context with navigator.mediaDevices",
        );
        check(
            &mut f,
            env["gum"]
                .as_str()
                .is_some_and(|s| s.contains("[native code]")),
            "the wrapped getUserMedia still reads as native",
        );
        check(
            &mut f,
            mic(p, name, "wrong", json!({"op": "status"})).is_null(),
            "a call without the key does nothing",
        );

        // 1. Unarmed: the page's request is denied.
        let c = press_record(p);
        println!("unarmed press: {}", c["status"]);
        let r = wait_done(p, 4);
        println!("unarmed: {r}");
        check(
            &mut f,
            not_given(&r),
            "unarmed: the page gets no microphone",
        );
        eval(
            p,
            "JSON.stringify((window.__r = {log: [], done: false}, 1))",
        );

        // 2. Armed: the recording holds our tone.
        let a = arm(p, name, key);
        println!("armed: {a}");
        check(&mut f, a["ok"] == true, "armed for one take");
        let st = mic(p, name, key, json!({"op": "status"}));
        check(&mut f, st["loaded"] == true, "the speech is loaded");
        let again = mic(
            p,
            name,
            key,
            json!({"op": "arm", "rate": 24000, "samples": 10, "timeout_secs": 5}),
        );
        check(
            &mut f,
            again["why"] == "already-armed",
            "a second arming is refused",
        );
        let t0 = Instant::now();
        let c = press_record(p);
        check(
            &mut f,
            c["status"] == "click_dispatched",
            "the record control pressed by pin",
        );
        let until = Instant::now() + Duration::from_secs(10);
        let mut seen = Value::Null;
        while Instant::now() < until {
            seen = mic(p, name, key, json!({"op": "status"}));
            if seen["ended"] == true {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        println!(
            "speech ended after {:.2} s: {seen}",
            t0.elapsed().as_secs_f64()
        );
        check(
            &mut f,
            seen["ended"] == true,
            "the host sees the speech end",
        );
        check(
            &mut f,
            seen["peak"].as_f64().is_some_and(|p| p >= 0.4),
            &format!("the mic analyser measures the signal ({})", seen["peak"]),
        );
        std::thread::sleep(Duration::from_millis(400));
        let found = control(p, json!({"action": "find_new", "label": "send"}));
        println!("send control: {}", found["elements"]);
        let send = found["elements"][0]["id"].clone();
        check(
            &mut f,
            found["elements"].as_array().is_some_and(|a| a.len() == 1),
            "the send control that appeared is found",
        );
        let c = control(p, json!({"action": "click", "target": send}));
        check(&mut f, c["status"] == "click_dispatched", "send pressed");
        let r = wait_done(p, 8);
        println!("armed: {r}");
        let _ = mic(p, name, key, json!({"op": "disarm"}));
        check(
            &mut f,
            r["gum"] == "ok",
            "armed: the request gets our stream",
        );
        for k in ["recorded", "worklet", "processor"] {
            let x = &r[k];
            check(
                &mut f,
                x["hz"].as_f64().is_some_and(|h| (h - 440.0).abs() < 15.0)
                    && x["voiced_secs"]
                        .as_f64()
                        .is_some_and(|v| (v - 2.5).abs() <= 0.25),
                &format!("{k}: 440 Hz for 2.5 s ({x})"),
            );
        }
        check(
            &mut f,
            r["settings"]["channelCount"] == 1 && r["kind"] == "audio",
            "the track looks like a microphone",
        );

        // 3. One arming serves one request.
        eval(
            p,
            "JSON.stringify((window.__r = {log: [], done: false}, 1))",
        );
        let _ = press_record(p);
        let r = wait_done(p, 4);
        check(&mut f, not_given(&r), "after the take: no microphone again");

        // 4. A navigation disarms.
        eval(
            p,
            "JSON.stringify((window.__r = {log: [], done: false}, 1))",
        );
        let a = arm(p, name, key);
        check(&mut f, a["ok"] == true, "armed again");
        eval(p, "JSON.stringify((location.reload(), 1))");
        std::thread::sleep(Duration::from_millis(500));
        wait_loaded(p);
        let st = mic(p, name, key, json!({"op": "status"}));
        check(&mut f, st["armed"] == false, "a navigation disarms");
        let _ = press_record(p);
        let r = wait_done(p, 4);
        check(&mut f, not_given(&r), "after the navigation: no microphone");
        f
    }

    /// The page's side for the app's own sequence
    /// (`voice_message_probe::run`), over this view.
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

    /// 2.0 s of 440 Hz at 24 kHz, 0.5 of full scale.
    fn clip() -> (Vec<f32>, u32) {
        let rate = 24_000u32;
        let n = (rate as f64 * 2.0) as usize;
        let x = (0..n)
            .map(|i| {
                (0.5 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / rate as f64).sin()) as f32
            })
            .collect();
        (x, rate)
    }

    /// The app's sequence on the two recorder models: the record control
    /// found and pinned as the app does, then `run`: one send, the toggle
    /// and pause never pressed, the recording as long as the clip (± 150
    /// ms of voiced audio: its head and tail are in it).
    fn recorders(p: &EventLoopProxy<Ue>, name: &str, key: &str, port: u16) -> u32 {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let mut f = 0;
        for model in ["click", "hold", "async"] {
            let url = format!("http://127.0.0.1:{port}/{model}");
            let _ = p.send_event(Ue::Load(url.clone()));
            std::thread::sleep(Duration::from_millis(400));
            wait_loaded(p);
            let found = control(p, json!({"action": "find_compose"}));
            let pin = control(
                p,
                json!({"action": "pin", "target": found["record"], "actionable": true}),
            );
            println!(
                "{model}: composer {}, pin {}",
                found["status"], pin["status"]
            );
            let target = cs_server::workflows::voice_message::MessageTarget {
                site: "127.0.0.1".into(),
                url: url.clone(),
                chat: None,
                record_pin: pin["pin"].as_str().unwrap_or_default().to_string(),
                chat_pin: None,
                box_pin: None,
            };
            let ops = Ops { p, name, key, url };
            let (x, rate) = clip();
            let r = rt.block_on(clone_studio_lib::voice_message_probe::run(
                &ops,
                &target,
                None,
                &x,
                rate,
                &tokio_util::sync::CancellationToken::new(),
                cs_lang::Lang::English,
            ));
            let page = wait_done(p, 8);
            println!("{model}: {r:?}; page {page}");
            let clicks = &page["clicks"];
            if model == "async" {
                let w1 = page["worklet_connected"]["voiced_secs"]
                    .as_f64()
                    .unwrap_or(0.0);
                let w2 = page["worklet_unconnected"]["voiced_secs"]
                    .as_f64()
                    .unwrap_or(0.0);
                check(&mut f, r.is_ok(), "async: the app's sequence sent it");
                check(
                    &mut f,
                    (w1 - 2.0).abs() <= 0.25,
                    &format!("async: worklet_connected captured {w1:.2} s (page {page})"),
                );
                println!("async worklet_unconnected: {w2:.2} s");
                continue;
            }
            let voiced = page["recorded"]["voiced_secs"].as_f64().unwrap_or(0.0);
            check(
                &mut f,
                r.is_ok(),
                &format!("{model}: the app's sequence sent it"),
            );
            check(
                &mut f,
                (voiced - 2.0).abs() <= 0.15,
                &format!("{model}: recorded {voiced:.3} s of the 2.0 s clip (head and tail in it)"),
            );
            if model == "click" {
                check(
                    &mut f,
                    clicks["send"] == 1 && clicks["once"].is_null() && clicks["pause"].is_null(),
                    "click: send once, the view-once toggle and pause never",
                );
            } else {
                check(
                    &mut f,
                    clicks["up"].as_u64().unwrap_or(0) >= 1,
                    "hold: released to send",
                );
            }
        }
        f
    }
}
