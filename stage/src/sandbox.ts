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

/**
 * The `custom` sandbox: model-written HTML in an `<iframe sandbox=
 * "allow-scripts" srcdoc>`, so it runs in an opaque origin (no cookies, no
 * storage, no access to this page), under a CSP that forbids every network
 * request, and talks only through `postMessage`:
 *
 * - in: `audio` frames, `presence`, `theme` (the page's colours);
 * - out: `emit(name, value)`, which becomes a `custom` message (never trusted).
 *
 * Both sides check `event.source`: the frame listens to its parent only,
 * the page to the frames it created only. The frame's box is fixed by the
 * page; the trusted layer sits above it and makes it inert while open.
 */

/** In the frame, before any model code. Multiple CSPs all apply, so the model's own meta can only narrow it. */
export const FRAME_CSP = [
  "default-src 'none'",
  "script-src 'unsafe-inline'",
  "style-src 'unsafe-inline'",
  'img-src data: blob:',
  'font-src data:',
  'media-src data: blob:',
  "connect-src 'none'",
  "frame-src 'none'",
  "worker-src 'none'",
  "form-action 'none'",
  "base-uri 'none'",
].join('; ');

export const LIMITS = {
  /** `custom.html`, UTF-8 bytes (the document says 200 kB). */
  htmlBytes: 200_000,
  /** One `emit`: the name, and the value as JSON. */
  nameChars: 64,
  valueBytes: 8192,
  /** `emit` rate per frame: a burst, refilled per second. */
  burst: 20,
  perSecond: 10,
  /** Frame height, CSS px. */
  minHeight: 40,
  maxHeight: 4000,
  defaultHeight: 320,
};

/** The frame's side, as a string (it runs in the frame, not here). */
const BOOTSTRAP = `(() => {
  'use strict';
  const parentWin = window.parent;
  const subs = {audio: [], presence: []};
  let theme = Object.freeze({});
  const call = (list, v) => { for (const cb of list) { try { cb(v); } catch (e) { console.error(e); } } };
  window.addEventListener('message', (e) => {
    if (e.source !== parentWin) return;
    const d = e.data;
    if (!d || d.stage !== 1) return;
    if (d.kind === 'audio') call(subs.audio, Object.freeze({source: d.source, bands: d.bands, level: d.level}));
    else if (d.kind === 'presence') call(subs.presence, Object.freeze({state: d.state, style: d.style}));
    else if (d.kind === 'theme' && d.theme && typeof d.theme === 'object') {
      theme = Object.freeze(Object.assign({}, d.theme));
      document.documentElement.style.colorScheme = theme.dark ? 'dark' : 'light';
    }
  });
  const on = (list) => (cb) => {
    if (typeof cb !== 'function') return () => {};
    list.push(cb);
    return () => { const i = list.indexOf(cb); if (i >= 0) list.splice(i, 1); };
  };
  const stage = Object.freeze({
    onAudio: on(subs.audio),
    onPresence: on(subs.presence),
    emit(name, value) { parentWin.postMessage({stage: 1, kind: 'emit', name: String(name), value: value}, '*'); },
    get theme() { return theme; },
  });
  Object.defineProperty(window, 'stage', {value: stage, writable: false, configurable: false});
})();`;

/** UTF-8 length without allocating for short strings. */
export const utf8Bytes = (s: string) => new TextEncoder().encode(s).length;

/**
 * The srcdoc: our head (CSP first, then the API), then the model's
 * document. The parser folds the model's `<html>`, `<head>` and `<body>`
 * tags into ours; its styles and scripts run after the API exists.
 */
export function frameDocument(html: string, dark = false): string {
  // The frame's colour scheme must match its iframe element's (the page's),
  // or the browser paints the frame opaque instead of transparent.
  return (
    '<!doctype html><html><head><meta charset="utf-8">' +
    `<meta name="color-scheme" content="${dark ? 'dark' : 'light'}">` +
    `<meta http-equiv="Content-Security-Policy" content="${FRAME_CSP}">` +
    '<meta name="referrer" content="no-referrer">' +
    `<script>${BOOTSTRAP}</script>` +
    '<style>html,body{margin:0;background:transparent;overflow:hidden}</style>' +
    '</head><body>' +
    html +
    '</body></html>'
  );
}

export interface FrameEntry {
  /** The `custom` node's id. */
  id: string;
  tokens: number;
  /** ms of the last refill. */
  at: number;
}

export interface FrameEmit {
  id: string;
  name: string;
  value?: unknown;
}

const NAME = /^[A-Za-z0-9_.:-]{1,64}$/;

/**
 * The page's filter for messages from frames. Pure (Node checks): only a
 * window we created (`frames`), from an opaque origin (`"null"`, what a
 * sandbox without allow-same-origin has), with our envelope, a short name,
 * a small JSON value, under the rate limit.
 */
