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

import {useEffect, useId, useState} from 'react';
import {
  addPresetVoice,
  getModelDetails,
  listUserCatalogue,
  showSettingsSection,
  previewPresetVoice,
  removeModel,
  revealPath,
  type ModelDetails,
  type ModelId,
  type ModelInfo,
  type RuntimeInfo,
  type UserCatalogueEntry,
} from '../../lib/api';
import {currentFirst} from '../../lib/current';
import {supportNotes, supportTag} from '../../lib/support';
import {tooLargeLine} from '../../lib/tooLarge';
import {openInBrowser} from '../../lib/opener';
import {errorMessage, formatBytes} from '../../lib/format';
import {ConfirmModal} from '../../components/ConfirmModal';
import {DependencyLine, dependencyOf, downloadBytes, runtimeTag} from '../../components/RuntimesPanel';
import {Icon, Spinner} from '../../components/Icon';
import {languageName, locale, strings} from '../../i18n';
import {InstallArea, modelDescription, type InstallState} from '../newVoice/ModelPicker';

const t = strings.models;
const nv = strings.newVoice;

/**
 * The voice models, built-in and from the shipped manifests, with what the
 * picker of "New voice" shows (licence, install in place), the choice of the
 * one it proposes first, and for a manifest model its capabilities, where it
 * is installed, its ready-made voices, and its removal.
 */
