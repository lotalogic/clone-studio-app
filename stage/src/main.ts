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
 * Entry: `?demo=<name>` plays a local script (no server); otherwise the
 * page connects to the host with the token from the URL fragment.
 */
import './styles.css';
import {StageApp} from './app';
import {Connection, readToken} from './connection';
import {HttpPasteIO} from './paste';

const mount = document.getElementById('app');
if (mount) {
  const app = new StageApp(mount);
  const demo = new URLSearchParams(location.search).get('demo');
  if (demo !== null && import.meta.env.DEV) {
    // Dev only: the built page served by the host never runs scripted scenes.
    void import('./demo/runner').then(({DemoTransport}) => {
      const transport = new DemoTransport(demo, (m) => app.onMessage(m));
      app.setPasteIO(transport.pasteIO);
      app.connect(transport);
    });
  } else {
    const token = readToken();
    if (!token) app.onStatus('no-token');
    else {
      app.setPasteIO(new HttpPasteIO(token));
      app.connect(new Connection(token, (m) => app.onMessage(m), (s) => app.onStatus(s)));
    }
  }
}
