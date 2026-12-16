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

import type {ReactNode} from 'react';

/**
 * Common page frame: heading, lead paragraph, content, and an action bar that
 * stays at the bottom of the window. Secondary actions go first, the primary
 * action last (right-aligned).
 */
export function Screen({
  kicker,
  title,
  beside,
  lead,
  children,
  actions,
}: {
  /** Short line above the title, such as the step of a flow. */
  kicker?: string;
  title: string;
  /** Shown on the title's line, after it (the title then has no margin of its own). */
  beside?: ReactNode;
  lead?: ReactNode;
  children?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div className="screen">
      <div className="screen-body">
        {kicker && <p className="kicker">{kicker}</p>}
        {beside ? (
          <div className="screen-title-row">
            <h1>{title}</h1>
            {beside}
          </div>
        ) : (
          <h1>{title}</h1>
        )}
        {lead && <p className="lead">{lead}</p>}
        {children}
      </div>
      {actions && (
        <div className="actions">
          <div className="actions-inner">{actions}</div>
        </div>
      )}
    </div>
  );
}
