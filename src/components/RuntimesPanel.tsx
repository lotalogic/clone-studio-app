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

import {useCallback, useEffect, useState} from 'react';
import {
  listModels,
  listRuntimes,
  onRuntimeProgress,
  onRuntimesChanged,
  onVoiceModelsChanged,
  setAudiocppBuild,
  type AudiocppBuilds,
  type RuntimeId,
  type RuntimeInfo,
} from '../lib/api';
import {ordered} from '../lib/current';
import {errorMessage, formatBytes, formatPercent} from '../lib/format';
import {useBackendEvent} from '../lib/hooks';
import {BACKEND_NAMES} from '../lib/support';
import {strings} from '../i18n';
import {Spinner} from './Icon';

const t = strings.runtimes;

/** A backend as it is written (`cpu`: the processor, translated). */
export const backendName = (b: string) => (b === 'cpu' ? t.processor : (BACKEND_NAMES[b] ?? b));

/** Product names, not translated; ZONOS3-Mini's server is named by what it is. */
const TAGS: Record<RuntimeId, string> = {
  audiocpp: 'audio.cpp',
  'zonos-server': t.zonosTag,
  'chatterbox-cpp': 'chatterbox.cpp',
  python: 'Python',
  'transcribe-cpp': 'transcribe.cpp',
  'llama-cpp': 'llama.cpp',
};

/** The engine a voice model runs in, as a tag of the model lists. */
export const runtimeTag = (id: RuntimeId | undefined) =>
  id ? {label: TAGS[id], title: t.tagTitle(TAGS[id])} : null;

/**
 * The shared runtimes, kept current: listed once, then followed through
 * `runtimes://changed` (an install started, ended or failed) and
 * `runtime://progress` (its bytes). Model names come from the voice
 * model list, followed too.
 */
export function useRuntimes() {
  const [runtimes, setRuntimes] = useState<RuntimeInfo[] | null>(null);
  const [names, setNames] = useState<Record<string, string>>({});
  const reload = useCallback(() => {
    listRuntimes()
      .then(setRuntimes)
      .catch((e) => console.error('listRuntimes failed', e));
  }, []);
  useEffect(() => {
    reload();
    listModels()
      .then((list) => setNames(Object.fromEntries(list.map((m) => [m.id, m.name]))))
      .catch((e) => console.error('listModels failed', e));
  }, [reload]);
  useBackendEvent(onRuntimesChanged, setRuntimes);
  useBackendEvent(onVoiceModelsChanged, (list) => {
    setNames(Object.fromEntries(list.map((m) => [m.id, m.name])));
    // A model's install may have put a runtime in place.
    reload();
  });
  useBackendEvent(onRuntimeProgress, (p) =>
    setRuntimes(
      (prev) =>
        prev?.map((r) =>
          r.id === p.runtime
            ? {...r, state: 'installing', downloadedBytes: p.downloadedBytes, totalBytes: p.totalBytes, error: undefined}
            : r,
        ) ?? prev,
    ),
  );
  return {runtimes, names, reload};
}

/**
 * What a runtime still downloads for an install started now: nothing when
 * it is in place, comes with the app or is part of it; what is left of a
 * download running.
 */
export const runtimeRemaining = (r: RuntimeInfo | undefined): number => {
  if (!r) return 0;
  if (r.state === 'installing') return Math.max(0, (r.totalBytes ?? r.bytes ?? 0) - (r.downloadedBytes ?? 0));
  return r.state === 'to-download' || r.state === 'with-model' || r.state === 'failed' ? (r.bytes ?? 0) : 0;
};

/**
 * What installing a model downloads: its own files (`bytes` less the
 * estimate of its runtime, `runtimeBytes`), and of its runtime what is not
 * in place yet (its row), whether a shared one or its dependency.
 */
export const downloadBytes = (
  bytes: number,
  runtimeBytes: number | undefined,
  row: RuntimeInfo | undefined,
): number => (row && runtimeBytes !== undefined ? Math.max(0, bytes - runtimeBytes) + runtimeRemaining(row) : bytes);

