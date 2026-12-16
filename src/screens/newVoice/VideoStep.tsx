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
  cancelImport,
  importReferenceFromVideo,
  onImportProgress,
  playClip,
  readClipboardText,
  startIsolateVoices,
  type ImportProgress,
} from '../../lib/api';
import {
  decimalSeparator,
  errorMessage,
  formatBytes,
  formatDuration,
  formatSeconds,
  formatTenths,
} from '../../lib/format';
import {useBackendEvent, useElapsed, useReportBusy, type BusyReason} from '../../lib/hooks';
import {
  CleanOption,
  CleanProgressBlock,
  saveCleanDefault,
  useCleanRun,
  VersionChoice,
  type Cleaning,
} from './Cleaning';
import {openInBrowser} from '../../lib/opener';
import {
  formatTimecode,
  parseTimecode,
  parseMediaUrl,
  roundTenth,
} from '../../lib/youtube';
import type {Language} from '../../lib/scripts';
import {Icon, Spinner} from '../../components/Icon';
import {Notice} from '../../components/Notice';
import {RangeSlider} from '../../components/RangeSlider';
import {Screen} from '../../components/Screen';
import {strings} from '../../i18n';
import {ModeSwitch} from './ModeSwitch';
import {TakeNotes} from './RecordStep';
import {PAUSED, PLAYING, useYouTubePlayer} from './useYouTubePlayer';
import type {Mode, Take, VideoDraft, VideoRange} from './types';
import {usePlayback} from './usePlayback';

const t = strings.newVoice;

/** The backend refuses ranges outside 3 to 20 s (see `importReferenceFromVideo`). */
export const MIN_SECS = 3;
export const MAX_SECS = 20;
/** What "Set start here" selects: a voice is cloned from at most 10 s. */
export const DEFAULT_SECS = 10;
export const MIN_GOOD_SECS = 6;

export const tc = (secs: number) => formatTimecode(secs, decimalSeparator);

/**
 * Why the range cannot be imported, or null when it can. `pastEnd` words
 * the end of what (the video, the file).
 */
export function rangeProblem(
  r: VideoRange,
  duration: number | null,
  pastEnd: (length: string) => string = t.rangeErrors.pastEnd,
): string | null {
  if (r.end <= r.start) return t.rangeErrors.endBeforeStart;
  const length = roundTenth(r.end - r.start);
  if (length < MIN_SECS) return t.rangeErrors.tooShort(formatSeconds(MIN_SECS));
  if (length > MAX_SECS) return t.rangeErrors.tooLong(formatSeconds(MAX_SECS));
  if (duration !== null && r.end > duration + 0.05) {
    return pastEnd(tc(duration));
  }
  return null;
}

const NUDGES = [-1, -0.1, 0.1, 1];

