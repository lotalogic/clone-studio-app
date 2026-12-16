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
 * Speech-like spectra made up from a clock, for the demo page and for the
 * presence when the host sends no spectrum. Pure maths, no imports, so it
 * runs in Node for offline checks.
 *
 * Bands follow the contract in `src/lib/api.ts` (`SPECTRUM_BANDS` log-spaced bands
 * from `SPECTRUM_MIN_HZ` to `SPECTRUM_MAX_HZ`), values 0..1.
 */

/** Kept equal to the constants of the same name in `api.ts`. */
export const SYNTH_MIN_HZ = 80;
export const SYNTH_MAX_HZ = 8000;

/** Centre frequency of band `b` of `n`, geometric. */
export const bandCentreHz = (b: number, n: number) =>
  SYNTH_MIN_HZ * Math.pow(SYNTH_MAX_HZ / SYNTH_MIN_HZ, (b + 0.5) / n);

/** Deterministic 0..1 from an integer and a seed. */
export const hash01 = (k: number, seed = 0) => {
  let h = (k * 374761393 + seed * 668265263) | 0;
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  h ^= h >>> 16;
  return (h >>> 0) / 4294967296;
};

const gauss = (x: number) => Math.exp(-x * x);

/** Vowel formants (F1, F2, F3) in Hz, a rough neutral-voice table. */
const VOWELS: [number, number, number][] = [
  [730, 1090, 2440], // a
  [530, 1840, 2480], // e
  [270, 2290, 3010], // i
  [570, 840, 2410], // o
  [300, 870, 2240], // u
  [490, 1350, 2500], // schwa
];

export interface SynthOptions {
  /** Syllables per second. */
  rate: number;
  /** Fraction of syllables that are pauses. */
  pauses: number;
  /** Fundamental frequency, Hz. */
  f0: number;
  /** Noise floor added to every band, 0..1 (a microphone's room noise). */
  floor: number;
  seed: number;
}

export const VOICE_SYNTH: SynthOptions = {rate: 4.6, pauses: 0.14, f0: 150, floor: 0, seed: 7};
export const MIC_SYNTH: SynthOptions = {rate: 4.1, pauses: 0.22, f0: 130, floor: 0.07, seed: 3};

/**
 * One frame at time `t` (seconds): fills `out` (n bands, 0..1) and returns
 * the envelope (0..1). Syllables with a smooth rise and fall, some starting
 * with a fricative (energy in the highs), vowels with their formants, pauses.
 */
export function synthFrame(t: number, out: Float32Array, o: SynthOptions): number {
  const n = out.length;
  // A syllable clock with jitter: each syllable has its own length.
  const pos = t * o.rate;
  const k = Math.floor(pos);
  // The vowel takes 60 to 95 % of the slot; the rest is a closure.
  const stretch = 0.6 + 0.35 * hash01(k, o.seed + 1);
  const ph = Math.min(1, (pos - k) / stretch);
  const pause = hash01(k, o.seed + 2) < o.pauses || hash01(k - 1, o.seed + 2) < o.pauses * 0.3;
  const amp = pause ? 0 : 0.55 + 0.45 * hash01(k, o.seed + 3);
  const env = amp * Math.pow(Math.sin(Math.PI * ph), 1.4);
  const fricative = hash01(k, o.seed + 4) < 0.28 && ph < 0.35;
  const [f1, f2, f3] = VOWELS[Math.floor(hash01(k, o.seed + 5) * VOWELS.length)];
  // Intonation: the pitch drifts over a phrase.
  const f0 = o.f0 * (1 + 0.12 * Math.sin(t * 1.3 + o.seed));
  for (let b = 0; b < n; b++) {
    const f = bandCentreHz(b, n);
    const l = Math.log(f);
    let v =
      0.62 * gauss((l - Math.log(f0)) / 0.3) +
      0.95 * gauss((l - Math.log(f1)) / 0.24) +
      0.75 * gauss((l - Math.log(f2)) / 0.2) +
      0.42 * gauss((l - Math.log(f3)) / 0.16) +
      0.22 * (1 - b / n);
    v *= env;
    if (fricative) v += amp * 0.85 * Math.max(0, Math.min(1, (f - 2500) / 3500)) * (1 - ph / 0.35);
    // A little grain so neighbouring frames are not identical.
    v += o.floor * (0.6 + 0.8 * hash01(b + 31 * Math.floor(t * 30), o.seed + 6));
    out[b] = Math.max(0, Math.min(1, v));
  }
  return pause ? 0 : Math.max(env, fricative ? amp * 0.4 : 0);
}
