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

import {openInBrowser} from '../../lib/opener';
import {useEffect, useId, useState} from 'react';
import {
  clearProviderApiKey,
  listProviderModels,
  setActiveProvider,
  setProviderApiKey,
  testProviderConnection,
  unloadLlm,
  updateProvider,
  type AssistantProviders,
  type CliStatus,
  type ConnectionTest,
  type LlmProviderKind,
  type ProviderModel,
  type ProviderModelList,
  type ProviderSettings,
} from '../../lib/api';
import {ordered} from '../../lib/current';
import {approxSize, errorMessage, formatBytes, formatDateTime} from '../../lib/format';
import {ConfirmModal} from '../../components/ConfirmModal';
import {Icon, Spinner} from '../../components/Icon';
import {Notice} from '../../components/Notice';
import {strings} from '../../i18n';
import {effortName, missingFor, providerName} from './brain';
import {LLAMA_RUNTIME_BYTES, LlmModels, type LlmInstallState} from './LlmModels';
import type {Brain} from './useBrain';

const t = strings.brain;

const HOSTED: LlmProviderKind[] = [
  'anthropic',
  'openai',
  'google',
  'custom',
  'claude-cli',
  'codex-cli',
  'agy-cli',
  'opencode-cli',
];
const OTHER = '__other__';

/** The error reasons a model listing or a connection test can give, in words. */
const reasonText = (kind: string | null, fallback: string) =>
  kind !== null && kind in strings.chat.errors
    ? strings.chat.errors[kind as keyof typeof strings.chat.errors]
    : fallback;

/**
 * Settings changes all resolve with the whole providers state: one helper
 * applies it and keeps the error to show next to the control.
 */
function useProviderAction(onProviders: (p: AssistantProviders) => void) {
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const run = (what: string, action: () => Promise<AssistantProviders>) => {
    setBusy(what);
    setError(null);
    return action()
      .then((p) => {
        onProviders(p);
        return true;
      })
      .catch((e) => {
        setError(errorMessage(e));
        return false;
      })
      .finally(() => setBusy(null));
  };
  return {busy, error, setError, run};
}

/** A CLI provider's program: found, version, signed in; or what to do. */
export function CliStatusLine({status}: {status: CliStatus}) {
  const program = status.loginCommand.split(' ')[0];
  const [linkError, setLinkError] = useState<string | null>(null);
  const installUrl = program === 'codex' ? 'https://github.com/openai/codex#installation'
    : program === 'claude' ? 'https://github.com/anthropics/claude-code#installation' : null;
  const problem =
    status.problem === 'cli-not-found'
      ? t.cliNotFound(program)
      : status.problem === 'cli-too-old'
        ? t.cliTooOld(status.version ?? '?', status.minimumVersion, `${program} update`)
        : status.problem === 'cli-untested'
          ? t.cliUntested(
            status.version ?? '?',
            status.minimumVersion.replace(/\.\d+$/, '.x'),
            `${program} upgrade ${status.minimumVersion}`,
          )
        : status.problem === 'cli-not-logged-in'
          ? t.cliSignedOut(status.loginCommand)
          : null;
  return (
    <div className="stack">
      <p className="muted small">{t.cliHint}</p>
      {problem ? (
        <Notice tone="warning" title={t.cliTitle}>
          {problem}
          {status.problem === 'cli-not-found' && installUrl && (
            <p><a href={installUrl} onClick={event => {
              event.preventDefault();
              openInBrowser(installUrl).catch(() => setLinkError(installUrl));
            }}>{t.cliInstallGuide(program)}</a></p>
          )}
          {linkError && <p>{linkError}</p>}
        </Notice>
      ) : (
        <p className="brain-active small">
          <Icon name="check" size={14} />
          {status.path && status.version ? t.cliFound(status.path, status.version) : null}{' '}
          {status.account ? t.cliAccount(status.account) : t.cliAccountUnknown}
        </p>
      )}
    </div>
  );
}

