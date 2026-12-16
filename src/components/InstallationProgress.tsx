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
import {getInstallationStatus, onInstallationStatus, type InstallationStatus} from '../lib/api';
import {downloadPercent} from '../lib/installation';
import {formatBytes} from '../lib/format';
import {useBackendEvent} from '../lib/hooks';
import {strings} from '../i18n';
import {Icon} from './Icon';

const t = strings.assistant;

export function useInstallationStatus() {
  const [status, setStatus] = useState<InstallationStatus | null>(null);
  const [dismissed, setDismissed] = useState(0);
  const accept = (next: InstallationStatus | null) => {
    if (next) setStatus((prev) => !prev || next.revision > prev.revision ? next : prev);
  };
  useBackendEvent(onInstallationStatus, accept);
  useEffect(() => {
    getInstallationStatus().then(accept).catch((e) => console.error('getInstallationStatus failed', e));
  }, []);
  return {status: status && status.revision > dismissed ? status : null, dismiss: () => setDismissed(status?.revision ?? 0)};
}

export function isInstalling(s: InstallationStatus) {
  return s.phase !== 'installed' && s.phase !== 'failed' && s.phase !== 'cancelled';
}

export function InstallationProgress({status: s}: {status: InstallationStatus}) {
  if (s.phase === 'installed' || s.phase === 'cancelled' || s.phase === 'failed') return null;
  const percent = downloadPercent(s);
  const label = t.installPhases[s.phase];
  return (
    <div className="installation-progress">
      <span role="status">{label}</span>
      {percent !== null && (
        <span className="tabular small">{percent} % · {strings.setup.bytes(formatBytes(s.downloadedBytes!), formatBytes(s.totalBytes!))}</span>
      )}
      <progress className="bar" max={100} value={percent ?? undefined} aria-label={label} />
      {s.detail && <span className="muted small installation-detail" title={s.detail}>{s.detail}</span>}
    </div>
  );
}

export function InstallationBanner({status: s, dismiss, review}: {
  status: InstallationStatus; dismiss: () => void; review?: () => void;
}) {
  const busy = isInstalling(s);
  const label = s.phase === 'failed' ? t.installFailed(s.name, s.detail ?? '') :
    s.phase === 'installed' ? t.installDone(s.name) :
    s.phase === 'cancelled' ? `${s.name} · ${t.installPhases.cancelled}` : t.installRunning(s.name);
  return (
    <div className="request-banners">
      <div className={`request-banner ${s.phase === 'failed' ? 'is-error' : 'is-quiet'}`}>
        <Icon name={s.phase === 'installed' ? 'check' : s.phase === 'failed' ? 'alert' : 'download'} size={16} />
        <div className="request-banner-text">
          {busy ? <details open className="install-disclosure">
            <summary>{label}</summary>
            <InstallationProgress status={s} />
          </details> : <strong role={s.phase === 'failed' ? 'alert' : 'status'}>{label}</strong>}
        </div>
        {busy && review && <button type="button" className="button button-small" onClick={review}>{t.show}</button>}
        {!busy && <button type="button" className="button button-ghost button-icon" aria-label={t.dismiss} onClick={dismiss}><Icon name="close" /></button>}
      </div>
    </div>
  );
}
