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

import {intlLocale, locale} from '../i18n';

const unit = (value: number, u: string, digits: number) =>
  new Intl.NumberFormat(intlLocale, {
    style: 'unit',
    unit: u,
    unitDisplay: 'short',
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
  }).format(value);

/** Decimal units, as download sizes are usually shown ("3.3 GB", "3,3 Go"). */
export const formatBytes = (bytes: number, gbDigits = 2) => {
  if (bytes >= 1e9) return unit(bytes / 1e9, 'gigabyte', gbDigits);
  if (bytes >= 1e6) return unit(bytes / 1e6, 'megabyte', 0);
  if (bytes >= 1e3) return unit(bytes / 1e3, 'kilobyte', 0);
  return unit(bytes, 'byte', 0);
};

/**
 * An approximate size, written the same way everywhere: a tilde attached to
 * the number ("~1,6 Go", "~1.6 GB"), a non-breaking space before the unit.
 * In right-to-left languages the whole "~size" is isolated (U+2068…U+2069)
 * so the tilde stays on the number's side.
 */
export const approxSize = (bytes: number, gbDigits = 1) => {
  const text = `~${formatBytes(bytes, gbDigits).replace(/ /g, '\u00a0')}`;
  return locale === 'ar' || locale === 'he' ? `\u2068${text}\u2069` : text;
};

export const formatRate = (bytesPerSec: number) =>
  bytesPerSec >= 1e6
    ? unit(bytesPerSec / 1e6, 'megabyte-per-second', bytesPerSec >= 1e7 ? 0 : 1)
    : unit(bytesPerSec / 1e3, 'kilobyte-per-second', 0);

export const formatPercent = (fraction: number) =>
  new Intl.NumberFormat(intlLocale, {style: 'percent', maximumFractionDigits: 0}).format(
    fraction,
  );

/** "4 seconds", "1 seconde": spelled out, with the right plural. */
export const formatSeconds = (secs: number) =>
  new Intl.NumberFormat(intlLocale, {
    style: 'unit',
    unit: 'second',
    unitDisplay: 'long',
    maximumFractionDigits: 0,
  }).format(secs);

/** m:ss, which reads the same in every supported locale. */
export const formatDuration = (secs: number) => {
  const s = Math.max(0, Math.floor(secs));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
};

/** "5 minutes ago", "il y a 2 heures", "gestern". */
export const formatRelativeTime = (unixMs: number, now = Date.now()) => {
  const rtf = new Intl.RelativeTimeFormat(intlLocale, {numeric: 'auto'});
  const secs = (unixMs - now) / 1000;
  const steps: [Intl.RelativeTimeFormatUnit, number][] = [
    ['second', 60],
    ['minute', 60],
    ['hour', 24],
    ['day', 7],
    ['week', 4.35],
    ['month', 12],
  ];
  let value = secs;
  for (const [u, size] of steps) {
    if (Math.abs(value) < size) {
      // Under a minute reads better as "now" than "12 seconds ago".
      return u === 'second' ? rtf.format(0, 'second') : rtf.format(Math.round(value), u);
    }
    value /= size;
  }
  return rtf.format(Math.round(value), 'year');
};

/** Full date and time, for tooltips. */
export const formatDateTime = (unixMs: number) =>
  new Intl.DateTimeFormat(intlLocale, {dateStyle: 'medium', timeStyle: 'short'}).format(unixMs);

/** Tauri commands reject with a string; anything else is unexpected. */
export const errorMessage = (e: unknown) =>
  typeof e === 'string' ? e : e instanceof Error ? e.message : String(e);

/** Date only, for lists: "19 Nov 2026", "19 nov. 2026". */
export const formatDate = (unixMs: number) =>
  new Intl.DateTimeFormat(intlLocale, {dateStyle: 'medium'}).format(unixMs);

/** "15.0 s", "15,0 s": a length to the tenth, for the video selection. */
export const formatTenths = (secs: number) => unit(secs, 'second', 1);

/**
 * A measured time: "0.42 s", "3.1 s". Two decimals under a second, where
 * the models of a comparison differ.
 */
export const formatSecs = (secs: number) => unit(secs, 'second', secs < 1 ? 2 : 1);

/** A speed relative to real time: "14×", "2.5×", "0.8×". */
export const formatRatio = (ratio: number) =>
  `${new Intl.NumberFormat(intlLocale, {maximumFractionDigits: ratio < 10 ? 1 : 0}).format(ratio)}×`;

/** The locale's decimal separator: "." or ",". */
export const decimalSeparator =
  new Intl.NumberFormat(intlLocale).formatToParts(1.5).find((p) => p.type === 'decimal')?.value ??
  '.';
