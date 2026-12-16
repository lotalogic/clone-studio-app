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
 * Wave: three smooth horizontal lines, anchored and flat at both ends.
 * Their shape is a sum of a few sines weighted by band groups, their height
 * follows the envelope, mirrored around the centre. Listening: neutral,
 * waves travel inward. Speaking: warm, waves travel outward, with a glow.
 * Working: a bright shimmer runs along the line from the centre outward.
 */
import {
  bandMean,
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

export const WAVE = {
  /** Line width, share of the stage width. */
  span: 0.8,
  /** Height at full envelope, share of the stage height. */
  amplitude: 0.26,
  /** Height at rest (breathing), share of the stage height. */
  idleAmplitude: 0.014,
  /** While waiting for the user's voice. */
  waitAmplitude: 0.03,
  /** While working. */
  workAmplitude: 0.025,
  /** Cycles over the half line, and speed (rad/s), per band group (low to high). */
  cycles: [0.9, 1.7, 2.8, 4.3],
  speeds: [2.2, 3.1, 4.3, 5.6],
  /** The lines: amplitude scale (negative is flipped), alpha, phase offset. */
  lines: [
    {scale: 1, alpha: 1, phase: 0},
    {scale: 0.62, alpha: 0.45, phase: 1.9},
    {scale: -0.4, alpha: 0.3, phase: 3.7},
  ],
  /** Line width, share of the stage's smaller side. */
  width: 0.0045,
  glowWidth: 4,
  glowAlpha: 0.16,
  /** Points per line. */
  points: 120,
  /** Working shimmer: period (s), width (share of the half line). */
  shimmerSecs: 2.6,
  shimmerWidth: 0.16,
};

export function createWave(): PresenceStyle {
  /** Phase per band group, integrated so a change of direction never jumps. */
  const phase = WAVE.cycles.map(() => 0);
  return {
    id: 'wave',
    draw(ctx: Ctx2D, f: Frame) {
      const W = WAVE;
      const w = f.weights;
      const tone = toneOf(f);
      const glow = glowOf(f);
      const pres = presenceOf(f);
      const S = Math.min(f.w, f.h);
      const cx = f.w / 2;
      const cy = f.h / 2;
      const half = (f.w * W.span) / 2;
      const groups = W.cycles.length;

      // Direction: inward while listening, outward while speaking, slow otherwise.
      const dir = w.listening + w.armed - w.speaking - 0.25 * (w.idle + w.working + w.paused + w.sleeping);
      const pace = f.reduced ? 0.15 : 1;
      for (let g = 0; g < groups; g++) phase[g] = (phase[g] + dir * W.speeds[g] * pace * f.dt) % (Math.PI * 200);

      // Group weights: the bands while sound flows, a soft low hum at rest.
      const gw: number[] = [];
      let total = 0;
      const live = clamp01(w.speaking + w.listening + w.armed);
      for (let g = 0; g < groups; g++) {
        const m = bandMean(f.bands, g / groups, (g + 1) / groups);
        const rest = g === 0 ? 1 : g === 1 ? 0.35 : 0;
        gw.push(m * live + rest * (1 - live));
        total += gw[g];
      }
      const norm = 1 / Math.max(1, total);
      const amp =
        f.h *
        (W.amplitude * f.env * (w.speaking + 0.8 * w.listening) +
          W.idleAmplitude * (0.4 + 0.6 * f.breath) * (w.idle + w.paused + w.sleeping) +
          W.waitAmplitude * (0.3 + 0.7 * f.env) * w.armed +
          W.workAmplitude * w.working);

      const pts = Math.max(8, W.points);
      const trace = (scale: number, off: number) => {
        ctx.beginPath();
        for (let i = 0; i <= pts; i++) {
          const x = (i / pts) * 2 - 1;
          // |x| softened at 0 so the mirrored wave has no kink.
          const u = Math.sqrt(x * x + 0.006);
          const wnd = (1 - x * x) * (1 - x * x);
          let s = 0;
          for (let g = 0; g < groups; g++) s += gw[g] * Math.sin(Math.PI * 2 * W.cycles[g] * u + phase[g] + off * (g + 1));
          const y = cy + amp * scale * wnd * s * norm;
          const px = cx + x * half;
          if (i === 0) ctx.moveTo(px, y);
          else ctx.lineTo(px, y);
        }
      };

      // Faded ends: the line comes out of nothing.
      const fade = ctx.createLinearGradient(cx - half, cy, cx + half, cy);
      fade.addColorStop(0, css(tone, 0));
      fade.addColorStop(0.2, css(tone, 1));
      fade.addColorStop(0.8, css(tone, 1));
      fade.addColorStop(1, css(tone, 0));
      ctx.lineCap = 'round';
      ctx.lineJoin = 'round';
      ctx.strokeStyle = fade;
      const lw = Math.max(1, S * W.width * (1 - 0.3 * (w.listening + w.armed)));

      W.lines.forEach((line, li) => {
        trace(line.scale, line.phase);
        if (li === 0 && glow > 0) {
          ctx.lineWidth = lw * W.glowWidth;
          setAlpha(ctx, f, W.glowAlpha * glow * pres * (0.2 + 0.8 * w.speaking) * (0.4 + 0.6 * f.env));
          ctx.stroke();
        }
        ctx.lineWidth = li === 0 ? lw : lw * 0.7;
        setAlpha(ctx, f, line.alpha * pres * (0.55 + 0.4 * live + 0.15 * w.working));
        ctx.stroke();
      });

      // Working: a shimmer from the centre to both ends.
      if (w.working > 0.01) {
        const p = ((f.spin * f.workSpeed) / W.shimmerSecs) % 1.3;
        const sw = W.shimmerWidth / 2;
        const shimmer = ctx.createLinearGradient(cx - half, cy, cx + half, cy);
        // Positions on the gradient (0..1), mirrored around 0.5, increasing.
        const at = (d: number) => clamp01(0.5 + d / 2);
        const stops: [number, number][] = [
          [at(-p - sw), 0],
          [at(-p), 1],
          [at(-p + sw), 0],
          [at(p - sw), 0],
          [at(p), 1],
          [at(p + sw), 0],
        ];
        stops.sort((a, b) => a[0] - b[0]);
        for (const [pos, a] of stops) shimmer.addColorStop(pos, css(tone, a));
        trace(1, 0);
        ctx.strokeStyle = shimmer;
        ctx.lineWidth = lw * 2.2;
        setAlpha(ctx, f, w.working * 0.85);
        ctx.stroke();
      }
    },
  };
}
