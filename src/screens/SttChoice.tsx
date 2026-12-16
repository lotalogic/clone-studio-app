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
import {listSetupSttChoices, type SetupSttChoice, type SetupSttChoices} from '../lib/api';
import {formatBytes} from '../lib/format';
import {tooLargeLine} from '../lib/tooLarge';
import {intlLocale, locale, strings} from '../i18n';

const t = strings.setup;

/**
 * The user's pick with the language it was made in, kept for this window's
 * session: choosing another interface language reloads the window. In the
 * same language the pick stays; in another, only if it is still one of the
 * recommended models offered for it.
 */
const PICK_KEY = 'cloneStudio.wizardSttPick';

const readPick = (): {language: string; id: string} | null => {
  try {
    const raw = window.sessionStorage.getItem(PICK_KEY);
    const v = raw ? (JSON.parse(raw) as unknown) : null;
    return v && typeof v === 'object' && 'id' in v && 'language' in v
      ? (v as {language: string; id: string})
      : null;
  } catch {
    return null;
  }
};

const writePick = (pick: {language: string; id: string} | null) => {
  try {
    if (pick === null) window.sessionStorage.removeItem(PICK_KEY);
    else window.sessionStorage.setItem(PICK_KEY, JSON.stringify(pick));
  } catch {
    // Storage blocked: the pick lasts until the window reloads.
  }
};

const displayNames = (() => {
  try {
    return new Intl.DisplayNames([intlLocale], {type: 'language'});
  } catch {
    return null;
  }
})();

const languageLabel = (code: string): string => {
  try {
    return displayNames?.of(code) ?? code;
  } catch {
    return code;
  }
};

/** The size warning of the Models list, in full. */
export const tooLargeText = (c: SetupSttChoice): string | null => tooLargeLine(c.tooLarge);

/** The cautions its entry declares, in full (one line). */
export const cautionText = (c: SetupSttChoice): string | null =>
  c.cautions.length ? c.cautions.map((k) => t.sttCaution[k]).join(' ') : null;

/** What the model is, for the name's tooltip: its languages, from its card. */
const whatOf = (c: SetupSttChoice, language: string): string =>
  [
    c.optimisedFor.length
      ? t.sttMadeFor(c.optimisedFor.map(languageLabel).join(', '))
      : c.languages
        ? t.sttLanguages(c.languages.length)
        : t.sttAnyLanguage,
    c.fit === 'other' ? t.sttOther(languageLabel(language)) : null,
    c.forcesLanguage ? null : strings.models.detectsLanguage,
  ]
    .filter(Boolean)
    .join(' · ');

export interface SttChoiceState {
  /** Null until listed, or when nothing is offered (a model is installed). */
  choices: SetupSttChoices | null;
  /** The model setup will install. */
  picked: SetupSttChoice | null;
  /** The "Others" line is selected (its select shows). */
  othersOpen: boolean;
  pick: (id: string) => void;
  openOthers: () => void;
}

/** Lists the choices for the wizard's language; `enabled` false lists nothing. */
export function useSttChoice(enabled: boolean): SttChoiceState {
  const [choices, setChoices] = useState<SetupSttChoices | null>(null);
  const [id, setId] = useState<string | null>(null);
  const [othersOpen, setOthersOpen] = useState(false);

  useEffect(() => {
    if (!enabled) return;
    let live = true;
    listSetupSttChoices(locale)
      .then((c) => {
        if (!live) return;
        if (!c.offered || c.recommended.length + c.others.length === 0) {
          setChoices(null);
          return;
        }
        setChoices(c);
        const saved = readPick();
        const all = [...c.recommended, ...c.others];
        const keep =
          saved &&
          all.some((m) => m.id === saved.id) &&
          (saved.language === c.language || c.recommended.some((m) => m.id === saved.id));
        if (keep) {
          setId(saved.id);
          setOthersOpen(!c.recommended.some((m) => m.id === saved.id));
        } else {
          writePick(null);
          setId(c.recommended[0]?.id ?? c.others[0]!.id);
          setOthersOpen(c.recommended.length === 0);
        }
      })
      .catch((e) => console.error('listSetupSttChoices failed', e));
    return () => {
      live = false;
    };
  }, [enabled]);

  const all = choices ? [...choices.recommended, ...choices.others] : [];
  const picked = all.find((m) => m.id === id) ?? null;
  return {
    choices,
    picked,
    othersOpen,
    pick: (next) => {
      setId(next);
      setOthersOpen(!choices?.recommended.some((m) => m.id === next));
      if (choices) writePick({language: choices.language, id: next});
    },
    openOthers: () => {
      setOthersOpen(true);
      const first = choices?.others[0];
      if (first && !choices?.others.some((m) => m.id === id)) {
        setId(first.id);
        writePick({language: choices!.language, id: first.id});
      }
    },
  };
}

