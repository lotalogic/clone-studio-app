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
 * The presence styles, and the mark drawn over any of them while listening
 * is paused or asleep.
 */
import {TAU, css, setAlpha, toneOf, type Ctx2D, type Frame, type PresenceStyle, type StyleId} from '../visual';
import {createBars} from './bars';
import {createOrb} from './orb';
import {createPrism} from './prism';
import {createRing} from './ring';
import {createWave} from './wave';

export const STYLE_IDS: StyleId[] = ['prism', 'ring', 'bars', 'wave', 'orb'];

export const DEFAULT_STYLE: StyleId = 'prism';

export const isStyleId = (s: unknown): s is StyleId => typeof s === 'string' && (STYLE_IDS as string[]).includes(s);

/** A new instance (styles keep a little state, such as wave phases). */
export function createStyle(id: StyleId): PresenceStyle {
  switch (id) {
    case 'bars':
      return createBars();
    case 'wave':
      return createWave();
    case 'orb':
      return createOrb();
    case 'prism':
      return createPrism();
    default:
      return createRing();
  }
}

/** Paused and sleeping marks, fractions of the stage's smaller side. */
export const MARK = {
  /** A still thin ring around a pause sign. */
  ring: 0.075,
  ringWidth: 0.003,
  barHeight: 0.05,
  barGap: 0.022,
  barWidth: 0.012,
  alpha: 0.85,
  /** Sleeping: a faint slow pulse instead of the pause sign. */
  sleepSecs: 5,
  sleepAlpha: 0.35,
};

/** Drawn over the style: paused shows a pause sign in a still ring; sleeping a faint pulse. */
export function drawMark(ctx: Ctx2D, f: Frame) {
  const w = f.weights;
  if (w.paused < 0.01 && w.sleeping < 0.01) return;
  const S = Math.min(f.w, f.h);
  const cx = f.w / 2;
  const cy = f.h / 2;
  const tone = toneOf(f);
  ctx.strokeStyle = css(tone);
  ctx.lineCap = 'round';

  if (w.paused > 0.01) {
    ctx.lineWidth = Math.max(0.8, S * MARK.ringWidth);
    setAlpha(ctx, f, MARK.alpha * 0.6 * w.paused);
    ctx.beginPath();
    ctx.arc(cx, cy, S * MARK.ring, 0, TAU);
    ctx.stroke();
    const h = (S * MARK.barHeight) / 2;
    const g = (S * MARK.barGap) / 2;
    ctx.lineWidth = Math.max(1.5, S * MARK.barWidth);
    setAlpha(ctx, f, MARK.alpha * w.paused);
    ctx.beginPath();
    ctx.moveTo(cx - g, cy - h);
    ctx.lineTo(cx - g, cy + h);
    ctx.moveTo(cx + g, cy - h);
    ctx.lineTo(cx + g, cy + h);
    ctx.stroke();
  }

  if (w.sleeping > 0.01) {
    const k = 0.5 - 0.5 * Math.cos((TAU * f.t) / MARK.sleepSecs);
    const r = S * MARK.ring * (0.4 + 0.15 * k);
    const grad = ctx.createRadialGradient(cx, cy, 0, cx, cy, r);
    grad.addColorStop(0, css(tone, 1));
    grad.addColorStop(1, css(tone, 0));
    ctx.fillStyle = grad;
    setAlpha(ctx, f, MARK.sleepAlpha * w.sleeping * (0.3 + 0.7 * k));
    ctx.beginPath();
    ctx.arc(cx, cy, r, 0, TAU);
    ctx.fill();
  }
}
