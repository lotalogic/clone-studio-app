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

import {useEffect, useState} from 'react';
import {
  getDeviceFallbacks,
  onDeviceFallbacks,
  retryChosenDevice,
  type DeviceFallback,
  type DeviceFallbacks,
} from '../lib/api';
import {useBackendEvent} from '../lib/hooks';
import {strings} from '../i18n';
import {Notice} from './Notice';

const t = strings.audio;

/** The fallbacks now, kept up to date by `audio://device-fallback`. */
function useDeviceFallbacks(): DeviceFallbacks | null {
  const [fallbacks, setFallbacks] = useState<DeviceFallbacks | null>(null);
  useEffect(() => {
    let live = true;
    getDeviceFallbacks()
      .then((f) => live && setFallbacks(f))
      .catch(console.error);
    return () => {
      live = false;
    };
  }, []);
  useBackendEvent(onDeviceFallbacks, setFallbacks);
  return fallbacks;
}

function line(kind: 'input' | 'output', f: DeviceFallback): string {
  const chosen = f.chosenName ?? (kind === 'input' ? t.chosenInput : t.chosenOutput);
  const using = f.usingName ?? t.systemDefault;
  return kind === 'input' ? t.fallbackInput(chosen, using) : t.fallbackOutput(chosen, using);
}

/**
 * A chosen microphone or output that stopped working, and what is used
 * meanwhile (the choice is kept), with Try again. Nothing when every
 * chosen device works.
 */
export function DeviceFallbackNotice() {
  const fallbacks = useDeviceFallbacks();
  if (!fallbacks) return null;
  const shown = (['input', 'output'] as const).flatMap((kind) => {
    const f = fallbacks[kind];
    return f ? [{kind, f}] : [];
  });
  if (shown.length === 0) return null;
  return (
    <>
      {shown.map(({kind, f}) => (
        <Notice
          key={kind}
          tone="warning"
          action={
            <button
              type="button"
              className="button button-small"
              onClick={() => retryChosenDevice(kind).catch(console.error)}>
              {t.fallbackRetry}
            </button>
          }>
          {line(kind, f)}
        </Notice>
      ))}
    </>
  );
}
