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

import {useCallback, useEffect, useMemo, useRef, useState} from 'react';
import {
  adoptReadyVoice,
  listReadyVoices,
  markWizardVoiceChosen,
  previewReadyVoice,
  stopPlayback,
  type ReadyVoice,
  type ReadyVoices,
  type Voice,
} from '../lib/api';
import {errorMessage} from '../lib/format';
import {Icon, Spinner} from '../components/Icon';
import {DefaultVoiceCreditsButton} from '../components/DefaultVoiceCredits';
import {intlLocale, locale, strings} from '../i18n';
import {usePlayback} from './newVoice/usePlayback';

const t = strings.voiceChoice;

/** The choice of the assistant's current voice when it is no ready-made one. */
const CURRENT = '\u0000current';

/**
 * A pick by the user, kept for this window's session only: choosing another
 * interface language on the install page reloads the window, and the pick
 * must survive it (the default, never picked, follows the new language).
 */
const PICK_KEY = 'cloneStudio.wizardVoicePick';

const readPick = (): string | null => {
  try {
    return window.sessionStorage.getItem(PICK_KEY);
  } catch {
    return null;
  }
};

const writePick = (id: string | null) => {
  try {
    if (id === null) window.sessionStorage.removeItem(PICK_KEY);
    else window.sessionStorage.setItem(PICK_KEY, id);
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

const capitalised = (s: string) => s.charAt(0).toLocaleUpperCase(intlLocale) + s.slice(1);

/** Woman first, as the backend's default. */
const GENDERS = ['female', 'male'];

type Load =
  | {state: 'loading'}
  | {state: 'error'; error: string}
  | ({state: 'ready'; current: Voice | null} & ReadyVoices);

/** The languages of the ready-made voices, in their order. */
function voiceLanguages(voices: ReadyVoice[]): string[] {
  const seen: string[] = [];
  for (const v of voices) if (!seen.includes(v.language)) seen.push(v.language);
  return seen;
}

/** The interface language when the voices have it, else English. */
function firstLanguage(languages: string[]): string {
  const lang = locale.split('-')[0];
  return languages.includes(lang) ? lang : 'en';
}

/** The language's default voice (its woman), else its first, else any. */
function womanOf(voices: ReadyVoice[], language: string): string | null {
  return (
    voices.find((v) => v.language === language && v.isDefault)?.key ??
    voices.find((v) => v.language === language)?.key ??
    voices[0]?.key ??
    null
  );
}

/**
 * The ready-made voice the choice will preselect when nothing was picked
 * yet: the assistant's when it is one of them, none when the assistant has
 * another voice, else the woman of the first language.
 */
export function defaultReadyKey(ready: ReadyVoices): string | null {
  if (ready.currentKey && ready.voices.some((v) => v.key === ready.currentKey)) return ready.currentKey;
  if (ready.chosen) return null;
  return womanOf(ready.voices, firstLanguage(voiceLanguages(ready.voices)));
}

/**
 * The default voice chosen on the install page: the ready-made voices of
 * the first-voice policy (`listReadyVoices`: ZONOS3-Mini's default voices,
 * a woman and a man per language; Kokoro's presets after a fallback), as a
 * choice of a female or a male voice in one language: the interface
 * language, English when it has none, or another one picked in the small
 * language select. They are listed before the model is installed and can be
 * heard once it is (`installed`). The preselection is the assistant's voice
 * when it is one of them (a replay, or the voice setup just gave it), else
 * the woman of the language. `adopt` adds the chosen voice (once), makes it
 * the assistant's, and marks the stage's first-run voice step done.
 */
export function useVoiceChoice(installed: boolean, model?: string) {
  const [load, setLoad] = useState<Load>({state: 'loading'});
  const [selected, setSelected] = useState<string | null>(null);
  const [voiceLang, setVoiceLang] = useState<string | null>(null);
  const [preparing, setPreparing] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const picked = useRef(false);
  const playback = usePlayback();
  const live = useRef(true);

  useEffect(() => {
    live.current = true;
    // One read: the voices offered and the assistant's. The settings
    // document is not read here: it describes every model and device, and
    // the page's Continue waits for this load.
    listReadyVoices(model)
      .then((ready): Load => ({state: 'ready', ...ready, current: ready.chosen ?? null}))
      .then((l) => live.current && setLoad(l))
      .catch((e) => live.current && setLoad({state: 'error', error: errorMessage(e)}));
    return () => {
      live.current = false;
    };
    // Installing adopts a first voice (and may switch to the fallback's
    // voices), another model offers its own: read them again.
  }, [installed, model]);

  const ready = load.state === 'ready' ? load : null;
  const languages = useMemo(() => voiceLanguages(ready?.voices ?? []), [ready]);
  const lang = locale.split('-')[0];
  const first = firstLanguage(languages);

  // The preselection, until the user picks: a pick kept from before a
  // reload, else the assistant's voice (a ready-made one, or another of the
  // user's voices: "current"), else the first language's woman.
  useEffect(() => {
    if (!ready || picked.current) return;
    const has = (k: string | null) => k !== null && ready.voices.some((v) => v.key === k);
    const kept = readPick();
    const key =
      kept && (has(kept) || (kept === CURRENT && ready.current))
        ? kept
        : has(ready.currentKey)
          ? ready.currentKey
          : ready.current
            ? CURRENT
            : womanOf(ready.voices, first);
    setSelected(key);
    const v = ready.voices.find((x) => x.key === key);
    setVoiceLang(v?.language ?? first);
  }, [ready, first]);

  const pick = useCallback((key: string) => {
    picked.current = true;
    writePick(key);
    setSelected(key);
  }, []);

  /** Another language: its voice of the same gender, else its first. */
  const pickLanguage = (code: string) => {
    if (!ready) return;
    setVoiceLang(code);
    const gender = ready.voices.find((v) => v.key === selected)?.gender;
    const inLang = ready.voices.filter((v) => v.language === code);
    const v = inLang.find((x) => x.gender === gender) ?? inLang[0];
    if (v) pick(v.key);
  };

  const listen = async () => {
    if (!ready || !installed || selected === null || selected === CURRENT) return;
    if (playback.playing === selected) {
      playback.stop();
      return;
    }
    const key = selected;
    setPreparing(key);
    try {
      await playback.toggle(key, 0, () => previewReadyVoice(key));
    } finally {
      if (live.current) setPreparing(null);
    }
  };

  /** Adopts the selection; rejects with what went wrong (also kept in `saveError`). */
  const adopt = async () => {
    if (!ready || selected === null) return;
    setSaving(true);
    setSaveError(null);
    try {
      if (playback.playing !== null) await stopPlayback().catch(() => {});
      // Adds it once (an existing voice made from it is reused) and makes
      // it the assistant's.
      if (selected !== CURRENT) await adoptReadyVoice(selected);
      await markWizardVoiceChosen().catch((e) => console.error('markWizardVoiceChosen failed', e));
      writePick(null);
    } catch (e) {
      if (live.current) setSaveError(errorMessage(e));
      throw e;
    } finally {
      if (live.current) setSaving(false);
    }
  };

  return {
    load,
    ready,
    first,
    lang,
    languages,
    voiceLang: voiceLang ?? first,
    pickLanguage,
    selected,
    pick,
    preparing,
    saving,
    saveError,
    playback,
    listen,
    adopt,
    installed,
  };
}

export type VoiceChoiceState = ReturnType<typeof useVoiceChoice>;

/**
 * The install page's row: "Female voice" / "Male voice" for the voice's
 * language (a small language select beside them), Listen (once the model is
 * installed) and the credits, on one line; a line under it only for what
 * matters (no voice in the language, limits, a credit to give).
 */
export function VoiceChoice({
  choice,
  disabled = false,
  labelledBy,
}: {
  choice: VoiceChoiceState;
  disabled?: boolean;
  /** The id of a heading that names the choice; without it, its own label. */
  labelledBy?: string;
}) {
  const {
    load,
    ready,
    first,
    lang,
    languages,
    voiceLang,
    pickLanguage,
    selected,
    pick,
    preparing,
    saving,
    saveError,
    playback,
    listen,
    installed,
  } = choice;

  if (load.state === 'error') {
    return (
      <p className="field-error setup-voice" role="alert">
        {t.loadError} {load.error}
      </p>
    );
  }

  // One voice per gender in the language (Kokoro, the fallback, has more:
  // its first of each).
  const inLang: ReadyVoice[] = [];
  // The model's default voice for the language first (Pocket TTS's voices
  // state no gender for every one).
  const byDefault = ready?.voices.find((x) => x.language === voiceLang && x.isDefault);
  if (byDefault && !byDefault.gender) inLang.push(byDefault);
  for (const g of GENDERS) {
    const v = ready?.voices.find((x) => x.language === voiceLang && x.gender === g);
    if (v) inLang.push(v);
  }
  for (const v of ready?.voices ?? []) {
    if (v.language === voiceLang && !v.gender && inLang.length === 0) inLang.push(v);
  }
  // A voice picked earlier that is not the language's first of its gender.
  const picked = ready?.voices.find((v) => v.key === selected);
  if (picked && picked.language === voiceLang && !inLang.includes(picked)) inLang.push(picked);

  const label = (v: ReadyVoice) =>
    ready?.model === 'zonos3-mini' && v.gender ? (t.gender[v.gender] ?? v.label) : v.label;
  const isPlaying = selected !== null && playback.playing === selected;
  const isPreparing = selected !== null && preparing === selected;
  const canListen = installed && ready !== null && selected !== null && selected !== CURRENT;
  const siwis = selected === 'kokoro:ff_siwis';
  const off = !ready || saving || disabled;

  return (
    <div className="setup-voice">
      {!labelledBy && (
        <span className="field-label" id="setup-voice-label">
          {t.label}
        </span>
      )}
      <div className="setup-voice-controls">
        <div
          className="segmented"
          role="radiogroup"
          aria-labelledby={labelledBy ?? 'setup-voice-label'}
          title={labelledBy ? t.hint : undefined}>
          {!ready && (
            <span className="segment" aria-hidden="true">
              …
            </span>
          )}
          {inLang.map((v) => (
            <button
              key={v.key}
              type="button"
              role="radio"
              aria-checked={selected === v.key}
              className={selected === v.key ? 'segment is-selected' : 'segment'}
              disabled={off}
              title={v.label}
              onClick={() => pick(v.key)}>
              {label(v)}
            </button>
          ))}
          {ready?.current && !ready.currentKey && (
            <button
              type="button"
              role="radio"
              aria-checked={selected === CURRENT}
              className={selected === CURRENT ? 'segment is-selected' : 'segment'}
              disabled={off}
              onClick={() => pick(CURRENT)}>
              {t.currentNamed(ready.current.name)}
            </button>
          )}
        </div>
        {languages.length > 1 && (
          <select
            className="setup-voice-language"
            aria-label={t.languageLabel}
            title={t.languageLabel}
            value={voiceLang}
            disabled={off}
            onChange={(e) => pickLanguage(e.target.value)}>
            {[first, ...languages.filter((l) => l !== first)].map((code) => (
              <option key={code} value={code}>
                {capitalised(languageLabel(code))}
              </option>
            ))}
          </select>
        )}
        {/* Nothing to hear before the model is installed: no Listen yet. */}
        {installed && (
          <button
            type="button"
            className="button"
            aria-label={
              selected && picked ? (isPlaying ? t.stop : t.listenLabel(label(picked))) : undefined
            }
            onClick={() => void listen()}
            disabled={!canListen || saving || (preparing !== null && !isPreparing)}>
            {isPreparing ? <Spinner /> : <Icon name={isPlaying ? 'stop' : 'play'} />}
            {isPreparing ? t.preparing : isPlaying ? t.stop : t.listen}
          </button>
        )}
        {ready?.model === 'zonos3-mini' && <DefaultVoiceCreditsButton />}
      </div>
      {(() => {
        // What the choice is for is the heading's tooltip when there is one;
        // the line stays for what the user must know.
        const notes = [
          ready && first !== lang ? t.noVoiceForLanguage(languageLabel(lang)) : null,
          picked?.limits ? t.limited : null,
          siwis ? t.siwisCredit : labelledBy ? null : t.hint,
        ].filter(Boolean);
        return notes.length > 0 && <p className="field-hint">{notes.join(' ')}</p>;
      })()}
      {playback.error && (
        <p className="field-error" role="alert">
          {t.playFailed(playback.error)}
        </p>
      )}
      {saveError && (
        <p className="field-error" role="alert">
          {saveError}
        </p>
      )}
    </div>
  );
}
