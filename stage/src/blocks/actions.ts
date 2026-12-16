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

/** Choosing and acting: list, choice, button, confirm. */
import {t} from '../i18n';
import {OPEN_ACTION} from '../protocol';
import type {
  ButtonNode,
  ChoiceNode,
  ChoiceGroup,
  ChoiceOption,
  ConfirmNode,
  InputOption,
  ListAction,
  ListItem,
  ListNode,
} from '../protocol';
import {accordion} from './accordion';
import {icon} from './icons';
import {Keyed, PRESS_WAIT_MS, arr, domId, h, oneOf, setAttr, setText, show, str} from './dom';
import type {Block, BlockContext} from './types';

const asIds = (v: unknown): string[] =>
  typeof v === 'string' ? [v] : Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : [];

/** A press is sent once per gesture; a double click does not answer twice. */
function guard(ms = 700) {
  let last = -Infinity;
  return () => {
    const now = performance.now();
    if (now - last < ms) return false;
    last = now;
    return true;
  };
}

// ------------------------------------------------------------ waiting


/**
 * A pressed button shows that the press was taken: greyed out, a spinner,
 * `aria-busy`, until the host's next update of the block, or `PRESS_WAIT_MS`.
 * A step may take seconds (a model list read from a program) and a button
 * that seems dead invites pressing it again.
 */
export function pressWait(btn: HTMLButtonElement): {start(): void; stop(): void} {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const stop = () => {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
    btn.classList.remove('is-waiting');
    btn.removeAttribute('aria-busy');
  };
  return {
    start() {
      stop();
      btn.classList.add('is-waiting');
      btn.setAttribute('aria-busy', 'true');
      timer = setTimeout(stop, PRESS_WAIT_MS);
    },
    stop,
  };
}

// ------------------------------------------------------------ button

export function button(node: ButtonNode, ctx: BlockContext): Block<ButtonNode> {
  const btn = h('button', {type: 'button'});
  const reason = h('span', {class: 'b-reason', id: domId('reason')});
  const el = h('div', {class: 'b-button-wrap'}, btn, reason);
  let current = node;
  const once = guard();
  const wait = pressWait(btn);
  btn.addEventListener('click', () => {
    if (current.props?.disabled || btn.classList.contains('is-waiting') || !once()) return;
    wait.start();
    ctx.emit(current.id, 'press');
  });
  const update = (n: ButtonNode) => {
    current = n;
    wait.stop();
    const p = n.props ?? {label: ''};
    const tone = oneOf(p.tone, ['primary', 'secondary', 'danger'] as const, 'secondary');
    btn.className = `btn tone-${tone}`;
    setText(btn, str(p.label));
    btn.disabled = !!p.disabled;
    const why = p.disabled ? str(p.reason) : '';
    setText(reason, why);
    show(reason, !!why);
    setAttr(btn, 'aria-describedby', why ? reason.id : null);
  };
  update(node);
  return {el, update};
}

// ------------------------------------------------------------ confirm

