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
 * The WebSocket to the host: token from the URL fragment, `hello` first,
 * reconnection with backoff. Knows nothing of scenes: messages go to the
 * handler as they come.
 */
import {PROTOCOL, parseServerMessage, type ClientMessage, type ServerMessage} from './protocol';

export type ConnStatus = 'connecting' | 'open' | 'reconnecting' | 'refused' | 'closed' | 'no-token';

/** Anything that carries messages both ways: the WebSocket, or the demo's script. */
export interface Transport {
  send(m: ClientMessage): void;
  start(): void;
}

const TOKEN_KEY = 'stage.token';

/**
 * The page is inside the app's window (a frame of the Assistant tab), not a
 * browser window of its own. Comparing the two windows is allowed across
 * origins; nothing of the parent is read.
 */
export const embedded = (() => {
  try {
    return window.self !== window.top;
  } catch {
    return true;
  }
})();

/**
 * The token from `#token=…` (or a bare `#…`), then removed from the address
 * bar. Kept for this tab only (sessionStorage) so a reload still connects;
 * it never goes into a request line.
 */
export function readToken(): string | null {
  const raw = location.hash.replace(/^#/, '');
  let token: string | null = null;
  if (raw) {
    const params = new URLSearchParams(raw);
    token = params.get('token') ?? (raw.includes('=') ? null : decodeURIComponent(raw));
    history.replaceState(null, '', location.pathname + location.search);
  }
  try {
    if (token) sessionStorage.setItem(TOKEN_KEY, token);
    else token = sessionStorage.getItem(TOKEN_KEY);
  } catch {
    // No storage (private window): the token lives in memory only.
  }
  return token;
}

/** The stage's WebSocket on this origin, under the page's own path (`/stage/ws`). */
export function socketUrl(): string {
  const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
  const base = location.pathname.replace(/[^/]*$/, '');
  return `${proto}//${location.host}${base}ws`;
}

/** Backoff before attempt `n` (0-based): 0.5, 1, 2, 4, 8, 8… s, with ±20 % jitter. */
export const backoffMs = (n: number, rand = Math.random()) => Math.min(8000, 500 * 2 ** n) * (0.8 + 0.4 * rand);

/**
 * Page decision: close code 4401 (or 1008, policy) or `bye` with reason
 * `unauthorized` means the token was refused; `replaced` means another
 * page took over in a way that wants this one gone. Neither reconnects.
 */
const FINAL_BYE = new Set(['unauthorized', 'replaced', 'hidden']);
const FINAL_CLOSE = new Set([4401, 1008]);

export class Connection implements Transport {
  private ws: WebSocket | null = null;
  private attempt = 0;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private final = false;
  private hidden = false;

  constructor(
    private token: string,
    private onMessage: (m: ServerMessage) => void,
    private onStatus: (s: ConnStatus) => void,
    private url = socketUrl(),
  ) {}

  start() {
    this.final = false;
    this.open();
  }

  send(m: ClientMessage) {
    if (this.ws?.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify(m));
  }

  private open() {
    this.onStatus(this.attempt === 0 ? 'connecting' : 'reconnecting');
    let ws: WebSocket;
    try {
      ws = new WebSocket(this.url);
    } catch (e) {
      console.error('stage: cannot open the socket', e);
      this.retry();
      return;
    }
    this.ws = ws;
    ws.onopen = () => {
      ws.send(
        JSON.stringify({
          type: 'hello',
          protocol: PROTOCOL,
          token: this.token,
          viewport: {w: innerWidth, h: innerHeight},
          locale: navigator.language || 'en',
          embedded,
        } satisfies ClientMessage),
      );
    };
    ws.onmessage = (e) => {
      if (typeof e.data !== 'string') return;
      const m = parseServerMessage(e.data);
      if (!m) {
        console.warn('stage: unreadable message dropped');
        return;
      }
      if (m.type === 'welcome') {
        this.attempt = 0;
        this.onStatus('open');
      }
      // `hidden` closes the browser window; the app's own frame stays and
      // reconnects like after `stopping`.
      if (m.type === 'bye' && FINAL_BYE.has(m.reason) && !(embedded && m.reason === 'hidden')) {
        this.final = true;
        this.hidden = m.reason === 'hidden';
      }
      this.onMessage(m);
    };
    ws.onclose = (e) => {
      if (this.ws !== ws) return;
      this.ws = null;
      if (FINAL_CLOSE.has(e.code)) this.final = true;
      if (this.final) this.onStatus(this.hidden ? 'closed' : 'refused');
      else this.retry();
    };
    ws.onerror = () => {
      // onclose follows and decides.
    };
  }

  private retry() {
    if (this.timer) clearTimeout(this.timer);
    this.onStatus('reconnecting');
    this.timer = setTimeout(() => {
      this.timer = null;
      this.open();
    }, backoffMs(this.attempt));
    this.attempt = Math.min(this.attempt + 1, 10);
  }
}
