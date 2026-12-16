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

import {MARKS, resolveMarkValue, type Mark, type MarkContext, type MarkNode} from './marks';

/**
 * Line icons a node may name (`choice` options' `icon`), drawn as inline
 * SVG in the style of the app's `src/components/Icon.tsx`: 24×24, stroke
 * 1.8, round caps and joins. An unknown name draws nothing; no emoji, so
 * every system shows the same thing.
 *
 * A provider's icon is chosen by the server alone (`cs_server::brains::icon`).
 * The providers' own marks are not line icons: they are the coloured
 * fragments of `./marks.ts`, drawn here under the same names. The desktop
 * window draws them from that same file, and the neutral provider icons
 * from its own copy of these paths (`src/components/BrainIcon.tsx`): change
 * both together.
 */
const PATHS: Record<string, string> = {
  // The project's own drawings: the local model and a custom endpoint.
  chip: 'M6 6h12v12H6zM9 9h6v6H9zM9 3v3M15 3v3M9 18v3M15 18v3M3 9h3M3 15h3M18 9h3M18 15h3',
  endpoint: 'M8 5H4v14h4M16 5h4v14h-4M8 12h8M10 9l-3 3 3 3M14 9l3 3-3 3',
  dialogue: 'M4 5h16v11H10l-5 4v-4H4zM8 9h8M8 12h5',
  book: 'M4 5.5A1.5 1.5 0 0 1 5.5 4H11v15.5H5.5A1.5 1.5 0 0 0 4 21zM20 5.5A1.5 1.5 0 0 0 18.5 4H13v15.5h5.5A1.5 1.5 0 0 1 20 21z',
  mic: 'M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM5 11a7 7 0 0 0 14 0M12 18v3',
  video: 'M3.5 6.5h17v11h-17zM10.5 9.5v5l4-2.5z',
  file: 'M6 3.5h8l4 4v13H6zM14 3.5v4h4',
  voice:
    'M9.5 4a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM3 20a6.5 6.5 0 0 1 13 0M17.5 7.5a3.5 3.5 0 0 1 0 5M20 5a7 7 0 0 1 0 10',
  wave: 'M4 10v4M8 7v10M12 4v16M16 8v8M20 10.5v3',
  model: 'M12 3.5 3.5 8l8.5 4.5L20.5 8zM3.5 12l8.5 4.5 8.5-4.5M3.5 16l8.5 4.5 8.5-4.5',
  settings: 'M4 7h10M18 7h2M4 17h4M12 17h8M16 5v4M10 15v4',
  trash: 'M5 7h14M10 7V4.5h4V7M7 7l1 12.5h8L17 7M10.5 11v5M13.5 11v5',
  download: 'M12 4v11M7 10.5l5 5 5-5M5 20h14',
  play: 'M8 5.5v13l10.5-6.5z',
  stop: 'M7 7h10v10H7z',
  check: 'M5 12.5l4.5 4.5L19 7.5',
  copy: 'M9 8.5h10.5V20H9zM6 15.5H4.5V4H15v1.5',
  warning: 'M12 4 2.5 20h19zM12 10v4.5M12 17.5v.5',
  info: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 11v5.5M12 7.5v.5',
  close: 'M6.5 6.5l11 11M17.5 6.5l-11 11',
  key: 'M8 11a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM11 12.5 19.5 4M16.5 7l2.5 2.5M14 9.5l2 2',
  globe:
    'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c2.5 2.5 3.5 5.5 3.5 9s-1 6.5-3.5 9c-2.5-2.5-3.5-5.5-3.5-9s1-6.5 3.5-9z',
  pencil: 'M4 20h4L19 9l-4-4L4 16zM13 7l4 4',
  scissors:
    'M6 3.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM6 15.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM8 8l12 12M8 16 20 4',
  /** Cleaning a recording. */
  sparkle: 'M12 4l1.8 5.2L19 11l-5.2 1.8L12 18l-1.8-5.2L5 11l5.2-1.8zM18.5 3.5v3M17 5h3',
  /** Fast (a model, a voice). */
  bolt: 'M13 3 5 13.5h6L10 21l8-10.5h-6z',
  /** Slower, but more faithful. */
  clock: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 7.5V12l3 2',
  plus: 'M12 5v14M5 12h14',
  /** Lips: speech synthesis (the same path as the app's `Icon.tsx`). */
  mouth:
    'M3 12.5c2.5-3 4.8-5 7-4.6.8.2 1.3.9 2 .9s1.2-.7 2-.9c2.2-.4 4.5 1.6 7 4.6M3 12.5c3 4.2 6 5.8 9 5.8s6-1.6 9-5.8M3 12.5c3 .7 6 1 9 1s6-.3 9-1',
  /** An ear: speech recognition (the same path as the app's `Icon.tsx`). */
  ear: 'M5.5 9.5a6.5 6.5 0 0 1 13 0c0 3.3-2.6 4.4-3.3 7-.6 2.2-2 3.5-4.2 3.5-1.7 0-2.9-.9-3.4-2.2M9.3 9.8a2.9 2.9 0 0 1 5.8-.3c0 1.8-1.8 2.3-1.8 4',
  /** Two hemispheres seen from above: the assistant's brain (language models). */
  brain:
    'M12 5v14.5M12 5a2.8 2.8 0 0 0-5.2-.8A3 3 0 0 0 4.3 8.3a3 3 0 0 0-.3 4.9 3 3 0 0 0 2.2 4.6A2.9 2.9 0 0 0 12 19.5M12 5a2.8 2.8 0 0 1 5.2-.8 3 3 0 0 1 2.5 4.1 3 3 0 0 1 .3 4.9 3 3 0 0 1-2.2 4.6 2.9 2.9 0 0 1-5.8 1.7M7.5 9.5c1.2 0 2 .7 2 1.8M16.5 9.5c-1.2 0-2 .7-2 1.8M7.8 15c.9-.6 1.9-.6 2.7 0M16.2 15c-.9-.6-1.9-.6-2.7 0',
  // The file browser's own (not offered to scenes by the server).
  folder: 'M3.5 6.5a1.5 1.5 0 0 1 1.5-1.5h4.5l2 2.5H19a1.5 1.5 0 0 1 1.5 1.5v8.5A1.5 1.5 0 0 1 19 19H5a1.5 1.5 0 0 1-1.5-1.5z',
  home: 'M4 11 12 4.5l8 6.5M6 9.5V19.5h12V9.5M10 19.5v-5h4v5',
  desktop: 'M3.5 5h17v11h-17zM9 20h6M12 16v4',
  documents: 'M6 3.5h8l4 4v13H6zM14 3.5v4h4M9 12h6M9 15.5h6',
  music: 'M9 17.5V5.5l10-2v12M9 17.5a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0zM19 15.5a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0z',
  volume: 'M3.5 8h17v8h-17zM7 12h.5M11 12h6',
  up: 'M12 19V6M6.5 11.5 12 6l5.5 5.5',
  'arrow-up': 'M12 19V6M6.5 11.5 12 6l5.5 5.5',
  'arrow-down': 'M12 5v13M6.5 12.5 12 18l5.5-5.5',
  back: 'M19 12H6M11.5 6.5 6 12l5.5 5.5',
  forward: 'M5 12h13M12.5 6.5 18 12l-5.5 5.5',
  image: 'M4 5.5h16v13H4zM4 15.5l4.5-4.5 4 4 2.5-2.5 5 5M15 9.5a1 1 0 1 0 0-.01',
  link: 'M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1',
};

