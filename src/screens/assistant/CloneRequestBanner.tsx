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

import type {ReactNode} from 'react';
import type {Voice} from '../../lib/api';
import {Icon, Spinner} from '../../components/Icon';
import {strings} from '../../i18n';
import type {CloneRequests} from './useCloneRequests';

const t = strings.assistant;

/**
 * A strip above every screen while an agent's clone request needs the user,
 * or while an approval they left runs or has a result to see. It never opens
 * the dialog by itself: a modal over a recording would block its Stop
 * button, and one over a confirmation would hide what is being confirmed.
 */
export function CloneRequestBanner({
  clones,
  voices,
  recording,
  stageShowsRequests = false,
}: {
  clones: CloneRequests;
  voices: Voice[];
  /** A recording runs: reviewing waits, the dialog would block its Stop. */
  recording: boolean;
  /**
   * The stage is on screen with its own trusted card for the same request:
   * the pending strip steps aside (one place to answer); progress and
   * outcomes still show here.
   */
  stageShowsRequests?: boolean;
}) {
  const {approval, pending, requests, expired, open} = clones;
  // The dialog shows all of this itself while open.
  if (open) return null;

  const approved = approval ? requests.find((r) => r.id === approval.id) : undefined;
  const strips: ReactNode[] = [];

  if (expired) {
    strips.push(
      <div key="expired" className="request-banner is-quiet" role="status">
        <Icon name="alert" size={16} />
        <span className="request-banner-text">{t.expiredNotice(expired)}</span>
        <button
          type="button"
          className="button button-ghost button-icon"
          onClick={clones.dismissExpired}
          aria-label={t.dismiss}
          title={t.dismiss}>
          <Icon name="close" />
        </button>
      </div>,
    );
  }

  if (approval && approved) {
    const voiceName =
      approval.phase === 'done'
        ? (voices.find((v) => v.id === approval.voiceId)?.name ?? approved.name)
        : approved.name;
    const text =
      approval.phase === 'cloning'
        ? t.bannerCloning(approved.name)
        : approval.phase === 'done'
          ? t.bannerDone(voiceName)
          : t.bannerFailed(approved.name);
    strips.push(
      <div
        key="approval"
        className={approval.phase === 'failed' ? 'request-banner is-error' : 'request-banner'}
        role="status">
        {approval.phase === 'cloning' ? (
          <Spinner size={16} />
        ) : (
          <Icon name={approval.phase === 'done' ? 'check' : 'alert'} size={16} />
        )}
        <span className="request-banner-text">{text}</span>
        <button
          type="button"
          className="button button-small"
          onClick={() => clones.review(approval.id)}
          disabled={recording}>
          {t.show}
        </button>
      </div>,
    );
  }

  if (pending.length > 0 && !stageShowsRequests) {
    const first = pending[0];
    strips.push(
      // Polite, not an alert: it is announced without cutting the user off.
      <div key="pending" className="request-banner is-attention" role="status">
        <Icon name="assistant" size={18} />
        <span className="request-banner-text">
          <strong className="request-banner-name">{t.bannerPending(first.name)}</strong>
          {pending.length > 1 && <span> {t.bannerMore(pending.length - 1)}</span>}
          {recording && <span className="muted small"> {t.bannerRecording}</span>}
        </span>
        <button
          type="button"
          className="button button-primary button-small"
          onClick={() => clones.review(null)}
          disabled={recording}>
          {t.review}
        </button>
      </div>,
    );
  }

  if (strips.length === 0) return null;
  return <div className="request-banners">{strips}</div>;
}
