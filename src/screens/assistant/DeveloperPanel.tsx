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
import {strings} from '../../i18n';
import {chooseDeveloperRepository, closeDeveloperWorkspace, launchDeveloperPreview} from '../../lib/api';
import {errorMessage} from '../../lib/format';

export function DeveloperPanel({workspace, onChange}: {workspace: string | null; onChange: (path: string | null) => void}) {
  const t = strings.developer;
  const [busy, setBusy] = useState<'choose' | 'close' | 'launch' | null>(null);
  const [error, setError] = useState('');
  const [launched, setLaunched] = useState(false);
  async function act(action: 'choose' | 'close' | 'launch') {
    setBusy(action);
    setError('');
    setLaunched(false);
    try {
      if (action === 'choose') onChange(await chooseDeveloperRepository());
      if (action === 'close') { await closeDeveloperWorkspace(); onChange(null); }
      if (action === 'launch') { await launchDeveloperPreview(); setLaunched(true); }
    } catch (e) { setError(errorMessage(e)); }
    finally { setBusy(null); }
  }
  return (
    <section className="models-section settings-section">
      <h2 className="section-title">{t.title}</h2>
      <p>{t.help}</p>
      {workspace && <><code>{workspace}</code><p className="muted small">{t.runHelp}</p></>}
      <div className="actions">
        <button className="button" disabled={!!busy} onClick={() => void act(workspace ? 'close' : 'choose')}>
          {workspace ? t.close : t.choose}
        </button>
        {workspace && <button className="button button-primary" disabled={!!busy} onClick={() => void act('launch')}>
          {busy === 'launch' ? t.building : t.launch}
        </button>}
      </div>
      {error && <p role="alert">{error}</p>}
      {launched && <p role="status">{t.launched}</p>}
    </section>
  );
}
