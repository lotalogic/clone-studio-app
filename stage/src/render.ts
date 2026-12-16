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
 * Scene tree to DOM, keyed by node id. A node keeps its block (and so its
 * elements, focus and typed text) for as long as its id and type stay;
 * `update` runs only for nodes whose object changed (patches copy only the
 * path to what they touch). Unknown types and malformed nodes render as
 * nothing; a block that throws is dropped, never the page.
 *
 * Trust (`trusted: true`, set by the host's own code only; the server
 * refuses the marker from models):
 * - in a scene, a trusted `confirm` (the consent of a workflow step) is
 *   drawn inside the trusted frame: a gold rule and the Clone Studio seal,
 *   which no block can draw; other trusted nodes (the step's choices,
 *   forms, recorder) look like any scene content;
 * - the approval cards (`cards` message) are drawn in the system layer, a
 *   dialog above everything, sandbox frames included, with the scene made
 *   inert under it.
 */
import {h} from './blocks/dom';
import {BLOCKS} from './blocks/registry';
import type {Block, BlockContext, BlockFactory} from './blocks/types';
import {t} from './i18n';
import {isNodeLike, type StageNode} from './protocol';
import {walk} from './scene';

interface Instance {
  type: string;
  node: StageNode;
  block: Block;
  /** The trusted frame around the block, when it is the outermost trusted node. */
  frame: HTMLElement | null;
}

const FOCUSABLE =
  'button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea, [tabindex]:not([tabindex="-1"])';

/** The seal and name that only the page's own code draws. */
function seal(): HTMLElement {
  return h(
    'div',
    {class: 'trusted-badge'},
    h('span', {class: 'trusted-seal', 'aria-hidden': 'true'}),
    h('span', {class: 'trusted-name'}, t().verified, h('span', {class: 'trusted-count', hidden: true})),
    h('span', {class: 'trusted-hint'}, t().verifiedHint),
  );
}

/** One keyed tree of blocks under a container (the scene, or the cards). */
class Tree {
  private inst = new Map<string, Instance>();
  private seen = new Set<string>();
  created = 0;

  constructor(
    private ctx: BlockContext,
    private factories: Record<string, BlockFactory<StageNode>>,
    /** Draw the outermost trusted node in the trusted frame (the scene; cards are framed whole). */
    private frameTrusted: boolean,
  ) {}

  /** Renders each group's roots as the children of its slot, then drops what is gone. */
  render(groups: [HTMLElement, StageNode[]][]) {
    this.seen = new Set();
    this.created = 0;
    for (const [slot, roots] of groups) {
      const els: HTMLElement[] = [];
      for (const r of roots) {
        const el = this.node(r, false);
        if (el) els.push(el);
      }
      place(slot, els);
    }
    for (const [id, i] of this.inst) {
      if (this.seen.has(id)) continue;
      drop(i);
      this.inst.delete(id);
    }
  }

  get(id: string): Instance | undefined {
    return this.inst.get(id);
  }

