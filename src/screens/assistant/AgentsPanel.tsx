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

import {useId} from 'react';
import type {CloneRequest, ModelInfo, Voice} from '../../lib/api';
import {formatDateTime, formatDuration, formatRelativeTime} from '../../lib/format';
import {Icon, Spinner} from '../../components/Icon';
import {Notice} from '../../components/Notice';
import {languageName, strings} from '../../i18n';
import {ConnectionPanel} from './ConnectionPanel';
import type {CloneRequests} from './useCloneRequests';
import {useNow} from './useNow';

const t = strings.assistant;

/** The MCP tools, in the order an agent discovers what it can do. */
const TOOLS = [
  'list_voices',
  'list_models',
  'speak',
  'stop_speaking',
  'transcribe_file',
  'listen',
  'request_voice_clone',
  'get_clone_request',
] as const satisfies readonly (keyof typeof t.tools)[];

function RequestState({
  request,
  voices,
  now,
}: {
  request: CloneRequest;
  voices: Voice[];
  now: number;
}) {
  switch (request.state) {
    case 'pending':
      return (
        <span className="tabular">
          {t.expiresIn(formatDuration(Math.max(0, (request.expiresAt - now) / 1000)))}
        </span>
      );
    case 'cloning':
      return (
        <span className="request-state-inline">
          <Spinner size={14} />
          {t.states.cloning}
        </span>
      );
    case 'approved': {
      const voice = voices.find((v) => v.id === request.voiceId);
      return (
        <span>
          {voice
            ? t.approvedVoice(voice.name)
            : t.approvedVoiceGone(request.voiceId ?? '?')}
        </span>
      );
    }
    case 'failed':
      return <span className="request-error">{request.error}</span>;
    default:
      return null;
  }
}

function RequestRow({
  request,
  models,
  voices,
  now,
  onReview,
}: {
  request: CloneRequest;
  models: ModelInfo[];
  voices: Voice[];
  now: number;
  onReview: () => void;
}) {
  const model = models.find((m) => m.id === request.model)?.name ?? request.model;
  const tone =
    request.state === 'pending'
      ? 'tag tag-accent'
      : request.state === 'approved'
        ? 'tag tag-success'
        : request.state === 'failed'
          ? 'tag tag-danger'
          : 'tag';
  return (
    <li className="request-row">
      <div className="request-row-main">
        <div className="request-row-head">
          <span className="request-name">{request.name}</span>
          <span className={tone}>{t.states[request.state]}</span>
        </div>
        <div className="muted small" title={formatDateTime(request.createdAt)}>
          {t.requestMeta(
            languageName(request.language) ?? request.language,
            model,
            formatRelativeTime(request.createdAt, now),
          )}
        </div>
        <div className="small request-row-state">
          <RequestState request={request} voices={voices} now={now} />
        </div>
      </div>
      {request.state === 'pending' && (
        <button type="button" className="button button-primary button-small" onClick={onReview}>
          {t.review}
        </button>
      )}
    </li>
  );
}

/**
 * What agents on this computer can reach (the local MCP server), and the
 * clone requests from agents and from the in-app assistant, which use the
 * same queue and the same approval.
 */
export function AgentsPanel({
  active,
  clones,
  models,
  voices,
}: {
  active: boolean;
  clones: CloneRequests;
  models: ModelInfo[];
  voices: Voice[];
}) {
  const id = useId();
  const {requests, pending} = clones;
  // Countdowns only tick while someone can see them.
  const now = useNow(1000, active && pending.length > 0);

  return (
    <>
      <p className="lead">{t.lead}</p>
      <section className="models-section" aria-labelledby={`${id}-connection`}>
        <h2 id={`${id}-connection`} className="section-title">
          {t.connectionTitle}
        </h2>
        <p className="section-lead muted">{t.connectionLead}</p>
        <ConnectionPanel active={active} />
      </section>

      <section className="models-section" aria-labelledby={`${id}-requests`}>
        <h2 id={`${id}-requests`} className="section-title">
          {t.requestsTitle}
        </h2>
        <p className="section-lead muted">{t.requestsLead}</p>
        {clones.loadError && (
          <Notice tone="error" title={t.requestsLoadError}>
            {clones.loadError}
          </Notice>
        )}
        {requests.length === 0 ? (
          <p className="muted request-empty">{t.requestsEmpty}</p>
        ) : (
          <ul className="voice-list">
            {requests.map((r) => (
              <RequestRow
                key={r.id}
                request={r}
                models={models}
                voices={voices}
                now={now}
                onReview={() => clones.review(r.id)}
              />
            ))}
          </ul>
        )}
      </section>

      <section className="models-section" aria-labelledby={`${id}-tools`}>
        <h2 id={`${id}-tools`} className="section-title">
          {t.toolsTitle}
        </h2>
        <ul className="tool-list">
          {TOOLS.map((tool) => (
            <li key={tool} className="tool-item">
              <Icon name={tool === 'request_voice_clone' ? 'voices' : 'check'} size={16} />
              <div>
                <span>{t.tools[tool]}</span>{' '}
                {tool === 'request_voice_clone' && (
                  <span className="tag tag-accent">{t.onRequest}</span>
                )}
                <div>
                  <code className="tool-name">{tool}</code>
                </div>
              </div>
            </li>
          ))}
          <li className="tool-item">
            <Icon name="settings" size={16} />
            <div>
              <span>{strings.settingsUi.agentSettings}</span>
              <div>
                <code className="tool-name">get_settings</code> <code className="tool-name">update_settings</code>
              </div>
            </div>
          </li>
        </ul>
      </section>
    </>
  );
}
