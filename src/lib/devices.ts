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

import {ordered} from './current.ts';

/** A device as the device lists give it (`AudioDevice` in api.ts). */
export interface ListedDevice {
  id: string;
  isDefault: boolean;
}

/**
 * The device in use first, then the system default, then the others in
 * the system's order (`currentFirst` in `current.ts`, the rule of every
 * list). `value` null: following the system default, which is then the
 * one in use.
 */
export function currentFirst<D extends ListedDevice>(devices: D[], value: string | null): D[] {
  return ordered(devices, [
    ['in-use', (d) => (value !== null ? d.id === value : d.isDefault)],
    ['default', (d) => d.isDefault],
  ]);
}
