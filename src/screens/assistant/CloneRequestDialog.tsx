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

import {useEffect, useId, useRef, useState, type ReactNode} from 'react';
import {
  endsPlayback,
  onPlaybackEnded,
  playCloneRequest,
  stopPlayback,
  type CloneRequest,
  type ModelInfo,
  type Voice,
  type VoiceStage,
} from '../../lib/api';
import {errorMessage, formatDuration, formatTenths} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';
import {Icon, Spinner} from '../../components/Icon';
import {Modal} from '../../components/Modal';
import {ConflictLines} from '../../components/NameConflict';
import {cleanName, VoiceNameField} from '../../components/VoiceNameField';
import {nameConflicts} from '../../lib/voiceGroups';
import {Notice} from '../../components/Notice';
import {languageName, strings} from '../../i18n';
import type {CloneRequests} from './useCloneRequests';
import {useNow} from './useNow';

const t = strings.assistant;

/** The take is cut to this much speech at approval, like a recorded one. */
const KEPT_SECS = 10;

const STAGES_WITH_TRANSCRIPT: VoiceStage[] = [
  'starting-engine',
  'loading-model',
  'transcribing',
  'cloning',
];
const STAGES: VoiceStage[] = ['starting-engine', 'loading-model', 'cloning'];

function Fact({label, children}: {label: string; children: ReactNode}) {
  return (
    <div className="request-fact">
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

/** What the agent sent, to check before answering. Agent text is plain text. */
function RequestFacts({request, model}: {request: CloneRequest; model: ModelInfo | null}) {
  const transcript = request.transcript?.trim() ?? '';
  return (
    <dl className="request-facts">
      <Fact label={t.fieldName}>
        <span className="request-name">{request.name}</span>
      </Fact>
      <Fact label={t.fieldLanguage}>{languageName(request.language) ?? request.language}</Fact>
      <Fact label={t.fieldModel}>{model?.name ?? request.model}</Fact>
      <Fact label={t.fieldDuration}>
        <span className="tabular">{formatTenths(request.durationSecs)}</span>
        {request.durationSecs > KEPT_SECS && (
          <span className="muted small request-note">{t.cutNote}</span>
        )}
      </Fact>
      <Fact label={t.fieldFile}>
        <span className="artifact-path request-path">{request.sourcePath}</span>
      </Fact>
      <Fact label={t.fieldTranscript}>
        {transcript ? (
          <blockquote className="request-transcript">{transcript}</blockquote>
        ) : (
          <span className="muted">
            {model && !model.needsTranscript ? t.transcriptNotNeeded : t.transcriptNone}
          </span>
        )}
      </Fact>
    </dl>
  );
}

/** Progress of an approved request, as in the New voice flow. */
function Progress({
  stages,
  stage,
  message,
}: {
  stages: VoiceStage[];
  stage: VoiceStage | null;
  message: string | null;
}) {
  // Until the first event arrives, the engine is starting.
  const found = stage ? stages.indexOf(stage) : 0;
  const current = found < 0 ? 0 : found;
  return (
    <ol className="stages" aria-busy="true">
      {stages.map((s, i) => {
        const state = i < current ? 'done' : i === current ? 'running' : 'pending';
        return (
          <li key={s} className={`stage stage-${state}`}>
            <span className="stage-icon" aria-hidden="true">
              {state === 'running' ? (
                <Spinner />
              ) : state === 'done' ? (
                <Icon name="check" />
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
  );
}

/**
 * The answer to one pending request: listen, consent, approve or reject.
 * Mounted per request (keyed by id), so the consent box starts unticked for
 * each one.
 */
function Review({
  request,
  model,
  models,
  voices,
  assistantVoiceId,
  canListen,
  otherCloning,
  rejecting,
  onApprove,
  onReject,
  onLater,
}: {
  request: CloneRequest;
  model: ModelInfo | null;
  models: ModelInfo[];
  /** A voice of the request's name and model already there is a conflict. */
  voices: Voice[];
  assistantVoiceId: string | null;
  canListen: boolean;
  otherCloning: boolean;
  rejecting: boolean;
  /** `name`: another name (keep both); `replace`: the voice overwritten. */
  onApprove: (opts: {name: string | null; replace: string | null}) => void;
  onReject: () => void;
  onLater: () => void;
}) {
  const [consent, setConsent] = useState(false);
  /**
   * The request's name already exists with its model: the user overwrites
   * that voice (its own box ticked) or keeps both under another name. The
   * agent can never choose: only these clicks.
   */
  const conflicts = nameConflicts(voices, request.name, [request.model]);
  const [resolve, setResolve] = useState<'overwrite' | 'rename' | null>(null);
  const [sure, setSure] = useState(false);
  const [otherName, setOtherName] = useState('');
  const renamed = cleanName(otherName);
  const stillTaken = renamed !== null && nameConflicts(voices, renamed, [request.model]).length > 0;
  const settled =
    conflicts.length === 0 ||
    (resolve === 'overwrite' && sure) ||
    (resolve === 'rename' && renamed !== null && !stillTaken);
  const [listening, setListening] = useState(false);
  const [listenError, setListenError] = useState<string | null>(null);
  const listeningRef = useRef(false);
  const consentId = useId();
  const now = useNow(1000);

  const setPlaying = (p: boolean) => {
    listeningRef.current = p;
    setListening(p);
  };

  /** The playback this dialog started: only its end stops the button. */
  const playbackRef = useRef<number | null>(null);
  useBackendEvent(onPlaybackEnded, (e) => {
    if (endsPlayback(e, playbackRef.current)) setPlaying(false);
  });

  // Leaving the request (answered, expired, dialog closed) stops its sound.
  useEffect(
    () => () => {
      if (listeningRef.current) stopPlayback().catch(() => {});
    },
    [],
  );

  // A recording started elsewhere must not pick this sound up.
  useEffect(() => {
    if (!canListen && listeningRef.current) stopPlayback().catch(() => {});
  }, [canListen]);

  const toggleListen = () => {
    setListenError(null);
    if (listening) {
      stopPlayback().catch((e) => setListenError(errorMessage(e)));
      return;
    }
    playCloneRequest(request.id)
      .then((id) => {
        playbackRef.current = id;
        setPlaying(true);
      })
      .catch((e) => {
        setPlaying(false);
        setListenError(errorMessage(e));
      });
  };

  const modelMissing = model !== null && !model.installed;
  const left = Math.max(0, (request.expiresAt - now) / 1000);
  const canApprove = consent && settled && !modelMissing && !otherCloning && !rejecting;

  return (
    <>
      <div className="modal-body request-review">
        <p className="request-who">{t.dialogWho}</p>
        <Notice tone="warning">{t.dialogWarning}</Notice>

        <div className="request-listen">
          <button
            type="button"
            className="button"
            onClick={toggleListen}
            disabled={!canListen && !listening}
            aria-describedby={canListen ? undefined : `${consentId}-listen`}>
            <Icon name={listening ? 'stop' : 'play'} size={16} />
            {listening ? t.stopListening : t.listen}
          </button>
          <span className="muted small tabular" aria-live="off">
            {t.timeLeft(formatDuration(left))}
          </span>
        </div>
        {!canListen && (
          <p id={`${consentId}-listen`} className="muted small">
            {t.listenDuringRecording}
          </p>
        )}
        {listenError && (
          <Notice tone="error" title={strings.common.errorTitle}>
            {listenError}
          </Notice>
        )}

        <RequestFacts request={request} model={model} />

        {modelMissing && model && (
          <Notice tone="warning">{t.modelNotInstalled(model.name)}</Notice>
        )}
        {otherCloning && <Notice tone="info">{t.otherCloning}</Notice>}

        {conflicts.length > 0 && (
          <div className="field">
            <p>{strings.voices.conflictLead(request.name)}</p>
            <ConflictLines
              conflicts={conflicts}
              models={models}
              assistantVoiceId={assistantVoiceId}
              name={request.name}
            />
            <label className="checkbox">
              <input
                type="radio"
                name={`${consentId}-conflict`}
                checked={resolve === 'rename'}
                onChange={() => setResolve('rename')}
              />
              <span>{strings.voices.conflictKeepBoth}</span>
            </label>
            {resolve === 'rename' && (
              <>
                <VoiceNameField value={otherName} onChange={setOtherName} showError={otherName !== ''} />
                {stillTaken && <Notice tone="warning">{strings.voices.conflictAnotherName}</Notice>}
              </>
            )}
            <label className="checkbox">
              <input
                type="radio"
                name={`${consentId}-conflict`}
                checked={resolve === 'overwrite'}
                onChange={() => setResolve('overwrite')}
              />
              <span>{strings.voices.conflictOverwrite}</span>
            </label>
            {resolve === 'overwrite' && (
              <label className="checkbox">
                <input type="checkbox" checked={sure} onChange={(e) => setSure(e.target.checked)} />
                <span>{strings.voices.conflictCheck}</span>
              </label>
            )}
          </div>
        )}

        <div className="consent">
          <label className="checkbox">
            <input
              id={consentId}
              type="checkbox"
              checked={consent}
              disabled={rejecting}
              onChange={(e) => setConsent(e.target.checked)}
            />
            <span>{t.consent}</span>
          </label>
          <p className="muted small consent-rule">{strings.newVoice.consentVideoRule}</p>
          {!consent && (
            <p id={`${consentId}-hint`} className="muted small">
              {t.consentNeeded}
            </p>
          )}
        </div>
      </div>
      <footer className="modal-actions request-actions">
        <button type="button" className="button button-ghost" onClick={onLater} autoFocus>
          {t.later}
        </button>
        <span className="spacer" />
        <button type="button" className="button" onClick={onReject} disabled={rejecting}>
          {rejecting && <Spinner size={16} />}
          {t.reject}
        </button>
        <button
          type="button"
          className="button button-primary"
          onClick={() =>
            onApprove(
              conflicts.length === 0
                ? {name: null, replace: null}
                : resolve === 'overwrite'
                  ? {name: null, replace: conflicts[0].id}
                  : {name: renamed, replace: null},
            )
          }
          disabled={!canApprove}
          aria-describedby={consent ? undefined : `${consentId}-hint`}>
          {t.approve}
        </button>
      </footer>
    </>
  );
}

/**
 * The approval dialog for agents' clone requests, one at a time and counted.
 * Opened only by the user (banner, rail badge, Assistant screen), never by
 * itself: it must not land on a recording or a confirmation.
 */
export function CloneRequestDialog({
  clones,
  models,
  voices,
  assistantVoiceId,
  canListen,
  onOpenVoices,
}: {
  clones: CloneRequests;
  models: ModelInfo[];
  voices: Voice[];
  assistantVoiceId: string | null;
  /** False while a recording runs: playing a sound would end up in it. */
  canListen: boolean;
  onOpenVoices: () => void;
}) {
  const {current, approval, pending, position, expired, actionError} = clones;
  if (!clones.open || !current) return null;

  const model = models.find((m) => m.id === current.model) ?? null;
  const mine = approval?.id === current.id ? approval : null;
  const otherCloning = approval?.phase === 'cloning' && approval.id !== current.id;
  const morePending = pending.some((r) => r.id !== current.id);

  let title = t.dialogTitle;
  let body: ReactNode;

  if (mine?.phase === 'cloning') {
    title = t.cloningTitle(current.name);
    // Without a transcript a model that needs one gets it from Whisper.
    const stages =
      current.transcript === null && model?.needsTranscript !== false
        ? STAGES_WITH_TRANSCRIPT
        : STAGES;
    body = (
      <>
        <div className="modal-body">
          <Progress stages={stages} stage={mine.stage} message={mine.message} />
        </div>
        <footer className="modal-actions">
          <button type="button" className="button" onClick={clones.close} autoFocus>
            {strings.common.close}
          </button>
        </footer>
      </>
    );
  } else if (mine?.phase === 'done') {
    const voice = voices.find((v) => v.id === mine.voiceId);
    title = t.doneTitle(voice?.name ?? current.name);
    body = (
      <>
        <div className="modal-body">
          <Notice tone="success">{t.doneBody}</Notice>
        </div>
        <footer className="modal-actions">
          <button
            type="button"
            className="button"
            onClick={() => {
              clones.close();
              onOpenVoices();
            }}>
            {t.openVoices}
          </button>
          {morePending ? (
            <button type="button" className="button button-primary" onClick={clones.next} autoFocus>
              {t.next}
            </button>
          ) : (
            <button type="button" className="button button-primary" onClick={clones.close} autoFocus>
              {strings.common.close}
            </button>
          )}
        </footer>
      </>
    );
  } else if (mine?.phase === 'failed') {
    title = t.failedTitle;
    body = (
      <>
        <div className="modal-body">
          <Notice tone="error" title={t.failedBody}>
            {mine.error}
          </Notice>
        </div>
        <footer className="modal-actions">
          {morePending ? (
            <button type="button" className="button button-primary" onClick={clones.next} autoFocus>
              {t.next}
            </button>
          ) : (
            <button type="button" className="button button-primary" onClick={clones.close} autoFocus>
              {strings.common.close}
            </button>
          )}
        </footer>
      </>
    );
  } else {
    body = (
      <>
        {(expired || actionError) && (
          <div className="modal-body request-notices">
            {expired && (
              <Notice tone="info">{t.expiredNotice(expired)}</Notice>
            )}
            {actionError && (
              <Notice tone="error" title={t.actionError}>
                {actionError}
              </Notice>
            )}
          </div>
        )}
        <Review
          key={current.id}
          request={current}
          model={model}
          models={models}
          voices={voices}
          assistantVoiceId={assistantVoiceId}
          canListen={canListen}
          otherCloning={otherCloning}
          rejecting={clones.rejecting}
          onApprove={(opts) => clones.approve(current, opts)}
          onReject={() => clones.reject(current)}
          onLater={clones.close}
        />
      </>
    );
  }

  return (
    <Modal
      title={title}
      kicker={
        current.state === 'pending' && pending.length > 1 && position > 0
          ? t.dialogCount(position, pending.length)
          : undefined
      }
      onClose={clones.close}
      bare>
      {body}
    </Modal>
  );
}
