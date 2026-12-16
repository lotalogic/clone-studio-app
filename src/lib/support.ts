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

import type {ModelSupport} from './api';
import {formatBytes} from './format';
import {strings} from '../i18n';

const t = strings.setup;

/** A graphics backend as it is written. */
export const BACKEND_NAMES: Record<string, string> = {metal: 'Metal', vulkan: 'Vulkan', cuda: 'CUDA'};

/**
 * How a voice model would run on this computer, as a tag of every model
 * list: the graphics backend, the processor only, or no runtime here. Null
 * when its catalogue entry does not say.
 */
export const supportTag = (
  s: ModelSupport | null | undefined,
): {label: string; title: string} | null => {
  if (s?.runs === 'gpu' && s.backend) {
    return {label: t.runsOnGpu(BACKEND_NAMES[s.backend] ?? s.backend), title: t.runsOnGpuTitle};
  }
  if (s?.runs === 'cpu') return {label: t.runsOnCpu, title: t.runsOnCpuTitle};
  if (s?.runs === 'no-runtime') return {label: t.noRuntime, title: t.noRuntimeTitle};
  return null;
};

/** What the user must know about it, in full sentences. */
export const supportNotes = (s: ModelSupport | null | undefined): string[] =>
  [
    s?.runs === 'cpu' ? t.runsOnCpuTitle : null,
    s?.runs === 'no-runtime' ? t.noRuntimeTitle : null,
    s?.gpuMemoryShort && s.gpuBytes ? t.gpuMemoryShort(formatBytes(s.gpuBytes, 1)) : null,
    s?.runtimeUntested ? t.runtimeUntested : null,
  ].filter((x): x is string => !!x);