/**
 * What leaves the machine with this provider, in full: information, with
 * nothing to tick (the provider is usable as soon as it is set up).
 */
export function PrivacyBlock({provider}: {provider: ProviderSettings}) {
  const id = useId();
  const {privacy} = provider;
  if (!privacy.leavesMachine) {
    return (
      <div className="privacy privacy-local">
        <Icon name="check" size={16} />
        <p>{t.privacyLocal}</p>
      </div>
    );
  }
  const where = privacy.destination ?? providerName(provider.kind);
  return (
    <div className="privacy" aria-labelledby={`${id}-title`} role="group">
      <h4 id={`${id}-title`} className="privacy-title">
        {t.privacyTitle(where)}
      </h4>
      <p>{t.privacyLead(where)}</p>
      <ul className="privacy-list">
        {privacy.sent.map((item) => (
          <li key={item}>{t.privacySent[item]}</li>
        ))}
      </ul>
      <p className="privacy-never-title">{t.privacyNeverTitle}</p>
      <ul className="privacy-list">
        {privacy.neverSent.map((item) => (
          <li key={item}>{(t.privacyNever as Record<string, string>)[item] ?? item}</li>
        ))}
      </ul>
      {privacy.delegatedAgent && <p>{t.privacyAgent[privacy.delegatedAgent]}</p>}
      {privacy.delegatedAgent && <p className="muted small">{t.privacyCliHistory}</p>}
      {privacy.termsNote === 'google-free-tier' && <p>{t.privacyGoogleFreeTier}</p>}
      <p className="muted small">{privacy.delegatedAgent ? t.privacyCliTerms : t.privacyTerms}</p>
    </div>
  );
}

/** The saved key, masked, with replace and remove; or the field to enter one. */
function ApiKeyBlock({
  provider,
  busy,
  onSave,
  onClear,
}: {
  provider: ProviderSettings;
  busy: boolean;
  onSave: (key: string) => Promise<boolean>;
  onClear: () => void;
}) {
  const id = useId();
  const [replacing, setReplacing] = useState(false);
  const [key, setKey] = useState('');
  const [confirmClear, setConfirmClear] = useState(false);
  const editing = !provider.apiKeySet || replacing;

  // Never keep a typed key around once it is saved or abandoned.
  useEffect(() => {
    setKey('');
    setReplacing(false);
  }, [provider.kind]);

  const save = () => {
    if (!key.trim()) return;
    void onSave(key).then((ok) => {
      if (ok) {
        setKey('');
        setReplacing(false);
      }
    });
  };

  return (
    <div className="field">
      <label htmlFor={`${id}-key`} className="field-label">
        {provider.kind === 'custom' ? t.apiKeyOptional : t.apiKey}
      </label>
      {provider.apiKeySet && !replacing ? (
        <div className="key-row">
          <span className="key-hint tabular">
            <Icon name="check" size={14} />
            {t.apiKeySaved(provider.apiKeyHint ?? '••••')}
          </span>
          <span className="spacer" />
          <button type="button" className="button button-small" onClick={() => setReplacing(true)}>
            {t.apiKeyReplace}
          </button>
          <button
            type="button"
            className="button button-small button-ghost"
            onClick={() => setConfirmClear(true)}
            disabled={busy}>
            {t.apiKeyClear}
          </button>
        </div>
      ) : null}
      {editing && (
        <form
          className="key-row"
          onSubmit={(e) => {
            e.preventDefault();
            save();
          }}>
          <input
            id={`${id}-key`}
            className="input"
            type="password"
            value={key}
            autoComplete="off"
            spellCheck={false}
            placeholder={t.apiKeyPlaceholder[provider.kind]}
            onChange={(e) => setKey(e.target.value)}
          />
          <button type="submit" className="button button-small" disabled={busy || !key.trim()}>
            {busy && <Spinner size={14} />}
            {strings.common.save}
          </button>
          {replacing && (
            <button
              type="button"
              className="button button-small button-ghost"
              onClick={() => {
                setKey('');
                setReplacing(false);
              }}>
              {strings.common.cancel}
            </button>
          )}
        </form>
      )}
      <p className="field-hint">{t.apiKeyHint}</p>
      {confirmClear && (
        <ConfirmModal
          title={t.apiKeyClearTitle}
          confirmLabel={t.apiKeyClear}
          danger
          onConfirm={() => {
            setConfirmClear(false);
            onClear();
          }}
          onCancel={() => setConfirmClear(false)}>
          {t.apiKeyClearBody}
        </ConfirmModal>
      )}
    </div>
  );
}

