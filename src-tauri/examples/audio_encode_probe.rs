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

//! What the web engine can encode, and the app's Ogg/Opus path end to end,
//! in a real WKWebView (the app's own webview is one): `MediaRecorder`'s
//! types, WebCodecs `AudioEncoder`'s codecs, then the app's encoder
//! (`src/audio_encode.js` driven by `audio_encode::encode`) on a 440 Hz
//! tone and on 30 s of a sweep, the Ogg file decoded back with the
//! engine's own decoder: its length and its signal compared with the
//! source. `--write-fixture <file>` writes the tone's packets for
//! cs-engine's `ogg_opus` test.
//!
//! ```sh
//! cargo run -p clone-studio --example audio_encode_probe
//! ```
//! macOS only. The window is never shown; nothing is played.

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("audio_encode_probe: macOS only");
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

    use clone_studio_lib::audio_encode_probe as enc;
    use serde_json::Value;
    use tao::event::Event;
    use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
    use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
    use tao::window::WindowBuilder;
    use wry::WebViewBuilder;

    enum Ue {
        Eval(String, Sender<String>),
        Quit,
    }

    struct View(EventLoopProxy<Ue>);

    #[async_trait::async_trait]
    impl enc::Eval for View {
        async fn eval(&self, script: String) -> Result<Value, String> {
            let (tx, rx) = channel();
            let _ = self
                .0
                .send_event(Ue::Eval(format!("JSON.stringify({script})"), tx));
            let s = rx
                .recv_timeout(Duration::from_secs(10))
                .map_err(|_| "eval timeout".to_string())?;
            let v: Value = serde_json::from_str(&s).map_err(|e| e.to_string())?;
            match v {
                Value::String(inner) => serde_json::from_str(&inner).map_err(|e| e.to_string()),
                other => Ok(other),
            }
        }
    }

    fn serve() -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = l.local_addr().expect("addr").port();
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut b = [0u8; 4096];
                let _ = s.read(&mut b);
                let body = "<!doctype html><title>app</title>";
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        port
    }

    pub fn main() {
        let fixture = std::env::args()
            .skip_while(|a| a != "--write-fixture")
            .nth(1);
        let port = serve();
        let mut el = EventLoopBuilder::<Ue>::with_user_event().build();
        el.set_activation_policy(ActivationPolicy::Prohibited);
        el.set_activate_ignoring_other_apps(false);
        let window = WindowBuilder::new()
            .with_visible(false)
            .with_focused(false)
            .build(&el)
            .expect("window");
        let wv = WebViewBuilder::new()
            .with_incognito(true)
            .with_url(format!("http://127.0.0.1:{port}/"))
            .build(&window)
            .expect("webview");
        let proxy = el.create_proxy();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime");
            let view = View(proxy.clone());
            let failures = rt.block_on(run(&view, fixture.as_deref()));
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
                    let _ = wv.evaluate_script_with_callback(&js, move |r| {
                        if let Ok(tx) = tx.lock() {
                            let _ = tx.send(r);
                        }
                    });
                }
                Event::UserEvent(Ue::Quit) => *flow = ControlFlow::Exit,
                _ => {}
            }
        });
    }

    fn check(f: &mut u32, ok: bool, what: &str) {
        println!("{} {what}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            *f += 1;
        }
    }

    fn tone(rate: u32, secs: f64) -> Vec<f32> {
        (0..(f64::from(rate) * secs) as usize)
            .map(|i| {
                (0.5 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / f64::from(rate)).sin())
                    as f32
            })
            .collect()
    }

    /// A sweep from 200 Hz to 3 kHz with pauses: speech-like bands.
    fn sweep(rate: u32, secs: f64) -> Vec<f32> {
        let n = (f64::from(rate) * secs) as usize;
        let mut phase = 0.0f64;
        (0..n)
            .map(|i| {
                let t = i as f64 / f64::from(rate);
                let f = 200.0 + 2800.0 * (t / secs);
                phase += 2.0 * std::f64::consts::PI * f / f64::from(rate);
                let gate = if (t % 2.0) < 1.6 { 0.4 } else { 0.0 };
                (gate * phase.sin()) as f32
            })
            .collect()
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
    }

    async fn run(view: &View, fixture: Option<&str>) -> u32 {
        let mut f = 0;
        let caps = enc::caps(view).await;
        println!("capabilities: {caps:?}");
        let caps = caps.unwrap_or_default();
        check(
            &mut f,
            caps["encoder"]["opus"] == true,
            "AudioEncoder encodes Opus",
        );

        // The tone's packets (and the fixture).
        let x = tone(48_000, 1.5);
        match enc::packets(view, &x, 48_000).await {
            Ok((head, packets, n)) => {
                println!(
                    "tone: {} packets, {} bytes, head {:?}, {n} samples",
                    packets.len(),
                    packets.iter().map(Vec::len).sum::<usize>(),
                    head.as_ref().map(Vec::len)
                );
                if let Some(path) = fixture {
                    let mut out = Vec::new();
                    for p in &packets {
                        out.extend_from_slice(&(p.len() as u16).to_le_bytes());
                        out.extend_from_slice(p);
                    }
                    let _ = std::fs::write(path, out);
                    println!("fixture written: {path}");
                }
            }
            Err(e) => check(&mut f, false, &format!("tone packets: {e}")),
        }

        // A 24 kHz source, as the app's speech is, 30 s long.
        let rate = 24_000;
        let src = sweep(rate, 30.0);
        let t0 = Instant::now();
        let e = enc::encode(view, &src, rate).await;
        let took = t0.elapsed();
        let Ok(e) = e else {
            check(&mut f, false, &format!("encode: {e:?}"));
            return f;
        };
        println!(
            "sweep: {} bytes {} in {:.2} s ({:.0} kbit/s)",
            e.bytes.len(),
            e.mime,
            took.as_secs_f64(),
            e.bytes.len() as f64 * 8.0 / 30.0 / 1000.0
        );
        check(
            &mut f,
            e.mime == "audio/ogg" && e.bytes.starts_with(b"OggS"),
            "an Ogg file",
        );
        check(
            &mut f,
            took < Duration::from_secs(10),
            "faster than real time",
        );
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("sweep.ogg");
        std::fs::write(&path, &e.bytes).expect("write");
        match cs_engine::media::decode_range(&path, 0.0, 60.0) {
            Ok(d) => {
                let secs = d.samples.len() as f64 / f64::from(d.sample_rate);
                check(
                    &mut f,
                    (secs - 30.0).abs() < 0.03,
                    &format!("decoded length {secs:.3} s for 30 s"),
                );
                // Level per voiced second, against the source's.
                let back = cs_audio::Clip::new(d.samples, d.sample_rate)
                    .resample(rate)
                    .expect("resample")
                    .samples;
                let mut worst = 0.0f64;
                for s in 0..30 {
                    let a =
                        (s * rate as usize + 2400)..((s * rate as usize) + 36_000).min(src.len());
                    if a.end > back.len() {
                        break;
                    }
                    let (r0, r1) = (rms(&src[a.clone()]), rms(&back[a]));
                    if r0 > 0.05 {
                        worst = worst.max((20.0 * (r1 / r0).log10()).abs());
                    }
                }
                check(
                    &mut f,
                    worst < 1.5,
                    &format!("level per second within {worst:.2} dB"),
                );
                // Silent where the source is silent.
                let quiet =
                    rms(&back[(1.8 * f64::from(rate)) as usize..(1.95 * f64::from(rate)) as usize]);
                check(
                    &mut f,
                    quiet < 0.01,
                    &format!("the pauses stay silent ({quiet:.4})"),
                );
            }
            Err(e) => check(&mut f, false, &format!("decode: {e}")),
        }
        f
    }
}
