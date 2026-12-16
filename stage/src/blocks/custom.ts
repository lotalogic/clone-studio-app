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

/** `custom`: generated code in the sandbox, confined to a fixed box (see `sandbox.ts`). */
import type {CustomNode} from '../protocol';
import {LIMITS, utf8Bytes} from '../sandbox';
import {h, num, show, str} from './dom';
import type {Block, BlockContext} from './types';

export function custom(node: CustomNode, ctx: BlockContext): Block<CustomNode> {
  const tooBig = h('p', {class: 'b-text tone-muted size-sm'}, '…');
  const el = h('div', {class: 'b-custom'}, tooBig);
  let frame: HTMLIFrameElement | null = null;
  let html: string | null = null;

  const update = (n: CustomNode) => {
    const p = n.props ?? {html: ''};
    const height = Math.max(LIMITS.minHeight, Math.min(LIMITS.maxHeight, num(p.height, LIMITS.defaultHeight)));
    el.style.height = `${height}px`;
    const next = str(p.html);
    const ok = utf8Bytes(next) <= LIMITS.htmlBytes;
    show(tooBig, !ok);
    if (!ok) {
      if (frame) {
        ctx.sandbox.forget(frame);
        frame.remove();
        frame = null;
      }
      html = null;
      return;
    }
    if (next === html) return;
    html = next;
    if (!frame) {
      frame = ctx.sandbox.create(n.id, next);
      frame.title = 'custom';
      el.append(frame);
    } else ctx.sandbox.reload(frame, next);
  };
  update(node);
  return {
    el,
    update,
    destroy() {
      if (frame) ctx.sandbox.forget(frame);
    },
  };
}
