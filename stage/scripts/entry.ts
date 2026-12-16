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

// What `check.mjs` tests, bundled by Vite so the shared presence code's
// extension-less imports resolve as they do in the page.
export {applyOps, SceneStore, findNode} from '../src/scene';
export {decodeBands, encodeBands, levelToDb} from '../src/bands';
export {acceptFrameMessage, frameDocument, FRAME_CSP, LIMITS} from '../src/sandbox';
export {checkServerMessage, parseServerMessage, isNodeLike, NODE_TYPES, NODE_ID, PRESENCE_STATES, PRESENCE_ID, PRESS_ACTIONS, MODELS_ACTION_ID, MODEL_CARD_KINDS} from '../src/protocol';
export {PresenceControl, pressOfState, pressedState, REARM_MS} from '../src/presence/control';
export {setLocale} from '../src/i18n';
export {Renderer} from '../src/render';
export {visualOf} from '../src/presence/view';
export {brainAbout} from '../src/presence/brain';
export {ModelCardsBar} from '../src/models';
export {hasIcon, icon, iconMark, iconShape} from '../src/blocks/icons';
export {MARKS, markDocument} from '../src/blocks/marks';
export {clampRange, playerClock, playerTimes, seekFromPointer, seekByKey} from '../src/blocks/media';
export {backoffMs} from '../src/connection';
export {sizeMessage} from '../src/size';
export {readTransfer, isEditable, htmlToText, forwardedPaste} from '../src/paste';
export {ignoredAction, ignoredText} from '../src/ignored';
export {parseMarkdown, renderMarkdown, safeHref} from '../src/blocks/markdown';
export {keyInput as terminalKey, gridSize as terminalGrid, followTop as terminalFollow} from '../src/blocks/terminal';
