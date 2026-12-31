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
 * Progress, recorder, player, range and transcript. The host records and
 * plays: these blocks show what its patches say (`state`, `elapsed`, `start`,
 * `end`) and send the user's gestures. A press shows at once as pending
 * (optimistic) and the next patch settles it; the only things computed
 * here are presentation between two patches (a running clock, a meter).
 */
import {clock, secs, t} from '../i18n';
import type {PlayerNode, ProgressNode, RangeNode, RecorderNode, TranscriptNode, TranscriptProps, TranscriptTurn} from '../protocol';
import {Keyed, arr, domId, h, num, setAttr, setText, show, str} from './dom';
import {hasIcon, icon} from './icons';
import {copyText} from './layout';
import {renderMarkdown} from './markdown';
import type {Block, BlockContext} from './types';

/** A press waits this long for the host's patch before the button comes back. */
const PENDING_MS = 2500;
/**
 * A player's press waits longer: the host loads the clip before it plays,
 * and only the host says when it plays and when it ended.
 */
export const PLAYER_PENDING_MS = 8000;

/** Runs `tick` on animation frames while `on`, stopped when the page is hidden. */
class Ticker {
  private raf = 0;
  private on = false;
  constructor(private tick: (now: number) => void) {}
  set(on: boolean) {
    this.on = on;
    if (on && !this.raf) this.raf = requestAnimationFrame(this.frame);
  }
  private frame = (now: number) => {
    this.raf = 0;
    if (!this.on) return;
    if (!document.hidden) this.tick(now);
    this.raf = requestAnimationFrame(this.frame);
  };
  stop() {
    this.on = false;
    cancelAnimationFrame(this.raf);
    this.raf = 0;
  }
}

// ------------------------------------------------------------ progress

export function progress(node: ProgressNode, ctx: BlockContext): Block<ProgressNode> {
  const label = h('span', {class: 'b-progress-label', id: domId('progress')});
  const fill = h('span', {class: 'b-progress-fill'});
  const bar = h('div', {class: 'b-progress-bar', role: 'progressbar', 'aria-labelledby': label.id}, fill);
  const pct = h('span', {class: 'b-progress-pct', 'aria-hidden': 'true'});
  const cancel = h('button', {type: 'button', class: 'btn small tone-secondary'}, t().cancel);
  const background = h('button', {type: 'button', class: 'btn small tone-secondary'});
  const detail = h('span', {class: 'b-progress-detail'});
  const actions = h('div', {class: 'b-progress-actions'}, background, cancel);
  const el = h('div', {class: 'b-progress'}, h('div', {class: 'b-progress-head'}, label, pct), bar, detail, actions);
  let current = node;
  cancel.addEventListener('click', () => ctx.emit(current.id, 'dismiss'));
  background.addEventListener('click', () => ctx.emit(current.id, 'press', 'background'));
  const update = (n: ProgressNode) => {
    current = n;
    const p = n.props ?? {};
    setText(label, str(p.label));
    const f = typeof p.fraction === 'number' && Number.isFinite(p.fraction) ? Math.max(0, Math.min(1, p.fraction)) : null;
    el.classList.toggle('is-indeterminate', f === null);
    fill.style.transform = f === null ? '' : `scaleX(${f})`;
    setAttr(bar, 'aria-valuemin', f === null ? null : 0);
    setAttr(bar, 'aria-valuemax', f === null ? null : 100);
    setAttr(bar, 'aria-valuenow', f === null ? null : Math.round(f * 100));
    // Rounded down: never "100 %" before the last byte.
    setText(pct, f === null ? '' : `${Math.floor(f * 100)} %`);
    setText(detail, str(p.detail));
    show(detail, !!p.detail);
    setAttr(detail, 'title', p.detail ? str(p.detail) : null);
    show(cancel, !!p.cancellable);
    setText(background, str(p.background));
    show(background, !!p.background);
    show(actions, !!p.cancellable || !!p.background);
  };
  update(node);
  return {el, update};
}

// ------------------------------------------------------------ recorder

const METER_BARS = 28;

