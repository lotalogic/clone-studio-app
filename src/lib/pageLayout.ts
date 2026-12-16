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
 * How a web page shown in place of the assistant view shares the window
 * with the assistant: side by side, so a step never hides the page.
 *
 * - `side`: the page on the left, the assistant's panel (the same stage
 *   frame) on the right, always visible.
 * - `stacked`: a window too narrow for both: the former behaviour (the step
 *   comes in front of the page while it waits, with the buttons back).
 */
export type PageLayout = 'side' | 'stacked';

/** Narrower than this, the window shows one at a time. */
export const SIDE_MIN_WINDOW = 900;
/** The panel's width: default, bounds, and the collapsed strip. */
export const PANEL_DEFAULT = 380;
export const PANEL_MIN = 320;
export const PANEL_MAX = 480;
export const PANEL_COLLAPSED = 76;
/** The page keeps at least this much. */
export const PAGE_MIN = 480;

export function pageLayout(windowWidth: number): PageLayout {
  return windowWidth >= SIDE_MIN_WINDOW ? 'side' : 'stacked';
}

/**
 * The panel's width for a wanted one (a drag, the remembered width) in an
 * area `area` px wide: within its bounds, and never leaving the page less
 * than `PAGE_MIN`.
 */
export function panelWidth(wanted: number, area: number): number {
  const w = Number.isFinite(wanted) ? wanted : PANEL_DEFAULT;
  const roomy = Math.max(PANEL_MIN, area - PAGE_MIN);
  return Math.round(Math.min(Math.max(w, PANEL_MIN), PANEL_MAX, roomy));
}

/** The width the layout gives the panel: the collapsed strip, or `panelWidth`. */
export function shownPanelWidth(wanted: number, area: number, collapsed: boolean): number {
  return collapsed ? PANEL_COLLAPSED : panelWidth(wanted, area);
}

/**
 * The native page's frame from the page area's box (CSS pixels, rounded),
 * or `null` when it cannot show: the tab hidden, a dialog of the window
 * open (the native view would cover it), or an empty box.
 */
export function pageFrame(
  box: {left: number; top: number; width: number; height: number} | null,
  shown: boolean,
): {x: number; y: number; width: number; height: number} | null {
  if (!box || !shown) return null;
  if (box.width < 1 || box.height < 1) return null;
  return {
    x: Math.round(box.left),
    y: Math.round(box.top),
    width: Math.round(box.width),
    height: Math.round(box.height),
  };
}
