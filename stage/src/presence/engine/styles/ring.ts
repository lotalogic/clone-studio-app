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
 * Ring: a thin circle with the spectrum radiating from it, mirrored left
 * and right (low frequencies at the bottom), and a small core that pulses
 * with the envelope. Listening: bars point inward, neutral and thin.
 * Speaking: bars point outward, warm, with a glow. Working: two arcs turn
 * slowly around the circle.
 */
import {
  TAU,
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

/** Sizes are fractions of the stage's smaller side. */
export const RING = {
  radius: 0.2,
  /** Bars per side (mirrored, so twice as many). */
  bars: 30,
  /** Bar length at a full band: outward (speaking), inward (listening). */
  outLength: 0.15,
  inLength: 0.085,
  /** Bar length at rest. */
  minLength: 0.006,
  barWidth: 0.0065,
  /** Base circle. */
  baseWidth: 0.0028,
  baseAlpha: 0.32,
  /** The circle swells this much with the envelope while speaking. */
  swell: 0.05,
  /** Idle breathing of the radius. */
  breathe: 0.018,
  /** Core: radius at rest and growth with the envelope. */
  core: 0.032,
  coreGain: 0.9,
  /** Glow: width multiple of the bar, alpha. */
  glowWidth: 3.4,
  glowAlpha: 0.2,
  /** Working arcs: length (degrees), one turn in s (thinking), segments of the fading tail. */
  arcDeg: 70,
  arcSecs: 3.2,
  arcSegments: 7,
  /** Hands-free waiting: a thin halo at this radius, breathing over s. */
  halo: 0.3,
  haloSecs: 3.4,
  haloAlpha: 0.32,
};

export function createRing(): PresenceStyle {
  return {
    id: 'ring',
    draw(ctx: Ctx2D, f: Frame) {
      const R0 = RING;
      const S = Math.min(f.w, f.h);
      const cx = f.w / 2;
      const cy = f.h / 2;
      const w = f.weights;
      const tone = toneOf(f);
      const glow = glowOf(f);
      const pres = presenceOf(f);
      const R =
        S *
        R0.radius *
        (1 + R0.breathe * (f.breath - 0.5) * (w.idle + w.armed) + R0.swell * f.env * w.speaking);

      ctx.lineCap = 'round';
      ctx.lineJoin = 'round';

      // Base circle.
      ctx.strokeStyle = css(tone);
      ctx.lineWidth = Math.max(0.6, S * R0.baseWidth);
      setAlpha(ctx, f, R0.baseAlpha * pres * (0.75 + 0.25 * f.breath) + 0.15 * w.working);
      ctx.beginPath();
      ctx.arc(cx, cy, R, 0, TAU);
      ctx.stroke();

      // Hands-free waiting: the microphone is open.
      const listenHalo = w.armed + 0.5 * w.listening;
      if (listenHalo > 0.01) {
        const k = 0.5 - 0.5 * Math.cos((TAU * f.t) / R0.haloSecs);
        const r = S * R0.halo * (1 + 0.025 * k);
        ctx.lineWidth = Math.max(0.5, S * R0.baseWidth * 0.7);
        setAlpha(ctx, f, R0.haloAlpha * listenHalo * (0.35 + 0.65 * k));
        ctx.beginPath();
        ctx.arc(cx, cy, r, 0, TAU);
        ctx.stroke();
      }

      // Bars: one path, drawn twice (glow, then crisp).
      const out = w.speaking + 0.35 * w.working;
      const inward = w.listening + 0.45 * w.armed;
      const n = R0.bars;
      ctx.beginPath();
      for (let side = -1; side <= 1; side += 2) {
        for (let j = 0; j < n; j++) {
          const p = (j + 0.5) / n;
          // From the bottom (low bands) to the top (high bands).
          const th = Math.PI * (1 - p);
          const dx = side * Math.sin(th);
          const dy = -Math.cos(th);
          const v = bandAt(f.bands, p);
          const ripple = 0.5 + 0.5 * Math.sin(th * 3 - f.t * 0.7);
          const rest = S * R0.minLength * (1 + 0.6 * ripple * (w.idle + w.armed));
          const lo = R - rest * 0.5 - S * R0.inLength * v * inward;
          const hi = R + rest * 0.5 + S * R0.outLength * v * out;
          ctx.moveTo(cx + dx * lo, cy + dy * lo);
          ctx.lineTo(cx + dx * hi, cy + dy * hi);
        }
      }
      const barW = Math.max(1, S * R0.barWidth * (1 - 0.35 * inward));
      const live = clamp01(w.speaking + w.listening + 0.5 * w.armed);
      if (glow > 0) {
        ctx.lineWidth = barW * R0.glowWidth;
        setAlpha(ctx, f, R0.glowAlpha * glow * pres * (0.25 + 0.75 * w.speaking) * (0.4 + 0.6 * f.env));
        ctx.stroke();
      }
      ctx.lineWidth = barW;
      setAlpha(ctx, f, pres * (0.45 + 0.5 * live));
      ctx.stroke();

      // Working: two arcs opposite each other, tails fading.
      if (w.working > 0.01) {
        const head = (TAU * f.spin * f.workSpeed) / R0.arcSecs;
        const len = (R0.arcDeg * Math.PI) / 180;
        const segs = R0.arcSegments;
        ctx.lineWidth = Math.max(1, S * R0.baseWidth * 1.6);
        for (let half = 0; half < 2; half++) {
          const a0 = head + half * Math.PI;
          for (let s = 0; s < segs; s++) {
            const k = (s + 1) / segs;
            setAlpha(ctx, f, w.working * (0.12 + 0.75 * k * k) * (0.8 + 0.2 * f.breath));
            ctx.beginPath();
            ctx.arc(cx, cy, R, a0 - len + (len * s) / segs, a0 - len + (len * (s + 1)) / segs);
            ctx.stroke();
          }
        }
      }

      // Core.
      const rc = S * R0.core * (1 + R0.coreGain * f.env * (w.speaking + 0.5 * w.listening) + 0.15 * f.breath);
      const grad = ctx.createRadialGradient(cx, cy, 0, cx, cy, rc * 2.2);
      grad.addColorStop(0, css(tone, 1));
      grad.addColorStop(0.35, css(tone, 0.55));
      grad.addColorStop(1, css(tone, 0));
      ctx.fillStyle = grad;
      // A mark drawn at the centre takes the core's place.
      setAlpha(ctx, f, (1 - f.hollow) * pres * (0.35 + 0.25 * f.breath * w.idle + 0.6 * f.env * live + 0.3 * w.working));
      ctx.beginPath();
      ctx.arc(cx, cy, rc * 2.2, 0, TAU);
      ctx.fill();
    },
  };
}
