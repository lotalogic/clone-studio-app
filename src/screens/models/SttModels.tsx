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

import {useId, useState} from 'react';
import {
  removeSttModel,
  type SttFamily,
  type SttModelId,
  type SttModelInfo,
} from '../../lib/api';
import {ordered} from '../../lib/current';
import {errorMessage, formatBytes} from '../../lib/format';
import {ConfirmModal} from '../../components/ConfirmModal';
import {Icon, Spinner} from '../../components/Icon';
import {locale, strings} from '../../i18n';
import {InstallArea} from '../newVoice/ModelPicker';
import {voiceLanguageName} from '../VoicesScreen';
import type {SttInstall} from './useSttInstall';

const t = strings.models;

/** Product name of a speech-to-text model; the id if it is not listed. */
export const sttModelName = (models: SttModelInfo[], id: SttModelId) =>
  models.find((m) => m.id === id)?.name ?? id;

/** Past this many, the facts line counts the languages instead of naming them. */
const MAX_NAMED_LANGUAGES = 4;

const languageNames = (m: SttModelInfo) =>
  m.languages?.map(voiceLanguageName).join(', ') ?? '';

/**
 * One discreet line of registry facts: size, precision, languages, licence,
 * and for a model that picks the language itself, that it does.
 */
const facts = (m: SttModelInfo) =>
  [
    m.sizeClass && t.sizeClass(m.sizeClass),
    m.quantization ?? (m.id.startsWith('hf-') ? null : t.fullPrecision),
    m.languages === null
      ? t.multilingual
      : m.languages.length > MAX_NAMED_LANGUAGES
        ? t.languagesCount(m.languages.length)
        : t.languagesOnly(languageNames(m)),
    t.license(m.license),
    !m.forcesLanguage && m.languages?.length !== 1 && t.detectsLanguage,
  ]
    .filter(Boolean)
    .join(' · ');

/** The facts line, with the language names as a tooltip when counted, and
 * the credit the licence requires on a line of its own. */
function Facts({model}: {model: SttModelInfo}) {
  const counted = (model.languages?.length ?? 0) > MAX_NAMED_LANGUAGES;
  return (
    <>
      <div
        className="model-row-facts muted small"
        title={counted ? languageNames(model) : undefined}>
        {facts(model)}
      </div>
      {model.attribution && (
        <div className="model-row-facts muted small">{model.attribution}</div>
      )}
    </>
  );
}

const size = (bytes: number) => formatBytes(bytes, 1);

/** Product names of the families: names, not translated. */
const FAMILY_NAMES: Record<SttFamily, string> = {
  whisper: 'Whisper',
  parakeet: 'Parakeet TDT',
  'qwen3-asr': 'Qwen3-ASR',
  voxtral: 'Voxtral',
  nemotron: 'Nemotron',
  cohere: 'Cohere Transcribe',
  granite: 'IBM Granite Speech',
  'canary-qwen': 'NVIDIA Canary-Qwen',
};

/**
 * The variants a family offers, those made for the interface's language
 * first, then those that speak it, then the rest, each in the registry's
 * order.
 */
const languageRank = (m: SttModelInfo) =>
  m.optimisedFor.includes(locale) ? 0 : m.languages === null || m.languages.includes(locale) ? 1 : 2;
const byLanguage = (variants: SttModelInfo[]): SttModelInfo[] =>
  variants
    .map((m, i) => ({m, i, r: languageRank(m)}))
    .sort((a, b) => a.r - b.r || a.i - b.i)
    .map((x) => x.m);

/** The models available to install, one group per family, in the registry's order. */
const families = (models: SttModelInfo[]): {family: SttFamily; variants: SttModelInfo[]}[] => {
  const groups: {family: SttFamily; variants: SttModelInfo[]}[] = [];
  for (const m of models) {
    const g = groups.find((x) => x.family === m.family);
    if (g) g.variants.push(m);
    else groups.push({family: m.family, variants: [m]});
  }
  return groups.map((g) => ({family: g.family, variants: byLanguage(g.variants)}));
};

/** One family available to install: its variants in a list, the first one picked. */
function FamilyRow({
  family,
  variants,
  install,
  installBusy,
  onInstall,
  onCancelInstall,
}: {
  family: SttFamily;
  variants: SttModelInfo[];
  install: SttInstall | null;
  installBusy: boolean;
  onInstall: (id: SttModelId) => void;
  onCancelInstall: () => void;
}) {
  const [picked, setPicked] = useState<SttModelId>(variants[0].id);
  // A download of one of its variants shows on that variant.
  const running = variants.find((v) => v.id === install?.model);
  const m = running ?? variants.find((v) => v.id === picked) ?? variants[0];
  const name = variants.length > 1 ? FAMILY_NAMES[family] : m.name;
  return (
    <li className="model-row model-row-available">
      <div className="model-row-main">
        <div className="model-row-name">
          <span className="model-row-title">{name}</span>
        </div>
        {variants.length > 1 && (
          <select
            className="setting-select"
            value={m.id}
            disabled={running !== undefined}
            onChange={(e) => setPicked(e.target.value as SttModelId)}
            aria-label={`${t.variant}: ${FAMILY_NAMES[family]}`}>
            {variants.map((v) => (
              <option key={v.id} value={v.id}>
                {v.name} · {size(v.bytes)}
              </option>
            ))}
          </select>
        )}
        <Facts model={m} />
      </div>
      <div className="model-row-install">
        <InstallArea
          name={m.name}
          bytes={m.bytes}
          install={install?.model === m.id ? install : null}
          otherRunning={installBusy && install?.model !== m.id}
          onInstall={() => onInstall(m.id)}
          onCancel={onCancelInstall}
        />
      </div>
    </li>
  );
}

