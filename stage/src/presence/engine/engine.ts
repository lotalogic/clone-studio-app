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
 * Runs the presence on a 2D canvas: the state weights, the audio shaping,
 * the theme, the chosen style (cross-faded when it changes) and the
 * animation loop (full rate while something moves, a low rate at rest,
 * stopped while hidden). No React here.
 */
import {BandShaper} from './motion';
import type {AudioSample, PresenceMode} from './simulate';
import {createStyle, drawMark} from './styles';
import {
  TAU,
  VISUAL_STATES,
  type Ctx2D,
  type Frame,
  type Palette,
  type PresenceStyle,
  type Rgb,
  type StyleId,
  type VisualState,
  type Weights,
  type WorkKind,
} from './visual';

/**
 * The sound the engine follows. `PresenceAudio` (the app's events) is one;
 * the browser stage feeds its own from WebSocket frames.
 */
export interface PresenceAudioSource {
  speakingAt(now: number): boolean;
  micLiveAt(now: number, minDb?: number): boolean;
  sampleAt(now: number, t: number, dt: number, mode: PresenceMode): AudioSample;
}

/** Drawn after the style and the mark, in the same frame (the stage's work-kind marks). */
export type PresenceOverlay = (ctx: Ctx2D, f: Frame) => void;

export const LOOP = {
  /** State cross-fade time constant, s (settles in about 3x: ~300 ms). */
  stateTau: 0.1,
  /** Style cross-fade, s. */
  styleSecs: 0.35,
  /** Frame rates: at rest, at rest with reduced motion. Active is the display's. */
  idleFps: 20,
  reducedFps: 12,
  /** Hands-free waiting with no voice: the usual resting state now, so kept cheap. */
  armedFps: 30,
  /** Breathing period at rest, s (slower under reduced motion). */
  breathSecs: 5.2,
  reducedBreathSecs: 8,
  /** Device pixel ratio cap. */
  maxDpr: 2,
  /** Bands drawn (the feed's are resampled to this). */
  bands: 24,
  /** Input gain while hands-free only waits for a voice: room noise stays small. */
  waitGain: 0.45,
  /** Microphone level (dBFS) above which a waiting stage shows a voice. */
  voiceDb: -42,
  /** Error flash: held at full for `flashHold` s, then fades with this time constant. */
  flashHold: 1.2,
  flashTau: 0.6,
  /** Working motion speed by kind (1 = thinking). */
  workSpeed: {loading: 0.6, transcribing: 0.8, thinking: 1, tool: 1.5} as Record<WorkKind, number>,
};

const FALLBACK: Palette = {
  accent: [127, 149, 255],
  ink: [236, 236, 239],
  muted: [156, 156, 165],
  danger: [255, 107, 112],
  dark: true,
};