export function confirm(node: ConfirmNode, ctx: BlockContext): Block<ConfirmNode> {
  const titleId = domId('confirm');
  const bodyId = domId('confirm-body');
  const title = h('h2', {class: 'b-confirm-title', id: titleId});
  const body = h('p', {class: 'b-confirm-body', id: bodyId});
  const box = h('input', {type: 'checkbox', class: 'b-check-input'});
  const boxLabel = h('span', {class: 'b-check-label'});
  const check = h('label', {class: 'b-check'}, box, boxLabel);
  const helper = h('p', {class: 'b-confirm-helper', id: domId('helper')});
  const cancel = h('button', {type: 'button', class: 'btn tone-secondary'});
  const ok = h('button', {type: 'button', class: 'btn tone-primary'});
  const alt = h('button', {type: 'button', class: 'btn tone-secondary'});
  const buttons = h('div', {class: 'b-confirm-buttons'}, cancel, alt, ok);
  const el = h('div', {class: 'b-confirm', role: 'group', 'aria-labelledby': titleId}, title, body, check, helper, buttons);
  let current = node;
  let lastCheckLabel: string | null = null;
  const once = guard();
  const okWait = pressWait(ok);
  const altWait = pressWait(alt);

  const refresh = () => {
    const needs = !!current.props?.check;
    const blocked = needs && !box.checked;
    // Not `disabled`: a disabled button cannot be focused nor tell why.
    setAttr(ok, 'aria-disabled', blocked ? 'true' : null);
    ok.classList.toggle('is-disabled', blocked);
    setText(helper, blocked ? t().consentHelper : '');
    show(helper, blocked);
    setAttr(ok, 'aria-describedby', blocked ? helper.id : null);
    setAttr(alt, 'aria-disabled', blocked ? 'true' : null);
    alt.classList.toggle('is-disabled', blocked);
    setAttr(alt, 'aria-describedby', blocked ? helper.id : null);
  };
  // The host keeps the tick itself: an approval needs this `change true` before the press.
  box.addEventListener('change', (e) => {
    refresh();
    if (e.isTrusted) ctx.emit(current.id, 'change', box.checked);
  });
  // Only a real gesture answers (keyboard activation is one); a script's synthetic click is not.
  ok.addEventListener('click', (e) => {
    if (!e.isTrusted) return;
    if (current.props?.check && !box.checked) {
      box.focus();
      return;
    }
    if (ok.classList.contains('is-waiting') || !once()) return;
    okWait.start();
    ctx.emit(current.id, 'press', 'confirm');
  });
  // The second form of the same act: the same box, the same single answer.
  alt.addEventListener('click', (e) => {
    if (!e.isTrusted) return;
    if (current.props?.check && !box.checked) {
      box.focus();
      return;
    }
    if (alt.classList.contains('is-waiting') || !once()) return;
    altWait.start();
    ctx.emit(current.id, 'press', 'alt');
  });
  cancel.addEventListener('click', (e) => {
    if (e.isTrusted && once()) ctx.emit(current.id, 'press', 'cancel');
  });

  const update = (n: ConfirmNode) => {
    current = n;
    okWait.stop();
    altWait.stop();
    const p = n.props ?? {title: '', confirmLabel: '', cancelLabel: ''};
    el.classList.toggle('is-danger', !!p.danger);
    ok.className = `btn ${p.danger ? 'tone-danger' : 'tone-primary'}`;
    setText(title, str(p.title));
    setText(body, str(p.body));
    show(body, !!p.body);
    setAttr(el, 'aria-describedby', p.body ? bodyId : null);
    setText(ok, str(p.confirmLabel));
    setText(cancel, str(p.cancelLabel));
    setText(alt, str(p.altLabel));
    show(alt, !!p.altLabel);
    const label = p.check ? str(p.check.label) : null;
    // A consent box is unticked for each new question, never carried over.
    if (label !== lastCheckLabel) box.checked = false;
    lastCheckLabel = label;
    setText(boxLabel, label ?? '');
    show(check, label !== null);
    refresh();
  };
  update(node);
  return {
    el,
    update,
    escape() {
      if (once()) ctx.emit(current.id, 'press', 'cancel');
      return true;
    },
  };
}

// ------------------------------------------------------------ list

/** The localised mark of a list item's `current` (none when absent). */
export function currentMark(c: unknown): string {
  if (c === 'assistant') return t().current.assistant;
  if (c === 'default') return t().current.default;
  return c === true ? t().current.inUse : '';
}

