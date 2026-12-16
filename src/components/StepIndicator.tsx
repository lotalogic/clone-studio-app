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

import {Icon} from './Icon';
import {strings} from '../i18n';

/**
 * First launch only: the models with the default voice, the audio devices,
 * then whether to use the assistant (and its language model).
 */
export const WIZARD_STEPS = ['setup', 'audio', 'assistant'] as const;
export type WizardStep = (typeof WIZARD_STEPS)[number];

export function StepIndicator({current}: {current: WizardStep}) {
  const t = strings.steps;
  const index = WIZARD_STEPS.indexOf(current);
  return (
    <nav className="steps" aria-label={t.label}>
      <ol>
        {WIZARD_STEPS.map((step, i) => {
          const state = i < index ? 'done' : i === index ? 'current' : 'todo';
          return (
            <li
              key={step}
              className={`step step-${state}`}
              aria-current={state === 'current' ? 'step' : undefined}>
              <span className="step-dot">
                {state === 'done' ? <Icon name="check" size={13} /> : i + 1}
              </span>
              <span className="step-label">{t[step]}</span>
            </li>
          );
        })}
      </ol>
      <span className="visually-hidden">
        {t.stepOf(index + 1, WIZARD_STEPS.length)}
      </span>
    </nav>
  );
}