/**
 * The speech-to-text choice of the install page: the models recommended
 * for the wizard's language as radio lines (`name · licence · size`, the
 * first preselected), then "Others", which opens a select of every other
 * model. A model too large for this computer says so; the choice stays open.
 */
export function SttChoice({state}: {state: SttChoiceState}) {
  const {choices, picked, othersOpen} = state;
  if (!choices) return null;
  const language = choices.language;
  const line = (c: SetupSttChoice) => {
    const warning = tooLargeText(c);
    const caution = cautionText(c);
    return (
      <li key={c.id} className="setup-row">
        <label className="setup-row-line setup-row-choice">
          <input
            type="radio"
            name="setup-stt-model"
            value={c.id}
            checked={!othersOpen && picked?.id === c.id}
            onChange={() => state.pick(c.id)}
          />
          <span className="setup-row-facts">
            <span className="setup-row-name" title={whatOf(c, language)}>
              {c.name}
            </span>
            <span className="setup-row-sep" aria-hidden="true">
              ·
            </span>
            <span className="setup-row-licence" title={[t.licence(c.licence), c.attribution].filter(Boolean).join('\n')}>
              {c.licence}
            </span>
            <span className="setup-row-sep" aria-hidden="true">
              ·
            </span>
            <span className="setup-row-size">{formatBytes(c.bytes, 1)}</span>
          </span>
          {warning && (
            <span className="tag setup-row-tag" title={warning}>
              {t.sttTooLargeShort}
            </span>
          )}
        </label>
        {warning && <div className="setup-row-note">{warning}</div>}
        {caution && <div className="setup-row-note">{caution}</div>}
      </li>
    );
  };
  const groups: {fit: SetupSttChoice['fit']; label: string}[] = [
    {fit: 'made-for', label: t.sttMadeFor(languageLabel(language))},
    {fit: 'general', label: t.sttGeneral},
    {fit: 'other', label: t.sttOther(languageLabel(language))},
  ];
  const otherWarning = othersOpen && picked ? tooLargeText(picked) : null;
  const otherCaution = othersOpen && picked ? cautionText(picked) : null;
  return (
    <ul className="setup-rows" role="radiogroup" aria-label={t.sections.hearing.title}>
      {choices.recommended.map(line)}
      {choices.others.length > 0 && (
        <li className="setup-row">
          <label className="setup-row-line setup-row-choice">
            <input
              type="radio"
              name="setup-stt-model"
              value="others"
              checked={othersOpen}
              onChange={state.openOthers}
            />
            <span className="setup-row-name">{t.sttOthers}</span>
          </label>
          {othersOpen && (
            <div className="setup-row-line">
              <select
                aria-label={t.sttOthersLabel}
                value={picked?.id ?? ''}
                onChange={(e) => state.pick(e.target.value)}>
                {groups.map((g) => {
                  const items = choices.others.filter((m) => m.fit === g.fit);
                  return items.length === 0 ? null : (
                    <optgroup key={g.fit} label={g.label}>
                      {items.map((m) => (
                        <option key={m.id} value={m.id} title={whatOf(m, language)}>
                          {`${m.name} · ${formatBytes(m.bytes, 1)}${m.tooLarge ? ` · ${t.sttTooLargeShort}` : ''}`}
                        </option>
                      ))}
                    </optgroup>
                  );
                })}
              </select>
            </div>
          )}
          {otherWarning && <div className="setup-row-note">{otherWarning}</div>}
          {otherCaution && <div className="setup-row-note">{otherCaution}</div>}
        </li>
      )}
    </ul>
  );
}
