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

/** Catalogue version 1: one renderer per block type. */
import type {NodeType} from '../protocol';
import {button, choice, confirm, list} from './actions';
import {custom} from './custom';
import {files} from './files';
import {image} from './image';
import {form, input, settings} from './inputs';
import {card, divider, heading, notice, presenceSlot, stack, text} from './layout';
import {player, progress, range, recorder, transcript} from './media';
import {terminal} from './terminal';
import type {BlockFactory} from './types';


export const BLOCKS: Record<NodeType, BlockFactory<any>> = {
  stack,
  card,
  heading,
  text,
  divider,
  presence: presenceSlot,
  list,
  choice,
  button,
  confirm,
  input,
  form,
  progress,
  notice,
  recorder,
  player,
  range,
  transcript,
  settings,
  custom,
  files,
  image,
  terminal,
};
