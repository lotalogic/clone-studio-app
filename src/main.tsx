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

import React from 'react';
import ReactDOM from 'react-dom/client';
import {initUiLocale} from './i18n';
import {getUiLanguage} from './lib/api';

// The interface language first: the app's modules read their words when
// they load, so they load after it is known.
// A first load that fails (the development server still preparing its
// modules after a cold start) left a blank window: the page loads again,
// once per session, rather than staying empty.
const RELOADED = 'clone-studio.reloaded-after-failed-start';
const reloadOnce = () => {
  if (sessionStorage.getItem(RELOADED)) return;
  sessionStorage.setItem(RELOADED, '1');
  location.reload();
};
// Still nothing drawn long after the start: a module request that never
// ended.
setTimeout(() => {
  if (!document.getElementById('root')?.childElementCount) reloadOnce();
}, 45_000);
initUiLocale(getUiLanguage)
  .then(async () => {
    const {default: App} = await import('./App');
    ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
      <React.StrictMode>
        <App />
      </React.StrictMode>,
    );
    sessionStorage.removeItem(RELOADED);
  })
  .catch((e: unknown) => {
    console.error('the interface did not load', e);
    reloadOnce();
  });
