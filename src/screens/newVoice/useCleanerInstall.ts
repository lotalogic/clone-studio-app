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

import {useEffect, useLayoutEffect, useRef, useState} from 'react';
import {
  cancelModelInstall,
  installCleaner,
  onCleanerProgress,
  type CleaningCapability,
} from '../../lib/api';
import {errorMessage} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';
import type {InstallState} from './ModelPicker';

export interface CleanerInstall extends InstallState {
  cleaner: string;
}

/**
 * One cleaner download at a time, as `useSttInstall` does for speech-to-text
 * models: the backend has one install slot for every kind of model, and
 * `cancelModelInstall` cancels whichever runs. Leaving the screen that holds
 * it cancels a download still running; the next one resumes where it
 * stopped. `start` resolves true once installed, false otherwise (cancelled,
 * failed: the error is kept in `install`).
 */
export function useCleanerInstall(onInstalled: (capability: CleaningCapability) => void) {
  const [install, setInstall] = useState<CleanerInstall | null>(null);
  const running = useRef<Promise<boolean> | null>(null);
  const cancelling = useRef(false);
  const installed = useRef(onInstalled);
  useLayoutEffect(() => {
    installed.current = onInstalled;
  });

  useBackendEvent(onCleanerProgress, (p) => {
    setInstall((prev) =>
      prev && prev.cleaner === p.cleaner && prev.phase !== 'error'
        ? {...prev, downloaded: p.downloadedBytes, total: p.totalBytes}
        : prev,
    );
  });

  useEffect(
    () => () => {
      if (running.current !== null) {
        cancelModelInstall().catch((e) => console.error('cancelModelInstall failed', e));
      }
    },
    [],
  );

  const start = (id: string): Promise<boolean> => {
    if (running.current !== null) return running.current;
    cancelling.current = false;
    setInstall((prev) => ({
      cleaner: id,
      phase: 'running',
      // A retry resumes: keep the bar where it was until the backend speaks.
      downloaded: prev?.cleaner === id ? prev.downloaded : null,
      total: prev?.cleaner === id ? prev.total : null,
      error: null,
    }));
    const done = installCleaner(id)
      .then((capability) => {
        running.current = null;
        setInstall(null);
        installed.current(capability);
        return capability.available;
      })
      .catch((e) => {
        running.current = null;
        if (e === 'cancelled' || cancelling.current) {
          setInstall(null);
        } else {
          setInstall((prev) => prev && {...prev, phase: 'error', error: errorMessage(e)});
        }
        return false;
      });
    running.current = done;
    return done;
  };

  const cancel = () => {
    cancelling.current = true;
    setInstall((prev) => prev && {...prev, phase: 'cancelling'});
    cancelModelInstall().catch((e) => console.error('cancelModelInstall failed', e));
  };

  /** The download running now, if any. */
  const pending = () => running.current;

  return {install, start, cancel, pending};
}
