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
  cancelModelInstall,
  installModel,
  showSettingsSection,
  onModelProgress,
  type LanguageId,
  type ModelId,
  type ModelInfo,
} from '../../lib/api';
import {errorMessage, formatBytes, formatPercent} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';
import {findLanguage} from '../../lib/scripts';
import {Icon, Spinner} from '../../components/Icon';
import {languageName, locale, strings} from '../../i18n';

import {modelsForCloning} from '../../lib/models';
import {tooLargeLine} from '../../lib/tooLarge';
const t = strings.newVoice;

/** Can clone a voice in `language` right now. */
export const canUse = (model: ModelInfo, language: LanguageId | null) =>
  model.installed && model.clones && (language === null || model.languages.includes(language));

/**
 * The model to preselect: `preferred` (the last one used) if it can be used,
 * else the first one that can, in the backend's display order.
 */
export const pickModel = (
  models: ModelInfo[],
  language: LanguageId | null,
  preferred: ModelId | null,
): ModelId | null =>
  (models.find((m) => m.id === preferred && canUse(m, language)) ??
    models.find((m) => canUse(m, language)))?.id ?? null;

/** A download shown by `InstallArea`, whatever kind of model it is. */
export interface InstallState {
  phase: 'running' | 'cancelling' | 'error';
  downloaded: number | null;
  total: number | null;
  error: string | null;
}

export interface ModelInstall extends InstallState {
  model: ModelId;
}

/**
 * One model download at a time, as the backend allows. The state lives in
 * the flow, not in the picker, so that it survives moving between steps.
 * Leaving the flow cancels a download that is still running; it resumes
 * where it stopped next time.
 */
/** The short description of a model: the UI's own for the built-in ones,
 * the manifest's sentence (English) for the others. */
export function modelDescription(m: ModelInfo): string {
  const own = (t.modelDescriptions as Record<string, string>)[m.id];
  return own ?? m.description ?? '';
}

export function useModelInstall(onInstalled: (models: ModelInfo[], id: ModelId) => void) {
  const [install, setInstall] = useState<ModelInstall | null>(null);
  const running = useRef<ModelId | null>(null);
  const cancelling = useRef(false);
  const installed = useRef(onInstalled);
  useLayoutEffect(() => {
    installed.current = onInstalled;
  });

  useBackendEvent(onModelProgress, (p) => {
    setInstall((prev) =>
      prev && prev.model === p.model && prev.phase !== 'error'
        ? {
            ...prev,
            downloaded: p.downloadedBytes,
            total: p.totalBytes,
          }
        : prev,
    );
  });

  useEffect(
    () => () => {
      if (running.current !== null) {
        cancelModelInstall().catch((e) => console.error('cancelModelInstall failed', e));
      }
    },
    [],
  );

  /**
   * `languages`: for a model with one component per language, those to add;
   * the interface's language is always taken.
   */
  const start = (id: ModelId, languages?: string[]) => {
    if (running.current !== null) return;
    running.current = id;
    cancelling.current = false;
    setInstall((prev) => ({
      model: id,
      phase: 'running',
      // A retry resumes: keep the bar where it was until the backend speaks.
      downloaded: prev?.model === id ? prev.downloaded : null,
      total: prev?.model === id ? prev.total : null,
      error: null,
    }));
    installModel(id, [...new Set([locale as string, ...(languages ?? [])])])
      .then((list) => {
        running.current = null;
        setInstall(null);
        installed.current(list, id);
      })
      .catch((e) => {
        running.current = null;
        // The backend rejects a cancelled install with exactly 'cancelled';
        // the local flag covers a cancel that surfaced as another error.
        if (e === 'cancelled' || cancelling.current) {
          setInstall(null);
        } else {
          setInstall((prev) =>
            prev && {...prev, phase: 'error', error: errorMessage(e)},
          );
        }
      });
  };

  const cancel = () => {
    cancelling.current = true;
    setInstall((prev) => prev && {...prev, phase: 'cancelling'});
    cancelModelInstall().catch((e) => console.error('cancelModelInstall failed', e));
  };

  return {install, start, cancel};
}