export function acceptFrameMessage(
  data: unknown,
  source: unknown,
  origin: string,
  frames: Map<unknown, FrameEntry>,
  now: number,
): FrameEmit | null {
  const entry = source ? frames.get(source) : undefined;
  if (!entry) return null;
  if (origin !== 'null') return null;
  if (typeof data !== 'object' || data === null) return null;
  const d = data as Record<string, unknown>;
  if (d.stage !== 1 || d.kind !== 'emit') return null;
  if (typeof d.name !== 'string' || d.name.length > LIMITS.nameChars || !NAME.test(d.name)) return null;
  let value: unknown = undefined;
  if (d.value !== undefined) {
    let json: string;
    try {
      json = JSON.stringify(d.value);
    } catch {
      return null;
    }
    if (json === undefined || utf8Bytes(json) > LIMITS.valueBytes) return null;
    // A plain JSON copy: nothing but data crosses.
    value = JSON.parse(json);
  }
  entry.tokens = Math.min(LIMITS.burst, entry.tokens + ((now - entry.at) / 1000) * LIMITS.perSecond);
  entry.at = now;
  if (entry.tokens < 1) return null;
  entry.tokens -= 1;
  return {id: entry.id, name: d.name, value};
}

export interface ThemeColours {
  bg: string;
  surface: string;
  text: string;
  muted: string;
  accent: string;
  danger: string;
  dark: boolean;
}

/** Holds the live frames, forwards audio and presence to them, and filters what they send. */
export class SandboxHost {
  private frames = new Map<unknown, FrameEntry>();
  private iframes = new Map<HTMLIFrameElement, string>();
  private presence: {state: string; style: string} = {state: 'idle', style: 'ring'};

  constructor(private onEmit: (m: FrameEmit) => void) {
    window.addEventListener('message', (e) => {
      // A frame's script may emit before its load event: find its window among ours.
      if (e.source && !this.frames.has(e.source)) {
        for (const [f, id] of this.iframes) if (f.contentWindow === e.source) this.register(f, id);
      }
      const m = acceptFrameMessage(e.data, e.source, e.origin, this.frames, performance.now());
      if (m) this.onEmit(m);
    });
  }

  /** A new frame for node `id`; its window is known once it exists. */
  create(id: string, html: string): HTMLIFrameElement {
    const f = document.createElement('iframe');
    f.setAttribute('sandbox', 'allow-scripts');
    // No feature (camera, microphone, fullscreen, payment…) is delegated.
    f.setAttribute('allow', "camera 'none'; microphone 'none'; geolocation 'none'; fullscreen 'none'; payment 'none'; display-capture 'none'");
    f.setAttribute('referrerpolicy', 'no-referrer');
    f.setAttribute('loading', 'eager');
    f.className = 'b-custom-frame';
    f.srcdoc = frameDocument(html, this.dark());
    this.iframes.set(f, id);
    f.addEventListener('load', () => {
      this.register(f, id);
      this.post(f, {kind: 'theme', theme: this.theme()});
      this.post(f, {kind: 'presence', ...this.presence});
    });
    return f;
  }

  /** The frame's content changed: a new document, a new window. */
  reload(f: HTMLIFrameElement, html: string) {
    const id = this.iframes.get(f) ?? '';
    this.forget(f);
    this.iframes.set(f, id);
    f.srcdoc = frameDocument(html, this.dark());
  }

  private register(f: HTMLIFrameElement, id: string) {
    for (const [win, e] of this.frames) if (e.id === id && win !== f.contentWindow) this.frames.delete(win);
    if (f.contentWindow) this.frames.set(f.contentWindow, {id, tokens: LIMITS.burst, at: performance.now()});
  }

  forget(f: HTMLIFrameElement) {
    for (const [win] of this.frames) if (win === f.contentWindow) this.frames.delete(win);
    this.iframes.delete(f);
  }

  get count() {
    return this.iframes.size;
  }

  audio(source: string, bands: Uint8Array, level: number) {
    if (this.iframes.size === 0) return;
    const msg = {kind: 'audio', source, bands: Array.from(bands), level};
    for (const f of this.iframes.keys()) this.post(f, msg);
  }

  setPresence(state: string, style: string) {
    this.presence = {state, style};
    for (const f of this.iframes.keys()) this.post(f, {kind: 'presence', state, style});
  }

  themeChanged() {
    const theme = this.theme();
    for (const f of this.iframes.keys()) this.post(f, {kind: 'theme', theme});
  }

  private post(f: HTMLIFrameElement, msg: Record<string, unknown>) {
    // The frame's origin is opaque: '*' is the only target, and the window is ours.
    f.contentWindow?.postMessage({stage: 1, ...msg}, '*');
  }

  private dark() {
    return document.documentElement.dataset.scheme === 'dark';
  }

  private theme(): ThemeColours {
    const s = getComputedStyle(document.documentElement);
    const v = (n: string) => s.getPropertyValue(n).trim();
    return {
      bg: v('--bg'),
      surface: v('--surface'),
      text: v('--text'),
      muted: v('--muted'),
      accent: v('--accent'),
      danger: v('--danger'),
      dark: document.documentElement.dataset.scheme === 'dark',
    };
  }
}
