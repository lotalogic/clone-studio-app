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

import {open, save} from '@tauri-apps/plugin-dialog';
import {AUDIO_FILE_EXTENSIONS} from './api';
import {isTauri} from './env';

const defaultFileName = () => {
  const d = new Date();
  const pad = (n: number) => String(n).padStart(2, '0');
  return (
    `clone-studio-${d.getFullYear()}${pad(d.getMonth() + 1)}${pad(d.getDate())}` +
    `-${pad(d.getHours())}${pad(d.getMinutes())}.wav`
  );
};

/** Asks where to save the generated WAV. null when the user cancels. */
export async function pickExportPath(
  title: string,
  filterName: string,
): Promise<string | null> {
  const name = defaultFileName();
  if (!isTauri) return `~/Desktop/${name}`;
  const path = await save({
    title,
    defaultPath: name,
    filters: [{name: filterName, extensions: ['wav']}],
  });
  if (!path) return null;
  return /\.wav$/i.test(path) ? path : `${path}.wav`;
}

/**
 * Asks for an audio or video file to take a voice from. Resolves with its
 * absolute path, or null when the user cancels. In the browser (mock) a
 * made-up path stands for the file; `?pick=<name>` chooses its name.
 */
export async function pickAudioFile(title: string, filterName: string): Promise<string | null> {
  if (!isTauri) {
    const name = new URLSearchParams(window.location.search).get('pick') ?? 'Interview radio.mp3';
    return `/Users/you/Music/${name}`;
  }
  const path = await open({
    title,
    multiple: false,
    directory: false,
    filters: [{name: filterName, extensions: AUDIO_FILE_EXTENSIONS}],
  });
  return typeof path === 'string' ? path : null;
}
