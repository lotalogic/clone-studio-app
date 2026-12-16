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

import {useCallback, useEffect, useState} from 'react';
import {
  getAssistantProviders,
  getAssistantSettings,
  getLlmRuntime,
  listAssistantVoices,
  listLlmModels,
  onAssistantMemory,
  onVoiceModelsChanged,
  onSettingsChanged,
  setAssistantSettings,
  type AssistantProviders,
  type AssistantSettings,
  type AssistantVoice,
  type LlmModelInfo,
  type LlmRuntimeInfo,
  type Voice,
} from '../../lib/api';
import {errorMessage} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';
import {locale} from '../../i18n';
import {activeProvider, missingFor} from './brain';

/**
 * Everything about the assistant's "brain" and voice the screen shows: the
 * providers, the local models and their runtime, the assistant settings and
 * the voices it can speak with. Lists come back from every command that
 * changes them, so the setters take what the backend returned.
 */
export function useBrain(voices: Voice[], includeInactive = true) {
  const [providers, setProviders] = useState<AssistantProviders | null>(null);
  const [llmModels, setLlmModels] = useState<LlmModelInfo[]>([]);
  const [runtime, setRuntime] = useState<LlmRuntimeInfo | null>(null);
  const [settings, setSettingsState] = useState<AssistantSettings | null>(null);
  const [assistantVoices, setAssistantVoices] = useState<AssistantVoice[]>([]);
  const [loadError, setLoadError] = useState<string | null>(null);

  const reloadLocal = useCallback(
    () =>
      Promise.all([listLlmModels(), getLlmRuntime()]).then(([list, rt]) => {
        setLlmModels(list);
        setRuntime(rt);
      }),
    [],
  );

  const reloadVoices = useCallback(
    () =>
      listAssistantVoices()
        .then(setAssistantVoices)
        .catch((e) => console.error('listAssistantVoices failed', e)),
    [],
  );

  const load = useCallback(() => {
    setLoadError(null);
    Promise.all([getAssistantProviders(includeInactive), getAssistantSettings(), reloadLocal()])
      .then(async ([p, s]) => {
        setProviders(p);
        // Unset until the first use: the assistant speaks the UI's language
        // when it is one of the assistant's (the backend refuses any other
        // with `InvalidLanguage`), else English.
        if (s.language === null) {
          s = await setAssistantSettings({language: locale}).catch(() =>
            setAssistantSettings({language: 'en'}),
          );
        }
        setSettingsState(s);
      })
      .catch((e) => setLoadError(errorMessage(e)));
  }, [includeInactive, reloadLocal]);

  useEffect(load, [load]);

  // Which voice is "fast" depends on the provider; the list on the voices.
  useBackendEvent(onVoiceModelsChanged, () => void reloadVoices());
  useEffect(() => {
    void reloadVoices();
  }, [reloadVoices, voices, providers?.active]);

  // "Loaded" and the runtime's state follow the models in memory.
  useBackendEvent(onAssistantMemory, () => {
    reloadLocal().catch((e) => console.error('Reloading the local models failed', e));
  });

  // A setting changed (here, or by the assistant): the views derived from
  // the settings follow.
  useBackendEvent(onSettingsChanged, () => {
    Promise.all([getAssistantProviders(includeInactive), getAssistantSettings(), reloadLocal()])
      .then(([p, s]) => {
        setProviders(p);
        setSettingsState(s);
      })
      .catch((e) => console.error('Reloading the assistant settings failed', e));
    void reloadVoices();
  });

  const changeSettings = useCallback(
    (patch: Partial<AssistantSettings>) =>
      setAssistantSettings(patch).then((s) => {
        setSettingsState(s);
        void reloadVoices();
        return s;
      }),
    [reloadVoices],
  );

  const active = activeProvider(providers);
  const missing = active ? missingFor(active, llmModels, runtime) : null;

  return {
    providers,
    setProviders,
    llmModels,
    setLlmModels: useCallback(
      (list: LlmModelInfo[]) => {
        setLlmModels(list);
        // The first install also installs the runtime.
        getLlmRuntime()
          .then(setRuntime)
          .catch((e) => console.error('getLlmRuntime failed', e));
      },
      [],
    ),
    runtime,
    reloadLocal,
    settings,
    changeSettings,
    assistantVoices,
    loadError,
    reload: load,
    active,
    /** Loaded, and the active provider can answer. */
    ready: providers !== null && settings !== null && active !== null && missing === null,
    missing,
  };
}

export type Brain = ReturnType<typeof useBrain>;
