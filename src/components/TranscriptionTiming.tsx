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

import type {SttModelInfo, Transcription} from '../lib/api';
import {formatSecs} from '../lib/format';
import {strings} from '../i18n';

/** The words of the timing line, for a tooltip or a line of its own. */
export const timingText = (heard: Transcription, models: SttModelInfo[]) =>
  strings.models.timing(
    formatSecs(heard.transcribeSecs),
    models.find((m) => m.id === heard.modelId)?.name ?? heard.modelId,
    heard.loadSecs === null ? null : formatSecs(heard.loadSecs),
  );

/**
 * "Transcribed in 0.8 s by Whisper …": a quiet line after a transcription,
 * so the speed of the model in use is visible where it matters.
 */
export function TranscriptionTiming({
  heard,
  models,
  className = 'timing muted small',
}: {
  heard: Transcription;
  models: SttModelInfo[];
  className?: string;
}) {
  const text = timingText(heard, models);
  return (
    <span className={className} title={text}>
      {text}
    </span>
  );
}
