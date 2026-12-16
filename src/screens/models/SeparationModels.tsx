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

import {useState, type ReactNode} from 'react';
import {
  removeIsolationModel,
  removeSpeakerModel,
  type IsolationModelInfo,
  type SpeakerModelInfo,
} from '../../lib/api';
import {errorMessage, formatBytes} from '../../lib/format';
import {openInBrowser} from '../../lib/opener';
import {ConfirmModal} from '../../components/ConfirmModal';
import {Icon} from '../../components/Icon';
import {strings} from '../../i18n';
import {InstallArea} from '../newVoice/ModelPicker';
import type {SlotInstall} from './useSlotInstall';

const t = strings.models;

/** What a row needs, whatever the model. */
interface Row {
  id: string;
  name: string;
  installed: boolean;
  downloadBytes: number;
  diskBytes: number;
}

/**
 * One model row as in the cleaners' section: name and state, facts, then the
 * size on disk with Remove, or the download in place.
 */
function ModelRow({
  model,
  facts,
  notes,
  install,
  installBusy,
  onInstall,
  onCancelInstall,
  onRemove,
}: {
  model: Row;
  facts: ReactNode;
  notes: ReactNode;
  install: SlotInstall | null;
  installBusy: boolean;
  onInstall: () => void;
  onCancelInstall: () => void;
  onRemove: () => void;
}) {
  return (
    <li className="model-row">
      <div className="model-row-main">
        <div className="model-row-name">
          <span className="model-row-title">{model.name}</span>
          <span className="tags">
            <span className="tag">
              {model.installed ? t.installed : strings.newVoice.modelNotInstalled}
            </span>
          </span>
        </div>
        <div className="model-row-facts muted small">{facts}</div>
        {notes}
      </div>
      {model.installed ? (
        <>
          <div className="model-row-size muted small tabular">
            {formatBytes(model.diskBytes || model.downloadBytes, 1)}
          </div>
          <div className="row-actions">
            <button
              type="button"
              className="button button-ghost button-icon button-delete"
              onClick={() => {
                if (!installBusy) onRemove();
              }}
              aria-disabled={installBusy}
              aria-label={`${t.remove}: ${model.name}`}
              title={t.remove}>
              <Icon name="trash" />
            </button>
          </div>
        </>
      ) : (
        <div className="model-row-install">
          <InstallArea
            name={model.name}
            bytes={model.downloadBytes}
            install={install?.id === model.id ? install : null}
            otherRunning={installBusy && install?.id !== model.id}
            onInstall={onInstall}
            onCancel={onCancelInstall}
          />
        </div>
      )}
    </li>
  );
}

/** A removal waiting for its confirmation, then running. */
function useRemoval<T, M extends Row>(remove: (m: M) => Promise<T>, onChanged: (value: T) => void) {
  const [removing, setRemoving] = useState<M | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const ask = (m: M) => {
    setError(null);
    setRemoving(m);
  };
  const confirm = () => {
    if (!removing) return;
    setBusy(true);
    setError(null);
    remove(removing)
      .then((value) => {
        onChanged(value);
        setRemoving(null);
      })
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setBusy(false));
  };
  return {removing, busy, error, ask, confirm, dismiss: () => setRemoving(null)};
}

interface SlotProps {
  install: SlotInstall | null;
  /** A download of any kind runs: the backend takes one at a time. */
  installBusy: boolean;
  onInstall: (id: string) => void;
  onCancelInstall: () => void;
}

/**
 * The speaker model behind the "owner's voice only" filter: licence and
 * credit, install in place, remove with confirmation.
 */
export function SpeakerModel({
  model,
  onChanged,
  ...slot
}: SlotProps & {
  model: SpeakerModelInfo;
  onChanged: (model: SpeakerModelInfo | null) => void;
}) {
  const removal = useRemoval(() => removeSpeakerModel(), onChanged);
  return (
    <>
      <ul className="voice-list model-list">
        <ModelRow
          model={model}
          facts={
            <>
              {t.license(model.licence)}
              {model.attribution && <> · {model.attribution}</>}
            </>
          }
          notes={
            <>
              {model.memoryNote && <div className="muted small">{model.memoryNote}</div>}
              {model.printWaiting && !model.installed && (
                <div className="small">{t.speakerPrintWaiting}</div>
              )}
            </>
          }
          install={slot.install}
          installBusy={slot.installBusy}
          onInstall={() => slot.onInstall(model.id)}
          onCancelInstall={slot.onCancelInstall}
          onRemove={() => removal.ask(model)}
        />
      </ul>
      {removal.removing && (
        <ConfirmModal
          title={t.removeTitle(removal.removing.name)}
          confirmLabel={t.remove}
          danger
          working={removal.busy}
          error={removal.error}
          onConfirm={removal.confirm}
          onCancel={removal.dismiss}>
          {t.speakerRemoveBody(
            formatBytes(removal.removing.diskBytes || removal.removing.downloadBytes, 1),
          )}
        </ConfirmModal>
      )}
    </>
  );
}

/**
 * The models that isolate voices from a video: the separator (needed) and
 * the diarizer (optional). Facts only: role, description, licence, credit,
 * what the install takes on disk.
 */
export function IsolationModels({
  models,
  onChanged,
  ...slot
}: SlotProps & {
  models: IsolationModelInfo[];
  onChanged: (models: IsolationModelInfo[]) => void;
}) {
  const removal = useRemoval((m: IsolationModelInfo) => removeIsolationModel(m.id), onChanged);
  return (
    <>
      <ul className="voice-list model-list">
        {models.map((m) => (
          <ModelRow
            key={m.id}
            model={m}
            facts={
              <>
                {m.kind === 'separator' ? t.isolationSeparator : t.isolationDiarizer} ·{' '}
                <a
                  href={m.licenceUrl}
                  onClick={(e) => {
                    e.preventDefault();
                    openInBrowser(m.licenceUrl).catch((err) => console.error('openInBrowser failed', err));
                  }}>
                  {t.license(m.licence)}
                </a>
                {m.attribution && <> · {m.attribution}</>}
                {!m.installed && m.installBytes > m.downloadBytes && (
                  <> · {t.isolationWithEnv(formatBytes(m.installBytes, 1))}</>
                )}
              </>
            }
            notes={
              <>
                <div className="muted small">{m.description}</div>
                {m.memoryNote && <div className="muted small">{m.memoryNote}</div>}
              </>
            }
            install={slot.install}
            installBusy={slot.installBusy}
            onInstall={() => slot.onInstall(m.id)}
            onCancelInstall={slot.onCancelInstall}
            onRemove={() => removal.ask(m)}
          />
        ))}
      </ul>
      {removal.removing && (
        <ConfirmModal
          title={t.removeTitle(removal.removing.name)}
          confirmLabel={t.remove}
          danger
          working={removal.busy}
          error={removal.error}
          onConfirm={removal.confirm}
          onCancel={removal.dismiss}>
          {t.isolationRemoveBody(
            formatBytes(removal.removing.diskBytes || removal.removing.installBytes, 1),
          )}
        </ConfirmModal>
      )}
    </>
  );
}
