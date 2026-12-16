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

const PATHS = {
  mic: 'M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM5 11a7 7 0 0 0 14 0M12 18v3',
  stop: 'M7 7h10v10H7z',
  pause: 'M8 5v14M16 5v14',
  play: 'M8 5.5v13l10.5-6.5z',
  check: 'M5 12.5l4.5 4.5L19 7.5',
  alert: 'M12 7.5v6M12 16.5v.5',
  record: 'M12 7a5 5 0 1 0 0 10 5 5 0 0 0 0-10z',
  speaker: 'M4 9.5h4l5-4v13l-5-4H4zM16.5 9a4 4 0 0 1 0 6M19 6.5a7.5 7.5 0 0 1 0 11',
  settings:
    'M4 7h10M18 7h2M4 17h4M12 17h8M16 5v4M10 15v4',
  globe:
    'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c2.5 2.5 3.5 5.5 3.5 9s-1 6.5-3.5 9c-2.5-2.5-3.5-5.5-3.5-9s1-6.5 3.5-9z',
  refresh: 'M19 8a8 8 0 1 0 1 6M19 3v5h-5',
  download: 'M12 4v11M7 10.5l5 5 5-5M5 20h14',
  trash: 'M5 7h14M10 7V4.5h4V7M7 7l1 12.5h8L17 7M10.5 11v5M13.5 11v5',
  reuse: 'M9 14.5 4.5 10 9 5.5M4.5 10H14a5 5 0 0 1 0 10h-2.5',
  /** A head speaking: voice cloning. */
  voices:
    'M9.5 4a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM3 20a6.5 6.5 0 0 1 13 0M17.5 7.5a3.5 3.5 0 0 1 0 5M20 5a7 7 0 0 1 0 10',
  /** A waveform: generated speech. */
  wave: 'M4 10v4M8 7v10M12 4v16M16 8v8M20 10.5v3',
  /** Audio cleaning / enhancement. */
  sparkle: 'M12 4l1.8 5.2L19 11l-5.2 1.8L12 18l-1.8-5.2L5 11l5.2-1.8zM18.5 3.5v3M17 5h3',
  /** Stacked layers: interchangeable models. */
  models: 'M12 3.5 3.5 8l8.5 4.5L20.5 8zM3.5 12l8.5 4.5 8.5-4.5M3.5 16l8.5 4.5 8.5-4.5',
  /** A disk stack: what the app keeps on disk. */
  artifacts:
    'M4 6.5C4 5.1 7.6 4 12 4s8 1.1 8 2.5S16.4 9 12 9 4 7.9 4 6.5zM4 6.5v11c0 1.4 3.6 2.5 8 2.5s8-1.1 8-2.5v-11M4 12c0 1.4 3.6 2.5 8 2.5s8-1.1 8-2.5',
  /** A speech bubble: the assistant that agents and, later, a chat use. */
  assistant:
    'M5 4.5h14A1.5 1.5 0 0 1 20.5 6v9a1.5 1.5 0 0 1-1.5 1.5h-7L7.5 20v-3.5H5A1.5 1.5 0 0 1 3.5 15V6A1.5 1.5 0 0 1 5 4.5zM8.5 10.5h.01M12 10.5h.01M15.5 10.5h.01',
  /** An ear: speech recognition (hearing). */
  ear: 'M5.5 9.5a6.5 6.5 0 0 1 13 0c0 3.3-2.6 4.4-3.3 7-.6 2.2-2 3.5-4.2 3.5-1.7 0-2.9-.9-3.4-2.2M9.3 9.8a2.9 2.9 0 0 1 5.8-.3c0 1.8-1.8 2.3-1.8 4',
  /** Lips: speech synthesis (speaking). */
  mouth:
    'M3 12.5c2.5-3 4.8-5 7-4.6.8.2 1.3.9 2 .9s1.2-.7 2-.9c2.2-.4 4.5 1.6 7 4.6M3 12.5c3 4.2 6 5.8 9 5.8s6-1.6 9-5.8M3 12.5c3 .7 6 1 9 1s6-.3 9-1',
  /** A person and their voice print: recognising who speaks (the owner's voice). */
  voicePrint: 'M9 4.5a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7zM3 20a6 6 0 0 1 12 0M15.5 10.5v3M18 8v8M20.5 10.5v3',
  /** A waveform and a wrench: audio tools (Sortformer; later the cleaner, the separator). */
  audioTools:
    'M3.5 10.5v3M6.5 7.5v9M9.5 5v14M12.5 9v6M20.8 5.9a3.2 3.2 0 1 1-3.3-1.5M16.6 10.4 14 19.5',
  /** A video camera: the install page's Video section. */
  video: 'M3.5 7.5A1.5 1.5 0 0 1 5 6h9a1.5 1.5 0 0 1 1.5 1.5v9A1.5 1.5 0 0 1 14 18H5a1.5 1.5 0 0 1-1.5-1.5zM15.5 10.5l5-3v9l-5-3',
  eye: 'M2.5 12s3.5-6.5 9.5-6.5 9.5 6.5 9.5 6.5-3.5 6.5-9.5 6.5S2.5 12 2.5 12zM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z',
  eyeOff:
    'M2.5 12s3.5-6.5 9.5-6.5 9.5 6.5 9.5 6.5-3.5 6.5-9.5 6.5S2.5 12 2.5 12zM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM4 4l16 16',
  close: 'M6.5 6.5l11 11M17.5 6.5l-11 11',
  folder:
    'M3.5 7v10.5A1.5 1.5 0 0 0 5 19h14a1.5 1.5 0 0 0 1.5-1.5v-8A1.5 1.5 0 0 0 19 8h-7l-2-2.5H5A1.5 1.5 0 0 0 3.5 7z',
  copy: 'M9 9h10v11H9zM15 9V4H5v11h4',
  plus: 'M12 5v14M5 12h14',
  /** An eraser on its line: empty a field (the trash deletes a file). */
  clear:
    'M7.5 20l-3.8-3.8a2 2 0 0 1 0-2.8l8.7-8.7a2 2 0 0 1 2.8 0l4.6 4.6a2 2 0 0 1 0 2.8L12 20M20.5 20h-13M6.5 10.5l7.5 7.5',
  /** A counter-clockwise arrow, the mirror of refresh: bring something back. */
  undo: 'M5 8a8 8 0 1 1-1 6M5 3v5h5',
  pencil: 'M4 20h4L19 9l-4-4L4 16zM13 7l4 4',
  /** Scissors: editing the excerpt a voice was cut from. */
  scissors:
    'M6 3.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM6 15.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM8 8l12 12M8 16 20 4',
  /** The web page's bar: an encrypted connection, or not. */
  lock: 'M6.5 10.5h11v9h-11zM8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5',
  lockOpen: 'M6.5 10.5h11v9h-11zM8.5 10.5V8a3.5 3.5 0 0 1 6.8-1.2M4 4l16 16',
  back: 'M15 5.5 8.5 12l6.5 6.5',
  forward: 'M9 5.5l6.5 6.5L9 18.5',
  external: 'M13.5 4.5h6v6M19.5 4.5 11 13M17 14v5.5H4.5V7H10',
  /** Pointing down: a card that unfolds (turned up once open). */
  chevron: 'M6 9.5l6 6 6-6',
  /** Two hemispheres: the assistant's intelligence (its language model's provider). */
  brain:
    'M12 5C10.5 3.5 7.5 4 7 6 5 6.3 4 8.5 4.8 10.2 3.5 11.5 3.8 14 5.5 14.8 5.5 17 7.5 18.8 9.5 18.2 10.3 19.5 11.5 19.6 12 19zM12 5c1.5-1.5 4.5-1 5 1 2 .3 3 2.5 2.2 4.2 1.3 1.3 1 3.8-.7 4.6 0 2.2-2 4-4 3.4-.8 1.3-2 1.4-2.5.8M8 9.5c1.3 0 2 1 2 2.3M16 9.5c-1.3 0-2 1-2 2.3M7.5 14.6c1.2 0 2.2-.5 2.5-1.6M16.5 14.6c-1.2 0-2.2-.5-2.5-1.6',
  /** A briefcase: the projects the assistant works on. */
  projects: 'M4.5 8h15A1.5 1.5 0 0 1 21 9.5v9a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18.5v-9A1.5 1.5 0 0 1 4.5 8zM9 8V5.5A1.5 1.5 0 0 1 10.5 4h3A1.5 1.5 0 0 1 15 5.5V8M3 13h18',
  /** A circled i: more about this, on hover or focus. */
  info: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 11v5.5M12 7.5v.5',
} as const;

export type IconName = keyof typeof PATHS;

/** A name from the backend (a settings section's icon) that this set draws. */
export const hasIcon = (name: string): name is IconName => Object.prototype.hasOwnProperty.call(PATHS, name);

export function Icon({name, size = 18}: {name: IconName; size?: number}) {
  const filled = name === 'play' || name === 'stop' || name === 'record';
  return (
    <svg
      className={`icon icon-${name}`}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      aria-hidden="true"
      fill={filled ? 'currentColor' : 'none'}
      stroke="currentColor"
      strokeWidth={filled ? 0 : 1.8}
      strokeLinecap="round"
      strokeLinejoin="round">
      <path d={PATHS[name]} />
    </svg>
  );
}

export function Spinner({size = 18}: {size?: number}) {
  return (
    <svg
      className="spinner"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      aria-hidden="true">
      <circle cx="12" cy="12" r="9" fill="none" strokeWidth="2.5" />
    </svg>
  );
}
