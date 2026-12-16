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
import type {TerminalNode, TerminalRun} from '../protocol';
import {h, setAttr, setText, str, strs} from './dom';
import {icon} from './icons';
import type {Block, BlockContext} from './types';

/**
 * What an interactive terminal sends for the program (the `input` event's
 * value, change 56): a key by name, Control with a letter, typed text, a
 * pasted text, a press on the link, or the size of the grid. The host
 * turns them into the bytes a terminal sends (it knows the modes the
 * program set); the page never builds an escape sequence.
 */
export type TerminalInput =
  | {key: string}
  | {ctrl: string}
  | {text: string}
  | {paste: string}
  | {link: true}
  | {size: {cols: number; rows: number}}
  | {close: true};

const KEYS: Record<string, string> = {
  Enter: 'Enter', Backspace: 'Backspace', Delete: 'Delete', Escape: 'Escape',
  ArrowUp: 'Up', ArrowDown: 'Down', ArrowLeft: 'Left', ArrowRight: 'Right',
  Home: 'Home', End: 'End', PageUp: 'PageUp', PageDown: 'PageDown',
};
const ARROWS: Record<string, string> = {ArrowUp: 'Up', ArrowDown: 'Down', ArrowLeft: 'Left', ArrowRight: 'Right'};
/** The longest typed text and the longest paste of one message, in characters. */
const TEXT_CHARS = 64;
const PASTE_CHARS = 4096;
/** Messages a paste is cut into at most: the rest is dropped. */
const PASTE_PARTS = 4;

interface KeyLike {
  key: string;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  metaKey: boolean;
  isComposing?: boolean;
}

/**
 * What a key press is. An input: the key goes to the program. `copy`: the
 * selection is copied (Ctrl+C with a selection, Ctrl+Shift+C). `null`: not
 * a key of ours: characters come through the field's `input` event (so a
 * layout's dead keys, AltGr and an input method work), a paste through its
 * `paste` event (Ctrl+V, Shift+Insert, the menu), and the Command key's
 * shortcuts stay the browser's.
 */
export function keyInput(e: KeyLike, selected: boolean): TerminalInput | 'copy' | null {
  if (e.isComposing || e.metaKey) return null;
  if (e.key === 'Tab') return e.ctrlKey || e.altKey ? null : {key: e.shiftKey ? 'BackTab' : 'Tab'};
  // An arrow with Shift, Alt or Control held is the program's (its pager
  // moves with them): named with its modifiers, in this order.
  const arrow = ARROWS[e.key];
  if (arrow && (e.shiftKey || e.altKey || e.ctrlKey)) {
    return {key: `${e.ctrlKey ? 'Ctrl+' : ''}${e.altKey ? 'Alt+' : ''}${e.shiftKey ? 'Shift+' : ''}${arrow}`};
  }
  if (e.ctrlKey && !e.altKey) {
    const k = e.key.toLowerCase();
    if (k === 'c' && (selected || e.shiftKey)) return 'copy';
    if (e.shiftKey || k === 'v') return null;
    return k.length === 1 && k >= 'a' && k <= 'z' ? {ctrl: k} : null;
  }
  if (e.altKey || (e.shiftKey && e.key === 'Insert')) return null;
  const key = KEYS[e.key];
  return key ? {key} : null;
}

/** `text` as messages of at most `max` characters (not UTF-16 units). */
export function parts(text: string, max: number): string[] {
  const chars = Array.from(text);
  const out: string[] = [];
  for (let i = 0; i < chars.length; i += max) out.push(chars.slice(i, i + max).join(''));
  return out;
}

/**
 * The grid that fits a terminal `width` pixels wide whose cell is `cellW`
 * by `cellH` at the full font size, in a window `viewH` tall: as many
 * columns as fit (160 at most); under 80 the font shrinks (to 0.7 at
 * most) before columns are given up, so no row ever needs to scroll
 * sideways. Rows: a first count of those the window's height leaves for
 * the screen area (the block then measures), between 4 and 60. They are
 * the rows *shown*: the program always gets `ROWS` of them (change 59).
 */
