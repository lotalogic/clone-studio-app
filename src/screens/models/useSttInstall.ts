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
  installSttModel,
  onSttModelProgress,
  type SttModelId,
  type SttModelInfo,
} from '../../lib/api';
import {errorMessage} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';
import type {InstallState} from '../newVoice/ModelPicker';

export interface SttInstall extends InstallState {
  model: SttModelId;
}

/**
 * One speech-to-text download at a time, as `useModelInstall` does for voice
 * models. The backend has one install slot for both kinds, and
 * `cancelModelInstall` cancels whichever runs.
 */
export function useSttInstall(onInstalled: (models: SttModelInfo[]) => void) {
  const [install, setInstall] = useState<SttInstall | null>(null);
  const running = useRef<SttModelId | null>(null);
  const cancelling = useRef(false);
  const installed = useRef(onInstalled);
  useLayoutEffect(() => {
    installed.current = onInstalled;
  });

  useBackendEvent(onSttModelProgress, (p) => {
    setInstall((prev) =>
      prev && prev.model === p.model && prev.phase !== 'error'
        ? {
            ...prev,
            downloaded: p.downloadedBytes ?? prev.downloaded,
            total: p.totalBytes ?? prev.total,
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

  const start = (id: SttModelId) => {
    if (running.current !== null) return;
    running.current = id;
    cancelling.current = false;
    setInstall((prev) => ({
      model: id,
      phase: 'running',
      // A retry resumes: keep the bar where it was until the backend speaks.
      downloaded: prev?.model === id ? prev.downloaded : null,
      total: prev?.model === id ? prev.total : null,
      error: null,
    }));
    installSttModel(id)
      .then((list) => {
        running.current = null;
        setInstall(null);
        installed.current(list);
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
