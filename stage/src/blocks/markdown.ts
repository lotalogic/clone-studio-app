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
 * A small Markdown renderer for answers written by another AI (a
 * `transcript` with `format: 'markdown'`). The text is untrusted: it is
 * parsed into a tree here and drawn with `createElement` and text nodes
 * only, never `innerHTML`. So an HTML tag in it is shown as text; a link
 * shows its words and its address but the page never navigates (only
 * http and https addresses are kept, as text); an image is never loaded
 * (its description shows). Covered: headings, paragraphs, line breaks,
 * bold, italic, strikethrough, inline code, fenced code blocks (with the
 * page's own Copy button), bullet and numbered lists (nested), quotes,
 * rules, tables (scrolling sideways).
 */
import {t} from '../i18n';
import {h, setAttr} from './dom';
import {icon} from './icons';
import {copyText} from './layout';

export type Inline =
  | {t: 'text'; s: string}
  | {t: 'strong' | 'em' | 'del'; kids: Inline[]}
  | {t: 'code'; s: string}
  | {t: 'link'; href: string | null; kids: Inline[]}
  | {t: 'img'; alt: string}
  | {t: 'br'};

export type Align = 'left' | 'center' | 'right' | null;

export type MdBlock =
  | {t: 'h'; level: number; kids: Inline[]}
  | {t: 'p'; kids: Inline[]}
  | {t: 'code'; lang: string; text: string}
  | {t: 'list'; ordered: boolean; start: number; items: MdBlock[][]}
  | {t: 'quote'; blocks: MdBlock[]}
  | {t: 'hr'}
  | {t: 'table'; align: Align[]; head: Inline[][]; rows: Inline[][][]};

/** Nesting kept (lists, quotes, emphasis): deeper is shown as text. */
const MAX_DEPTH = 8;
/** Longest text parsed; the rest is shown as it is. */
const MAX_CHARS = 64_000;
/** Most table columns and rows drawn. */
const MAX_COLS = 30;
const MAX_ROWS = 500;

/** An address the page may show as a link's target: http or https only. */
export function safeHref(raw: string): string | null {
  const s = raw.trim();
  // eslint-disable-next-line no-control-regex
  if (!/^https?:\/\//i.test(s) || /[\s\u0000-\u001f\u007f]/.test(s)) return null;
  try {
    const u = new URL(s);
    return u.protocol === 'http:' || u.protocol === 'https:' ? u.href : null;
  } catch {
    return null;
  }
}

const LIST = /^( {0,12})([-*+]|\d{1,9}[.)])(?:[ \t]+(.*))?$/;
const FENCE = /^ {0,3}(`{3,}|~{3,})\s*([^`\s]*)/;
const HEADING = /^ {0,3}(#{1,6})(?:[ \t]+(.*?))?[ \t]*#*[ \t]*$/;
const RULE = /^ {0,3}([-*_])([ \t]*\1){2,}[ \t]*$/;
const QUOTE = /^ {0,3}>/;

const indentOf = (l: string) => /^ */.exec(l)![0].length;

function isSeparator(l: string | undefined): boolean {
  return l !== undefined && l.includes('-') && /^\s*\|?\s*:?-{1,}:?\s*(\|\s*:?-{1,}:?\s*)*\|?\s*$/.test(l);
}

function cells(l: string): string[] {
  let s = l.trim();
  if (s.startsWith('|')) s = s.slice(1);
  if (s.endsWith('|') && !s.endsWith('\\|')) s = s.slice(0, -1);
  const out: string[] = [];
  let cur = '';
  for (let i = 0; i < s.length; i++) {
    if (s[i] === '\\' && s[i + 1] === '|') {
      cur += '|';
      i++;
    } else if (s[i] === '|') {
      out.push(cur.trim());
      cur = '';
    } else cur += s[i];
  }
  out.push(cur.trim());
  return out.slice(0, MAX_COLS);
}

function alignOf(c: string): Align {
  const l = c.startsWith(':');
  const r = c.endsWith(':');
  return l && r ? 'center' : r ? 'right' : l ? 'left' : null;
}

/** A line that starts another block (it ends a paragraph). */
function startsBlock(l: string, next: string | undefined): boolean {
  return (
    FENCE.test(l) ||
    HEADING.test(l) ||
    RULE.test(l) ||
    QUOTE.test(l) ||
    LIST.test(l) ||
    (l.includes('|') && isSeparator(next))
  );
}

/** The blocks of `src` (Markdown as chat models write it). */
export function parseMarkdown(src: string, depth = 0): MdBlock[] {
  const text = String(src ?? '');
  if (depth === 0 && text.length > MAX_CHARS) {
    return [...parseMarkdown(text.slice(0, MAX_CHARS), 0), {t: 'p', kids: [{t: 'text', s: text.slice(MAX_CHARS)}]}];
  }
  if (depth > MAX_DEPTH) return text.trim() ? [{t: 'p', kids: [{t: 'text', s: text}]}] : [];
  const lines = text.replace(/\r\n?/g, '\n').replace(/\t/g, '    ').split('\n');
  const out: MdBlock[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) {
      i++;
      continue;
    }
    const fence = FENCE.exec(line);
    if (fence) {
      const mark = fence[1];
      const body: string[] = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith(mark)) body.push(lines[i++]);
      i++;
      out.push({t: 'code', lang: fence[2].slice(0, 30), text: body.join('\n')});
      continue;
    }
    const head = HEADING.exec(line);
    if (head) {
      out.push({t: 'h', level: head[1].length, kids: inline(head[2] ?? '', depth)});
      i++;
      continue;
    }
    if (RULE.test(line)) {
      out.push({t: 'hr'});
      i++;
      continue;
    }
    if (QUOTE.test(line)) {
      const body: string[] = [];
      while (i < lines.length && lines[i].trim() && QUOTE.test(lines[i])) body.push(lines[i++].replace(/^ {0,3}> ?/, ''));
      out.push({t: 'quote', blocks: parseMarkdown(body.join('\n'), depth + 1)});
      continue;
    }
    if (line.includes('|') && isSeparator(lines[i + 1])) {
      const headCells = cells(line);
      const align = cells(lines[i + 1]).map(alignOf);
      i += 2;
      const rows: Inline[][][] = [];
      while (i < lines.length && lines[i].trim() && lines[i].includes('|')) {
        const r = cells(lines[i++]);
        if (rows.length < MAX_ROWS) rows.push(headCells.map((_c, k) => inline(r[k] ?? '', depth)));
      }
      out.push({t: 'table', align: headCells.map((_c, k) => align[k] ?? null), head: headCells.map((c) => inline(c, depth)), rows});
      continue;
    }
    const first = LIST.exec(line);
    if (first) {
      const base = first[1].length;
      const ordered = /\d/.test(first[2]);
      const items: string[][] = [];
      let offset = base + first[2].length + 1;
      while (i < lines.length) {
        const l = lines[i];
        const m = LIST.exec(l);
        if (m && m[1].length <= base + 1 && /\d/.test(m[2]) === ordered) {
          items.push([m[3] ?? '']);
          offset = m[1].length + m[2].length + 1;
          i++;
          continue;
        }
        if (!l.trim()) {
          const next = lines[i + 1];
          const nm = next === undefined ? null : LIST.exec(next);
          const goesOn =
            next !== undefined && next.trim() !== '' && (indentOf(next) > base + 1 || (!!nm && nm[1].length <= base + 1 && /\d/.test(nm[2]) === ordered));
          if (!goesOn) break;
          items[items.length - 1].push('');
          i++;
          continue;
        }
        if (indentOf(l) > base) {
          items[items.length - 1].push(l.slice(Math.min(indentOf(l), offset)));
          i++;
          continue;
        }
        if (startsBlock(l, lines[i + 1])) break;
        // A lazy continuation of the item's paragraph.
        items[items.length - 1].push(l.trim());
        i++;
      }
      out.push({
        t: 'list',
        ordered,
        start: ordered ? Math.min(parseInt(first[2], 10) || 1, 1e9) : 1,
        items: items.map((it) => parseMarkdown(it.join('\n'), depth + 1)),
      });
      continue;
    }
    const body = [line.trim()];
    i++;
    while (i < lines.length && lines[i].trim() && !startsBlock(lines[i], lines[i + 1])) body.push(lines[i++].trim());
    out.push({t: 'p', kids: inline(body.join('\n'), depth)});
  }
  return out;
}