export function gridSize(width: number, cellW: number, cellH: number, viewH: number): {cols: number; rows: number; scale: number} | null {
  if (!(width > 0) || !(cellW > 0) || !(cellH > 0)) return null;
  const fit = (scale: number) => Math.floor(width / (cellW * scale));
  let scale = 1;
  if (fit(1) < 80) scale = Math.max(0.7, width / (80 * cellW));
  // A hair under, so that rounding never leaves the last column outside.
  scale = Math.floor(scale * 1000) / 1000;
  const cols = Math.max(20, Math.min(COLS, fit(scale)));
  // What a step keeps around its terminal (the stage's margins, the
  // card's, the window's bar, the note and the answer): the rows are what
  // is left, so that the step needs no vertical scrollbar.
  const around = 380;
  const rows = Math.max(VIEW_ROWS, Math.min(VIEW_MAX, Math.floor((viewH - around) / (cellH * scale))));
  return {cols, rows, scale};
}

/**
 * The terminal's own colours, the same in the light and the dark theme: a
 * program draws for a dark terminal, and its 24-bit colours are used as
 * given, so the background they are read on must not change with the
 * theme. The sixteen named colours are the page's choice: each is legible
 * on `BG` (a contrast of 4.5 or more, "black" included, which a real
 * terminal would draw invisible). `styles.css` reads `BG` and `FG` through
 * the two custom properties set on the block.
 */
const BG = '#14161b';
const FG = '#d7dae0';
const PALETTE = [
  '#8a909c', '#f0717b', '#8fcf7a', '#e2c275', '#6fb0f5', '#d08ae6', '#5fcfd6', '#cfd3da',
  '#a4abb6', '#ff8f96', '#a9e391', '#f2d68a', '#92c6ff', '#e3a8f5', '#86e3e8', '#ffffff',
];
/**
 * A row's height in `em` where the `lh` unit is not known. Rows take the
 * font's own line height (`line-height: normal` in `styles.css`): that is
 * the height block and box-drawing characters are designed to fill, so a
 * logo made of them has no gap between its rows.
 */
const LINE = 1.2;
/** The screen's own padding (`styles.css`): both sides, and top with bottom. */
const PAD_X = 32;
const PAD_Y = 28;
const ROWS = 40;
const COLS = 160;
/** The rows that scrolled off the top of the screen, kept above it. */
const HISTORY = 500;
/** The fewest and the most rows the window shows, whatever the page's height. */
const VIEW_ROWS = 4;
const VIEW_MAX = 60;
/** The least contrast a run's text keeps with its background. */
const LEGIBLE = 4.5;

type Rgb = [number, number, number];

const rgbOf = (hex: string): Rgb => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as Rgb;
const hexOf = (c: Rgb) => `#${c.map((v) => Math.round(v).toString(16).padStart(2, '0')).join('')}`;
const mix = (a: Rgb, b: Rgb, t: number): Rgb => a.map((v, i) => v + (b[i] - v) * t) as Rgb;

