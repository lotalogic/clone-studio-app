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
 * From the audio feed's bands and level to what the styles draw: smoothed
 * across neighbours and over time, normalised by a slow automatic gain,
 * bent by a perceptual curve, and never fully still while sound flows.
 * Pure, so it runs in Node for offline checks.
 */
import {clamp01} from './visual';

export const MOTION = {
  /** Time constants per band, s: rise fast, fall slower. */
  attack: 0.045,
  release: 0.3,
  /** Weight of each neighbour in the spatial blur (the band keeps 1 - 2x). */
  neighbour: 0.22,
  /** Automatic gain: the recent peak (decaying over `agcSecs`) maps to `agcTarget`. */
  agcSecs: 5,
  agcTarget: 0.92,
  /**
   * Peaks below this are noise: the gain stops growing there. Low, because
   * the feed already normalises its bands: this only evens out what is left.
   */
  agcFloor: 0.25,
  agcMaxGain: 4,
  /**
   * Bands are scaled by the envelope, keeping this share at silence: room
   * noise under the gate (which the feed's own gain lifts) stays a ripple.
   */
  bandsAtSilence: 0.18,
  /** Perceptual curve: out = in^gamma (below 1 lifts quiet sounds). */
  gamma: 0.62,
  /** While sound flows, bands do not fall under this (a slow shimmer). */
  liveFloor: 0.05,
  /**
   * Envelope from the feed's level (0..1 = dBFS -60..0): zero under `gate`,
   * full at the recent peak (decaying over `envPeakSecs`, never under
   * `gate + envSpan`), so a take at -45 dBFS still swings fully.
   */
  gate: 0.12,
  envSpan: 0.12,
  envPeakSecs: 4,
  envAttack: 0.04,
  envRelease: 0.32,
};

export class BandShaper {
  /** What the styles draw, 0..1. */
  readonly out: Float32Array;
  /** Time-smoothed blurred bands before gain and curve (for checks). */
  readonly smoothed: Float32Array;
  /** Shaped envelope 0..1. */
  env = 0;
  private blurred: Float32Array;
  private peak = MOTION.agcFloor;
  private levelPeak = MOTION.gate + MOTION.envSpan;

  constructor(readonly n: number) {
    this.out = new Float32Array(n);
    this.smoothed = new Float32Array(n);
    this.blurred = new Float32Array(n);
  }

  /**
   * One frame. `input`: the feed's bands (0..1, any length); `level` its
   * level; `gain` scales what is drawn (lower while only waiting for a voice);
   * `live`: sound is flowing; `dt` and `t` in seconds.
   */
  step(input: Float32Array, level: number, gain: number, live: boolean, dt: number, t: number) {
    const M = MOTION;
    const n = this.n;
    const m = input.length;
    const at = (i: number) => {
      if (m === 0) return 0;
      const j = m === n ? i : Math.round((i / Math.max(1, n - 1)) * (m - 1));
      const v = input[Math.max(0, Math.min(m - 1, j))];
      return Number.isFinite(v) ? clamp01(v) : 0;
    };
    for (let i = 0; i < n; i++) {
      const l = at(Math.max(0, i - 1));
      const r = at(Math.min(n - 1, i + 1));
      this.blurred[i] = at(i) * (1 - 2 * M.neighbour) + (l + r) * M.neighbour;
    }

    const step = Math.max(0, Math.min(0.1, Number.isFinite(dt) ? dt : 0));
    const ka = 1 - Math.exp(-step / M.attack);
    const kr = 1 - Math.exp(-step / M.release);
    let peak = 0;
    for (let i = 0; i < n; i++) {
      const d = this.blurred[i] - this.smoothed[i];
      this.smoothed[i] += d * (d > 0 ? ka : kr);
      peak = Math.max(peak, this.smoothed[i]);
    }
    this.peak = Math.max(peak, M.agcFloor, this.peak * Math.exp(-step / M.agcSecs));
    const g = Math.min(M.agcMaxGain, M.agcTarget / this.peak);

    const lv = Number.isFinite(level) ? clamp01(level) : 0;
    this.levelPeak = Math.max(lv, M.gate + M.envSpan, this.levelPeak * Math.exp(-step / M.envPeakSecs));
    const fromLevel = clamp01((lv - M.gate) / (this.levelPeak - M.gate));
    const target = Math.pow(fromLevel, M.gamma) * clamp01(gain);
    const ke = target > this.env ? 1 - Math.exp(-step / M.envAttack) : 1 - Math.exp(-step / M.envRelease);
    this.env += (target - this.env) * ke;

    const scale = clamp01(gain) * (M.bandsAtSilence + (1 - M.bandsAtSilence) * this.env);
    for (let i = 0; i < n; i++) {
      let v = Math.pow(clamp01(this.smoothed[i] * g), M.gamma) * scale;
      if (live) v = Math.max(v, M.liveFloor * (0.65 + 0.35 * Math.sin(t * 2.3 + i * 0.9)));
      this.out[i] = v;
    }
  }

  /** Nothing visible moves. */
  quiet() {
    return this.env < 0.01 && this.smoothed.every((v) => v < 0.01);
  }
}
