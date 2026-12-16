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
 * The stage's one presence: a canvas run by the app's `PresenceEngine`
 * (`./engine/`, moved from the React app, whose presence the stage replaced), fed by
 * `StageAudio`. There is a single instance; the renderer moves its element
 * to where the scene wants it (the whole page, a `presence` node, or the
 * corner), so the animation never restarts when the scene changes.
 *
 * The protocol has twelve states, the engine seven visual ones plus a work
 * kind and a danger tint. What the engine draws the same (the four working
 * kinds differ only in speed there; blocked is idle in red) gets a small
 * mark here, so that every state reads without text.
 */
import {PresenceEngine} from './engine/engine';
import {
  TAU,
  clamp01,
  css,
  setAlpha,
  toneOf,
  type Ctx2D,
  type Frame,
  type VisualState,
  type WorkKind,
} from './engine/visual';
import type {PresenceState, PresenceStyleId} from '../protocol';
import type {StageAudio} from './feed';

export interface VisualOf {
  state: VisualState;
  work: WorkKind | null;
  alert: boolean;
}

/** Protocol state to what the engine shows. Pure (checked under Node). */
export function visualOf(s: PresenceState): VisualOf {
  switch (s) {
    case 'waiting':
      return {state: 'armed', work: null, alert: false};
    case 'hearing':
      return {state: 'listening', work: null, alert: false};
    case 'transcribing':
    case 'thinking':
    case 'tool':
    case 'loading':
      return {state: 'working', work: s, alert: false};
    case 'speaking':
      return {state: 'speaking', work: null, alert: false};
    case 'sleeping':
      return {state: 'sleeping', work: null, alert: false};
    case 'paused':
    // Someone else's voice was ignored: the form dims for a moment, as when
    // paused (no text: the user's rule).
    case 'ignored':
      return {state: 'paused', work: null, alert: false};
    case 'blocked':
      return {state: 'idle', work: null, alert: true};
    default:
      return {state: 'idle', work: null, alert: false};
  }
}

/** Marks drawn by the stage, fractions of the smaller side. */
const MARKS = {
  /** Loading: dots lighting up one after the other around the form. */
  loadDots: 12,
  loadRadius: 0.36,
  loadDot: 0.009,
  loadSecs: 2.4,
  /** Transcribing: lines being written under the form. */
  lineY: 0.33,
  lineGap: 0.032,
  lineWidths: [0.2, 0.15, 0.1],
  lineSecs: 1.6,
  /** Tool: two satellites turning fast outside the form. */
  toolRadius: 0.37,
  toolDot: 0.013,
  toolSecs: 1.3,
  /** Blocked: an exclamation sign under the form. */
  blockY: 0.33,
  blockLen: 0.05,
};

type MarkKind = 'loading' | 'transcribing' | 'tool' | 'blocked';
const MARK_KINDS: MarkKind[] = ['loading', 'transcribing', 'tool', 'blocked'];

class Marks {
  private w: Record<MarkKind, number> = {loading: 0, transcribing: 0, tool: 0, blocked: 0};
  target: MarkKind | null = null;

