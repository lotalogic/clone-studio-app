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

import {useCallback, useEffect, useLayoutEffect, useRef, useState} from 'react';

/**
 * The official YouTube IFrame Player API, typed for what this app uses. The
 * player only shows the video so the user can find the moment to clone; the
 * audio itself is downloaded by the backend.
 */
interface YTPlayer {
  playVideo(): void;
  pauseVideo(): void;
  seekTo(seconds: number, allowSeekAhead: boolean): void;
  getCurrentTime(): number;
  getDuration(): number;
  /** -1 unstarted, 0 ended, 1 playing, 2 paused, 3 buffering, 5 cued. */
  getPlayerState(): number;
  destroy(): void;
}

interface YTNamespace {
  Player: new (
    el: HTMLElement,
    options: {
      host?: string;
      videoId: string;
      width?: string;
      height?: string;
      playerVars?: Record<string, string | number>;
      events?: {
        onReady?: () => void;
        onError?: (e: {data: number}) => void;
        onStateChange?: (e: {data: number}) => void;
      };
    },
  ) => YTPlayer;
}

declare global {
  interface Window {
    YT?: YTNamespace;
    onYouTubeIframeAPIReady?: () => void;
  }
}

const API_URL = 'https://www.youtube.com/iframe_api';
/** The API script, then the player, then the video page: all over the network. */
const LOAD_TIMEOUT_MS = 15_000;
export const PLAYING = 1;
export const PAUSED = 2;

let apiPromise: Promise<YTNamespace> | null = null;
let apiScript: HTMLScriptElement | null = null;

function loadApi(): Promise<YTNamespace> {
  if (window.YT?.Player) return Promise.resolve(window.YT);
  if (apiPromise) return apiPromise;
  apiPromise = new Promise<YTNamespace>((resolve, reject) => {
    const previous = window.onYouTubeIframeAPIReady;
    window.onYouTubeIframeAPIReady = () => {
      previous?.();
      if (window.YT?.Player) resolve(window.YT);
      else reject(new Error('YouTube API loaded without a player'));
    };
    const script = document.createElement('script');
    script.src = API_URL;
    script.async = true;
    script.onerror = () => {
      forgetApi();
      reject(new Error('Could not load the YouTube API'));
    };
    apiScript = script;
    document.head.append(script);
  });
  return apiPromise;
}

/** Lets the next attempt start from scratch (after an error or a timeout). */
function forgetApi() {
  if (window.YT?.Player) return;
  apiScript?.remove();
  apiScript = null;
  apiPromise = null;
}

export type PlayerFailure =
  | 'offline'
  /** 101/150: the owner forbids embedding; 153: YouTube wants a referrer. */
  | 'embed'
  /** 100: private, removed or never existed. */
  | 'not-found'
  | 'timeout'
  | 'failed';

export type PlayerStatus =
  | {kind: 'idle'}
  | {kind: 'loading'}
  | {kind: 'ready'}
  | {kind: 'unavailable'; reason: PlayerFailure; code: number | null};

const reasonFor = (code: number): PlayerFailure =>
  code === 101 || code === 150 || code === 153 ? 'embed' : code === 100 ? 'not-found' : 'failed';

/**
 * Embeds a YouTube player in the element given to `hostRef` for `videoId`,
 * starting at `startSecs`. The player is rebuilt when the video changes or on
 * `retry`, and destroyed on unmount. While `active` is false it is paused.
 */
