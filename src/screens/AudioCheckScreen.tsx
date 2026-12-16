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

import type {Settings} from '../lib/api';
import {AudioSettings} from '../components/AudioSettings';
import {Screen} from '../components/Screen';
import {strings} from '../i18n';

const t = strings.audio;

export function AudioCheckScreen({
  settings,
  onSaved,
  onDone,
}: {
  settings: Settings;
  onSaved: () => void;
  onDone: () => void;
}) {
  return (
    <Screen
      title={t.title}
      lead={t.lead}
      actions={
        <>
          <span className="spacer" />
          <button
            type="button"
            className="button button-primary"
            onClick={onDone}
            autoFocus>
            {t.continue}
          </button>
        </>
      }>
      <AudioSettings settings={settings} onSaved={onSaved} />
    </Screen>
  );
}
