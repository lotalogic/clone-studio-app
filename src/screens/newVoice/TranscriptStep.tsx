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

import {useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode} from 'react';
import {playClip, transcribeReference, type SttModelInfo, type Transcription} from '../../lib/api';
import {errorMessage, formatDuration, formatTenths} from '../../lib/format';
import {useElapsed, useReportBusy, type BusyReason} from '../../lib/hooks';
import {isMac} from '../../lib/platform';
import type {Language} from '../../lib/scripts';
import {Icon, Spinner} from '../../components/Icon';
import {Notice} from '../../components/Notice';
import {Screen} from '../../components/Screen';
import {TranscriptionTiming} from '../../components/TranscriptionTiming';
import {strings} from '../../i18n';
import {usePlayback} from './usePlayback';

const t = strings.newVoice;

/**
 * Alt+P (⌥P): no browser or OS default inside a text field, the same
 * physical key on QWERTY, AZERTY and QWERTZ (matched by `code`, so macOS's
 * "π" is never typed), and AltGr (Ctrl+Alt on Windows) is left alone.
 */
const isListenShortcut = (e: KeyboardEvent) =>
  e.code === 'KeyP' && e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey;

/**
 * Listening to the exact audio that was transcribed and will be cloned (the
 * reference as stored: trimmed and cut, or kept whole, or the cleaned
 * version if chosen), while correcting the text: the button never takes the
 * focus (the caret and selection stay), typing does not stop the sound, and
 * the shortcut works from the text field.
 */
function ReferenceListen({secs, playback}: {secs: number; playback: ReturnType<typeof usePlayback>}) {
  const listening = playback.playing === 'reference';
  const shortcut = isMac ? t.listenShortcutMac : t.listenShortcutOther;
  const toggle = useRef(() => {});
  useLayoutEffect(() => {
    toggle.current = () => void playback.toggle('reference', secs, () => playClip('reference'));
  });
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!isListenShortcut(e) || e.repeat) return;
      e.preventDefault();
      toggle.current();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);
  const label = listening ? t.stopReference : t.listenReference;
  return (
    <div className="reference-listen">
      <button
        type="button"
        className="button button-small"
        // Keeps the focus, caret and selection in the text field.
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => toggle.current()}
        aria-keyshortcuts="Alt+P"
        title={`${label} (${shortcut})`}>
        <Icon name={listening ? 'stop' : 'play'} size={14} />
        {label}
      </button>
      <span className="muted small tabular">{t.referenceLength(formatTenths(secs))}</span>
      <progress
        className="bar bar-thin reference-progress"
        max={1}
        value={listening ? playback.fraction : 0}
        aria-hidden="true"
      />
      <span className="muted small reference-listen-hint">{t.listenReferenceHint(shortcut)}</span>
      {playback.error && <span className="field-error">{playback.error}</span>}
    </div>
  );
}

export interface Transcript {
  text: string;
  /** Whisper returned nothing for this take. */
  nothingRecognised: boolean;
  /** What the model returned, with its timings. */
  heard: Transcription | null;
}

type Phase = 'running' | 'error' | 'ready';

/**
 * Free speech and video modes: Whisper writes down what was said, and the
 * user checks it, because the clone is only as good as the match between text
 * and audio.
 */
