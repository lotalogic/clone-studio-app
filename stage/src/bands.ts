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
 * The `audio` message's payload: 24 band bytes in base64 and a level byte.
 * Pure, so the checks run it under Node.
 */

export const BANDS = 24;

/** Base64 of exactly `n` bytes to bytes; null for anything else (a bad frame is dropped). */
export function decodeBands(b64: string, n = BANDS): Uint8Array | null {
  // 24 bytes are 32 base64 characters; refuse long strings before decoding.
  if (typeof b64 !== 'string' || b64.length > 4 * Math.ceil(n / 3) + 4) return null;
  let s: string;
  try {
    s = atob(b64);
  } catch {
    return null;
  }
  if (s.length !== n) return null;
  const out = new Uint8Array(n);
  for (let i = 0; i < n; i++) out[i] = s.charCodeAt(i);
  return out;
}

/** Bytes to base64 (the demo's synthetic frames). */
export function encodeBands(bytes: ArrayLike<number>): string {
  let s = '';
  for (let i = 0; i < bytes.length; i++) s += String.fromCharCode(Math.max(0, Math.min(255, Math.round(bytes[i]))));
  return btoa(s);
}

/** The level byte (dBFS [-60, 0] mapped to 0..255) as dBFS. */
export const levelToDb = (level: number) => (Math.max(0, Math.min(255, level)) / 255) * 60 - 60;

/** The level byte as 0..1, the scale the presence's feed uses. */
export const levelTo01 = (level: number) => Math.max(0, Math.min(255, level)) / 255;
