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

/** Layout and text: stack, card, heading, text, divider, notice, and the presence's slot. */
import {t} from '../i18n';
import type {CardNode, DividerNode, HeadingNode, NoticeNode, PresenceNode, StackNode, TextNode} from '../protocol';
import {domId, h, oneOf, setAttr, setText, show, str} from './dom';
import {hasIcon, icon} from './icons';
import type {Block, BlockContext} from './types';

export function stack(node: StackNode): Block<StackNode> {
  const el = h('div');
  const update = (n: StackNode) => {
    const p = n.props ?? {};
    const dir = oneOf(p.direction, ['column', 'row'] as const, 'column');
    const gap = oneOf(p.gap, ['sm', 'md', 'lg'] as const, 'md');
    const align = oneOf(p.align, ['start', 'center', 'end', 'stretch', 'between'] as const, 'stretch');
    el.className = `b-stack dir-${dir} gap-${gap} align-${align}`;
  };
  update(node);
  return {el, slot: el, update};
}

export function card(node: CardNode, ctx: BlockContext): Block<CardNode> {
  const titleId = domId('card');
  const title = h('h2', {class: 'b-card-title', id: titleId});
  const close = h('button', {type: 'button', class: 'b-card-close', 'aria-label': t().close}, icon('close', 22));
  // Decoration only: the title names the section, the count is read after it.
  const glyph = h('span', {class: 'b-card-icon', 'aria-hidden': 'true', hidden: true});
  const meta = h('span', {class: 'b-card-meta', hidden: true});
  const head = h('div', {class: 'b-card-head'}, glyph, title, meta, close);
  const body = h('div', {class: 'b-card-body'});
  const el = h('section', {class: 'b-card'}, head, body);
  let current = node;
  close.addEventListener('click', () => ctx.emit(current.id, 'dismiss'));
  const update = (n: CardNode) => {
    current = n;
    const p = n.props ?? {};
    const tone = oneOf(p.tone, ['neutral', 'info', 'warning', 'danger'] as const, 'neutral');
    const look = oneOf(p.look, ['plain', 'hud'] as const, 'plain');
    el.className = `b-card tone-${tone} look-${look}`;
    setText(title, str(p.title));
    show(title, !!p.title);
    if (glyph.dataset.icon !== str(p.icon)) {
      glyph.dataset.icon = str(p.icon);
      glyph.replaceChildren((hasIcon(p.icon) ? icon(p.icon, 26) : null) ?? '');
    }
    show(glyph, hasIcon(p.icon) && !!p.title);
    setText(meta, str(p.meta));
    show(meta, !!p.meta && !!p.title);
    show(close, !!p.dismissible);
    show(head, !!p.title || !!p.dismissible);
    setAttr(el, 'aria-labelledby', p.title ? titleId : null);
    el.dataset.dismissible = p.dismissible ? '1' : '';
  };
  update(node);
  return {
    el,
    slot: body,
    update,
    escape() {
      if (!current.props?.dismissible) return false;
      ctx.emit(current.id, 'dismiss');
      return true;
    },
  };
}

export function heading(node: HeadingNode): Block<HeadingNode> {
  // role=heading keeps one element whatever the level, so a patch never swaps it.
  const el = h('div', {role: 'heading', tabindex: -1});
  const update = (n: HeadingNode) => {
    const level = n.props?.level === 1 || n.props?.level === 3 ? n.props.level : 2;
    el.className = `b-heading level-${level}`;
    setAttr(el, 'aria-level', level);
    setText(el, str(n.props?.text));
  };
  update(node);
  return {el, update};
}