/** One end of the range: a typed time plus nudges and "set here". */
export function TimeField({
  label,
  value,
  onChange,
  onInvalid,
  setHereLabel,
  onSetHere,
  canSetHere,
  max,
  describedBy,
}: {
  label: string;
  value: number;
  onChange: (secs: number) => void;
  onInvalid: (invalid: boolean) => void;
  /** null: no "set here" button (no player to read a position from). */
  setHereLabel: string | null;
  onSetHere: () => void;
  canSetHere: boolean;
  max: number | null;
  describedBy?: string;
}) {
  // What is being typed; null shows the value itself.
  const [text, setText] = useState<string | null>(null);
  const id = useId();
  const invalid = text !== null && parseTimecode(text) === null;

  useEffect(() => onInvalid(invalid), [invalid, onInvalid]);

  const clamp = (v: number) => roundTenth(Math.min(Math.max(0, v), max ?? Infinity));

  const nudge = (delta: number) => {
    setText(null);
    onChange(clamp(value + delta));
  };

  return (
    <div className="time-field">
      <label htmlFor={id} className="time-label">
        {label}
      </label>
      <div className="time-controls">
        {NUDGES.slice(0, 2).map((d) => (
          <NudgeButton key={d} field={label} delta={d} onClick={() => nudge(d)} />
        ))}
        <input
          id={id}
          className="input time-input tabular"
          inputMode="decimal"
          autoComplete="off"
          spellCheck={false}
          value={text ?? tc(value)}
          aria-invalid={invalid}
          aria-describedby={[invalid ? `${id}-error` : null, describedBy]
            .filter(Boolean)
            .join(' ') || undefined}
          onChange={(e) => {
            setText(e.target.value);
            const v = parseTimecode(e.target.value);
            if (v !== null) onChange(clamp(v));
          }}
          onBlur={() => {
            if (!invalid) setText(null);
          }}
          onKeyDown={(e) => {
            if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
              e.preventDefault();
              const step = e.shiftKey ? 1 : 0.1;
              nudge(e.key === 'ArrowUp' ? step : -step);
            }
          }}
        />
        {NUDGES.slice(2).map((d) => (
          <NudgeButton key={d} field={label} delta={d} onClick={() => nudge(d)} />
        ))}
        {setHereLabel !== null && (
          <button
            type="button"
            className="button button-small set-here"
            onClick={() => {
              setText(null);
              onSetHere();
            }}
            disabled={!canSetHere}>
            {setHereLabel}
          </button>
        )}
      </div>
      {invalid && (
        <span id={`${id}-error`} className="field-error">
          {t.timeInvalid}
        </span>
      )}
    </div>
  );
}

function NudgeButton({field, delta, onClick}: {field: string; delta: number; onClick: () => void}) {
  const amount = formatTenths(Math.abs(delta)).replace(/[.,]0(?=\D|$)/, '');
  const shown = `${delta < 0 ? '−' : '+'}${String(Math.abs(delta)).replace('.', decimalSeparator)}`;
  const label = delta < 0 ? t.nudgeBack(field, amount) : t.nudgeForward(field, amount);
  return (
    <button
      type="button"
      className="button button-small nudge tabular"
      onClick={onClick}
      aria-label={label}
      title={label}>
      {shown}
    </button>
  );
}

/**
 * Video mode of the reference step: a YouTube link, a player to find the
 * moment, a 3 to 20 s selection, then the backend downloads and cuts it into
 * the `reference` slot. After that the take is reviewed like a recording.
 */
