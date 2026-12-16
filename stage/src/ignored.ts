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

/**
 * The line shown when something heard is not acted on (`ignored` message):
 * the reason in the page's language, a count for repeats, the detail only
 * in the settings' tuning mode. Never the words that were heard.
 */
import {t} from './i18n';
import type {IgnoredMsg} from './protocol';

/** How long an "ignored" line stays. */
export const IGNORED_MS = 3500;
/** How long a line offering an action stays (time to read it and click). */
export const IGNORED_OFFER_MS = 10000;

/** The action a line offers, worded in the page's language, or `null`. */
export function ignoredAction(m: IgnoredMsg): {label: string; nonce: string} | null {
  if (m.offer?.action !== 'voice-filter-off') return null;
  return {label: t().ignored.filterOff, nonce: m.offer.nonce};
}

/** The line for an `ignored` message in the page's language; `null` for an unknown reason. */
export function ignoredText(m: IgnoredMsg): string | null {
  const w = t().ignored;
  // No name while the user has not given one: lines that work without it.
  const name = m.name || null;
  let text: string;
  switch (m.reason) {
    case 'not-recognised':
      text = `${w['not-recognised']} · ${w.hintUnnamed}`;
      break;
    case 'asleep':
      text = name ? w.asleep(name) : w.asleepUnnamed;
      break;
    case 'other-voice':
    case 'own-voice':
    case 'clip-echo':
    case 'no-words':
    case 'blocked':
    case 'busy':
    case 'not-handled':
      text = w[m.reason];
      break;
    default:
      return null;
  }
  if (m.count > 1) text += ` (×${m.count})`;
  if (m.detail) text += ` · ${m.detail}`;
  return text;
}