  private node(n: StageNode, inFrame: boolean): HTMLElement | null {
    if (!isNodeLike(n)) return null;
    const make = this.factories[n.type];
    if (!make || this.seen.has(n.id)) return null;
    this.seen.add(n.id);

    let i = this.inst.get(n.id);
    if (i && i.type !== n.type) {
      drop(i);
      this.inst.delete(n.id);
      i = undefined;
    }
    if (!i) {
      let block: Block;
      try {
        block = make(n, this.ctx);
      } catch (e) {
        console.error(`stage: cannot render ${n.type} ${n.id}`, e);
        return null;
      }
      block.el.dataset.node = n.id;
      block.el.classList.add('enter');
      i = {type: n.type, node: n, block, frame: null};
      this.inst.set(n.id, i);
      this.created++;
    } else if (i.node !== n) {
      try {
        i.block.update(n);
      } catch (e) {
        console.error(`stage: cannot update ${n.type} ${n.id}`, e);
      }
      i.node = n;
    }

    // The frame marks a decision only the user makes (a trusted confirm),
    // not every host-built node: a workflow step reads as normal content.
    const framed = this.frameTrusted && n.trusted === true && n.type === 'confirm' && !inFrame;
    if (i.block.slot) {
      const kids = Array.isArray(n.children) ? n.children : [];
      const els: HTMLElement[] = [];
      for (const k of kids) {
        const e = this.node(k, inFrame || framed);
        if (e) els.push(e);
      }
      place(i.block.slot, els);
    }

    if (framed && !i.frame) {
      i.frame = h('div', {class: 'trusted-frame'}, seal(), h('div', {class: 'trusted-frame-body'}));
    } else if (!framed && i.frame) {
      i.frame.remove();
      i.frame = null;
    }
    if (i.frame) {
      const body = i.frame.lastElementChild as HTMLElement;
      if (body.firstElementChild !== i.block.el) body.replaceChildren(i.block.el);
      return i.frame;
    }
    return i.block.el;
  }
}

/** Makes `slot`'s children exactly `els`, in order, moving rather than recreating. */
function place(slot: HTMLElement, els: HTMLElement[]) {
  els.forEach((el, k) => {
    const at = slot.children[k] ?? null;
    if (at !== el) slot.insertBefore(el, at);
  });
  while (slot.children.length > els.length) slot.lastElementChild?.remove();
}

function drop(i: Instance) {
  try {
    i.block.destroy?.();
  } catch (e) {
    console.error('stage: destroy failed', e);
  }
  i.block.el.remove();
  i.frame?.remove();
}

export interface RenderOutcome {
  /** The element of the first `presence` node in the scene, if any. */
  presenceSlot: HTMLElement | null;
  /** Blocks created in this pass. */
  created: number;
}

export class Renderer {
  private scene: Tree;
  private cards: Tree;
  private pending: Tree;
  private sceneRoot: StageNode | null = null;
  private cardWrappers = new Map<string, HTMLElement>();
  /** Focus before the system layer opened, given back when it closes. */
  private focusBefore: HTMLElement | null = null;
  /** The card shown (the others wait). */
  private top: HTMLElement | null = null;

  constructor(
    private sceneEl: HTMLElement,
    private layerEl: HTMLElement,
    ctx: BlockContext,
  ) {
    const factories = BLOCKS as Record<string, BlockFactory<StageNode>>;
    this.scene = new Tree(ctx, factories, true);
    this.cards = new Tree(ctx, factories, false);
    this.pending = new Tree(ctx, factories, false);
    layerEl.addEventListener('keydown', (e) => this.trapTab(e));
    layerEl.hidden = true;
  }

  render(root: StageNode | null): RenderOutcome {
    this.sceneRoot = root;
    this.scene.render([[this.sceneEl, root ? [root] : []]]);
    let presenceSlot: HTMLElement | null = null;
    for (const n of walk(root)) {
      if (n.type !== 'presence') continue;
      const el = this.scene.get(n.id)?.block.el;
      if (el && this.sceneEl.contains(el)) {
        presenceSlot = el;
        break;
      }
    }
    return {presenceSlot, created: this.scene.created};
  }

  /**
   * The waiting list's items into `body` (the list's own trusted frame):
   * the same blocks and the same trust rule as the approval cards.
   */
  renderPending(items: StageNode[], body: HTMLElement) {
    const shown = items.filter((c) => isNodeLike(c) && c.trusted === true);
    this.pending.render([[body, shown]]);
  }

  /** A frame with the verified seal, for host content outside the scene. */
  static sealed(): HTMLElement {
    return seal();
  }

