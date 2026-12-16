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
import {onIgnored, turnOffVoiceFilter, type Ignored} from '../lib/api';
import {useBackendEvent} from '../lib/hooks';
import {strings} from '../i18n';

/** How long the line stays. */
const SHOW_MS = 3500;
/** How long a line offering an action stays (time to read and click). */
const OFFER_MS = 10000;

/** The words for one "ignored" event (never what was heard). */
export function ignoredText(i: Ignored): string {
  const w = strings.stagePanel.ignoredReasons;
  // No name while the user has not given one: lines that work without it.
  const name = i.name || null;
  let text: string;
  switch (i.reason) {
    case 'not-recognised':
      text = `${w['not-recognised']} · ${w.hintUnnamed}`;
      break;
    case 'asleep':
      text = name ? w.asleep(name) : w.asleepUnnamed;
      break;
    default:
      text = w[i.reason];
  }
  if (i.count > 1) text += ` (×${i.count})`;
  if (i.detail) text += ` · ${i.detail}`;
  return text;
}

/**
 * Why the assistant did not act on what it heard, for a few seconds, when
 * the stage is not on screen (the stage shows its own line). Off with the
 * setting `stage.showIgnored` (the backend then sends nothing).
 */
export function IgnoredLine({hidden}: {hidden: boolean}) {
  const [shown, setShown] = useState<{text: string; offer: boolean; at: number} | null>(null);
  useBackendEvent(onIgnored, (i) =>
    setShown({text: ignoredText(i), offer: i.offer === 'voice-filter-off', at: Date.now()}),
  );
  useEffect(() => {
    if (!shown) return;
    const t = setTimeout(() => setShown(null), shown.offer ? OFFER_MS : SHOW_MS);
    return () => clearTimeout(t);
  }, [shown]);
  if (hidden || !shown) return null;
  return (
    <div className="ignored-line muted small" role="status" aria-live="polite">
      {shown.text}
      {shown.offer && (
        <button
          type="button"
          className="button button-ghost button-small ignored-action"
          onClick={() => {
            setShown(null);
            turnOffVoiceFilter().catch(console.error);
          }}>
          {strings.owner.filterOff}
        </button>
      )}
    </div>
  );
}
