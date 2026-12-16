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
 * Orb: a luminous disc with a soft halo. Its radius and halo breathe with
 * the envelope and its edge ripples with the bands (mirrored left/right).
 * Listening: neutral, thin rings drawn in toward it. Speaking: warm, rings
 * sent outward, the strongest halo. Working: the light inside it turns
 * slowly and its edge swirls gently.
 */
import {
  TAU,
  bandAt,
  clamp01,
  css,
  glowOf,
  mixRgb,
  presenceOf,
  setAlpha,
  toneOf,
  type Ctx2D,
  type Frame,
  type PresenceStyle,
  type Rgb,
} from '../visual';

const WHITE: Rgb = [255, 255, 255];

/** Sizes are fractions of the stage's smaller side, or of the orb's radius. */
export const ORB = {
  radius: 0.14,
  /** Growth with the envelope, and with the breathing at rest. */
  envGain: 0.22,
  breathe: 0.035,
  /** Edge displacement at a full band, share of the stage. */
  ripple: 0.045,
  edgePoints: 96,
  /** Halo outer radius (x orb radius) and alpha. */
  halo: 2.1,
  haloAlpha: 0.3,
  /** Light spot: how far it sits from the centre (x radius), how much lighter. */
  spotOffset: 0.32,
  spotLight: 0.55,
  /** Rings: count, how far they travel (x radius), one trip in s. */
  rings: 3,
  ringReach: 1.85,
  ringSecs: 2.2,
  ringAlpha: 0.4,
  /** Working: one turn of the light in s (thinking), edge swirl lobes and depth. */
  swirlSecs: 5,
  swirlLobes: 3,
  swirlDepth: 0.06,
  edgeWidth: 0.003,
};

export function createOrb(): PresenceStyle {
  // Ring travel, integrated so the speed can follow the voice without jumps.
  let inPhase = 0;
  let outPhase = 0;
  return {
    id: 'orb',
    draw(ctx: Ctx2D, f: Frame) {
      const O = ORB;
      const w = f.weights;
      const tone = toneOf(f);
      const glow = glowOf(f);
      const pres = presenceOf(f);
      const S = Math.min(f.w, f.h);
      const cx = f.w / 2;
      const cy = f.h / 2;
      const voice = w.speaking + 0.5 * w.listening;
      const R = S * O.radius * (1 + O.envGain * f.env * voice + O.breathe * f.breath * (1 - voice));
      const pace = f.reduced ? 0 : 1;
      inPhase = (inPhase + (f.dt / O.ringSecs) * pace) % 1;
      outPhase = (outPhase + (f.dt / O.ringSecs) * (0.6 + 0.8 * f.env) * pace) % 1;

      // Halo.
      const haloR = R * O.halo;
      const halo = ctx.createRadialGradient(cx, cy, R * 0.6, cx, cy, haloR);
      halo.addColorStop(0, css(tone, 1));
      halo.addColorStop(0.35, css(tone, 0.35));
      halo.addColorStop(1, css(tone, 0));
      ctx.fillStyle = halo;
      setAlpha(
        ctx,
        f,
        O.haloAlpha * glow * pres * (0.35 + 0.25 * f.breath + 0.9 * f.env * w.speaking + 0.3 * f.env * w.listening),
      );
      ctx.beginPath();
      ctx.arc(cx, cy, haloR, 0, TAU);
      ctx.fill();

      // Rings: inward while the user speaks (or the microphone waits), outward while the assistant does.
      ctx.strokeStyle = css(tone);
      ctx.lineWidth = Math.max(0.6, S * O.edgeWidth * 0.6);
      const inW = w.listening + 0.6 * w.armed;
      const outW = w.speaking;
      for (let i = 0; i < O.rings; i++) {
        if (inW > 0.01) {
          const p = (inPhase + i / O.rings) % 1;
          const r = R * (O.ringReach - (O.ringReach - 1.05) * p);
          setAlpha(ctx, f, O.ringAlpha * inW * pres * Math.sin(Math.PI * p) * (0.5 + 0.5 * f.env));
          ctx.beginPath();
          ctx.arc(cx, cy, r, 0, TAU);
          ctx.stroke();
        }
        if (outW > 0.01) {
          const p = (outPhase + i / O.rings) % 1;
          const r = R * (1.05 + (O.ringReach - 1.05) * p);
          setAlpha(ctx, f, O.ringAlpha * outW * pres * (1 - p) * Math.min(1, p * 6) * (0.25 + 0.75 * f.env));
          ctx.beginPath();
          ctx.arc(cx, cy, r, 0, TAU);
          ctx.stroke();
        }
      }

      // Body: a closed edge displaced by the bands, lit from a moving spot.
      const swirl = f.spin * f.workSpeed * (TAU / O.swirlSecs);
      const edgeVoice = w.speaking + 0.6 * w.listening + 0.3 * w.armed;
      const pts = Math.max(16, O.edgePoints);
      ctx.beginPath();
      for (let i = 0; i <= pts; i++) {
        const a = (i / pts) * TAU;
        // Mirrored: 0 at the bottom, 1 at the top, the same on both sides.
        const pos = (1 - Math.cos(a - Math.PI / 2 + Math.PI)) / 2;
        const v = bandAt(f.bands, 1 - pos);
        const lobes = 0.5 + 0.5 * Math.sin(O.swirlLobes * a - swirl);
        const r = R + S * O.ripple * v * edgeVoice + R * O.swirlDepth * lobes * w.working;
        const x = cx + Math.cos(a) * r;
        const y = cy + Math.sin(a) * r;
        if (i === 0) ctx.moveTo(x, y);
        else ctx.lineTo(x, y);
      }
      ctx.closePath();
      const spotA = -Math.PI * 0.7 + swirl * w.working;
      const sx = cx + Math.cos(spotA) * R * O.spotOffset;
      const sy = cy + Math.sin(spotA) * R * O.spotOffset;
      const light = mixRgb(tone, f.palette.dark ? WHITE : tone, O.spotLight);
      const body = ctx.createRadialGradient(sx, sy, 0, cx, cy, R * 1.25);
      body.addColorStop(0, css(light, 1));
      body.addColorStop(0.55, css(tone, 0.75));
      body.addColorStop(1, css(tone, 0.2));
      ctx.fillStyle = body;
      const live = clamp01(w.speaking + w.listening);
      setAlpha(ctx, f, pres * (0.5 + 0.15 * f.breath + 0.35 * live + 0.2 * w.working));
      ctx.fill();
      ctx.lineWidth = Math.max(0.6, S * O.edgeWidth);
      setAlpha(ctx, f, pres * (0.35 + 0.45 * live));
      ctx.stroke();
    },
  };
}
