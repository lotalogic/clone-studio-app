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

import type {HandsFreeStatus} from '../lib/api';
import {Icon, type IconName} from './Icon';
import {strings} from '../i18n';

export type Destination = 'voices' | 'generate' | 'models' | 'assistant' | 'projects' | 'artifacts';

/**
 * The categories of the Models destination, each an entry under it: the
 * model families of `cs_server::model_families` (`window`), in its order
 * and with its icons (a cs-server test reads this file).
 */
export type ModelsSection = 'tts' | 'stt' | 'brain' | 'cleaning' | 'voiceDetection';

const t = strings.nav;

const ITEMS: {id: Destination; icon: IconName; label: string}[] = [
  {id: 'voices', icon: 'voices', label: t.voices},
  {id: 'generate', icon: 'wave', label: t.generate},
  {id: 'models', icon: 'models', label: t.models},
  {id: 'assistant', icon: 'assistant', label: t.assistant},
  {id: 'projects', icon: 'projects', label: t.projects},
  {id: 'artifacts', icon: 'artifacts', label: t.artifacts},
];

/** What a model does: speaking, hearing, thinking, then the helpers (`cs_server::model_families`). */
const MODEL_SECTIONS: {id: ModelsSection; icon: IconName; label: string}[] = [
  {id: 'tts', icon: 'mouth', label: t.modelsTts},
  {id: 'stt', icon: 'ear', label: t.modelsStt},
  {id: 'brain', icon: 'brain', label: t.modelsBrain},
  {id: 'cleaning', icon: 'sparkle', label: t.modelsCleaning},
  {id: 'voiceDetection', icon: 'wave', label: t.modelsVoiceDetection},
];

function RailButton({
  icon,
  label,
  current,
  sub,
  badge,
  live,
  onClick,
}: {
  icon: IconName;
  label: string;
  current?: boolean;
  /** An entry under a destination: smaller, indented. */
  sub?: boolean;
  /** Something waits for the user there: a count and its description. */
  badge?: {count: number; label: string};
  /** The microphone is open there (or paused): a dot and its description. */
  live?: {paused: boolean; label: string};
  onClick: () => void;
}) {
  // The label is hidden visually in narrow windows but stays the accessible
  // name; the tooltip shows it to pointer users there.
  const extra = [badge?.label, live?.label].filter(Boolean).join(', ');
  const name = extra ? `${label} (${extra})` : label;
  return (
    <button
      type="button"
      className={`rail-item${sub ? ' rail-subitem' : ''}${current ? ' is-current' : ''}`}
      aria-current={current ? 'page' : undefined}
      aria-label={extra ? name : undefined}
      title={name}
      onClick={onClick}>
      <span className="rail-icon">
        <Icon name={icon} size={sub ? 18 : 22} />
        {badge && (
          <span className="rail-badge tabular" aria-hidden="true">
            {badge.count}
          </span>
        )}
        {live && <span className="rail-live" data-paused={live.paused} aria-hidden="true" />}
      </span>
      <span className="rail-label">{label}</span>
    </button>
  );
}

/**
 * Persistent left navigation: the destinations in the order of the user's
 * journey (clone a voice, then generate), then the models, the assistant and
 * what is on disk, and audio settings at the bottom.
 */
export function Rail({
  current,
  modelsSection,
  pendingRequests,
  handsFree,
  onNavigate,
  onModelsSection,
  onAudioSettings,
}: {
  current: Destination;
  /** The category shown by the Models destination. */
  modelsSection: ModelsSection;
  /** Clone requests from agents waiting for an answer. */
  pendingRequests: number;
  /** Hands-free conversation: shown on the Assistant entry while not off. */
  handsFree: HandsFreeStatus;
  onNavigate: (d: Destination) => void;
  onModelsSection: (s: ModelsSection) => void;
  onAudioSettings: () => void;
}) {
  return (
    <nav className="rail" aria-label={t.label}>
      <div className="rail-brand">
        <span className="brand-mark" aria-hidden="true">
          <Icon name="mic" size={16} />
        </span>
        <span className="rail-label">{strings.app.name}</span>
      </div>
      <ul className="rail-list">
        {ITEMS.map((item) => (
          <li key={item.id}>
            <RailButton
              icon={item.icon}
              label={item.label}
              current={current === item.id}
              badge={
                item.id === 'assistant' && pendingRequests > 0
                  ? {count: pendingRequests, label: t.pendingRequests(pendingRequests)}
                  : undefined
              }
              live={
                item.id === 'assistant' && handsFree.state !== 'off' && handsFree.state !== 'starting'
                  ? {
                      // Asleep, the microphone is still open: the dot says so.
                      paused: handsFree.state === 'paused',
                      label:
                        handsFree.state === 'paused'
                          ? t.handsFreePaused
                          : handsFree.asleep
                            ? strings.settingsUi.railAsleep
                            : t.handsFreeOn,
                    }
                  : undefined
              }
              onClick={() => onNavigate(item.id)}
            />
            {item.id === 'models' && (
              <ul className="rail-sublist" aria-label={item.label}>
                {MODEL_SECTIONS.map((section) => (
                  <li key={section.id}>
                    <RailButton
                      sub
                      icon={section.icon}
                      label={section.label}
                      current={current === 'models' && modelsSection === section.id}
                      onClick={() => onModelsSection(section.id)}
                    />
                  </li>
                ))}
              </ul>
            )}
          </li>
        ))}
      </ul>
      <span className="spacer" />
      <RailButton icon="settings" label={strings.uiLanguage.settingsTitle} onClick={onAudioSettings} />
    </nav>
  );
}
