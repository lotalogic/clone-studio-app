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
 * The app's message asking for the compact look (`StagePanel.tsx`): the
 * page is a small tile in the web page bar. Accepted only inside a frame
 * and only from the window framing it (the app: `frame-ancestors` names no
 * one else); it changes the layout and nothing more. `null`: not this
 * message.
 */
export function sizeMessage(data: unknown, fromParent: boolean, embedded: boolean): boolean | null {
  if (!embedded || !fromParent || typeof data !== 'object' || data === null) return null;
  const m = data as {type?: unknown; mini?: unknown};
  return m.type === 'clone-studio:stage-size' && typeof m.mini === 'boolean' ? m.mini : null;
}
