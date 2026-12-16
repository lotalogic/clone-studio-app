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
import {
  cancelImport,
  importReferenceFromFile,
  onFileDrop,
  playAudioFileRange,
  playClip,
  probeAudioFile,
} from '../../lib/api';
import {pickAudioFile} from '../../lib/dialog';
import {errorMessage, formatDuration, formatSeconds, formatTenths} from '../../lib/format';
import {useBackendEvent, useElapsed, useReportBusy, type BusyReason} from '../../lib/hooks';
import {roundTenth} from '../../lib/youtube';
import type {Language} from '../../lib/scripts';
import {Icon, Spinner} from '../../components/Icon';
import {Notice} from '../../components/Notice';
import {RangeSlider} from '../../components/RangeSlider';
import {Screen} from '../../components/Screen';
import {intlLocale, strings} from '../../i18n';
import {
  CleanOption,
  CleanProgressBlock,
  saveCleanDefault,
  useCleanRun,
  VersionChoice,
  type Cleaning,
} from './Cleaning';
import {ModeSwitch} from './ModeSwitch';
import {TakeNotes} from './RecordStep';
import type {FileDraft, Mode, Take, VideoRange} from './types';
import {usePlayback} from './usePlayback';
import {
  CleanFailure,
  DEFAULT_SECS,
  MIN_GOOD_SECS,
  MIN_SECS,
  rangeProblem,
  tc,
  TimeField,
} from './VideoStep';

const t = strings.newVoice;

/** The selection proposed for a file: its first 10 s, or all of a shorter one. */
const defaultRange = (duration: number): VideoRange => ({
  start: 0,
  end: Math.min(DEFAULT_SECS, Math.floor(duration * 10) / 10),
});

const khz = (rate: number) =>
  new Intl.NumberFormat(intlLocale, {maximumFractionDigits: 1}).format(rate / 1000);

/**
 * File mode of the reference step: a file picked with the dialog or dropped
 * on the step, its length and format, a 3 to 20 s selection that can be
 * listened to, then the backend decodes that range only into the
 * `reference` slot, kept whole like a video excerpt. After that the take is
 * reviewed like a video take.
 */
