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

import {useCallback, useEffect, useLayoutEffect, useRef, useState} from 'react';
import {
  createVoice,
  onVoiceProgress,
  recloneVoice,
  type ModelInfo,
  type ReferenceText,
  type ReferenceSource,
  type Voice,
  type VoiceStage,
} from '../../lib/api';
import {errorMessage, formatDuration} from '../../lib/format';
import {useBackendEvent, useElapsed, useReportBusy, type BusyReason} from '../../lib/hooks';
import {Icon, Spinner} from '../../components/Icon';
import {Notice} from '../../components/Notice';
import {Screen} from '../../components/Screen';
import {strings} from '../../i18n';
import {dropOriginals, MadeList, makeFromOriginal, type Made} from './MultiModel';

const t = strings.newVoice;

type Phase = 'working' | 'error' | 'made';

/**
 * Clones the voice, a new one or, with `voiceId`, an existing one in place;
 * there is no cancel, so the flow waits for the outcome.
 */
export function CloningStep({
  kicker,
  voiceId,
  name,
  language,
  model,
  reference,
  source,
  also = [],
  replace = {},
  keepOriginal = true,
  onBusy,
  onBack,
  onCreated,
}: {
  kicker: string;
  /** The voice to re-clone in place; null to create one. */
  voiceId: string | null;
  name: string;
  language: string;
  model: ModelInfo;
  /** null for a model that clones from the audio alone. */
  reference: ReferenceText | null;
  /** The video or file range the take came from; null for a recording. */
  source: ReferenceSource | null;
  /** More models to make a voice with each, from the same recording. */
  also?: ModelInfo[];
  /**
   * The voices of this name the new ones overwrite, by model id: only after
   * the user chose Overwrite on the name question.
   */
  replace?: Record<string, string>;
  /** Unticked: the recording is deleted once every voice is made. */
  keepOriginal?: boolean;
  onBusy: (reason: BusyReason | null) => void;
  onBack: () => void;
  onCreated: (voice: Voice) => void;
}) {
  const [phase, setPhase] = useState<Phase>('working');
  const [stage, setStage] = useState<VoiceStage | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [made, setMade] = useState<Made[] | null>(null);
  const elapsed = useElapsed(phase === 'working');
  const started = useRef(-1);
  const created = useRef(onCreated);
  useLayoutEffect(() => {
    created.current = onCreated;
  });

  useReportBusy(phase === 'working' ? 'cloning' : null, onBusy);

  // With a typed or checked transcript, or none needed, the backend has
  // nothing to transcribe.
  const stages: VoiceStage[] =
    reference?.kind === 'script'
      ? ['starting-engine', 'loading-model', 'transcribing', 'cloning']
      : ['starting-engine', 'loading-model', 'cloning'];

  useBackendEvent(onVoiceProgress, (p) => {
    setStage(p.stage);
    setMessage(p.message);
  });

  useEffect(() => {
    // Guards against the second effect run in StrictMode: cloning is costly.
    if (started.current === attempt) return;
    started.current = attempt;
    const several = !voiceId && also.length > 0;
    const run = voiceId
      ? recloneVoice(voiceId, reference, source)
      : createVoice(name, language, reference, model.id, source, replace[model.id] ?? null);
    run
      .then(async (voice) => {
        if (voiceId) {
          created.current(voice);
          return;
        }
        // One voice per model ticked, the others from the recording the
        // first one kept, one after the other; a failure stops none.
        let out: Made[] = [{model, voice, error: null}];
        if (several) {
          const text = reference?.kind === 'transcript' ? reference.text : null;
          out = out.concat(await makeFromOriginal(voice.id, name, also, text, replace));
        }
        if (!keepOriginal) await dropOriginals(out);
        if (several) {
          setMade(out);
          setPhase('made');
        } else {
          created.current(out[0].voice ?? voice);
        }
      })
      .catch((e) => {
        setError(errorMessage(e));
        setPhase('error');
      });
    // `also`, `replace` and `keepOriginal` are fixed while this step is shown.
  }, [attempt, voiceId, name, language, reference, model.id, source]);

  const retry = useCallback(() => {
    setError(null);
    setStage(null);
    setMessage(null);
    setPhase('working');
    setAttempt((n) => n + 1);
  }, []);

  // Until the first event arrives, the engine is starting.
  const found = stage ? stages.indexOf(stage) : 0;
  const current = found < 0 ? 0 : found;

  if (phase === 'made' && made) {
    const first = made.find((m) => m.voice)?.voice ?? null;
    return (
      <Screen
        kicker={kicker}
        title={strings.newVoice.madeTitle}
        actions={
          <>
            <span className="spacer" />
            <button
              type="button"
              className="button button-primary"
              onClick={() => first && created.current(first)}
              autoFocus>
              {strings.newVoice.madeContinue}
            </button>
          </>
        }>
        <MadeList made={made} />
      </Screen>
    );
  }

  return (
    <Screen
      kicker={kicker}
      title={voiceId ? t.recloningTitle : t.cloningTitle}
      lead={voiceId ? t.recloningLead(model.name) : t.cloningLead(model.name)}
      actions={
        phase === 'error' ? (
          <>
            <button type="button" className="button" onClick={onBack}>
              {strings.common.back}
            </button>
            <span className="spacer" />
            <button type="button" className="button button-primary" onClick={retry} autoFocus>
              <Icon name="refresh" />
              {t.retry}
            </button>
          </>
        ) : undefined
      }>
      <ol className="stages" aria-busy={phase === 'working'}>
        {stages.map((s, i) => {
          // Stages can be skipped (engine already running): anything before
          // the current one counts as done.
          const state =
            i < current
              ? 'done'
              : i === current
                ? phase === 'error'
                  ? 'error'
                  : 'running'
                : 'pending';
          return (
            <li key={s} className={`stage stage-${state}`}>
              <span className="stage-icon" aria-hidden="true">
                {state === 'running' ? (
                  <Spinner />
                ) : state === 'done' ? (
                  <Icon name="check" />
                ) : state === 'error' ? (
                  <Icon name="alert" />
                ) : (
                  <span className="dot" />
                )}
              </span>
              <div>
                <div className="stage-name">{strings.stages[s]}</div>
                {state === 'running' && message && (
                  <div className="stage-message">{message}</div>
                )}
              </div>
            </li>
          );
        })}
      </ol>
      {phase === 'working' && (
        <p className="elapsed tabular" aria-live="off">
          {t.cloningElapsed(formatDuration(elapsed))}
        </p>
      )}
      {phase === 'error' && (
        <Notice tone="error" title={strings.common.errorTitle}>
          {error}
        </Notice>
      )}
    </Screen>
  );
}
