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
import {getLaunchMode, setWindowTitle, type LaunchMode} from '../lib/api';
import {strings} from '../i18n';
import {Icon} from './Icon';

/**
 * `--first-run`: a permanent line saying the app runs on test data, so the
 * simulated installation is never taken for the real one.
 */
export function FirstRunBanner() {
  const [mode, setMode] = useState<LaunchMode | null>(null);
  useEffect(() => {
    let current = true;
    getLaunchMode()
      .then((m) => {
        if (!current) return;
        setMode(m);
        if (m.firstRun) {
          setWindowTitle(`Clone Studio — ${strings.app.firstRunBanner}`).catch((e) =>
            console.error('setWindowTitle failed', e),
          );
        }
      })
      .catch((e) => console.error('getLaunchMode failed', e));
    return () => {
      current = false;
    };
  }, []);
  if (!mode?.firstRun) return null;
  return (
    <div className="first-run-banner" role="status" title={mode.dataDir ?? undefined}>
      <Icon name="alert" size={14} />
      <strong>{strings.app.firstRunBanner}</strong>
      <span className="muted">{strings.app.firstRunHint}</span>
    </div>
  );
}