/** `[words](address)` at `i` (on its `[`): the words, the address, where it ends. */
function linkAt(s: string, i: number): {text: string; url: string; end: number} | null {
  let level = 0;
  let j = i;
  for (; j < s.length; j++) {
    if (s[j] === '\\') j++;
    else if (s[j] === '[') level++;
    else if (s[j] === ']' && --level === 0) break;
  }
  if (j >= s.length || s[j + 1] !== '(') return null;
  const close = s.indexOf(')', j + 2);
  if (close < 0) return null;
  const inside = s.slice(j + 2, close).trim();
  // An optional title after the address ("… \"title\"") is dropped.
  const url = inside.replace(/^<|>$/g, '').split(/\s+/)[0] ?? '';
  return {text: s.slice(i + 1, j), url, end: close + 1};
}

const WORD = /[\p{L}\p{N}]/u;
const SPACE = /\s/;

/** The inline marks of one paragraph, heading or cell. */
export function inline(s: string, depth = 0): Inline[] {
  const out: Inline[] = [];
  let buf = '';
  const flush = () => {
    if (buf) out.push({t: 'text', s: buf});
    buf = '';
  };
  const deep = depth >= MAX_DEPTH;
  let i = 0;
  /** `d` opens at `i` and closes later: its content's end, else -1. */
  const closing = (d: string): number => {
    const after = s[i + d.length];
    if (!after || SPACE.test(after)) return -1;
    if (d[0] === '_' && i > 0 && WORD.test(s[i - 1])) return -1;
    let j = i + d.length;
    for (;;) {
      j = s.indexOf(d, j);
      if (j < 0) return -1;
      // The closing run is the last of a longer one ("***" closes "**" at its end).
      if (s[j + d.length] === d[0]) {
        j++;
        continue;
      }
      const okBefore = j > i + d.length && !SPACE.test(s[j - 1]);
      const okAfter = d[0] !== '_' || !WORD.test(s[j + d.length] ?? '');
      if (okBefore && okAfter) return j;
      j++;
    }
  };
  while (i < s.length) {
    const c = s[i];
    if (c === '\\' && i + 1 < s.length && /[\\`*_{}[\]()#+\-.!|~<>]/.test(s[i + 1])) {
      buf += s[i + 1];
      i += 2;
      continue;
    }
    if (c === '\n') {
      flush();
      out.push({t: 'br'});
      i++;
      continue;
    }
    if (c === '`') {
      let n = 0;
      while (s[i + n] === '`') n++;
      const tick = '`'.repeat(n);
      const end = s.indexOf(tick, i + n);
      if (end > i + n - 1 && end >= 0) {
        flush();
        out.push({t: 'code', s: s.slice(i + n, end).replace(/^ (.+) $/, '$1')});
        i = end + n;
        continue;
      }
      buf += tick;
      i += n;
      continue;
    }
    if (c === '!' && s[i + 1] === '[') {
      const l = linkAt(s, i + 1);
      if (l) {
        flush();
        out.push({t: 'img', alt: l.text});
        i = l.end;
        continue;
      }
    }
    if (c === '[' && !deep) {
      const l = linkAt(s, i);
      if (l) {
        flush();
        out.push({t: 'link', href: safeHref(l.url), kids: inline(l.text, depth + 1)});
        i = l.end;
        continue;
      }
    }
    if (c === '<') {
      const m = /^<(https?:\/\/[^\s<>]+)>/i.exec(s.slice(i, i + 2100));
      if (m) {
        flush();
        out.push({t: 'link', href: safeHref(m[1]), kids: [{t: 'text', s: m[1]}]});
        i += m[0].length;
        continue;
      }
    }
    if (!deep && (c === '*' || c === '_' || c === '~')) {
      const marks: [string, 'strong' | 'em' | 'del'][] =
        c === '~' ? [['~~', 'del']] : [[c + c, 'strong'], [c, 'em']];
      let done = false;
      for (const [d, kind] of marks) {
        if (!s.startsWith(d, i)) continue;
        const end = closing(d);
        if (end < 0) continue;
        flush();
        out.push({t: kind, kids: inline(s.slice(i + d.length, end), depth + 1)});
        i = end + d.length;
        done = true;
        break;
      }
      if (done) continue;
    }
    buf += c;
    i++;
  }
  flush();
  return out;
}

// ------------------------------------------------------------ drawing

function drawInline(parent: HTMLElement, items: Inline[]) {
  for (const it of items) {
    switch (it.t) {
      case 'text':
        parent.append(document.createTextNode(it.s));
        break;
      case 'br':
        parent.append(h('br'));
        break;
      case 'code':
        parent.append(h('code', {class: 'md-code-inline'}, it.s));
        break;
      case 'strong':
      case 'em':
      case 'del': {
        const el = h(it.t);
        drawInline(el, it.kids);
        parent.append(el);
        break;
      }
      case 'link': {
        // Never an <a>: the page does not navigate. The address is shown
        // (and in the tooltip) so the reader sees where it points.
        const el = h('span', {class: it.href ? 'md-link' : 'md-link is-refused'});
        drawInline(el, it.kids);
        parent.append(el);
        const words = el.textContent ?? '';
        if (it.href && words.trim() !== it.href && words.trim() + '/' !== it.href) {
          setAttr(el, 'title', it.href);
          parent.append(h('span', {class: 'md-link-url'}, ` (${it.href})`));
        }
        break;
      }
      case 'img':
        parent.append(h('span', {class: 'md-img'}, icon('image', 14) ?? '', it.alt || ' '));
        break;
    }
  }
}

function codeBlock(b: {lang: string; text: string}): HTMLElement {
  const copy = h('button', {type: 'button', class: 'md-copy'});
  let copied = 0;
  const paint = () => {
    const label = copied ? t().copied : t().copy;
    setAttr(copy, 'data-label', label);
    setAttr(copy, 'aria-label', label);
  };
  copy.addEventListener('click', () => {
    void copyText(b.text).then(
      () => {
        window.clearTimeout(copied);
        copied = window.setTimeout(() => {
          copied = 0;
          paint();
        }, 1500);
        paint();
      },
      () => {},
    );
  });
  paint();
  const head = h('div', {class: 'md-code-head'}, h('span', {class: 'md-code-lang'}, b.lang), copy);
  return h('div', {class: 'md-code'}, head, h('pre', {class: 'md-pre'}, h('code', {}, b.text)));
}

function drawBlock(b: MdBlock): HTMLElement {
  switch (b.t) {
    case 'h': {
      const el = h('div', {class: `md-h md-h${b.level}`, role: 'heading', 'aria-level': Math.min(6, b.level + 2)});
      drawInline(el, b.kids);
      return el;
    }
    case 'p': {
      const el = h('p', {class: 'md-p'});
      drawInline(el, b.kids);
      return el;
    }
    case 'code':
      return codeBlock(b);
    case 'hr':
      return h('hr', {class: 'md-hr'});
    case 'quote':
      return h('blockquote', {class: 'md-quote'}, ...b.blocks.map(drawBlock));
    case 'list': {
      const el = b.ordered ? h('ol', {class: 'md-list', start: b.start === 1 ? null : b.start}) : h('ul', {class: 'md-list'});
      for (const item of b.items) el.append(h('li', {}, ...item.map(drawBlock)));
      return el;
    }
    case 'table': {
      const cell = (tag: 'th' | 'td', kids: Inline[], k: number) => {
        const a = b.align[k];
        const el = h(tag, {class: a ? `md-al-${a}` : null});
        drawInline(el, kids);
        return el;
      };
      const head = h('thead', {}, h('tr', {}, ...b.head.map((c, k) => cell('th', c, k))));
      const body = h('tbody', {}, ...b.rows.map((r) => h('tr', {}, ...r.map((c, k) => cell('td', c, k)))));
      return h('div', {class: 'md-table', tabindex: 0}, h('table', {}, head, body));
    }
  }
}

/** `src` drawn as inert DOM (see the module's comment). */
export function renderMarkdown(src: string): HTMLElement {
  return h('div', {class: 'md'}, ...parseMarkdown(src).map(drawBlock));
}
