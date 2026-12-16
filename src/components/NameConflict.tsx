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
import type {ModelInfo, Voice} from '../lib/api';
import {languageName, strings} from '../i18n';
import {Modal} from './Modal';
import {Notice} from './Notice';

const t = strings.voices;

const modelLabel = (models: readonly ModelInfo[], id: string) =>
  models.find((m) => m.id === id)?.name ?? id;

/**
 * What a new voice of a name already there would replace (one line per
 * voice: its model and language), whether one of them is the assistant's
 * voice, and the models that only join the name.
 */
export function ConflictLines({
  conflicts,
  models,
  assistantVoiceId,
  joining = [],
  name,
}: {
  conflicts: readonly Voice[];
  models: readonly ModelInfo[];
  assistantVoiceId: string | null;
  /** Models ticked that do not exist under the name yet. */
  joining?: readonly string[];
  name: string;
}) {
  return (
    <>
      <ul className="conflict-list">
        {conflicts.map((v) => (
          <li key={v.id}>{t.conflictLine(modelLabel(models, v.model), languageName(v.language) ?? v.language)}</li>
        ))}
      </ul>
      {conflicts.some((v) => v.id === assistantVoiceId) && <Notice tone="warning">{t.conflictAssistant}</Notice>}
      {joining.length > 0 && (
        <p className="muted small">{t.conflictJoins(joining.map((m) => modelLabel(models, m)).join(', '), name)}</p>
      )}
    </>
  );
}

/**
 * A new voice's name already exists with some of its models: Overwrite (its
 * box ticked first: a deliberate click, never a default), Keep both under
 * another name, or Cancel. Escape cancels.
 */
export function NameConflictDialog({
  name,
  conflicts,
  models,
  assistantVoiceId,
  joining = [],
  onOverwrite,
  onKeepBoth,
  onCancel,
}: {
  name: string;
  conflicts: readonly Voice[];
  models: readonly ModelInfo[];
  assistantVoiceId: string | null;
  joining?: readonly string[];
  /** The voices replaced, by model id. */
  onOverwrite: (replace: Record<string, string>) => void;
  onKeepBoth: () => void;
  onCancel: () => void;
}) {
  const [sure, setSure] = useState(false);
  return (
    <Modal
      title={t.conflictTitle(name)}
      onClose={onCancel}
      actions={
        <>
          <button type="button" className="button" onClick={onCancel}>
            {strings.common.cancel}
          </button>
          <button type="button" className="button" onClick={onKeepBoth} autoFocus>
            {t.conflictKeepBoth}
          </button>
          <button
            type="button"
            className="button button-danger"
            disabled={!sure}
            onClick={() => onOverwrite(Object.fromEntries(conflicts.map((v) => [v.model, v.id])))}>
            {t.conflictOverwrite}
          </button>
        </>
      }>
      <p>{t.conflictLead(name)}</p>
      <ConflictLines
        conflicts={conflicts}
        models={models}
        assistantVoiceId={assistantVoiceId}
        joining={joining}
        name={name}
      />
      <label className="checkbox">
        <input type="checkbox" checked={sure} onChange={(e) => setSure(e.target.checked)} />
        <span>{t.conflictCheck}</span>
      </label>
    </Modal>
  );
}
