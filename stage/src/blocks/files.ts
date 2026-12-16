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
 * The file browser and picker (a host node of a workflow step). The host
 * lists the folders; this block only shows the listing and sends back the
 * opaque ids it was given (an entry, a crumb, a place, a selected item),
 * never a path.
 *
 * Toolbar: back, forward and up as icon buttons (the host keeps the
 * history), the current folder as a path of crumbs, the sort, and "open
 * in the file manager" when the host offers it.
 *
 * One item (`multiple` false): a click opens a folder or picks a file.
 * Several: a click selects one row, Cmd/Ctrl-click toggles it, Shift-click
 * adds a range, the checkbox toggles; a double-click (or Enter) opens a
 * folder or confirms a file alone; the tray under the list shows the
 * selection (across folders) and confirms it.
 *
 * Keyboard: the list is one tab stop. Up/Down (and Home/End) move the
 * active row, Enter opens it, Space selects it (several) or opens it,
 * Backspace or Alt/Cmd+Up goes to the parent folder, Alt/Cmd+Left and
 * Alt/Cmd+Right go back and forward. Each folder keeps its scroll while
 * the block lives.
 */
import {intlLocale, locale, t} from '../i18n';
import type {FileEntry, FilePlace, FileSelected, FilesNode} from '../protocol';
import {Keyed, arr, h, num, setAttr, setText, show, str} from './dom';
import {icon} from './icons';
import type {Block, BlockContext} from './types';

/** "1,2 Mo", "340 ko", "1.2 MB": the size in the page's locale (powers of 1000, as the Finder). */
export function fileSize(bytes: number): string {
  const units = ['byte', 'kilobyte', 'megabyte', 'gigabyte', 'terabyte'];
  let v = bytes;
  let i = 0;
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000;
    i++;
  }
  const digits = i === 0 || v >= 100 ? 0 : 1;
  return new Intl.NumberFormat(intlLocale(), {
    style: 'unit',
    unit: units[i],
    // Arabic's short kilobyte is a whole word, too wide for the column.
    unitDisplay: locale() === 'ar' ? 'narrow' : 'short',
    maximumFractionDigits: digits,
  }).format(v);
}

/** m:ss, or h:mm:ss. */
export function fileLength(secs: number): string {
  const s = Math.max(0, Math.round(secs));
  const hh = Math.floor(s / 3600);
  const mm = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, '0');
  return hh > 0 ? `${hh}:${String(mm).padStart(2, '0')}:${ss}` : `${mm}:${ss}`;
}

/** Today: the time; this year: day and month; else the date with the year. */
export function fileDate(unix: number, now = Date.now()): string {
  const d = new Date(unix * 1000);
  const n = new Date(now);
  const sameDay = d.toDateString() === n.toDateString();
  if (sameDay) return d.toLocaleTimeString(intlLocale(), {hour: '2-digit', minute: '2-digit'});
  if (d.getFullYear() === n.getFullYear()) return d.toLocaleDateString(intlLocale(), {day: 'numeric', month: 'short'});
  return d.toLocaleDateString(intlLocale(), {day: 'numeric', month: 'short', year: 'numeric'});
}

const PLACE_ICONS: Record<string, string> = {
  home: 'home',
  desktop: 'desktop',
  documents: 'documents',
  downloads: 'download',
  music: 'music',
  movies: 'video',
  volume: 'volume',
};

/** A file's icon by its extension (the host's kinds, drawn the same way). */
const AUDIO = /\.(mp3|m4a|m4b|aac|flac|ogg|oga|opus|wav|wave|aif|aiff|aifc|caf|mka)$/i;
const VIDEO = /\.(mp4|m4v|mov|3gp|3g2|mkv|webm)$/i;
const IMAGE = /\.(png|jpe?g|gif|webp|heic|heif|bmp|tiff?)$/i;
export function entryIcon(e: Pick<FileEntry, 'kind' | 'name'>): string {
  if (e.kind === 'dir') return 'folder';
  const n = str(e.name);
  if (AUDIO.test(n)) return 'audio';
  if (VIDEO.test(n)) return 'video';
  if (IMAGE.test(n)) return 'image';
  return 'file';
}

/** The platform's modifier for history and up (Cmd on Apple, Alt elsewhere). */
const apple = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent || '');

type Row = HTMLDivElement & {
  entryId: string;
  checkEl: HTMLInputElement;
  nameEl: HTMLElement;
  metaEls: HTMLElement[];
  iconEl: HTMLElement;
  sig: string;
};

