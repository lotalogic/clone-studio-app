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
  onAudioLevel,
  onRecordingEnded,
  playClip,
  startRecording,
  stopMonitor,
  stopPlayback,
  stopRecording,
  type ClipInfo,
} from '../../lib/api';
import {errorMessage, formatDuration, formatSeconds} from '../../lib/format';
import {
  useBackendEvent,
  useElapsed,
  useMonitor,
  useReportBusy,
  type BusyReason,
} from '../../lib/hooks';
import type {Language} from '../../lib/scripts';
import {Icon, Spinner} from '../../components/Icon';
import {LevelMeter} from '../../components/LevelMeter';
import {Notice} from '../../components/Notice';
import {Screen} from '../../components/Screen';
import {languageName, strings} from '../../i18n';
import {
  CleanOption,
  CleanProgressBlock,
  useCleanRun,
  VersionChoice,
  type Cleaning,
} from './Cleaning';
import {ModeSwitch} from './ModeSwitch';
import type {Mode, Take} from './types';
import {usePlayback} from './usePlayback';

const t = strings.newVoice;

const MAX_SECS = 30;
const MIN_GOOD_SECS = 6;
/** The backend refuses to clone from less. */
const MIN_SECS = 3;
/** If even the loudest moments stay under this, the take is too quiet. */
const QUIET_DB = -35;
/** A couple of clipped frames can be a plosive; more is distortion. */
const CLIP_FRAMES = 3;
/** Under this, trimming is not worth mentioning. */
const TRIM_NOTE_SECS = 0.5;

type Phase = 'ready' | 'starting' | 'recording' | 'stopping' | 'review';

