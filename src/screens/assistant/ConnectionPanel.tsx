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

import {useCallback, useEffect, useId, useRef, useState} from 'react';
import {
  getLocalApiStatus,
  onLocalApiStatus,
  regenerateLocalApiToken,
  setLocalApiEnabled,
  setLocalApiPort,
  type LocalApiStatus,
} from '../../lib/api';
import {errorMessage} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';
import {ConfirmModal} from '../../components/ConfirmModal';
import {CopyButton} from '../../components/CopyButton';
import {Icon, Spinner} from '../../components/Icon';
import {Notice} from '../../components/Notice';
import {strings} from '../../i18n';

const t = strings.assistant;

const MASK = '•'.repeat(24);

/** The secret replaced by dots, for showing a text that contains it. */
const masked = (text: string, token: string) => text.split(token).join(MASK);

const parsePort = (s: string): number | null => {
  if (!/^\d{1,5}$/.test(s.trim())) return null;
  const n = Number(s.trim());
  return n >= 1024 && n <= 65535 ? n : null;
};

/** A block of code to paste elsewhere, with a copy button. */
function CodeBlock({
  label,
  text,
  shown,
  copyLabel,
}: {
  label: string;
  text: string;
  /** What is displayed; `text` (with the secret) is what is copied. */
  shown: string;
  copyLabel: string;
}) {
  return (
    <div className="code-block">
      <div className="code-block-head">
        <span className="field-label">{label}</span>
        <CopyButton
          text={text}
          label={copyLabel}
          copiedLabel={t.copied}
          failedLabel={t.copyFailed}
        />
      </div>
      <pre tabIndex={0}>
        <code>{shown}</code>
      </pre>
    </div>
  );
}

/**
 * The local API's switch, state, port and credentials, live through
 * `local-api://status`.
 */
