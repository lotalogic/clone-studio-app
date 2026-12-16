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
  answerDevTaskPermission,
  cancelDevTask,
  chooseProjectRepository,
  createProject,
  getAssistantProviders,
  getLlmRuntime,
  getProviderQuotas,
  listDevTasks,
  listLlmModels,
  listProjects,
  listProviderModels,
  onDevTasksChanged,
  onProjectsChanged,
  onRecordingEnded,
  removeProject,
  replyDevTask,
  resumeProject,
  settleDevTask,
  startDevTask,
  startRecording,
  stopRecording,
  transcribeDictation,
  type DevTaskStatus,
  type DevTaskSummary,
  type LlmModelInfo,
  type LlmProviderKind,
  type Project,
  type ProjectList,
  type ProviderModel,
  type ProviderSettings,
  type QuotaSnapshot,
  type SettleAction,
  type WorktreePolicy,
} from '../lib/api';
import {errorMessage, formatRelativeTime} from '../lib/format';
import {useBackendEvent} from '../lib/hooks';
import {ConfirmModal} from '../components/ConfirmModal';
import {Icon, Spinner} from '../components/Icon';
import {Notice} from '../components/Notice';
import {Screen} from '../components/Screen';
import {VoiceHintCard} from '../components/VoiceHintCard';
import {missingFor, providerName} from './assistant/brain';
import {locale, strings} from '../i18n';

const t = strings.projects;

const KNOWN: LlmProviderKind[] = [
  'local',
  'anthropic',
  'openai',
  'google',
  'custom',
  'claude-cli',
  'codex-cli',
  'agy-cli',
  'opencode-cli',
];
const CODING_PROVIDERS: LlmProviderKind[] = ['claude-cli', 'codex-cli', 'agy-cli'];
const DICTATION_MAX_SECS = 120;

type DictationState = 'idle' | 'starting' | 'recording' | 'stopping' | 'transcribing';

const isCodingProvider = (provider: string): boolean =>
  (CODING_PROVIDERS as string[]).includes(provider);

const brainLabel = (provider: string, model: string | null) => {
  const name = (KNOWN as string[]).includes(provider)
    ? providerName(provider as LlmProviderKind)
    : provider;
  return model ? `${name} · ${model}` : name;
};

const windowLabel = (win: string) => {
  if (win === 'five_hour') return t.quotaWindowFiveHour;
  if (win === 'weekly') return t.quotaWindowWeekly;
  return win;
};

const formatQuotaWindows = (snap: QuotaSnapshot) =>
  snap.windows
    .map((w) => {
      const scope = w.family ? `${w.family} (${windowLabel(w.window)})` : windowLabel(w.window);
      return `${scope}: ${w.remainingPct}%`;
    })
    .join(' · ');

const statusLabel = (st: DevTaskStatus): string => {
  switch (st.state) {
    case 'queued':
      return t.statusQueued;
    case 'running':
      return t.statusRunning;
    case 'needsInput':
      return t.statusNeedsInput;
    case 'done':
      return t.statusDone;
    case 'failed':
      return t.statusFailed;
    case 'settled':
      return t.statusSettled;
  }
};

const statusClass = (st: DevTaskStatus): string => {
  switch (st.state) {
    case 'queued':
    case 'running':
      return 'tag project-status-running';
    case 'needsInput':
    case 'failed':
      return 'tag project-status-attention';
    case 'done':
      return 'tag project-status-done';
    case 'settled':
      return 'tag';
  }
};

/**
 * Projects screen: opens on the list of all projects with a New Project form,
 * and opens a project's dedicated workspace (Claude/Codex-style prompt box
 * with voice dictation and vertical activity thread) when selected.
 */