  draw = (ctx: Ctx2D, f: Frame) => {
    for (const k of MARK_KINDS) {
      const goal = this.target === k ? 1 : 0;
      this.w[k] += (goal - this.w[k]) * (1 - Math.exp(-f.dt / 0.12));
      if (Math.abs(goal - this.w[k]) < 0.003) this.w[k] = goal;
    }
    const S = Math.min(f.w, f.h);
    const cx = f.w / 2;
    const cy = f.h / 2;
    const tone = toneOf(f);
    ctx.strokeStyle = css(tone);
    ctx.fillStyle = css(tone);
    ctx.lineCap = 'round';
    const M = MARKS;

    if (this.w.loading > 0.01) {
      const n = M.loadDots;
      const lit = f.reduced ? n * 0.5 : ((f.spin / M.loadSecs) % 1) * (n + 2);
      for (let i = 0; i < n; i++) {
        const a = -Math.PI / 2 + (TAU * i) / n;
        const on = clamp01(lit - i);
        setAlpha(ctx, f, this.w.loading * (0.18 + 0.7 * on));
        ctx.beginPath();
        ctx.arc(cx + Math.cos(a) * S * M.loadRadius, cy + Math.sin(a) * S * M.loadRadius, Math.max(1.2, S * M.loadDot), 0, TAU);
        ctx.fill();
      }
    }

    if (this.w.transcribing > 0.01) {
      ctx.lineWidth = Math.max(1.2, S * 0.008);
      const p = f.reduced ? 1 : (f.spin / M.lineSecs) % 1.25;
      M.lineWidths.forEach((lw, i) => {
        const grow = clamp01(p * M.lineWidths.length - i);
        const len = S * lw;
        const x0 = cx - (S * M.lineWidths[0]) / 2;
        const y = cy + S * (M.lineY + i * M.lineGap);
        setAlpha(ctx, f, this.w.transcribing * (0.25 + 0.6 * grow));
        ctx.beginPath();
        ctx.moveTo(x0, y);
        ctx.lineTo(x0 + Math.max(1, len * grow), y);
        ctx.stroke();
      });
    }

    if (this.w.tool > 0.01) {
      const a0 = f.reduced ? 0.6 : (TAU * f.spin) / M.toolSecs;
      for (let k = 0; k < 2; k++) {
        for (let tail = 0; tail < 5; tail++) {
          const a = a0 + k * Math.PI - tail * 0.11;
          setAlpha(ctx, f, this.w.tool * (0.85 - tail * 0.16));
          ctx.beginPath();
          ctx.arc(
            cx + Math.cos(a) * S * M.toolRadius,
            cy + Math.sin(a) * S * M.toolRadius,
            Math.max(1.2, S * M.toolDot * (1 - tail * 0.15)),
            0,
            TAU,
          );
          ctx.fill();
        }
      }
    }

    if (this.w.blocked > 0.01) {
      const y = cy + S * M.blockY;
      ctx.lineWidth = Math.max(1.5, S * 0.012);
      setAlpha(ctx, f, this.w.blocked * 0.9);
      ctx.beginPath();
      ctx.moveTo(cx, y - S * M.blockLen);
      ctx.lineTo(cx, y);
      ctx.stroke();
      ctx.beginPath();
      ctx.arc(cx, y + S * 0.03, Math.max(1.2, S * 0.008), 0, TAU);
      ctx.fill();
    }
  };
}

export class PresenceView {
  readonly el: HTMLDivElement;
  private canvas: HTMLCanvasElement;
  private engine: PresenceEngine;
  private marks = new Marks();
  private state: PresenceState = 'idle';
  private active = true;

  constructor(audio: StageAudio, style: PresenceStyleId = 'prism') {
    this.el = document.createElement('div');
    this.el.className = 'presence';
    this.el.dataset.state = 'idle';
    this.canvas = document.createElement('canvas');
    this.canvas.className = 'presence-canvas';
    this.canvas.setAttribute('aria-hidden', 'true');
    this.el.append(this.canvas);
    this.el.dataset.style = style;
    this.engine = new PresenceEngine(this.canvas, audio, style, (ctx, f) => {
      this.marks.draw(ctx, f);
    });

    const motion = window.matchMedia('(prefers-reduced-motion: reduce)');
    const scheme = window.matchMedia('(prefers-color-scheme: dark)');
    this.engine.setReducedMotion(motion.matches);
    this.engine.setFocused(document.hasFocus());
    motion.addEventListener('change', () => this.engine.setReducedMotion(motion.matches));
    // The theme's colours are read from CSS: after the browser applied them.
    scheme.addEventListener('change', () => this.refreshTheme());
    window.addEventListener('focus', () => this.engine.setFocused(true));
    window.addEventListener('blur', () => this.engine.setFocused(false));
    new ResizeObserver((entries) => {
      const r = entries[entries.length - 1].contentRect;
      this.engine.resize(r.width, r.height);
    }).observe(this.canvas);
    document.addEventListener('visibilitychange', () => this.updateRunning());
    this.updateRunning();
  }

  setState(s: PresenceState) {
    this.state = s;
    this.el.dataset.state = s;
    const v = visualOf(s);
    this.engine.setState(v.state, v.work);
    this.engine.setAlert(v.alert);
    this.marks.target = s === 'blocked' ? 'blocked' : s === 'loading' || s === 'transcribing' || s === 'tool' ? s : null;
  }

  get current() {
    return this.state;
  }

  setStyle(id: PresenceStyleId) {
    this.el.dataset.style = id;
    this.engine.setStyle(id);
  }

  /** The page's theme changed (welcome.theme, or the OS setting). */
  refreshTheme() {
    requestAnimationFrame(() => {
      this.engine.refreshTheme();
    });
  }

  setActive(on: boolean) {
    this.active = on;
    this.updateRunning();
  }

  private updateRunning() {
    if (this.active && !document.hidden) this.engine.start();
    else this.engine.stop();
  }
}