export function VideoStep({
  kicker,
  language,
  take,
  onTake,
  draft,
  onDraft,
  picking,
  onPicking,
  consent,
  onConsent,
  clean,
  onClean,
  cleaning,
  active,
  onBusy,
  onModeChange,
  needsTranscript,
  title = t.videoTitle,
  intro = null,
  onBack,
  onContinue,
  continueLabel,
  footerStart,
  onIsolating = null,
  header = null,
}: {
  kicker: string;
  language: Language;
  take: Take | null;
  onTake: (take: Take | null) => void;
  draft: VideoDraft;
  onDraft: (draft: VideoDraft) => void;
  /** Choosing a moment rather than reviewing the imported take. */
  picking: boolean;
  onPicking: (picking: boolean) => void;
  consent: boolean;
  onConsent: (consent: boolean) => void;
  /** "Clean the audio" is ticked (asked at each import). */
  clean: boolean;
  onClean: (clean: boolean) => void;
  /** Whether a cleaner can run; null while asked. */
  cleaning: Cleaning;
  /** False while the destination is hidden: the player pauses. */
  active: boolean;
  onBusy: (reason: BusyReason | null) => void;
  /** null when the mode is fixed (editing a voice's excerpt): no switch. */
  onModeChange: ((mode: Mode) => void) | null;
  /** The voice's model uses the text of the take. */
  needsTranscript: boolean;
  title?: string;
  /** Shown above the link while choosing the moment. */
  intro?: ReactNode;
  /** null when there is no previous step. */
  onBack: (() => void) | null;
  onContinue: () => void;
  /** "Continue" to the transcript, or "Create the voice" when there is none. */
  continueLabel: string;
  footerStart: ReactNode;
  /**
   * The isolation workflow started on the stage: show it. null: no entry
   * (editing a voice's excerpt).
   */
  onIsolating?: (() => void) | null;
  header?: ReactNode;
}) {
  const reviewing = take !== null && !picking;
  const [importing, setImporting] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [progress, setProgress] = useState<ImportProgress | null>(null);
  const [importError, setImportError] = useState<string | null>(null);
  const [badTime, setBadTime] = useState({start: false, end: false});
  const [previewing, setPreviewing] = useState(false);
  const [now, setNow] = useState<number | null>(null);
  const [openError, setOpenError] = useState(false);
  const [isolating, setIsolating] = useState(false);
  const [isolateError, setIsolateError] = useState<string | null>(null);
  // A link and no excerpt yet: isolate its voices, or choose an excerpt.
  // A take already made from a link chose the excerpt.
  const [way, setWay] = useState<'isolate' | 'range' | null>(take?.source ? 'range' : null);
  const wayName = useId();
  const importingRef = useRef(false);
  const playback = usePlayback(active);
  const cleanRun = useCleanRun();
  const videoRef = useRef<HTMLDivElement>(null);
  const progressRef = useRef<HTMLDivElement>(null);
  const linkId = useId();
  const consentId = useId();
  const rangeId = useId();
  const elapsed = useElapsed(importing);

  useReportBusy(importing || cleanRun.running ? 'importing' : null, onBusy);

  const parsed = parseMediaUrl(draft.input);
  const link = parsed.ok ? parsed.link : null;
  // People paste links rather than type them: say at once what is wrong.
  const linkError = !parsed.ok && draft.input.trim() !== '' ? t.linkErrors[parsed.error] : null;
  // Only a YouTube link has a player; any other link keeps the typed range.
  const videoId = link?.videoId ?? null;

  const player = useYouTubePlayer({
    videoId: reviewing ? null : videoId,
    startSecs: draft.range.start,
    active,
    title: t.playerTitle,
  });
  const {currentTime, playFrom, pause, state: playerState} = player;
  const ready = player.status.kind === 'ready';
  const duration = player.duration;
  const range = draft.range;
  const problem = link ? rangeProblem(range, duration) : null;
  const timesValid = !badTime.start && !badTime.end;
  const askWay = onIsolating !== null && link !== null && way !== 'range';
  const canImport =
    link !== null && !askWay && problem === null && timesValid && consent && !importing;

  const setRange = (r: VideoRange) => onDraft({...draft, range: r});

  // The Paste button: the webview's clipboard API first (a click is the
  // gesture it needs), else the app reads the clipboard. It only fills the
  // field: the link is checked as if typed, nothing starts.
  const pasteLink = async () => {
    let text: string | null = null;
    try {
      text = await navigator.clipboard.readText();
    } catch {
      text = null;
    }
    if (!text?.trim()) text = await readClipboardText().catch(() => null);
    const line = text
      ?.split(/\r?\n/)
      .map((l) => l.trim())
      .find((l) => l !== '');
    if (line && line.length <= 2000) {
      changeLink(line);
      document.getElementById(linkId)?.focus();
    }
  };

  const changeLink = (input: string) => {
    const next = parseMediaUrl(input);
    const before = parseMediaUrl(draft.input);
    let r = draft.range;
    if (next.ok) {
      const sameVideo = draft.videoId === next.link.key;
      const newStart =
        next.link.startSecs !== null &&
        (!before.ok || before.link.startSecs !== next.link.startSecs);
      if (!sameVideo || newStart) {
        const start = roundTenth(next.link.startSecs ?? 0);
        r = {start, end: start + DEFAULT_SECS};
      }
    }
    if (!next.ok || next.link.key !== draft.videoId) setWay(null);
    onDraft({input, videoId: next.ok ? next.link.key : draft.videoId, range: r});
    setOpenError(false);
  };

  // Once the length is known, a default end past it is pulled back in.
  useEffect(() => {
    if (duration === null) return;
    const r = draft.range;
    if (r.end > duration && r.start < duration) {
      onDraft({...draft, range: {start: r.start, end: Math.floor(duration * 10) / 10}});
    }
    // Only when the length arrives: a later typed end past it is an error.
  }, [duration]);

  // A pasted link brings the player and the selection into view.
  useEffect(() => {
    if (link && !reviewing) {
      videoRef.current?.scrollIntoView({block: 'start', behavior: 'smooth'});
    }
  }, [link?.key, reviewing]);

  // Where the player is, for the "set here" buttons.
  useEffect(() => {
    if (!ready || !active || reviewing) {
      setNow(null);
      return;
    }
    const id = setInterval(() => setNow(currentTime()), 200);
    return () => clearInterval(id);
  }, [ready, active, reviewing, currentTime]);

  // Preview: stop at the end of the selection. The API reports the position
  // a few times per second, so extrapolate between reports to stop on time.
  useEffect(() => {
    if (!previewing) return;
    const startedAt = performance.now();
    let last = {t: -1, at: 0};
    const id = setInterval(() => {
      const pos = currentTime();
      if (pos === null) {
        setPreviewing(false);
        return;
      }
      const at = performance.now();
      if (pos !== last.t) last = {t: pos, at};
      const state = playerState();
      const estimate = state === PLAYING ? last.t + (at - last.at) / 1000 : last.t;
      if (estimate >= range.end - 0.03) {
        pause();
        setPreviewing(false);
      } else if (at - startedAt > 1000 && (state === PAUSED || pos < range.start - 1)) {
        // The user paused or moved elsewhere: no longer a preview.
        setPreviewing(false);
      }
    }, 40);
    return () => clearInterval(id);
  }, [previewing, range.start, range.end, currentTime, playerState, pause]);

  useEffect(() => {
    if (!ready || !active) setPreviewing(false);
  }, [ready, active]);

  useBackendEvent(onImportProgress, (p) => {
    if (importingRef.current) setProgress(p);
  });

  // Leaving the step or the flow must not leave an import running (the
  // playback hook stops the sound).
  useEffect(
    () => () => {
      if (importingRef.current) cancelImport().catch(() => {});
    },
    [],
  );

  useEffect(() => {
    if (importing) progressRef.current?.scrollIntoView({block: 'nearest'});
  }, [importing]);

  const setStartHere = () => {
    const pos = currentTime();
    if (pos === null) return;
    const start = roundTenth(pos);
    const limit = duration !== null ? Math.floor(duration * 10) / 10 : Infinity;
    setRange({start, end: roundTenth(Math.min(start + DEFAULT_SECS, limit))});
  };

  const setEndHere = () => {
    const pos = currentTime();
    if (pos !== null) setRange({...range, end: roundTenth(pos)});
  };

  const togglePreview = () => {
    if (previewing) {
      pause();
      setPreviewing(false);
    } else {
      playFrom(range.start);
      setPreviewing(true);
    }
  };

  const runImport = async () => {
    if (!link || !canImport) return;
    pause();
    setPreviewing(false);
    setImportError(null);
    setProgress(null);
    setCancelling(false);
    playback.stop();
    cleanRun.clearError();
    // Like recording again: the slot is about to be replaced.
    onTake(null);
    importingRef.current = true;
    setImporting(true);
    const {start, end} = range;
    let imported: Take | null = null;
    try {
      const info = await importReferenceFromVideo(link.canonicalUrl, start, end);
      imported = {
        duration: info.durationSecs,
        trimmed: info.trimmedSecs,
        cut: info.cutSecs,
        capped: false,
        quiet: false,
        clipped: false,
        language: language.id,
        mode: 'video',
        source: info.source,
        cleaning: null,
        version: null,
        noisy: info.noisy ?? false,
        snrDb: info.snrDb ?? null,
      };
    } catch (e) {
      // Cancelling is the user's choice, not a failure.
      if (e !== 'cancelled') setImportError(errorMessage(e));
    } finally {
      importingRef.current = false;
      setImporting(false);
      setCancelling(false);
    }
    if (!imported) return;
    // Waits for the cleaner's download if one runs; a failed or cancelled
    // cleaning keeps the original, with a notice.
    const doClean = clean && (await cleaning.ready());
    if (doClean || cleaning.capability?.available) saveCleanDefault(clean);
    const take = doClean ? ((await cleanRun.run(imported)) ?? imported) : imported;
    onTake(take);
    onPicking(false);
  };

  const cleanNow = async () => {
    if (!take) return;
    playback.stop();
    const cleaned = await cleanRun.run({...take, cleaning: null, version: null});
    if (cleaned) onTake(cleaned);
  };

  const cancel = () => {
    setCancelling(true);
    cancelImport().catch((e) => {
      setCancelling(false);
      setImportError(errorMessage(e));
    });
  };

  const openVideo = () => {
    if (!link) return;
    setOpenError(false);
    const at = Math.floor(range.start);
    const timed = link.videoId !== null && at > 0 ? `&t=${at}s` : '';
    openInBrowser(`${link.canonicalUrl}${timed}`).catch(() =>
      setOpenError(true),
    );
  };

  const isolate = () => {
    if (!onIsolating || isolating) return;
    setWay('isolate');
    pause();
    setPreviewing(false);
    setIsolating(true);
    setIsolateError(null);
    // The stage asks for the link itself when none is valid here.
    startIsolateVoices(link?.canonicalUrl)
      .then(() => onIsolating())
      .catch((e) => {
        setWay(null);
        setIsolateError(errorMessage(e));
      })
      .finally(() => setIsolating(false));
  };

  const leave = (go: () => void) => {
    playback.stop();
    go();
  };

  const changeMode = (next: Mode) => {
    playback.stop();
    onTake(null);
    onModeChange?.(next);
  };

  const chooseAnother = () => {
    playback.stop();
    onPicking(true);
  };

  // ------------------------------------------------------------ review

  if (reviewing && take) {
    const warnings: string[] = [];
    if (take.duration < MIN_SECS) warnings.push(t.videoTooShort);
    else if (take.duration < MIN_GOOD_SECS) {
      warnings.push(t.warnShort(formatSeconds(Math.floor(take.duration))));
    }
    return (
      <Screen
        kicker={kicker}
        title={title}
        actions={
          <>
            {footerStart}
            {onBack && (
              <button type="button" className="button" onClick={() => leave(onBack)}>
                {strings.common.back}
              </button>
            )}
            <span className="spacer" />
            {take.duration >= MIN_SECS && (
              <button
                type="button"
                className="button button-primary"
                disabled={cleanRun.running}
                onClick={() => leave(onContinue)}>
                {continueLabel}
              </button>
            )}
          </>
        }>
        {header}
        {onModeChange && (
          <ModeSwitch
            mode="video"
            hasTake
            needsTranscript={needsTranscript}
            disabled={false}
            onChange={changeMode}
          />
        )}
        <div className="recorder">
          {take.source && (
            <p className="take-source">
              {t.videoTakeFrom(tc(take.source.startSecs), tc(take.source.endSecs))}
            </p>
          )}
          <div className="recorder-row">
            <div className="recorder-status">
              <div className="audio-pill">
                {!take.cleaning && (
                  <button
                    type="button"
                    className={`audio-pill-btn${playback.playing === 'reference' ? ' is-playing' : ''}`}
                    onClick={() => playback.toggle('reference', take.duration, () => playClip('reference'))}
                    aria-label={playback.playing === 'reference' ? t.stopListening : t.listen}>
                    <Icon name={playback.playing === 'reference' ? 'stop' : 'play'} size={15} />
                  </button>
                )}
                <span className="tabular">{t.takeLength(formatDuration(take.duration))}</span>
                {playback.playing === 'reference' && (
                  <progress
                    className="bar bar-thin audio-pill-progress"
                    max={1}
                    value={playback.fraction}
                    aria-hidden="true"
                  />
                )}
              </div>
            </div>
            <button type="button" className="button" onClick={chooseAnother}>
              <Icon name="refresh" />
              {t.chooseAnotherMoment}
            </button>
          </div>
          <TakeNotes take={take} />
          {take.noisy && !take.cleaning && !cleanRun.running && (
            <Notice
              tone="warning"
              action={
                cleaning.capability && cleaning.capability.cleaners.length > 0 ? (
                  <button
                    type="button"
                    className="button button-primary button-small"
                    onClick={() => void cleanNow()}>
                    <Icon name="sparkle" size={14} />
                    {t.noisyCleanNow}
                  </button>
                ) : undefined
              }>
              {t.noisyDetected(String(Math.round(take.snrDb ?? 10)))}
            </Notice>
          )}
        </div>
        <CleanProgressBlock clean={cleanRun} />
        {!cleanRun.running && <VersionChoice take={take} onTake={onTake} playback={playback} />}
        <CleanFailure clean={cleanRun} onRetry={cleanNow} />
        {playback.error && (
          <Notice tone="error" title={strings.common.errorTitle}>
            {playback.error}
          </Notice>
        )}
        <div className="stack">
          {warnings.map((w) => (
            <Notice key={w} tone="warning">
              {w}
            </Notice>
          ))}
          <Notice tone="info">{t.videoTakeWarning}</Notice>
        </div>
      </Screen>
    );
  }

  // ------------------------------------------------------------ picking

  const unavailable = player.status.kind === 'unavailable' ? player.status : null;
  const stageLabel = progress ? t.importStages[progress.stage] : t.importStages.preparing;
  const bytes =
    progress?.downloadedBytes != null && progress.totalBytes
      ? {done: progress.downloadedBytes, total: progress.totalBytes}
      : null;
  const disabledReason = !consent ? `${consentId}-hint` : problem ? `${rangeId}-problem` : undefined;

  return (
    <Screen
      kicker={kicker}
      title={title}
      actions={
        <>
          {footerStart}
          {onBack && (
            <button
              type="button"
              className="button"
              onClick={() => leave(onBack)}
              disabled={importing}>
              {strings.common.back}
            </button>
          )}
          <span className="spacer" />
          {!importing && !cleanRun.running && (
            <button
              type="button"
              className="button button-primary"
              onClick={runImport}
              disabled={!canImport}
              aria-describedby={canImport ? undefined : disabledReason}>
              <Icon name="download" />
              {t.useSelection}
            </button>
          )}
        </>
      }>
      {header}
      {onModeChange && (
        <ModeSwitch
          mode="video"
          hasTake={take !== null}
          needsTranscript={needsTranscript}
          disabled={importing}
          onChange={changeMode}
        />
      )}
      {intro && !importing && intro}

      {take?.source && !importing && (
        <Notice
          tone="info"
          action={
            <button type="button" className="button" onClick={() => onPicking(false)}>
              {t.backToTake}
            </button>
          }>
          {t.videoTakeFrom(tc(take.source.startSecs), tc(take.source.endSecs))}
        </Notice>
      )}

      {importing && (
        <div ref={progressRef} className="progress-block" role="status">
          <div className="progress-line">
            <Spinner size={16} />
            <span>{cancelling ? t.importCancelling : stageLabel}</span>
            <span className="tabular muted">{formatDuration(elapsed)}</span>
          </div>
          {bytes && (
            <>
              <progress
                className="bar"
                max={bytes.total}
                value={bytes.done}
                aria-label={stageLabel}
              />
              <p className="muted small tabular">
                {t.importBytes(formatBytes(bytes.done), formatBytes(bytes.total))}
              </p>
            </>
          )}
          {progress?.message && <p className="muted small">{progress.message}</p>}
          <div>
            <button
              type="button"
              className="button"
              onClick={cancel}
              disabled={cancelling}
              autoFocus>
              {t.importCancel}
            </button>
          </div>
        </div>
      )}

      <CleanProgressBlock clean={cleanRun} />

      {importError && !importing && (
        <Notice
          tone="error"
          title={t.importError}
          action={
            <button
              type="button"
              className="button"
              onClick={runImport}
              disabled={!canImport}>
              <Icon name="refresh" />
              {strings.common.retry}
            </button>
          }>
          {importError}
        </Notice>
      )}

      {/* Hidden, not unmounted, while importing: the player keeps its place. */}
      <div className="video-pick" hidden={importing || cleanRun.running}>
        <p className="lead">{t.videoLead}</p>

        <div className="field">
          <label htmlFor={linkId}>{t.linkLabel}</label>
          <div className="input-with-button">
            <input
              id={linkId}
              className="input input-wide"
              type="url"
              inputMode="url"
              autoComplete="off"
              spellCheck={false}
              placeholder={t.linkPlaceholder}
              value={draft.input}
              onChange={(e) => changeLink(e.target.value)}
              aria-invalid={linkError !== null}
              aria-describedby={linkError ? `${linkId}-error` : `${linkId}-hint`}
            />
            <button type="button" className="btn" onClick={() => void pasteLink()}>
              {t.linkPaste}
            </button>
          </div>
          {linkError ? (
            <span id={`${linkId}-error`} className="field-error">
              {linkError}
            </span>
          ) : (
            <span id={`${linkId}-hint`} className="field-hint">
              {t.linkHint}
            </span>
          )}
        </div>

        {askWay && (
          <fieldset className="mode-switch link-way" disabled={isolating}>
            <legend className="range-title">{t.linkWayTitle}</legend>
            <label className="mode-option">
              <input
                type="radio"
                name={wayName}
                value="isolate"
                checked={way === 'isolate'}
                onChange={isolate}
              />
              <span className="mode-name">{t.linkWayIsolate}</span>
              <span className="mode-hint">{t.linkWayIsolateHint}</span>
            </label>
            <label className="mode-option">
              <input
                type="radio"
                name={wayName}
                value="range"
                checked={false}
                onChange={() => setWay('range')}
              />
              <span className="mode-name">{t.linkWayRange}</span>
              <span className="mode-hint">{t.linkWayRangeHint}</span>
            </label>
          </fieldset>
        )}
        {isolateError && (
          <Notice tone="error" title={t.isolateError}>
            {isolateError}
          </Notice>
        )}

        {link && !askWay && (
          <div ref={videoRef} className="video-section">
            {!videoId && (
              <Notice
                tone="info"
                action={
                  <button type="button" className="button" onClick={openVideo}>
                    <Icon name="globe" />
                    {t.openInBrowser}
                  </button>
                }>
                {t.noPlayerForLink}
              </Notice>
            )}
            <div className="video-frame" hidden={unavailable !== null || !videoId}>
              <div ref={player.hostRef} className="video-host" />
              {player.status.kind === 'loading' && (
                <div className="video-loading" role="status">
                  <Spinner size={20} />
                  <span>{t.playerLoading}</span>
                </div>
              )}
            </div>

            {unavailable && (
              <Notice tone="warning" title={t.previewUnavailable}>
                <p className="notice-text">
                  {t.previewReasons[unavailable.reason]}
                  {unavailable.code !== null && (
                    <span className="muted small"> ({t.playerErrorCode(unavailable.code)})</span>
                  )}
                </p>
                <div className="notice-buttons">
                  {unavailable.reason !== 'offline' && (
                    <button type="button" className="button" onClick={openVideo}>
                      <Icon name="globe" />
                      {t.openInBrowser}
                    </button>
                  )}
                  <button type="button" className="button" onClick={player.retry}>
                    <Icon name="refresh" />
                    {t.reloadPlayer}
                  </button>
                </div>
                {openError && link && (
                  <p className="open-fallback small">
                    {t.openFailed}{' '}
                    <input
                      className="input input-wide"
                      readOnly
                      value={link.canonicalUrl}
                      onFocus={(e) => e.currentTarget.select()}
                      aria-label={t.linkLabel}
                    />
                  </p>
                )}
              </Notice>
            )}

            <fieldset className="range" aria-describedby={`${rangeId}-why`}>
              <legend className="range-title">{t.rangeTitle}</legend>
              <p id={`${rangeId}-why`} className="muted small range-why">
                {t.rangeWhy}
              </p>
              {duration !== null && duration >= MIN_SECS && (
                <RangeSlider
                  duration={duration}
                  start={range.start}
                  end={range.end}
                  minSecs={MIN_SECS}
                  maxSecs={MAX_SECS}
                  label={t.rangeTrackLabel}
                  startLabel={t.rangeStart}
                  endLabel={t.rangeEnd}
                  formatTime={tc}
                  onChange={(next) => setRange(next)}
                />
              )}
              <TimeField
                label={t.rangeStart}
                value={range.start}
                onChange={(start) => setRange({...range, start})}
                onInvalid={(bad) => setBadTime((b) => (b.start === bad ? b : {...b, start: bad}))}
                setHereLabel={t.setStartHere}
                onSetHere={setStartHere}
                canSetHere={ready}
                max={duration}
                describedBy={problem ? `${rangeId}-problem` : undefined}
              />
              <TimeField
                label={t.rangeEnd}
                value={range.end}
                onChange={(end) => setRange({...range, end})}
                onInvalid={(bad) => setBadTime((b) => (b.end === bad ? b : {...b, end: bad}))}
                setHereLabel={t.setEndHere}
                onSetHere={setEndHere}
                canSetHere={ready}
                max={duration}
                describedBy={problem ? `${rangeId}-problem` : undefined}
              />
              <div className="range-summary">
                <span className="tabular" aria-live="polite">
                  {t.selectionLength(formatTenths(Math.max(0, roundTenth(range.end - range.start))))}
                </span>
                {now !== null && (
                  <span className="muted small tabular">{t.playerAt(tc(now))}</span>
                )}
                <span className="spacer" />
                <button
                  type="button"
                  className="button button-small"
                  onClick={togglePreview}
                  disabled={!ready || problem !== null || !timesValid}>
                  <Icon name={previewing ? 'stop' : 'play'} size={14} />
                  {previewing ? t.stopPreview : t.preview}
                </button>
              </div>
              {problem && (
                <span id={`${rangeId}-problem`} className="field-error" role="alert">
                  {problem}
                </span>
              )}
            </fieldset>
          </div>
        )}

        <div className="consent" hidden={askWay}>
          <label className="checkbox">
            <input
              type="checkbox"
              checked={consent}
              onChange={(e) => onConsent(e.target.checked)}
            />
            <span>{t.consentVideo}</span>
          </label>
          <p className="muted small consent-rule">{t.consentVideoRule}</p>
          {!consent && (
            <p id={`${consentId}-hint`} className="muted small">
              {t.consentNeededVideo}
            </p>
          )}
        </div>
        <CleanOption checked={clean} onChange={onClean} cleaning={cleaning} />
      </div>
    </Screen>
  );
}

/** The cleaning failed: the original is kept; offer to try again. */
export function CleanFailure({
  clean,
  onRetry,
}: {
  clean: ReturnType<typeof useCleanRun>;
  onRetry: () => void;
}) {
  if (!clean.error) return null;
  return (
    <Notice
      tone="warning"
      title={t.cleanError}
      action={
        <button type="button" className="button" onClick={onRetry}>
          <Icon name="refresh" />
          {strings.common.retry}
        </button>
      }>
      {clean.error} {t.cleanKeptOriginal}
    </Notice>
  );
}
