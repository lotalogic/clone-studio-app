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
 * The audio feed's types. The point-cloud face this file used to simulate
 * is gone; `audioFeed.ts` still imports these from here, so they stay until
 * that file moves them.
 */

/** What the audio feed is asked for: which source to follow. */
export type PresenceMode = 'idle' | 'loading' | 'listening' | 'working' | 'speaking';

export interface AudioSample {
  /** Smoothed, gain-adjusted bands, 0..1. */
  bands: Float32Array;
  /** Overall level 0..1. */
  level: number;
  /** Envelope-driven opening 0..1 (unused by the styles). */
  mouth: number;
  /** Real or synthetic sound is driving the view (not silence). */
  live: boolean;
}
