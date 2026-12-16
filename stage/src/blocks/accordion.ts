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
 * A `choice` drawn as cards that fold (`layout: 'accordion'`, change 64):
 * one card per group, its header a button that unfolds it and folds the
 * other, the open card showing its options (one to choose, or its actions)
 * and the block's children (the controls of what is chosen) under them.
 *
 * The page folds and unfolds at once and tells the host (`press`), which
 * answers with the scene in the same state; the host's `open` wins
 * whenever it changes. The cards are drawn again on every update (they are
 * few), so the focus is put back by key and the children's slot is moved,
 * never rebuilt.
 */
import type {ChoiceGroup, ChoiceNode, ChoiceOption} from '../protocol';
import {PRESS_WAIT_MS, arr, domId, h, setAttr, str} from './dom';
import {icon} from './icons';
import type {Block, BlockContext} from './types';

/** The unfold animation's length; the same as `.b-acc-body.is-opening` in styles.css. */
const OPENING_MS = 180;

const SVG = 'http://www.w3.org/2000/svg';
function chevron(): Element {
  const svg = document.createElementNS(SVG, 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('class', 'b-acc-chevron');
  svg.setAttribute('aria-hidden', 'true');
  const path = document.createElementNS(SVG, 'path');
  path.setAttribute('d', 'm6 9 6 6 6-6');
  svg.append(path);
  return svg;
}

export function accordion(
  node: ChoiceNode,
  ctx: BlockContext,
  slot: HTMLElement,
  currentMark: (c: unknown) => string,
): Block<ChoiceNode> {
  const el = h('div', {class: 'b-choice layout-accordion'});
  const uid = domId('acc');
  let current = node;
  /** The card unfolded, as the page has it. */
  let open: string | null = null;
  /** The host's last word about it: the page's own state holds until it changes. */
  let hostOpen: string | null | undefined;
  /** The groups whose `extra` options were asked for. */
  const revealed = new Set<string>();
  let openedAt = -Infinity;
  /** A card the user unfolded before the host sent its rows: they take the keyboard when they come. */
  let awaited: string | null = null;
  /**
   * A row chosen and not yet confirmed: choosing acts at once (a switch of
   * what is in use, which may take seconds), so the card shows the row
   * waiting and takes no other choice until the host's value follows, or
   * changes otherwise, or `PRESS_WAIT_MS` pass.
   */
  let pending: {id: string; from: unknown} | null = null;
  let pendingTimer: ReturnType<typeof setTimeout> | undefined;
  const settle = () => {
    if (pendingTimer !== undefined) clearTimeout(pendingTimer);
    pendingTimer = undefined;
    pending = null;
    slot.inert = false;
  };

  const groupsOf = () => arr<ChoiceGroup>(current.props?.groups);
  const optionsOf = (g: string) => arr<ChoiceOption>(current.props?.options).filter((o) => o.group === g);

  const focusKey = (key: string) => {
    for (const b of el.querySelectorAll('[data-key]')) {
      if (b.getAttribute('data-key') === key) return (b as HTMLElement).focus();
    }
  };

  const toggle = (id: string) => {
    open = open === id ? null : id;
    if (open) openedAt = performance.now();
    draw();
    ctx.emit(current.id, 'press', {group: id, open: open === id});
    // An unfolded card hands the keyboard to what is chosen in it, else to
    // its first row; a folded one keeps it on its header.
    awaited = open;
    if (!focusRow()) focusKey(`#${id}`);
  };

  /** The keyboard to the row chosen in the open card, else to its first row. */
  const focusRow = (): boolean => {
    const rows = open ? [...el.querySelectorAll('.b-acc-row')] : [];
    const row = rows.find((r) => r.getAttribute('aria-checked') === 'true') ?? rows[0];
    if (!row) return false;
    awaited = null;
    (row as HTMLElement).focus();
    return true;
  };

  /** Up and Down between the headers; a header is a button, so Enter and Space press it. */
  const headerKeys = (e: KeyboardEvent) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp' && e.key !== 'Home' && e.key !== 'End') return;
    const heads = [...el.querySelectorAll('.b-acc-head')] as HTMLElement[];
    const at = heads.indexOf(e.currentTarget as HTMLElement);
    const to = e.key === 'Home' ? 0 : e.key === 'End' ? heads.length - 1 : at + (e.key === 'ArrowDown' ? 1 : -1);
    if (heads[to]) {
      e.preventDefault();
      heads[to].focus();
    }
  };

  /**
   * The arrows move among a card's rows without choosing: a choice acts
   * at once (it switches what is in use), so only Enter, Space or a click
   * makes it. One tab stop for the set, on the row chosen.
   */
  const rowKeys = (e: KeyboardEvent) => {
    const next = e.key === 'ArrowDown' || e.key === 'ArrowRight';
    if (!next && e.key !== 'ArrowUp' && e.key !== 'ArrowLeft') return;
    const row = e.currentTarget as HTMLElement;
    const rows = [...(row.parentElement?.querySelectorAll('.b-acc-row') ?? [])] as HTMLElement[];
    const to = rows[(rows.indexOf(row) + (next ? 1 : rows.length - 1)) % rows.length];
    if (to) {
      e.preventDefault();
      to.focus();
    }
  };

  const row = (o: ChoiceOption, actions: boolean, tabStop: boolean): HTMLElement => {
    const chosen = !actions && current.props?.value === o.id;
    const b = h('button', {type: 'button', class: `b-acc-row${chosen ? ' is-on' : ''}${actions ? ' is-action' : ''}`, 'data-key': o.id});
    if (!actions) {
      setAttr(b, 'role', 'radio');
      setAttr(b, 'aria-checked', chosen ? 'true' : 'false');
      setAttr(b, 'tabindex', tabStop ? '0' : '-1');
      b.append(h('span', {class: 'b-acc-radio', 'aria-hidden': 'true'}));
    } else if (o.icon) {
      const mark = h('span', {class: 'b-choice-group-icon', 'aria-hidden': 'true', 'data-icon': o.icon});
      const svg = icon(o.icon);
      if (svg) mark.append(svg);
      b.append(mark);
    }
    const text = h('span', {class: 'b-acc-row-text'}, h('span', {class: 'b-acc-row-label'}, str(o.label)));
    if (o.description) text.append(h('span', {class: 'b-acc-row-desc'}, str(o.description)));
    if (o.disabled && o.reason) text.append(h('span', {class: 'b-acc-row-desc'}, str(o.reason)));
    b.append(text);
    const mark = currentMark(o.current);
    if (mark) b.append(h('span', {class: 'b-list-current'}, mark));
    if (o.badge) b.append(h('span', {class: 'b-acc-tag'}, str(o.badge)));
    if (o.disabled) {
      setAttr(b, 'aria-disabled', 'true');
      b.classList.add('is-disabled');
    }
    if (!actions && pending) {
      setAttr(b, 'aria-disabled', 'true');
      if (pending.id === o.id) b.classList.add('is-waiting');
    }
    b.addEventListener('click', () => {
      if (o.disabled || (!actions && pending)) return;
      if (!actions && o.id !== current.props?.value) {
        pending = {id: str(o.id), from: current.props?.value};
        slot.inert = true;
        pendingTimer = setTimeout(() => {
          settle();
          draw();
        }, PRESS_WAIT_MS);
        draw();
      }
      ctx.emit(current.id, 'select', o.id);
    });
    if (!actions) b.addEventListener('keydown', rowKeys);
    return b;
  };

  const card = (g: ChoiceGroup, i: number): HTMLElement => {
    const isOpen = open === g.id;
    const bodyId = `${uid}-b${i}`;
    const titleId = `${uid}-t${i}`;
    const head = h('button', {
      type: 'button',
      class: 'b-acc-head',
      'data-key': `#${g.id}`,
      'aria-expanded': isOpen ? 'true' : 'false',
      'aria-controls': bodyId,
    });
    const mark = h('span', {class: 'b-choice-group-icon', 'aria-hidden': 'true', 'data-icon': g.icon ?? null});
    const svg = icon(g.icon);
    if (svg) mark.append(svg);
    head.append(mark);
    const names = h('span', {class: 'b-acc-names'}, h('span', {class: 'b-acc-title', id: titleId}, str(g.title)));
    if (g.subtitle) names.append(h('span', {class: 'b-acc-sub'}, str(g.subtitle)));
    head.append(names);
    if (g.current === true) head.append(h('span', {class: 'b-acc-pill'}, currentMark(true)));
    else if (g.meta) {
      const state = h('span', {class: 'b-acc-state'});
      if (g.tone === 'ok' || g.tone === 'warn') state.append(h('span', {class: `b-acc-dot is-${g.tone}`, 'aria-hidden': 'true'}));
      state.append(str(g.meta));
      head.append(state);
    }
    head.append(chevron());
    head.addEventListener('click', () => toggle(str(g.id)));
    head.addEventListener('keydown', headerKeys);
    const el = h('div', {class: `b-acc-card${isOpen ? ' is-open' : ''}${g.current === true ? ' is-current' : ''}`}, head);
    if (!isOpen) return el;

    const all = optionsOf(str(g.id));
    const hidden = g.more && !revealed.has(str(g.id)) ? all.filter((o) => o.extra && o.id !== current.props?.value) : [];
    const shown = all.filter((o) => !hidden.includes(o));
    const actions = g.actions === true;
    const chosen = shown.findIndex((o) => o.id === current.props?.value);
    // The block's question is the label of what a card offers to choose
    // from ("Model"): above its rows, and part of the set's name.
    const question = actions ? '' : str(current.props?.question);
    const labelId = `${uid}-l${i}`;
    const rows = h(
      'div',
      actions
        ? {class: 'b-acc-rows is-actions'}
        : {
            class: `b-acc-rows${pending ? ' is-busy' : ''}`,
            role: 'radiogroup',
            'aria-labelledby': question ? `${titleId} ${labelId}` : titleId,
            'aria-busy': pending ? 'true' : null,
          },
      ...shown.map((o, k) => row(o, actions, k === Math.max(0, chosen))),
    );
    const body = h('div', {class: 'b-acc-body', id: bodyId}, question ? h('p', {class: 'b-acc-label', id: labelId}, question) : null, rows);
    if (hidden.length) {
      const more = h('button', {type: 'button', class: 'b-acc-more', 'data-key': `+${g.id}`}, chevron(), str(g.more));
      more.addEventListener('click', () => {
        revealed.add(str(g.id));
        draw();
        ctx.emit(current.id, 'press', {more: g.id});
        focusKey(str(hidden[0].id));
      });
      body.append(more);
    }
    // The controls of what is chosen: the block's children, under the rows.
    body.append(slot);
    // An unfold still running when the host's answer draws the card again
    // goes on from where it was.
    const elapsed = performance.now() - openedAt;
    if (elapsed < OPENING_MS) {
      body.classList.add('is-opening');
      body.style.animationDelay = `-${Math.max(0, Math.round(elapsed))}ms`;
    }
    el.append(body);
    return el;
  };

  const draw = () => {
    // What had the keyboard keeps it: a row or a header by its key, a
    // control of the slot as the element it is (the slot is moved).
    const active = document.activeElement as HTMLElement | null;
    const inside = !!active && el.contains(active);
    const key = inside ? active.getAttribute('data-key') : null;
    const kept = inside && slot.contains(active) ? active : null;
    const kids: HTMLElement[] = [];
    let section: string | undefined;
    groupsOf().forEach((g, i) => {
      if (g.section && g.section !== section) kids.push(h('p', {class: 'b-acc-section'}, str(g.section)));
      section = g.section;
      kids.push(card(g, i));
    });
    if (!open) slot.remove();
    el.replaceChildren(...kids);
    if (kept && el.contains(kept)) kept.focus();
    else if (key) focusKey(key);
  };

  const update = (n: ChoiceNode) => {
    current = n;
    // The host's value followed the choice, or moved elsewhere: settled.
    if (pending && (n.props?.value === pending.id || n.props?.value !== pending.from)) settle();
    const groups = groupsOf();
    const said = groups.find((g) => g.open === true);
    const now = said ? str(said.id) : null;
    if (now !== hostOpen) {
      hostOpen = now;
      open = now;
    }
    if (open && !groups.some((g) => g.id === open)) open = null;
    if (awaited !== open) awaited = null;
    draw();
    // Still on the header that unfolded the card: its rows just came.
    if (awaited && document.activeElement?.getAttribute('data-key') === `#${awaited}`) focusRow();
  };
  update(node);
  return {el, update};
}
