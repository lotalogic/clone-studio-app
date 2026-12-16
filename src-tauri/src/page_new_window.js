// Injected by the host at document start into every frame of the page view
// (never the app's own webview). Links and scripts meant for a new tab or
// window navigate the view itself instead, whatever the platform's
// new-window delegate does: one view, so Back returns to the page the user
// came from. Every navigation it starts is an ordinary one, decided by the
// host's navigation policy like a click on a plain link. It defines no
// global, reads nothing back, and calls no IPC: it only replaces
// `window.open` and listens to clicks and submits.
(() => {
  'use strict';
  const w = window;
  const nativeOpen = w.open;
  const SELF = /^_(self|top|parent)$/i;

  const resolve = (raw) => {
    try {
      return new URL(String(raw), w.document.baseURI).href;
    } catch (_) {
      return null;
    }
  };
  const web = (href) => /^https?:/i.test(href);
  // The view's top document is reachable from here (the main frame, or a
  // same-origin frame). Otherwise the platform's path handles it.
  const reachTop = () => {
    try {
      return w.top === w || typeof w.top.location.href === 'string';
    } catch (_) {
      return false;
    }
  };
  const go = (href) => w.top.location.assign(href);
  // A target naming an existing frame or this window is not a new window.
  const newWindow = (target) => {
    if (target === null || target === undefined) return false;
    const t = String(target).trim();
    if (t === '' || SELF.test(t)) return false;
    if (t.toLowerCase() === '_blank') return true;
    try {
      if (w.name === t || w.top.name === t) return false;
      const f = w.top.frames[t];
      return !(f && f.window === f);
    } catch (_) {
      return false;
    }
  };

  const onClick = (e) => {
    if (e.defaultPrevented) return;
    const middle = e.type === 'auxclick';
    if (middle ? e.button !== 1 : e.button !== 0) return;
    // Option-click downloads in WebKit: left to the download rule.
    if (e.altKey) return;
    let n = e.target;
    while (n && n.nodeType !== 1) n = n.parentNode;
    const a = n && n.closest ? n.closest('a[href],area[href]') : null;
    if (!a || a.hasAttribute('download')) return;
    const modified = middle || e.metaKey || e.ctrlKey || e.shiftKey;
    if (!modified && !newWindow(a.getAttribute('target'))) return;
    const href = resolve(a.getAttribute('href'));
    // Other schemes (mailto:, tel:…) go to the platform, whose policy
    // refuses them with a notice in the bar.
    if (!href || !web(href) || !reachTop()) return;
    e.preventDefault();
    go(href);
  };

  const onSubmit = (e) => {
    if (e.defaultPrevented) return;
    const f = e.target;
    if (!f || f.tagName !== 'FORM') return;
    const s = e.submitter;
    const own = s && s.hasAttribute && s.hasAttribute('formtarget');
    if (!newWindow(own ? s.getAttribute('formtarget') : f.getAttribute('target')) || !reachTop()) {
      return;
    }
    // The submission reads its target after this event.
    if (own) s.setAttribute('formtarget', '_top');
    f.setAttribute('target', '_top');
  };

  // What a script gets back from `open`: enough of a window for
  // `w.location = url`, `w.location.href = url`, `w.document.location`,
  // `w.document.write(<meta refresh>)`, `focus()` and `close()` to move the
  // view instead of throwing.
  const standIn = () => {
    const nav = (v) => {
      const href = resolve(v);
      if (href && web(href) && reachTop()) go(href);
    };
    const loc = {
      assign: nav,
      replace: nav,
      reload() {},
      toString: () => 'about:blank',
      get href() {
        return 'about:blank';
      },
      set href(v) {
        nav(v);
      },
    };
    let written = '';
    let moved = false;
    const refresh = () => {
      const m = /<meta[^>]*http-equiv\s*=\s*["']?refresh[^>]*content\s*=\s*["']?\s*\d*\s*[;,]\s*url\s*=\s*['"]?([^"'>\s]+)/i.exec(
        written,
      );
      if (m && !moved) {
        moved = true;
        nav(m[1].replace(/&amp;/g, '&'));
      }
    };
    const doc = {
      open: () => doc,
      close: refresh,
      write: (...s) => {
        written += s.join('');
        refresh();
      },
      writeln: (...s) => {
        written += s.join('') + '\n';
        refresh();
      },
      get location() {
        return loc;
      },
      set location(v) {
        nav(v);
      },
    };
    const win = {
      closed: false,
      opener: null,
      name: '',
      document: doc,
      focus() {},
      blur() {},
      postMessage() {},
      close() {
        win.closed = true;
      },
      get location() {
        return loc;
      },
      set location(v) {
        nav(v);
      },
    };
    win.window = win;
    win.self = win;
    return win;
  };

  function open(url, target, features) {
    // An empty name means a new window here (unlike a link's empty target).
    const t = target === undefined || target === null || String(target).trim() === '' ? '_blank' : target;
    if (!newWindow(t) || !reachTop()) return nativeOpen.apply(w, arguments);
    const raw = url === undefined || url === null ? '' : String(url).trim();
    const blank = raw === '' || /^about:blank$/i.test(raw);
    const href = blank ? null : resolve(raw);
    if (!blank && (!href || !web(href))) return nativeOpen.apply(w, arguments);
    if (href) go(href);
    // `noopener` gives the opener nothing, as in a browser.
    if (/(^|,)\s*no(opener|referrer)\s*(=\s*(yes|1|true)\s*)?(,|$)/i.test(String(features ?? ''))) {
      return null;
    }
    return standIn();
  }

  // Tauri's dialog plugin replaces `alert` and `confirm` in the main frame
  // of every webview with calls this page may not make (refused): `confirm`
  // would return a Promise, which a site reads as "OK". Here it answers
  // "Cancel", and `alert` shows nothing, as before.
  const replaced = (f) => typeof f === 'function' && !/\[native code\]/.test(Function.prototype.toString.call(f));
  try {
    if (replaced(w.confirm)) w.confirm = () => false;
    if (replaced(w.alert)) w.alert = () => {};
  } catch (_) {
    // Left as they are.
  }

  try {
    w.open = open;
  } catch (_) {
    // A frame where it cannot be replaced keeps the platform's path.
  }
  w.addEventListener('click', onClick, false);
  w.addEventListener('auxclick', onClick, false);
  w.addEventListener('submit', onSubmit, false);
})();
