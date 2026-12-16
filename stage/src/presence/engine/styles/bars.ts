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
 * Bars: a row of rounded vertical bars mirrored around a centre line, low
 * frequencies in the middle, higher ones toward both ends. At rest a row of
 * dots breathing. Listening: thinner, neutral bars, a ripple running
 * inward. Speaking: full bars, warm, with a glow. Working: a soft swell
 * travelling from the centre outward.
 */
import {
  bandAt,
  clamp01,
  css,
  glowOf,
  presenceOf,
  setAlpha,
  toneOf,
  type Ctx2D,
  type Frame,
  type PresenceStyle,
} from '../visual';

export const BARS = {
  /** Bars in the row (even keeps the centre between two bars). */
  count: 32,
  /** Row width: this share of the stage width, at most `spanPerHeight` x height. */
  span: 0.7,
  spanPerHeight: 2.4,
  /** Bar width as a share of the pitch (the rest is gap). */
  width: 0.4,
  /** Listening bars are this much thinner. */
  listenWidth: 0.6,
  /** Half height at a full band, share of the stage height. */
  halfHeight: 0.32,
  /** Ends of the row are lower: 1 - edgeDrop * d^2. */
  edgeDrop: 0.4,
  /** Idle dots: extra half height (share of the bar width) on the breathing wave. */
  idleWave: 0.9,
  idleSecs: 5.5,
  /** Working: swell height (share of stage height), width (share of the half row), period (s). */
  swell: 0.07,
  swellWidth: 0.22,
  swellSecs: 2.4,
  /** Hands-free waiting: a ripple running inward, its height (share of bar width). */
  waitRipple: 1.4,
  waitSecs: 2.8,
  glowWidth: 2.6,
  glowAlpha: 0.18,
  /** Thin centre line under the bars. */
  lineAlpha: 0.14,
};

export function createBars(): PresenceStyle {
  return {
    id: 'bars',
    draw(ctx: Ctx2D, f: Frame) {
      const B = BARS;
      const w = f.weights;
      const tone = toneOf(f);
      const glow = glowOf(f);
      const pres = presenceOf(f);
      const cx = f.w / 2;
      const cy = f.h / 2;
      const span = Math.min(f.w * B.span, f.h * B.spanPerHeight);
      const n = Math.max(2, B.count);
      const pitch = span / n;
      const inward = w.listening + 0.5 * w.armed;
      const bw = Math.max(1, pitch * B.width * (1 - (1 - B.listenWidth) * inward));
      const gain = w.speaking + 0.8 * w.listening + 0.3 * w.armed + 0.25 * w.working;
      const swellPos = ((f.spin * f.workSpeed) / B.swellSecs) % 1.4;
      const wait = w.armed + 0.4 * w.listening;

      ctx.lineCap = 'round';
      ctx.strokeStyle = css(tone);

      // Centre line.
      ctx.lineWidth = Math.max(0.5, bw * 0.18);
      setAlpha(ctx, f, B.lineAlpha * pres * (0.6 + 0.4 * f.breath));
      ctx.beginPath();
      ctx.moveTo(cx - span / 2, cy);
      ctx.lineTo(cx + span / 2, cy);
      ctx.stroke();

      ctx.beginPath();
      for (let k = 0; k < n; k++) {
        const x = cx - span / 2 + pitch * (k + 0.5);
        // 0 at the centre, 1 at both ends.
        const d = Math.abs(k + 0.5 - n / 2) / (n / 2);
        const v = bandAt(f.bands, d);
        const taper = 1 - B.edgeDrop * d * d;
        const idle = 0.5 + 0.5 * Math.sin(d * 4 - (f.t * Math.PI * 2) / B.idleSecs);
        const ripple = 0.5 + 0.5 * Math.cos((d + f.t / B.waitSecs) * Math.PI * 2);
        const sw = (d - swellPos + 0.2) / B.swellWidth;
        const swell = Math.exp(-sw * sw);
        let half =
          bw * 0.02 +
          v * f.h * B.halfHeight * taper * gain +
          bw * B.idleWave * idle * f.breath * (w.idle + w.sleeping) +
          bw * B.waitRipple * ripple * ripple * ripple * wait +
          f.h * B.swell * swell * w.working;
        half = Math.min(half, f.h * 0.44 - bw / 2);
        ctx.moveTo(x, cy - half);
        ctx.lineTo(x, cy + half);
      }
      const live = clamp01(w.speaking + w.listening);
      if (glow > 0) {
        ctx.lineWidth = bw * B.glowWidth;
        setAlpha(ctx, f, B.glowAlpha * glow * pres * (0.2 + 0.8 * w.speaking) * (0.4 + 0.6 * f.env));
        ctx.stroke();
      }
      ctx.lineWidth = bw;
      setAlpha(ctx, f, pres * (0.5 + 0.45 * live + 0.2 * w.working));
      ctx.stroke();
    },
  };
}
