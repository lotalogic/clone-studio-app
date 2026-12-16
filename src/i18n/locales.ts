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
 * The interface languages: their codes, their own names, their direction,
 * and how an OS language tag maps to one. Independent of the strings, so the
 * settings, the first-run chooser and tests can use it without loading them.
 *
 * The interface language is not the assistant's language (what it says, the
 * stage's step texts) nor a voice's language (what it speaks): AGENTS.md.
 */

export const UI_LOCALES = [
  'en',
  'fr',
  'de',
  'es',
  'it',
  'pt',
  'nl',
  'zh',
  'ja',
  'ko',
  'ar',
  'he',
] as const;

export type UiLocale = (typeof UI_LOCALES)[number];

export const isUiLocale = (s: string): s is UiLocale =>
  (UI_LOCALES as readonly string[]).includes(s);

/** Each language in itself, as a language chooser lists them. */
export const LANGUAGE_AUTONYMS: Record<UiLocale, string> = {
  en: 'English',
  fr: 'Français',
  de: 'Deutsch',
  es: 'Español',
  it: 'Italiano',
  pt: 'Português',
  nl: 'Nederlands',
  zh: '中文（简体）',
  ja: '日本語',
  ko: '한국어',
  ar: 'العربية',
  he: 'עברית',
};

export const RTL_LOCALES: ReadonlySet<UiLocale> = new Set(['ar', 'he']);

export const directionOf = (l: UiLocale): 'rtl' | 'ltr' => (RTL_LOCALES.has(l) ? 'rtl' : 'ltr');

/**
 * The locale given to `Intl` formatters. Arabic keeps Western digits
 * (`-u-nu-latn`): a technical app shows sizes, times, ports and model
 * versions that users compare with what other tools print, and the Arabic UIs
 * of macOS and Windows commonly default to Western digits too.
 */
export const intlLocaleOf = (l: UiLocale): string => (l === 'ar' ? 'ar-u-nu-latn' : l);

/**
 * The interface language for one OS language tag, or null. Chinese maps to
 * Simplified whatever the script or region (`zh-Hant`, `zh-TW`, `zh-HK`
 * included): Traditional Chinese is not provided yet, and Simplified reads
 * better to them than English. `iw` is Hebrew's old code; `pt-BR` and
 * `pt-PT` share one Portuguese.
 */
export function localeOfTag(tag: string): UiLocale | null {
  const primary = tag.trim().toLowerCase().split(/[-_;.@]/)[0];
  if (primary === 'iw') return 'he';
  return isUiLocale(primary) ? primary : null;
}

/** First supported language in preference order (`fr-BE` → `fr`), else English. */
export function pickLocale(preferred: readonly string[]): UiLocale {
  for (const tag of preferred) {
    const l = localeOfTag(tag);
    if (l) return l;
  }
  return 'en';
}