/** The row of a model's install dependency (zonos3-server, chatterbox.cpp), if it has one. */
export const dependencyOf = (runtimes: RuntimeInfo[] | null, id: RuntimeId | undefined) =>
  runtimes?.find((r) => r.id === id && r.dependency);

/**
 * A model's install dependency on its line: "+ name · version · build ·
 * size · state" (the size it takes, nothing to download when it comes
 * with the app or is in place: the state says which).
 */
export function DependencyLine({runtime: r, className}: {runtime: RuntimeInfo; className?: string}) {
  const running = r.state === 'installing';
  const total = r.totalBytes ?? r.bytes ?? 0;
  const status = running
    ? total > 0
      ? `${t.state.installing} · ${formatPercent(Math.floor(Math.min(1, (r.downloadedBytes ?? 0) / total) * 100) / 100)}`
      : t.state.installing
    : // On the model's line, "with its model" says nothing: it is to download.
      t.state[r.state === 'with-model' ? 'to-download' : r.state];
  const facts = [
    r.version ? `${r.name} ${r.version}` : r.name,
    buildLine(r) || null,
    r.bytes !== null ? formatBytes(r.bytes, 1) : null,
    status,
  ].filter(Boolean);
  return (
    <div className={className ?? 'setup-row-note'} title={t.dependencyTitle(r.name)}>
      {`+ ${facts.join(' · ')}`}
      {r.error && !running && <div className="setup-step-error">{r.error}</div>}
    </div>
  );
}

/** The build's line: backend, then upstream's name for it. */
const buildLine = (r: RuntimeInfo) =>
  [r.backend ? backendName(r.backend) : null, r.variant].filter(Boolean).join(' · ');

function BuildChoice({builds, onChanged}: {builds: AudiocppBuilds; onChanged: () => void}) {
  const [saving, setSaving] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const detected = builds.detected
    ? `${backendName(builds.detectedBackend ?? '')} · ${builds.detected}`
    : '';
  const choose = (value: string) => {
    setSaving(value);
    setError(null);
    setAudiocppBuild(value)
      .then((r) => {
        if (!r.applied) {
          setError(Object.values(r.results).find((x) => !x.ok)?.message ?? null);
        }
        onChanged();
      })
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setSaving(null));
  };
  const current = saving ?? builds.choice;
  const chosen = builds.options.find((o) => o.value === current);
  const items = [
    {value: 'auto', label: t.auto(detected)},
    ...builds.options.map((o) => ({
      value: o.value,
      label: [
        o.value === 'cpu' ? t.cpuOption(o.variant) : `${backendName(o.backend)} · ${o.variant}`,
        formatBytes(o.bytes, 1),
        o.unsuited || o.refused ? t.unsuitedShort : o.untested ? t.untestedShort : null,
      ]
        .filter(Boolean)
        .join(' · '),
    })),
  ];
  return (
    <>
      <div className="setup-row-line">
        <label className="runtime-build">
          <span className="setup-row-size">{t.buildLabel}</span>
          <select value={current} disabled={saving !== null} onChange={(e) => choose(e.target.value)}>
            {/* The one in use first (`current.ts`). */}
            {ordered(items, [['in-use', (o) => o.value === builds.choice]]).map((o) => (
              <option key={o.value} value={o.value}>
                {o.label}
              </option>
            ))}
          </select>
        </label>
        {saving !== null && <Spinner size={14} />}
      </div>
      {chosen?.unsuited && !builds.refused && <div className="setup-row-note" role="alert">{t.unsuited}</div>}
      {chosen?.refused && !builds.refused && (
        <div className="setup-row-note" role="alert">
          {t.refusedBefore(backendName(chosen.backend))}
        </div>
      )}
      {builds.refused && (
        <div className="setup-row-note" role="alert">
          {t.refused(backendName(builds.refusedBackend ?? ''))}
        </div>
      )}
      {builds.choiceUnknown && <div className="setup-row-note">{t.choiceUnknown}</div>}
      {error && <div className="setup-step-error">{`${t.changeError}: ${error}`}</div>}
    </>
  );
}

