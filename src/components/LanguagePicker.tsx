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

import {useId} from 'react';
import type {LanguageId} from '../lib/api';
import {LANGUAGES} from '../lib/scripts';
import {languageName} from '../i18n';

/**
 * The voice languages as one drop-down: the name in the UI language, and the
 * native name beside it when it differs. Nothing is selected until a
 * language is chosen, so a placeholder stands in for `null`.
 */
export function LanguagePicker({
  legend,
  hint,
  value,
  onChange,
}: {
  legend: string;
  hint?: string;
  value: LanguageId | null;
  onChange: (id: LanguageId) => void;
}) {
  const id = useId();
  return (
    <div className="field language-field">
      <label htmlFor={id} className="field-label">
        {legend}
      </label>
      <select
        id={id}
        className="select-narrow"
        value={value ?? ''}
        aria-describedby={hint ? `${id}-hint` : undefined}
        onChange={(e) => {
          const next = LANGUAGES.find((l) => l.id === e.target.value);
          if (next) onChange(next.id);
        }}>
        {value === null && <option value="" disabled />}
        {LANGUAGES.map((l) => {
          const name = languageName(l.id) ?? l.nativeName;
          const native =
            name.toLocaleLowerCase() !== l.nativeName.toLocaleLowerCase() ? l.nativeName : null;
          return (
            <option key={l.id} value={l.id}>
              {native ? `${name} · ${native}` : name}
            </option>
          );
        })}
      </select>
      {hint && (
        <p id={`${id}-hint`} className="field-hint">
          {hint}
        </p>
      )}
    </div>
  );
}
