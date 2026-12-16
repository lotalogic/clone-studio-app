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

import {useId, useState} from 'react';
import {onSettingsChanged, updateSettings} from '../lib/api';
import {errorMessage} from '../lib/format';
import {useBackendEvent} from '../lib/hooks';
import {
  LANGUAGE_AUTONYMS,
  UI_LOCALES,
  isUiLocale,
  locale,
  osLocale,
  resolveLocale,
  strings,
  uiChoice,
} from '../i18n';

/**
 * Reloads the window's page when `ui.language` changes to another language
 * than the one shown, whoever changed it: every module reads its words when
 * it loads (`src/i18n/index.ts`). The backend, the microphone and the stage's
 * state are untouched; the stage frame reloads with the page. Nothing to do
 * while a launch override decides the language.
 */
export function useUiLanguageReload() {
  useBackendEvent(onSettingsChanged, (c) => {
    if (!c.changed.includes('ui.language')) return;
    const entry = c.document.sections
      .flatMap((s) => s.settings)
      .find((e) => e.key === 'ui.language');
    const v = entry?.value;
    const setting = typeof v === 'string' && isUiLocale(v) ? v : null;
    if (resolveLocale({...uiChoice, setting}) !== locale) reloadForLanguage();
  });
}

let reloading = false;

function reloadForLanguage() {
  if (reloading) return;
  reloading = true;
  document.body.setAttribute('aria-busy', 'true');
  window.location.reload();
}

/**
 * The interface language: follow the system, or one of the twelve, each in
 * its own name and direction. `compact` is the first-run top bar's version.
 */
export function LanguageChooser({compact = false}: {compact?: boolean}) {
  const t = strings.uiLanguage;
  const id = useId();
  const [value, setValue] = useState<string>(uiChoice.setting ?? '');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const change = (next: string) => {
    const previous = value;
    setValue(next);
    setError(null);
    setBusy(true);
    updateSettings({'ui.language': next || null})
      .then((r) => {
        if (!r.applied) {
          setValue(previous);
          setBusy(false);
          setError(Object.values(r.results).find((x) => !x.ok)?.message ?? strings.common.errorTitle);
          return;
        }
        const setting = next && isUiLocale(next) ? next : null;
        if (resolveLocale({...uiChoice, setting}) !== locale) reloadForLanguage();
        else setBusy(false);
      })
      .catch((e) => {
        setValue(previous);
        setBusy(false);
        setError(errorMessage(e));
      });
  };

  const override = uiChoice.override;
  return (
    <div className={compact ? 'language-chooser language-chooser-compact' : 'field language-chooser'}>
      <label htmlFor={id} className={compact ? 'visually-hidden' : undefined}>
        {compact ? t.firstRun : t.label}
      </label>
      {compact && (
        <span className="language-chooser-icon" aria-hidden="true">
          文A
        </span>
      )}
      <select id={id} value={value} disabled={busy} onChange={(e) => change(e.target.value)}>
        <option value="">{t.auto(LANGUAGE_AUTONYMS[osLocale()])}</option>
        {UI_LOCALES.map((l) => (
          <option key={l} value={l} lang={l} dir={l === 'ar' || l === 'he' ? 'rtl' : 'ltr'}>
            {LANGUAGE_AUTONYMS[l]}
          </option>
        ))}
      </select>
      {busy && <span className="field-hint" role="status">{t.applying}</span>}
      {!compact && <p className="field-hint">{t.help}</p>}
      {override && !compact && (
        <p className="field-hint" role="note">
          {t.overridden(LANGUAGE_AUTONYMS[override])}
        </p>
      )}
      {error && (
        <p className="field-error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