function RuntimeRow({
  runtime: r,
  names,
  highlight,
  onChanged,
}: {
  runtime: RuntimeInfo;
  names: Record<string, string>;
  highlight: boolean;
  onChanged: () => void;
}) {
  const running = r.state === 'installing';
  const total = r.totalBytes ?? r.bytes ?? 0;
  const fraction = running && total > 0 ? Math.min(1, (r.downloadedBytes ?? 0) / total) : 0;
  const status = running
    ? total > 0
      ? `${t.state.installing} · ${formatPercent(Math.floor(fraction * 100) / 100)}`
      : t.state.installing
    : t.state[r.state];
  const what =
    r.purpose === 'speech-to-text'
      ? t.speechToText
      : r.purpose === 'assistant'
        ? t.assistant
        : r.models.length > 0
          ? t.runs(r.models.map((m) => names[m] ?? m).join(', '))
          : null;
  const view = running ? 'running' : r.state === 'failed' ? 'error' : r.state === 'installed' ? 'done' : 'pending';
  return (
    <li className={`setup-row setup-row-${view}`}>
      <div className="setup-row-line">
        <span className="setup-row-facts">
          <span className="setup-row-name">{r.name}</span>
          {r.version && (
            <>
              <span className="setup-row-sep" aria-hidden="true">·</span>
              <span className="setup-row-size">{r.version}</span>
            </>
          )}
          {buildLine(r) && (
            <>
              <span className="setup-row-sep" aria-hidden="true">·</span>
              <span className="setup-row-size">{buildLine(r)}</span>
            </>
          )}
          {/* Linked into the app: no size of its own to show. */}
          {r.state !== 'in-app' && (
            <>
              <span className="setup-row-sep" aria-hidden="true">·</span>
              <span className="setup-row-size">{r.bytes !== null ? formatBytes(r.bytes, 1) : t.inSize}</span>
            </>
          )}
        </span>
        {highlight && <span className="tag tag-accent setup-row-tag">{t.forChoice}</span>}
        {r.untested && (
          <span className="tag setup-row-tag" title={t.untested}>
            {t.untestedShort}
          </span>
        )}
        <span
          className="setup-row-status"
          title={running && total > 0 ? t.progress(formatBytes(r.downloadedBytes ?? 0), formatBytes(total)) : undefined}>
          {status}
          {running && <Spinner size={14} />}
        </span>
      </div>
      {running && total > 0 && (
        <progress className="bar setup-row-bar" max={1} value={fraction} aria-label={r.name} />
      )}
      <div className="setup-row-note">{[what, t.delivery[r.delivery]].filter(Boolean).join(' ')}</div>
      {r.error && r.state !== 'installing' && (
        <div className="setup-step-error">
          {r.error}
          <div className="muted">{t.failedRetry}</div>
        </div>
      )}
      {r.builds && <BuildChoice builds={r.builds} onChanged={onChanged} />}
    </li>
  );
}

/**
 * The runtimes the models share ("Common"; not the install dependencies of
 * one model, `DependencyLine`), one line each: name, version, build,
 * size, state (with its download's progress), what it runs and when it
 * arrives; audio.cpp's build can be chosen. `highlight`: the runtime of
 * the model chosen (the wizard's).
 */
export function RuntimesPanel({
  runtimes,
  names,
  highlight,
  onChanged,
}: {
  runtimes: RuntimeInfo[];
  names: Record<string, string>;
  highlight?: RuntimeId;
  /** A build was chosen: read the list again. */
  onChanged: () => void;
}) {
  return (
    <ul className="setup-rows runtime-rows" aria-label={t.title}>
      {/* A model's install dependency is on that model's line instead. */}
      {runtimes.filter((r) => !r.dependency).map((r) => (
        <RuntimeRow key={r.id} runtime={r} names={names} highlight={r.id === highlight} onChanged={onChanged} />
      ))}
    </ul>
  );
}