export function list(node: ListNode, ctx: BlockContext): Block<ListNode> {
  const ul = h('ul', {class: 'b-list-items'});
  const empty = h('p', {class: 'b-list-empty'});
  const el = h('div', {class: 'b-list'}, ul, empty);
  let current = node;
  let selected = new Set<string>();
  let lastValue: unknown = undefined;

  const mode = () => oneOf(current.props?.select, ['none', 'single', 'multi'] as const, 'none');

  const pick = (id: string) => {
    const m = mode();
    if (m === 'none') return;
    if (m === 'single') selected = new Set([id]);
    else if (selected.has(id)) selected.delete(id);
    else selected.add(id);
    paint();
    ctx.emit(current.id, 'select', m === 'single' ? id : [...selected]);
  };

  type ItemEl = HTMLLIElement & {
    main: HTMLButtonElement | HTMLDivElement;
    titleEl: HTMLElement;
    glyph: HTMLElement;
    iconName: string | undefined;
    selectEl: HTMLSelectElement;
    selectSig: string;
    sub: HTMLElement;
    meta: HTMLElement;
    badge: HTMLElement;
    mark: HTMLElement;
    acts: HTMLElement;
    actions: Keyed<ListAction, HTMLButtonElement>;
    open: HTMLButtonElement;
    itemId: string;
    selectable: boolean;
  };

  const buildMain = (li: ItemEl, selectable: boolean) => {
    const main = selectable ? h('button', {type: 'button', class: 'b-list-main'}) : h('div', {class: 'b-list-main'});
    main.append(li.glyph, h('span', {class: 'b-list-text'}, li.titleEl, li.selectEl, li.sub), h('span', {class: 'b-list-facts'}, li.mark, li.badge, li.meta));
    if (selectable) main.addEventListener('click', () => pick(li.itemId));
    li.main?.remove();
    li.prepend(main);
    li.main = main;
    li.selectable = selectable;
  };

  const items = new Keyed<ListItem, ItemEl>(
    ul,
    (item) => {
      const li = h('li', {class: 'b-list-item'}) as ItemEl;
      li.itemId = item.id;
      li.titleEl = h('span', {class: 'b-list-title'});
      li.glyph = h('span', {class: 'b-list-icon', 'aria-hidden': 'true', hidden: true});
      li.iconName = undefined;
      li.selectEl = h('select', {class: 'b-select b-list-select', hidden: true});
      li.selectSig = '';
      li.selectEl.addEventListener('click', (e) => e.stopPropagation());
      li.selectEl.addEventListener('change', () => {
        ctx.emit(current.id, 'change', {item: li.itemId, value: li.selectEl.value});
      });
      li.sub = h('span', {class: 'b-list-sub'});
      li.meta = h('span', {class: 'b-list-meta'});
      li.badge = h('span', {class: 'b-badge'});
      li.mark = h('span', {class: 'b-list-current'});
      li.acts = h('span', {class: 'b-list-actions'});
      li.append(li.acts);
      const once = guard();
      // A source's page: the host opens it (only a page an answer used).
      li.open = h('button', {type: 'button', class: 'btn small tone-secondary'});
      li.open.addEventListener('click', (e) => {
        if (e.isTrusted && once()) ctx.emit(current.id, 'press', {item: li.itemId, action: OPEN_ACTION});
      });
      li.acts.append(li.open);
      li.actions = new Keyed<ListAction, HTMLButtonElement>(
        li.acts,
        () => {
          const b = h('button', {type: 'button'});
          b.addEventListener('click', () => {
            if (b.disabled) return;
            if (once()) ctx.emit(current.id, 'press', {item: li.itemId, action: b.dataset.action});
          });
          return b;
        },
        (b, a) => {
          b.dataset.action = a.id;
          b.disabled = a.disabled === true;
          const tone = oneOf(a.tone, ['primary', 'secondary', 'danger'] as const, 'secondary');
          const svg = a.icon ? icon(a.icon, 18) : null;
          if (svg) {
            // Icon only: the label is its name and tooltip.
            b.className = `btn small icon-only tone-${tone}`;
            b.replaceChildren(svg);
            // A compact list puts the play/stop button at the line's start.
            b.dataset.lead = a.icon === 'play' || a.icon === 'stop' ? 'true' : '';
            setAttr(b, 'title', str(a.label));
          } else {
            b.className = `btn small tone-${tone}`;
            setAttr(b, 'title', null);
            setText(b, str(a.label));
          }
        },
      );
      return li;
    },
    (li, item) => {
      li.itemId = item.id;
      const selectable = mode() !== 'none';
      if (!li.main || li.selectable !== selectable) buildMain(li, selectable);
      setText(li.titleEl, str(item.title));
      if (item.icon !== li.iconName) {
        li.iconName = item.icon;
        const svg = icon(item.icon, 22);
        li.glyph.replaceChildren(...(svg ? [svg] : []));
        show(li.glyph, !!svg);
      }
      const sel = item.select;
      if (sel && Array.isArray(sel.options) && sel.options.length > 0) {
        const opts = arr<InputOption>(sel.options).filter((o) => typeof o?.id === 'string');
        const sig = JSON.stringify(opts.map((o) => [o.id, str(o.label, o.id), !!o.disabled]));
        if (sig !== li.selectSig) {
          li.selectSig = sig;
          li.selectEl.replaceChildren(...opts.map((o) => h('option', {value: o.id, disabled: !!o.disabled}, str(o.label, o.id))));
        }
        li.selectEl.value = str(sel.value);
        setAttr(li.selectEl, 'aria-label', str(sel.label) || null);
        show(li.selectEl, true);
      } else {
        show(li.selectEl, false);
      }
      setText(li.sub, str(item.subtitle));
      show(li.sub, !!item.subtitle);
      setText(li.meta, str(item.meta));
      setAttr(li.meta, 'title', str(item.meta));
      show(li.meta, !!item.meta);
      setText(li.badge, str(item.badge));
      show(li.badge, !!item.badge);
      // The one in use: a discreet mark, part of the item's accessible name
      // (its text is inside the item's button or row).
      const mark = currentMark(item.current);
      setText(li.mark, mark);
      show(li.mark, !!mark);
      li.classList.toggle('is-current', !!mark);
      li.actions.sync(arr<ListAction>(item.actions), (a) => a.id);
      const url = str(item.url);
      show(li.open, !!url);
      if (url) {
        setText(li.open, t().openPage);
        let site = url;
        try {
          site = new URL(url).hostname.replace(/^www\./, '');
        } catch {
          /* shown as given */
        }
        setAttr(li.open, 'aria-label', t().openPageLabel(site));
        setAttr(li.open, 'title', site);
      }
      show(li.acts, li.actions.size > 0 || !!url);
      // Actions name their item for screen readers ("Delete, Marie"); an
      // icon-only action's label already names it.
      for (const a of arr<ListAction>(item.actions)) {
        const b = li.actions.get(a.id);
        if (b) setAttr(b, 'aria-label', a.icon ? str(a.label) : `${str(a.label)}, ${str(item.title)}`);
      }
      setAttr(li.titleEl, 'title', str(item.title));
    },
  );

  const paint = () => {
    const m = mode();
    for (const item of arr<ListItem>(current.props?.items)) {
      const li = items.get(item.id);
      if (!li) continue;
      const on = selected.has(item.id);
      li.classList.toggle('is-selected', on);
      if (li.main instanceof HTMLButtonElement) setAttr(li.main, 'aria-pressed', m === 'none' ? null : on ? 'true' : 'false');
    }
  };

  const update = (n: ListNode) => {
    current = n;
    const p = n.props ?? {items: []};
    if (p.value !== lastValue) {
      lastValue = p.value;
      selected = new Set(asIds(p.value));
    }
    const list = arr<ListItem>(p.items);
    items.sync(list, (it) => str(it.id));
    const known = new Set(list.map((i) => i.id));
    for (const id of [...selected]) if (!known.has(id)) selected.delete(id);
    setAttr(ul, 'aria-multiselectable', mode() === 'multi' ? 'true' : null);
    el.classList.toggle('is-compact', p.density === 'compact');
    setText(empty, str(p.empty));
    show(empty, list.length === 0 && !!p.empty);
    show(ul, list.length > 0);
    paint();
  };
  update(node);
  return {el, update};
}