export function TtsModels({
  models,
  currentId,
  assistantPreset,
  defaultId,
  saving,
  install,
  installBusy,
  onInstall,
  onCancelInstall,
  onDefault,
  onChanged,
  runtimes,
}: {
  models: ModelInfo[];
  /** The model of the assistant's voice (`currentModelId`): listed first. */
  currentId: ModelId | null;
  /** The ready-made voice the assistant speaks with, if it is one. */
  assistantPreset: {model: ModelId; preset: string} | null;
  /** What "New voice" preselects now. */
  defaultId: ModelId | null;
  /** The default being saved, if any. */
  saving: ModelId | null;
  /** The download in progress or failed, whoever started it. */
  install: (InstallState & {model: ModelId}) | null;
  installBusy: boolean;
  /** `languages`: for a model with one component per language, to add. */
  onInstall: (id: ModelId, languages?: string[]) => void;
  onCancelInstall: () => void;
  onDefault: (id: ModelId) => void;
  /** The list after a removal. */
  onChanged: (models: ModelInfo[]) => void;
  /**
   * The runtimes (`useRuntimes`): a model's install dependency on its line,
   * and what its runtime still downloads in its size.
   */
  runtimes: RuntimeInfo[] | null;
}) {
  const name = useId();
  const [removing, setRemoving] = useState<{model: ModelInfo; details: ModelDetails | null} | null>(
    null,
  );
  const [removeBusy, setRemoveBusy] = useState(false);
  const [removeError, setRemoveError] = useState<string | null>(null);

  const remove = () => {
    if (!removing) return;
    setRemoveBusy(true);
    setRemoveError(null);
    removeModel(removing.model.id)
      .then((list) => {
        onChanged(list);
        setRemoving(null);
      })
      .catch((e) => setRemoveError(errorMessage(e)))
      .finally(() => setRemoveBusy(false));
  };

  return (
    <>
      <ul className="voice-list model-list">
        {currentFirst(models, [
          ['in-use', (m) => m.id === currentId],
          ['default', (m) => m.id === defaultId],
        ]).map(({item: m, roles}) => (
          <li key={m.id} className={roles.includes('in-use') ? 'model-row model-row-tts is-active' : 'model-row model-row-tts'}>
            <div className="model-row-main">
              <div className="model-row-name">
                <span className="model-row-title">{m.name}</span>
                <span className="tags">
                  {roles.includes('in-use') && <span className="tag tag-accent">{t.inUse}</span>}
                  {m.installed ? (
                    <span className="tag">{t.installed}</span>
                  ) : (
                    <span className="tag">{nv.modelNotInstalled}</span>
                  )}
                  <span className="tag">
                    {m.clones ? t.clonesTag : t.noCloneTag}
                  </span>
                  {m.presetCount > 0 && <span className="tag">{t.presetsTag(m.presetCount)}</span>}
                  {m.voiceDesign && (
                    <span className="tag" title={m.voiceDesign.source}>
                      {m.voiceDesign.offered ? t.designsTag : t.designStatedTag}
                    </span>
                  )}
                  {runtimeTag(m.runtime) && (
                    <span className="tag" title={runtimeTag(m.runtime)?.title}>
                      {runtimeTag(m.runtime)?.label}
                    </span>
                  )}
                  {supportTag(m.support) && (
                    <span className="tag" title={supportTag(m.support)?.title}>
                      {supportTag(m.support)?.label}
                    </span>
                  )}
                  {m.userEntry && <span className="tag">{t.userEntryTag}</span>}
                  <span className="tag" title={m.license}>
                    {m.commercialUse ? t.commercialUse : nv.modelNonCommercial}
                  </span>
                </span>
              </div>
              <div className="model-row-facts muted small">
                {modelDescription(m)} · {t.license(m.license)}
              </div>
              {dependencyOf(runtimes, m.runtime) && (
                <DependencyLine
                  runtime={dependencyOf(runtimes, m.runtime)!}
                  className="model-row-facts muted small"
                />
              )}
              {m.tooLarge && (
                <div className="model-row-facts small" role="note">
                  {tooLargeLine(m.tooLarge)}
                </div>
              )}
              {supportNotes(m.support).map((note) => (
                <div key={note} className="model-row-facts small" role="note">
                  {note}
                </div>
              ))}
              <LanguageParts
                model={m}
                busy={installBusy}
                onAdd={(lang) => onInstall(m.id, [lang])}
                onInstallCloning={() => onInstall(m.id)}
              />
              {m.installed && m.clones && (
                <label className="checkbox model-default">
                  <input
                    type="radio"
                    name={name}
                    checked={defaultId === m.id}
                    disabled={saving !== null}
                    onChange={() => onDefault(m.id)}
                  />
                  <span>{t.defaultLabel}</span>
                  {saving === m.id && <Spinner size={14} />}
                </label>
              )}
              {m.removable && m.installed && (
                <ManifestDetails
                  model={m}
                  assistantPreset={assistantPreset?.model === m.id ? assistantPreset.preset : null}
                  onRemove={(details) => {
                    setRemoveError(null);
                    setRemoving({model: m, details});
                  }}
                />
              )}
            </div>
            {m.installed ? (
              <div className="model-row-size muted small tabular">
                {formatBytes(m.installBytes, 1)}
              </div>
            ) : (
              <div className="model-row-install">
                <InstallArea
                  name={m.name}
                  bytes={downloadBytes(
                    m.installBytes,
                    m.runtimeBytes,
                    runtimes?.find((r) => r.id === m.runtime),
                  )}
                  install={install?.model === m.id ? install : null}
                  otherRunning={installBusy && install?.model !== m.id}
                  onInstall={() => onInstall(m.id)}
                  onCancel={onCancelInstall}
                />
              </div>
            )}
          </li>
        ))}
      </ul>
      <InvalidUserEntries />
      {removing && (
        <ConfirmModal
          title={t.removeModelTitle(removing.model.name)}
          confirmLabel={t.remove}
          danger
          working={removeBusy}
          error={removeError}
          onConfirm={remove}
          onCancel={() => setRemoving(null)}>
          {t.removeModelBody(
            formatBytes(
              removing.details?.paths
                ? removing.details.paths.modelBytes + removing.details.paths.envBytes
                : removing.model.installBytes,
              1,
            ),
            0,
          )}
        </ConfirmModal>
      )}
    </>
  );
}

/** The user's catalogue entries that are not used, each with why (read
 * once, as the app read them at start). Nothing when all are valid. */
