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
import type {SettingEntry, SettingOption} from '../../lib/api';
import {ordered} from '../../lib/current';
import {errorMessage} from '../../lib/format';
import {Icon, Spinner} from '../../components/Icon';
import {intlLocale, locale, strings} from '../../i18n';
import {useSettings} from '../settings/SettingsContext';
import type {FamilyRenderer} from '../settings/SettingsForm';
import {entryHelp, entryLabel, optionHint, optionLabel, reasonText} from '../settings/settingText';

const w = strings.webAccess;
const FOLLOW = 'assistant.voiceFollowsLanguage';
const PREFIX = 'assistant.voiceFor.';

/** `null` cannot be a `<select>` value. */
const NULL = '\u0000null';
const toSelect = (v: string | null) => (v === null ? NULL : v);

/** How a short list of names is separated (the target library has no `Intl.ListFormat`). */
const LIST_SEPARATOR: Record<string, string> = {ar: '، ', zh: '、', ja: '、'};

const displayNames = (() => {
  try {
    return new Intl.DisplayNames([intlLocale], {type: 'language'});
  } catch {
    return null;
  }
})();

/** The app's own name of the language, else the system's, capitalised as the app's are. */
const languageName = (code: string): string => {
  const mine = (strings.languageNames as Record<string, string>)[code];
  if (mine) return mine;
  try {
    const n = displayNames?.of(code) ?? code;
    return n.charAt(0).toLocaleUpperCase(intlLocale) + n.slice(1);
  } catch {
    return code;
  }
};

/**
 * Whether a language's entry is a row. The document says it through the
 * entry's reason: `main-language` (the main voice speaks it, nothing to
 * choose) is not listed; `no-voice` (nothing could speak it) is counted in
 * the line at the bottom. A stored choice is always a row, so it can be
 * reset even when its voice is gone.
 */
const kindOf = (e: SettingEntry): 'row' | 'hidden' | 'none' => {
  if (e.value !== null || e.writable) return 'row';
  return e.reason?.code === 'no-voice' ? 'none' : 'hidden';
};

/** One thin line: a name, then its select. */
function Row({entry, label}: {entry: SettingEntry; label: string}) {
  const {patch} = useSettings();
  const id = useId();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  if (entry.descriptor.type !== 'enum') return null;
  const current = (entry.value as string | null) ?? null;
  const options = entry.descriptor.options;
  // A stored voice that no longer exists: shown as such, to be reset.
  const gone = current !== null && !options.some((o) => o.value === current);
  const list: SettingOption[] = ordered(options, [['in-use', (o) => o.value === current]]);
  const text = (o: SettingOption) => {
    const name = o.group ? `${optionLabel(entry, o)} · ${o.group}` : optionLabel(entry, o);
    const hint = o.disabled && o.reason ? reasonText(o.reason) : optionHint(o);
    return hint ? `${name} — ${hint}` : name;
  };
  return (
    <li className="vpl-row" data-key={entry.key}>
      <label className="vpl-name" htmlFor={id}>
        {label}
      </label>
      <select
        id={id}
        className="setting-select vpl-select"
        value={toSelect(current)}
        disabled={!entry.writable || busy}
        onChange={(ev) => {
          const o = options.find((x) => toSelect(x.value) === ev.target.value);
          if (!o || o.disabled || o.value === current) return;
          setBusy(true);
          setError(null);
          patch({[entry.key]: o.value})
            .then((r) => {
              if (!r.applied) setError(r.results[entry.key]?.message ?? strings.settingsUi.changeFailed);
            })
            .catch((e) => setError(errorMessage(e)))
            .finally(() => setBusy(false));
        }}>
        {gone && (
          <option value={current ?? ''} disabled>
            {w.voiceForGone}
          </option>
        )}
        {list.map((o) => (
          <option key={toSelect(o.value)} value={toSelect(o.value)} disabled={o.disabled}>
            {text(o)}
          </option>
        ))}
      </select>
      {busy && <Spinner size={14} />}
      {error && <p className="field-error vpl-error">{error}</p>}
    </li>
  );
}

function VoicesPerLanguage({entries}: {entries: SettingEntry[]}) {
  const titleId = useId();
  const follow = entries.find((e) => e.key === FOLLOW);
  const languages = entries.filter((e) => e.key.startsWith(PREFIX));
  const rows = languages.filter((e) => kindOf(e) === 'row');
  const none = languages.filter((e) => kindOf(e) === 'none').map((e) => languageName(e.key.slice(PREFIX.length)));
  const help = follow ? entryHelp(follow) : null;
  return (
    <div className="field setting vpl" role="group" aria-labelledby={titleId}>
      <div className="vpl-head">
        <span id={titleId} className="field-label">
          {w.voicesPerLanguage}
        </span>
        {help && (
          <span className="vpl-info" tabIndex={0} role="img" title={help} aria-label={help}>
            <Icon name="info" size={15} />
          </span>
        )}
      </div>
      <ul className="vpl-rows">
        {follow && <Row entry={follow} label={entryLabel(follow)} />}
        {rows.map((e) => (
          <Row key={e.key} entry={e} label={languageName(e.key.slice(PREFIX.length))} />
        ))}
      </ul>
      {none.length > 0 && (
        <p className="muted small vpl-none" title={w.voicesNoneTip(none.join(LIST_SEPARATOR[locale] ?? ', '))}>
          {w.voicesNone(none.length)}
        </p>
      )}
    </div>
  );
}

/**
 * The voice of each language the assistant may answer in: the mode
 * (`assistant.voiceFollowsLanguage`) and the generated family
 * `assistant.voiceFor.<lang>`, drawn as one compact block of the languages
 * that have something to choose.
 */
export const voicesPerLanguage: FamilyRenderer = {
  matches: (key) => key === FOLLOW || key.startsWith(PREFIX),
  render: (entries) => <VoicesPerLanguage entries={entries} />,
};
