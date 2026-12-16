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

import {useCallback, useEffect, useRef, useState} from 'react';
import {endsPlayback, onPlaybackEnded, stopPlayback, type PlaybackId} from '../../lib/api';
import {errorMessage} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';

/** What a step can be playing: the reference, one version, a file range. */
export type PlaybackKey = string;

/**
 * Listening in the New voice steps. The backend plays one sound at a time;
 * this tracks which of the step's sounds it is (`playing`), and the fraction
 * played, derived from when playback started and the clip's length (the
 * backend reports no position). Each sound is the playback id its command
 * returned: only that playback's end ends it, so the end of a sound being
 * replaced never ends the new one. Stops on unmount and when `active` turns
 * false.
 */
export function usePlayback(active = true) {
  const [playing, setPlaying] = useState<PlaybackKey | null>(null);
  const [fraction, setFraction] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const playingRef = useRef<PlaybackKey | null>(null);
  const timing = useRef<{start: number; secs: number} | null>(null);
  /** The playback this hook started and still shows. */
  const current = useRef<PlaybackId | null>(null);

  const set = (key: PlaybackKey | null) => {
    playingRef.current = key;
    setPlaying(key);
    if (key === null) {
      current.current = null;
      timing.current = null;
      setFraction(0);
    }
  };

  useBackendEvent(onPlaybackEnded, (e) => {
    if (playingRef.current !== null && endsPlayback(e, current.current)) set(null);
  });

  // The fraction, while playing.
  useEffect(() => {
    if (playing === null) return;
    let raf = 0;
    const tick = () => {
      const t = timing.current;
      if (t && t.secs > 0) {
        setFraction(Math.min(1, (performance.now() - t.start) / 1000 / t.secs));
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [playing]);

  const stop = useCallback(() => {
    if (playingRef.current === null) return;
    stopPlayback().catch((e) => setError(errorMessage(e)));
  }, []);

  /**
   * Plays `key` with `run` (which resolves with the playback's id once the
   * sound starts) for a clip of `secs`; a second call with the same key
   * stops it instead. Starting another key cuts the current sound.
   */
  const toggle = useCallback(
    async (key: PlaybackKey, secs: number, run: () => Promise<PlaybackId>) => {
      setError(null);
      if (playingRef.current === key) {
        stop();
        return;
      }
      if (playingRef.current !== null) set(null);
      try {
        const id = await run();
        current.current = id;
        timing.current = {start: performance.now(), secs};
        playingRef.current = key;
        setPlaying(key);
      } catch (e) {
        set(null);
        setError(errorMessage(e));
      }
    },
    [stop],
  );

  useEffect(() => {
    if (!active) stop();
  }, [active, stop]);

  useEffect(
    () => () => {
      if (playingRef.current !== null) stopPlayback().catch(() => {});
    },
    [],
  );

  return {playing, fraction, error, toggle, stop, clearError: () => setError(null)};
}
