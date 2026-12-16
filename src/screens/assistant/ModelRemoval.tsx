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

import {useEffect, useState} from 'react';
import {
  answerModelRemovalRequest,
  getModelRemovalRequest,
  onModelRemovalRequest,
  type ModelRemovalRequest,
} from '../../lib/api';
import {errorMessage, formatBytes} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';
import {ConfirmModal} from '../../components/ConfirmModal';
import {Icon} from '../../components/Icon';
import {strings} from '../../i18n';

const t = strings.models;
const a = strings.assistant;

/**
 * The assistant's request to remove a voice model, answered from any
 * screen, like voice deletion: a banner, and a confirmation opened only on
 * the user's click.
 */
export function useModelRemoval(onRemoved: () => void) {
  const [request, setRequest] = useState<ModelRemovalRequest | null>(null);
  const [open, setOpen] = useState(false);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    getModelRemovalRequest()
      .then((r) => live && setRequest(r))
      .catch((e) => console.error('getModelRemovalRequest failed', e));
    return () => {
      live = false;
    };
  }, []);

  useBackendEvent(onModelRemovalRequest, (r) => {
    setRequest(r);
    if (!r) setOpen(false);
  });

  const answer = (confirm: boolean) => {
    if (!request) return;
    setWorking(true);
    setError(null);
    answerModelRemovalRequest(request.id, confirm)
      .then((removed) => {
        setRequest(null);
        setOpen(false);
        if (removed) onRemoved();
      })
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setWorking(false));
  };

  return {
    request,
    open,
    working,
    error,
    review: () => {
      setError(null);
      setOpen(true);
    },
    answer,
  };
}

export type ModelRemoval = ReturnType<typeof useModelRemoval>;

export function ModelRemovalBanner({
  removal,
  recording,
  stageShowsRequests = false,
}: {
  removal: ModelRemoval;
  recording: boolean;
  /** The stage shows its own trusted card for the same request. */
  stageShowsRequests?: boolean;
}) {
  const {request, open} = removal;
  if (open || !request || stageShowsRequests) return null;
  return (
    <div className="request-banners">
      <div className="request-banner is-attention" role="status">
        <Icon name="trash" size={18} />
        <span className="request-banner-text">
          <strong className="request-banner-name">{t.removalBanner(request.name)}</strong>
          {recording && <span className="muted small"> {a.bannerRecording}</span>}
        </span>
        <button
          type="button"
          className="button button-primary button-small"
          onClick={removal.review}
          disabled={recording}>
          {a.review}
        </button>
      </div>
    </div>
  );
}

export function ModelRemovalDialog({removal}: {removal: ModelRemoval}) {
  const {request, open} = removal;
  if (!open || !request) return null;
  return (
    <ConfirmModal
      title={t.removeModelTitle(request.name)}
      confirmLabel={t.remove}
      cancelLabel={t.keepIt}
      danger
      working={removal.working}
      error={removal.error}
      onConfirm={() => removal.answer(true)}
      onCancel={() => removal.answer(false)}>
      {t.removeModelBody(formatBytes(request.bytes, 1), request.voices.length)}
      {request.voices.length > 0 && (
        <span className="deletion-list">
          {request.voices.map((v) => (
            <span key={v} className="deletion-name">
              {v}
            </span>
          ))}
        </span>
      )}
    </ConfirmModal>
  );
}