export function FileStep({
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
  title = t.fileTitle,
  intro = null,
  onBack,
  onContinue,
  continueLabel,
  footerStart,
  header = null,
}: {
  kicker: string;
  language: Language;
  take: Take | null;
  onTake: (take: Take | null) => void;
  draft: FileDraft;
  onDraft: (draft: FileDraft) => void;
  /** Choosing a selection rather than reviewing the imported take. */
  picking: boolean;
  onPicking: (picking: boolean) => void;
  consent: boolean;
  onConsent: (consent: boolean) => void;
  clean: boolean;
  onClean: (clean: boolean) => void;
  cleaning: Cleaning;
  /** False while the destination is hidden: no sound. */
  active: boolean;
  onBusy: (reason: BusyReason | null) => void;
  /** null when the mode is fixed (editing a voice's excerpt). */
  onModeChange: ((mode: Mode) => void) | null;
  needsTranscript: boolean;
  title?: string;
  intro?: ReactNode;
  onBack: (() => void) | null;
  onContinue: () => void;
  continueLabel: string;
  footerStart: ReactNode;
  header?: ReactNode;
}) {
  const reviewing = take !== null && !picking;
  const [probing, setProbing] = useState(false);
  const [probeError, setProbeError] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [importError, setImportError] = useState<string | null>(null);
  const [badTime, setBadTime] = useState({start: false, end: false});
  const [dragOver, setDragOver] = useState(false);
  const [dropNote, setDropNote] = useState(false);
  const importingRef = useRef(false);
  const draftRef = useRef(draft);
  useLayoutEffect(() => {
    draftRef.current = draft;
  });
  const playback = usePlayback(active);
  const cleanRun = useCleanRun();
  const consentId = useId();
  const rangeId = useId();
  const elapsed = useElapsed(importing);

  useReportBusy(importing || cleanRun.running ? 'importing' : null, onBusy);

  const info = draft.info;
  const range = draft.range;
  const tooShort = info !== null && info.durationSecs < MIN_SECS;
  const problem = info && !tooShort ? rangeProblem(range, info.durationSecs, t.pastEndFile) : null;
  const timesValid = !badTime.start && !badTime.end;
  const canImport =
    info !== null && !tooShort && problem === null && timesValid && consent && !importing;

  const setRange = (r: VideoRange) => onDraft({...draft, range: r});

  /** Reads a newly chosen file. Choosing the file the draft already has (an
   * edit: the saved file picked again) keeps the selection. */
  const openFile = async (path: string) => {
    playback.stop();
    setProbeError(null);
    setImportError(null);
    setDropNote(false);
    const same = draftRef.current.path === path;
    onDraft({...draftRef.current, path, info: null, changedSince: same && draftRef.current.changedSince});
    setProbing(true);
    try {
      const read = await probeAudioFile(path);
      const keep = same || draftRef.current.keepRange;
      onDraft({
        ...draftRef.current,
        path,
        info: read,
        range: keep ? draftRef.current.range : defaultRange(read.durationSecs),
        keepRange: false,
      });
    } catch (e) {
      setProbeError(errorMessage(e));
    } finally {
      setProbing(false);
    }
  };

  // A draft with a path but nothing read yet (an edit of a file voice): read it.
  const started = useRef(false);
  useEffect(() => {
    if (started.current || !draft.path || draft.info || reviewing) return;
    started.current = true;
    void openFile(draft.path);
    // Once, on entry.
  }, []);

  const choose = async () => {
    try {
      const path = await pickAudioFile(t.fileDialogTitle, t.fileFilter);
      if (path) await openFile(path);
    } catch (e) {
      setProbeError(errorMessage(e));
    }
  };

  // Dropping a file on the step, while choosing.
  const accepting = !reviewing && !importing && !cleanRun.running && active;
  useBackendEvent(onFileDrop, (e) => {
    if (!accepting) return;
    setDragOver(e.over);
    if (e.paths.length > 1) setDropNote(true);
    else if (e.paths.length === 1) void openFile(e.paths[0]);
  });
  useEffect(() => {
    if (!accepting) setDragOver(false);
  }, [accepting]);

  // Leaving must not leave an import running (the hook stops the sound).
  useEffect(
    () => () => {
      if (importingRef.current) cancelImport().catch(() => {});
    },
    [],
  );

  const runImport = async () => {
    if (!info || !canImport || !draft.path) return;
    playback.stop();
    setImportError(null);
    setCancelling(false);
    cleanRun.clearError();
    onTake(null);
    importingRef.current = true;
    setImporting(true);
    let imported: Take | null = null;
    try {
      const r = await importReferenceFromFile(draft.path, range.start, range.end);
      imported = {
        duration: r.durationSecs,
        trimmed: r.trimmedSecs,
        cut: r.cutSecs,
        capped: false,
        quiet: false,
        clipped: false,
        language: language.id,
        mode: 'file',
        source: r.source,
        cleaning: null,
        version: null,
        noisy: r.noisy ?? false,
        snrDb: r.snrDb ?? null,
      };
    } catch (e) {
      if (e !== 'cancelled') setImportError(errorMessage(e));
    } finally {
      importingRef.current = false;
      setImporting(false);
      setCancelling(false);
    }
    if (!imported) return;
    // Waits for the cleaner's download if one runs.
    const doClean = clean && (await cleaning.ready());
    if (doClean || cleaning.capability?.available) saveCleanDefault(clean);
    const result = doClean ? ((await cleanRun.run(imported)) ?? imported) : imported;
    onTake(result);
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

  const leave = (go: () => void) => {
    playback.stop();
    go();
  };

  const changeMode = (next: Mode) => {
    playback.stop();
    onTake(null);
    onModeChange?.(next);
  };

  const selectionLength = Math.max(0, roundTenth(range.end - range.start));
  const listenSelection = () => {
    if (!draft.path) return;
    const {start, end} = range;
    void playback.toggle('selection', end - start, () =>
      playAudioFileRange(draft.path as string, start, end),
    );
  };

  // ------------------------------------------------------------ cleaning

  if (cleanRun.running) {
    return (
      <Screen kicker={kicker} title={title} actions={<>{footerStart}</>}>
        <CleanProgressBlock clean={cleanRun} />
      </Screen>
    );
  }

  // ------------------------------------------------------------ review

  if (reviewing && take) {
    const warnings: string[] = [];
    if (take.duration < MIN_SECS) warnings.push(t.fileTooShort);
    else if (take.duration < MIN_GOOD_SECS) {
      warnings.push(t.warnShort(formatSeconds(Math.floor(take.duration))));
    }
    const source = take.source?.kind === 'file' ? take.source : null;
    const listening = playback.playing === 'reference';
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
              <button type="button" className="button button-primary" onClick={() => leave(onContinue)}>
                {continueLabel}
              </button>
            )}
          </>
        }>
        {header}
        {onModeChange && (
          <ModeSwitch mode="file" hasTake needsTranscript={needsTranscript} disabled={false} onChange={changeMode} />
        )}
        <div className="recorder">
          {source && (
            <p className="take-source">
              {t.fileTakeFrom(source.fileName, tc(source.startSecs), tc(source.endSecs))}
            </p>
          )}
          <div className="recorder-row">
            <div className="recorder-status">
              <div className="audio-pill">
                {!take.cleaning && (
                  <button
                    type="button"
                    className={`audio-pill-btn${listening ? ' is-playing' : ''}`}
                    onClick={() => playback.toggle('reference', take.duration, () => playClip('reference'))}
                    aria-label={listening ? t.stopListening : t.listen}>
                    <Icon name={listening ? 'stop' : 'play'} size={15} />
                  </button>
                )}
                <span className="tabular">{t.takeLength(formatDuration(take.duration))}</span>
                {listening && (
                  <progress
                    className="bar bar-thin audio-pill-progress"
                    max={1}
                    value={playback.fraction}
                    aria-hidden="true"
                  />
                )}
              </div>
            </div>
            <button
              type="button"
              className="button"
              onClick={() => {
                playback.stop();
                onPicking(true);
              }}>
              <Icon name="refresh" />
              {t.chooseAnotherRange}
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
        <VersionChoice take={take} onTake={onTake} playback={playback} />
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
          <Notice tone="info">{t.fileTakeWarning}</Notice>
        </div>
      </Screen>
    );
  }

  // ------------------------------------------------------------ picking

  const disabledReason = !consent ? `${consentId}-hint` : problem ? `${rangeId}-problem` : undefined;
  const listeningSelection = playback.playing === 'selection';

  return (
    <Screen
      kicker={kicker}
      title={title}
      actions={
        <>
          {footerStart}
          {onBack && (
            <button type="button" className="button" onClick={() => leave(onBack)} disabled={importing}>
              {strings.common.back}
            </button>
          )}
          <span className="spacer" />
          {!importing && (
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
          mode="file"
          hasTake={take !== null}
          needsTranscript={needsTranscript}
          disabled={importing}
          onChange={changeMode}
        />
      )}
      {intro && !importing && intro}

      {take?.source?.kind === 'file' && !importing && (
        <Notice
          tone="info"
          action={
            <button type="button" className="button" onClick={() => onPicking(false)}>
              {t.backToTake}
            </button>
          }>
          {t.fileTakeFrom(take.source.fileName, tc(take.source.startSecs), tc(take.source.endSecs))}
        </Notice>
      )}

      {importing && (
        <div className="progress-block" role="status">
          <div className="progress-line">
            <Spinner size={16} />
            <span>{cancelling ? t.importCancelling : t.importStages.extracting}</span>
            <span className="tabular muted">{formatDuration(elapsed)}</span>
          </div>
          <div>
            <button type="button" className="button" onClick={cancel} disabled={cancelling} autoFocus>
              {t.importCancel}
            </button>
          </div>
        </div>
      )}

      {importError && !importing && (
        <Notice
          tone="error"
          title={t.importError}
          action={
            <button type="button" className="button" onClick={runImport} disabled={!canImport}>
              <Icon name="refresh" />
              {strings.common.retry}
            </button>
          }>
          {importError}
        </Notice>
      )}

      <div className="video-pick" hidden={importing}>
        <p className="lead">{t.fileLead}</p>

        <div className={`file-drop${dragOver ? ' is-over' : ''}`}>
          {dragOver ? (
            <p className="file-drop-active">{t.dropActive}</p>
          ) : (
            <>
              <div className="file-drop-row">
                <button type="button" className="button" onClick={choose} disabled={probing}>
                  <Icon name="folder" />
                  {draft.path ? t.pickAnotherFile : t.pickFile}
                </button>
                <span className="muted">{t.dropHint}</span>
              </div>
              <p className="muted small">{t.fileFormats}</p>
            </>
          )}
        </div>
        {dropNote && <Notice tone="info">{t.dropOne}</Notice>}

        {probing && (
          <div className="progress-line" role="status">
            <Spinner size={16} />
            <span>{t.fileReading}</span>
          </div>
        )}

        {probeError && !probing && (
          <Notice tone="error" title={t.fileError}>
            {probeError}
          </Notice>
        )}

        {info && !probing && (
          <div className="file-info">
            <p className="take-source">{info.fileName}</p>
            <p className="muted small tabular">
              {t.fileFacts(
                tc(info.durationSecs),
                t.fileRate(khz(info.sampleRate)),
                t.fileChannels(info.channels),
                info.codec,
              )}
              {info.hasVideo && <> · {t.fileIsVideo}</>}
            </p>
          </div>
        )}

        {info && tooShort && <Notice tone="warning">{t.fileTooShort}</Notice>}
        {info && draft.changedSince && <Notice tone="warning">{t.fileChangedSince}</Notice>}

        {info && !tooShort && (
          <fieldset className="range" aria-describedby={`${rangeId}-why`}>
            <legend className="range-title">{t.rangeTitle}</legend>
            <p id={`${rangeId}-why`} className="muted small range-why">
              {t.rangeWhyFile}
            </p>
            <RangeSlider
              duration={info.durationSecs}
              start={range.start}
              end={range.end}
              minSecs={MIN_SECS}
              maxSecs={20}
              label={t.rangeTrackLabel}
              startLabel={t.rangeStart}
              endLabel={t.rangeEnd}
              formatTime={tc}
              onChange={(next) => setRange(next)}
            />
            <TimeField
              label={t.rangeStart}
              value={range.start}
              onChange={(start) => setRange({...range, start})}
              onInvalid={(bad) => setBadTime((b) => (b.start === bad ? b : {...b, start: bad}))}
              setHereLabel={null}
              onSetHere={() => {}}
              canSetHere={false}
              max={info.durationSecs}
              describedBy={problem ? `${rangeId}-problem` : undefined}
            />
            <TimeField
              label={t.rangeEnd}
              value={range.end}
              onChange={(end) => setRange({...range, end})}
              onInvalid={(bad) => setBadTime((b) => (b.end === bad ? b : {...b, end: bad}))}
              setHereLabel={null}
              onSetHere={() => {}}
              canSetHere={false}
              max={info.durationSecs}
              describedBy={problem ? `${rangeId}-problem` : undefined}
            />
            <div className="range-summary">
              <span className="tabular" aria-live="polite">
                {t.selectionLength(formatTenths(selectionLength))}
              </span>
              <span className="spacer" />
              <button
                type="button"
                className="button button-small"
                onClick={listenSelection}
                disabled={!listeningSelection && (problem !== null || !timesValid)}>
                <Icon name={listeningSelection ? 'stop' : 'play'} size={14} />
                {listeningSelection ? t.stopListenSelection : t.listenSelection}
              </button>
            </div>
            {listeningSelection && (
              <progress className="bar bar-thin" max={1} value={playback.fraction} aria-hidden="true" />
            )}
            {problem && (
              <span id={`${rangeId}-problem`} className="field-error" role="alert">
                {problem}
              </span>
            )}
            {playback.error && <span className="field-error">{playback.error}</span>}
          </fieldset>
        )}

        <div className="consent">
          <label className="checkbox">
            <input type="checkbox" checked={consent} onChange={(e) => onConsent(e.target.checked)} />
            <span>{t.consentFile}</span>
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
