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
 * Small DOM helpers. Text from scenes is only ever set with `textContent`
 * (or as an attribute value): no scene string reaches `innerHTML`.
 */

type Attrs = Record<string, string | number | boolean | null | undefined>;

export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs: Attrs = {},
  ...kids: (Node | string | null | undefined | false)[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) setAttr(el, k, v);
  for (const k of kids) {
    if (k === null || k === undefined || k === false) continue;
    el.append(typeof k === 'string' ? document.createTextNode(k) : k);
  }
  return el;
}

export function setAttr(el: Element, k: string, v: string | number | boolean | null | undefined) {
  if (k === 'class') {
    el.className = v === null || v === undefined || v === false ? '' : String(v);
    return;
  }
  if (v === null || v === undefined || v === false) el.removeAttribute(k);
  else el.setAttribute(k, v === true ? '' : String(v));
}

/** Sets text only when it differs (a screen reader re-reads changed text). */
export function setText(el: Node, text: string | undefined | null) {
  const v = text ?? '';
  if (el.textContent !== v) el.textContent = v;
}

/** Shows or hides an element, keeping it in place. */
export function show(el: HTMLElement, on: boolean) {
  if (el.hidden === on) el.hidden = !on;
}

export const str = (v: unknown, fallback = ''): string => (typeof v === 'string' ? v : fallback);
export const num = (v: unknown, fallback = 0): number => (typeof v === 'number' && Number.isFinite(v) ? v : fallback);
/** An array prop, keeping only its object entries (a malformed item renders as nothing). */
export const arr = <T>(v: unknown): T[] =>
  Array.isArray(v) ? (v.filter((x) => typeof x === 'object' && x !== null) as T[]) : [];

/** A list of strings (a multi value, a string-list setting). */
export const strs = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : []);
export const oneOf = <T extends string>(v: unknown, allowed: readonly T[], fallback: T): T =>
  typeof v === 'string' && (allowed as readonly string[]).includes(v) ? (v as T) : fallback;

let uid = 0;
/** A DOM id for label/description links, never derived from scene data. */
export const domId = (prefix: string) => `s-${prefix}-${++uid}`;

/**
 * Keyed children of `parent`: one element per key, created once, updated
 * in place, reordered by moving, removed when gone. Used for list items,
 * options, fields: what a patch changes keeps its focus.
 */
export class Keyed<T, E extends HTMLElement = HTMLElement> {
  private map = new Map<string, {el: E; item: T}>();

  constructor(
    private parent: HTMLElement,
    private create: (item: T) => E,
    private update: (el: E, item: T) => void,
  ) {}

  sync(items: T[], keyOf: (item: T, i: number) => string) {
    const seen = new Set<string>();
    let prev: Element | null = null;
    items.forEach((item, i) => {
      let key = keyOf(item, i);
      // A duplicate key (the server should refuse it) still renders once per item.
      while (seen.has(key)) key += '~';
      seen.add(key);
      let entry = this.map.get(key);
      if (!entry) {
        entry = {el: this.create(item), item};
        this.map.set(key, entry);
      } else if (entry.item !== item) entry.item = item;
      this.update(entry.el, item);
      const want: Element | null = prev ? prev.nextElementSibling : this.parent.firstElementChild;
      if (want !== entry.el) this.parent.insertBefore(entry.el, want);
      prev = entry.el;
    });
    for (const [key, entry] of this.map) {
      if (!seen.has(key)) {
        entry.el.remove();
        this.map.delete(key);
      }
    }
  }

  get(key: string): E | undefined {
    return this.map.get(key)?.el;
  }

  get size() {
    return this.map.size;
  }
}

/** How long a pressed control waits for the host before it is usable again
 * (the host answered with nothing that touches its block). */
export const PRESS_WAIT_MS = 15000;