export function recorder(node: RecorderNode, ctx: BlockContext): Block<RecorderNode> {
  const script = h('p', {class: 'b-recorder-caption'});
  const btn = h('button', {type: 'button', class: 'b-record-btn'}, h('span', {class: 'b-record-dot', 'aria-hidden': 'true'}));
  const btnLabel = h('span', {class: 'b-record-label'});
  const meter = h('div', {class: 'b-meter', 'aria-hidden': 'true'});
  const bars: HTMLElement[] = [];
  for (let i = 0; i < METER_BARS; i++) {
    const b = h('span', {class: 'b-meter-bar'});
    bars.push(b);
    meter.append(b);
  }
  const time = h('span', {class: 'b-recorder-time', role: 'timer', 'aria-live': 'off'});
  const el = h(
    'div',
    {class: 'b-recorder'},
    script,
    h('div', {class: 'b-recorder-main'}, h('div', {class: 'b-record-wrap'}, btn, btnLabel), h('div', {class: 'b-recorder-side'}, meter, time)),
  );
  let current = node;
  let pending: {want: 'start' | 'stop'; at: number} | null = null;
  /** performance.now() when the shown `elapsed` was last set by a patch. */
  let elapsedAt = performance.now();
  const history = new Float32Array(METER_BARS);
  let lastShift = 0;

  const state = () => current.props?.state ?? 'idle';
  const ticker = new Ticker((now) => {
    const p = current.props;
    if (!p) return;
    if (pending && now - pending.at > PENDING_MS) {
      pending = null;
      paint();
    }
    if (state() === 'recording') {
      const shown = Math.min(num(p.maxSecs, 30), num(p.elapsed, 0) + (now - elapsedAt) / 1000);
      setText(time, `${clock(shown)} / ${clock(num(p.maxSecs, 30))}`);
      // A scrolling level history: the newest on the right.
      if (now - lastShift > 50) {
        lastShift = now;
        history.copyWithin(0, 1);
        history[METER_BARS - 1] = ctx.audio.levelOf('mic', now);
        for (let i = 0; i < METER_BARS; i++) bars[i].style.transform = `scaleY(${0.06 + 0.94 * Math.pow(history[i], 1.4)})`;
      }
    }
  });

  btn.addEventListener('click', () => {
    if (pending) return;
    const want = state() === 'recording' ? 'stop' : 'start';
    pending = {want, at: performance.now()};
    paint();
    ctx.emit(current.id, 'record', want);
  });

  const paint = () => {
    const s = state();
    const shownState = pending ? (pending.want === 'start' ? 'recording' : 'done') : s;
    el.dataset.state = shownState;
    el.classList.toggle('is-pending', !!pending);
    setAttr(btn, 'aria-busy', pending ? 'true' : null);
    const label = shownState === 'recording' ? t().stop : s === 'done' ? t().recordAgain : t().record;
    setAttr(btn, 'aria-label', label);
    setText(btnLabel, label);
    setAttr(btn, 'aria-pressed', shownState === 'recording' ? 'true' : 'false');
  };

  const update = (n: RecorderNode) => {
    const prevState = current.props?.state;
    const prevElapsed = current.props?.elapsed;
    current = n;
    const p = n.props ?? {maxSecs: 30, state: 'idle'};
    // The host's answer settles a pending press.
    if (pending && p.state !== prevState) pending = null;
    if (p.elapsed !== prevElapsed || p.state !== prevState) elapsedAt = performance.now();
    setText(script, str(p.label));
    show(script, !!p.label);
    if (p.state !== 'recording') {
      setText(time, p.state === 'done' ? clock(num(p.elapsed, 0)) : `0:00 / ${clock(num(p.maxSecs, 30))}`);
      if (p.state === 'idle') {
        history.fill(0);
        for (const b of bars) b.style.transform = 'scaleY(0.06)';
      }
    }
    ticker.set(p.state === 'recording' || !!pending);
    paint();
  };
  update(node);
  return {el, update, destroy: () => ticker.stop()};
}

// ------------------------------------------------------------ player

type PlayerWant = 'start' | 'stop' | 'pause' | 'resume';

/** Whole seconds as `m:ss`, or `h:mm:ss` from an hour. */
export function playerClock(whole: number): string {
  const s = Math.max(0, Math.floor(whole));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, '0');
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