function InvalidUserEntries() {
  const [entries, setEntries] = useState<UserCatalogueEntry[]>([]);
  useEffect(() => {
    let live = true;
    listUserCatalogue()
      .then((list) => live && setEntries(list.filter((e) => !e.valid)))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);
  if (entries.length === 0) return null;
  return (
    <div className="model-user-entries">
      <h3 className="small">{t.userEntriesInvalidTitle}</h3>
      <p className="muted small">{t.userEntriesInvalidLead}</p>
      <ul className="voice-list model-list">
        {entries.map((e) => (
          <li key={e.id} className="model-row model-row-tts">
            <div className="model-row-main">
              <div className="model-row-name">
                <span className="model-row-title">{e.name ?? e.id}</span>
                <span className="tags">
                  <span className="tag">{t.userEntryInvalidTag}</span>
                </span>
              </div>
              <div className="model-row-facts muted small">{e.reason}</div>
            </div>
            <div className="model-row-install">
              <button type="button" className="btn btn-small" onClick={() => void revealPath(e.path)}>
                {strings.artifacts.reveal}
              </button>
            </div>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** Where a manifest model is, its ready-made voices, and its removal. Loaded
 * when opened (the sizes walk the folders). */
function ManifestDetails({
  model,
  assistantPreset,
  onRemove,
}: {
  model: ModelInfo;
  /** The preset the assistant speaks with: listed first, marked. */
  assistantPreset: string | null;
  onRemove: (details: ModelDetails | null) => void;
}) {
  const [details, setDetails] = useState<ModelDetails | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [added, setAdded] = useState<Set<string>>(new Set());

  const load = () => {
    if (details) return;
    getModelDetails(model.id)
      .then(setDetails)
      .catch((e) => setError(errorMessage(e)));
  };

  const act = (key: string, f: () => Promise<unknown>, after?: () => void) => {
    setBusy(key);
    setError(null);
    f()
      .then(() => after?.())
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setBusy(null));
  };

  return (
    <details className="model-more" onToggle={(e) => e.currentTarget.open && load()}>
      <summary className="small">{t.presetsTitle}…</summary>
      {details?.paths && (
        <div className="muted small">
          <div>
            {t.installedIn(details.paths.modelDir)}{' '}
            <button
              type="button"
              className="button button-ghost button-small"
              onClick={() => revealPath(details.paths!.modelDir).catch((e) => setError(errorMessage(e)))}>
              {t.reveal}
            </button>
          </div>
          <div>{t.envIn(details.paths.envDir)}</div>
          {details.facts.licence_notice && <div>{details.facts.licence_notice}</div>}
        </div>
      )}
      {details && details.facts.presets.length > 0 && (() => {
        // One line per voice: ▶ name · licence (credit as tooltip) · Add;
        // the interface's language first, the others folded.
        const all = currentFirst(details.facts.presets, [['assistant', (p) => p.id === assistantPreset]]);
        const lang = (locale as string).split('-')[0];
        const own = all.some(({item}) => item.language === lang);
        const row = ({item: p, roles}: (typeof all)[number]) => (
          <li key={p.id} className="preset-row">
            <button
              type="button"
              className="button button-ghost button-icon"
              aria-label={`${t.listen} ${p.name}`}
              title={`${t.listen} ${p.name}`}
              disabled={busy !== null}
              onClick={() => act(`l-${p.id}`, () => previewPresetVoice(model.id, p.id))}>
              {busy === `l-${p.id}` ? <Spinner size={12} /> : <Icon name="play" size={14} />}
            </button>
            <span className="preset-name" title={p.credit ?? p.name}>
              {p.name}
            </span>
            <span className="muted">{licenceShort(p.licence)}</span>
            {roles.length > 0 && <span className="tag tag-accent">{strings.voices.assistantVoice}</span>}
            <button
              type="button"
              className="button button-ghost button-small"
              disabled={busy !== null || added.has(p.id)}
              onClick={() =>
                act(
                  `a-${p.id}`,
                  () => addPresetVoice(model.id, p.id, null),
                  () => setAdded((s) => new Set(s).add(p.id)),
                )
              }>
              {added.has(p.id) ? t.added : t.addVoice}
            </button>
          </li>
        );
        const first = all.filter(({item}) => !own || item.language === lang);
        const rest = own ? all.filter(({item}) => item.language !== lang) : [];
        return (
          <>
            <ul className="model-presets small">{first.map(row)}</ul>
            {rest.length > 0 && (
              <details className="model-more">
                <summary className="small">{t.otherLanguages(rest.length)}</summary>
                <ul className="model-presets small">{rest.map(row)}</ul>
              </details>
            )}
          </>
        );
      })()}
      <button type="button" className="button button-small" onClick={() => onRemove(details)}>
        {t.remove}
      </button>
      {error && <p className="error small">{error}</p>}
    </details>
  );
}

const names = (codes: string[]) => codes.map((c) => languageName(c) ?? c).join(', ');

/**
 * A model with one component per language (Pocket TTS): the languages
 * installed, adding another (with its download), and whether cloning waits
 * for a Hugging Face token (its page, where the terms are accepted).
 */
function LanguageParts({
  model: m,
  busy,
  onAdd,
  onInstallCloning,
}: {
  model: ModelInfo;
  busy: boolean;
  onAdd: (language: string) => void;
  /** Installs what cloning needs (with the token set). */
  onInstallCloning: () => void;
}) {
  const [adding, setAdding] = useState('');
  const installed = m.languagesInstalled ?? [];
  const missing = m.languages.filter((l) => !installed.includes(l));
  // Installed without its cloning parts: why, and the way forward (from
  // the state the backend derives from the entry, never from the id).
  const c = m.cloning;
  const withoutCloning =
    m.installed &&
    c !== undefined &&
    (c.state === 'needs-token' ||
      c.state === 'needs-terms' ||
      (c.state === 'needs-install' && c.component === 'cloning'));
  if (installed.length === 0 && !withoutCloning) return null;
  return (
    <div className="model-row-facts small">
      {installed.length > 0 && (
        <div className="muted">{t.languagesInstalled(names(installed))}</div>
      )}
      {m.installed && missing.length > 0 && (
        <div className="row">
          <select
            value={adding}
            aria-label={t.addLanguage}
            disabled={busy}
            onChange={(e) => setAdding(e.target.value)}>
            <option value="">{t.addLanguage}</option>
            {missing.map((l) => (
              <option key={l} value={l}>
                {languageName(l) ?? l}
              </option>
            ))}
          </select>
          <button
            type="button"
            className="button button-small"
            disabled={busy || adding === ''}
            onClick={() => {
              onAdd(adding);
              setAdding('');
            }}>
            {t.addLanguageInstall}
          </button>
        </div>
      )}
      {withoutCloning && (
        <div className="row">
          <span className="muted">
            {c.state === 'needs-token'
              ? t.installedWithoutCloningToken
              : c.state === 'needs-terms'
                ? t.installedWithoutCloningTerms
                : t.installedWithoutCloning}
          </span>
          {c.state === 'needs-install' ? (
            <button type="button" className="button button-small" disabled={busy} onClick={onInstallCloning}>
              <Icon name="download" size={14} />
              {nv.modelInstallCloning(formatBytes(c.bytes, 1))}
            </button>
          ) : (
            <button
              type="button"
              className="button button-small"
              onClick={() => void showSettingsSection('huggingface').catch(console.error)}>
              <Icon name="settings" size={14} />
              {nv.modelEnterToken}
            </button>
          )}
          {m.gate && c.state !== 'needs-install' && (
            <a
              href={m.gate.url}
              onClick={(e) => {
                e.preventDefault();
                void openInBrowser(m.gate!.url).catch(console.error);
              }}>
              {t.gatePage}
            </a>
          )}
        </div>
      )}
    </div>
  );
}

/** A licence's short form for a line: "CC BY 4.0", "CC0", "—" when unknown. */
const licenceShort = (l: string | null | undefined): string =>
  !l ? '' : l === 'unknown' ? t.licenceUnknown : l.startsWith('CC0') ? 'CC0' : l.replace(/-/g, ' ');
