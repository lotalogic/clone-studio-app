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
 * What every presence style shares: the visual states, the frame handed to
 * a style, the theme's colours and the few helpers to mix them. Pure (no
 * DOM, no imports), so the styles run in Node for offline checks.
 */

/**
 * What the view shows. Each is a weight in a frame, cross-faded:
 * - `idle`: nothing happens and the microphone is not ours.
 * - `paused`: the user stopped listening (a click on the stage).
 * - `sleeping`: kept for the wake-phrase mode (microphone open only for the
 *   wake phrase): nearly dark, a faint slow pulse. Nothing maps to it yet.
 * - `armed`: hands-free waits for the user's voice: the microphone is open.
 * - `listening`: the user's voice is being heard.
 * - `working`: loading, transcribing, thinking or running a tool.
 * - `speaking`: the assistant's voice.
 */
export type VisualState = 'idle' | 'paused' | 'sleeping' | 'armed' | 'listening' | 'working' | 'speaking';

export const VISUAL_STATES: VisualState[] = ['idle', 'paused', 'sleeping', 'armed', 'listening', 'working', 'speaking'];

export type WorkKind = 'loading' | 'transcribing' | 'thinking' | 'tool';

export type Weights = Record<VisualState, number>;

/** 0..255 per channel. */
export type Rgb = readonly [number, number, number];

export interface Palette {
  accent: Rgb;
  /** The text colour. */
  ink: Rgb;
  muted: Rgb;
  danger: Rgb;
  /** A dark theme: light adds up (glow); a light one: colours are laid over. */
  dark: boolean;
}

/** The subset of the 2D context the styles use (a mock implements it in checks). */
export type Ctx2D = Pick<
  CanvasRenderingContext2D,
  | 'save'
  | 'restore'
  | 'beginPath'
  | 'closePath'
  | 'moveTo'
  | 'lineTo'
  | 'arc'
  | 'stroke'
  | 'fill'
  | 'translate'
  | 'drawImage'
  | 'scale'
  | 'globalCompositeOperation'
  | 'createRadialGradient'
  | 'createLinearGradient'
  | 'globalAlpha'
  | 'strokeStyle'
  | 'fillStyle'
  | 'lineWidth'
  | 'lineCap'
  | 'lineJoin'
>;

export interface Frame {
  /** Stage size, CSS px. */
  w: number;
  h: number;
  /** Animation clock and frame time, s. */
  t: number;
  dt: number;
  /** Clock of the indeterminate motions; frozen under reduced motion. */
  spin: number;
  weights: Weights;
  /** Speed of the working motion, 1 = thinking. */
  workSpeed: number;
  /** Shaped bands 0..1, lowest first (see `motion.ts`). */
  bands: Float32Array;
  /** Shaped envelope 0..1. */
  env: number;
  /** Slow breathing 0..1. */
  breath: number;
  /** Danger tint 0..1. */
  alert: number;
  palette: Palette;
  reduced: boolean;
  /** Multiplies every alpha (style cross-fade). */
  opacity: number;
  /**
   * 0..1: how much of the form's centre is left to a mark drawn there by
   * the overlay (the brain in use). A style with a centre of its own fades
   * it by this much.
   */
  hollow: number;
}

export type StyleId = 'ring' | 'bars' | 'wave' | 'orb' | 'prism';

export interface PresenceStyle {
  readonly id: StyleId;
  draw(ctx: Ctx2D, f: Frame): void;
  /** Releases GPU resources held by a style (e.g. WebGL2 context/program). */
  destroy?(): void;
}

// ------------------------------------------------------------ maths

export const clamp01 = (x: number) => (x < 0 ? 0 : x > 1 ? 1 : x);
export const lerp = (a: number, b: number, k: number) => a + (b - a) * k;
export const TAU = Math.PI * 2;

/** Band value at a continuous position 0..1 (smooth between bands). */
export function bandAt(bands: Float32Array, pos: number): number {
  const n = bands.length;
  if (n === 0) return 0;
  const x = clamp01(pos) * (n - 1);
  const i = Math.floor(x);
  const j = Math.min(n - 1, i + 1);
  const k = x - i;
  const s = k * k * (3 - 2 * k);
  return bands[i] + (bands[j] - bands[i]) * s;
}