/**
 * The two labels over a player's slider: the time played, and the time
 * left as a negative. Both count whole seconds of one total (the length
 * rounded), so they always add up to it: `0:00` and `-0:30` at the start,
 * `0:30` and `-0:00` at the end.
 */
export function playerTimes(pos: number, duration: number): {elapsed: string; remaining: string} {
  const total = Math.max(0, Math.round(Number.isFinite(duration) ? duration : 0));
  const e = Math.min(total, Math.max(0, Math.floor(Number.isFinite(pos) ? pos : 0)));
  return {elapsed: playerClock(e), remaining: `-${playerClock(total - e)}`};
}

/** The seconds under a pointer at `x` over a track from `left`, `width` wide. */
export function seekFromPointer(x: number, left: number, width: number, duration: number): number {
  if (!(duration > 0)) return 0;
  const f = Math.max(0, Math.min(1, (x - left) / Math.max(1, width)));
  return f * duration;
}

/**
 * Where a key moves a player's slider from `pos`: arrows by a second
 * (five with Shift), Page keys by ten, Home and End to the edges; `null`
 * for any other key.
 */
export function seekByKey(key: string, shift: boolean, pos: number, duration: number): number | null {
  const step = shift ? 5 : 1;
  const to: Record<string, number> = {
    ArrowLeft: pos - step,
    ArrowDown: pos - step,
    ArrowRight: pos + step,
    ArrowUp: pos + step,
    PageDown: pos - 10,
    PageUp: pos + 10,
    Home: 0,
    End: duration,
  };
  if (!(key in to)) return null;
  return Math.max(0, Math.min(duration, to[key]));
}

/**
 * One primary control toggling play and pause, a small stop shown while
 * playing or paused, and a slider with the time played on its left and the
 * time left on its right. The host owns the state (`idle`, `playing`,
 * `paused`) and the position (`elapsed`, on its clock); the page runs the
 * position between two patches. A drag or the keys show where they point
 * at once; the host is asked once, when the gesture ends (`seek`), and the
 * page shows that place until the host's patch confirms it.
 */