function iconButton(name: string, label: string, hint: string): HTMLButtonElement {
  const b = h('button', {type: 'button', class: 'b-files-nav', 'aria-label': label, title: hint});
  b.append(icon(name, 18) ?? '');
  return b;
}

export function files(node: FilesNode, ctx: BlockContext): Block<FilesNode> {
  let current = node;
  const press = (value: Record<string, unknown>) => ctx.emit(current.id, 'press', value);
  const multiple = () => current.props?.multiple === true;

  // Places: a list, or a menu on a narrow stage.
  const placesList = h('ul', {class: 'b-files-places-list'});
  const placesTitle = h('h3', {class: 'b-files-places-title'}, t().files.places);
  const places = h('nav', {class: 'b-files-places', 'aria-label': t().files.places}, placesTitle, placesList);
  const placeItems = new Keyed<FilePlace, HTMLLIElement>(
    placesList,
    () => {
      const b = h('button', {type: 'button', class: 'b-files-place'});
      b.addEventListener('click', () => press({action: 'place', place: b.dataset.place}));
      return h('li', {}, b) as HTMLLIElement;
    },
    (li, p) => {
      const b = li.firstElementChild as HTMLButtonElement;
      b.dataset.place = p.id;
      b.replaceChildren(icon(PLACE_ICONS[p.kind] ?? 'folder', 18) ?? '', h('span', {}, str(p.label)));
    },
  );
  const placeMenu = h('select', {class: 'b-files-place-menu', 'aria-label': t().files.places}) as HTMLSelectElement;
  placeMenu.addEventListener('change', () => {
    if (placeMenu.value) press({action: 'place', place: placeMenu.value});
    placeMenu.value = '';
  });

  // Toolbar: back, forward, up, the path, sort, filter, the file manager.
  const back = iconButton('back', t().files.back, t().files.backHint(apple));
  const forward = iconButton('forward', t().files.forward, t().files.forwardHint(apple));
  const up = iconButton('up', t().files.up, t().files.upHint);
  back.classList.add('b-files-back');
  forward.classList.add('b-files-forward');
  up.classList.add('b-files-up');
  back.addEventListener('click', () => press({action: 'back'}));
  forward.addEventListener('click', () => press({action: 'forward'}));
  up.addEventListener('click', () => press({action: 'up'}));
  const nav = h('div', {class: 'b-files-navs', role: 'group', 'aria-label': t().files.navigation}, back, forward, up);
  const crumbs = h('ol', {class: 'b-files-crumbs', 'aria-label': t().files.folder});
  const crumbItems = new Keyed<{id: string; label: string}, HTMLLIElement>(
    crumbs,
    () => {
      const b = h('button', {type: 'button', class: 'b-files-crumb'});
      b.addEventListener('click', () => press({action: 'crumb', crumb: b.dataset.crumb}));
      return h('li', {}, b) as HTMLLIElement;
    },
    (li, c) => {
      const b = li.firstElementChild as HTMLButtonElement;
      b.dataset.crumb = c.id;
      setText(b, str(c.label));
    },
  );
  const sortName = h('button', {type: 'button', class: 'b-seg'}, t().files.name);
  const sortDate = h('button', {type: 'button', class: 'b-seg'}, t().files.date);
  sortName.addEventListener('click', () => press({action: 'sort', by: 'name'}));
  sortDate.addEventListener('click', () => press({action: 'sort', by: 'date'}));
  const sort = h('div', {class: 'b-segmented b-files-sort', role: 'group', 'aria-label': t().files.sortBy}, sortName, sortDate);
  const allBox = h('input', {type: 'checkbox', class: 'b-files-all-box'});
  allBox.addEventListener('change', () => press({action: 'filter', all: allBox.checked}));
  const all = h('label', {class: 'b-files-all'}, allBox, h('span', {}, t().files.showAll));
  const native = iconButton('folder', '', '');
  native.classList.add('b-files-native');
  native.addEventListener('click', () => press({action: 'native'}));
  const toolbar = h('div', {class: 'b-files-toolbar'}, nav, crumbs, h('span', {class: 'b-files-spacer'}), placeMenu, sort, all, native);

  // The list.
  const headCheck = h('span', {class: 'b-files-check'});
  const head = h(
    'div',
    {class: 'b-files-row b-files-head', 'aria-hidden': 'true'},
    headCheck,
    h('span', {class: 'b-files-icon'}),
    h('span', {class: 'b-files-name'}, t().files.name),
    h('span', {class: 'b-files-len'}, t().files.length),
    h('span', {class: 'b-files-size'}, t().files.size),
    h('span', {class: 'b-files-date'}, t().files.date),
  );
  // The list takes the step's focus before any field below it.
  const rows = h('div', {class: 'b-files-rows', role: 'listbox', tabindex: 0, 'aria-label': t().files.list, 'data-autofocus': true});
  const error = h('p', {class: 'b-files-error', role: 'status'});
  const empty = h('p', {class: 'b-files-empty'}, t().files.empty);
  const hiddenNote = h('span', {class: 'b-files-hidden'});
  const prev = h('button', {type: 'button', class: 'btn small tone-secondary'}, t().files.prev);
  const next = h('button', {type: 'button', class: 'btn small tone-secondary'}, t().files.next);
  const pageLabel = h('span', {class: 'b-files-pagelabel'});
  const pager = h('span', {class: 'b-files-pager'}, prev, pageLabel, next);
  prev.addEventListener('click', () => press({action: 'page', page: num(current.props?.page) - 1}));
  next.addEventListener('click', () => press({action: 'page', page: num(current.props?.page) + 1}));
  const foot = h('div', {class: 'b-files-foot'}, hiddenNote, pager);
  const table = h('div', {class: 'b-files-table'}, head, rows, error, empty);

  // The tray (several): the selection, the truth across folders.
  const trayCount = h('span', {class: 'b-files-tray-count', role: 'status'});
  const chips = h('ul', {class: 'b-files-chips', 'aria-label': t().files.selection});
  const chipItems = new Keyed<FileSelected, HTMLLIElement>(
    chips,
    () => {
      const li = h('li', {class: 'b-files-chip'}) as HTMLLIElement;
      const x = h('button', {type: 'button', class: 'b-files-chip-x'});
      x.append(icon('close', 14) ?? '');
      x.addEventListener('click', () => press({action: 'unselect', item: li.dataset.item}));
      li.append(h('span', {class: 'b-files-chip-icon'}), h('span', {class: 'b-files-chip-name'}), x);
      return li;
    },
    (li, s) => {
      li.dataset.item = s.id;
      (li.children[0] as HTMLElement).replaceChildren(icon(entryIcon(s), 14) ?? '');
      setText(li.children[1], str(s.name));
      setAttr(li.children[2], 'aria-label', t().files.remove(str(s.name)));
      setAttr(li.children[2], 'title', t().files.remove(str(s.name)));
    },
  );
  const clear = h('button', {type: 'button', class: 'btn small tone-secondary'}, t().files.clear);
  clear.addEventListener('click', () => press({action: 'clear'}));
  const confirm = h('button', {type: 'button', class: 'btn tone-primary b-files-confirm'});
  confirm.addEventListener('click', () => press({action: 'confirm'}));
  const tray = h(
    'div',
    {class: 'b-files-tray'},
    h('div', {class: 'b-files-tray-head'}, trayCount, h('span', {class: 'b-files-spacer'}), clear, confirm),
    chips,
  );

  const main = h('div', {class: 'b-files-main'}, toolbar, table, foot, tray);
  const el = h('section', {class: 'b-files'}, places, main);

  let entries: FileEntry[] = [];
  let active = 0;
  let listingKey = '';
  let folder = '';
  const scrolls = new Map<string, number>();
  rows.addEventListener('scroll', () => {
    if (folder) scrolls.set(folder, rows.scrollTop);
  });

  const open = (e: FileEntry | undefined) => {
    if (!e || e.disabled) return;
    press({action: 'open', entry: e.id});
  };
  const select = (e: FileEntry | undefined, how: 'one' | 'toggle' | 'range') => {
    if (!e || e.disabled) return;
    if (e.kind === 'dir' && current.props?.pick !== 'any' && current.props?.pick !== 'folders') return;
    press({action: 'select', entry: e.id, how});
  };
  const selectable = (e: FileEntry) =>
    !e.disabled && (e.kind === 'file' || current.props?.pick === 'any' || current.props?.pick === 'folders');

  const items = new Keyed<FileEntry, Row>(
    rows,
    () => {
      const r = h('div', {class: 'b-files-row', role: 'option'}) as Row;
      r.checkEl = h('input', {type: 'checkbox', class: 'b-files-box', tabindex: -1}) as HTMLInputElement;
      r.iconEl = h('span', {class: 'b-files-icon'});
      r.nameEl = h('span', {class: 'b-files-name'});
      r.metaEls = [h('span', {class: 'b-files-len'}), h('span', {class: 'b-files-size'}), h('span', {class: 'b-files-date'})];
      r.append(h('span', {class: 'b-files-check'}, r.checkEl), r.iconEl, r.nameEl, ...r.metaEls);
      r.sig = '';
      r.checkEl.addEventListener('click', (ev) => {
        ev.stopPropagation();
        ev.preventDefault();
        select(
          entries.find((x) => x.id === r.entryId),
          'toggle',
        );
      });
      r.addEventListener('click', (ev: MouseEvent) => {
        const i = entries.findIndex((x) => x.id === r.entryId);
        active = Math.max(0, i);
        paintActive();
        const e = entries[i];
        if (!multiple()) return open(e);
        if (!e) return;
        // A folder that cannot be chosen opens on a single click.
        if (!selectable(e)) return e.kind === 'dir' ? open(e) : undefined;
        select(e, ev.shiftKey ? 'range' : ev.metaKey || ev.ctrlKey ? 'toggle' : 'one');
      });
      r.addEventListener('dblclick', () => {
        if (!multiple()) return;
        open(entries.find((x) => x.id === r.entryId));
      });
      return r;
    },
    (r, e) => {
      r.entryId = e.id;
      const sig = JSON.stringify(e) + String(multiple());
      if (sig === r.sig) return;
      r.sig = sig;
      const dir = e.kind === 'dir';
      r.iconEl.replaceChildren(icon(e.disabled && !dir ? 'file' : entryIcon(e), 18) ?? '');
      const name = h('span', {class: 'b-files-label'}, str(e.name));
      r.nameEl.replaceChildren(name);
      if (e.link) {
        const l = h('span', {class: 'b-files-linkmark', title: t().files.link});
        l.append(icon('link', 14) ?? '');
        r.nameEl.append(l);
      }
      setText(r.metaEls[0], typeof e.duration === 'number' ? fileLength(e.duration) : '');
      setText(r.metaEls[1], !dir && typeof e.size === 'number' ? fileSize(e.size) : '');
      setText(r.metaEls[2], typeof e.modified === 'number' ? fileDate(e.modified) : '');
      r.checkEl.checked = !!e.selected;
      r.checkEl.disabled = !selectable(e);
      r.checkEl.hidden = !selectable(e);
      setAttr(r.checkEl, 'aria-label', t().files.selectRow(str(e.name)));
      r.classList.toggle('is-dir', dir);
      r.classList.toggle('is-disabled', !!e.disabled);
      r.classList.toggle('is-highlight', !!e.highlight);
      r.classList.toggle('is-selected', !!e.selected);
      setAttr(r, 'aria-disabled', e.disabled ? 'true' : null);
      setAttr(r, 'title', e.disabled ? t().files.cannotRead : null);
    },
  );

  const paintActive = () => {
    entries.forEach((e, i) => {
      const r = items.get(e.id);
      if (!r) return;
      const on = i === active;
      r.classList.toggle('is-active', on);
      setAttr(r, 'aria-selected', multiple() ? (e.selected ? 'true' : 'false') : on ? 'true' : 'false');
      r.id = on ? `${current.id}-active` : '';
    });
    setAttr(rows, 'aria-activedescendant', entries.length ? `${current.id}-active` : null);
    setAttr(rows, 'aria-multiselectable', multiple() ? 'true' : null);
    const r = entries[active] && items.get(entries[active].id);
    if (r && document.activeElement === rows) r.scrollIntoView?.({block: 'nearest'});
  };

  rows.addEventListener('keydown', (ev: KeyboardEvent) => {
    const n = entries.length;
    const p = current.props;
    const mod = apple ? ev.metaKey : ev.altKey;
    const move = (to: number) => {
      ev.preventDefault();
      active = Math.max(0, Math.min(n - 1, to));
      paintActive();
    };
    if ((mod || ev.altKey) && ev.key === 'ArrowLeft') {
      ev.preventDefault();
      if (p?.canBack) press({action: 'back'});
      return;
    }
    if ((mod || ev.altKey) && ev.key === 'ArrowRight') {
      ev.preventDefault();
      if (p?.canForward) press({action: 'forward'});
      return;
    }
    if ((ev.key === 'Backspace' || (ev.key === 'ArrowUp' && (mod || ev.altKey))) && p?.canUp) {
      ev.preventDefault();
      press({action: 'up'});
      return;
    }
    if (ev.key === 'ArrowDown') return move(active + 1);
    if (ev.key === 'ArrowUp') return move(active - 1);
    if (ev.key === 'Home') return move(0);
    if (ev.key === 'End') return move(n - 1);
    if (ev.key === 'PageDown') return move(active + 10);
    if (ev.key === 'PageUp') return move(active - 10);
    if (ev.key === ' ' && multiple()) {
      ev.preventDefault();
      const e = entries[active];
      if (e && selectable(e)) select(e, 'toggle');
      return;
    }
    if (ev.key === 'Enter' || ev.key === ' ') {
      ev.preventDefault();
      return open(entries[active]);
    }
  });

  const update = (n: FilesNode) => {
    current = n;
    const p = n.props ?? {crumbs: [], entries: []};
    const ps = arr<FilePlace>(p.places);
    placeItems.sync(ps, (x) => str(x.id));
    show(places, ps.length > 0);
    placeMenu.replaceChildren(
      h('option', {value: ''}, t().files.places),
      ...ps.map((x) => h('option', {value: str(x.id)}, str(x.label))),
    );
    show(placeMenu, ps.length > 0);
    const cs = arr<{id: string; label: string}>(p.crumbs);
    crumbItems.sync(cs, (c, i) => `${i}:${str(c.label)}`);
    const last = crumbs.lastElementChild?.firstElementChild;
    crumbs.querySelectorAll('[aria-current]').forEach((x) => x.removeAttribute('aria-current'));
    if (last) last.setAttribute('aria-current', 'location');
    up.disabled = !p.canUp;
    back.disabled = !p.canBack;
    forward.disabled = !p.canForward;
    const byDate = p.sort === 'date';
    sortName.classList.toggle('is-on', !byDate);
    sortDate.classList.toggle('is-on', byDate);
    setAttr(sortName, 'aria-pressed', byDate ? 'false' : 'true');
    setAttr(sortDate, 'aria-pressed', byDate ? 'true' : 'false');
    allBox.checked = !!p.showAll;
    // The filter only means something for audio: elsewhere every file shows.
    show(all, !p.pick || p.pick === 'audio');
    const nativeLabel = str(p.nativeLabel);
    show(native, !!nativeLabel);
    setAttr(native, 'aria-label', nativeLabel || null);
    setAttr(native, 'title', nativeLabel || null);
    table.classList.toggle('is-multi', multiple());

    const before = entries[active]?.id;
    entries = arr<FileEntry>(p.entries).filter((e) => typeof e.id === 'string');
    items.sync(entries, (e) => e.id);
    // A new listing (new ids) starts at the row the host names (the folder
    // this one was left by), else the top; the same one keeps its row.
    const key = `${str(p.folder)}|${cs.map((c) => c.label).join('/')}|${num(p.page)}|${p.sort}|${p.showAll}`;
    const kept = entries.findIndex((e) => e.id === before);
    const lit = entries.findIndex((e) => e.highlight);
    const focused = entries.findIndex((e) => e.id === p.focus);
    const fresh = key !== listingKey;
    active = !fresh && kept >= 0 ? kept : lit >= 0 ? lit : focused >= 0 ? focused : 0;
    listingKey = key;
    paintActive();
    const f = str(p.folder) || cs.map((c) => c.label).join('/');
    if (f !== folder) {
      folder = f;
      rows.scrollTop = scrolls.get(f) ?? 0;
      const r = entries[active] && items.get(entries[active].id);
      if (!scrolls.has(f) && r) r.scrollIntoView?.({block: 'nearest'});
    }

    setText(error, str(p.error));
    show(error, !!p.error);
    show(empty, !p.error && entries.length === 0);
    const hidden = num(p.hidden);
    setText(hiddenNote, hidden > 0 && !p.showAll ? t().files.hidden(hidden) : '');
    const pages = Math.max(1, num(p.pages, 1));
    const page = num(p.page);
    show(pager, pages > 1);
    setText(pageLabel, t().files.page(page + 1, pages));
    prev.disabled = page <= 0;
    next.disabled = page >= pages - 1;

    const sel = arr<FileSelected>(p.selection).filter((s) => typeof s.id === 'string');
    show(tray, multiple());
    chipItems.sync(sel, (s) => s.id);
    setText(trayCount, sel.length ? t().files.selected(sel.length) : t().files.noneSelected);
    show(clear, sel.length > 0);
    setText(confirm, sel.length ? t().files.openCount(sel.length) : t().files.open);
    confirm.disabled = sel.length === 0;
  };
  update(node);
  return {el, update};
}