/** Mean of bands [from, to) as fractions of the range. */
export function bandMean(bands: Float32Array, from: number, to: number): number {
  const n = bands.length;
  const a = Math.max(0, Math.floor(from * n));
  const b = Math.min(n, Math.max(a + 1, Math.ceil(to * n)));
  let s = 0;
  for (let i = a; i < b; i++) s += bands[i];
  return s / (b - a);
}

// ------------------------------------------------------------ colour

export const mixRgb = (a: Rgb, b: Rgb, k: number): Rgb => [
  lerp(a[0], b[0], k),
  lerp(a[1], b[1], k),
  lerp(a[2], b[2], k),
];

export const css = (c: Rgb, a = 1) =>
  `rgba(${Math.round(c[0])},${Math.round(c[1])},${Math.round(c[2])},${clamp01(a).toFixed(3)})`;

/** Rotates the hue by `deg` and scales the saturation, through HSL. */
export function shiftHue(c: Rgb, deg: number, sat = 1): Rgb {
  const r = c[0] / 255;
  const g = c[1] / 255;
  const b = c[2] / 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  const d = max - min;
  let h = 0;
  let s = 0;
  if (d > 1e-6) {
    s = d / (1 - Math.abs(2 * l - 1));
    if (max === r) h = ((g - b) / d) % 6;
    else if (max === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
    h *= 60;
  }
  h = (((h + deg) % 360) + 360) % 360;
  s = clamp01(s * sat);
  const C = (1 - Math.abs(2 * l - 1)) * s;
  const X = C * (1 - Math.abs(((h / 60) % 2) - 1));
  const m = l - C / 2;
  const [r1, g1, b1] =
    h < 60 ? [C, X, 0] : h < 120 ? [X, C, 0] : h < 180 ? [0, C, X] : h < 240 ? [0, X, C] : h < 300 ? [X, 0, C] : [C, 0, X];
  return [(r1 + m) * 255, (g1 + m) * 255, (b1 + m) * 255];
}

/** Shared colour and glow knobs: how the states are told apart by colour. */
export const COLOUR = {
  /** Listening: the text colour with this much of the accent (cool, neutral). */
  listenAccent: 0.22,
  /** Speaking: the accent's hue turned this many degrees, saturation scaled. */
  speakHue: 16,
  speakSat: 1.12,
  /** Idle and paused lean toward the muted colour. */
  idleMuted: 0.35,
  pausedMuted: 0.75,
  /** Glow strength in a light theme, relative to a dark one. */
  lightGlow: 0.45,
};

/** The colour of the frame's form: by state, then toward danger. */
export function toneOf(f: Frame): Rgb {
  const p = f.palette;
  const w = f.weights;
  const listen = mixRgb(p.ink, p.accent, COLOUR.listenAccent);
  const speak = shiftHue(p.accent, COLOUR.speakHue, COLOUR.speakSat);
  const idle = mixRgb(p.accent, p.muted, COLOUR.idleMuted);
  const rest = mixRgb(p.accent, p.muted, COLOUR.pausedMuted);
  const parts: [Rgb, number][] = [
    [idle, w.idle],
    [rest, w.paused + w.sleeping],
    [listen, w.armed + w.listening],
    [p.accent, w.working],
    [speak, w.speaking],
  ];
  let sum = 0;
  const out = [0, 0, 0];
  for (const [c, k] of parts) {
    sum += k;
    out[0] += c[0] * k;
    out[1] += c[1] * k;
    out[2] += c[2] * k;
  }
  const base: Rgb = sum > 1e-6 ? [out[0] / sum, out[1] / sum, out[2] / sum] : idle;
  return mixRgb(base, p.danger, clamp01(f.alert));
}

/** Glow multiplier for the theme. */
export const glowOf = (f: Frame) => (f.palette.dark ? 1 : COLOUR.lightGlow);

/**
 * How present the form is, 0..1: dim when paused or sleeping, so the
 * pause mark drawn over it reads first.
 */
export const presenceOf = (f: Frame) => 1 - 0.78 * f.weights.paused - 0.82 * f.weights.sleeping;

export const setAlpha = (ctx: Ctx2D, f: Frame, a: number) => {
  ctx.globalAlpha = clamp01(a * f.opacity);
};
