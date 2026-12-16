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
 * `image`: a pasted image the host serves, named by its paste id. Fetched
 * with the token (`PasteIO.image`) and shown from a `blob:` URL; fits the
 * stage; a click (or Enter) zooms it to the page and back.
 */
import {t} from '../i18n';
import type {ImageNode} from '../protocol';
import {h, setAttr} from './dom';
import type {Block, BlockContext} from './types';

export function image(node: ImageNode, ctx: BlockContext): Block<ImageNode> {
  const img = h('img', {class: 'b-image-img', decoding: 'async'});
  const el = h('button', {type: 'button', class: 'b-image', 'aria-expanded': 'false'}, img);
  let shown = '';
  let url: string | null = null;
  const drop = () => {
    if (url && typeof URL !== 'undefined' && URL.revokeObjectURL) URL.revokeObjectURL(url);
    url = null;
  };
  const zoom = (on: boolean) => {
    el.classList.toggle('is-zoomed', on);
    setAttr(el, 'aria-expanded', on ? 'true' : 'false');
  };
  el.addEventListener('click', () => zoom(!el.classList.contains('is-zoomed')));
  const update = (n: ImageNode) => {
    const p = n.props ?? ({} as ImageNode['props'] & object);
    setAttr(img, 'alt', typeof p.alt === 'string' ? p.alt : '');
    setAttr(el, 'aria-label', t().zoomImage);
    if (typeof p.width === 'number' && typeof p.height === 'number' && p.width > 0 && p.height > 0) {
      el.style.aspectRatio = `${p.width} / ${p.height}`;
      el.style.maxWidth = `min(100%, ${p.width}px)`;
    }
    const id = typeof p.paste === 'string' ? p.paste : '';
    if (id === shown) return;
    shown = id;
    drop();
    el.classList.add('is-loading');
    void ctx.pasteImage?.(id).then((blob) => {
      if (shown !== id) return;
      el.classList.remove('is-loading');
      if (!blob || typeof URL === 'undefined' || !URL.createObjectURL) return;
      url = URL.createObjectURL(blob);
      img.src = url;
    });
  };
  update(node);
  return {
    el,
    update,
    destroy: drop,
    escape: () => {
      if (!el.classList.contains('is-zoomed')) return false;
      zoom(false);
      return true;
    },
  };
}
