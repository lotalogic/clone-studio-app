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

import {useEffect, useId, useRef, type ReactNode} from 'react';
import {strings} from '../i18n';

/**
 * Native modal dialog: focus trap and Escape come from the platform. Render it
 * only while open; it opens on mount and calls `onClose` when dismissed.
 */
export function Modal({
  title,
  onClose,
  children,
  actions,
  kicker,
  bare = false,
}: {
  title: string;
  onClose: () => void;
  children: ReactNode;
  actions?: ReactNode;
  /** Short line above the title, such as "Request 1 of 2". */
  kicker?: string;
  /**
   * The children bring their own `.modal-body` and `.modal-actions`, for a
   * dialog whose buttons change with its content.
   */
  bare?: boolean;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();

  // No close() on cleanup: it would fire `close` and call onClose during
  // StrictMode's effect replay. Removing the element closes it anyway.
  useEffect(() => {
    const dialog = ref.current;
    if (dialog && !dialog.open) dialog.showModal();
  }, []);

  return (
    <dialog
      ref={ref}
      className="modal"
      aria-labelledby={titleId}
      onClose={onClose}
      onClick={(e) => {
        // A click on the backdrop lands on the dialog element itself.
        if (e.target === ref.current) onClose();
      }}>
      <div className="modal-content">
        <header className="modal-header">
          <div>
            {kicker && <p className="kicker modal-kicker">{kicker}</p>}
            <h2 id={titleId}>{title}</h2>
          </div>
          <button
            type="button"
            className="button button-ghost button-small"
            onClick={onClose}>
            {strings.common.close}
          </button>
        </header>
        {bare ? children : <div className="modal-body">{children}</div>}
        {actions && <footer className="modal-actions">{actions}</footer>}
      </div>
    </dialog>
  );
}
