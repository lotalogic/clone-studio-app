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

import {useState} from 'react';
import {removeCleaner, type CleanerInfo, type CleaningCapability} from '../../lib/api';
import {errorMessage, formatBytes} from '../../lib/format';
import {ConfirmModal} from '../../components/ConfirmModal';
import {Icon} from '../../components/Icon';
import {strings} from '../../i18n';
import {InstallArea} from '../newVoice/ModelPicker';
import type {CleanerInstall} from '../newVoice/useCleanerInstall';

const t = strings.models;

/** What a cleaner does, in plain words, from what it removes. */
const describe = (c: CleanerInfo) =>
  c.removes.includes('music') ? t.cleanerSeparator : t.cleanerDenoiser;

/**
 * The reference cleaners ("Clean the audio" in New voice): what each
 * removes, its licence and credit, install in place, remove with
 * confirmation.
 */
export function CleanerModels({
  capability,
  install,
  installBusy,
  onInstall,
  onCancelInstall,
  onChanged,
}: {
  capability: CleaningCapability;
  /** This screen's cleaner download, if one runs or failed. */
  install: CleanerInstall | null;
  /** A download of any kind runs: the backend takes one at a time. */
  installBusy: boolean;
  onInstall: (id: string) => void;
  onCancelInstall: () => void;
  onChanged: (capability: CleaningCapability) => void;
}) {
  const [removing, setRemoving] = useState<CleanerInfo | null>(null);
  const [removeBusy, setRemoveBusy] = useState(false);
  const [removeError, setRemoveError] = useState<string | null>(null);

  if (capability.cleaners.length === 0) return <p className="muted">{t.cleanNone}</p>;

  const remove = () => {
    if (!removing) return;
    setRemoveBusy(true);
    setRemoveError(null);
    removeCleaner(removing.id)
      .then((c) => {
        onChanged(c);
        setRemoving(null);
      })
      .catch((e) => setRemoveError(errorMessage(e)))
      .finally(() => setRemoveBusy(false));
  };

  return (
    <>
      <ul className="voice-list model-list">
        {capability.cleaners.map((c) => (
          <li key={c.id} className="model-row">
            <div className="model-row-main">
              <div className="model-row-name">
                <span className="model-row-title">{c.name}</span>
                <span className="tags">
                  <span className="tag">
                    {c.installed ? t.installed : strings.newVoice.modelNotInstalled}
                  </span>
                </span>
              </div>
              <div className="model-row-facts muted small">
                {describe(c)} · {t.license(c.licence)}
                {c.attribution && <> · {c.attribution}</>}
              </div>
            </div>
            {c.installed ? (
              <>
                <div className="model-row-size muted small tabular">
                  {formatBytes(c.downloadBytes, 1)}
                </div>
                <div className="row-actions">
                  <button
                    type="button"
                    className="button button-ghost button-icon button-delete"
                    onClick={() => {
                      if (installBusy) return;
                      setRemoveError(null);
                      setRemoving(c);
                    }}
                    aria-disabled={installBusy}
                    aria-label={`${t.remove}: ${c.name}`}
                    title={t.remove}>
                    <Icon name="trash" />
                  </button>
                </div>
              </>
            ) : (
              <div className="model-row-install">
                <InstallArea
                  name={c.name}
                  bytes={c.downloadBytes}
                  install={install?.cleaner === c.id ? install : null}
                  otherRunning={installBusy && install?.cleaner !== c.id}
                  onInstall={() => onInstall(c.id)}
                  onCancel={onCancelInstall}
                />
              </div>
            )}
          </li>
        ))}
      </ul>
      {removing && (
        <ConfirmModal
          title={t.removeTitle(removing.name)}
          confirmLabel={t.remove}
          danger
          working={removeBusy}
          error={removeError}
          onConfirm={remove}
          onCancel={() => setRemoving(null)}>
          {t.cleanRemoveBody(formatBytes(removing.downloadBytes, 1))}
        </ConfirmModal>
      )}
    </>
  );
}
