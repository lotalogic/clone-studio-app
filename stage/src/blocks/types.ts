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
 * What a block renderer is and what it may use. A block owns one element
 * and updates it in place: the renderer calls `update` with the node's new
 * version (only when the node changed) and never recreates a block whose
 * id and type are unchanged, so focus and typed text survive patches.
 */
import type {StageAudio} from '../presence/feed';
import type {EventName, StageNode} from '../protocol';
import type {SandboxHost} from '../sandbox';

export interface BlockContext {
  /** The user acted on node `id`. */
  emit(id: string, name: EventName, value?: unknown): void;
  audio: StageAudio;
  sandbox: SandboxHost;
  /** A pasted image the host serves (`image` blocks); absent in checks. */
  pasteImage?(id: string): Promise<Blob | null>;
}

export interface Block<N extends StageNode = StageNode> {
  readonly el: HTMLElement;
  /** Where the node's children go; absent = the block takes no children. */
  readonly slot?: HTMLElement;
  update(node: N): void;
  destroy?(): void;
  /** Escape pressed inside or on this block: true when it handled it. */
  escape?(): boolean;
}

export type BlockFactory<N extends StageNode = StageNode> = (node: N, ctx: BlockContext) => Block<N>;