/** A model in a list: its name and version, and its note, else its id. */
export const modelText = (m: ProviderModel) => {
  const note = m.noteKey ? t.modelNotes[m.noteKey] : m.note;
  const name = m.displayName ?? m.id;
  return note ? `${name} — ${note}` : name;
};

/** Model (fetched list, suggestions, or any id typed) and effort. */
function ModelBlock({
  provider,
  busy,
  onModel,
  onEffort,
}: {
  provider: ProviderSettings;
  busy: boolean;
  onModel: (model: string) => void;
  onEffort: (effort: string | null) => void;
}) {
  const id = useId();
  const kind = provider.kind;
  const [list, setList] = useState<ProviderModelList | null>(null);
  const [fetching, setFetching] = useState(false);
  const [typing, setTyping] = useState<string | null>(null);

  const canFetch = provider.cli
    ? kind === 'claude-cli' || provider.cli.installed
    : kind === 'custom'
      ? provider.baseUrl !== null
      : provider.apiKeySet;
  const fetchList = (refresh: boolean) => {
    setFetching(true);
    listProviderModels(kind, refresh)
      .then(setList)
      .catch((e) =>
        setList({
          models: [],
          suggested: provider.suggestedModels,
          fetchedAt: null,
          fromCache: false,
          error: {kind: 'protocol', message: errorMessage(e)},
        }),
      )
      .finally(() => setFetching(false));
  };

  // The cached list when there is one; a key or URL change clears it.
  useEffect(() => {
    setList(null);
    setTyping(null);
    if (canFetch) fetchList(false);
    // fetchList only reads what these name.
  }, [kind, canFetch, provider.apiKeyHint, provider.baseUrl]);

  const fetched = list?.models ?? [];
  const offered = fetched.length > 0 ? fetched : (list?.suggested ?? provider.suggestedModels);
  const options: ProviderModel[] =
    provider.model && !offered.some((m) => m.id === provider.model)
      ? [{id: provider.model, displayName: provider.modelName, contextTokens: null, efforts: null, note: null, noteKey: null}, ...offered]
      : offered;
  const showTyping = typing !== null || options.length === 0;

  const applyTyped = () => {
    const v = (typing ?? '').trim();
    if (v && v !== provider.model) onModel(v);
    setTyping(null);
  };

  const effort = provider.effortOptions;
  return (
    <>
      <div className="field">
        <label htmlFor={`${id}-model`} className="field-label">
          {t.model}
        </label>
        {!showTyping ? (
          <div className="key-row">
            <select
              id={`${id}-model`}
              value={provider.model}
              disabled={busy}
              onChange={(e) => {
                if (e.target.value === OTHER) setTyping(provider.model);
                else onModel(e.target.value);
              }}>
              {!provider.model && (
                <option value="" disabled>
                  {t.modelChoose}
                </option>
              )}
              {ordered(options, [['in-use', (m) => m.id === provider.model]]).map((m) => (
                <option key={m.id} value={m.id} title={m.id}>
                  {modelText(m)}
                </option>
              ))}
              <option value={OTHER}>{t.modelOther}</option>
            </select>
            <button
              type="button"
              className="button button-ghost button-icon"
              onClick={() => fetchList(true)}
              disabled={!canFetch || fetching}
              aria-label={t.modelRefresh}
              title={t.modelRefresh}>
              {fetching ? <Spinner size={16} /> : <Icon name="refresh" />}
            </button>
          </div>
        ) : (
          <form
            className="key-row"
            onSubmit={(e) => {
              e.preventDefault();
              applyTyped();
            }}>
            <input
              id={`${id}-model`}
              className="input"
              value={typing ?? provider.model}
              spellCheck={false}
              autoComplete="off"
              placeholder={t.modelPlaceholder}
              onChange={(e) => setTyping(e.target.value)}
            />
            <button type="submit" className="button button-small" disabled={busy}>
              {t.apply}
            </button>
            {options.length > 0 && (
              <button
                type="button"
                className="button button-small button-ghost"
                onClick={() => setTyping(null)}>
                {t.modelBackToList}
              </button>
            )}
          </form>
        )}
        <p className="field-hint">
          {kind === 'claude-cli'
            ? t.modelListCliAliases
            : list?.error
            ? t.modelListError(reasonText(list.error.kind, list.error.message))
            : list?.fetchedAt
              ? t.modelListFetched(fetched.length, formatDateTime(list.fetchedAt))
              : canFetch
                ? t.modelListSuggested
                : kind === 'custom'
                  ? t.modelListNeedsUrl
                  : t.modelListNeedsKey}
        </p>
      </div>

      {effort.source !== 'not-applicable' && effort.levels.length > 0 && (
        <div className="field">
          <label htmlFor={`${id}-effort`} className="field-label">
            {t.effort}{' '}
            {effort.source === 'unverified' && (
              <span className="tag" title={t.effortUnverifiedHint}>
                {t.effortUnverified}
              </span>
            )}
          </label>
          <select
            id={`${id}-effort`}
            value={provider.effort ?? ''}
            disabled={busy}
            title={effort.parameter ?? undefined}
            onChange={(e) => onEffort(e.target.value === '' ? null : e.target.value)}>
            <option value="">
              {effort.default ? t.effortDefault(effortName(kind, effort.default)) : t.effortDefaultUnknown}
            </option>
            {effort.levels.map((level) => (
              <option key={level} value={level}>
                {effortName(kind, level)}
              </option>
            ))}
          </select>
          <p className="field-hint">
            {effort.source === 'unverified' ? t.effortUnverifiedHint : t.effortHint}
          </p>
        </div>
      )}
    </>
  );
}

