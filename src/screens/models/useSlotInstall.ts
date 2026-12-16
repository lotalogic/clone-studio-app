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
import {cancelModelInstall, onInstallationStatus} from '../../lib/api';
import {errorMessage} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';
import type {InstallState} from '../newVoice/ModelPicker';

export interface SlotInstall extends InstallState {
  id: string;
}

/**
 * One download in the shared install slot for models whose progress comes
 * only from `installation://status` (the speaker model, the isolation
 * models), matched by model id. As `useCleanerInstall`: leaving the screen
 * cancels a download still running (the next one resumes), a cancelled one
 * disappears, a failed one keeps its error for a retry.
 */
export function useSlotInstall<T>(
  run: (id: string) => Promise<T>,
  onInstalled: (value: T) => void,
) {
  const [install, setInstall] = useState<SlotInstall | null>(null);
  const running = useRef<string | null>(null);
  const cancelling = useRef(false);
  const installed = useRef(onInstalled);
  useLayoutEffect(() => {
    installed.current = onInstalled;
  });

  useBackendEvent(onInstallationStatus, (s) => {
    setInstall((prev) =>
      prev && prev.id === s.model && prev.phase !== 'error'
        ? {
            ...prev,
            // Installing the environment has no byte count: the bar stays full.
            downloaded: s.downloadedBytes ?? prev.downloaded,
            total: s.totalBytes ?? prev.total,
          }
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

  const start = (id: string) => {
    if (running.current !== null) return;
    running.current = id;
    cancelling.current = false;
    setInstall((prev) => ({
      id,
      phase: 'running',
      // A retry resumes: keep the bar where it was until the backend speaks.
      downloaded: prev?.id === id ? prev.downloaded : null,
      total: prev?.id === id ? prev.total : null,
      error: null,
    }));
    run(id)
      .then((value) => {
        running.current = null;
        setInstall(null);
        installed.current(value);
      })
      .catch((e) => {
        running.current = null;
        if (e === 'cancelled' || cancelling.current) {
          setInstall(null);
        } else {
          setInstall((prev) => prev && {...prev, phase: 'error', error: errorMessage(e)});
        }
      });
  };

  const cancel = () => {
    cancelling.current = true;
    setInstall((prev) => prev && {...prev, phase: 'cancelling'});
    cancelModelInstall().catch((e) => console.error('cancelModelInstall failed', e));
  };

  return {install, start, cancel};
}
