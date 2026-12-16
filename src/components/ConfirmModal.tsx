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

import type {ReactNode} from 'react';
import {Spinner} from './Icon';
import {Modal} from './Modal';
import {Notice} from './Notice';
import {strings} from '../i18n';

/**
 * A yes/no question. The safe choice is focused first, so Enter or Escape
 * never confirms by accident.
 */
export function ConfirmModal({
  title,
  children,
  confirmLabel,
  cancelLabel = strings.common.cancel,
  danger = false,
  working = false,
  error = null,
  onConfirm,
  onCancel,
}: {
  title: string;
  children: ReactNode;
  confirmLabel: string;
  cancelLabel?: string;
  danger?: boolean;
  working?: boolean;
  error?: string | null;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  return (
    <Modal
      title={title}
      onClose={() => {
        if (!working) onCancel();
      }}
      actions={
        <>
          <button
            type="button"
            className="button"
            onClick={onCancel}
            disabled={working}
            autoFocus>
            {cancelLabel}
          </button>
          <button
            type="button"
            className={danger ? 'button button-danger' : 'button button-primary'}
            onClick={onConfirm}
            disabled={working}>
            {working && <Spinner size={16} />}
            {confirmLabel}
          </button>
        </>
      }>
      <p>{children}</p>
      {error && (
        <Notice tone="error" title={strings.common.errorTitle}>
          {error}
        </Notice>
      )}
    </Modal>
  );
}