export function player(node: PlayerNode, ctx: BlockContext): Block<PlayerNode> {
  const btn = h('button', {type: 'button', class: 'b-play-btn'}, h('span', {class: 'b-play-icon', 'aria-hidden': 'true'}));
  const stopBtn = h('button', {type: 'button', class: 'b-player-stop'}, h('span', {class: 'b-player-stop-icon', 'aria-hidden': 'true'}));
  const label = h('span', {class: 'b-player-label', id: domId('player'), dir: 'auto'});
  const fill = h('span', {class: 'b-player-fill'});
  const thumb = h('span', {class: 'b-player-thumb', 'aria-hidden': 'true'});
  const track = h('span', {class: 'b-player-track'}, fill, thumb);
  const slider = h('span', {class: 'b-player-slider', role: 'slider', tabindex: 0, dir: 'ltr', 'aria-valuemin': 0}, track);
  const elapsedEl = h('span', {class: 'b-player-elapsed'});
  const remainingEl = h('span', {class: 'b-player-remaining'});
  const times = h('span', {class: 'b-player-times', dir: 'ltr', 'aria-hidden': 'true'}, elapsedEl, remainingEl);
  const el = h('div', {class: 'b-player'}, btn, h('span', {class: 'b-player-body'}, label, times, slider), stopBtn);
  let current = node;
  let pending: {want: PlayerWant; at: number} | null = null;
  /** performance.now() at which the clip was at 0 s, while it plays. */
  let playingSince = 0;
  /** The place a drag or the keys point at, while the gesture runs. */
  let scrub: number | null = null;
  let dragging = false;
  /** A seek asked of the host: shown from `at` until its patch comes. */
  let sought: {secs: number; at: number} | null = null;

  const state = (): 'idle' | 'playing' | 'paused' => {
    const s = current.props?.state;
    return s === 'playing' || s === 'paused' ? s : 'idle';
  };
  /** What the user sees now: a press shows at once. */
  const shown = (): 'idle' | 'playing' | 'paused' => {
    if (!pending) return state();
    if (pending.want === 'stop') return 'idle';
    if (pending.want === 'pause') return 'paused';
    return 'playing';
  };
  const duration = () => num(current.props?.durationSecs, 0);
  const position = (now: number): number => {
    const d = duration();
    if (scrub !== null) return scrub;
    if (sought) return shown() === 'playing' ? Math.min(d, sought.secs + (now - sought.at) / 1000) : sought.secs;
    const s = state();
    if (s === 'playing') return Math.min(d, Math.max(0, (now - playingSince) / 1000));
    if (s === 'paused') return Math.min(d, num(current.props?.elapsed, 0));
    return 0;
  };
  const showPos = (pos: number) => {
    const d = duration();
    const f = d > 0 ? Math.max(0, Math.min(1, pos / d)) : 0;
    fill.style.transform = `scaleX(${f})`;
    thumb.style.left = `${f * 100}%`;
    const tm = playerTimes(pos, d);
    setText(elapsedEl, tm.elapsed);
    setText(remainingEl, d > 0 ? tm.remaining : '');
    setAttr(slider, 'aria-valuemax', Math.round(d * 10) / 10);
    setAttr(slider, 'aria-valuenow', Math.round(Math.max(0, Math.min(d, pos)) * 10) / 10);
    setAttr(slider, 'aria-valuetext', d > 0 ? `${tm.elapsed} / ${playerClock(Math.round(d))}` : tm.elapsed);
  };

  const ticker = new Ticker((now) => {
    if (pending && now - pending.at > PLAYER_PENDING_MS) {
      pending = null;
      paint();
    }
    if (sought && now - sought.at > PLAYER_PENDING_MS) sought = null;
    // The bar only: the state stays `playing` until the host's `idle`.
    showPos(position(now));
    ticker.set(running());
  });
  const running = () => state() === 'playing' || !!pending || !!sought || scrub !== null;

  const press = (want: PlayerWant) => {
    // While a start waits for the host (a long note is decoded first),
    // Pause and Stop both cancel it: nothing sounds yet to pause, and the
    // host stops the playback as soon as it begins.
    if (pending?.want === 'start' && (want === 'pause' || want === 'stop')) want = 'stop';
    // A press waiting for the host's answer holds the others back (a
    // double click is one press), but never Stop: it must act at once.
    else if (pending && (want !== 'stop' || pending.want === 'stop')) return;
    pending = {want, at: performance.now()};
    paint();
    ticker.set(true);
    ctx.emit(current.id, 'play', want);
  };
  btn.addEventListener('click', () => {
    // What the button shows: a start still on its way shows Pause.
    const s = shown();
    press(s === 'playing' ? 'pause' : s === 'paused' ? 'resume' : 'start');
  });
  stopBtn.addEventListener('click', () => {
    if (shown() !== 'idle') press('stop');
  });

  // ---- seeking
  const canSeek = () => duration() > 0;
  const commit = () => {
    if (scrub === null) return;
    const secs = Math.round(scrub * 100) / 100;
    scrub = null;
    const now = performance.now();
    sought = {secs, at: now};
    // An idle player starts from there: shown playing at once, as a press.
    if (state() === 'idle' && !pending) pending = {want: 'start', at: now};
    ctx.emit(current.id, 'seek', secs);
    paint();
    showPos(position(now));
    ticker.set(true);
  };
  const scrubTo = (secs: number) => {
    scrub = secs;
    showPos(secs);
    ticker.set(true);
  };
  slider.addEventListener('pointerdown', (e) => {
    if (!canSeek() || (e.pointerType === 'mouse' && e.button !== 0)) return;
    dragging = true;
    slider.focus();
    slider.setPointerCapture?.(e.pointerId);
    const r = track.getBoundingClientRect();
    scrubTo(seekFromPointer(e.clientX, r.left, r.width, duration()));
    e.preventDefault();
  });
  slider.addEventListener('pointermove', (e) => {
    if (!dragging) return;
    const r = track.getBoundingClientRect();
    scrubTo(seekFromPointer(e.clientX, r.left, r.width, duration()));
  });
  slider.addEventListener('pointerup', () => {
    if (!dragging) return;
    dragging = false;
    commit();
  });
  slider.addEventListener('pointercancel', () => {
    // Taken away (a scroll, the system): nothing moves.
    dragging = false;
    scrub = null;
    showPos(position(performance.now()));
  });
  slider.addEventListener('keydown', (e) => {
    if (!canSeek()) return;
    const from = scrub ?? position(performance.now());
    const to = seekByKey(e.key, e.shiftKey, from, duration());
    if (to === null) return;
    e.preventDefault();
    scrubTo(to);
  });
  // One seek per key gesture: a held key moves what is shown, the host
  // hears where it ended.
  slider.addEventListener('keyup', () => {
    if (!dragging) commit();
  });
  slider.addEventListener('blur', () => {
    if (!dragging) commit();
  });

  const paint = () => {
    const s = shown();
    el.dataset.state = s;
    el.classList.toggle('is-pending', !!pending);
    const name = str(current.props?.label);
    const verb = s === 'playing' ? t().pausePlaying : s === 'paused' ? t().resumePlaying : t().play;
    setAttr(btn, 'aria-label', name ? `${verb}, ${name}` : verb);
    setAttr(btn, 'aria-pressed', s === 'playing' ? 'true' : 'false');
    const stopName = t().stopPlaying;
    setAttr(stopBtn, 'aria-label', name ? `${stopName}, ${name}` : stopName);
    setAttr(stopBtn, 'title', stopName);
    show(stopBtn, s !== 'idle');
    const where = t().playerPosition;
    setAttr(slider, 'aria-label', name ? `${where}, ${name}` : where);
    setAttr(slider, 'aria-disabled', canSeek() ? null : 'true');
    setAttr(slider, 'tabindex', canSeek() ? 0 : -1);
  };

  const update = (n: PlayerNode) => {
    const prev = current.props?.state;
    const prevElapsed = current.props?.elapsed;
    current = n;
    const p = n.props ?? {clip: '', state: 'idle'};
    if (pending && p.state !== prev) pending = null;
    // The host's word on the place (a new state or a new `elapsed`)
    // settles a seek the page showed.
    if (sought && (p.state !== prev || p.elapsed !== prevElapsed)) sought = null;
    // Anchored on the host's clock: `elapsed` seconds had played when the
    // patch was sent (a scene shown again mid-clip keeps its place).
    if (p.state === 'playing' && (prev !== 'playing' || p.elapsed !== prevElapsed)) {
      playingSince = performance.now() - num(p.elapsed, 0) * 1000;
    }
    setText(label, str(p.label));
    show(label, !!p.label);
    paint();
    showPos(position(performance.now()));
    ticker.set(running());
  };
  update(node);
  return {el, update, destroy: () => ticker.stop()};
}