function InstalledRow({
  model,
  onlyOne,
  locked,
  installBusy,
  selecting,
  onUse,
  onRemove,
}: {
  model: SttModelInfo;
  /** The only model installed: it cannot go. */
  onlyOne: boolean;
  /** A selection runs. */
  locked: boolean;
  /** The backend refuses removals while a download runs. */
  installBusy: boolean;
  selecting: boolean;
  onUse: () => void;
  onRemove: () => void;
}) {
  // The button stays focusable and shows why in its tooltip: a disabled
  // button would hide the reason from keyboard and pointer users alike.
  const removeReason = model.active ? t.removeActiveReason : onlyOne ? t.removeOnlyReason : null;
  const cannotRemove = removeReason !== null || locked || installBusy;
  return (
    <li className={model.active ? 'model-row is-active' : 'model-row'}>
      <div className="model-row-main">
        <div className="model-row-name">
          <span className="model-row-title">{model.name}</span>
          {model.active && (
            <span className="tag tag-accent">
              <Icon name="check" size={12} />
              {t.inUse}
            </span>
          )}
        </div>
        <Facts model={model} />
      </div>
      <div className="model-row-size muted small tabular">{size(model.bytes)}</div>
      <div className="row-actions">
        {!model.active && (
          <button
            type="button"
            className="button button-small"
            onClick={onUse}
            disabled={locked}
            aria-label={`${t.use}: ${model.name}`}>
            {selecting && <Spinner size={14} />}
            {t.use}
          </button>
        )}
        <button
          type="button"
          className="button button-ghost button-icon button-delete"
          onClick={() => {
            if (!cannotRemove) onRemove();
          }}
          aria-disabled={cannotRemove}
          aria-label={`${t.remove}: ${model.name}`}
          title={removeReason ?? t.remove}>
          <Icon name="trash" />
        </button>
      </div>
    </li>
  );
}

/**
 * The speech-to-text models: installed ones first, with the one in use
 * marked, then the others under a disclosure so that a long registry does
 * not push the installed ones out of sight.
 */
export function SttModels({
  models,
  install,
  installBusy,
  selecting,
  onInstall,
  onCancelInstall,
  onUse,
  onChanged,
}: {
  models: SttModelInfo[];
  install: SttInstall | null;
  /** A download of any kind runs: the backend takes one at a time. */
  installBusy: boolean;
  selecting: SttModelId | null;
  onInstall: (id: SttModelId) => void;
  onCancelInstall: () => void;
  onUse: (id: SttModelId) => void;
  onChanged: (models: SttModelInfo[]) => void;
}) {
  // The one in use first (`current.ts`), the others in the registry's order.
  const installed = ordered(
    models.filter((m) => m.installed),
    [['in-use', (m) => m.active]],
  );
  const available = models.filter((m) => !m.installed);
  // With a single model installed, show what can be installed.
  const [open, setOpen] = useState(installed.length < 2);
  const [removing, setRemoving] = useState<SttModelInfo | null>(null);
  const [removeBusy, setRemoveBusy] = useState(false);
  const [removeError, setRemoveError] = useState<string | null>(null);
  const id = useId();

  const remove = () => {
    if (!removing) return;
    setRemoveBusy(true);
    setRemoveError(null);
    removeSttModel(removing.id)
      .then((list) => {
        onChanged(list);
        setRemoving(null);
      })
      .catch((e) => setRemoveError(errorMessage(e)))
      .finally(() => setRemoveBusy(false));
  };

  return (
    <>
      <h3 id={`${id}-installed`} className="group-title">
        {t.installedTitle}
      </h3>
      <ul className="voice-list model-list" aria-labelledby={`${id}-installed`}>
        {installed.map((m) => (
          <InstalledRow
            key={m.id}
            model={m}
            onlyOne={installed.length === 1}
            locked={selecting !== null}
            installBusy={installBusy}
            selecting={selecting === m.id}
            onUse={() => onUse(m.id)}
            onRemove={() => {
              setRemoveError(null);
              setRemoving(m);
            }}
          />
        ))}
      </ul>

      {available.length > 0 && (
        <details
          className="model-more"
          open={open}
          onToggle={(e) => setOpen(e.currentTarget.open)}>
          <summary className="group-title">{t.availableTitle(available.length)}</summary>
          <ul className="voice-list model-list">
            {families(available).map((g) => (
              <FamilyRow
                key={g.family}
                family={g.family}
                variants={g.variants}
                install={install}
                installBusy={installBusy}
                onInstall={onInstall}
                onCancelInstall={onCancelInstall}
              />
            ))}
          </ul>
        </details>
      )}

      {removing && (
        <ConfirmModal
          title={t.removeTitle(removing.name)}
          confirmLabel={t.remove}
          danger
          working={removeBusy}
          error={removeError}
          onConfirm={remove}
          onCancel={() => setRemoving(null)}>
          {t.removeBody(size(removing.bytes))}
        </ConfirmModal>
      )}
    </>
  );
}