export function RecordStep({
  kicker,
  language,
  mode,
  onModeChange,
  needsTranscript,
  take,
  onTake,
  consent,
  onConsent,
  cleaning,
  active,
  onBusy,
  onBack,
  onContinue,
  continueLabel,
  footerStart,
  header = null,
}: {
  kicker: string;
  language: Language;
  mode: Mode;
  onModeChange: (mode: Mode) => void;
  /** The voice's model uses the text of the take. */
  needsTranscript: boolean;
  take: Take | null;
  /** A new take, or null when it is discarded. */
  onTake: (take: Take | null) => void;
  consent: boolean;
  onConsent: (consent: boolean) => void;
  /**
   * Whether a cleaner can run. A microphone take is offered cleaning too,
   * automatically proposed when measured background noise is loud.
   */
  cleaning: Cleaning;
  /** False while the destination is hidden: no microphone, no playback. */
  active: boolean;
  onBusy: (reason: BusyReason | null) => void;
  onBack: (() => void) | null;
  onContinue: () => void;
  continueLabel: string;
  /** Cancel button of the flow, first in the action bar. */
  footerStart: ReactNode;
  /** Inline voice name and collapsible options shown at the top of the step. */
  header?: ReactNode;
}) {
  const [phase, setPhaseState] = useState<Phase>(take ? 'review' : 'ready');
  const [error, setError] = useState<string | null>(null);
  const phaseRef = useRef<Phase>(phase);
  const playback = usePlayback(active);
  const cleanRun = useCleanRun();
  const stats = useRef({maxRms: -60, clipFrames: 0});
  const consentId = useId();
  const reviewRef = useRef<HTMLDivElement>(null);

  const setPhase = (p: Phase) => {
    phaseRef.current = p;
    setPhaseState(p);
  };

  const recording = phase === 'recording' || phase === 'stopping';
  useReportBusy(
    recording || phase === 'starting' ? 'recording' : cleanRun.running ? 'importing' : null,
    onBusy,
  );

  // The recording emits levels itself; the monitor only runs in between.
  const monitor = useMonitor(active && (phase === 'ready' || phase === 'review'));
  const elapsed = useElapsed(phase === 'recording');

  useBackendEvent(onAudioLevel, (l) => {
    if (phaseRef.current !== 'recording') return;
    const s = stats.current;
    s.maxRms = Math.max(s.maxRms, l.rmsDb);
    if (l.clipped) s.clipFrames += 1;
  });

  const finishTake = (info: ClipInfo, capped: boolean) => {
    const s = stats.current;
    onTake({
      duration: info.durationSecs,
      trimmed: info.trimmedSecs,
      cut: info.cutSecs,
      capped,
      quiet: s.maxRms < QUIET_DB,
      clipped: s.clipFrames >= CLIP_FRAMES,
      language: language.id,
      mode,
      source: null,
      cleaning: null,
      version: null,
      noisy: info.noisy ?? false,
      snrDb: info.snrDb ?? null,
    });
    setPhase('review');
  };

  useBackendEvent(onRecordingEnded, (info) => {
    if (phaseRef.current === 'recording' || phaseRef.current === 'stopping') {
      finishTake(info, true);
    }
  });

  // In small windows the take verdict sits below the fold: bring it in.
  useEffect(() => {
    if (phase === 'review') {
      reviewRef.current?.scrollIntoView({block: 'nearest', behavior: 'smooth'});
    }
  }, [phase]);

  // Leaving the step must not leave the microphone busy (the playback hook
  // stops the speakers).
  useEffect(
    () => () => {
      const p = phaseRef.current;
      if (p === 'recording' || p === 'starting') stopRecording().catch(() => {});
    },
    [],
  );

  const record = async () => {
    setError(null);
    onTake(null);
    stats.current = {maxRms: -60, clipFrames: 0};
    setPhase('starting');
    try {
      if (playback.playing !== null) await stopPlayback();
      await stopMonitor();
      await startRecording('reference', MAX_SECS);
      setPhase('recording');
    } catch (e) {
      setError(errorMessage(e));
      setPhase('ready');
    }
  };

  const stop = async () => {
    setPhase('stopping');
    try {
      const info = await stopRecording();
      // The cap event may have finished the take first; keep its "capped" flag.
      if (phaseRef.current !== 'review') finishTake(info, false);
    } catch (e) {
      // The cap may have stopped it a moment earlier; that take is fine.
      if (phaseRef.current !== 'review') {
        setError(errorMessage(e));
        setPhase('ready');
      }
    }
  };

  const playing = playback.playing === 'reference';
  const togglePlay = () => {
    if (take) void playback.toggle('reference', take.duration, () => playClip('reference'));
  };

  const cleanTake = async () => {
    if (!take) return;
    playback.stop();
    const cleaned = await cleanRun.run(take);
    if (cleaned) onTake(cleaned);
  };

  // "Clean this take" when the cleaner is not installed yet: ticking it
  // downloads the cleaner, then cleans, unless it was unticked meanwhile.
  const [wantClean, setWantClean] = useState(false);
  const wantCleanRef = useRef(false);
  const askClean = (on: boolean) => {
    wantCleanRef.current = on;
    setWantClean(on);
    if (!on) return;
    void cleaning.ready().then((ok) => {
      const go = ok && wantCleanRef.current;
      wantCleanRef.current = false;
      setWantClean(false);
      if (go) void cleanTake();
    });
  };

  const changeMode = (next: Mode) => {
    playback.stop();
    onTake(null);
    setPhase('ready');
    onModeChange(next);
  };

  const leave = (go: () => void) => {
    playback.stop();
    go();
  };

  const warnings: string[] = [];
  if (take && phase === 'review') {
    if (take.duration < MIN_SECS) warnings.push(t.tooShort);
    else if (take.duration < MIN_GOOD_SECS) {
      warnings.push(t.warnShort(formatSeconds(Math.floor(take.duration))));
    }
    // Past 10 s of speech the end is dropped anyway: the cap cost nothing.
    if (take.capped && take.cut === 0) warnings.push(t.warnCapped);
    if (take.quiet) warnings.push(t.warnQuiet);
    if (take.clipped) warnings.push(t.warnClipped);
  }

  const busy = recording || phase === 'starting' || cleanRun.running;
  const voiceLanguage = languageName(language.id) ?? language.nativeName;

  const mainButton =
    phase === 'review' ? (
      <button type="button" className="button" onClick={record} disabled={!consent}>
        <Icon name="refresh" />
        {t.recordAgain}
      </button>
    ) : recording ? (
      <button
        type="button"
        className="button button-primary button-record is-recording"
        onClick={stop}
        disabled={phase === 'stopping'}>
        <Icon name="stop" />
        {t.stop}
      </button>
    ) : (
      <button
        type="button"
        className="button button-primary button-record"
        onClick={record}
        disabled={!consent || phase === 'starting'}
        aria-describedby={consent ? undefined : `${consentId}-hint`}>
        {phase === 'starting' ? <Spinner size={16} /> : <Icon name="record" />}
        {phase === 'starting' ? t.starting : t.record}
      </button>
    );

  return (
    <Screen
      kicker={kicker}
      title={t.recordTitle}
      actions={
        <>
          {footerStart}
          {onBack && (
            <button type="button" className="button" onClick={() => leave(onBack)} disabled={busy}>
              {strings.common.back}
            </button>
          )}
          <span className="spacer" />
          {phase === 'review' && take && take.duration >= MIN_SECS && (
            <button
              type="button"
              className="button button-primary"
              onClick={() => leave(onContinue)}>
              {continueLabel}
            </button>
          )}
        </>
      }>
      {header}
      <ModeSwitch
        mode={mode}
        hasTake={take !== null}
        needsTranscript={needsTranscript}
        disabled={busy}
        onChange={changeMode}
      />

      {mode === 'script' ? (
        <>
          <p className="lead">{t.scriptLead}</p>
          <figure className="script">
            <figcaption className="visually-hidden">{t.scriptLabel}</figcaption>
            <blockquote lang={language.id}>{language.script}</blockquote>
          </figure>
        </>
      ) : (
        <div className="free-prompt">
          <p>{t.freeLead(voiceLanguage)}</p>
          <p className="muted">{t.freeIdeasTitle}</p>
          <ul>
            {t.freeIdeas.map((idea) => (
              <li key={idea}>{idea}</li>
            ))}
          </ul>
        </div>
      )}

      <div className="recorder">
        <label className="checkbox">
          <input
            id={consentId}
            type="checkbox"
            checked={consent}
            disabled={busy}
            onChange={(e) => onConsent(e.target.checked)}
          />
          <span>{t.consent}</span>
        </label>

        <div className="recorder-row">
          {mainButton}
          <div className="recorder-status" aria-live="polite">
            {recording && (
              <>
                <span className="rec-dot" aria-hidden="true" />
                <span className="visually-hidden">{t.recordingStatus}</span>
                <span className="tabular">
                  {t.elapsed(formatDuration(elapsed), formatDuration(MAX_SECS))}
                </span>
                <progress
                  className="bar bar-thin"
                  max={MAX_SECS}
                  value={Math.min(elapsed, MAX_SECS)}
                  aria-hidden="true"
                />
              </>
            )}
            {phase === 'review' && take && (
              <div className="audio-pill">
                {!take.cleaning && (
                  <button
                    type="button"
                    className={`audio-pill-btn${playing ? ' is-playing' : ''}`}
                    onClick={togglePlay}
                    aria-label={playing ? t.stopListening : t.listen}>
                    <Icon name={playing ? 'stop' : 'play'} size={15} />
                  </button>
                )}
                <span className="tabular">{t.takeLength(formatDuration(take.duration))}</span>
                {playing && (
                  <progress
                    className="bar bar-thin audio-pill-progress"
                    max={1}
                    value={playback.fraction}
                    aria-hidden="true"
                  />
                )}
              </div>
            )}
            {phase === 'ready' && !consent && (
              <span id={`${consentId}-hint`} className="muted">
                {t.consentNeeded}
              </span>
            )}
          </div>
        </div>
        {phase === 'review' && take && <TakeNotes take={take} />}
        {phase === 'review' && take && take.noisy && !take.cleaning && !cleanRun.running && (
          <Notice
            tone="warning"
            action={
              cleaning.capability && cleaning.capability.cleaners.length > 0 ? (
                <button
                  type="button"
                  className="button button-primary button-small"
                  onClick={() => askClean(true)}>
                  <Icon name="sparkle" size={14} />
                  {t.noisyCleanNow}
                </button>
              ) : undefined
            }>
            {t.noisyDetected(String(Math.round(take.snrDb ?? 10)))}
          </Notice>
        )}
        {phase === 'review' && take && !take.cleaning && !cleanRun.running && (
          <CleanOption checked={wantClean} onChange={askClean} cleaning={cleaning} />
        )}
        <CleanProgressBlock clean={cleanRun} />
        {phase === 'review' && take && (
          <VersionChoice take={take} onTake={onTake} playback={playback} />
        )}
        {cleanRun.error && (
          <Notice tone="warning" title={t.cleanError}>
            {cleanRun.error} {t.cleanKeptOriginal}
          </Notice>
        )}

        <LevelMeter />

        {monitor.error && !recording && (
          <Notice
            tone="error"
            title={strings.audio.monitorError}
            action={
              <button type="button" className="button" onClick={monitor.retry}>
                {strings.common.retry}
              </button>
            }>
            {monitor.error}
          </Notice>
        )}
      </div>

      {(error ?? playback.error) && (
        <Notice tone="error" title={strings.common.errorTitle}>
          {error ?? playback.error}
        </Notice>
      )}
      {phase === 'review' && take && (
        <div ref={reviewRef} className="stack">
          {warnings.length > 0 ? (
            warnings.map((w) => (
              <Notice key={w} tone="warning">
                {w}
              </Notice>
            ))
          ) : (
            <Notice tone="success">{t.takeGood}</Notice>
          )}
        </div>
      )}
    </Screen>
  );
}

/** What the backend did to the take: silence trimmed, speech past 10 s cut. */
export function TakeNotes({take}: {take: Take}) {
  const notes = [
    take.trimmed > TRIM_NOTE_SECS ? t.trimmed : null,
    take.cut > 0 ? t.cutNote(formatSeconds(Math.round(take.duration))) : null,
  ].filter((n) => n !== null);
  if (notes.length === 0) return null;
  return <p className="trim-note muted small">{notes.join(' ')}</p>;
}
