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
 * UI locale: the interface language, independent of the assistant's language
 * and of each voice's. Resolved once per page load by `initUiLocale` (before
 * the app's modules load, since they read `strings` at import): the launch
 * override (`--lang`, `CLONE_STUDIO_LANG`), else the `ui.language` setting,
 * else the OS preferred languages (the webview's `navigator.languages`).
 * Changing the setting reloads the window's page (`useUiLanguageReload`): the
 * backend keeps running, and every module reads its words again.
 *
 * `locale`, `strings`, `intlLocale` and `direction` are live bindings: read
 * them where they are used (or after `initUiLocale`), never copy them before.
 */
import {ar} from './ar';
import {de} from './de';
import {en, type Strings} from './en';
import {es} from './es';
import {fr} from './fr';
import {he} from './he';
import {it} from './it';
import {ja} from './ja';
import {ko} from './ko';
import {
  directionOf,
  intlLocaleOf,
  isUiLocale,
  pickLocale,
  type UiLocale,
} from './locales';
import {nl} from './nl';
import {pt} from './pt';
import {zh} from './zh';

/**
 * In a right-to-left language every text a sentence receives (a voice's
 * name, a model id, a path, a size) is set in an isolate (U+2068 … U+2069),
 * so a Latin name or a path inside Arabic or Hebrew keeps its own order and
 * does not drag the punctuation around it. Numbers are formatted by the
 * strings themselves and need none.
 */
function isolateArgs<T>(value: T): T {
  if (typeof value === 'function') {
    const f = value as unknown as (...a: unknown[]) => unknown;
    return ((...args: unknown[]) =>
      f(...args.map((a) => (typeof a === 'string' && a !== '' ? `\u2068${a}\u2069` : a)))) as T;
  }
  if (value && typeof value === 'object' && !Array.isArray(value)) {
    return Object.fromEntries(
      Object.entries(value as Record<string, unknown>).map(([k, v]) => [k, isolateArgs(v)]),
    ) as T;
  }
  return value;
}

const LOCALES: Record<UiLocale, Strings> = {
  en,
  fr,
  de,
  es,
  it,
  pt,
  nl,
  zh,
  ja,
  ko,
  ar: isolateArgs(ar),
  he: isolateArgs(he),
};
export type Locale = UiLocale;
export type {Strings};
export {LANGUAGE_AUTONYMS, UI_LOCALES, isUiLocale, pickLocale} from './locales';

/** `?lang=xx` forces a locale, for checking translations in a browser. */
const urlOverride = (): string | null =>
  typeof window === 'undefined' ? null : new URLSearchParams(window.location?.search).get('lang');

/** The OS preferred languages, as the webview reports them. */
export const osLanguages = (): string[] => {
  if (typeof navigator === 'undefined') return [];
  return navigator.languages?.length ? [...navigator.languages] : [navigator.language];
};

/** The language the OS alone would give. */
export const osLocale = (): Locale => pickLocale(osLanguages());

export let locale: Locale = pickLocale([urlOverride() ?? '', ...osLanguages()]);
export let strings: Strings = LOCALES[locale];
/** For `Intl` formatters: Arabic keeps Western digits (`locales.ts`). */
export let intlLocale: string = intlLocaleOf(locale);
export let direction: 'ltr' | 'rtl' = directionOf(locale);

function apply(l: Locale) {
  locale = l;
  strings = LOCALES[l];
  intlLocale = intlLocaleOf(l);
  direction = directionOf(l);
  if (typeof document !== 'undefined') {
    document.documentElement.lang = l;
    document.documentElement.dir = direction;
  }
}
apply(locale);

/**
 * How this page load chose its language, for the language chooser: the
 * saved setting (`null`: follow the OS) and this run's launch override.
 */
export interface UiLanguageChoice {
  setting: Locale | null;
  override: Locale | null;
}

export let uiChoice: UiLanguageChoice = {setting: null, override: null};

/**
 * The language from what the backend says: the URL's `?lang=` (checks), the
 * launch override, the setting, else the OS.
 */
export function resolveLocale(choice: UiLanguageChoice, preferred = osLanguages()): Locale {
  const forced = urlOverride();
  if (forced) return pickLocale([forced, ...preferred]);
  return choice.override ?? choice.setting ?? pickLocale(preferred);
}

/** Once, before the app's modules load. Never fails: the OS language stays. */
export async function initUiLocale(
  read: () => Promise<{setting: string | null; override: string | null}>,
) {
  try {
    const r = await read();
    uiChoice = {
      setting: r.setting && isUiLocale(r.setting) ? r.setting : null,
      override: r.override && isUiLocale(r.override) ? r.override : null,
    };
  } catch (e) {
    console.error('interface language: the setting could not be read', e);
  }
  apply(resolveLocale(uiChoice));
}

/** Name of a voice language in the UI language, or null if unknown. */
export const languageName = (id: string): string | null =>
  (strings.languageNames as Record<string, string>)[id] ?? null;

/** Shared translated settings labels for the stage. */
export const stringsFor = (tag: string): Strings => LOCALES[pickLocale([tag])];
