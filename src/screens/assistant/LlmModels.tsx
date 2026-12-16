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

import {useEffect, useLayoutEffect, useRef, useState} from 'react';
import {
  cancelModelInstall,
  installLlmModel,
  onLlmModelProgress,
  onModelProgress,
  onSttModelProgress,
  removeLlmModel,
  selectLlmModel,
  type LlmModelId,
  type LlmModelInfo,
} from '../../lib/api';
import {ordered} from '../../lib/current';
import {approxSize, errorMessage, formatBytes} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';
import {ConfirmModal} from '../../components/ConfirmModal';
import {Icon, Spinner} from '../../components/Icon';
import {Notice} from '../../components/Notice';
import {strings} from '../../i18n';
import {InstallArea, type InstallState} from '../newVoice/ModelPicker';

const t = strings.brain;

export interface LlmInstall extends InstallState {
  model: LlmModelId;
}

/** Progress events of another download with no news for this long: it is over. */
const FOREIGN_STALE_MS = 5000;

/**
 * One local model download at a time, as `useSttInstall` does. The backend
 * has one install slot for every kind of model: a voice or speech-to-text
 * download started elsewhere is seen by its progress events, so the buttons
 * here wait instead of being refused.
 */
export function useLlmInstall(onInstalled: (models: LlmModelInfo[]) => void) {
  const [install, setInstall] = useState<LlmInstall | null>(null);
  const [foreign, setForeign] = useState(false);
  const running = useRef<LlmModelId | null>(null);
  const cancelling = useRef(false);
  const foreignTimer = useRef<number | null>(null);
  const installed = useRef(onInstalled);
  useLayoutEffect(() => {
    installed.current = onInstalled;
  });

  useBackendEvent(onLlmModelProgress, (p) => {
    setInstall((prev) =>
      prev && prev.model === p.model && prev.phase !== 'error'
        ? {
            ...prev,
            downloaded: p.downloadedBytes ?? prev.downloaded,
            total: p.totalBytes ?? prev.total,
          }
        : prev,
    );
  });

  const sawForeign = () => {
    setForeign(true);
    if (foreignTimer.current !== null) window.clearTimeout(foreignTimer.current);
    foreignTimer.current = window.setTimeout(() => setForeign(false), FOREIGN_STALE_MS);
  };
  useBackendEvent(onModelProgress, sawForeign);
  useBackendEvent(onSttModelProgress, sawForeign);

  useEffect(
    () => () => {
      if (foreignTimer.current !== null) window.clearTimeout(foreignTimer.current);
      if (running.current !== null) {
        cancelModelInstall().catch((e) => console.error('cancelModelInstall failed', e));
      }
    },
    [],
  );

  const start = (id: LlmModelId) => {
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
    installLlmModel(id)
      .then((list) => {
        running.current = null;
        setInstall(null);
        installed.current(list);
      })
      .catch((e) => {
        running.current = null;
        if (e === 'cancelled' || cancelling.current) {
          setInstall(null);
        } else {
          setInstall((prev) => prev && {...prev, phase: 'error', error: errorMessage(e)});
        }
      });
  };

  const cancel = () => {
    cancelling.current = true;
    setInstall((prev) => prev && {...prev, phase: 'cancelling'});
    cancelModelInstall().catch((e) => console.error('cancelModelInstall failed', e));
  };

  const runs = install !== null && install.phase !== 'error';
  return {install, start, cancel, busy: runs || foreign, foreign: foreign && !runs};
}

export type LlmInstallState = ReturnType<typeof useLlmInstall>;

const size = (bytes: number) => formatBytes(bytes, 1);

/** The llama.cpp runtime's download, approximately (the pinned release archive). */
export const LLAMA_RUNTIME_BYTES = 17_000_000;

/** Registry facts in one line: download, memory, context, licence. */
const facts = (m: LlmModelInfo) =>
  [
    t.modelDownloadSize(size(m.bytes)),
    t.modelMemory(approxSize(m.approxMemoryBytes)),
    t.modelContext(new Intl.NumberFormat().format(m.contextSize)),
    strings.models.license(m.license),
  ].join(' · ');

/**
 * The local language models: install with byte progress (resumable, one at a
 * time with every other model download), remove, and the one the assistant
 * uses. Used by the assistant's setup; the Models screen links to it.
 */
