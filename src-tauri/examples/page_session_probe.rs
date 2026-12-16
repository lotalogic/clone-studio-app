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

//! A kept site session (`page.rs`, opt-in per site) in a real WKWebView:
//! a persistent store by identifier (macOS 14+) with the app's stable
//! WebCrypto key (`page_webcrypto::attach_key`). On a local page served
//! from 127.0.0.1 it writes a value and a non-extractable AES `CryptoKey`
//! (with a ciphertext made by it) into IndexedDB, closes the view, and
//! checks: the same identifier and key find both again and the key still
//! decrypts; a private (incognito) view and another identifier find
//! nothing; after the store is removed, nothing is left.
//!
//! Then the app's own "Stay signed in" sequence (`page_session`, as the
//! trusted card and the bar call it) over this view: "not this time" and
//! "never" keep nothing; "yes" lifts the never, writes the setting, makes
//! the key file (0600, its folder 0700) and makes the view again in the
//! site's identified store, where a value written survives the view being
//! made again (the same key); "yes" for a site no longer shown keeps
//! nothing; "forget" removes the setting, the key file and the store.
//!
//! ```sh
//! cargo run -p clone-studio --example page_session_probe
//! ```
//! macOS 14+ only. The window is never shown; nothing plays. The two
//! stores it makes are removed at the end.

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("page_session_probe: macOS only");
}

#[cfg(target_os = "macos")]
#[path = "../src/page_webcrypto.rs"]
mod page_webcrypto;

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

    use serde_json::Value;
    use tao::event::Event;
    use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
    use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
    use tao::window::{Window, WindowBuilder};
    use wry::{
        WebView, WebViewBuilder, WebViewBuilderExtDarwin, WebViewExtDarwin, WebViewExtMacOS,
    };

    use super::page_webcrypto;

    const PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Session</title></head><body>