export function ProjectsScreen({
  active,
  resetKey = 0,
  onResumed,
}: {
  active: boolean;
  resetKey?: number;
  onResumed: () => void;
}) {
  const [data, setData] = useState<ProjectList | null>(null);
  const [tasks, setTasks] = useState<DevTaskSummary[]>([]);
  const [quotas, setQuotas] = useState<Record<string, QuotaSnapshot>>({});
  const [openedId, setOpenedId] = useState<string | null>(null);

  // New-project form state.
  const [creating, setCreating] = useState(false);
  const [newName, setNewName] = useState('');
  const [newGoal, setNewGoal] = useState('');
  const [readyProviders, setReadyProviders] = useState<ProviderSettings[]>([]);
  const [localModels, setLocalModels] = useState<LlmModelInfo[]>([]);
  const [loadingProviders, setLoadingProviders] = useState(false);
  const [newProvider, setNewProvider] = useState<LlmProviderKind | ''>('');
  const [providerModels, setProviderModels] = useState<ProviderModel[]>([]);
  const [loadingModels, setLoadingModels] = useState(false);
  const [newModel, setNewModel] = useState('');

  // Active project workspace state.
  const [prompt, setPrompt] = useState('');
  const [providerOverride, setProviderOverride] = useState<Record<string, string>>({});
  const [policyDraft, setPolicyDraft] = useState<WorktreePolicy>('supervised');
  const [forceNewBranch, setForceNewBranch] = useState(false);
  const [dictation, setDictationState] = useState<DictationState>('idle');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [removing, setRemoving] = useState<Project | null>(null);
  const [removeError, setRemoveError] = useState<string | null>(null);
  const [settling, setSettling] = useState<{task: DevTaskSummary; action: SettleAction} | null>(null);
  const [settleError, setSettleError] = useState<string | null>(null);

  const requestId = useRef(0);
  const modelsReqId = useRef(0);
  const dictationRef = useRef<DictationState>('idle');
  const stopWhenStarted = useRef(false);
  const capped = useRef(false);

  const setDictation = (next: DictationState) => {
    dictationRef.current = next;
    setDictationState(next);
  };

  const load = useCallback(() => {
    const id = ++requestId.current;
    Promise.all([
      listProjects(),
      listDevTasks(),
      getProviderQuotas().catch(() => ({} as Record<string, QuotaSnapshot>)),
    ])
      .then(([proj, devTasks, quotaMap]) => {
        if (id === requestId.current) {
          setData(proj);
          setTasks(devTasks);
          setQuotas(quotaMap);
          setError(null);
        }
      })
      .catch((e) => {
        if (id === requestId.current) setError(errorMessage(e));
      });
  }, []);

  useEffect(() => {
    setOpenedId(null);
    setCreating(false);
  }, [resetKey]);

  useEffect(() => {
    if (active) load();
  }, [active, load]);
  useBackendEvent(onProjectsChanged, load);
  useBackendEvent(onDevTasksChanged, load);

  const openCreateForm = () => {
    setCreating(true);
    setError(null);
    setNewName('');
    setNewGoal('');
    setLoadingProviders(true);
    Promise.all([
      getAssistantProviders(true),
      listLlmModels().catch(() => [] as LlmModelInfo[]),
      getLlmRuntime().catch(() => null),
    ])
      .then(([ap, llms, runtime]) => {
        setLocalModels(llms);
        const ready = ap.providers.filter(
          (p) => p.kind !== 'opencode-cli' && missingFor(p, llms, runtime) === null,
        );
        ready.sort((a, b) => (a.kind === ap.active ? -1 : b.kind === ap.active ? 1 : 0));
        setReadyProviders(ready);
        const first = ready[0] ?? null;
        setNewProvider(first ? first.kind : '');
        setNewModel(first?.model ?? '');
      })
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setLoadingProviders(false));
  };

  useEffect(() => {
    if (!creating || !newProvider) {
      setProviderModels([]);
      return;
    }
    if (newProvider === 'local') {
      const installed: ProviderModel[] = localModels
        .filter((m) => m.installed)
        .map((m) => ({
          id: m.id,
          displayName: m.name,
          note: null,
          noteKey: null,
          contextTokens: null,
          efforts: null,
        }));
      setProviderModels(installed);
      const selectedLocal = localModels.find((m) => m.selected && m.installed) ?? localModels.find((m) => m.installed);
      setNewModel(selectedLocal?.id ?? '');
      return;
    }
    const req = ++modelsReqId.current;
    setLoadingModels(true);
    listProviderModels(newProvider, false)
      .then((res) => {
        if (req !== modelsReqId.current) return;
        const list = res.models.length > 0 ? res.models : res.suggested;
        setProviderModels(list);
        const configured = readyProviders.find((p) => p.kind === newProvider)?.model ?? '';
        const chosen =
          (configured && list.some((m) => m.id === configured) ? configured : list[0]?.id) ?? configured;
        setNewModel(chosen);
      })
      .catch(() => {
        if (req === modelsReqId.current) setProviderModels([]);
      })
      .finally(() => {
        if (req === modelsReqId.current) setLoadingModels(false);
      });
  }, [creating, newProvider, localModels, readyProviders]);

  const submitCreate = () => {
    const title = newName.trim();
    if (!title || !newProvider) return;
    setBusy('create');
    setError(null);
    createProject({
      title,
      goal: newGoal.trim() || undefined,
      provider: newProvider,
      model: newModel.trim() || undefined,
    })
      .then((created) => {
        setCreating(false);
        setNewName('');
        setNewGoal('');
        setOpenedId(created.id);
        setForceNewBranch(false);
        load();
      })
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setBusy(null));
  };

  const transcribe = useCallback(async () => {
    setDictation('transcribing');
    try {
      const result = await transcribeDictation(locale);
      const words = result.text.trim();
      if (words) {
        setPrompt((prev) => (prev.trim() ? `${prev.trimEnd()} ${words}` : words));
      }
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setDictation('idle');
    }
  }, []);

  const stopDictation = useCallback(async () => {
    setDictation('stopping');
    try {
      await stopRecording();
    } catch (e) {
      if (!capped.current) {
        setError(errorMessage(e));
        setDictation('idle');
        return;
      }
    }
    await transcribe();
  }, [transcribe]);

  const toggleDictation = async () => {
    const d = dictationRef.current;
    if (d === 'recording') {
      void stopDictation();
      return;
    }
    if (d === 'starting') {
      stopWhenStarted.current = true;
      return;
    }
    if (d !== 'idle') return;
    setError(null);
    capped.current = false;
    stopWhenStarted.current = false;
    setDictation('starting');
    try {
      await startRecording('dictation', DICTATION_MAX_SECS);
    } catch (e) {
      setError(errorMessage(e));
      setDictation('idle');
      return;
    }
    setDictation('recording');
    if (stopWhenStarted.current) void stopDictation();
  };

  useBackendEvent(onRecordingEnded, () => {
    if (dictationRef.current === 'recording') {
      capped.current = true;
      void transcribe();
    }
  });

  useEffect(() => {
    if (!active && (dictationRef.current === 'recording' || dictationRef.current === 'starting')) {
      stopRecording().catch(() => {});
      setDictation('idle');
    }
  }, [active]);

  useEffect(
    () => () => {
      if (dictationRef.current === 'recording' || dictationRef.current === 'starting') {
        stopRecording().catch(() => {});
      }
    },
    [],
  );

  const projects = data?.projects ?? [];
  const opened: Project | null = openedId ? projects.find((p) => p.id === openedId) ?? null : null;

  const effectiveProvider = opened
    ? providerOverride[opened.id] ??
      (isCodingProvider(opened.provider) ? opened.provider : 'claude-cli')
    : 'claude-cli';

  const projectTasks = opened ? tasks.filter((tk) => tk.projectId === opened.id) : [];

  const continuableTask = opened
    ? projectTasks
        .filter(
          (tk) =>
            tk.provider === effectiveProvider &&
            tk.status.state !== 'settled' &&
            !(tk.status.state === 'needsInput' && tk.status.kind.kind === 'permission'),
        )
        .sort((a, b) => b.updatedAt - a.updatedAt)[0] ?? null
    : null;

  const continuing = Boolean(continuableTask && !forceNewBranch);

  const openProject = (id: string) => {
    setOpenedId(id);
    setCreating(false);
    setForceNewBranch(false);
    setError(null);
  };

  const attachRepo = (p: Project) => {
    setBusy(`repo:${p.id}`);
    setError(null);
    chooseProjectRepository(p.id)
      .then(() => load())
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setBusy(null));
  };

  const openConversation = (p: Project) => {
    setBusy(`chat:${p.id}`);
    setError(null);
    resumeProject(p.id)
      .then((openedStage) => {
        load();
        if (openedStage) onResumed();
      })
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setBusy(null));
  };

  const submitPrompt = (p: Project) => {
    const text = prompt.trim();
    if (!text || !p.folder) return;
    setBusy('send');
    setError(null);
    const req =
      continuing && continuableTask
        ? replyDevTask(continuableTask.id, text)
        : startDevTask({
            projectId: p.id,
            title: text.slice(0, 48),
            goal: text,
            provider: effectiveProvider,
            policy: policyDraft,
            notifyChannels: ['telegram', 'discord'],
          });
    req
      .then(() => {
        setPrompt('');
        setForceNewBranch(false);
        load();
      })
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setBusy(null));
  };

  const remove = () => {
    if (!removing) return;
    setBusy(removing.id);
    setRemoveError(null);
    removeProject(removing.id)
      .then(() => {
        if (openedId === removing.id) setOpenedId(null);
        setRemoving(null);
        load();
      })
      .catch((e) => setRemoveError(errorMessage(e)))
      .finally(() => setBusy(null));
  };

  const confirmSettle = () => {
    if (!settling) return;
    setBusy(`settle:${settling.task.id}`);
    setSettleError(null);
    settleDevTask(settling.task.id, settling.action)
      .then(() => {
        setSettling(null);
        load();
      })
      .catch((e) => setSettleError(errorMessage(e)))
      .finally(() => setBusy(null));
  };

  const answerPerm = (taskId: string, requestIdVal: string, decision: 'allow-once' | 'deny') => {
    setBusy(`perm:${taskId}`);
    setError(null);
    answerDevTaskPermission(taskId, requestIdVal, decision)
      .then(() => load())
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setBusy(null));
  };

  const cancelTask = (taskId: string) => {
    setBusy(`cancel:${taskId}`);
    setError(null);
    cancelDevTask(taskId)
      .then(() => load())
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setBusy(null));
  };

  const renderCreateForm = () => (
    <form
      className="project-create-form"
      onSubmit={(e) => {
        e.preventDefault();
        submitCreate();
      }}>
      <div className="project-header-top">
        <div className="project-header-title">
          <h2>{t.newProject}</h2>
        </div>
        <button
          type="button"
          className="button button-ghost button-icon"
          aria-label={t.cancelTask}
          onClick={() => setCreating(false)}>
          <Icon name="close" />
        </button>
      </div>

      {loadingProviders ? (
        <div className="centered" role="status">
          <Spinner size={18} />
        </div>
      ) : readyProviders.length === 0 ? (
        <Notice tone="info" title={t.newProject}>
          {t.noReadyProvider}
        </Notice>
      ) : (
        <>
          <div className="project-create-grid">
            <div className="project-create-field">
              <label htmlFor="project-new-name">{t.projectNameLabel}</label>
              <input
                id="project-new-name"
                type="text"
                className="input"
                autoFocus
                value={newName}
                placeholder={t.projectNamePlaceholder}
                onChange={(e) => setNewName(e.target.value)}
              />
            </div>
            <div className="project-create-field">
              <label htmlFor="project-new-goal">{t.projectGoalLabel}</label>
              <input
                id="project-new-goal"
                type="text"
                className="input"
                value={newGoal}
                placeholder={t.projectGoalPlaceholder}
                onChange={(e) => setNewGoal(e.target.value)}
              />
            </div>
          </div>

          <div className="project-create-grid">
            <div className="project-create-field">
              <label htmlFor="project-new-provider">{t.projectProviderLabel}</label>
              <select
                id="project-new-provider"
                className="input"
                value={newProvider}
                onChange={(e) => setNewProvider(e.target.value as LlmProviderKind)}>
                {readyProviders.map((prov) => (
                  <option key={prov.kind} value={prov.kind}>
                    {providerName(prov.kind)}
                  </option>
                ))}
              </select>
            </div>
            <div className="project-create-field">
              <label htmlFor="project-new-model">{t.projectModelLabel}</label>
              {loadingModels ? (
                <div className="project-task-meta">
                  <Spinner size={15} />
                </div>
              ) : providerModels.length > 0 ? (
                <select
                  id="project-new-model"
                  className="input"
                  value={newModel}
                  onChange={(e) => setNewModel(e.target.value)}>
                  {providerModels.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.displayName ?? m.id}
                    </option>
                  ))}
                </select>
              ) : (
                <input
                  id="project-new-model"
                  type="text"
                  className="input"
                  value={newModel}
                  onChange={(e) => setNewModel(e.target.value)}
                />
              )}
            </div>
          </div>

          <div className="project-create-actions">
            <button
              type="button"
              className="button button-ghost"
              disabled={busy !== null}
              onClick={() => setCreating(false)}>
              {t.cancelTask}
            </button>
            <button
              type="submit"
              className="button button-primary"
              disabled={busy !== null || !newName.trim() || !newProvider}>
              {busy === 'create' ? <Spinner size={16} /> : <Icon name="plus" />}
              {t.create}
            </button>
          </div>
        </>
      )}
    </form>
  );

  const renderProjectList = () => (
    <div className="project-workspace">
      <div className="project-list-toolbar">
        <button
          type="button"
          className="button button-primary"
          disabled={busy !== null}
          onClick={openCreateForm}>
          <Icon name="plus" />
          {t.newProject}
        </button>
      </div>

      {creating && renderCreateForm()}

      {projects.length === 0 ? (
        !creating && (
          <Notice tone="info" title={t.emptyTitle}>
            {t.empty}
          </Notice>
        )
      ) : (
        <ul className="project-list">
          {projects.map((p) => {
            const isCurrent = p.id === data?.current;
            const activeUsage = (p.providers ?? []).find((u) => u.provider === p.provider);
            const activeProgram = activeUsage?.program ?? null;
            const hasSession = Boolean(activeUsage?.sessionId ?? p.session);
            const quota = quotas[p.provider];
            const activeCount = tasks.filter(
              (tk) => tk.projectId === p.id && tk.status.state !== 'settled',
            ).length;
            const distinctGoal =
              p.goal && p.goal.trim().toLowerCase() !== p.title.trim().toLowerCase()
                ? p.goal
                : null;
            return (
              <li
                key={p.id}
                className="project-list-card"
                aria-current={isCurrent ? 'true' : undefined}>
                <button
                  type="button"
                  className="project-list-main"
                  onClick={() => openProject(p.id)}>
                  <div className="project-header-title">
                    <h2>{p.title}</h2>
                    {isCurrent && <span className="tag">{t.current}</span>}
                    {hasSession && activeProgram && (
                      <span className="tag">{t.resumeReady(activeProgram)}</span>
                    )}
                    {activeCount > 0 && (
                      <span className="tag project-status-running">{activeCount}</span>
                    )}
                  </div>
                  {distinctGoal && <div className="project-task-meta">{distinctGoal}</div>}
                  <div className="project-header-meta">
                    <span>{t.brain(brainLabel(p.provider, p.model))}</span>
                    <span>·</span>
                    <span>{t.lastUsed(formatRelativeTime(p.lastUsedAt))}</span>
                    {quota && quota.windows.length > 0 && (
                      <>
                        <span>·</span>
                        <span className={quota.low ? 'project-quota-low' : undefined}>
                          {t.quotaRemaining(formatQuotaWindows(quota))}
                        </span>
                      </>
                    )}
                  </div>
                  <div className="project-task-meta">
                    {p.folder ? t.repoAttached(p.folder) : t.noCode}
                  </div>
                </button>
                <div className="project-list-actions">
                  <button
                    type="button"
                    className="button"
                    disabled={busy !== null}
                    onClick={() => openProject(p.id)}>
                    {t.openProject}
                  </button>
                  <button
                    type="button"
                    className="button button-ghost button-icon"
                    disabled={busy !== null}
                    aria-label={`${t.remove}: ${p.title}`}
                    title={t.remove}
                    onClick={() => {
                      setRemoveError(null);
                      setRemoving(p);
                    }}>
                    <Icon name="trash" />
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );

  const renderWorkspace = (p: Project) => {
    const isCurrent = p.id === data?.current;
    const quota = quotas[p.provider];
    const providers = p.providers ?? [];
    const activeUsage = providers.find((u) => u.provider === p.provider);
    const activeProgram = activeUsage?.program ?? null;
    const hasSession = Boolean(activeUsage?.sessionId ?? p.session);
    const providerLabel = (KNOWN as string[]).includes(p.provider)
      ? providerName(p.provider as LlmProviderKind)
      : p.provider;
    const codingProject = isCodingProvider(p.provider) || Boolean(p.folder);
    const distinctGoal =
      p.goal && p.goal.trim().toLowerCase() !== p.title.trim().toLowerCase() ? p.goal : null;
    const recording = dictation === 'recording' || dictation === 'starting';
    const transcribing = dictation === 'transcribing' || dictation === 'stopping';

    return (
      <div className="project-workspace">
        <div className="project-workspace-nav">
          <button
            type="button"
            className="button button-ghost"
            onClick={() => {
              setOpenedId(null);
              setError(null);
            }}>
            <Icon name="back" size={16} />
            {t.allProjects}
          </button>
        </div>

        <section className="project-header">
          <div className="project-header-top">
            <div className="project-header-title">
              <h2>{p.title}</h2>
              {isCurrent && <span className="tag">{t.current}</span>}
              {hasSession && activeProgram && (
                <span className="tag">{t.resumeReady(activeProgram)}</span>
              )}
            </div>
            <button
              type="button"
              className="button button-ghost button-icon"
              disabled={busy !== null}
              aria-label={`${t.remove}: ${p.title}`}
              title={t.remove}
              onClick={() => {
                setRemoveError(null);
                setRemoving(p);
              }}>
              <Icon name="trash" />
            </button>
          </div>

          {distinctGoal && <div className="project-task-body">{distinctGoal}</div>}

          <div className="project-header-meta">
            <span>{t.brain(brainLabel(p.provider, p.model))}</span>
            <span>·</span>
            <span>{t.lastUsed(formatRelativeTime(p.lastUsedAt))}</span>
            {quota && quota.windows.length > 0 && (
              <>
                <span>·</span>
                <span className={quota.low ? 'project-quota-low' : undefined}>
                  {t.quotaRemaining(formatQuotaWindows(quota))}
                </span>
              </>
            )}
          </div>

          {quota && quota.low && (
            <Notice tone="warning" title={t.quotaLowTitle}>
              {quota.minRemainingPct !== null
                ? t.quotaLowBody(providerLabel, quota.minRemainingPct)
                : t.quotaLowGeneric(providerLabel)}
            </Notice>
          )}

          {p.folder && (
            <div className="project-repo-row">
              <div className="project-repo-path" title={p.folder}>
                <Icon name="folder" size={16} />
                <span>{p.folder}</span>
              </div>
              <button
                type="button"
                className="button button-ghost"
                disabled={busy !== null}
                onClick={() => attachRepo(p)}>
                {busy === `repo:${p.id}` ? <Spinner size={16} /> : <Icon name="folder" size={16} />}
                {t.changeRepo}
              </button>
            </div>
          )}
        </section>

        {codingProject && !p.folder && (
          <Notice
            tone="info"
            title={t.repoRequiredTitle}
            action={
              <button
                type="button"
                className="button button-primary"
                disabled={busy !== null}
                onClick={() => attachRepo(p)}>
                {busy === `repo:${p.id}` ? <Spinner size={16} /> : <Icon name="folder" size={16} />}
                {t.chooseRepo}
              </button>
            }>
            {t.repoRequiredBody}
          </Notice>
        )}

        {codingProject ? (
          <>
            <div className="project-composer">
              <textarea
                rows={4}
                value={prompt}
                placeholder={continuing ? t.composerContinuePlaceholder : t.composerPlaceholder}
                onChange={(e) => setPrompt(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && !e.shiftKey) {
                    e.preventDefault();
                    if (busy === null && p.folder && prompt.trim()) {
                      submitPrompt(p);
                    }
                  }
                }}
              />
              <div className="project-composer-bar">
                <div className="project-composer-options">
                  <select
                    className="project-select"
                    aria-label={t.brain(effectiveProvider)}
                    value={effectiveProvider}
                    disabled={busy !== null}
                    onChange={(e) => {
                      setProviderOverride((prev) => ({...prev, [p.id]: e.target.value}));
                      setForceNewBranch(false);
                    }}>
                    {CODING_PROVIDERS.map((prov) => (
                      <option key={prov} value={prov}>
                        {prov === p.provider ? brainLabel(prov, p.model) : providerName(prov)}
                      </option>
                    ))}
                  </select>

                  {!continuing && (
                    <select
                      className="project-select"
                      value={policyDraft}
                      disabled={busy !== null}
                      onChange={(e) => setPolicyDraft(e.target.value as WorktreePolicy)}>
                      <option value="supervised">{t.policySupervised}</option>
                      <option value="worktree-auto">{t.policyAuto}</option>
                    </select>
                  )}

                  {continuableTask &&
                    (continuing ? (
                      <>
                        <span className="project-session-pill">{t.continuingSession}</span>
                        <button
                          type="button"
                          className="button button-ghost"
                          disabled={busy !== null}
                          onClick={() => setForceNewBranch(true)}>
                          <Icon name="plus" size={15} />
                          {t.newBranch}
                        </button>
                      </>
                    ) : (
                      <button
                        type="button"
                        className="button button-ghost"
                        disabled={busy !== null}
                        onClick={() => setForceNewBranch(false)}>
                        {t.continuingSession}
                      </button>
                    ))}
                </div>

                <div className="project-composer-actions">
                  <button
                    type="button"
                    className={recording ? 'button button-danger' : 'button button-ghost'}
                    disabled={busy !== null || transcribing}
                    onClick={() => void toggleDictation()}>
                    {transcribing ? (
                      <Spinner size={16} />
                    ) : recording ? (
                      <Icon name="stop" size={16} />
                    ) : (
                      <Icon name="mic" size={16} />
                    )}
                    {transcribing ? t.transcribing : recording ? t.stopDictate : t.dictate}
                  </button>

                  <button
                    type="button"
                    className="button button-primary"
                    disabled={busy !== null || !p.folder || !prompt.trim()}
                    onClick={() => submitPrompt(p)}>
                    {busy === 'send' ? <Spinner size={16} /> : <Icon name="play" size={16} />}
                    {t.send}
                  </button>
                </div>
              </div>
            </div>
            <div className="project-composer-hint">{t.composerHint}</div>
          </>
        ) : (
          <div className="project-header">
            <div className="row-actions" style={{flexWrap: 'wrap'}}>
              <button
                type="button"
                className="button button-primary"
                disabled={busy !== null}
                onClick={() => openConversation(p)}>
                {busy === `chat:${p.id}` ? <Spinner size={16} /> : <Icon name="assistant" size={16} />}
                {t.openChat}
              </button>
              <button
                type="button"
                className="button button-ghost"
                disabled={busy !== null}
                onClick={() => attachRepo(p)}>
                {busy === `repo:${p.id}` ? <Spinner size={16} /> : <Icon name="folder" size={16} />}
                {t.chooseRepo}
              </button>
            </div>
          </div>
        )}

        {projectTasks.length > 0 && (
          <>
            <h3 className="project-section-title">{t.activityTitle}</h3>
            <ul className="project-task-list">
              {projectTasks.map((task) => {
                const st = task.status;
                const isActive =
                  st.state === 'queued' || st.state === 'running' || st.state === 'needsInput';
                const hasActions =
                  (st.state === 'needsInput' && st.kind.kind === 'permission') ||
                  isActive ||
                  st.state === 'done' ||
                  st.state === 'failed';
                return (
                  <li key={task.id} className="project-task">
                    <div className="project-task-head">
                      <div className="project-task-title">
                        <span>{task.title}</span>
                        <span className={statusClass(st)}>{statusLabel(st)}</span>
                      </div>
                      <div className="project-task-meta">
                        {brainLabel(task.provider, task.model)}
                        {task.branch ? ` · ${task.branch}` : ''} · {formatRelativeTime(task.updatedAt)}
                      </div>
                    </div>

                    {st.state === 'running' && (
                      <div className="project-task-meta">{st.phase}</div>
                    )}
                    {st.state === 'needsInput' && (
                      <div className="project-task-body">{st.summary}</div>
                    )}
                    {st.state === 'done' && (
                      <>
                        {st.summary && <div className="project-task-body">{st.summary}</div>}
                        {st.report && (
                          <div className="project-task-meta">
                            {t.diffStats(
                              st.report.commits.length,
                              st.report.filesChanged.length,
                              st.report.insertions,
                              st.report.deletions,
                            )}
                          </div>
                        )}
                      </>
                    )}
                    {st.state === 'failed' && (
                      <div className="project-task-body">{st.reason}</div>
                    )}

                    {hasActions && (
                      <div className="project-task-actions">
                        {st.state === 'needsInput' && st.kind.kind === 'permission' && (
                          <>
                            <button
                              type="button"
                              className="button button-primary"
                              disabled={busy !== null}
                              onClick={() => answerPerm(task.id, st.requestId, 'allow-once')}>
                              <Icon name="check" />
                              {t.allowOnce}
                            </button>
                            <button
                              type="button"
                              className="button button-ghost"
                              disabled={busy !== null}
                              onClick={() => answerPerm(task.id, st.requestId, 'deny')}>
                              <Icon name="close" />
                              {t.deny}
                            </button>
                          </>
                        )}
                        {isActive && (
                          <button
                            type="button"
                            className="button button-ghost"
                            disabled={busy !== null}
                            onClick={() => cancelTask(task.id)}>
                            <Icon name="stop" />
                            {t.cancelTask}
                          </button>
                        )}
                        {(st.state === 'done' || st.state === 'failed') && (
                          <>
                            {st.state === 'done' && (
                              <button
                                type="button"
                                className="button button-primary"
                                disabled={busy !== null}
                                onClick={() => {
                                  setSettleError(null);
                                  setSettling({task, action: 'merge'});
                                }}>
                                <Icon name="check" />
                                {t.merge}
                              </button>
                            )}
                            <button
                              type="button"
                              className="button button-ghost"
                              disabled={busy !== null}
                              onClick={() => {
                                setSettleError(null);
                                settleDevTask(task.id, 'keep-branch')
                                  .then(() => load())
                                  .catch((e) => setError(errorMessage(e)));
                              }}>
                              {t.keepBranch}
                            </button>
                            <button
                              type="button"
                              className="button button-ghost"
                              disabled={busy !== null}
                              onClick={() => {
                                setSettleError(null);
                                setSettling({task, action: 'discard'});
                              }}>
                              <Icon name="trash" />
                              {t.discard}
                            </button>
                          </>
                        )}
                      </div>
                    )}
                  </li>
                );
              })}
            </ul>
          </>
        )}
      </div>
    );
  };

  return (
    <Screen title={t.title} lead={t.lead}>
      <VoiceHintCard text={t.voiceHint} />
      {error && (
        <Notice tone="error" title={t.errorTitle}>
          {error}
        </Notice>
      )}
      {!data ? (
        <div className="artifacts-loading" role="status">
          <Spinner size={24} />
        </div>
      ) : opened ? (
        renderWorkspace(opened)
      ) : (
        renderProjectList()
      )}

      {removing && (
        <ConfirmModal
          title={t.removeTitle(removing.title)}
          confirmLabel={t.removeConfirm}
          danger
          working={busy === removing.id}
          error={removeError}
          onConfirm={remove}
          onCancel={() => setRemoving(null)}>
          {t.removeBody}
        </ConfirmModal>
      )}
      {settling && (
        <ConfirmModal
          title={t.settleConfirmTitle(settling.task.title)}
          confirmLabel={settling.action === 'merge' ? t.merge : t.discard}
          danger={settling.action === 'discard'}
          working={busy === `settle:${settling.task.id}`}
          error={settleError}
          onConfirm={confirmSettle}
          onCancel={() => setSettling(null)}>
          {settling.action === 'merge' ? t.settleMergeBody : t.settleDiscardBody}
        </ConfirmModal>
      )}
    </Screen>
  );
}
