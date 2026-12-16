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
 * Paste and drop on the stage (`docs/stage.md`, "Paste"): what the user
 * pastes (Cmd/Ctrl+V, Edit → Paste) or drops on the page, while no text
 * field has the focus, is uploaded to the host (`POST /stage/paste`, with
 * the token) and announced on the socket (`paste {id}`); the host shows it
 * and gives it to the assistant. In a text field it is an ordinary paste.
 *
 * Read from the event's `DataTransfer`: image files first (`files`, then
 * `items`: WebKit and Chromium fill one or the other for a screenshot),
 * then `text/plain`, then `text/html` reduced to its text. Nothing is
 * read from the clipboard without the user's gesture.
 */

export const IMAGE_TYPES = ['image/png', 'image/jpeg', 'image/webp', 'image/gif'] as const;
/** As the host: 12 MB per image, 200,000 characters of text. */
export const MAX_IMAGE_BYTES = 12 * 1024 * 1024;
export const MAX_TEXT_CHARS = 200_000;

export type Pasted = {kind: 'image'; blob: Blob; type: string} | {kind: 'text'; text: string};

/** The user is typing in a field: their paste is the field's. */
export function isEditable(target: EventTarget | null): boolean {
  const el = target as (HTMLElement & {type?: string; isContentEditable?: boolean}) | null;
  if (!el || typeof el !== 'object' || !('tagName' in el)) return false;
  const tag = String(el.tagName).toLowerCase();
  if (tag === 'textarea') return true;
  if (tag === 'input') {
    const type = String(el.type ?? 'text').toLowerCase();
    return !['button', 'checkbox', 'radio', 'range', 'submit', 'reset', 'file', 'color', 'image'].includes(type);
  }
  return el.isContentEditable === true;
}

const ENTITIES: Record<string, string> = {amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' '};

/** The text of an HTML fragment: tags out, block ends as new lines, entities decoded. Never parsed into the page. */
export function htmlToText(html: string): string {
  return html
    .replace(/<(script|style|head)[\s\S]*?<\/\1>/gi, '')
    .replace(/<br\s*\/?>/gi, '\n')
    .replace(/<\/(p|div|li|tr|h[1-6]|pre|blockquote)>/gi, '\n')
    .replace(/<[^>]*>/g, '')
    .replace(/&(#x[0-9a-f]+|#\d+|\w+);/gi, (m, e: string) => {
      if (e[0] === '#') {
        const n = e[1] === 'x' || e[1] === 'X' ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10);
        return Number.isFinite(n) && n > 0 && n < 0x110000 ? String.fromCodePoint(n) : m;
      }
      return ENTITIES[e.toLowerCase()] ?? m;
    })
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

interface TransferLike {
  files?: ArrayLike<File> | null;
  items?: ArrayLike<{kind: string; type: string; getAsFile(): File | null}> | null;
  getData(type: string): string;
}

/** What a paste or drop holds that the assistant can take, or null. */
export function readTransfer(dt: TransferLike | null): Pasted | null {
  if (!dt) return null;
  const isImage = (t: string) => (IMAGE_TYPES as readonly string[]).includes(t);
  for (const f of Array.from(dt.files ?? [])) {
    if (isImage(f.type)) return {kind: 'image', blob: f, type: f.type};
  }
  for (const it of Array.from(dt.items ?? [])) {
    if (it.kind === 'file' && isImage(it.type)) {
      const f = it.getAsFile();
      if (f) return {kind: 'image', blob: f, type: it.type};
    }
  }
  const text = dt.getData('text/plain');
  if (text && text.trim()) return {kind: 'text', text};
  const html = dt.getData('text/html');
  if (html) {
    const t = htmlToText(html);
    if (t) return {kind: 'text', text: t};
  }
  return null;
}

/** Uploads and fetches pastes. */
export interface PasteIO {
  /** The id the host gave, or an error message. */
  upload(p: Pasted): Promise<{id: string} | {error: string}>;
  /** A pasted image, for the `image` block. */
  image(id: string): Promise<Blob | null>;
}

/** `POST /stage/paste`, `GET /stage/paste/<id>` under the page's own path, with the token. */
export class HttpPasteIO implements PasteIO {
  private base = location.pathname.replace(/[^/]*$/, '');

  constructor(private token: string) {}

  async upload(p: Pasted): Promise<{id: string} | {error: string}> {
    const body = p.kind === 'image' ? p.blob : p.text.slice(0, MAX_TEXT_CHARS);
    const type = p.kind === 'image' ? p.type : 'text/plain; charset=utf-8';
    try {
      const r = await fetch(`${this.base}paste`, {
        method: 'POST',
        headers: {Authorization: `Bearer ${this.token}`, 'Content-Type': type},
        body,
        credentials: 'omit',
        cache: 'no-store',
      });
      if (!r.ok) return {error: (await r.text()).slice(0, 200) || String(r.status)};
      const v = (await r.json()) as {id?: unknown};
      return typeof v.id === 'string' ? {id: v.id} : {error: 'bad answer'};
    } catch {
      return {error: ''};
    }
  }

  async image(id: string): Promise<Blob | null> {
    if (!/^[a-z0-9_-]{1,40}$/.test(id)) return null;
    try {
      const r = await fetch(`${this.base}paste/${id}`, {
        headers: {Authorization: `Bearer ${this.token}`},
        credentials: 'omit',
        cache: 'no-store',
      });
      return r.ok ? await r.blob() : null;
    } catch {
      return null;
    }
  }
}

/**
 * A paste forwarded by the app's window around this frame (the shell had
 * the focus on the Conversation tab): accepted only inside a frame and only
 * from `window.parent`. `null` for anything else.
 */
export function forwardedPaste(data: unknown, fromParent: boolean, embedded: boolean): Pasted | null {
  if (!fromParent || !embedded || typeof data !== 'object' || data === null) return null;
  const d = data as {type?: unknown; text?: unknown; blob?: unknown; mime?: unknown};
  if (d.type !== 'clone-studio:paste') return null;
  if (typeof d.text === 'string' && d.text.trim()) return {kind: 'text', text: d.text};
  if (typeof Blob !== 'undefined' && d.blob instanceof Blob && typeof d.mime === 'string'
    && (IMAGE_TYPES as readonly string[]).includes(d.mime)) {
    return {kind: 'image', blob: d.blob, type: d.mime};
  }
  return null;
}