<script>
const open = () => new Promise((ok, no) => {
  const r = indexedDB.open('probe', 1);
  r.onupgradeneeded = () => r.result.createObjectStore('kv');
  r.onsuccess = () => ok(r.result);
  r.onerror = () => no(r.error);
});
const tx = (db, mode, f) => new Promise((ok, no) => {
  const t = db.transaction('kv', mode); const s = t.objectStore('kv'); const out = f(s);
  t.oncomplete = () => ok(out && out.result); t.onerror = () => no(t.error);
});
window.__write = async () => {
  const db = await open();
  const key = await crypto.subtle.generateKey({name: 'AES-GCM', length: 128}, false, ['encrypt', 'decrypt']);
  const iv = new Uint8Array(12);
  const ct = await crypto.subtle.encrypt({name: 'AES-GCM', iv}, key, new TextEncoder().encode('probe'));
  await tx(db, 'readwrite', (s) => { s.put('hello', 'value'); s.put(key, 'key'); s.put(new Uint8Array(ct), 'ct'); });
  return 'written';
};
window.__read = async () => {
  try {
    const db = await open();
    const value = await tx(db, 'readonly', (s) => s.get('value'));
    const key = await tx(db, 'readonly', (s) => s.get('key'));
    const ct = await tx(db, 'readonly', (s) => s.get('ct'));
    let plain = null;
    if (key && ct) {
      const p = await crypto.subtle.decrypt({name: 'AES-GCM', iv: new Uint8Array(12)}, key, ct);
      plain = new TextDecoder().decode(p);
    }
    return JSON.stringify({value: value || null, plain});
  } catch (e) { return JSON.stringify({error: String(e)}); }
};
window.__done = null;
</script></body></html>"#;

    enum Ue {
        Make(
            Option<[u8; 16]>,
            Option<[u8; page_webcrypto::KEY_BYTES]>,
            Sender<()>,
        ),
        Drop(Sender<()>),
        Eval(String, Sender<String>),
        Remove([u8; 16], Sender<bool>),
        Quit,
    }

    fn serve() -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = l.local_addr().expect("addr").port();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let mut s = s;
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                let body = PAGE.as_bytes();
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(body);
            }
        });
        port
    }

    const KEY: [u8; page_webcrypto::KEY_BYTES] = [7; page_webcrypto::KEY_BYTES];

    fn make(
        window: &Window,
        url: &str,
        store: Option<[u8; 16]>,
        key: Option<[u8; page_webcrypto::KEY_BYTES]>,
    ) -> WebView {
        let b = WebViewBuilder::new().with_url(url);
        let b = match store {
            Some(id) => b.with_incognito(false).with_data_store_identifier(id),
            None => b.with_incognito(true),
        };
        let wv = b.build(window).expect("webview");
        let wk = wv.webview();
        // SAFETY: a live WKWebView, on the main thread.
        let ok = unsafe {
            page_webcrypto::attach_key(
                objc2::rc::Retained::as_ptr(&wk).cast_mut().cast(),
                store.map(|_| key.unwrap_or(KEY)),
            )
        };
        assert!(ok, "WebCrypto key hook");
        wv
    }

    pub fn main() {
        let port = serve();
        let url = format!("http://127.0.0.1:{port}/");
        let mut el = EventLoopBuilder::<Ue>::with_user_event().build();
        el.set_activation_policy(ActivationPolicy::Prohibited);
        let window = WindowBuilder::new()
            .with_visible(false)
            .with_focused(false)
            .build(&el)
            .expect("window");
        let proxy: EventLoopProxy<Ue> = el.create_proxy();
        std::thread::spawn(move || {
            let f = run(&proxy);
            if f > 0 {
                eprintln!("{f} check(s) failed");
                std::process::exit(1);
            }
            println!("all checks passed");
            let _ = proxy.send_event(Ue::Quit);
        });
        let mut view: Option<WebView> = None;
        el.run(move |event, _t: &EventLoopWindowTarget<Ue>, flow| {
            *flow = ControlFlow::Wait;
            match event {
                Event::UserEvent(Ue::Make(store, key, tx)) => {
                    view = Some(make(&window, &url, store, key));
                    let _ = tx.send(());
                }
                Event::UserEvent(Ue::Drop(tx)) => {
                    view = None;
                    let _ = tx.send(());
                }
                Event::UserEvent(Ue::Eval(js, tx)) => {
                    if let Some(v) = &view {
                        let tx = Mutex::new(tx);
                        let _ = v.evaluate_script_with_callback(&js, move |r| {
                            if let Ok(tx) = tx.lock() {
                                let _ = tx.send(r);
                            }
                        });
                    }
                }
                Event::UserEvent(Ue::Remove(id, tx)) => {
                    WebView::remove_data_store(&id, move |r: wry::Result<()>| {
                        let _ = tx.send(r.is_ok());
                    });
                }
                Event::UserEvent(Ue::Quit) => *flow = ControlFlow::Exit,
                _ => {}
            }
        });
    }

    fn call<T>(p: &EventLoopProxy<Ue>, f: impl FnOnce(Sender<T>) -> Ue) -> Option<T> {
        let (tx, rx) = channel();
        let _ = p.send_event(f(tx));
        rx.recv_timeout(Duration::from_secs(15)).ok()
    }

    fn eval(p: &EventLoopProxy<Ue>, js: &str) -> Value {
        let s = call(p, |tx| Ue::Eval(js.into(), tx)).unwrap_or_default();
        match serde_json::from_str(&s).unwrap_or(Value::String(s)) {
            Value::String(inner) => serde_json::from_str(&inner).unwrap_or(Value::String(inner)),
            o => o,
        }
    }

    /// Runs `fn_name` (an async page function) and waits for its result.
    fn run_async(p: &EventLoopProxy<Ue>, fn_name: &str) -> Value {
        eval(
            p,
            &format!(
                "JSON.stringify((window.__done = null, window.{fn_name}().then((r) => window.__done = r), 1))"
            ),
        );
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let v = eval(p, "JSON.stringify(window.__done)");
            if !v.is_null() || Instant::now() > until {
                // `__read` gives a JSON text of its own.
                return match &v {
                    Value::String(t) => serde_json::from_str(t).unwrap_or(v),
                    _ => v,
                };
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    fn view(p: &EventLoopProxy<Ue>, store: Option<[u8; 16]>) {
        view_with(p, store, None);
    }

    fn view_with(
        p: &EventLoopProxy<Ue>,
        store: Option<[u8; 16]>,
        key: Option<[u8; page_webcrypto::KEY_BYTES]>,
    ) {
        let _ = call(p, Ue::Drop);
        std::thread::sleep(Duration::from_millis(300));
        let _ = call(p, |tx| Ue::Make(store, key, tx));
        let until = Instant::now() + Duration::from_secs(10);
        while eval(p, "JSON.stringify(document.readyState)") != "complete" && Instant::now() < until
        {
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    fn check(f: &mut u32, ok: bool, what: &str) {
        println!("{} {what}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            *f += 1;
        }
    }

    fn run(p: &EventLoopProxy<Ue>) -> u32 {
        let mut f = 0;
        let id = || {
            let h = cs_server::token::random_hex(16).expect("random");
            let mut out = [0u8; 16];
            for (i, b) in out.iter_mut().enumerate() {
                *b = u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap_or(0);
            }
            out
        };
        let (a, b) = (id(), id());
        view(p, Some(a));
        check(
            &mut f,
            run_async(p, "__write") == "written",
            "written in the kept store",
        );
        view(p, Some(a));
        let r = run_async(p, "__read");
        println!("same store, view made again: {r}");
        check(
            &mut f,
            r["value"] == "hello" && r["plain"] == "probe",
            "the value and the stored CryptoKey survive closing the view",
        );
        view(p, None);
        let r = run_async(p, "__read");
        check(
            &mut f,
            r["value"].is_null(),
            "a private view sees nothing of it",
        );
        view(p, Some(b));
        let r = run_async(p, "__read");
        check(
            &mut f,
            r["value"].is_null(),
            "another site's store sees nothing of it",
        );
        let _ = call(p, Ue::Drop);
        std::thread::sleep(Duration::from_millis(500));
        let removed = call(p, |tx| Ue::Remove(a, tx)).unwrap_or(false);
        let _ = call(p, |tx| Ue::Remove(b, tx));
        check(&mut f, removed, "the store is removed");
        view(p, Some(a));
        let r = run_async(p, "__read");
        check(&mut f, r["value"].is_null(), "forgotten: nothing is left");
        let _ = call(p, Ue::Drop);
        std::thread::sleep(Duration::from_millis(300));
        let _ = call(p, |tx| Ue::Remove(a, tx));
        f + host_sequence(p)
    }

    use clone_studio_lib::page_session_probe as ps;

    /// The app's sequence over this view: settings in memory, keys in a
    /// scratch folder, the view made again in the store the sequence names.
    struct Host<'a> {
        p: &'a EventLoopProxy<Ue>,
        shown: Mutex<String>,
        using: Mutex<Option<String>>,
        kept: Mutex<ps::Kept>,
        saves: Mutex<u32>,
        recreated: Mutex<Vec<Option<String>>>,
        removed: Mutex<Vec<String>>,
        later: Mutex<Vec<String>>,
        keys: std::path::PathBuf,
    }

    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[async_trait::async_trait]
    impl ps::SessionHost for Host<'_> {
        fn supported(&self) -> bool {
            true
        }
        fn shown_host(&self) -> Option<String> {
            Some(lock(&self.shown).clone())
        }
        fn using(&self) -> Vec<String> {
            lock(&self.using).clone().into_iter().collect()
        }
        async fn kept(&self) -> ps::Kept {
            lock(&self.kept).clone()
        }
        async fn save(&self, k: ps::Kept) -> Result<(), String> {
            *lock(&self.kept) = k;
            *lock(&self.saves) += 1;
            Ok(())
        }
        fn keys_dir(&self) -> Option<std::path::PathBuf> {
            Some(self.keys.clone())
        }
        async fn recreate(&self, store: Option<&ps::WebSession>) {
            lock(&self.recreated).push(store.map(|w| w.host.clone()));
            *lock(&self.using) = store.map(|w| w.host.clone());
            let key = store.and_then(|w| ps::session_key_in(&self.keys, &w.id).ok());
            view_with(self.p, store.and_then(ps::WebSession::uuid), key);
        }
        async fn remove_store(&self, s: &ps::WebSession) {
            let _ = call(self.p, Ue::Drop);
            std::thread::sleep(Duration::from_millis(400));
            if let Some(id) = s.uuid()
                && call(self.p, |tx| Ue::Remove(id, tx)).unwrap_or(false)
            {
                lock(&self.removed).push(s.host.clone());
            }
        }
        fn later(&self, host: &str) {
            lock(&self.later).push(host.to_string());
        }
    }

    fn mode(p: &std::path::Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).map_or(0, |m| m.permissions().mode() & 0o777)
    }

    fn host_sequence(p: &EventLoopProxy<Ue>) -> u32 {
        let mut f = 0;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let dir = tempfile::tempdir().expect("dir");
        let site = "chat.example.org".to_string();
        let h = Host {
            p,
            shown: Mutex::new(site.clone()),
            using: Mutex::new(None),
            kept: Mutex::default(),
            saves: Mutex::new(0),
            recreated: Mutex::default(),
            removed: Mutex::default(),
            later: Mutex::default(),
            keys: dir.path().join("web-sessions"),
        };
        view(p, None);
        // The card's "not this time", then "never".
        let _ = rt.block_on(ps::answer(&h, &site, "later"));
        check(
            &mut f,
            lock(&h.later).as_slice() == [site.clone()] && lock(&h.kept).sessions.is_empty(),
            "card: not this time keeps nothing",
        );
        let _ = rt.block_on(ps::answer(&h, &site, "never"));
        check(
            &mut f,
            lock(&h.kept).never == [site.clone()] && lock(&h.recreated).is_empty(),
            "card: never is remembered, the view untouched",
        );
        // "Yes": the never lifted, the setting written, the key made, the
        // view made again in the site's store.
        let r = rt.block_on(ps::answer(&h, &site, "yes"));
        let kept = lock(&h.kept).clone();
        let session = kept.sessions.first().cloned();
        check(
            &mut f,
            r.is_ok() && kept.never.is_empty() && kept.sessions.len() == 1,
            "card: yes writes the setting and lifts never",
        );
        let Some(session) = session else {
            return f + 1;
        };
        let key_file = h.keys.join(format!("{}.key", session.id));
        check(
            &mut f,
            mode(&key_file) == 0o600 && mode(&h.keys) == 0o700,
            "the key file is 0600 in a 0700 folder",
        );
        check(
            &mut f,
            lock(&h.recreated).as_slice() == [Some(site.clone())],
            "the view is made again in the site's store",
        );
        check(
            &mut f,
            run_async(p, "__write") == "written",
            "signed-in data written there",
        );
        let key_before = std::fs::read(&key_file).unwrap_or_default();
        // A later navigation back: made again in the same store.
        rt.block_on(ps::SessionHost::recreate(&h, Some(&session)));
        let r = run_async(p, "__read");
        check(
            &mut f,
            r["value"] == "hello" && r["plain"] == "probe",
            "the session survives the view being made again",
        );
        check(
            &mut f,
            std::fs::read(&key_file).unwrap_or_default() == key_before,
            "the same key",
        );
        let _ = rt.block_on(ps::answer(&h, &site, "yes"));
        check(
            &mut f,
            lock(&h.kept).sessions.len() == 1,
            "yes again: no second store",
        );
        // "Yes" for a site no longer shown: nothing kept.
        *lock(&h.shown) = "other.example.org".into();
        let _ = rt.block_on(ps::answer(&h, "news.example.org", "yes"));
        check(
            &mut f,
            lock(&h.kept).sessions.len() == 1,
            "yes for a site not shown keeps nothing",
        );
        *lock(&h.shown) = site.clone();
        // Forget: the setting, the key, the store; the view private first.
        let n = rt.block_on(ps::forget(&h, Some(&site))).unwrap_or(0);
        check(
            &mut f,
            n == 1 && lock(&h.kept).sessions.is_empty() && !key_file.exists(),
            "forget removes the setting and the key",
        );
        check(
            &mut f,
            lock(&h.removed).as_slice() == [site.clone()]
                && lock(&h.recreated).last() == Some(&None),
            "forget removes the store, the view private",
        );
        view(p, session.uuid());
        let r = run_async(p, "__read");
        check(
            &mut f,
            r["value"].is_null(),
            "forgotten: nothing is left in its store",
        );
        let _ = call(p, Ue::Drop);
        std::thread::sleep(Duration::from_millis(300));
        if let Some(id) = session.uuid() {
            let _ = call(p, |tx| Ue::Remove(id, tx));
        }
        f
    }
}