// ------------------------------------------------------------ range

/**
 * Two handles over a timeline, each a keyboard slider (arrows: 0.1 s,
 * Shift: 1 s, Page keys: 5 s). The span stays within `minSecs..maxSecs`:
 * moving one handle past the limit pushes the other. `range` is sent when
 * a gesture ends (pointer up, key up), not on every step.
 */
export function clampRange(
  start: number,
  end: number,
  moved: 'start' | 'end',
  o: {durationSecs: number; minSecs: number; maxSecs: number},
): {start: number; end: number} {
  const d = Math.max(0, o.durationSecs);
  const min = Math.max(0, Math.min(o.minSecs, d));
  const max = Math.max(min, Math.min(o.maxSecs > 0 ? o.maxSecs : d, d));
  let s = Math.max(0, Math.min(d, start));
  let e = Math.max(0, Math.min(d, end));
  if (moved === 'start') {
    s = Math.min(s, d - min);
    if (e - s < min) e = s + min;
    if (e - s > max) e = s + max;
  } else {
    e = Math.max(e, min);
    if (e - s < min) s = e - min;
    if (e - s > max) s = e - max;
  }
  const r = (x: number) => Math.round(x * 10) / 10;
  return {start: r(Math.max(0, s)), end: r(Math.min(d, e))};
}