/** Other names the server may use for the same icon. */
const ALIASES: Record<string, string> = {
  read: 'book',
  speak: 'mic',
  microphone: 'mic',
  youtube: 'video',
  audio: 'wave',
  original: 'wave',
  clean: 'sparkle',
  fast: 'bolt',
  slow: 'clock',
  language: 'globe',
  edit: 'pencil',
  delete: 'trash',
  install: 'download',
  alert: 'warning',
  models: 'model',
  voices: 'voice',
  downloads: 'download',
  movies: 'video',
};

const FILLED = new Set(['play', 'stop']);
const SVG = 'http://www.w3.org/2000/svg';

const isMark = (name: string) => Object.prototype.hasOwnProperty.call(MARKS, name);

export const hasIcon = (name: unknown): name is string =>
  typeof name === 'string' && (name in PATHS || isMark(name) || (name in ALIASES && ALIASES[name] in PATHS));

/** A provider's mark (`./marks.ts`), or null for a name that is a line icon or unknown. */
export const iconMark = (name: unknown): Mark | null => (typeof name === 'string' && isMark(name) ? MARKS[name] : null);

let markSeq = 0;

function markNode([tag, attrs, children]: MarkNode, c: MarkContext): SVGElement {
  const el = document.createElementNS(SVG, tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, resolveMarkValue(k, v, c));
  for (const child of children ?? []) el.append(markNode(child, c));
  return el;
}

/** A mark in its own colours; its one-colour parts follow the text colour and the theme. */
function markIcon(mark: Mark, size: number): SVGSVGElement {
  const svg = document.createElementNS(SVG, 'svg');
  for (const [k, v] of Object.entries({
    class: 'icon icon-mark',
    width: String(size),
    height: String(size),
    viewBox: mark.viewBox,
    'aria-hidden': 'true',
  }))
    svg.setAttribute(k, v);
  const c = {ink: 'currentColor', soft: 'var(--mark-soft, 0.3)', uid: `mk${++markSeq}`};
  for (const n of mark.nodes) svg.append(markNode(n, c));
  return svg;
}

/**
 * An icon's path in the 24×24 grid and whether it is filled (else stroked
 * at 1.8), for a drawing made elsewhere than in an `svg` (the presence's
 * canvas); null for a name not in the set.
 */
export function iconShape(name: unknown): {d: string; filled: boolean} | null {
  if (!hasIcon(name) || isMark(name)) return null;
  const key = name in PATHS ? name : ALIASES[name];
  return {d: PATHS[key], filled: FILLED.has(key)};
}

/** An icon element, or null for a name not in the set. */
export function icon(name: unknown, size = 24): SVGSVGElement | null {
  if (!hasIcon(name)) return null;
  if (isMark(name)) return markIcon(MARKS[name], size);
  const key = name in PATHS ? name : ALIASES[name];
  const svg = document.createElementNS(SVG, 'svg');
  const filled = FILLED.has(key);
  for (const [k, v] of Object.entries({
    class: 'icon',
    width: String(size),
    height: String(size),
    viewBox: '0 0 24 24',
    'aria-hidden': 'true',
    fill: filled ? 'currentColor' : 'none',
    stroke: filled ? 'none' : 'currentColor',
    'fill-rule': 'evenodd',
    'stroke-width': '1.8',
    'stroke-linecap': 'round',
    'stroke-linejoin': 'round',
  }))
    svg.setAttribute(k, v);
  const path = document.createElementNS(SVG, 'path');
  path.setAttribute('d', PATHS[key]);
  svg.append(path);
  return svg;
}
