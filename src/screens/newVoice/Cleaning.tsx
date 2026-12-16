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

import {useEffect, useId, useLayoutEffect, useRef, useState} from 'react';
import {
  CLEAN_REFERENCE_SETTING,
  cancelClean,
  chooseReferenceVersion,
  cleanReference,
  getCleaningCapability,
  getSettingsDocument,
  onCleanProgress,
  playReferenceVersion,
  updateSettings,
  type CleaningCapability,
  type CleanProgress,
  type ReferenceVersion,
} from '../../lib/api';
import {errorMessage, formatBytes, formatDuration, formatTenths} from '../../lib/format';
import {useBackendEvent, useElapsed} from '../../lib/hooks';
import {Icon, Spinner} from '../../components/Icon';
import {Notice} from '../../components/Notice';
import {strings} from '../../i18n';
import {InstallArea} from './ModelPicker';
import type {Take} from './types';
import {useCleanerInstall} from './useCleanerInstall';
import type {usePlayback} from './usePlayback';

const t = strings.newVoice;

/**
 * Whether cleaning can run now (null while it is being asked), and the
 * download of a cleaner that is offered but not installed. Held by the flow,
 * so that a download survives moving between steps; leaving the flow
 * cancels it (the next one resumes).
 */
export function useCleaning() {
  const [capability, setCapability] = useState<CleaningCapability | null>(null);
  const latest = useRef(capability);
  useLayoutEffect(() => {
    latest.current = capability;
  });
  useEffect(() => {
    let live = true;
    getCleaningCapability()
      .then((c) => live && setCapability(c))
      .catch(() => live && setCapability({available: false, reason: 'no-cleaner', cleaners: []}));
    return () => {
      live = false;
    };
  }, []);
  const installer = useCleanerInstall(setCapability);
  /** What ticking the option downloads, when nothing is installed yet. */
  const missing =
    capability && !capability.available ? (capability.cleaners.find((c) => !c.installed) ?? null) : null;
  const startInstall = () =>
    missing ? installer.start(missing.id) : Promise.resolve(latest.current?.available === true);
  /**
   * True when cleaning can run, waiting for a download in progress first:
   * an import finished during the download cleans once it is done.
   */
  const ready = async (): Promise<boolean> => {
    if (latest.current?.available) return true;
    const pending = installer.pending();
    return pending ? pending : false;
  };
  return {
    capability,
    install: installer.install,
    missing,
    startInstall,
    cancelInstall: installer.cancel,
    ready,
  };
}

export type Cleaning = ReturnType<typeof useCleaning>;

/** The option's default, from the backend settings (true until changed). */
export async function readCleanDefault(): Promise<boolean> {
  try {
    const doc = await getSettingsDocument();
    for (const s of doc.sections) {
      const e = s.settings.find((x) => x.key === CLEAN_REFERENCE_SETTING);
      if (e) return e.value === true;
    }
  } catch {
    // The default below.
  }
  return true;
}

/** Remembers the answer as the next default; a failure only costs that. */
export const saveCleanDefault = (value: boolean) =>
  updateSettings({[CLEAN_REFERENCE_SETTING]: value}).catch(() => {});

/**
 * The option is worded from what the cleaners remove: a speech denoiser
 * alone must not promise to remove music.
 */
const removesMusic = (c: CleaningCapability | null) =>
  c?.cleaners.some((x) => x.removes.includes('music')) ?? false;

/**
 * "Clean the audio", asked at each import. Shown disabled, with the reason,
 * when the build has no cleaner. When the cleaner is offered but not
 * installed, ticking the option downloads it in place (size shown first,
 * progress, cancel; a retry resumes); an import done meanwhile waits for it.
 */
export function CleanOption({
  checked,
  onChange,
  cleaning,
  disabled = false,
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  cleaning: Cleaning;
  disabled?: boolean;
}) {
  const id = useId();
  const {capability, install, missing} = cleaning;
  const offered = capability !== null && capability.cleaners.length > 0;
  const usable = capability?.available === true;
  const downloading = install !== null && install.phase !== 'error';
  const music = removesMusic(capability);
  const change = (on: boolean) => {
    if (on && !usable && !downloading) void cleaning.startInstall();
    onChange(on);
  };
  let hint: string;
  if (capability === null) hint = music ? t.cleanHint : t.cleanHintNoise;
  else if (!offered) hint = t.cleanUnavailable;
  else if (usable || !missing) hint = music ? t.cleanHint : t.cleanHintNoise;
  else hint = t.cleanNeedsDownload(missing.name, formatBytes(missing.downloadBytes, 1));
  return (
    <div className="clean-option">
      <label className="checkbox">
        <input
          type="checkbox"
          checked={(usable || downloading) && checked}
          disabled={!offered || disabled}
          onChange={(e) => change(e.target.checked)}
          aria-describedby={`${id}-hint`}
        />
        <span>{music ? t.cleanLabel : t.cleanLabelNoise}</span>
      </label>
      <p id={`${id}-hint`} className="muted small clean-hint">
        {hint}
      </p>
      {!usable && missing && install && (
        <InstallArea
          name={missing.name}
          bytes={missing.downloadBytes}
          install={install}
          otherRunning={false}
          onInstall={() => void cleaning.startInstall()}
          onCancel={cleaning.cancelInstall}
        />
      )}
    </div>
  );
}

