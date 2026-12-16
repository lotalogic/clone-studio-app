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

import {useRef, useState, type KeyboardEvent, type PointerEvent} from 'react';
import {roundTenth} from '../lib/youtube';

/**
 * Clamps `[start, end]` inside `[0, duration]` while enforcing `[minSecs, maxSecs]`:
 * pushing one handle past the limit shifts the other, matching the stage's `clampRange`.
 */
function clampSelection(
  start: number,
  end: number,
  moved: 'start' | 'end',
  duration: number,
  minSecs: number,
  maxSecs: number,
): {start: number; end: number} {
  const d = Math.max(0, duration);
  const min = Math.max(0, Math.min(minSecs, d));
  const max = Math.max(min, Math.min(maxSecs > 0 ? maxSecs : d, d));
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
  return {
    start: roundTenth(Math.max(0, s)),
    end: roundTenth(Math.min(d, e)),
  };
}

/**
 * Dual-handle visual waveform/trim timeline for picking a reference range
 * (3 to 20 s) in the desktop window, sharing the stage's `b-range` design.
 * Supports pointer dragging and full keyboard nudging.
 */
export function RangeSlider({
  duration,
  start,
  end,
  minSecs,
  maxSecs,
  label,
  startLabel,
  endLabel,
  formatTime,
  onChange,
}: {
  duration: number;
  start: number;
  end: number;
  minSecs: number;
  maxSecs: number;
  label: string;
  startLabel: string;
  endLabel: string;
  formatTime: (secs: number) => string;
  onChange: (next: {start: number; end: number}) => void;
}) {
  const trackRef = useRef<HTMLDivElement>(null);
  const startRef = useRef<HTMLSpanElement>(null);
  const endRef = useRef<HTMLSpanElement>(null);
  const [dragging, setDragging] = useState<'start' | 'end' | null>(null);

  const safeDuration = Math.max(0.1, duration);
  const pct = (v: number) => Math.max(0, Math.min(100, (v / safeDuration) * 100));
  const a = pct(start);
  const b = pct(end);

  const move = (which: 'start' | 'end', value: number) => {
    const next = clampSelection(
      which === 'start' ? value : start,
      which === 'end' ? value : end,
      which,
      duration,
      minSecs,
      maxSecs,
    );
    if (next.start !== start || next.end !== end) onChange(next);
  };

  const timeAt = (clientX: number) => {
    const rect = trackRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0) return start;
    const f = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
    return f * duration;
  };

  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.pointerType === 'mouse' && e.button !== 0) return;
    const v = timeAt(e.clientX);
    const which: 'start' | 'end' = Math.abs(v - start) <= Math.abs(v - end) ? 'start' : 'end';
    setDragging(which);
    (which === 'start' ? startRef.current : endRef.current)?.focus();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    move(which, v);
    e.preventDefault();
  };

  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    if (!dragging) return;
    move(dragging, timeAt(e.clientX));
  };

  const onPointerUp = () => {
    if (dragging) setDragging(null);
  };

  const onKeyDown = (which: 'start' | 'end') => (e: KeyboardEvent<HTMLSpanElement>) => {
    const step = e.shiftKey ? 1 : 0.1;
    const cur = which === 'start' ? start : end;
    const map: Record<string, number> = {
      ArrowLeft: cur - step,
      ArrowDown: cur - step,
      ArrowRight: cur + step,
      ArrowUp: cur + step,
      PageDown: cur - 5,
      PageUp: cur + 5,
      Home: 0,
      End: duration,
    };
    if (!(e.key in map)) return;
    e.preventDefault();
    move(which, map[e.key]);
  };

  return (
    <div className="range-slider" role="group" aria-label={label} dir="ltr">
      <div
        ref={trackRef}
        className={`range-slider-track${dragging ? ' is-dragging' : ''}`}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}>
        <span
          className="range-slider-sel"
          style={{left: `${a}%`, width: `${Math.max(0, b - a)}%`}}
          aria-hidden="true"
        />
        <span
          ref={startRef}
          className="range-slider-handle"
          style={{left: `${a}%`}}
          role="slider"
          tabIndex={0}
          aria-label={startLabel}
          aria-valuemin={0}
          aria-valuemax={duration}
          aria-valuenow={start}
          aria-valuetext={formatTime(start)}
          onKeyDown={onKeyDown('start')}
        />
        <span
          ref={endRef}
          className="range-slider-handle"
          style={{left: `${b}%`}}
          role="slider"
          tabIndex={0}
          aria-label={endLabel}
          aria-valuemin={0}
          aria-valuemax={duration}
          aria-valuenow={end}
          aria-valuetext={formatTime(end)}
          onKeyDown={onKeyDown('end')}
        />
      </div>
      <div className="range-slider-edges tabular" aria-hidden="true">
        <span>{formatTime(0)}</span>
        <span>{formatTime(duration)}</span>
      </div>
    </div>
  );
}
