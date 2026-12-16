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

import {createElement, useId, type ReactElement} from 'react';
import {MARKS, resolveMarkValue, type MarkContext, type MarkNode} from '../../stage/src/blocks/marks';

/**
 * A brain's icon in the window, the same as on the stage. The id comes from
 * the backend (`BrainCardProvider.icon`, `cs_server::brains::icon`, the only
 * provider-to-icon mapping); an id not drawn here shows nothing.
 *
 * A provider's own mark, in its colours, is the stage's data
 * (`stage/src/blocks/marks.ts`, its sources in the `ATTRIBUTION.md` beside
 * it): one file for both, compiled in, never built from data. The neutral
 * icons are a copy of the paths of `stage/src/blocks/icons.ts` (a stage
 * check compares the two copies): change both together.
 */
const PATHS: Record<string, string> = {
  chip: 'M6 6h12v12H6zM9 9h6v6H9zM9 3v3M15 3v3M9 18v3M15 18v3M3 9h3M3 15h3M18 9h3M18 15h3',
  endpoint: 'M8 5H4v14h4M16 5h4v14h-4M8 12h8M10 9l-3 3 3 3M14 9l3 3-3 3',
  // The neutral mark of a provider without an icon of its own.
  brain: 'M12 5v14.5M12 5a2.8 2.8 0 0 0-5.2-.8A3 3 0 0 0 4.3 8.3a3 3 0 0 0-.3 4.9 3 3 0 0 0 2.2 4.6A2.9 2.9 0 0 0 12 19.5M12 5a2.8 2.8 0 0 1 5.2-.8 3 3 0 0 1 2.5 4.1 3 3 0 0 1 .3 4.9 3 3 0 0 1-2.2 4.6 2.9 2.9 0 0 1-5.8 1.7M7.5 9.5c1.2 0 2 .7 2 1.8M16.5 9.5c-1.2 0-2 .7-2 1.8M7.8 15c.9-.6 1.9-.6 2.7 0M16.2 15c-.9-.6-1.9-.6-2.7 0',
};

/** `fill-rule` as React names it (`fillRule`). */
const reactName = (attr: string) => attr.replace(/-([a-z])/g, (_, c: string) => c.toUpperCase());

function markElement([tag, attrs, children]: MarkNode, c: MarkContext, key: number): ReactElement {
  const props: Record<string, string | number> = {key};
  for (const [k, v] of Object.entries(attrs)) props[reactName(k)] = resolveMarkValue(k, v, c);
  return createElement(tag, props, ...(children ?? []).map((n, i) => markElement(n, c, i)));
}

export function BrainIcon({name, size = 18}: {name: string; size?: number}) {
  // Unique per drawing: two copies of a mark must not share a gradient id.
  const uid = `mk${useId().replace(/[^a-zA-Z0-9]/g, '')}`;
  const mark = Object.prototype.hasOwnProperty.call(MARKS, name) ? MARKS[name] : null;
  if (mark)
    return (
      <svg className="icon brain-icon brain-mark" width={size} height={size} viewBox={mark.viewBox} aria-hidden="true">
        {mark.nodes.map((n, i) => markElement(n, {ink: 'currentColor', soft: 'var(--mark-soft, 0.1)', uid}, i))}
      </svg>
    );
  const d = PATHS[name];
  if (!d) return null;
  return (
    <svg
      className="icon brain-icon"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      aria-hidden="true"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.8}
      strokeLinecap="round"
      strokeLinejoin="round">
      <path d={d} />
    </svg>
  );
}