/** WCAG relative luminance. */
function luminance(c: Rgb): number {
  const [r, g, b] = c.map((v) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: Rgb, b: Rgb): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

/**
 * A colour of a run as an RGB value: one of the sixteen (a whole number
 * from 0 to 15) or `#rrggbb`. Anything else is no colour: no text of the
 * scene ever becomes CSS.
 */
function colour(v: unknown): Rgb | null {
  if (typeof v === 'number') return Number.isInteger(v) && v >= 0 && v < 16 ? rgbOf(PALETTE[v]) : null;
  return typeof v === 'string' && /^#[0-9a-fA-F]{6}$/.test(v) ? rgbOf(v) : null;
}

/** `fg` moved towards white or black until it can be read on `bg`. */
function legible(fg: Rgb, bg: Rgb): Rgb {
  if (contrast(fg, bg) >= LEGIBLE) return fg;
  const white: Rgb = [255, 255, 255];
  const black: Rgb = [0, 0, 0];
  const to = contrast(white, bg) >= contrast(black, bg) ? white : black;
  for (let t = 0.125; t < 1; t += 0.125) {
    const c = mix(fg, to, t);
    if (contrast(c, bg) >= LEGIBLE) return c;
  }
  return to;
}

/** The runs of a row that can be drawn: whole lengths inside the row. */
function runsOf(v: unknown): TerminalRun[] {
  if (!Array.isArray(v)) return [];
  const out: TerminalRun[] = [];
  let left = COLS;
  for (const r of v.slice(0, COLS) as TerminalRun[]) {
    if (typeof r !== 'object' || r === null || !Number.isInteger(r.len) || r.len < 1 || r.len > left) break;
    left -= r.len;
    out.push(r);
  }
  return out;
}

/** The full block: a cell wholly in the foreground colour. */
const BLOCK = '\u2588';

/**
 * A span for `text` drawn as `run` says; its colours are values computed
 * here. `solid`: the text is full blocks only, drawn as cells filled with
 * the foreground colour rather than as glyphs, whose edges would leave
 * hairlines between the cells of a logo.
 */
function span(text: string, run: TerminalRun, solid = false): HTMLElement {
  let fg = colour(run.fg);
  let bg = colour(run.bg);
  if (run.inverse === true) [fg, bg] = [bg ?? rgbOf(BG), fg ?? rgbOf(FG)];
  const el = h('span', {class: 'b-terminal-run'}, text);
  if (solid) {
    let fill = fg ?? rgbOf(FG);
    if (run.dim === true) fill = mix(fill, bg ?? rgbOf(BG), 0.4);
    el.style.color = el.style.backgroundColor = hexOf(fill);
    return el;
  }
  if (run.bold === true) el.classList.add('is-bold');
  if (run.italic === true) el.classList.add('is-italic');
  if (run.underline === true) el.classList.add('is-underline');
  const dim = run.dim === true;
  if (fg || bg || dim) {
    const back = bg ?? rgbOf(BG);
    let front = fg ?? rgbOf(FG);
    if (dim) front = mix(front, back, 0.4);
    el.style.color = hexOf(legible(front, back));
    if (bg) el.style.backgroundColor = hexOf(bg);
  }
  return el;
}

/**
 * Draws one row from its text and runs; `was` is what it was last drawn
 * from (an unchanged row is left alone). Returns what it is drawn from.
 */
function drawRow(el: HTMLElement, line: string, end: string, styles: unknown, was: string | undefined): string {
  const runs = runsOf(styles);
  if (!runs.length) {
    // Text nodes keep program output inert, including HTML and escape sequences.
    // A row that had runs is rewritten whole: the same text may have lost its colours.
    if (was) el.textContent = line + end;
    else setText(el, line + end);
    return '';
  }
  const key = JSON.stringify([line, end, runs]);
  if (was === key) return key;
  // Counted in characters, as the host counts them, not in UTF-16 units.
  const chars = Array.from(line);
  const parts: (HTMLElement | string)[] = [];
  let at = 0;
  for (const run of runs) {
    if (at >= chars.length) break;
    // Full blocks apart from the rest of the run (see `span`).
    let piece = '';
    const flush = () => {
      if (piece) parts.push(span(piece, run, piece[0] === BLOCK));
      piece = '';
    };
    for (const c of chars.slice(at, at + run.len)) {
      if (piece && (c === BLOCK) !== (piece[0] === BLOCK)) flush();
      piece += c;
    }
    flush();
    at += run.len;
  }
  el.replaceChildren(...parts, chars.slice(at).join('') + end);
  return key;
}

/**
 * Where a scrolling view `viewH` tall goes to show the cursor's row
 * (`rowTop` to `rowTop + rowH` in the content, `null`: no cursor) of a
 * content `contentH` tall: the bottom of the content, which is where a
 * program writes, or higher when the cursor's row is above that.
 */
export function followTop(contentH: number, viewH: number, rowTop: number | null, rowH: number): number {
  const bottom = Math.max(0, contentH - viewH);
  if (rowTop === null) return bottom;
  // The row whole, with the row above it when there is room.
  const top = Math.max(0, rowTop - (viewH >= 3 * rowH ? rowH : 0));
  return Math.min(bottom, top);
}

export function terminal(node: TerminalNode, ctx?: BlockContext): Block<TerminalNode> {
  const screen = h('span', {class: 'b-terminal-screen'});
  const caret = h('span', {class: 'b-terminal-cursor', 'aria-hidden': 'true', hidden: true});
  // What scrolled off the top of the program's screen (change 57), above
  // it in the same scrolling area.
  const past = h('span', {class: 'b-terminal-history'});
  const pre = h('pre', {class: 'b-terminal-pre'}, past, screen);
  // A window around the screen: a bar with three decorative discs and the
  // title, which is the node's `label` (the host's text; a title the
  // program sets is dropped by the host's screen model).
  const title = h('span', {class: 'b-terminal-title'});
  const dots = h('span', {class: 'b-terminal-dots', 'aria-hidden': 'true'}, h('i'), h('i'), h('i'));
  // The window's close control (change 70), where the host offers one: a
  // press sends `{close: true}`, never a key for the program.
  const closeBtn = h('button', {type: 'button', class: 'b-terminal-close', hidden: true});
  const closeIcon = icon('close', 16);
  if (closeIcon) closeBtn.append(closeIcon);
  const bar = h('div', {class: 'b-terminal-bar'}, dots, title, closeBtn);
  // A terminal's grid is never mirrored, nor its window's buttons.
  // Shown over the screen area while the program starts (`busy`, change
  // 58): a spinner and the host's text, so that the window is there, at
  // its size, before the first screen.
  const busyText = h('span', {class: 'b-terminal-busy-text'});
  const busy = h('div', {class: 'b-terminal-busy', role: 'status', hidden: true},
    h('span', {class: 'b-terminal-spinner', 'aria-hidden': 'true'}), busyText);
  const el = h('div', {class: 'b-terminal', role: 'region', 'aria-live': 'off', dir: 'ltr'}, bar, pre, busy);
  el.style.setProperty('--terminal-bg', BG);
  el.style.setProperty('--terminal-fg', FG);
  const rows: HTMLElement[] = [];
  /** What each row was drawn from: an unchanged row is left alone. */
  const drawn: string[] = [];
  screen.append(caret);
  let current = node;
  const pastRows: HTMLElement[] = [];
  const pastDrawn: string[] = [];
  /** The rows of the grid the host was last told, when interactive. */
  let gridRows = 0;
  /** The rows the window shows: the grid's, fewer on a very short page. */
  let viewRows = 0;
  /** What the view last followed: it moves when the screen does. */
  let followed = '';
  // The view on the cursor's row: after every change of the screen and
  // every key sent, wherever the user had scrolled to.
  const follow = () => {
    if (!(pre.clientHeight > 0)) return;
    const cursor = caret.hidden ? null : caret.getBoundingClientRect();
    const rowTop = cursor ? cursor.top - pre.getBoundingClientRect().top + pre.scrollTop : null;
    pre.scrollTop = followTop(pre.scrollHeight, pre.clientHeight, rowTop, cursor ? cursor.height : 0);
  };
  const send = (input: TerminalInput) => {
    if (current.props?.interactive !== true) return;
    if (!('size' in input)) follow();
    ctx?.emit(current.id, 'input', input);
  };
  closeBtn.addEventListener('click', () => {
    if (!closeBtn.hidden) send({close: true});
  });

  // ---- the keyboard (an interactive terminal only)
  // A field the size of a cell, kept at the cursor: it has the focus, so
  // text arrives as the browser composed it and a paste as a paste.
  const field = h('textarea', {
    class: 'b-terminal-field',
    rows: '1',
    autocapitalize: 'off',
    autocomplete: 'off',
    autocorrect: 'off',
    spellcheck: 'false',
    'aria-hidden': 'true',
    tabindex: '-1',
  }) as HTMLTextAreaElement;
  let composing = false;
  const selection = () => {
    const s = typeof window.getSelection === 'function' ? window.getSelection() : null;
    return s && !s.isCollapsed && s.anchorNode && pre.contains(s.anchorNode) ? s.toString() : '';
  };
  const flush = () => {
    const typed = field.value || '';
    field.value = '';
    for (const text of parts(typed, TEXT_CHARS)) send({text});
  };
  field.addEventListener('keydown', (e) => {
    const input = keyInput(e, !!selection());
    if (!input) return;
    e.preventDefault();
    if (input === 'copy') void navigator.clipboard?.writeText(selection()).catch(() => {});
    else send(input);
  });
  field.addEventListener('compositionstart', () => {
    composing = true;
  });
  field.addEventListener('compositionend', () => {
    composing = false;
    flush();
  });
  field.addEventListener('input', (e) => {
    if (!composing && !(e as InputEvent).isComposing) flush();
  });
  // A keyboard on glass sends no key event for these two.
  field.addEventListener('beforeinput', (e) => {
    const type = (e as InputEvent).inputType;
    if (type === 'insertLineBreak' || type === 'insertParagraph') {
      e.preventDefault();
      send({key: 'Enter'});
    } else if (type === 'deleteContentBackward' && !field.value) {
      e.preventDefault();
      send({key: 'Backspace'});
    }
  });
  field.addEventListener('paste', (e) => {
    e.preventDefault();
    const text = (e as ClipboardEvent).clipboardData?.getData('text/plain') ?? '';
    for (const paste of parts(text, PASTE_CHARS).slice(0, PASTE_PARTS)) send({paste});
  });
  field.addEventListener('focus', () => el.classList.add('is-focused'));
  field.addEventListener('blur', () => el.classList.remove('is-focused'));
  const focus = () => field.focus({preventScroll: true});
  // A click anywhere on the window that selected nothing gives the
  // keyboard to the terminal; one that selected text leaves the
  // selection to copy.
  el.addEventListener('mouseup', (e) => {
    if (current.props?.interactive === true && (e as MouseEvent).button === 0 && !selection()) {
      window.focus?.();
      focus();
    }
  });
  // The menu's Paste needs an editable target under the pointer: the
  // field is put there for the time of the menu.
  el.addEventListener('contextmenu', (e) => {
    if (current.props?.interactive !== true || selection()) return;
    const at = screen.getBoundingClientRect();
    const m = e as MouseEvent;
    field.style.top = `${m.clientY - at.top - 8}px`;
    field.style.left = `${m.clientX - at.left - 8}px`;
    focus();
  });

  // ---- the link the host may open, over the cells it is written on
  const links: HTMLElement[] = [];
  let linkKey = '';
  const drawLinks = (n: TerminalNode) => {
    const cells = n.props?.interactive === true && Array.isArray(n.props.link) ? n.props.link.slice(0, 8) : [];
    const ok = cells.filter((c) => c && [c.row, c.col, c.len].every(Number.isInteger) &&
      c.row >= 0 && c.row < ROWS && c.col >= 0 && c.len >= 1 && c.col + c.len <= COLS);
    const key = JSON.stringify([ok, n.props?.linkLabel]);
    if (key === linkKey) return;
    linkKey = key;
    links.splice(0).forEach((l) => l.remove());
    for (const c of ok) {
      const b = h('button', {type: 'button', class: 'b-terminal-link'});
      setAttr(b, 'aria-label', n.props?.linkLabel);
      setAttr(b, 'title', n.props?.linkLabel);
      setAttr(b, 'style', `top: ${c.row * LINE}em; top: ${c.row}lh; left: ${c.col}ch; width: ${c.len}ch`);
      b.addEventListener('click', () => send({link: true}));
      links.push(b);
      screen.append(b);
    }
  };

  // ---- the grid that fits: told to the host, which tells the program
  const probe = h('span', {class: 'b-terminal-probe', 'aria-hidden': 'true'}, 'MMMMMMMMMM');
  let told = '';
  let timer: ReturnType<typeof setTimeout> | undefined;
  /** The element the step scrolls in: what must not need to scroll. */
  const scroller = (): Element | null => {
    for (let a = el.parentElement; a; a = a.parentElement) {
      const o = typeof getComputedStyle === 'function' ? getComputedStyle(a).overflowY : '';
      if (o === 'auto' || o === 'scroll') return a;
    }
    return document.scrollingElement ?? null;
  };
  /**
   * The height the step could still give the terminal, in pixels:
   * negative, what its scrolling element would have to scroll by; else
   * what that element's own height leaves around its content.
   */
  const spare = (): number => {
    const sc = scroller();
    if (!sc || typeof getComputedStyle !== 'function') return 0;
    if (sc.scrollHeight > sc.clientHeight + 0.5) return sc.clientHeight - sc.scrollHeight;
    const kids = Array.from(sc.children).map((k) => k.getBoundingClientRect()).filter((r) => r.height > 0);
    if (!kids.length) return 0;
    const cs = getComputedStyle(sc);
    const pad = (parseFloat(cs.paddingTop) || 0) + (parseFloat(cs.paddingBottom) || 0);
    const used = Math.max(...kids.map((r) => r.bottom)) - Math.min(...kids.map((r) => r.top));
    return sc.clientHeight - pad - used;
  };
  /** The window's height for `rows` rows: the scrolling area is exactly that. */
  const tallAs = (rows: number) => {
    viewRows = rows;
    setAttr(pre, 'style', `${pre.style.fontSize ? `font-size: ${pre.style.fontSize}; ` : ''}height: calc(${rows * LINE}em + ${PAD_Y}px); height: calc(${rows}lh + ${PAD_Y}px)`);
  };
  /** A terminal of a step: it takes the keyboard, or its program starts. */
  const framed = (n: TerminalNode) => n.props?.interactive === true || (typeof n.props?.busy === 'string' && !!n.props.busy);
  const fit = () => {
    if (!framed(current) || !(pre.clientWidth > 0)) return;
    pre.style.fontSize = '';
    const box = probe.getBoundingClientRect();
    const grid = gridSize(pre.clientWidth - PAD_X, box.width / 10, box.height, window.innerHeight);
    if (!grid) return;
    pre.style.fontSize = grid.scale < 1 ? `${0.9 * grid.scale}em` : '';
    // The window takes the height the step has: the rows counted from the
    // page's height are a first count, corrected by measure with the
    // window that tall (what the step would scroll by is taken off, the
    // room left under it is added), so that the step fills its frame and
    // never scrolls itself.
    tallAs(grid.rows);
    const cell = box.height * grid.scale;
    const room = spare();
    const by = cell > 0 ? (room < 0 ? -Math.ceil(-room / cell) : Math.floor(room / cell)) : 0;
    const rows = Math.max(VIEW_ROWS, Math.min(VIEW_MAX, grid.rows + by));
    if (rows !== grid.rows) tallAs(rows);
    // The program's rows do not follow the window's (change 59): told a
    // short terminal, a program pages its own output, and what it never
    // drew cannot be scrolled to. It gets the block's rows; the window
    // shows those that fit and scrolls to the others.
    gridRows = ROWS;
    const key = `${grid.cols}x${gridRows}`;
    // Told once the terminal takes input: a starting one only takes its
    // size on the page.
    if (key !== told && current.props?.interactive === true) {
      told = key;
      send({size: {cols: grid.cols, rows: gridRows}});
    }
    followed = '';
    update(current);
  };
  const refit = () => {
    clearTimeout(timer);
    timer = setTimeout(fit, 150);
  };
  // The keys of a page whose focus is elsewhere (the scene's scrolling
  // root has it when a step appears, and would scroll on an arrow): while
  // this terminal is shown and the user is not in a field of their own,
  // a key is the terminal's. Capture: before the page acts on it.
  const typingElsewhere = () => {
    const a = document.activeElement as HTMLElement | null;
    return !!a && a !== field && (['INPUT', 'TEXTAREA', 'SELECT'].includes(a.tagName) || a.isContentEditable === true);
  };
  const guard = (e: KeyboardEvent) => {
    if (e.target === field || current.props?.interactive !== true || !el.isConnected || typingElsewhere()) return;
    // The field first: a character typed now is composed there.
    focus();
    const input = keyInput(e, !!selection());
    if (!input) return;
    e.preventDefault();
    e.stopPropagation();
    if (input === 'copy') void navigator.clipboard?.writeText(selection()).catch(() => {});
    else send(input);
  };
  const observer = typeof ResizeObserver === 'function' ? new ResizeObserver(refit) : null;
  let wired = false;
  const wire = () => {
    if (wired) return;
    wired = true;
    el.classList.add('is-step');
    screen.append(field, probe);
    observer?.observe(el);
    // The page's height counts the rows: a taller or shorter page (the
    // frame it is shown in was resized) changes them, not the width.
    window.addEventListener('resize', refit);
    document.addEventListener('keydown', guard, true);
    // Shown: the keyboard goes to the terminal, unless the user is in a
    // field of their own.
    requestAnimationFrame(() => {
      fit();
      if (current.props?.interactive === true && !typingElsewhere()) {
        // Framed in the app's window, the keys reach this document only
        // once the frame itself has the focus.
        window.focus?.();
        focus();
      }
    });
  };

  let interactive = false;
  const update = (n: TerminalNode) => {
    current = n;
    const starting = typeof n.props?.busy === 'string' ? n.props.busy : '';
    setText(busyText, starting);
    busy.hidden = !starting;
    el.classList.toggle('is-busy', !!starting);
    const takes = n.props?.interactive === true && !!ctx;
    el.classList.toggle('is-interactive', takes);
    if (framed(n) && ctx) {
      const first = !wired;
      wire();
      // The program is there: its size is told now, and the keyboard is
      // the terminal's.
      if (takes && !interactive && !first) {
        requestAnimationFrame(() => {
          fit();
          if (!typingElsewhere()) {
            window.focus?.();
            focus();
          }
        });
      }
    }
    interactive = takes;
    drawLinks(n);
    const closeLabel = takes && typeof n.props?.close === 'string' ? n.props.close : '';
    closeBtn.hidden = !closeLabel;
    setAttr(closeBtn, 'aria-label', closeLabel || undefined);
    setAttr(closeBtn, 'title', closeLabel || undefined);
    el.classList.toggle('has-close', !!closeLabel);
    setAttr(el, 'aria-label', n.props?.label);
    setText(title, str(n.props?.label));
    const lines = strs(n.props?.lines).slice(0, ROWS);
    const styles: unknown[] = Array.isArray(n.props?.styles) ? n.props.styles : [];
    while (rows.length > lines.length) {
      rows.pop()?.remove();
      drawn.pop();
    }
    lines.forEach((line, i) => {
      if (!rows[i]) {
        rows[i] = h('span', {class: 'b-terminal-row'});
        screen.insertBefore(rows[i], caret);
      }
      drawn[i] = drawRow(rows[i], line, i < lines.length - 1 ? '\n' : '', styles[i], drawn[i]);
    });
    // The rows that left the top: the newest `HISTORY` of them, each a
    // line of its own when copied.
    const history = strs(n.props?.history).slice(-HISTORY);
    const historyStyles: unknown[] = Array.isArray(n.props?.historyStyles) ? n.props.historyStyles.slice(-HISTORY) : [];
    while (pastRows.length > history.length) {
      pastRows.pop()?.remove();
      pastDrawn.pop();
    }
    history.forEach((line, i) => {
      if (!pastRows[i]) {
        pastRows[i] = h('span', {class: 'b-terminal-row'});
        past.append(pastRows[i]);
      }
      pastDrawn[i] = drawRow(pastRows[i], line, '\n', historyStyles[i], pastDrawn[i]);
    });
    const cursor = n.props?.cursor;
    const visible = !!cursor && Number.isInteger(cursor.row) && Number.isInteger(cursor.col) &&
      cursor.row >= 0 && cursor.row < ROWS && cursor.col >= 0 && cursor.col < COLS;
    caret.hidden = !visible;
    // In rows (`lh`), after the same in `em` for an engine without the unit.
    const tall = (rows: number, prop: string) => `${prop}: ${rows * LINE}em; ${prop}: ${rows}lh`;
    setAttr(caret, 'style', visible ? `${tall(cursor.row, 'top')}; left: ${cursor.col}ch` : null);
    // The composition window of an input method opens at the field.
    if (wired && visible && !selection()) setAttr(field, 'style', `${tall(cursor.row, 'top')}; left: ${cursor.col}ch`);
    // Trimmed blank rows can still contain the cursor. In a step's
    // window the screen is as tall as what the program wrote (the blank
    // rows under it are not scrolled to); elsewhere eight rows at least.
    setAttr(screen, 'style', `${tall(Math.max(wired ? 1 : 8, lines.length, visible ? cursor.row + 1 : 0), 'min-height')}; min-width: ${visible ? cursor.col + 1 : 0}ch`);
    // The view goes to the cursor's row when what the program shows
    // changed; a patch that changes nothing of it leaves the user where
    // they scrolled to.
    const now = `${history.length}\n${visible ? `${cursor.row},${cursor.col}` : ''}\n${lines.join('\n')}`;
    if (now !== followed) {
      followed = now;
      if (viewRows) follow();
    }
  };
  update(node);
  return {
    el,
    update,
    destroy() {
      clearTimeout(timer);
      observer?.disconnect();
      window.removeEventListener('resize', refit);
      document.removeEventListener('keydown', guard, true);
    },
  };
}
