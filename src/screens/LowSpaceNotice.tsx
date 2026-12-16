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
  getSettingsDocument,
  runSettingAction,
  updateSettings,
  type ModelsLocation,
  type SettingsDocument,
} from '../lib/api';
import {approxSize, errorMessage, formatBytes} from '../lib/format';
import {Notice} from '../components/Notice';
import {strings} from '../i18n';

/** Room kept on top of the downloads before the notice shows. */
const MARGIN = 2_000_000_000;

function entry(doc: SettingsDocument, key: string) {
  for (const s of doc.sections) {
    const e = s.settings.find((x) => x.key === key);
    if (e) return e;
  }
  return null;
}

/** Where the downloads go (`storage.modelsLocation`), read once; `null` until known or when unknown. */
export function useModelsLocation(): ModelsLocation | null {
  const [loc, setLoc] = useState<ModelsLocation | null>(null);
  useEffect(() => {
    getSettingsDocument()
      .then((doc) => {
        const l = entry(doc, 'storage.modelsLocation');
        if (l?.value && typeof l.value === 'object') setLoc(l.value as unknown as ModelsLocation);
      })
      .catch(() => setLoc(null));
  }, []);
  return loc;
}

/**
 * Shown before the first install when the drive that will hold the models
 * has less free space than what is left to download: the user may name an
 * empty folder on another drive (`storage.modelsFolder`, theirs only), and
 * the app restarts to use it (`storage.restartNow`) before anything is
 * downloaded. Never in first-run mode (the setting is not applied there).
 */
export function LowSpaceNotice({needed}: {needed: number}) {
  const t = strings.storage;
  const [loc, setLoc] = useState<ModelsLocation | null>(null);
  const [writable, setWritable] = useState(false);
  const [path, setPath] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    getSettingsDocument()
      .then((doc) => {
        const l = entry(doc, 'storage.modelsLocation');
        const f = entry(doc, 'storage.modelsFolder');
        if (l?.value && typeof l.value === 'object') setLoc(l.value as unknown as ModelsLocation);
        setWritable(!!f?.writable);
      })
      .catch(() => setLoc(null));
  }, []);

  if (!loc || loc.firstRun || !writable || loc.freeBytes === null) return null;
  if (needed <= 0 || loc.freeBytes >= needed + MARGIN) return null;

  const use = () => {
    if (!path.trim()) return;
    setBusy(true);
    setError(null);
    updateSettings({'storage.modelsFolder': path.trim()})
      .then((r) => {
        if (!r.applied) {
          const why = Object.values(r.results).find((x) => !x.ok)?.message;
          setError(why ?? strings.common.errorTitle);
          setBusy(false);
          return;
        }
        return runSettingAction('storage.restartNow').then(() => undefined);
      })
      .catch((e) => {
        setError(errorMessage(e));
        setBusy(false);
      });
  };

  return (
    <Notice tone="warning" title={t.section}>
      <p>{t.lowSpace(formatBytes(loc.freeBytes, 1), approxSize(needed))}</p>
      <div className="low-space-row">
        <input
          type="text"
          className="input"
          value={path}
          placeholder={t.placeholder}
          aria-label={t.folder}
          spellCheck={false}
          disabled={busy}
          onChange={(e) => setPath(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') use();
          }}
        />
        <button type="button" className="button" disabled={busy || !path.trim()} onClick={use}>
          {t.use}
        </button>
      </div>
      <p className="muted">{t.willRestart}</p>
      {error && (
        <p className="field-error" role="alert">
          {error}
        </p>
      )}
    </Notice>
  );
}