/**
 * A model's download in place: the button, then byte progress with cancel,
 * then the error with retry. Shared by the voice model picker and the
 * Models screen, for voice and speech-to-text models alike.
 */
export function InstallArea({
  name,
  bytes,
  label,
  install,
  otherRunning,
  onInstall,
  onCancel,
}: {
  /** Product name, for the progress bar's label. */
  name: string;
  /** Download size. */
  bytes: number;
  /** The button's label, when not "Download (size)". */
  label?: string;
  /** This model's download, if one ran or runs. */
  install: InstallState | null;
  /** Another model is downloading: the backend takes one at a time. */
  otherRunning: boolean;
  onInstall: () => void;
  onCancel: () => void;
}) {
  if (install === null) {
    return (
      <div className="model-install">
        <button
          type="button"
          className="button button-small"
          onClick={onInstall}
          disabled={otherRunning}>
          <Icon name="download" size={14} />
          {label ?? t.modelDownload(formatBytes(bytes, 1))}
        </button>
      </div>
    );
  }

  const hasBytes = install.total !== null && install.total > 0;
  const fraction = hasBytes ? Math.min(1, (install.downloaded ?? 0) / install.total!) : 0;
  return (
    <div className="model-install" aria-busy={install.phase !== 'error'}>
      {hasBytes ? (
        <progress
          className="bar"
          max={1}
          value={fraction}
          aria-label={t.modelDownloading(name)}
        />
      ) : (
        install.phase !== 'error' && (
          <div className="progress-line">
            <Spinner size={14} />
            <span>{t.modelPreparing}</span>
          </div>
        )
      )}
      <div className="model-install-row">
        {hasBytes && (
          <span className="tabular muted small">
            {strings.setup.bytes(
              formatBytes(install.downloaded ?? 0),
              formatBytes(install.total!),
            )}
            {' · '}
            {formatPercent(Math.floor(fraction * 100) / 100)}
          </span>
        )}
        <span className="spacer" />
        {install.phase === 'error' ? (
          <button type="button" className="button button-small" onClick={onInstall}>
            <Icon name="refresh" size={14} />
            {strings.common.retry}
          </button>
        ) : (
          <button
            type="button"
            className="button button-small"
            onClick={onCancel}
            disabled={install.phase === 'cancelling'}>
            {install.phase === 'cancelling' ? t.modelCancelling : strings.common.cancel}
          </button>
        )}
      </div>
      {install.phase === 'error' && (
        <p className="model-install-error" role="alert">
          {t.modelDownloadError} {install.error}{' '}
          <span className="muted">{strings.setup.retryHint}</span>
        </p>
      )}
    </div>
  );
}

/**
 * The models that clone the voice, as cards in the style of the recording
 * modes, each with a checkbox: one voice is made per model ticked, from the
 * same recording. A model that is not installed offers its download in place
 * and cannot be ticked until it is installed.
 */