export function text(node: TextNode): Block<TextNode> {
  const body = h('p');
  // "Show all" for a clamped text: the page's own button, never the scene's.
  const more = h('button', {type: 'button', class: 'b-text-more', hidden: true});
  // "Copy" for a command to paste in a terminal: the page's own icon
  // button inside the text's box, named by the page; it copies exactly the
  // text shown.
  const copy = h('button', {type: 'button', class: 'b-text-copy', hidden: true});
  const box = h('div', {class: 'b-text-box'}, body, copy);
  const glyph = h('span', {class: 'b-text-icon', 'aria-hidden': 'true', hidden: true});
  const el = h('div', {class: 'b-text-wrap'}, box, more, glyph);
  let copied = 0;
  const paintCopy = () => {
    const label = copied ? t().copied : t().copy;
    setAttr(copy, 'aria-label', label);
    setAttr(copy, 'title', label);
    copy.replaceChildren(icon(copied ? 'check' : 'copy', 16) ?? '');
    copy.classList.toggle('is-done', !!copied);
  };
  copy.addEventListener('click', () => {
    const value = str(body.textContent);
    void copyText(value).then(
      () => {
        window.clearTimeout(copied);
        copied = window.setTimeout(() => {
          copied = 0;
          paintCopy();
        }, 1500);
        paintCopy();
      },
      () => {},
    );
  });
  let open = false;
  let clamp = 0;
  const paint = () => {
    const lines = str(body.textContent).split('\n').length;
    const long = clamp > 0 && lines > clamp;
    more.hidden = !long;
    body.classList.toggle('is-clamped', long && !open);
    setAttr(body, 'style', long ? `--clamp: ${clamp}` : null);
    // The label is drawn from an attribute (CSS), so the block's text
    // stays exactly the scene's.
    const label = open ? t().showLess : t().showMore;
    setAttr(more, 'data-label', label);
    setAttr(more, 'aria-label', label);
    setAttr(more, 'aria-expanded', open ? 'true' : 'false');
  };
  more.addEventListener('click', () => {
    open = !open;
    paint();
  });
  const update = (n: TextNode) => {
    const p = n.props ?? ({} as TextNode['props'] & object);
    const tone = oneOf(p.tone, ['normal', 'muted'] as const, 'normal');
    const size = oneOf(p.size, ['sm', 'md', 'lg'] as const, 'md');
    body.className = `b-text tone-${tone} size-${size}${p.mono === true ? ' is-mono' : ''}`;
    clamp = typeof p.clamp === 'number' && p.clamp > 0 ? Math.floor(p.clamp) : 0;
    setText(body, str(p.text));
    copy.hidden = p.copy !== true;
    box.classList.toggle('has-copy', p.copy === true);
    const drawn = hasIcon(p.icon) ? icon(p.icon, 18) : null;
    glyph.replaceChildren(drawn ?? '');
    glyph.hidden = !drawn;
    el.classList.toggle('has-icon', !!drawn);
    paintCopy();
    paint();
  };
  update(node);
  return {el, update};
}

export function divider(_node: DividerNode): Block<DividerNode> {
  return {el: h('hr', {class: 'b-divider'}), update() {}};
}

export function notice(node: NoticeNode): Block<NoticeNode> {
  const glyph = h('span', {class: 'b-notice-icon', 'aria-hidden': 'true'});
  const body = h('span', {class: 'b-notice-text'});
  const el = h('div', {role: 'note'}, glyph, body);
  const update = (n: NoticeNode) => {
    const tone = oneOf(n.props?.tone, ['neutral', 'info', 'success', 'warning', 'danger'] as const, 'info');
    el.className = `b-notice tone-${tone}`;
    const fallback = tone === 'danger' || tone === 'warning' ? 'warning' : tone === 'success' ? 'check' : 'info';
    const name = hasIcon(n.props?.icon) ? n.props!.icon! : fallback;
    if (glyph.dataset.icon !== name) {
      glyph.dataset.icon = name;
      glyph.replaceChildren(icon(name, 26) ?? '');
    }
    setText(body, str(n.props?.text));
  };
  update(node);
  return {el, update};
}

/** The presence's place in a scene; the renderer moves the one presence element into it. */
export function presenceSlot(node: PresenceNode): Block<PresenceNode> {
  const el = h('div');
  const update = (n: PresenceNode) => {
    const size = oneOf(n.props?.size, ['sm', 'md', 'lg', 'fill'] as const, 'md');
    el.className = `b-presence size-${size}`;
  };
  update(node);
  return {el, update};
}

/**
 * Copies `text`: the async Clipboard API, else a selection copy (a webview
 * that refuses the API in a frame still allows it on a click).
 */
export async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    return;
  } catch {
    // Fall through to the selection copy.
  }
  const area = document.createElement('textarea');
  area.value = text;
  area.setAttribute('readonly', '');
  area.style.position = 'fixed';
  area.style.opacity = '0';
  document.body.appendChild(area);
  area.select();
  try {
    if (!document.execCommand('copy')) throw new Error('copy refused');
  } finally {
    area.remove();
  }
}