/** The base URL of an OpenAI-compatible endpoint. */
function BaseUrlBlock({
  provider,
  busy,
  onSave,
}: {
  provider: ProviderSettings;
  busy: boolean;
  onSave: (url: string) => void;
}) {
  const id = useId();
  const [url, setUrl] = useState(provider.baseUrl ?? '');
  useEffect(() => setUrl(provider.baseUrl ?? ''), [provider.baseUrl]);
  return (
    <form
      className="field"
      onSubmit={(e) => {
        e.preventDefault();
        if (url.trim()) onSave(url.trim());
      }}>
      <label htmlFor={`${id}-url`} className="field-label">
        {t.baseUrl}
      </label>
      <div className="key-row">
        <input
          id={`${id}-url`}
          className="input"
          type="url"
          value={url}
          spellCheck={false}
          autoComplete="off"
          placeholder="https://example.com/v1"
          onChange={(e) => setUrl(e.target.value)}
        />
        <button
          type="submit"
          className="button button-small"
          disabled={busy || !url.trim() || url.trim() === provider.baseUrl}>
          {strings.common.save}
        </button>
      </div>
      <p className="field-hint">{t.baseUrlHint}</p>
    </form>
  );
}

function ConnectionTestBlock({kind, disabled}: {kind: LlmProviderKind; disabled: boolean}) {
  const [testing, setTesting] = useState(false);
  const [result, setResult] = useState<ConnectionTest | null>(null);
  useEffect(() => setResult(null), [kind]);
  const test = () => {
    setTesting(true);
    setResult(null);
    testProviderConnection(kind)
      .then(setResult)
      .catch((e) =>
        setResult({ok: false, message: errorMessage(e), errorKind: null, latencyMs: null, modelCount: null}),
      )
      .finally(() => setTesting(false));
  };
  return (
    <div className="stack">
      <div>
        <button type="button" className="button button-small" onClick={test} disabled={disabled || testing}>
          {testing && <Spinner size={14} />}
          {t.test}
        </button>
      </div>
      {result && (
        <Notice tone={result.ok ? 'success' : 'error'} title={result.ok ? t.testOk : t.testFailed}>
          {result.ok
            ? t.testOkBody(result.modelCount, result.latencyMs)
            : reasonText(result.errorKind, result.message)}
          {!result.ok && result.errorKind !== null && (
            <div className="muted small">{result.message}</div>
          )}
        </Notice>
      )}
    </div>
  );
}

