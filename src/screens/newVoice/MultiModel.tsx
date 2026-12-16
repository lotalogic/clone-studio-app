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

import {
  cloneVoiceFromOriginal,
  deleteVoiceOriginal,
  type ModelInfo,
  type Voice,
} from '../../lib/api';
import {errorMessage} from '../../lib/format';
import {intlLocale, strings} from '../../i18n';

const t = strings.voices;

/** Seconds as shown beside a voice made: "12.3" (the locale's separator). */
export const cloneSecs = (secs: number | null) =>
  secs === null
    ? '?'
    : new Intl.NumberFormat(intlLocale, {minimumFractionDigits: 1, maximumFractionDigits: 1}).format(secs);

/** One model's outcome: its voice, or why it was not made. */
export interface Made {
  model: ModelInfo;
  voice: Voice | null;
  error: string | null;
}

/**
 * Makes one voice per model from the recording kept with voice `from`, one
 * after the other (one voice model in memory at a time), all under `name`
 * (the model is the sub-section of the name). A failure does not stop the
 * others. `transcript`: the text checked by the user, for the models that
 * need one (null: the one kept with the recording). `replace`: the voices
 * of that name the user chose to overwrite, by model id.
 */
export async function makeFromOriginal(
  from: string,
  name: string,
  models: ModelInfo[],
  transcript: string | null,
  replace: Record<string, string> = {},
): Promise<Made[]> {
  const out: Made[] = [];
  for (const model of models) {
    try {
      const voice = await cloneVoiceFromOriginal(
        from,
        name,
        model.id,
        model.needsTranscript ? transcript : null,
        true,
        replace[model.id] ?? null,
      );
      out.push({model, voice, error: null});
    } catch (e) {
      out.push({model, voice: null, error: errorMessage(e)});
    }
  }
  return out;
}

/** The recording is not kept: deleted from every voice made from it. */
export async function dropOriginals(made: Made[]) {
  for (const m of made) {
    if (!m.voice) continue;
    try {
      m.voice = await deleteVoiceOriginal(m.voice.id);
    } catch (e) {
      console.warn('could not delete the kept recording', errorMessage(e));
    }
  }
}

/** Checkboxes for the models that can make a voice; none required here. */
export function ModelChecklist({
  models,
  ticked,
  onChange,
  disabled = false,
}: {
  models: ModelInfo[];
  ticked: string[];
  onChange: (ticked: string[]) => void;
  disabled?: boolean;
}) {
  return (
    <ul className="model-checklist">
      {models.map((m) => (
        <li key={m.id}>
          <label className="checkbox">
            <input
              type="checkbox"
              checked={ticked.includes(m.id)}
              disabled={disabled}
              onChange={(e) =>
                onChange(e.target.checked ? [...ticked, m.id] : ticked.filter((id) => id !== m.id))
              }
            />
            <span>{m.name}</span>
          </label>
        </li>
      ))}
    </ul>
  );
}

/** What each model made, with its clone time, or why it failed. */
export function MadeList({made}: {made: Made[]}) {
  return (
    <ul className="made-list">
      {made.map((m) =>
        m.voice ? (
          <li key={m.model.id}>{t.madeIn(m.voice.name, m.model.name, cloneSecs(m.voice.cloneSecs))}</li>
        ) : (
          <li key={m.model.id} className="made-failed">
            {t.notMade(m.model.name, m.error ?? '')}
          </li>
        ),
      )}
    </ul>
  );
}
