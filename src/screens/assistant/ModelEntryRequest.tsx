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
  answerModelEntryRequest,
  getModelEntryRequest,
  onModelEntryRequest,
  type ModelEntryRequest,
} from '../../lib/api';
import {errorMessage, formatBytes} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';
import {openInBrowser} from '../../lib/opener';
import {ConfirmModal} from '../../components/ConfirmModal';
import {Icon} from '../../components/Icon';
import {languageName, strings} from '../../i18n';

const t = strings.models;
const a = strings.assistant;

/**
 * A catalogue entry the assistant proposed for an unknown model, answered
 * from any screen like the other requests: a banner, and the dialog opened
 * only on the user's click. Accepting saves the entry and offers its
 * install (the install request follows); `onAdded` reloads the model list.
 */
export function useModelEntryRequest(onAdded: () => void) {
  const [request, setRequest] = useState<ModelEntryRequest | null>(null);
  const [open, setOpen] = useState(false);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    getModelEntryRequest()
      .then((r) => live && setRequest(r))
      .catch((e) => console.error('getModelEntryRequest failed', e));
    return () => {
      live = false;
    };
  }, []);

  useBackendEvent(onModelEntryRequest, (r) => {
    setRequest(r);
    if (!r) setOpen(false);
  });

  const answer = (accept: boolean) => {
    if (!request) return;
    setWorking(true);
    setError(null);
    answerModelEntryRequest(request.id, accept)
      .then((added) => {
        setRequest(null);
        setOpen(false);
        if (added) onAdded();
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

export type ModelEntryRequests = ReturnType<typeof useModelEntryRequest>;

export function ModelEntryBanner({
  entries,
  recording,
  stageShowsRequests = false,
}: {
  entries: ModelEntryRequests;
  recording: boolean;
  /** The stage shows its own trusted card for the same request. */
  stageShowsRequests?: boolean;
}) {
  const {request, open} = entries;
  if (open || !request || stageShowsRequests) return null;
  return (
    <div className="request-banners">
      <div className="request-banner is-attention" role="status">
        <Icon name="download" size={18} />
        <span className="request-banner-text">
          <strong className="request-banner-name">{t.entryBanner(request.entry.name)}</strong>
          {recording && <span className="muted small"> {a.bannerRecording}</span>}
        </span>
        <button
          type="button"
          className="button button-primary button-small"
          onClick={entries.review}
          disabled={recording}>
          {a.review}
        </button>
      </div>
    </div>
  );
}

export function ModelEntryDialog({entries}: {entries: ModelEntryRequests}) {
  const {request, open} = entries;
  if (!open || !request) return null;
  const e = request.entry;
  const languages = e.languages.map((l) => languageName(l) ?? l).join(', ');
  const page = e.sources[0]?.page;
  return (
    <ConfirmModal
      title={t.entryTitle(e.name)}
      confirmLabel={t.entryAdd}
      cancelLabel={t.entryRefuse}
      working={entries.working}
      error={entries.error}
      onConfirm={() => entries.answer(true)}
      onCancel={() => entries.answer(false)}>
      <strong>{t.entryUnverified}</strong>{' '}
      {t.entryFacts(
        e.adapterName,
        e.sources.map((s) => s.repo).join(', '),
        e.weightsLicence,
        e.codeLicence,
        formatBytes(e.downloadBytes, 1),
        languages,
      )}
      {e.claimedLicence && <> {t.entryClaimed(e.claimedLicence)}</>}
      {!e.commercialUse && <> {t.entryNonCommercial}</>} {t.entryAfter}
      {page && (
        <span className="deletion-list">
          <button
            type="button"
            className="button button-secondary button-small"
            onClick={() => {
              openInBrowser(page).catch((err) => console.error('openInBrowser failed', err));
            }}>
            {t.entryReadCard}
          </button>
        </span>
      )}
    </ConfirmModal>
  );
}
