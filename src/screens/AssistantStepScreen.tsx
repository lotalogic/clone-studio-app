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

import {useCallback, useEffect, useRef, useState} from 'react';
import {
  getSettingsDocument,
  hushAssistantIntro,
  listReadyVoices,
  prepareAssistantIntro,
  onBrainChosen,
  sayAssistantIntro,
  setAssistantDeclined,
  startAssistantSetup,
  updateSettings,
  type Voice,
} from '../lib/api';
import {errorMessage} from '../lib/format';
import {useBackendEvent} from '../lib/hooks';
import {Spinner} from '../components/Icon';
import {Screen} from '../components/Screen';
import {strings} from '../i18n';
import {StagePanel, StagePresence} from './assistant/StagePanel';
import {useBrain} from './assistant/useBrain';
import {VoiceChoice, defaultReadyKey, useVoiceChoice} from './VoiceChoice';
import type {HandsFree} from './assistant/useHandsFree';

const t = strings.assistantStep;

/** The line's generation started ahead, awaited before the page says it. */
let introPrepared: Promise<unknown> = Promise.resolve();

/**
 * Starts generating the page's line with the voice it will preselect, from
 * an earlier wizard step: the model loads and generates while the user is
 * busy there, and the page then speaks without a wait.
 */
export function prepareIntro() {
  introPrepared = listReadyVoices()
    .then((ready) => {
      const key = ready.installed ? defaultReadyKey(ready) : null;
      return key ? prepareAssistantIntro(t.intro, key) : false;
    })
    .catch((e) => console.error('prepareAssistantIntro failed', e));
}

/** Where the wizard goes once this page is answered. */
export type AssistantStepEnd = 'declined' | 'assistant' | 'settings';

/**
 * The wizard's last page: does the user want the assistant? "No" finishes
 * the wizard with the assistant off (nothing listens, nothing is said; the
 * Assistant destination offers the same choice later). "Yes" shows the
 * brain choice right here: the stage's own `choose_brain` setup in its
 * frame, the one code path that installs a vendor's program (after the
 * trusted confirmation showing the exact command), guides its sign-in and
 * then offers the model, recommended one selected. Its end
 * (`onBrainChosen`) finishes the wizard into the Assistant; a provider that
 * needs a key sends the user to the Assistant's settings
 * (`onShowView`, handled by the app).
 *
 * Last of the wizard, so the voice and the audio devices already work when
 * the setup speaks its first question.
 *
 * The assistant has no default name: "Yes" first asks what it should be
 * called (the field focused, Continue only once it holds a name, saved
 * through the settings document as the user's change) and which voice it
 * speaks with (a ready-made voice of the installed model, female or male,
 * in a language; it serves the assistant only, so it is asked here and not
 * on the install page), then shows the brain choice. A replay shows the
 * current name and voice, to keep or change. "No" asks neither: the voice
 * step stays open (`init.voice`) for when the assistant is set up later.
 */
