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

import {useEffect, useId, useRef} from 'react';
import {strings} from '../i18n';

export const NAME_MAX = 80;

/** The name the backend will accept, or null if it is blank. */
export const cleanName = (name: string) => {
  const n = name.trim();
  return n ? n.slice(0, NAME_MAX) : null;
};

/** Voice name input, shared by the creation flow and the rename dialog. */
export function VoiceNameField({
  value,
  onChange,
  showError,
  autoFocus,
}: {
  value: string;
  onChange: (name: string) => void;
  /** Show the "required" message when the name is blank. */
  showError: boolean;
  autoFocus?: boolean;
}) {
  const id = useId();
  const t = strings.voiceName;
  const invalid = showError && cleanName(value) === null;
  const ref = useRef<HTMLInputElement>(null);

  // A prefilled default name is selected, so typing replaces it.
  useEffect(() => {
    if (autoFocus) ref.current?.select();
  }, [autoFocus]);

  return (
    <div className="field">
      <label htmlFor={id}>{t.label}</label>
      <input
        ref={ref}
        id={id}
        type="text"
        className="input"
        value={value}
        maxLength={NAME_MAX}
        onChange={(e) => onChange(e.target.value)}
        aria-invalid={invalid}
        aria-describedby={`${id}-hint`}
        autoComplete="off"
        spellCheck={false}
        autoFocus={autoFocus}
      />
      <span id={`${id}-hint`} className={invalid ? 'field-error' : 'field-hint'}>
        {invalid ? t.required : t.hint}
      </span>
    </div>
  );
}