export function TranscriptStep({
  kicker,
  fromVideo,
  cut,
  referenceSecs,
  language,
  sttModels,
  transcript,
  onTranscript,
  onBusy,
  onBack,
  onRecordAgain,
  onContinue,
  footerStart,
}: {
  kicker: string;
  /** The take was cut from a video: someone else speaks, so word it so. */
  fromVideo: boolean;
  /** Speech past 10 s was dropped: its words must not be typed back in. */
  cut: boolean;
  /** Length of the reference clip, for its Listen button. */
  referenceSecs: number;
  language: Language;
  /** To name the speech-to-text model in the timing line. */
  sttModels: SttModelInfo[];
  /** null until this take has been transcribed. */
  transcript: Transcript | null;
  onTranscript: (t: Transcript) => void;
  onBusy: (reason: BusyReason | null) => void;
  onBack: () => void;
  onRecordAgain: () => void;
  onContinue: () => void;
  footerStart: ReactNode;
}) {
  const [phase, setPhase] = useState<Phase>(transcript ? 'ready' : 'running');
  const [error, setError] = useState<string | null>(null);
  const [typing, setTyping] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const started = useRef(-1);
  const textRef = useRef<HTMLTextAreaElement>(null);
  const textId = useId();
  const elapsed = useElapsed(phase === 'running');
  // Stops on unmount: leaving the step or starting to clone.
  const playback = usePlayback();
  const leave = (go: () => void) => () => {
    playback.stop();
    go();
  };
  const w = fromVideo
    ? {
        title: t.transcriptTitleVideo,
        transcribing: t.transcribingVideo,
        label: t.transcriptLabelVideo,
        hint: t.transcriptHintVideo,
        nothingHint: t.nothingRecognisedHintVideo,
        required: t.transcriptRequiredVideo,
        again: t.chooseAnotherMoment,
      }
    : {
        title: t.transcriptTitle,
        transcribing: t.transcribing,
        label: t.transcriptLabel,
        hint: t.transcriptHint,
        nothingHint: t.nothingRecognisedHint,
        required: t.transcriptRequired,
        again: t.recordAgain,
      };

  useReportBusy(phase === 'running' ? 'transcribing' : null, onBusy);

  const report = useRef(onTranscript);
  useLayoutEffect(() => {
    report.current = onTranscript;
  });

  useEffect(() => {
    if (phase !== 'running') return;
    // Guards against the second effect run in StrictMode.
    if (started.current === attempt) return;
    started.current = attempt;
    transcribeReference(language.id)
      .then((heard) => {
        const clean = heard.text.trim();
        report.current({text: clean, nothingRecognised: clean === '', heard});
        setPhase('ready');
      })
      .catch((e) => {
        setError(errorMessage(e));
        setPhase('error');
      });
  }, [phase, attempt, language.id]);

  useEffect(() => {
    if (typing) textRef.current?.focus();
  }, [typing]);

  const retry = () => {
    setError(null);
    setPhase('running');
    setAttempt((n) => n + 1);
  };

  const showEditor =
    phase === 'ready' && transcript !== null && (!transcript.nothingRecognised || typing ||
      transcript.text !== '');
  const blank = !transcript || transcript.text.trim() === '';

  return (
    <Screen
      kicker={kicker}
      title={w.title}
      actions={
        <>
          {footerStart}
          <button
            type="button"
            className="button"
            onClick={leave(onBack)}
            disabled={phase === 'running'}>
            {strings.common.back}
          </button>
          <span className="spacer" />
          {phase === 'error' && (
            <button type="button" className="button button-primary" onClick={retry} autoFocus>
              <Icon name="refresh" />
              {strings.common.retry}
            </button>
          )}
          {showEditor && (
            <button
              type="button"
              className="button button-primary"
              onClick={leave(onContinue)}
              disabled={blank}
              aria-describedby={blank ? `${textId}-required` : undefined}>
              {t.createVoice}
            </button>
          )}
        </>
      }>
      {phase === 'running' && (
        <div className="progress-block" role="status">
          <div className="progress-line">
            <Spinner size={16} />
            <span>{w.transcribing}</span>
            <span className="tabular muted">{formatDuration(elapsed)}</span>
          </div>
          <p className="muted small">{t.transcribingFirst}</p>
        </div>
      )}

      {phase === 'error' && (
        <Notice tone="error" title={t.transcribeError}>
          {error}
        </Notice>
      )}

      {phase === 'ready' && referenceSecs > 0 && (
        <ReferenceListen secs={referenceSecs} playback={playback} />
      )}

      {phase === 'ready' && transcript?.nothingRecognised && !showEditor && (
        <Notice tone="warning" title={t.nothingRecognised}>
          <p className="notice-text">{w.nothingHint}</p>
          <div className="notice-buttons">
            <button type="button" className="button" onClick={leave(onRecordAgain)} autoFocus>
              <Icon name="refresh" />
              {w.again}
            </button>
            <button type="button" className="button" onClick={() => setTyping(true)}>
              {t.typeItMyself}
            </button>
          </div>
        </Notice>
      )}

      {showEditor && transcript && (
        <div className="field">
          <label htmlFor={textId}>{w.label}</label>
          <div className="composer">
            <textarea
              ref={textRef}
              id={textId}
              className="transcript"
              value={transcript.text}
              onChange={(e) => onTranscript({...transcript, text: e.target.value})}
              lang={language.id}
              spellCheck
              aria-describedby={`${textId}-hint`}
            />
          </div>
          <span id={`${textId}-hint`} className="field-hint">
            {cut ? `${w.hint} ${t.transcriptCutHint}` : w.hint}
          </span>
          {blank && (
            <span id={`${textId}-required`} className="field-error">
              {w.required}
            </span>
          )}
          {transcript.heard && (
            <TranscriptionTiming heard={transcript.heard} models={sttModels} />
          )}
        </div>
      )}
    </Screen>
  );
}
