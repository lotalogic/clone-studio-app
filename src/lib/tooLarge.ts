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

import type {TooLarge} from './api';
import {formatBytes} from './format';
import {strings} from '../i18n';

const t = strings.setup;

/** The tag shown on a model that does not fit this computer. */
export const tooLargeShort = (): string => t.sttTooLargeShort;

/** The size warning of every model list, in full; null when the model fits. */
export const tooLargeLine = (tl: TooLarge | null | undefined): string | null => {
  if (!tl) return null;
  const size = (b: number) => formatBytes(b, 1);
  if (tl.availableBytes !== null && tl.totalBytes !== null) {
    return t.sttTooLarge(size(tl.needBytes), size(tl.availableBytes), size(tl.totalBytes));
  }
  if (tl.totalBytes !== null) return t.sttTooLargeTotal(size(tl.needBytes), size(tl.totalBytes));
  return t.sttTooLargeShort;
};
