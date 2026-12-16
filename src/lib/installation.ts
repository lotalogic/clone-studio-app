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

export type InstallationPhase = 'preparing' | 'downloading' | 'installing' | 'finishing' | 'installed' | 'cancelled' | 'failed';

export interface InstallationStatus {
  revision: number;
  model: string;
  name: string;
  phase: InstallationPhase;
  downloadedBytes: number | null;
  totalBytes: number | null;
  detail: string | null;
}

/** Percentage from real byte counts, rounded down until the last byte arrives. */
export function downloadPercent(s: InstallationStatus): number | null {
  if (s.phase !== 'downloading' || s.totalBytes === null || s.totalBytes <= 0 || s.downloadedBytes === null) return null;
  return Math.min(100, Math.floor(100 * s.downloadedBytes / s.totalBytes));
}

/**
 * The window's banner for this install steps aside: the stage is on screen
 * and one of its steps shows that same install (one display per install),
 * or its install scene shows that install's failure (the host names the
 * model then too: one report per failure). Anything else (another screen,
 * the stage showing something else, the install done) keeps the banner.
 */
export function stageShowsInstall(s: InstallationStatus | null, stageInstall: string | null): boolean {
  if (!s || !stageInstall) return false;
  const shown = s.phase !== 'installed' && s.phase !== 'cancelled';
  return shown && s.model === stageInstall;
}