export function useYouTubePlayer({
  videoId,
  startSecs,
  active,
  title,
}: {
  videoId: string | null;
  startSecs: number;
  active: boolean;
  /** Accessible name of the iframe. */
  title: string;
}) {
  const hostRef = useRef<HTMLDivElement>(null);
  const playerRef = useRef<YTPlayer | null>(null);
  const [status, setStatus] = useState<PlayerStatus>({kind: 'idle'});
  const [duration, setDuration] = useState<number | null>(null);
  const [attempt, setAttempt] = useState(0);
  // Only where the player opens; moving the selection must not reload it.
  const startRef = useRef(startSecs);
  const titleRef = useRef(title);
  useLayoutEffect(() => {
    startRef.current = startSecs;
    titleRef.current = title;
  });

  const pause = useCallback(() => {
    try {
      playerRef.current?.pauseVideo();
    } catch {
      // The iframe may be going away.
    }
  }, []);

  useEffect(() => {
    const host = hostRef.current;
    setDuration(null);
    if (!videoId || !host) {
      setStatus({kind: 'idle'});
      return;
    }
    if (!navigator.onLine) {
      setStatus({kind: 'unavailable', reason: 'offline', code: null});
      return;
    }
    setStatus({kind: 'loading'});
    let disposed = false;
    let ready = false;
    let player: YTPlayer | null = null;

    const teardown = () => {
      playerRef.current = null;
      try {
        player?.destroy();
      } catch {
        // Already gone with its iframe.
      }
      player = null;
      host.replaceChildren();
    };

    const fail = (reason: PlayerFailure, code: number | null) => {
      if (disposed) return;
      disposed = true;
      clearTimeout(timer);
      teardown();
      setStatus({kind: 'unavailable', reason, code});
    };

    const timer = setTimeout(() => {
      if (ready) return;
      forgetApi();
      fail(navigator.onLine ? 'timeout' : 'offline', null);
    }, LOAD_TIMEOUT_MS);

    // The API replaces this element with its iframe; React never sees it.
    const el = document.createElement('div');
    host.replaceChildren(el);

    loadApi()
      .then((YT) => {
        if (disposed) return;
        player = new YT.Player(el, {
          host: 'https://www.youtube-nocookie.com',
          videoId,
          width: '100%',
          height: '100%',
          playerVars: {
            start: Math.max(0, Math.floor(startRef.current)),
            controls: 1,
            rel: 0,
            playsinline: 1,
            enablejsapi: 1,
            origin: window.location.origin,
          },
          events: {
            onReady: () => {
              if (disposed) return;
              ready = true;
              clearTimeout(timer);
              host.querySelector('iframe')?.setAttribute('title', titleRef.current);
              playerRef.current = player;
              setStatus({kind: 'ready'});
            },
            onError: (e) => fail(reasonFor(e.data), e.data),
          },
        });
      })
      .catch(() => fail(navigator.onLine ? 'failed' : 'offline', null));

    return () => {
      disposed = true;
      clearTimeout(timer);
      teardown();
    };
  }, [videoId, attempt]);

  // The length is known only once the video metadata has loaded.
  useEffect(() => {
    if (status.kind !== 'ready' || duration !== null) return;
    const id = setInterval(() => {
      const d = playerRef.current?.getDuration() ?? 0;
      if (d > 0) setDuration(d);
    }, 400);
    return () => clearInterval(id);
  }, [status.kind, duration]);

  // Back online: try again by itself.
  useEffect(() => {
    if (status.kind !== 'unavailable' || status.reason !== 'offline') return;
    const again = () => setAttempt((n) => n + 1);
    window.addEventListener('online', again);
    return () => window.removeEventListener('online', again);
  }, [status]);

  useEffect(() => {
    if (!active) pause();
  }, [active, pause]);

  /** Current position, or null when the player is not ready. */
  const currentTime = useCallback((): number | null => {
    const p = playerRef.current;
    if (!p) return null;
    try {
      return p.getCurrentTime();
    } catch {
      return null;
    }
  }, []);

  const playFrom = useCallback((secs: number) => {
    const p = playerRef.current;
    if (!p) return;
    p.seekTo(secs, true);
    p.playVideo();
  }, []);

  const state = useCallback(() => playerRef.current?.getPlayerState() ?? -1, []);

  const retry = useCallback(() => {
    forgetApi();
    setAttempt((n) => n + 1);
  }, []);

  return {hostRef, status, duration, currentTime, playFrom, pause, state, retry};
}
