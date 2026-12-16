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

import {createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode} from 'react';
import {
  getSettingsDocument,
  onSettingsChanged,
  runSettingAction,
  updateSettings,
  type ModelInfo,
  type SettingEntry,
  type SettingValue,
  type SettingsDocument,
  type Voice,
} from '../../lib/api';
import {errorMessage} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';

/**
 * The backend's settings document, app-wide: every view reads its settings
 * from here and changes them with patches; `settings://changed` keeps all of
 * them live, whoever made the change (this window, the assistant, an agent).
 */
function useSettingsState(voices: Voice[], models: ModelInfo[]) {
  const [doc, setDoc] = useState<SettingsDocument | null>(null);
  const [error, setError] = useState<string | null>(null);

  const accept = useCallback((next: SettingsDocument) => {
    // An older document (a slow reply overtaken by an event) never wins.
    setDoc((prev) => (prev && prev.revision > next.revision ? prev : next));
  }, []);

  const reload = useCallback(() => {
    getSettingsDocument()
      .then((d) => {
        setError(null);
        accept(d);
      })
      .catch((e) => setError(errorMessage(e)));
  }, [accept]);

  // Voices and installed models are options of some settings.
  useEffect(reload, [reload, voices, models]);

  useBackendEvent(onSettingsChanged, (c) => accept(c.document));

  const patch = useCallback(
    (p: Record<string, SettingValue>) =>
      updateSettings(p).then((r) => {
        accept(r.document);
        return r;
      }),
    [accept],
  );

  const run = useCallback(
    (key: string) =>
      runSettingAction(key).then((r) => {
        accept(r.document);
        return r;
      }),
    [accept],
  );

  const entry = useCallback(
    (key: string): SettingEntry | undefined => {
      if (!doc) return undefined;
      for (const s of doc.sections) {
        const e = s.settings.find((x) => x.key === key);
        if (e) return e;
      }
      return undefined;
    },
    [doc],
  );

  useMigrateLocalPreferences(doc, patch);

  return {doc, error, reload, patch, run, entry};
}

export type SettingsApi = ReturnType<typeof useSettingsState>;

const SettingsContext = createContext<SettingsApi | null>(null);

export function SettingsProvider({
  voices,
  models,
  children,
}: {
  voices: Voice[];
  models: ModelInfo[];
  children: ReactNode;
}) {
  const api = useSettingsState(voices, models);
  return <SettingsContext.Provider value={api}>{children}</SettingsContext.Provider>;
}

export function useSettings(): SettingsApi {
  const api = useContext(SettingsContext);
  if (!api) throw new Error('useSettings outside SettingsProvider');
  return api;
}

/** One setting's value, typed by the caller; `fallback` until loaded. */
export function useSetting<T extends SettingValue>(key: string, fallback: T): [T, (v: T) => void] {
  const {entry, patch} = useSettings();
  const value = (entry(key)?.value as T | undefined) ?? fallback;
  const set = useCallback(
    (v: T) => {
      patch({[key]: v}).catch((e) => console.error(`Changing ${key} failed`, e));
    },
    [key, patch],
  );
  return [value, set];
}

/**
 * The view preferences earlier versions kept in the webview move to the
 * backend once, then leave the webview.
 */
const LEGACY = {
  style: 'clone-studio.assistant.presence-style',
  view: 'clone-studio.assistant.view',
};

function useMigrateLocalPreferences(
  doc: SettingsDocument | null,
  patch: (p: Record<string, SettingValue>) => Promise<unknown>,
) {
  const done = useRef(false);
  useEffect(() => {
    if (!doc || done.current) return;
    done.current = true;
    let style: string | null = null;
    let view: string | null = null;
    try {
      style = window.localStorage.getItem(LEGACY.style);
      view = window.localStorage.getItem(LEGACY.view);
    } catch {
      return;
    }
    const p: Record<string, SettingValue> = {};
    if (style && ['ring', 'bars', 'wave', 'orb', 'prism'].includes(style)) p['presence.style'] = style;
    // The transcript view is gone (the conversation is the stage): only
    // forgotten.
    const forget = () => {
      try {
        window.localStorage.removeItem(LEGACY.style);
        window.localStorage.removeItem(LEGACY.view);
      } catch {
        // Nothing to do: the values are only read once anyway.
      }
    };
    if (Object.keys(p).length === 0) {
      if (style !== null || view !== null) forget();
      return;
    }
    patch(p)
      .then(forget)
      .catch((e) => console.error('Moving the view preferences failed', e));
  }, [doc, patch]);
}
