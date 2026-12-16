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

import {useCallback, useEffect, useRef, useState} from 'react';
import {
  listArtifacts,
  revealPath,
  type Artifact,
  type ArtifactKind,
  type Artifacts,
} from '../lib/api';
import {errorMessage, formatBytes} from '../lib/format';
import {BACKEND_NAMES} from '../lib/support';
import {CopyButton} from '../components/CopyButton';
import {Icon, Spinner} from '../components/Icon';
import {Notice} from '../components/Notice';
import {Screen} from '../components/Screen';
import {strings} from '../i18n';

const t = strings.artifacts;

const KIND_ORDER: ArtifactKind[] = ['model', 'runtime', 'user-data', 'cache'];

/** Same precision as the model picker's install sizes. */
const size = (bytes: number) => formatBytes(bytes, 1);

/** What the size column says: a size, or why there is none. */
function sizeLabel(a: Artifact): {text: string; quiet: boolean} {
  if (a.bytes === null || (a.bytes === 0 && a.installed)) {
    return {text: a.installed ? t.empty : t.notInstalled, quiet: true};
  }
  if (!a.installed) return {text: t.incomplete(size(a.bytes)), quiet: true};
  return {text: size(a.bytes), quiet: false};
}

/** Icon buttons to reveal a path and copy it. */
function PathActions({
  path,
  label,
  canReveal,
  onRevealError,
}: {
  path: string;
  /** What the path is, for the buttons' accessible names. */
  label: string;
  canReveal: boolean;
  onRevealError: (message: string) => void;
}) {
  return (
    <div className="row-actions">
      <button
        type="button"
        className="button button-ghost button-icon"
        onClick={() => revealPath(path).catch((e) => onRevealError(errorMessage(e)))}
        disabled={!canReveal}
        aria-label={`${t.reveal}: ${label}`}
        title={t.reveal}>
        <Icon name="folder" />
      </button>
      <CopyButton
        text={path}
        label={`${t.copy}: ${label}`}
        copiedLabel={t.copied}
        failedLabel={t.copyFailed}
      />
    </div>
  );
}

function ArtifactRow({
  artifact,
  onRevealError,
}: {
  artifact: Artifact;
  onRevealError: (message: string) => void;
}) {
  const name = t.names[artifact.id];
  const {text, quiet} = sizeLabel(artifact);
  return (
    <li className="artifact-item">
      <div className="artifact-main">
        <div className="artifact-name">{name}</div>
        {/* Wraps anywhere rather than truncating: the whole path stays
            readable and selectable. */}
        <div className="artifact-path" title={artifact.path}>
          {artifact.path}
        </div>
        {artifact.sources !== undefined && <div className="artifact-path">{t.sources(artifact.sources)}</div>}
        {artifact.overCap && <div className="artifact-path">{t.overCap}</div>}
        {artifact.build && (
          <div className="artifact-path">
            {artifact.build.backend === 'cpu'
              ? t.buildCpu
              : t.build(BACKEND_NAMES[artifact.build.backend] ?? artifact.build.backend)}
            {artifact.build.untested && ` · ${t.buildUntested}`}
          </div>
        )}
      </div>
      <div className={quiet ? 'artifact-size muted' : 'artifact-size'}>{text}</div>
      <PathActions
        path={artifact.path}
        label={name}
        canReveal={artifact.bytes !== null}
        onRevealError={onRevealError}
      />
    </li>
  );
}

/**
 * Everything the app keeps on disk, grouped by kind, with sizes and the data
 * folder. Measured again each time the screen is shown, since generating
 * audio or installing a model changes it.
 */
export function ArtifactsScreen({active}: {active: boolean}) {
  const [data, setData] = useState<Artifacts | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [revealError, setRevealError] = useState<string | null>(null);
  /** Only the latest request may update the screen. */
  const requestId = useRef(0);

  const load = useCallback(() => {
    const id = ++requestId.current;
    setLoading(true);
    setError(null);
    setRevealError(null);
    listArtifacts()
      .then((a) => {
        if (id === requestId.current) setData(a);
      })
      .catch((e) => {
        if (id === requestId.current) setError(errorMessage(e));
      })
      .finally(() => {
        if (id === requestId.current) setLoading(false);
      });
  }, []);

  useEffect(() => {
    if (active) load();
  }, [active, load]);

  const refreshButton = (
    <button type="button" className="button" onClick={load} disabled={loading}>
      {loading ? <Spinner size={16} /> : <Icon name="refresh" />}
      {t.refresh}
    </button>
  );

  return (
    <Screen title={t.title} lead={t.lead}>
      {error && (
        <Notice tone="error" title={t.loadErrorTitle}>
          {error}
        </Notice>
      )}
      {revealError && (
        <Notice tone="error" title={t.revealErrorTitle}>
          {revealError}
        </Notice>
      )}

      {!data ? (
        loading ? (
          <div className="artifacts-loading" role="status">
            <Spinner size={24} />
            <span>{t.measuring}</span>
          </div>
        ) : (
          <div className="list-toolbar">{refreshButton}</div>
        )
      ) : (
        <div className="artifacts" aria-busy={loading}>
          <div className="artifacts-summary">
            <div className="artifact-main">
              <div className="field-label">{t.dataDir}</div>
              <div className="artifact-path" title={data.dataDir}>
                {data.dataDir}
              </div>
            </div>
            <PathActions
              path={data.dataDir}
              label={t.dataDir}
              canReveal
              onRevealError={setRevealError}
            />
          </div>

          <div className="artifacts-total">
            <div>
              <div className="field-label">{t.total}</div>
              <div className="artifacts-total-value tabular">
                {loading ? t.measuring : size(data.totalBytes)}
              </div>
            </div>
            {refreshButton}
          </div>

          {KIND_ORDER.map((kind) => {
            const items = data.items.filter((a) => a.kind === kind);
            if (items.length === 0) return null;
            const subtotal = items.reduce((sum, a) => sum + (a.bytes ?? 0), 0);
            return (
              <section key={kind} className="artifact-group" aria-label={t.kinds[kind]}>
                <h2 className="artifact-group-title">
                  <span>{t.kinds[kind]}</span>
                  <span className="muted tabular">{size(subtotal)}</span>
                </h2>
                <ul className="voice-list">
                  {items.map((a) => (
                    <ArtifactRow key={a.id} artifact={a} onRevealError={setRevealError} />
                  ))}
                </ul>
              </section>
            );
          })}

          <p className="muted small">{t.totalNote}</p>
        </div>
      )}
    </Screen>
  );
}
