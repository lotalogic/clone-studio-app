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

import type {
  AssistantProviders,
  LlmModelInfo,
  LlmProviderKind,
  LlmRuntimeInfo,
  ProviderSettings,
} from '../../lib/api';
import {strings} from '../../i18n';

const t = strings.brain;

/** What the user needs to do before a provider can answer; null when ready. */
export type Missing =
  | 'runtime-unsupported'
  | 'local-model'
  | 'base-url'
  | 'api-key'
  | 'model'
  | 'cli';

export const missingFor = (
  p: ProviderSettings,
  llmModels: LlmModelInfo[],
  runtime: LlmRuntimeInfo | null,
): Missing | null => {
  if (p.kind === 'local') {
    if (runtime !== null && !runtime.supported) return 'runtime-unsupported';
    // The runtime is installed with the first model.
    const selected = llmModels.find((m) => m.selected);
    if (!selected?.installed || runtime?.installed === false) return 'local-model';
    return null;
  }
  if (p.cli) {
    // No key; Codex may run its first listed model.
    if (!p.cli.usable || p.cli.loggedIn !== true) return 'cli';
    return null;
  }
  if (p.kind === 'custom' && !p.baseUrl) return 'base-url';
  if (p.kind !== 'custom' && !p.apiKeySet) return 'api-key';
  if (!p.model.trim()) return 'model';
  // The privacy notice is information: nothing to accept.
  return null;
};

export const activeProvider = (providers: AssistantProviders | null) =>
  providers?.providers.find((p) => p.kind === providers.active) ?? null;

export const providerName = (kind: LlmProviderKind) => t.providerNames[kind];

/** "medium", "Thinking off": an effort level in words. */
export const effortName = (kind: LlmProviderKind, level: string) => {
  if (kind === 'local') return level === 'on' ? t.thinkingOn : t.thinkingOff;
  return (t.effortLevels as Record<string, string>)[level] ?? level;
};

/**
 * The brain in one short line, for the chat header: provider, model and
 * effort (or thinking for the local model).
 */
export const brainSummary = (p: ProviderSettings, llmModels: LlmModelInfo[]) => {
  const parts: string[] = [];
  if (p.kind === 'local') {
    parts.push(llmModels.find((m) => m.selected)?.name ?? p.model);
    parts.push(t.onThisComputer);
    parts.push(effortName('local', p.effort ?? p.effortOptions.default ?? 'off'));
  } else {
    parts.push(providerName(p.kind));
    if (p.model) parts.push(p.modelName ?? p.model);
    if (p.effortOptions.source !== 'not-applicable') {
      const level = p.effort ?? p.effortOptions.default;
      if (level) parts.push(t.effortShort(effortName(p.kind, level)));
    }
  }
  return parts.join(' · ');
};
