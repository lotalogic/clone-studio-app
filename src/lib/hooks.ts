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
import {startMonitor, stopMonitor, type UnlistenFn} from './api';
import {errorMessage} from './format';

/**
 * Subscribes to a backend event for the lifetime of the component. The
 * handler may change on every render; only the subscription is stable.
 */
export function useBackendEvent<A extends unknown[]>(
  subscribe: (cb: (...args: A) => void) => Promise<UnlistenFn>,
  handler: (...args: A) => void,
) {
  const ref = useRef(handler);
  useLayoutEffect(() => {
    ref.current = handler;
  });
  useEffect(() => {
    let disposed = false;
    let unlisten: UnlistenFn | null = null;
    subscribe((...args) => ref.current(...args))
      .then((u) => {
        if (disposed) u();
        else unlisten = u;
      })
      .catch((e) => console.error('Event subscription failed', e));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [subscribe]);
}

/**
 * Keeps the microphone level monitor running while `active` is true. Returns
 * the last start error and a retry function.
 */
export function useMonitor(active: boolean) {
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    if (!active) return;
    let cancelled = false;
    setError(null);
    startMonitor().catch((e) => {
      if (!cancelled) setError(errorMessage(e));
    });
    return () => {
      cancelled = true;
      stopMonitor().catch((e) => console.error('stopMonitor failed', e));
    };
  }, [active, attempt]);

  const retry = useCallback(() => setAttempt((n) => n + 1), []);
  return {error, retry};
}

/** Seconds since `running` became true, refreshed a few times per second. */
export function useElapsed(running: boolean) {
  const [elapsed, setElapsed] = useState(0);
  useEffect(() => {
    if (!running) return;
    const start = performance.now();
    setElapsed(0);
    const id = setInterval(
      () => setElapsed((performance.now() - start) / 1000),
      200,
    );
    return () => clearInterval(id);
  }, [running]);
  return elapsed;
}

/** Why leaving the current page now would lose or break something. */
export type BusyReason =
  | 'recording'
  | 'importing'
  | 'transcribing'
  | 'cloning'
  | 'generating'
  /** The assistant is thinking, using a tool or speaking. */
  | 'answering';

/** Tells the parent what the page is busy with, and clears it on unmount. */
export function useReportBusy(
  reason: BusyReason | null,
  onBusy: (reason: BusyReason | null) => void,
) {
  const ref = useRef(onBusy);
  useLayoutEffect(() => {
    ref.current = onBusy;
  });
  useEffect(() => {
    ref.current(reason);
  }, [reason]);
  useEffect(() => () => ref.current(null), []);
}
