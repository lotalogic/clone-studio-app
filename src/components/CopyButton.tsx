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

import {useEffect, useRef, useState} from 'react';
import {copyText} from '../lib/clipboard';
import {Icon} from './Icon';

/**
 * Icon button that copies `text`, with brief feedback: the icon turns into a
 * check and the result is announced, since the icon change alone is not.
 */
export function CopyButton({
  text,
  label,
  copiedLabel,
  failedLabel,
}: {
  text: string;
  /** Accessible name and tooltip, e.g. "Copy path: Models". */
  label: string;
  copiedLabel: string;
  failedLabel: string;
}) {
  const [copied, setCopied] = useState<'ok' | 'failed' | null>(null);
  const timer = useRef<number | null>(null);
  useEffect(
    () => () => {
      if (timer.current !== null) window.clearTimeout(timer.current);
    },
    [],
  );

  const copy = () => {
    copyText(text)
      .then(() => setCopied('ok'))
      .catch(() => setCopied('failed'))
      .finally(() => {
        if (timer.current !== null) window.clearTimeout(timer.current);
        timer.current = window.setTimeout(() => setCopied(null), 1600);
      });
  };

  const feedback = copied === 'ok' ? copiedLabel : copied === 'failed' ? failedLabel : '';
  return (
    <>
      <button
        type="button"
        className={
          copied === 'ok'
            ? 'button button-ghost button-icon is-done'
            : 'button button-ghost button-icon'
        }
        onClick={copy}
        aria-label={label}
        title={feedback || label}>
        <Icon name={copied === 'ok' ? 'check' : 'copy'} />
      </button>
      <span className="visually-hidden" role="status">
        {feedback}
      </span>
    </>
  );
}
