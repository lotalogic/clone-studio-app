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

import {useEffect, useState} from 'react';
import {defaultVoiceCredits, type DefaultVoiceCredit} from '../lib/api';
import {errorMessage} from '../lib/format';
import {openInBrowser} from '../lib/opener';
import {strings} from '../i18n';
import {Modal} from './Modal';

const t = strings.voiceCredits;

const open = (url: string) =>
  openInBrowser(url).catch((e) => console.error('openInBrowser failed', e));

/**
 * The credits of the default voices shipped with the app
 * (`default-voices/ATTRIBUTION.md`): CC BY 4.0 asks for the credit, a link
 * to the licence and the change made (an embedding computed); CC0 asks for
 * nothing, the credit is given as courtesy.
 */
export function DefaultVoiceCredits({onClose}: {onClose: () => void}) {
  const [credits, setCredits] = useState<DefaultVoiceCredit[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    defaultVoiceCredits()
      .then((c) => live && setCredits(c))
      .catch((e) => live && setError(errorMessage(e)));
    return () => {
      live = false;
    };
  }, []);
  return (
    <Modal
      title={t.title}
      onClose={onClose}
      actions={
        <button type="button" className="button button-primary" onClick={onClose} autoFocus>
          {strings.common.close}
        </button>
      }>
      <p className="muted small">{t.lead}</p>
      {error && (
        <p className="field-error" role="alert">
          {error}
        </p>
      )}
      {credits && (
        <ul className="voice-credits">
          {credits.map((c) => (
            <li key={c.id}>
              <div className="voice-credits-name">{c.name}</div>
              <div className="small">{c.attribution}</div>
              <div className="small muted">
                <button type="button" className="link-button" onClick={() => void open(c.licenceUrl)}>
                  {c.licence}
                </button>
                {' · '}
                <button type="button" className="link-button" onClick={() => void open(c.url)}>
                  {t.source}
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}
    </Modal>
  );
}

/** A discreet "Credits" link that opens [`DefaultVoiceCredits`]. */
export function DefaultVoiceCreditsButton({label}: {label?: string}) {
  const [shown, setShown] = useState(false);
  return (
    <>
      <button type="button" className="link-button" onClick={() => setShown(true)}>
        {label ?? t.link}
      </button>
      {shown && <DefaultVoiceCredits onClose={() => setShown(false)} />}
    </>
  );
}