  /** The approval cards, whole, every node trusted; `[]` closes the layer. */
  renderCards(cards: StageNode[]) {
    const wasOpen = this.cardsOpen;
    const shown = cards.filter((c) => isNodeLike(c) && c.trusted === true);
    const groups: [HTMLElement, StageNode[]][] = [];
    const want: HTMLElement[] = [];
    const ids = new Set<string>();
    for (const c of shown) {
      if (ids.has(c.id)) continue;
      ids.add(c.id);
      let w = this.cardWrappers.get(c.id);
      if (!w) {
        w = h('div', {class: 'trusted-dialog', role: 'dialog', 'aria-modal': 'true'}, seal(), h('div', {class: 'trusted-body'}));
        this.cardWrappers.set(c.id, w);
      }
      groups.push([w.lastElementChild as HTMLElement, [c]]);
      want.push(w);
    }
    for (const id of [...this.cardWrappers.keys()]) if (!ids.has(id)) this.cardWrappers.delete(id);
    // Each card renders inside its own dialog, which stays put: focus inside survives updates.
    this.cards.render(groups);
    // One request at a time, counted (as the app's approval dialog): the others wait, hidden.
    want.forEach((w, i) => {
      const title = w.querySelector('h2[id]');
      if (title) w.setAttribute('aria-labelledby', title.id);
      w.hidden = i > 0;
      const count = w.querySelector('.trusted-count') as HTMLElement | null;
      if (count) {
        count.textContent = want.length > 1 ? t().requestOf(i + 1, want.length) : '';
        count.hidden = want.length < 2;
      }
    });
    place(this.layerEl, want);
    this.layerEl.hidden = want.length === 0;

    const open = this.cardsOpen;
    this.sceneEl.toggleAttribute('inert', open);
    const top = want[0] ?? null;
    const newTop = top !== this.top;
    this.top = top;
    if (open && wasOpen && newTop) this.focusLayer();
    if (open && !wasOpen) {
      const a = document.activeElement;
      this.focusBefore = a instanceof HTMLElement && a !== document.body ? a : null;
      this.focusLayer();
    } else if (!open && wasOpen) {
      const back = this.focusBefore;
      this.focusBefore = null;
      if (back && back.isConnected) back.focus();
      else this.focusScene();
    }
  }

  get cardsOpen() {
    return this.cardWrappers.size > 0;
  }

  /** Focus for a new scene: the system layer, a form's first field, the first heading, or the scene. */
  focusScene() {
    if (this.cardsOpen) return this.focusLayer();
    const target =
      this.sceneEl.querySelector<HTMLElement>('[data-autofocus]') ??
      this.sceneEl.querySelector<HTMLElement>('[role="heading"]') ??
      this.sceneEl;
    target.focus();
  }

  /**
   * Escape: never answers an approval card (a stray key must not refuse a
   * request); in the scene, the block holding focus (a confirm cancels),
   * else (with `dismissible`) the last dismissible card.
   */
  escape(dismissible = true): boolean {
    if (this.cardsOpen) return true;
    let el: Element | null = document.activeElement;
    while (el && el !== this.sceneEl) {
      const id = (el as HTMLElement).dataset?.node;
      const i = id ? this.scene.get(id) : undefined;
      if (i?.block.escape?.()) return true;
      el = el.parentElement;
    }
    if (!dismissible) return false;
    const cards = this.sceneEl.querySelectorAll<HTMLElement>('[data-dismissible="1"]');
    const id = cards[cards.length - 1]?.dataset.node;
    return !!(id && this.scene.get(id)?.block.escape?.());
  }

  get root() {
    return this.sceneRoot;
  }

  private focusLayer() {
    const top = this.layerEl.firstElementChild as HTMLElement | null;
    if (!top) return;
    const first =
      top.querySelector<HTMLElement>('input[type="checkbox"]') ?? top.querySelector<HTMLElement>(FOCUSABLE);
    (first ?? top).focus();
  }

  /** Tab stays inside the system layer while it is open. */
  private trapTab(e: KeyboardEvent) {
    if (e.key !== 'Tab') return;
    const all = Array.from(this.layerEl.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
      (x) => !x.closest('[hidden]'),
    );
    if (all.length === 0) return;
    const first = all[0];
    const last = all[all.length - 1];
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  }
}