export function ModelPicker({
  models,
  current = null,
  value,
  language,
  install,
  onChange,
  onInstall,
  onCancelInstall,
}: {
  models: ModelInfo[];
  /** The current voice model (`currentModelId`): listed first, marked. */
  current?: ModelId | null;
  /** The models ticked. */
  value: ModelId[];
  /** The voice language; null before one is chosen. */
  language: LanguageId | null;
  install: ModelInstall | null;
  onChange: (ids: ModelId[]) => void;
  onInstall: (id: ModelId) => void;
  onCancelInstall: () => void;
}) {
  const name = useId();
  const busyInstalling = install !== null && install.phase !== 'error';
  const noneUsable = language !== null && !models.some((m) => canUse(m, language));
  const noneTicked =
    !noneUsable && !models.some((m) => value.includes(m.id) && canUse(m, language));
  const toggle = (id: ModelId, on: boolean) =>
    onChange(on ? [...value.filter((v) => v !== id), id] : value.filter((v) => v !== id));

  return (
    <fieldset className="language-fieldset">
      <legend className="field-label">{t.modelLabel}</legend>
      <p className="field-hint">{t.modelHint}</p>
      <div className="mode-switch model-switch">
        {modelsForCloning(models, current).map((m) => {
          const speaks = language === null || m.languages.includes(language);
          const usable = m.clones && canUse(m, language);
          const isCurrent = m.id === current;
          const descId = `${name}-${m.id}`;
          const ticked = value.includes(m.id) && usable;
          return (
            <div
              key={m.id}
              className={
                speaks
                  ? 'mode-option model-option model-check'
                  : 'mode-option model-option model-check is-unavailable'
              }>
              <label className="model-select">
                <input
                  type="checkbox"
                  value={m.id}
                  checked={ticked}
                  disabled={!usable}
                  onChange={(e) => toggle(m.id, e.target.checked)}
                  onKeyDown={(e) => {
                    // Enter would submit the details form; on a card it ticks,
                    // as Space does.
                    if (e.key === 'Enter') {
                      e.preventDefault();
                      toggle(m.id, !ticked);
                    }
                  }}
                  aria-describedby={descId}
                />
                <span className="mode-name">{m.name}</span>
              </label>
              <span id={descId} className="model-facts">
                <span className="mode-hint">{modelDescription(m)}</span>
                <span className="tags">
                  {isCurrent && <span className="tag">{t.modelCurrent}</span>}
                  {!m.commercialUse && (
                    <span className="tag" title={m.license}>
                      {t.modelNonCommercial}
                    </span>
                  )}
                  {!m.installed && <span className="tag">{t.modelNotInstalled}</span>}
                </span>
                {!m.clones && (m.cloning === undefined || m.cloning.state === 'not-supported') && (
                  <span className="model-reason">{t.modelNoClone}</span>
                )}
                {/* A warning on the model picked, or on one about to be installed. */}
                {m.tooLarge && (ticked || !m.installed) && (
                  <span className="model-reason" role={ticked ? 'alert' : undefined}>
                    {tooLargeLine(m.tooLarge)}
                  </span>
                )}
                {m.clones && !speaks && language !== null && (
                  <span className="model-reason">
                    {t.modelLanguageUnsupported(
                      languageName(language) ?? findLanguage(language)?.nativeName ?? language,
                    )}
                  </span>
                )}
              </span>
              {(m.cloning?.state === 'needs-token' || m.cloning?.state === 'needs-terms') && (
                <div className="model-install">
                  <span className="model-reason">
                    {m.cloning.state === 'needs-token' ? t.modelNeedsToken : t.modelNeedsTerms}
                  </span>
                  <button
                    type="button"
                    className="button button-small"
                    onClick={() => void showSettingsSection('huggingface').catch(() => {})}>
                    <Icon name="settings" size={14} />
                    {t.modelEnterToken}
                  </button>
                </div>
              )}
              {m.installed && m.cloning?.state === 'needs-install' && m.cloning.component === 'cloning' && (
                <InstallArea
                  name={m.name}
                  bytes={m.cloning.bytes}
                  label={t.modelInstallCloning(formatBytes(m.cloning.bytes, 1))}
                  install={install?.model === m.id ? install : null}
                  otherRunning={busyInstalling && install?.model !== m.id}
                  onInstall={() => onInstall(m.id)}
                  onCancel={onCancelInstall}
                />
              )}
              {!m.installed && (
                <InstallArea
                  name={m.name}
                  bytes={m.installBytes}
                  install={install?.model === m.id ? install : null}
                  otherRunning={busyInstalling && install?.model !== m.id}
                  onInstall={() => onInstall(m.id)}
                  onCancel={onCancelInstall}
                />
              )}
            </div>
          );
        })}
      </div>
      {noneUsable && <p className="field-error">{t.modelNoneUsable}</p>}
      {noneTicked && (
        <p className="field-error" role="status">
          {t.modelPickOne}
        </p>
      )}
    </fieldset>
  );
}