export function AssistantStepScreen({
  voices,
  handsFree,
  onFinish,
}: {
  voices: Voice[];
  handsFree: HandsFree;
  onFinish: (end: AssistantStepEnd) => void;
}) {
  const [choice, setChoice] = useState<'yes' | 'no' | null>(null);
  const [started, setStarted] = useState(false);
  const [finishing, setFinishing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const brain = useBrain(voices, false);
  const done = useRef(false);
  const [name, setName] = useState('');
  const [named, setNamed] = useState(false);
  const [savingName, setSavingName] = useState(false);
  const [nameError, setNameError] = useState<string | null>(null);
  const typed = useRef(false);
  // The installed model's ready-made voices: the model is installed by now.
  const voice = useVoiceChoice(true);
  // The name follows the voice's gender while the user has not typed one:
  // the default of the other gender is replaced too, a name of their own never.
  const gender = voice.ready?.voices.find((v) => v.key === voice.selected)?.gender;
  useEffect(() => {
    if (typed.current || (gender !== 'female' && gender !== 'male')) return;
    const defaults = t.defaultName;
    setName((n) => (n.trim() === '' || Object.values(defaults).includes(n.trim()) ? defaults[gender] : n));
  }, [gender]);

  // A name given before (a replay of the first run) is shown, never waited
  // for: the field works at once. An unset name (empty) leaves the default
  // that follows the voice, which may have been filled in first.
  useEffect(() => {
    let live = true;
    getSettingsDocument()
      .then((doc) => {
        const entry = doc.sections.flatMap((s) => s.settings).find((e) => e.key === 'assistant.name');
        if (live && !typed.current && typeof entry?.value === 'string' && entry.value.trim() !== '')
          setName(entry.value);
      })
      .catch((e) => console.error('getSettingsDocument failed', e));
    return () => {
      live = false;
    };
  }, []);

  const finish = (end: AssistantStepEnd) => {
    if (done.current) return;
    done.current = true;
    setFinishing(true);
    setError(null);
    setAssistantDeclined(end === 'declined')
      .catch((e) => console.error('setAssistantDeclined failed', e))
      .finally(() => onFinish(end));
  };

  useBackendEvent(onBrainChosen, () => {
    if (choice === 'yes') finish('assistant');
  });

  const startSetup = () => {
    if (started) return;
    setStarted(true);
    startAssistantSetup().catch((e) => setError(errorMessage(e)));
  };

  // The page's own line, said once with the assistant's voice, or, before
  // one is chosen (this page chooses it), with the ready-made voice
  // preselected here, once the choice has loaded; the caption shows it
  // whether or not it could be said. An answer or leaving the page hushes
  // it; the hush on leaving waits a tick so a development remount of the
  // same page does not cut it.
  const spoke = useRef(false);
  const mounted = useRef(false);
  const preselected = voice.ready?.voices.some((v) => v.key === voice.selected) ? voice.selected : null;
  const choiceSettled = voice.load.state !== 'loading' && (voice.ready === null || voice.selected !== null);
  // Until the line sounds (the voice model loads and generates it the first
  // time, several seconds), the page says that the voice is being prepared.
  const [preparing, setPreparing] = useState(true);
  useEffect(() => {
    if (choice !== null) setPreparing(false);
    if (spoke.current || !choiceSettled || choice !== null) return;
    spoke.current = true;
    introPrepared
      .then(() => sayAssistantIntro(t.intro, preselected))
      .catch((e) => console.error('sayAssistantIntro failed', e))
      .finally(() => {
        if (mounted.current) setPreparing(false);
      });
  }, [choiceSettled, preselected, choice]);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      setTimeout(() => {
        if (!mounted.current) void hushAssistantIntro().catch(() => undefined);
      }, 0);
    };
  }, []);

  const choose = (next: 'yes' | 'no') => {
    void hushAssistantIntro().catch(() => undefined);
    setChoice(next);
    if (next === 'yes' && named) startSetup();
  };

  const saveName = () => {
    const value = name.trim();
    if (!value || savingName) return;
    setSavingName(true);
    setNameError(null);
    updateSettings({'assistant.name': value})
      .then(async (r) => {
        if (!r.applied) {
          setNameError(t.nameInvalid);
          return;
        }
        // The voice's failure is shown under its choice (`saveError`).
        try {
          await voice.adopt();
        } catch {
          return;
        }
        setNamed(true);
        startSetup();
      })
      .catch((e) => setNameError(errorMessage(e)))
      .finally(() => setSavingName(false));
  };
  const voiceBusy = voice.saving || voice.load.state === 'loading';

  const shown = useCallback(() => {}, []);
  const canFinish = choice === 'no' || (choice === 'yes' && named && brain.ready);
  const compact = choice === 'yes';

  const answers = (
    <fieldset className={compact ? 'mode-switch assistant-step-choice is-compact' : 'mode-switch assistant-step-choice'}>
      <legend className="visually-hidden">{t.label}</legend>
      {(['yes', 'no'] as const).map((k) => (
        <label key={k} className="mode-option">
          <input
            type="radio"
            name="assistant-step"
            value={k}
            checked={choice === k}
            disabled={finishing}
            onChange={() => choose(k)}
          />
          <span className="mode-name">{k === 'yes' ? t.yes : t.no}</span>
          {!compact && <span className="mode-hint">{k === 'yes' ? t.yesHint : t.noHint}</span>}
        </label>
      ))}
    </fieldset>
  );

  return (
    <Screen
      title={t.title}
      // Answered "yes": one line holds the title, the two answers as short
      // buttons and, at its end, the assistant's voice animation (drawn by
      // the stage page itself, outside the stage's frame, which then takes
      // everything under that line).
      beside={
        compact ? (
          <>
            {answers}
            <span className="spacer" />
            {started && <StagePresence className="assistant-step-presence" />}
          </>
        ) : undefined
      }
      lead={undefined}
      actions={
        <>
          {choice === 'yes' && named && !brain.ready && <span className="muted small">{t.waiting}</span>}
          <span className="spacer" />
          <button
            type="button"
            className="button button-primary"
            disabled={!canFinish || finishing}
            onClick={() => finish(choice === 'no' ? 'declined' : 'assistant')}>
            {/* The setup under way is why "Finish" waits. */}
            {(finishing || (choice === 'yes' && named && !brain.ready)) && <Spinner />}
            {t.finish}
          </button>
        </>
      }>
      {!compact && (
        <div className="assistant-step-intro">
          <StagePresence className={preparing ? 'assistant-step-intro-presence is-preparing' : 'assistant-step-intro-presence'} />
          <p className="assistant-step-intro-status muted small" aria-live="polite">
            {preparing && (
              <>
                <Spinner size={14} />
                {t.introPreparing}
              </>
            )}
          </p>
          <p className="assistant-step-intro-caption">{t.intro}</p>
        </div>
      )}
      {!compact && answers}
      {choice === 'yes' && !named && (
        <form
          className="assistant-step-name"
          onSubmit={(e) => {
            e.preventDefault();
            saveName();
          }}>
          <div className="assistant-step-voice" role="group" aria-labelledby="assistant-step-voice-title">
            <span id="assistant-step-voice-title" className="field-label">
              {strings.voiceChoice.label}
            </span>
            <VoiceChoice
              choice={voice}
              disabled={savingName || finishing}
              labelledBy="assistant-step-voice-title"
            />
          </div>
          <label className="field">
            <span>{t.nameLabel}</span>
            <input
              type="text"
              className="input"
              value={name}
              maxLength={24}
              autoFocus
              disabled={savingName || finishing}
              aria-describedby="assistant-step-name-hint"
              onChange={(e) => {
                typed.current = true;
                setName(e.target.value);
                setNameError(null);
              }}
            />
          </label>
          <p id="assistant-step-name-hint" className="muted small">
            {t.nameHint}
          </p>
          {nameError && (
            <p className="field-error" role="alert">
              {nameError}
            </p>
          )}
          <button
            type="submit"
            className="button button-primary"
            disabled={!name.trim() || savingName || finishing || voiceBusy}
            aria-busy={savingName || voiceBusy}>
            {(savingName || voiceBusy) && <Spinner />}
            {t.nameContinue}
          </button>
        </form>
      )}
      {error && (
        <p className="field-error" role="alert">
          {error}
        </p>
      )}
      {/* Mounted once "yes" was chosen and kept: the setup's state lives on
          the stage, and the frame stays connected if the user looks at "no". */}
      {started && (
        <div className="assistant-step-stage" hidden={choice !== 'yes'}>
          <StagePanel
            active={choice === 'yes'}
            // No hands-free here: the setup is answered by clicks.
            ready={false}
            handsFree={handsFree}
            // The frame's document takes the keyboard once shown: a step
            // of the setup may hold a terminal the user types in.
            focusRequest={choice === 'yes' ? 1 : 0}
            presence="outside"
            onShown={shown}
            onOpenSettings={() => finish('settings')}
          />
        </div>
      )}
    </Screen>
  );
}