export function range(node: RangeNode, ctx: BlockContext): Block<RangeNode> {
  const sel = h('span', {class: 'b-range-sel'});
  const hs = h('span', {class: 'b-range-handle', role: 'slider', tabindex: 0});
  const he = h('span', {class: 'b-range-handle', role: 'slider', tabindex: 0});
  const trackEl = h('div', {class: 'b-range-track'}, sel, hs, he);
  const vStart = h('span', {class: 'b-range-value'});
  const vEnd = h('span', {class: 'b-range-value'});
  const vLen = h('span', {class: 'b-range-value'});
  const lStart = h('span', {class: 'b-range-name'});
  const lEnd = h('span', {class: 'b-range-name'});
  const lLen = h('span', {class: 'b-range-name'});
  const facts = h(
    'div',
    {class: 'b-range-facts'},
    h('span', {}, lStart, vStart),
    h('span', {}, lLen, vLen),
    h('span', {}, lEnd, vEnd),
  );
  const label = h('p', {class: 'b-range-label'});
  const play = h('button', {type: 'button', class: 'btn small tone-secondary b-range-play'});
  // A long clip: the track shows a window around the selection, the overview where it is.
  const ovSel = h('span', {class: 'b-range-ov-sel'});
  const ovWin = h('span', {class: 'b-range-ov-win'});
  const overview = h('div', {class: 'b-range-ov', 'aria-hidden': 'true'}, ovWin, ovSel);
  const from = h('span', {class: 'b-range-edge'});
  const to = h('span', {class: 'b-range-edge'});
  const edges = h('div', {class: 'b-range-edges', 'aria-hidden': 'true'}, from, to);
  const el = h('div', {class: 'b-range'}, label, overview, trackEl, edges, facts, play);
  let view = {from: 0, to: 0};
  let current = node;
  // The range has no playing state: the button shows Stop for the selection's length.
  let playingUntil = 0;
  let playTimer: ReturnType<typeof setTimeout> | null = null;
  const paintPlay = () => {
    const on = performance.now() < playingUntil;
    setText(play, on ? t().stopPlaying : t().listenSelection);
    setAttr(play, 'aria-pressed', on ? 'true' : 'false');
  };
  play.addEventListener('click', () => {
    const on = performance.now() < playingUntil;
    if (playTimer) clearTimeout(playTimer);
    playTimer = null;
    if (on) {
      playingUntil = 0;
      ctx.emit(current.id, 'play', 'stop');
    } else {
      const ms = Math.max(0.5, cur.end - cur.start) * 1000 + 300;
      playingUntil = performance.now() + ms;
      playTimer = setTimeout(paintPlay, ms);
      ctx.emit(current.id, 'play', 'start');
    }
    paintPlay();
  });
  let cur = {start: 0, end: 0};
  let lastProps = {start: NaN, end: NaN};
  let dragging: 'start' | 'end' | null = null;
  let dirty = false;

  const opts = () => {
    const p = current.props;
    return {durationSecs: num(p?.durationSecs, 0), minSecs: num(p?.minSecs, 0), maxSecs: num(p?.maxSecs, 0)};
  };

  /** The seconds the track shows: the whole clip, or a window around the selection when it is long. */
  const reframe = () => {
    const o = opts();
    const d = o.durationSecs;
    const span = Math.max(30, 3 * (o.maxSecs || cur.end - cur.start));
    if (d <= span * 1.5) {
      view = {from: 0, to: d};
      return;
    }
    const mid = (cur.start + cur.end) / 2;
    const f = Math.max(0, Math.min(d - span, mid - span / 2));
    view = {from: f, to: f + span};
  };

  const paint = () => {
    const d = opts().durationSecs || 1;
    const w = Math.max(0.001, view.to - view.from);
    const pos = (x: number) => Math.max(0, Math.min(100, ((x - view.from) / w) * 100));
    const a = pos(cur.start);
    const b = pos(cur.end);
    const zoomed = view.to - view.from < d - 0.001;
    show(overview, zoomed);
    show(edges, zoomed);
    if (zoomed) {
      ovWin.style.left = `${(view.from / d) * 100}%`;
      ovWin.style.width = `${(w / d) * 100}%`;
      ovSel.style.left = `${(cur.start / d) * 100}%`;
      ovSel.style.width = `${Math.max(0.4, ((cur.end - cur.start) / d) * 100)}%`;
      setText(from, clock(view.from));
      setText(to, clock(view.to));
    }
    hs.style.left = `${a}%`;
    he.style.left = `${b}%`;
    sel.style.left = `${a}%`;
    sel.style.width = `${Math.max(0, b - a)}%`;
    setText(vStart, secs(cur.start));
    setText(vEnd, secs(cur.end));
    setText(vLen, secs(cur.end - cur.start));
    setAttr(hs, 'aria-valuemin', 0);
    setAttr(hs, 'aria-valuemax', opts().durationSecs);
    setAttr(hs, 'aria-valuenow', cur.start);
    setAttr(hs, 'aria-valuetext', secs(cur.start));
    setAttr(he, 'aria-valuemin', 0);
    setAttr(he, 'aria-valuemax', opts().durationSecs);
    setAttr(he, 'aria-valuenow', cur.end);
    setAttr(he, 'aria-valuetext', secs(cur.end));
  };

  const move = (which: 'start' | 'end', value: number) => {
    const next = clampRange(which === 'start' ? value : cur.start, which === 'end' ? value : cur.end, which, opts());
    if (next.start !== cur.start || next.end !== cur.end) {
      cur = next;
      dirty = true;
      paint();
    }
  };

  const commit = () => {
    // The window follows the selection once a gesture ends, never under the pointer.
    if (!dragging) {
      const before = view;
      reframe();
      if (before.from !== view.from || before.to !== view.to) paint();
    }
    if (!dirty) return;
    dirty = false;
    ctx.emit(current.id, 'range', {start: cur.start, end: cur.end});
  };

  const fromPointer = (x: number) => {
    const r = trackEl.getBoundingClientRect();
    return view.from + Math.max(0, Math.min(1, (x - r.left) / Math.max(1, r.width))) * (view.to - view.from);
  };

  trackEl.addEventListener('pointerdown', (e) => {
    const v = fromPointer(e.clientX);
    // The nearer handle follows the pointer.
    dragging = Math.abs(v - cur.start) <= Math.abs(v - cur.end) ? 'start' : 'end';
    (dragging === 'start' ? hs : he).focus();
    trackEl.setPointerCapture(e.pointerId);
    move(dragging, v);
    e.preventDefault();
  });
  trackEl.addEventListener('pointermove', (e) => {
    if (dragging) move(dragging, fromPointer(e.clientX));
  });
  const end = () => {
    if (!dragging) return;
    dragging = null;
    commit();
  };
  trackEl.addEventListener('pointerup', end);
  trackEl.addEventListener('pointercancel', end);

  const keys = (which: 'start' | 'end') => (e: KeyboardEvent) => {
    const step = e.shiftKey ? 1 : 0.1;
    const v = which === 'start' ? cur.start : cur.end;
    const d = opts().durationSecs;
    const to: Record<string, number> = {
      ArrowLeft: v - step,
      ArrowDown: v - step,
      ArrowRight: v + step,
      ArrowUp: v + step,
      PageDown: v - 5,
      PageUp: v + 5,
      Home: 0,
      End: d,
    };
    if (!(e.key in to)) return;
    e.preventDefault();
    move(which, to[e.key]);
  };
  hs.addEventListener('keydown', keys('start'));
  he.addEventListener('keydown', keys('end'));
  hs.addEventListener('keyup', commit);
  he.addEventListener('keyup', commit);
  hs.addEventListener('blur', commit);
  he.addEventListener('blur', commit);

  const update = (n: RangeNode) => {
    current = n;
    const p = n.props ?? {durationSecs: 0, start: 0, end: 0, minSecs: 0, maxSecs: 0};
    setText(lStart, t().rangeStart);
    setText(lEnd, t().rangeEnd);
    setText(lLen, t().rangeLength);
    setAttr(hs, 'aria-label', t().rangeStart);
    setAttr(he, 'aria-label', t().rangeEnd);
    setText(label, str(p.label));
    show(label, !!p.label);
    show(play, !!p.source);
    paintPlay();
    // The host's values win unless the user is in the middle of a gesture.
    if ((p.start !== lastProps.start || p.end !== lastProps.end) && !dragging) {
      lastProps = {start: p.start, end: p.end};
      cur = {start: num(p.start, 0), end: num(p.end, 0)};
      dirty = false;
      reframe();
    }
    paint();
  };
  update(node);
  return {
    el,
    update,
    destroy: () => {
      if (playTimer) clearTimeout(playTimer);
    },
  };
}