export function LlmModels({
  models,
  install,
  onChanged,
}: {
  models: LlmModelInfo[];
  install: LlmInstallState;
  onChanged: (models: LlmModelInfo[]) => void;
}) {
  const [confirming, setConfirming] = useState<LlmModelInfo | null>(null);
  const [removing, setRemoving] = useState<LlmModelInfo | null>(null);
  const [removeBusy, setRemoveBusy] = useState(false);
  const [removeError, setRemoveError] = useState<string | null>(null);
  const [selecting, setSelecting] = useState<LlmModelId | null>(null);
  const [error, setError] = useState<string | null>(null);

  const select = (id: LlmModelId) => {
    if (selecting !== null) return;
    setError(null);
    setSelecting(id);
    selectLlmModel(id)
      .then(onChanged)
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setSelecting(null));
  };

  const remove = () => {
    if (!removing) return;
    setRemoveBusy(true);
    setRemoveError(null);
    removeLlmModel(removing.id)
      .then((list) => {
        onChanged(list);
        setRemoving(null);
      })
      .catch((e) => setRemoveError(errorMessage(e)))
      .finally(() => setRemoveBusy(false));
  };

  const own = install.install;
  return (
    <>
      {error && (
        <Notice tone="error" title={strings.models.actionError}>
          {error}
        </Notice>
      )}
      {install.foreign && <p className="muted small">{t.otherDownload}</p>}
      <ul className="voice-list model-list">
        {ordered(models, [['in-use', (m) => m.selected && m.installed]]).map((m) => (
          <li
            key={m.id}
            className={m.selected && m.installed ? 'model-row is-active' : 'model-row'}>
            <div className="model-row-main">
              <div className="model-row-name">
                <span className="model-row-title">{m.name}</span>
                <span className="tags">
                  {m.isDefault && <span className="tag">{t.recommended}</span>}
                  {m.selected && m.installed && (
                    <span className="tag tag-accent">
                      <Icon name="check" size={12} />
                      {strings.models.inUse}
                    </span>
                  )}
                  {m.loaded && <span className="tag tag-success">{t.inMemory}</span>}
                </span>
              </div>
              <div className="model-row-facts muted small">{facts(m)}</div>
            </div>
            {m.installed ? (
              <div className="row-actions">
                {!m.selected && (
                  <button
                    type="button"
                    className="button button-small"
                    onClick={() => select(m.id)}
                    disabled={selecting !== null}
                    aria-label={`${strings.models.use}: ${m.name}`}>
                    {selecting === m.id && <Spinner size={14} />}
                    {strings.models.use}
                  </button>
                )}
                <button
                  type="button"
                  className="button button-ghost button-icon button-delete"
                  onClick={() => {
                    if (install.busy) return;
                    setRemoveError(null);
                    setRemoving(m);
                  }}
                  aria-disabled={install.busy}
                  aria-label={`${strings.models.remove}: ${m.name}`}
                  title={install.busy ? t.removeDuringDownload : strings.models.remove}>
                  <Icon name="trash" />
                </button>
              </div>
            ) : (
              <div className="model-row-install">
                <InstallArea
                  name={m.name}
                  bytes={m.bytes}
                  install={own?.model === m.id ? own : null}
                  otherRunning={install.busy && own?.model !== m.id}
                  onInstall={() =>
                    // A retry resumes at once; a first download is confirmed.
                    own?.model === m.id ? install.start(m.id) : setConfirming(m)
                  }
                  onCancel={install.cancel}
                />
              </div>
            )}
          </li>
        ))}
      </ul>

      {confirming && (
        <ConfirmModal
          title={t.downloadTitle(confirming.name)}
          confirmLabel={strings.newVoice.modelDownload(size(confirming.bytes))}
          onConfirm={() => {
            install.start(confirming.id);
            setConfirming(null);
          }}
          onCancel={() => setConfirming(null)}>
          {t.downloadBody(
            size(confirming.bytes),
            approxSize(confirming.approxMemoryBytes),
            approxSize(LLAMA_RUNTIME_BYTES),
          )}
        </ConfirmModal>
      )}

      {removing && (
        <ConfirmModal
          title={strings.models.removeTitle(removing.name)}
          confirmLabel={strings.models.remove}
          danger
          working={removeBusy}
          error={removeError}
          onConfirm={remove}
          onCancel={() => setRemoving(null)}>
          {removing.selected ? t.removeSelectedBody(size(removing.bytes)) : strings.models.removeBody(size(removing.bytes))}
        </ConfirmModal>
      )}
    </>
  );
}
