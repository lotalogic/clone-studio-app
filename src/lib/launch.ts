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

import type {Destination} from '../components/Rail';

/**
 * Where the window opens once the wizard is done: the Assistant when it is
 * in use with a brain ready (the backend's `get_assistant_ready`, which
 * already says no when the user declined it), else Generate if a voice
 * exists, otherwise Voices. `null` when something already chose a
 * destination while the app was loading (the assistant's `show_view`, the
 * user): that choice is never overridden.
 */
export function launchDestination(input: {
  assistantReady: boolean;
  hasVoices: boolean;
  alreadyChosen: boolean;
}): Destination | null {
  if (input.alreadyChosen) return null;
  if (input.assistantReady) return 'assistant';
  return input.hasVoices ? 'generate' : 'voices';
}
