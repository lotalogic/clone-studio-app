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

import {ordered} from './current.ts';
import type {ModelId, Voice} from './api.ts';

/** The voices and models as the model lists need them (types in api.ts). */
interface VoiceLike {
  id: string;
  model: string;
}
interface ModelLike {
  id: string;
  clones: boolean;
  cloning?: {state: string};
}

/**
 * The current voice model: the model of the voice the assistant speaks
 * with, else the default model for new voices (`lastModelId`). The same
 * rule as the stage's model step (`WorkflowHost::current_voice_model`).
 */
export function currentModelId(voices: VoiceLike[], assistantVoiceId: string | null | undefined, lastModelId: string | null): string | null {
  return voices.find((v) => v.id === assistantVoiceId)?.model ?? lastModelId;
}

/**
 * The models a clone may use, in the order shown: the current one first
 * (even when it does not clone: shown, not selectable, with why), then the
 * others that clone or will once completed, in their order.
 */
export function modelsForCloning<M extends ModelLike>(models: M[], current: string | null): M[] {
  return ordered(
    // A model whose entry declares cloning is listed even while it needs
    // its cloning parts, a token or the terms: shown, with the way forward.
    models.filter(
      (m) => m.clones || (m.cloning !== undefined && m.cloning.state !== 'not-supported') || m.id === current,
    ),
    [['in-use', (m) => m.id === current]],
  );
}

/**
 * The ready-made voice the assistant speaks with, when its voice was added
 * from a model's presets: listed first among that model's presets.
 */
export function assistantPreset(
  voices: Voice[],
  assistantVoiceId: string | null | undefined,
): {model: ModelId; preset: string} | null {
  const s = voices.find((v) => v.id === assistantVoiceId)?.source;
  return s?.kind === 'preset' ? {model: s.model, preset: s.preset} : null;
}