/** A CSS colour as 0..255 RGB, through the 2D canvas' own parser. */
const parseColour = (value: string, fallback: Rgb): Rgb => {
  const ctx = document.createElement('canvas').getContext('2d');
  if (!ctx || !value) return fallback;
  ctx.fillStyle = '#000';
  ctx.fillStyle = value;
  const v = String(ctx.fillStyle);
  const hex = /^#([0-9a-f]{6})$/i.exec(v);
  if (hex) {
    const n = parseInt(hex[1], 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  }
  const rgb = /rgba?\(([\d.]+),\s*([\d.]+),\s*([\d.]+)/.exec(v);
  return rgb ? [Number(rgb[1]), Number(rgb[2]), Number(rgb[3])] : fallback;
};

const readPalette = (el: Element): Palette => {
  const s = getComputedStyle(el);
  const get = (name: string, fb: Rgb) => parseColour(s.getPropertyValue(name).trim(), fb);
  const ink = get('--text', FALLBACK.ink);
  // Light text means a dark theme.
  const dark = (0.2126 * ink[0] + 0.7152 * ink[1] + 0.0722 * ink[2]) / 255 > 0.5;
  return {
    accent: get('--accent', FALLBACK.accent),
    ink,
    muted: get('--muted', FALLBACK.muted),
    danger: get('--danger', FALLBACK.danger),
    dark,
  };
};

const feedMode = (s: VisualState): PresenceMode =>
  s === 'speaking' ? 'speaking' : s === 'listening' || s === 'armed' ? 'listening' : s === 'working' ? 'working' : 'idle';

export const newWeights = (): Weights => {
  const w = {} as Weights;
  for (const s of VISUAL_STATES) w[s] = s === 'idle' ? 1 : 0;
  return w;
};

/** Moves the weights toward `state` over `dt` s. Returns true while they move. */
export function stepWeights(w: Weights, state: VisualState, dt: number, tau = LOOP.stateTau): boolean {
  const k = 1 - Math.exp(-dt / tau);
  let moving = false;
  for (const s of VISUAL_STATES) {
    const target = s === state ? 1 : 0;
    const d = target - w[s];
    if (Math.abs(d) < 0.002) w[s] = target;
    else {
      w[s] += d * k;
      moving = true;
    }
  }
  return moving;
}

export class PresenceEngine {
  private ctx: CanvasRenderingContext2D | null;
  private style: PresenceStyle;
  /** The style being faded out, and the fade's progress 0..1. */
  private previous: PresenceStyle | null = null;
  private fade = 1;
  private state: VisualState = 'idle';
  private work: WorkKind = 'thinking';
  private weights = newWeights();
  private shaper = new BandShaper(LOOP.bands);
  private reducedBands = new Float32Array(LOOP.bands);
  private palette: Palette = FALLBACK;
  private reduced = false;
  private focused = true;
  private alertHeld = false;
  private flashAt = -1e9;
  private alert = 0;
  private view = {width: 0, height: 0};
  private dpr = 1;
  private running = false;
  private raf = 0;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private last = 0;
  private t = 0;
  private spin = 0;
  /** `Frame.hollow` of the next frame, set by the overlay that draws there. */
  hollow = 0;

  constructor(
    private canvas: HTMLCanvasElement,
    private audio: PresenceAudioSource,
    style: StyleId,
    private overlay: PresenceOverlay | null = null,
  ) {
    this.ctx = canvas.getContext('2d');
    if (!this.ctx) console.error('The presence canvas has no 2D context');
    this.style = createStyle(style);
    this.refreshTheme();
  }

  setStyle(id: StyleId) {
    if (id === this.style.id) return;
    this.previous?.destroy?.();
    this.previous = this.style;
    this.style = createStyle(id);
    this.fade = 0;
    this.wake();
  }

  setState(state: VisualState, work: WorkKind | null) {
    this.state = state;
    if (work) this.work = work;
    this.wake();
  }

  /** A held danger tint (an error that lasts), on top of `flash`. */
  setAlert(on: boolean) {
    this.alertHeld = on;
    this.wake();
  }

  /** A brief danger flash (an answer that failed). */
  flash() {
    this.flashAt = this.t;
    this.wake();
  }

  setReducedMotion(on: boolean) {
    this.reduced = on;
    this.wake();
  }

  setFocused(on: boolean) {
    this.focused = on;
    this.wake();
  }

  refreshTheme() {
    this.palette = readPalette(this.canvas);
    this.wake();
  }

  /** CSS size of the canvas; called from a ResizeObserver. */
  resize(width: number, height: number) {
    this.dpr = Math.min(LOOP.maxDpr, window.devicePixelRatio || 1);
    this.view = {width, height};
    const w = Math.max(1, Math.round(width * this.dpr));
    const h = Math.max(1, Math.round(height * this.dpr));
    if (this.canvas.width !== w) this.canvas.width = w;
    if (this.canvas.height !== h) this.canvas.height = h;
    this.wake();
  }

  start() {
    if (this.running) return;
    this.running = true;
    this.last = performance.now();
    this.schedule(true);
  }

  stop() {
    this.running = false;
    cancelAnimationFrame(this.raf);
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    this.raf = 0;
  }

  destroy() {
    this.stop();
    this.previous?.destroy?.();
    this.previous = null;
    this.style.destroy?.();
  }

  /** Something changed: draw at full rate again. */
  /** Draw again: something shown changed while the loop was at rest. */
  wake() {
    if (!this.running || this.raf) return;
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    this.raf = requestAnimationFrame(this.frame);
  }

  /** The next frame: at the display's rate, or after a delay for `fps`. */
  private schedule(fast: boolean, fps = this.reduced ? LOOP.reducedFps : LOOP.idleFps) {
    if (!this.running) return;
    if (fast) {
      this.raf = requestAnimationFrame(this.frame);
      return;
    }
    this.timer = setTimeout(() => {
      this.timer = null;
      this.raf = requestAnimationFrame(this.frame);
    }, 1000 / fps);
  }

  private frame = (now: number) => {
    this.raf = 0;
    if (!this.running) return;
    const dt = Math.min(0.1, Math.max(0, (now - this.last) / 1000));
    this.last = now;
    this.t += dt;
    if (!this.reduced) this.spin += dt;

    // The assistant's voice playing is shown whatever the phase (the
    // `speak` tool plays audio while the status says `calling-tool`). While
    // hands-free waits, the user's own voice in the microphone frames shows
    // as listening at once, before the detector confirms it (`hearing`).
    const state: VisualState = this.audio.speakingAt(now)
      ? 'speaking'
      : this.state === 'armed' && this.audio.micLiveAt(now, LOOP.voiceDb)
        ? 'listening'
        : this.state;
    const moving = stepWeights(this.weights, state, dt);
    const sample = this.audio.sampleAt(now, this.t, dt, feedMode(state));
    const gain = state === 'armed' ? LOOP.waitGain : 1;
    this.shaper.step(sample.bands, sample.level, gain, sample.live, dt, this.t);

    const since = this.t - this.flashAt;
    const flash = since < LOOP.flashHold ? 1 : Math.exp(-(since - LOOP.flashHold) / LOOP.flashTau);
    const alertTarget = Math.max(this.alertHeld ? 0.85 : 0, flash < 0.01 ? 0 : flash);
    this.alert += (alertTarget - this.alert) * (1 - Math.exp(-dt / 0.12));
    if (this.fade < 1) this.fade = Math.min(1, this.fade + dt / LOOP.styleSecs);

    if (this.view.width <= 0 || this.view.height <= 0 || !this.ctx) return;
    this.draw(this.ctx, dt);

    // Full rate while something moves; without focus, only while a voice is heard or spoken.
    const calm =
      (state === 'idle' || state === 'paused' || state === 'sleeping') &&
      !moving &&
      this.shaper.quiet() &&
      this.alert < 0.01 &&
      this.alertTarget() === 0 &&
      this.fade >= 1;
    const live = state === 'listening' || state === 'speaking' || state === 'armed';
    const waiting = state === 'armed' && !moving && this.shaper.env < 0.05 && this.fade >= 1 && this.alert < 0.01;
    if (waiting) this.schedule(false, this.reduced ? LOOP.reducedFps : LOOP.armedFps);
    else this.schedule(!calm && (this.focused || live));
  };

  private alertTarget() {
    return this.alertHeld || this.t - this.flashAt < LOOP.flashHold + 3 * LOOP.flashTau ? 1 : 0;
  }

  private draw(ctx: CanvasRenderingContext2D, dt: number) {
    const {width, height} = this.view;
    const breathSecs = this.reduced ? LOOP.reducedBreathSecs : LOOP.breathSecs;
    let bands = this.shaper.out;
    if (this.reduced) {
      // A gentle level-only pulse: every band at the envelope.
      this.reducedBands.fill(this.shaper.env * 0.6);
      bands = this.reducedBands;
    }
    const f: Frame = {
      w: width,
      h: height,
      t: this.t,
      dt,
      spin: this.spin,
      weights: this.weights,
      workSpeed: LOOP.workSpeed[this.work],
      bands,
      env: this.shaper.env,
      breath: 0.5 - 0.5 * Math.cos((TAU * this.t) / breathSecs),
      alert: this.alert,
      palette: this.palette,
      reduced: this.reduced,
      opacity: 1,
      hollow: this.hollow,
    };
    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);
    // Light adds up on a dark background (a glow); on a light one it is laid over.
    ctx.globalCompositeOperation = this.palette.dark ? 'lighter' : 'source-over';
    const k = this.fade * this.fade * (3 - 2 * this.fade);
    if (this.previous && k < 1) {
      ctx.save();
      this.previous.draw(ctx, {...f, opacity: 1 - k});
      ctx.restore();
    } else if (this.previous) {
      this.previous.destroy?.();
      this.previous = null;
    }
    ctx.save();
    this.style.draw(ctx, {...f, opacity: k});
    ctx.restore();
    ctx.save();
    drawMark(ctx, f);
    ctx.restore();
    if (this.overlay) {
      ctx.save();
      this.overlay(ctx, f);
      ctx.restore();
    }
    ctx.globalAlpha = 1;
    ctx.globalCompositeOperation = 'source-over';
  }
}