// ------------------------------------------------------------ choice

/**
 * A choice: the flat or grouped set of options, or, with `layout:
 * 'accordion'`, cards that fold (`accordion.ts`). One host element, so
 * that a node whose layout changes between two scenes is drawn anew; its
 * slot takes the children an accordion shows in its open card.
 */
export function choice(node: ChoiceNode, ctx: BlockContext): Block<ChoiceNode> {
  const el = h('div', {class: 'b-choice-host'});
  const slot = h('div', {class: 'b-acc-slot'});
  let folds: boolean | undefined;
  let inner: Block<ChoiceNode> | undefined;
  const update = (n: ChoiceNode) => {
    const now = n.props?.layout === 'accordion';
    if (inner && now === folds) return inner.update(n);
    folds = now;
    inner = now ? accordion(n, ctx, slot, currentMark) : options(n, ctx);
    el.replaceChildren(inner.el);
  };
  update(node);
  return {el, slot, update};
}

function options(node: ChoiceNode, ctx: BlockContext): Block<ChoiceNode> {
  const qId = domId('q');
  const question = h('p', {class: 'b-choice-question', id: qId});
  const opts = h('div', {class: 'b-choice-options'});
  const el = h('div', {class: 'b-choice', role: 'group'}, question, opts);
  let current = node;
  let selected = new Set<string>();
  let lastValue: unknown = undefined;
  const once = guard(350);

  type OptEl = HTMLButtonElement & {
    icon: HTMLElement;
    label: HTMLElement;
    badge: HTMLElement;
    mark: HTMLElement;
    desc: HTMLElement;
    reason: HTMLElement;
    optId: string;
    off: boolean;
    iconName: string | undefined;
  };
  type HeadEl = HTMLElement & {icon: HTMLElement; heading: HTMLElement; meta: HTMLElement; mark: HTMLElement; iconName: string | undefined};
  /** A row of the options' grid: an option, or the heading of a group. */
  type Row = ChoiceOption | {head: ChoiceGroup};
  const isHead = (r: Row): r is {head: ChoiceGroup} => 'head' in r;
  /** A heading's key: no option id holds a `#`. */
  const headKey = (id: string) => `#${id}`;

  const head = (): HeadEl => {
    const el = h('div', {class: 'b-choice-group', role: 'heading', 'aria-level': '3'}) as HTMLElement as HeadEl;
    el.iconName = '\u0000';
    el.icon = h('span', {class: 'b-choice-group-icon', 'aria-hidden': 'true'});
    el.heading = h('span', {class: 'b-choice-group-title'});
    el.mark = h('span', {class: 'b-list-current'});
    el.meta = h('span', {class: 'b-choice-group-meta'});
    el.append(el.icon, el.heading, el.mark, el.meta);
    return el;
  };
  const paintHead = (el: HeadEl, g: ChoiceGroup) => {
    if (g.icon !== el.iconName) {
      el.iconName = g.icon;
      setAttr(el.icon, 'data-icon', g.icon ?? null);
      const svg = icon(g.icon);
      el.icon.replaceChildren(...(svg ? [svg] : []));
      show(el.icon, !!svg);
    }
    setText(el.heading, str(g.title));
    const mark = currentMark(g.current === true ? true : undefined);
    setText(el.mark, mark);
    show(el.mark, !!mark);
    setText(el.meta, str(g.meta));
    show(el.meta, !!g.meta);
  };

  const options = new Keyed<Row, OptEl | HeadEl>(
    opts,
    (o) => {
      if (isHead(o)) return head();
      const b = h('button', {type: 'button', class: 'b-option'}) as OptEl;
      b.optId = o.id;
      b.iconName = '\u0000';
      b.icon = h('span', {class: 'b-option-icon', 'aria-hidden': 'true'});
      b.label = h('span', {class: 'b-option-label'});
      b.badge = h('span', {class: 'b-badge'});
      b.mark = h('span', {class: 'b-list-current'});
      b.desc = h('span', {class: 'b-option-desc'});
      b.reason = h('span', {class: 'b-option-reason'});
      b.append(b.icon, h('span', {class: 'b-option-text'}, h('span', {class: 'b-option-head'}, b.label, b.mark, b.badge), b.desc, b.reason));
      b.addEventListener('click', () => {
        if (b.off) return;
        const multi = !!current.props?.multi;
        if (!multi && !once()) return;
        if (multi) {
          if (selected.has(b.optId)) selected.delete(b.optId);
          else selected.add(b.optId);
        } else selected = new Set([b.optId]);
        paint();
        ctx.emit(current.id, 'select', multi ? [...selected] : b.optId);
      });
      return b;
    },
    (el, row) => {
      if (isHead(row)) return paintHead(el as HeadEl, row.head);
      const [b, o] = [el as OptEl, row];
      b.optId = o.id;
      b.off = !!o.disabled;
      const mark = currentMark(o.current);
      setText(b.mark, mark);
      show(b.mark, !!mark);
      setText(b.badge, str(o.badge));
      show(b.badge, !!o.badge);
      if (o.icon !== b.iconName) {
        b.iconName = o.icon;
        setAttr(b.icon, 'data-icon', o.icon ?? null);
        const svg = icon(o.icon);
        b.icon.replaceChildren(...(svg ? [svg] : []));
        show(b.icon, !!svg);
      }
      setText(b.label, str(o.label));
      setText(b.desc, str(o.description));
      show(b.desc, !!o.description);
      const why = o.disabled ? str(o.reason) : '';
      setText(b.reason, why);
      show(b.reason, !!why);
      // aria-disabled keeps it focusable, so its reason can be read.
      setAttr(b, 'aria-disabled', o.disabled ? 'true' : null);
      b.classList.toggle('is-disabled', !!o.disabled);
    },
  );

  const paint = () => {
    for (const o of arr<ChoiceOption>(current.props?.options)) {
      const b = options.get(o.id) as OptEl | undefined;
      if (!b) continue;
      const on = selected.has(o.id);
      b.classList.toggle('is-selected', on);
      setAttr(b, 'aria-pressed', on ? 'true' : 'false');
    }
  };

  const update = (n: ChoiceNode) => {
    current = n;
    const p = n.props ?? {options: []};
    const layout = oneOf(p.layout, ['cards', 'chips', 'list'] as const, 'cards');
    el.className = `b-choice layout-${layout}`;
    setText(question, str(p.question));
    show(question, !!p.question);
    setAttr(el, 'aria-labelledby', p.question ? qId : null);
    if (p.value !== lastValue) {
      lastValue = p.value;
      selected = new Set(asIds(p.value));
    }
    const list = arr<ChoiceOption>(p.options);
    // By group, in the groups' order (the host's: the group of the one
    // in use first); an option naming no known group comes after them.
    const groups = arr<ChoiceGroup>(p.groups);
    const known = new Set(groups.map((g) => g.id));
    const rows: Row[] = groups.length
      ? [
          ...groups.flatMap((g): Row[] => [{head: g}, ...list.filter((o) => o.group === g.id)]),
          ...list.filter((o) => !o.group || !known.has(o.group)),
        ]
      : list;
    el.classList.toggle('is-grouped', groups.length > 0);
    options.sync(rows, (r) => (isHead(r) ? headKey(str(r.head.id)) : str(r.id)));
    // Balanced rows: 4 as 2×2 (4 across when wide), 5 and 6 as 3+2 / 3+3.
    const count = list.length;
    opts.dataset.count = String(count);
    opts.dataset.cols = String(count <= 3 ? Math.max(1, count) : count === 4 ? 2 : 3);
    paint();
  };
  update(node);
  return {el, update};
}
