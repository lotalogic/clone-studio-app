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

import {useEffect, useRef} from 'react';
import {onAudioLevel, type AudioLevel} from '../lib/api';
import {useBackendEvent} from '../lib/hooks';
import {strings} from '../i18n';

const FLOOR = -60;
const TICKS = [-60, -48, -36, -24, -12, -6, 0];
/** Attack and release time constants of the displayed bar, in seconds. */
const ATTACK = 0.025;
const RELEASE = 0.25;
const PEAK_HOLD_MS = 1200;
const PEAK_FALL_DB_PER_SEC = 24;
const CLIP_HOLD_MS = 1500;
/** No level event for this long means the stream stopped: fall to silence. */
const STALE_MS = 250;

const toFraction = (db: number) =>
  Math.min(1, Math.max(0, (db - FLOOR) / -FLOOR));

/**
 * Horizontal VU meter fed by `audio://level`. Events arrive at ~30 Hz, so the
 * drawing goes straight to the DOM from a requestAnimationFrame loop instead
 * of through React state.
 */
export function LevelMeter({compact = false}: {compact?: boolean}) {
  const latest = useRef<AudioLevel & {at: number; clipSeen: boolean}>({
    rmsDb: FLOOR,
    peakDb: FLOOR,
    clipped: false,
    at: 0,
    clipSeen: true,
  });
  const meterRef = useRef<HTMLDivElement>(null);
  const maskRef = useRef<HTMLDivElement>(null);
  const peakRef = useRef<HTMLDivElement>(null);
  const clipRef = useRef<HTMLSpanElement>(null);

  useBackendEvent(onAudioLevel, (l) => {
    latest.current = {...l, at: performance.now(), clipSeen: !l.clipped};
  });

  useEffect(() => {
    let frame = 0;
    let last = performance.now();
    let shown = FLOOR;
    let hold = FLOOR;
    let holdAt = 0;
    let clipUntil = 0;
    let ariaAt = 0;

    const draw = (now: number) => {
      const dt = Math.min(0.1, (now - last) / 1000);
      last = now;
      const l = latest.current;
      const fresh = now - l.at < STALE_MS;
      const rms = fresh ? l.rmsDb : FLOOR;
      const peak = fresh ? l.peakDb : FLOOR;

      const tau = rms > shown ? ATTACK : RELEASE;
      shown += (rms - shown) * (1 - Math.exp(-dt / tau));

      if (peak >= hold) {
        hold = peak;
        holdAt = now;
      } else if (now - holdAt > PEAK_HOLD_MS) {
        hold = Math.max(FLOOR, hold - PEAK_FALL_DB_PER_SEC * dt);
      }

      if (!l.clipSeen) {
        l.clipSeen = true;
        clipUntil = now + CLIP_HOLD_MS;
      }

      const frac = toFraction(shown);
      if (maskRef.current) {
        maskRef.current.style.transform = `scaleX(${1 - frac})`;
      }
      if (peakRef.current) {
        const p = toFraction(hold);
        peakRef.current.style.transform = `translateX(${p * 100}%)`;
        peakRef.current.style.opacity = hold > FLOOR + 1 ? '1' : '0';
      }
      if (clipRef.current) {
        clipRef.current.dataset.on = String(now < clipUntil);
      }
      if (meterRef.current && now - ariaAt > 500) {
        ariaAt = now;
        meterRef.current.setAttribute('aria-valuenow', String(Math.round(shown)));
      }
      frame = requestAnimationFrame(draw);
    };
    frame = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(frame);
  }, []);

  const t = strings.audio;
  return (
    <div className={compact ? 'meter meter-compact' : 'meter'}>
      <div className="meter-row">
        <div
          ref={meterRef}
          className="meter-track"
          role="meter"
          aria-label={t.meterLabel}
          aria-valuemin={FLOOR}
          aria-valuemax={0}
          aria-valuenow={FLOOR}
          aria-valuetext="dBFS">
          <div className="meter-fill" />
          <div ref={maskRef} className="meter-mask" />
          <div ref={peakRef} className="meter-peak">
            <span />
          </div>
        </div>
        <span ref={clipRef} className="meter-clip" data-on="false">
          {t.clip}
        </span>
      </div>
      {!compact && (
        <div className="meter-scale" aria-hidden="true">
          {TICKS.map((db) => (
            <span key={db} style={{left: `${toFraction(db) * 100}%`}}>
              {db}
            </span>
          ))}
        </div>
      )}
    </div>
  );
}