export function ConnectionPanel({active}: {active: boolean}) {
  const [status, setStatus] = useState<LocalApiStatus | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [toggling, setToggling] = useState(false);
  const [portText, setPortText] = useState('');
  const [portError, setPortError] = useState<string | null>(null);
  const [applying, setApplying] = useState(false);
  const [revealed, setRevealed] = useState(false);
  const [confirmRegenerate, setConfirmRegenerate] = useState(false);
  const [regenerating, setRegenerating] = useState(false);
  const [regenerateError, setRegenerateError] = useState<string | null>(null);
  const id = useId();

  /** The port last saved, which the field follows unless it is being edited. */
  const savedPort = useRef<number | null>(null);
  const apply = useCallback((s: LocalApiStatus) => {
    const before = savedPort.current;
    savedPort.current = s.port;
    setPortText((text) => (before === null || text === String(before) ? String(s.port) : text));
    setStatus(s);
  }, []);

  useEffect(() => {
    if (!active) return;
    let cancelled = false;
    getLocalApiStatus()
      .then((s) => {
        if (cancelled) return;
        setLoadError(null);
        apply(s);
      })
      .catch((e) => {
        if (!cancelled) setLoadError(errorMessage(e));
      });
    return () => {
      cancelled = true;
    };
  }, [active, apply]);

  useBackendEvent(onLocalApiStatus, apply);

  // The secret is hidden again whenever the screen is left.
  useEffect(() => {
    if (!active) setRevealed(false);
  }, [active]);

  if (!status) {
    return loadError ? (
      <Notice tone="error" title={t.statusLoadError}>
        {loadError}
      </Notice>
    ) : (
      <div className="artifacts-loading" role="status">
        <Spinner />
        <span>{strings.app.loading}</span>
      </div>
    );
  }

  const toggle = () => {
    setToggling(true);
    setActionError(null);
    setLocalApiEnabled(!status.enabled)
      .then(apply)
      .catch((e) => setActionError(errorMessage(e)))
      .finally(() => setToggling(false));
  };

  const port = parsePort(portText);
  const portChanged = port !== null && port !== status.port;
  const applyPort = () => {
    if (port === null) {
      setPortError(t.portInvalid);
      return;
    }
    setApplying(true);
    setPortError(null);
    setActionError(null);
    setLocalApiPort(port)
      .then((s) => {
        setPortText(String(s.port));
        apply(s);
      })
      .catch((e) => setPortError(errorMessage(e)))
      .finally(() => setApplying(false));
  };

  const regenerate = () => {
    setRegenerating(true);
    setRegenerateError(null);
    regenerateLocalApiToken()
      .then((s) => {
        apply(s);
        setConfirmRegenerate(false);
      })
      .catch((e) => setRegenerateError(errorMessage(e)))
      .finally(() => setRegenerating(false));
  };

  const {token} = status;
  const command =
    token === null
      ? null
      : `claude mcp add --transport http clone-studio ${status.url} --header "Authorization: Bearer ${token}"`;
  const show = (text: string) => (token === null || revealed ? text : masked(text, token));

  return (
    <div className="api-panel">
      <div className="api-switch-row">
        <button
          type="button"
          role="switch"
          aria-checked={status.enabled}
          aria-labelledby={`${id}-switch`}
          className="switch"
          onClick={toggle}
          disabled={toggling}>
          <span className="switch-thumb" />
        </button>
        <span id={`${id}-switch`} className="api-switch-label">
          {t.switchLabel}
        </span>
        {toggling && <Spinner size={16} />}
      </div>

      <div className="api-status" role="status">
        {!status.enabled ? (
          <span className="muted">{t.statusOff}</span>
        ) : status.running ? (
          <span className="api-running">
            <span className="api-dot" aria-hidden="true" />
            <span>{t.statusRunning}</span>{' '}
            <code className="api-url">{status.url}</code>
          </span>
        ) : null}
      </div>
      {status.enabled && !status.running && (
        <Notice tone="error" title={t.statusErrorTitle}>
          {status.error}
          {status.error && ' '}
          {t.statusErrorHint}
        </Notice>
      )}
      {actionError && (
        <Notice tone="error" title={t.actionError}>
          {actionError}
        </Notice>
      )}

      <div className="field">
        <label htmlFor={`${id}-port`}>{t.portLabel}</label>
        <div className="api-port-row">
          <input
            id={`${id}-port`}
            className="input api-port"
            inputMode="numeric"
            autoComplete="off"
            value={portText}
            aria-invalid={portError !== null || (portText !== '' && port === null)}
            aria-describedby={`${id}-port-hint`}
            onChange={(e) => {
              setPortText(e.target.value);
              setPortError(null);
            }}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && portChanged) applyPort();
            }}
          />
          <button
            type="button"
            className="button"
            onClick={applyPort}
            disabled={!portChanged || applying}>
            {applying && <Spinner size={16} />}
            {t.portApply}
          </button>
        </div>
        {portError || (portText !== '' && port === null) ? (
          <span className="field-error" role="alert">
            {portError ?? t.portInvalid}
          </span>
        ) : null}
        <p id={`${id}-port-hint`} className="field-hint">
          {t.portHint}
        </p>
      </div>

      {status.running && token !== null && (
        <>
          <div className="field">
            <span className="field-label">{t.tokenLabel}</span>
            <div className="api-token-row">
              <code className="api-token">
                {revealed ? token : MASK}
              </code>
              <div className="row-actions">
                <button
                  type="button"
                  className="button button-ghost button-icon"
                  onClick={() => setRevealed((r) => !r)}
                  aria-pressed={revealed}
                  aria-label={revealed ? t.tokenHide : t.tokenShow}
                  title={revealed ? t.tokenHide : t.tokenShow}>
                  <Icon name={revealed ? 'eyeOff' : 'eye'} />
                </button>
                <CopyButton
                  text={token}
                  label={t.tokenCopy}
                  copiedLabel={t.copied}
                  failedLabel={t.copyFailed}
                />
              </div>
              <button
                type="button"
                className="button button-small"
                onClick={() => {
                  setRegenerateError(null);
                  setConfirmRegenerate(true);
                }}>
                <Icon name="refresh" size={16} />
                {t.regenerate}
              </button>
            </div>
            <p className="field-hint">{t.tokenHint}</p>
          </div>

          {status.mcpConfig !== null && (
            <CodeBlock
              label={t.configLabel}
              text={status.mcpConfig}
              shown={show(status.mcpConfig)}
              copyLabel={t.configCopy}
            />
          )}
          <p className="field-hint api-config-hint">{t.configHint}</p>
          {command !== null && (
            <CodeBlock
              label={t.commandLabel}
              text={command}
              shown={show(command)}
              copyLabel={t.commandCopy}
            />
          )}
        </>
      )}

      {confirmRegenerate && (
        <ConfirmModal
          title={t.regenerateTitle}
          confirmLabel={t.regenerateConfirm}
          danger
          working={regenerating}
          error={regenerateError}
          onConfirm={regenerate}
          onCancel={() => setConfirmRegenerate(false)}>
          {t.regenerateBody}
        </ConfirmModal>
      )}
    </div>
  );
}