// ------------------------------------------------------------ transcript

export function transcript(node: TranscriptNode): Block<TranscriptNode> {
  const ol = h('ol', {class: 'b-transcript-turns'});
  // The chat's header (`ask_brain`): who answers, its icon, its model.
  const headIcon = h('span', {class: 'b-chat-icon', 'aria-hidden': 'true'});
  const headName = h('span', {class: 'b-chat-name'});
  const headModel = h('span', {class: 'b-chat-model'});
  const head = h('div', {class: 'b-chat-head', hidden: true}, headIcon, h('span', {class: 'b-chat-who'}, headName, headModel));
  const el = h('div', {class: 'b-transcript', role: 'log', 'aria-live': 'off'}, head, ol);
  type TurnEl = HTMLLIElement & {who: HTMLElement; say: HTMLElement; md: HTMLElement; copy: HTMLButtonElement; drawn: string | null; raw: string};
  let markdown = false;
  let name = '';
  const turns = new Keyed<TranscriptTurn, TurnEl>(
    ol,
    () => {
      const li = h('li', {class: 'b-turn'}) as TurnEl;
      li.who = h('span', {class: 'b-turn-who'});
      li.say = h('p', {class: 'b-turn-text'});
      li.md = h('div', {class: 'b-turn-md', hidden: true});
      // "Copy" of an answer: the page's own button; it copies the
      // answer's text as written (its Markdown).
      li.copy = h('button', {type: 'button', class: 'b-text-copy b-turn-copy', hidden: true});
      li.drawn = null;
      li.raw = '';
      let copied = 0;
      const paint = () => {
        const label = copied ? t().copied : t().copy;
        setAttr(li.copy, 'data-label', label);
        setAttr(li.copy, 'aria-label', label);
      };
      li.copy.addEventListener('click', () => {
        void copyText(li.raw).then(
          () => {
            window.clearTimeout(copied);
            copied = window.setTimeout(() => {
              copied = 0;
              paint();
            }, 1500);
            paint();
          },
          () => {},
        );
      });
      paint();
      li.append(li.who, li.say, li.md, li.copy);
      return li;
    },
    (li, turn) => {
      const user = turn.role === 'user';
      const rich = markdown && !user;
      li.className = `b-turn role-${user ? 'user' : 'assistant'}${rich ? ' is-markdown' : ''}`;
      setText(li.who, user ? t().you : name || t().assistant);
      li.raw = str(turn.text);
      show(li.say, !rich);
      show(li.md, rich);
      li.copy.hidden = !rich;
      if (rich) {
        setText(li.say, '');
        // Parsed again only when the text changed (a patch keeps the rest).
        if (li.drawn !== li.raw) {
          li.md.replaceChildren(renderMarkdown(li.raw));
          li.drawn = li.raw;
        }
      } else {
        li.md.replaceChildren();
        li.drawn = null;
        setText(li.say, li.raw);
      }
    },
  );
  let count = 0;
  const update = (n: TranscriptNode) => {
    const p: Partial<TranscriptProps> = n.props ?? {};
    markdown = p.format === 'markdown';
    name = str(p.name);
    el.classList.toggle('is-chat', markdown);
    show(head, !!name);
    setText(headName, name);
    setText(headModel, str(p.model));
    show(headModel, !!p.model);
    headIcon.replaceChildren(hasIcon(p.icon) ? (icon(p.icon, 20) ?? '') : '');
    const atEnd = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
    const list = arr<TranscriptTurn>(p.turns);
    turns.sync(list, (_x, i) => String(i));
    if (markdown && list.length > count && count > 0) {
      // A new answer is read from its question down, not from its end.
      const last = list.length - 1;
      const at = turns.get(String(list[last].role === 'assistant' && last > 0 ? last - 1 : last));
      const top = at?.offsetTop;
      if (typeof top === 'number') el.scrollTop = Math.max(0, top - 8);
    } else if (atEnd) {
      // Follow new turns only when the reader is already at the end.
      el.scrollTop = el.scrollHeight;
    }
    count = list.length;
  };
  update(node);
  return {el, update};
}