/**
 * Runs `cleanReference` with its progress and cancel. `run` resolves with
 * the take as it is afterwards (cleaned, the cleaned version chosen), or null
 * when cancelled or failed (the error is kept).
 */
export function useCleanRun() {
  const [running, setRunning] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [progress, setProgress] = useState<CleanProgress | null>(null);
  const [error, setError] = useState<string | null>(null);
  const runningRef = useRef(false);
  const elapsed = useElapsed(running);

  useBackendEvent(onCleanProgress, (p) => {
    if (runningRef.current) setProgress(p);
  });

  useEffect(
    () => () => {
      if (runningRef.current) cancelClean().catch(() => {});
    },
    [],
  );

  const run = async (take: Take): Promise<Take | null> => {
    setError(null);
    setProgress(null);
    setCancelling(false);
    runningRef.current = true;
    setRunning(true);
    try {
      const r = await cleanReference();
      return {...take, duration: r.durationSecs, cleaning: r.cleaning, version: 'cleaned'};
    } catch (e) {
      if (e !== 'cancelled') setError(errorMessage(e));
      return null;
    } finally {
      runningRef.current = false;
      setRunning(false);
      setCancelling(false);
    }
  };

  const cancel = () => {
    setCancelling(true);
    cancelClean().catch((e) => {
      setCancelling(false);
      setError(errorMessage(e));
    });
  };

  return {running, cancelling, progress, error, elapsed, run, cancel, clearError: () => setError(null)};
}

/** The progress block while cleaning runs, with its Cancel button. */
export function CleanProgressBlock({clean}: {clean: ReturnType<typeof useCleanRun>}) {
  if (!clean.running) return null;
  const p = clean.progress;
  return (
    <div className="progress-block" role="status">
      <div className="progress-line">
        <Spinner size={16} />
        <span>{clean.cancelling ? t.importCancelling : t.cleaning}</span>
        <span className="tabular muted">{formatDuration(clean.elapsed)}</span>
      </div>
      <progress className="bar" max={1} value={p?.fraction ?? 0} aria-label={t.cleaning} />
      {p && <p className="muted small">{p.cleanerName}</p>}
      <div>
        <button
          type="button"
          className="button"
          onClick={clean.cancel}
          disabled={clean.cancelling}
          autoFocus>
          {t.importCancel}
        </button>
      </div>
    </div>
  );
}

/**
 * Original and cleaned, each with Listen, and the one to clone (cleaned by
 * default): cleaning can damage a voice (thin, metallic), and only the ear
 * can tell. Changing it updates the take, which drops its transcript.
 */
export function VersionChoice({
  take,
  onTake,
  playback,
}: {
  take: Take;
  onTake: (take: Take) => void;
  playback: ReturnType<typeof usePlayback>;
}) {
  const name = useId();
  const [error, setError] = useState<string | null>(null);
  if (!take.cleaning || !take.version) return null;
  const stages = take.cleaning.stages;
  const secs = stages.reduce((n, s) => n + s.secs, 0);
  const choose = (version: ReferenceVersion) => {
    if (version === take.version) return;
    setError(null);
    playback.stop();
    chooseReferenceVersion(version)
      .then(() => onTake({...take, version}))
      .catch((e) => setError(errorMessage(e)));
  };
  const row = (version: ReferenceVersion, label: string, detail: string) => {
    const key = `version-${version}`;
    const on = playback.playing === key;
    return (
      <div className="version-row">
        <label className="checkbox">
          <input
            type="radio"
            name={name}
            checked={take.version === version}
            onChange={() => choose(version)}
          />
          <span>
            <span className="version-name">{label}</span>
            <span className="muted small"> {detail}</span>
          </span>
        </label>
        <button
          type="button"
          className="button button-small"
          onClick={() => playback.toggle(key, take.duration, () => playReferenceVersion(version))}
          aria-label={`${on ? t.stopListening : t.listen}: ${label}`}>
          <Icon name={on ? 'stop' : 'play'} size={14} />
          {on ? t.stopListening : t.listen}
        </button>
        {on && (
          <progress className="bar bar-thin" max={1} value={playback.fraction} aria-hidden="true" />
        )}
      </div>
    );
  };
  return (
    <fieldset className="version-choice">
      <legend className="range-title">{t.choiceTitle}</legend>
      <p className="muted small range-why">{t.choiceLead}</p>
      {row('cleaned', t.versionCleaned, t.versionCleanedDetail(stages.map((s) => s.name).join(', '), formatTenths(secs)))}
      {row('original', t.versionOriginal, t.versionOriginalDetail)}
      {error && (
        <Notice tone="error" title={strings.common.errorTitle}>
          {error}
        </Notice>
      )}
    </fieldset>
  );
}
