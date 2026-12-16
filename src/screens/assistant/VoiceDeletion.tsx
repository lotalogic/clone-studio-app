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
  answerVoiceDeletionRequest,
  getVoiceDeletionRequest,
  onVoiceDeletionRequest,
  type VoiceDeletionOutcome,
  type VoiceDeletionRequest,
} from '../../lib/api';
import {errorMessage} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';
import {ConfirmModal} from '../../components/ConfirmModal';
import {Icon} from '../../components/Icon';
import {strings} from '../../i18n';

const t = strings.assistant;

/**
 * The assistant's request to delete voices, answered from any screen. Held
 * by the app: the request can come while hands-free runs elsewhere.
 */
export function useVoiceDeletion(onDeleted: () => void) {
  const [request, setRequest] = useState<VoiceDeletionRequest | null>(null);
  const [open, setOpen] = useState(false);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<VoiceDeletionOutcome | null>(null);

  useEffect(() => {
    let live = true;
    getVoiceDeletionRequest()
      .then((r) => live && setRequest(r))
      .catch((e) => console.error('getVoiceDeletionRequest failed', e));
    return () => {
      live = false;
    };
  }, []);

  useBackendEvent(onVoiceDeletionRequest, (r) => {
    setRequest(r);
    if (r) setOutcome(null);
    else setOpen(false);
  });

  const answer = (confirm: boolean) => {
    if (!request) return;
    setWorking(true);
    setError(null);
    answerVoiceDeletionRequest(request.id, confirm)
      .then((o) => {
        setRequest(null);
        setOpen(false);
        if (confirm) {
          setOutcome(o);
          onDeleted();
        }
      })
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setWorking(false));
  };

  return {
    request,
    open,
    working,
    error,
    outcome,
    review: () => {
      setError(null);
      setOpen(true);
    },
    close: () => setOpen(false),
    answer,
    dismissOutcome: () => setOutcome(null),
  };
}

export type VoiceDeletion = ReturnType<typeof useVoiceDeletion>;

/**
 * A strip above every screen while the request waits, then its result. It
 * never opens the confirmation by itself (it could cover a recording's
 * Stop button), as for clone requests.
 */
export function VoiceDeletionBanner({
  deletion,
  recording,
  stageShowsRequests = false,
}: {
  deletion: VoiceDeletion;
  recording: boolean;
  /**
   * The stage is on screen with its own trusted card for the same request:
   * the pending strip steps aside (one place to answer); progress and
   * outcomes still show here.
   */
  stageShowsRequests?: boolean;
}) {
  const {request, outcome, open} = deletion;
  if (open) return null;
  if (request && stageShowsRequests) return null;
  if (request) {
    return (
      <div className="request-banners">
        <div className="request-banner is-attention" role="status">
          <Icon name="trash" size={18} />
          <span className="request-banner-text">
            <strong className="request-banner-name">
              {t.deletionBanner(request.voices.length)}
            </strong>
            {recording && <span className="muted small"> {t.bannerRecording}</span>}
          </span>
          <button
            type="button"
            className="button button-primary button-small"
            onClick={deletion.review}
            disabled={recording}>
            {t.review}
          </button>
        </div>
      </div>
    );
  }
  if (outcome) {
    const failed = outcome.failed.length > 0;
    return (
      <div className="request-banners">
        <div className={failed ? 'request-banner is-error' : 'request-banner is-quiet'} role="status">
          <Icon name={failed ? 'alert' : 'check'} size={16} />
          <span className="request-banner-text">
            {t.deletionDone(outcome.deleted.length)}
            {outcome.kept.length > 0 && <> {t.deletionKept(outcome.kept[0].name)}</>}
            {failed && (
              <>
                {' '}
                {t.deletionFailed(outcome.failed.map(([v, why]) => `${v.name} (${why})`).join(', '))}
              </>
            )}
          </span>
          <button
            type="button"
            className="button button-ghost button-icon"
            onClick={deletion.dismissOutcome}
            aria-label={t.dismiss}
            title={t.dismiss}>
            <Icon name="close" />
          </button>
        </div>
      </div>
    );
  }
  return null;
}

/** The confirmation, opened from the banner: the voices, by name. */
export function VoiceDeletionDialog({deletion}: {deletion: VoiceDeletion}) {
  const {request, open} = deletion;
  if (!open || !request) return null;
  return (
    <ConfirmModal
      title={t.deletionTitle(request.voices.length)}
      confirmLabel={t.deletionConfirm(request.voices.length)}
      cancelLabel={t.deletionKeep}
      danger
      working={deletion.working}
      error={deletion.error}
      onConfirm={() => deletion.answer(true)}
      onCancel={() => deletion.answer(false)}>
      {/* Inside ConfirmModal's paragraph: phrasing content only. */}
      {t.deletionBody}
      <span className="deletion-list">
        {request.voices.map((v) => (
          <span key={v.id} className="deletion-name">
            {v.name}
          </span>
        ))}
      </span>
    </ConfirmModal>
  );
}