/** Why "Use" is unavailable, in words. */
const missingText = (m: ReturnType<typeof missingFor>) => (m === null ? null : t.missing[m]);

/**
 * Where the assistant thinks: a local model or a hosted one, with
 * everything each needs. The choice is applied with an explicit "Use";
 * what a hosted provider receives is shown, with nothing to accept.
 */
export function BrainSetup({brain, install}: {brain: Brain; install: LlmInstallState}) {
  const {providers, llmModels, runtime} = brain;
  const id = useId();
  const [side, setSide] = useState<'local' | 'hosted'>(
    providers && providers.active !== 'local' ? 'hosted' : 'local',
  );
  const [hostedKind, setHostedKind] = useState<LlmProviderKind>(
    providers && providers.active !== 'local' ? providers.active : 'anthropic',
  );
  const action = useProviderAction(brain.setProviders);
  const [unloading, setUnloading] = useState(false);

  if (!providers) return null;
  const local = providers.providers.find((p) => p.kind === 'local');
  const hosted = providers.providers.find((p) => p.kind === hostedKind);
  const shownKind: LlmProviderKind = side === 'local' ? 'local' : hostedKind;
  const shown = side === 'local' ? local : hosted;
  if (!local || !hosted || !shown) return null;
  const missing = missingFor(shown, llmModels, runtime);
  const isActive = providers.active === shownKind;
  const busy = action.busy !== null;

  const activate = () => void action.run('activate', () => setActiveProvider(shownKind));

  const patch = (p: Parameters<typeof updateProvider>[1]) =>
    void action.run('update', async () => {
      const next = await updateProvider(shownKind, p);
      // A level the new model does not take would make every turn fail.
      const s = next.providers.find((x) => x.kind === shownKind);
      if (s?.effort != null && !s.effortOptions.levels.includes(s.effort)) {
        return updateProvider(shownKind, {effort: null});
      }
      return next;
    });

  return (
    <div className="brain">
      <fieldset className="mode-switch brain-switch">
        <legend className="visually-hidden">{t.providerSection}</legend>
        {(['local', 'hosted'] as const).map((s) => (
          <label key={s} className="mode-option">
            <input
              type="radio"
              name={`${id}-side`}
              checked={side === s}
              onChange={() => {
                setSide(s);
                action.setError(null);
              }}
            />
            <span className="mode-name">
              {s === 'local' ? t.sideLocal : t.sideHosted}{' '}
              {(s === 'local') === (providers.active === 'local') && (
                <span className="tag tag-accent">{strings.models.inUse}</span>
              )}
            </span>
            <span className="mode-hint">{s === 'local' ? t.sideLocalHint : t.sideHostedHint}</span>
          </label>
        ))}
      </fieldset>

      {action.error && (
        <Notice tone="error" title={strings.models.actionError}>
          {action.error}
        </Notice>
      )}

      {side === 'local' ? (
        <div className="brain-panel">
          {runtime && !runtime.supported ? (
            <Notice tone="warning" title={t.unsupportedTitle}>
              {t.unsupportedBody}
            </Notice>
          ) : (
            <>
              <div className="brain-note">
                <p>{t.localMemory}</p>
                <p>{t.localSpeed}</p>
              </div>
              <LlmModels models={llmModels} install={install} onChanged={brain.setLlmModels} />
              <p className="muted small">
                {runtime?.installed
                  ? t.runtimeInstalled(runtime.build ?? '?', runtime.bytes ? formatBytes(runtime.bytes, 1) : '?')
                  : t.runtimeMissing(approxSize(LLAMA_RUNTIME_BYTES))}
                {runtime?.running && (
                  <>
                    {' '}
                    <button
                      type="button"
                      className="button button-small button-ghost"
                      disabled={unloading}
                      onClick={() => {
                        setUnloading(true);
                        unloadLlm()
                          .catch((e) => action.setError(errorMessage(e)))
                          .finally(() => {
                            setUnloading(false);
                            void brain.reloadLocal();
                          });
                      }}>
                      {unloading && <Spinner size={14} />}
                      {t.unload}
                    </button>
                  </>
                )}
              </p>
              {local.effortOptions.source !== 'not-applicable' && (
                <div className="field">
                  <label htmlFor={`${id}-thinking`} className="field-label">
                    {t.thinking}
                  </label>
                  <select
                    id={`${id}-thinking`}
                    value={local.effort ?? local.effortOptions.default ?? 'off'}
                    disabled={busy}
                    onChange={(e) => patch({effort: e.target.value})}>
                    {local.effortOptions.levels.map((level) => (
                      <option key={level} value={level}>
                        {level === 'on' ? t.thinkingOnHint : level === 'off' ? t.thinkingOffHint : level}
                      </option>
                    ))}
                  </select>
                </div>
              )}
            </>
          )}
        </div>
      ) : (
        <div className="brain-panel">
          <div className="segmented" role="radiogroup" aria-label={t.providerLabel}>
            {HOSTED.map((k) => (
              <button
                key={k}
                type="button"
                role="radio"
                aria-checked={hostedKind === k}
                className={hostedKind === k ? 'segment is-selected' : 'segment'}
                onClick={() => {
                  setHostedKind(k);
                  action.setError(null);
                }}>
                {providerName(k)}
                {providers.active === k && <Icon name="check" size={14} />}
              </button>
            ))}
          </div>
          {hostedKind === 'custom' && (
            <BaseUrlBlock provider={hosted} busy={busy} onSave={(url) => patch({baseUrl: url})} />
          )}
          {hosted.cli ? (
            <CliStatusLine status={hosted.cli} />
          ) : (
            <ApiKeyBlock
              provider={hosted}
              busy={action.busy === 'key'}
              onSave={(key) => action.run('key', () => setProviderApiKey(hostedKind, key))}
              onClear={() => void action.run('key', () => clearProviderApiKey(hostedKind))}
            />
          )}
          <ConnectionTestBlock
            kind={hostedKind}
            disabled={hosted.cli ? false : hostedKind === 'custom' ? hosted.baseUrl === null : !hosted.apiKeySet}
          />
          <ModelBlock
            provider={hosted}
            busy={busy}
            onModel={(model) => patch({model})}
            onEffort={(effort) => patch({effort})}
          />
          <PrivacyBlock provider={hosted} />
        </div>
      )}

      <div className="brain-use">
        {isActive ? (
          <p className={missing ? 'field-error' : 'brain-active'}>
            {!missing && <Icon name="check" size={16} />}
            {missing ? t.activeButMissing(missingText(missing) ?? '') : t.isActive(providerName(shownKind))}
          </p>
        ) : (
          <>
            <button
              type="button"
              className="button button-primary"
              onClick={activate}
              disabled={missing !== null || busy}>
              {action.busy === 'activate' && <Spinner size={16} />}
              {t.use(providerName(shownKind))}
            </button>
            {missing && <span className="muted small">{missingText(missing)}</span>}
          </>
        )}
      </div>
    </div>
  );
}
