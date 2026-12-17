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

import {useCallback, useEffect, useId, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent as ReactPointerEvent, type ReactNode} from 'react';
import type {ActiveVoice, AssistantView, LlmProviderKind, ModelInfo, Voice} from '../../lib/api';
import {clearActiveVoice, continueInitialisation, developerWorkspace, getActiveVoice, onActiveVoiceChanged, openMessagingSite, pendingAssistantSetup, resumeAssistantSetup, setPageSide, startAssistantSetup} from '../../lib/api';
import {useBackendEvent} from '../../lib/hooks';
import {PANEL_DEFAULT, PANEL_MAX, PANEL_MIN, pageLayout, shownPanelWidth} from '../../lib/pageLayout';
import {DeveloperPanel} from './DeveloperPanel';
import {Icon, Spinner} from '../../components/Icon';
import {Notice} from '../../components/Notice';
import {locale, strings} from '../../i18n';
import {AgentsPanel} from './AgentsPanel';
import {AssistantSettingsTab} from './AssistantSettingsTab';
import {errorMessage} from '../../lib/format';
import {useLlmInstall} from './LlmModels';
import {PagePanel, PageTabs, usePageView} from './PagePanel';
import {StagePanel, type AssistantAction} from './StagePanel';
import {useBrain} from './useBrain';
import type {CloneRequests} from './useCloneRequests';
import type {HandsFree} from './useHandsFree';

const t = strings.chat;

type Tab = 'chat' | 'brain' | 'agents';

/** The side panel's width and whether it is collapsed: kept for this window's life. */
const sidePanel = {width: PANEL_DEFAULT, collapsed: false};

/** The window's width, as it changes. */
function useWindowWidth(): number {
  const [w, setW] = useState(() => window.innerWidth);
  useEffect(() => {
    const on = () => setW(window.innerWidth);
    window.addEventListener('resize', on);
    return () => window.removeEventListener('resize', on);
  }, []);
  return w;
}
const TABS: Tab[] = ['chat', 'brain', 'agents'];

export type EmbeddedAction = 'voices' | 'generate' | 'projects';

/** A view the assistant asked for (`assistant://show-view`), numbered. */
export interface ViewRequest {
  view: AssistantView;
  /** A settings section to bring into view. */
  section?: string;
  n: number;
}

/**
 * The Assistant destination, in three tabs: the conversation (the stage,
 * the same page a browser shows), where the assistant thinks (provider,
 * model, effort, language) with the other assistant settings, and the
 * access for outside agents with the clone requests. The stage can guide
 * the choice of a first provider before any language model is available. Each tab is its own
 * scrolling area; the stage scrolls inside its own page.
 */
export function AssistantScreen({
  active,
  canTranscribe,
  onOpenModels,
  clones,
  models,
  voices,
  settingsRequest,
  viewRequest,
  handsFree,
  onStageShown,
  declined,
  onUndecline,
  renderAction,
}: {
  active: boolean;
  canTranscribe: boolean;
  onOpenModels: () => void;
  clones: CloneRequests;
  models: ModelInfo[];
  voices: Voice[];
  /** Bumped to open the settings tab (from the Models screen). */
  settingsRequest: number;
  /** The assistant asked to show a view. */
  viewRequest: ViewRequest | null;
  handsFree: HandsFree;
  /** The stage is on screen, with its own approval cards. */
  onStageShown: (shown: boolean) => void;
  /** "Non, pas maintenant" in the setup wizard. */
  declined: boolean;
  /** Opening the Assistant means wanting it: lifts `declined`. */
  onUndecline: () => Promise<void>;
  /** Renders Voices / Generate / Projects directly inside the Assistant tab. */
  renderAction?: (
    action: EmbeddedAction,
    nav: {close: () => void; open: (next: EmbeddedAction) => void},
  ) => ReactNode;
}) {
  const id = useId();
  const [tab, setTab] = useState<Tab>('chat');
  const [embeddedAction, setEmbeddedAction] = useState<EmbeddedAction | null>(null);
  const [activeVoice, setActiveVoice] = useState<ActiveVoice | null>(null);
  useEffect(() => {
    let current = true;
    getActiveVoice().then(v => { if (current) setActiveVoice(v); }).catch(() => {});
    return () => { current = false; };
  }, []);
  useBackendEvent(onActiveVoiceChanged, setActiveVoice);
  const brain = useBrain(voices, active && tab === 'brain');
  const [workspace, setWorkspace] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    developerWorkspace().then(path => { if (current) setWorkspace(path); }).catch(() => {});
    return () => { current = false; };
  }, []);
  const codex = brain.providers?.active === 'codex-cli';
  /** A web page the assistant shows in place of its view. */
  const page = usePageView();
  const windowWidth = useWindowWidth();
  const layout = pageLayout(windowWidth);
  const [panelWanted, setPanelWanted] = useState(sidePanel.width);
  const [collapsed, setCollapsed] = useState(sidePanel.collapsed);
  const panelRef = useRef<HTMLDivElement>(null);
  const pageIsOpen = page.state === 'open';
  // The backend knows the layout: side by side, a waiting step never hides the page.
  useEffect(() => {
    if (!pageIsOpen) return;
    void setPageSide(layout === 'side').catch(() => undefined);
  }, [pageIsOpen, layout]);
  const choosePanelWidth = (w: number) => {
    const area = panelRef.current?.getBoundingClientRect().width ?? windowWidth;
    const next = Math.min(Math.max(w, PANEL_MIN), PANEL_MAX, Math.max(PANEL_MIN, area - 480));
    sidePanel.width = next;
    setPanelWanted(next);
  };
  const toggleCollapsed = () => {
    sidePanel.collapsed = !collapsed;
    setCollapsed(!collapsed);
  };
  // A drag on the panel's edge: its width follows the pointer (over the
  // app's own content; the native page above may catch the pointer).
  const startDrag = (e: ReactPointerEvent<HTMLDivElement>) => {
    const box = panelRef.current?.getBoundingClientRect();
    if (!box) return;
    e.preventDefault();
    const rtl = getComputedStyle(e.currentTarget).direction === 'rtl';
    const handle = e.currentTarget;
    handle.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent) => choosePanelWidth(rtl ? ev.clientX - box.left : box.right - ev.clientX);
    const up = () => {
      handle.removeEventListener('pointermove', move);
      handle.removeEventListener('pointerup', up);
      handle.removeEventListener('pointercancel', up);
    };
    handle.addEventListener('pointermove', move);
    handle.addEventListener('pointerup', up);
    handle.addEventListener('pointercancel', up);
  };
  const onHandleKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const rtl = getComputedStyle(e.currentTarget).direction === 'rtl';
    const wider = rtl ? 'ArrowRight' : 'ArrowLeft';
    const narrower = rtl ? 'ArrowLeft' : 'ArrowRight';
    if (e.key !== wider && e.key !== narrower) return;
    e.preventDefault();
    choosePanelWidth(panelWanted + (e.key === wider ? 16 : -16));
  };
  const install = useLlmInstall(brain.setLlmModels);
  const [setupError, setSetupError] = useState<string | null>(null);
  const [setupTarget, setSetupTarget] = useState<LlmProviderKind | null>(null);
  const visited = useRef(false);
  const setup = () => {
    setSetupError(null);
    startAssistantSetup(locale).catch(e => setSetupError(errorMessage(e)));
  };
  /** Bumped to give the stage the keyboard. */
  const [focusStage, setFocusStage] = useState(0);
  const tabRefs = useRef<Record<Tab, HTMLButtonElement | null>>({chat: null, brain: null, agents: null});

  const loaded = brain.providers !== null && brain.settings !== null && brain.runtime !== null;
  useEffect(() => {
    if (!active || !loaded || tab !== 'chat') return;
    if (!visited.current) {
      visited.current = true;
      // First run: the brain, then the owner's steps (name, voice, print),
      // which the backend shows only while some are left. After "not now"
      // in the wizard, opening the Assistant is the user's yes: the same
      // brain choice comes straight away.
      const go = () => {
        if (!brain.ready) setup();
        else continueInitialisation().catch(e => setSetupError(errorMessage(e)));
      };
      if (declined) onUndecline().then(go, e => setSetupError(errorMessage(e)));
      else go();
    }
  }, [active, loaded, tab, brain.ready]);

  useEffect(() => {
    if (!active) return;
    if (tab === 'brain') {
      let current = true;
      pendingAssistantSetup().then(kind => { if (current) setSetupTarget(kind); })
        .catch(e => setSetupError(errorMessage(e)));
      return () => { current = false; };
    }
    if (tab === 'chat' && setupTarget) {
      setSetupTarget(null);
      setSetupError(null);
      resumeAssistantSetup().catch(e => setSetupError(errorMessage(e)));
    }
  }, [active, tab, setupTarget, viewRequest?.n]);

  useEffect(() => {
    if (settingsRequest > 0) setTab('brain');
  }, [settingsRequest]);

  const lastView = useRef(0);
  const [focusSection, setFocusSection] = useState<{id: string; n: number} | null>(null);
  useEffect(() => {
    if (!viewRequest || viewRequest.n === lastView.current) return;
    lastView.current = viewRequest.n;
    setEmbeddedAction(null);
    if (viewRequest.view === 'settings') {
      setTab('brain');
      if (viewRequest.section) setFocusSection({id: viewRequest.section, n: viewRequest.n});
      return;
    }
    // "Affiche-toi", the conversation: the stage, with the keyboard.
    setTab('chat');
    setFocusStage((n) => n + 1);
  }, [viewRequest]);

  const handleAction = useCallback((action: AssistantAction) => {
    setSetupError(null);
    if (action === 'whatsapp') {
      setEmbeddedAction(null);
      void openMessagingSite('web.whatsapp.com').catch((e) => setSetupError(errorMessage(e)));
      return;
    }
    setEmbeddedAction(action);
  }, []);

  const closeEmbeddedAction = useCallback(() => {
    setEmbeddedAction(null);
    setFocusStage((n) => n + 1);
  }, []);

  const go = (next: Tab) => {
    setTab(next);
    if (next !== 'chat') setEmbeddedAction(null);
    // A click on the tab means the stage: keys go to it (Escape, Space).
    if (next === 'chat') setFocusStage((n) => n + 1);
  };
  const onTabKey = (e: KeyboardEvent) => {
    const i = TABS.indexOf(tab);
    const next =
      e.key === 'ArrowRight' ? TABS[(i + 1) % TABS.length] : e.key === 'ArrowLeft' ? TABS[(i + TABS.length - 1) % TABS.length] : null;
    if (!next) return;
    e.preventDefault();
    // The keyboard stays on the tabs; Tab moves into the stage.
    setTab(next);
    tabRefs.current[next]?.focus();
  };

  const tabLabel: Record<Tab, string> = {
    chat: t.tabChat,
    brain: t.tabBrain,
    agents: t.tabAgents,
  };
  const pending = clones.pending.length;
  // Side by side: the page and the assistant's panel, a waiting step beside
  // the page. Too narrow: a step comes in front (the page stays open). A
  // workflow that does not use the page hides it behind the stage, which
  // takes the whole tab (the backend says so: `stageFirst`).
  const pageOpen = loaded && page.state === 'open' && !page.stageFirst && embeddedAction === null;
  const actionOpen = loaded && embeddedAction !== null;
  const side = pageOpen && layout === 'side';
  const stageMini = (pageOpen && (!side || collapsed)) || actionOpen;
  const shownWidth = shownPanelWidth(panelWanted, windowWidth, collapsed);
  const panelClass = side
    ? `assistant-panel is-stage has-page is-side${collapsed ? ' is-collapsed' : ''}`
    : pageOpen
      ? 'assistant-panel is-stage has-page'
      : actionOpen
        ? 'assistant-panel is-stage has-action'
        : 'assistant-panel is-stage';

  return (
    <div className="screen assistant-screen">
      <div className="assistant-head">
        <div className="assistant-title-row">
          <h1>{strings.assistant.title}</h1>
          {tab === 'chat' && activeVoice && stageMini && (
            <span
              className="active-voice-badge"
              role="status"
              title={t.usingVoice(activeVoice.name)}
              data-full-text={t.usingVoice(activeVoice.name)}>
              <span className="active-voice-badge-text">{t.usingVoice(activeVoice.name)}</span>
              <button
                type="button"
                className="active-voice-badge-close"
                aria-label={t.clearActiveVoice}
                title={t.clearActiveVoice}
                onClick={() => void clearActiveVoice().catch(() => undefined)}>
                ×
              </button>
            </span>
          )}
          {tab === 'chat' && loaded && <button type="button" className="button button-small" onClick={setup}>{strings.brain.setupTitle}</button>}
          {workspace && codex && tab === 'chat' && <button type="button" className="button button-small"
            onClick={() => go('brain')}>{strings.developer.title}</button>}
          {tab === 'chat' && loaded && (
            <button type="button" className="button button-small" disabled={handsFree.changingPause}
              onClick={() => void handsFree.setPaused(!handsFree.status.userPaused)}>
              <Icon name={handsFree.status.userPaused ? 'play' : 'pause'} size={15} />
              {handsFree.status.userPaused ? t.resumeListening : t.pauseAssistant}
            </button>
          )}
        </div>
        {tab === 'chat' && loaded && !canTranscribe && (
          <p className="small">{strings.brain.setupNeedsStt}{' '}
            <button type="button" className="button button-small" onClick={onOpenModels}>{strings.nav.models}</button>
          </p>
        )}
        {setupError && <p className="field-error" role="alert">{setupError}</p>}
        {tab === 'chat' && handsFree.error && <p className="small" role="alert">{handsFree.error}</p>}
        <div className="tabs" role="tablist" aria-label={strings.assistant.title} onKeyDown={onTabKey}>
          {TABS.map((k) => (
            <button
              key={k}
              ref={(el) => {
                tabRefs.current[k] = el;
              }}
              type="button"
              role="tab"
              id={`${id}-tab-${k}`}
              aria-controls={`${id}-panel-${k}`}
              aria-selected={tab === k}
              tabIndex={tab === k ? 0 : -1}
              className={tab === k ? 'tab is-selected' : 'tab'}
              onClick={() => go(k)}>
              {tabLabel[k]}
              {k === 'agents' && pending > 0 && (
                <span className="tab-badge tabular" aria-label={strings.nav.pendingRequests(pending)}>
                  {pending}
                </span>
              )}
            </button>
          ))}
        </div>
      </div>

      <div
        role="tabpanel"
        id={`${id}-panel-chat`}
        aria-labelledby={`${id}-tab-chat`}
        ref={panelRef}
        className={panelClass}
        style={side ? ({'--side-w': `${shownWidth}px`} as CSSProperties) : undefined}
        hidden={tab !== 'chat'}>
        {brain.loadError && (
          <div className="screen-body">
            <Notice
              tone="error"
              title={strings.brain.loadError}
              action={
                <button type="button" className="button" onClick={brain.reload}>
                  {strings.common.retry}
                </button>
              }>
              {brain.loadError}
            </Notice>
          </div>
        )}
        {!brain.loadError && !loaded && (
          <div className="centered" role="status">
            <Spinner size={20} />
            <span>{strings.app.loading}</span>
          </div>
        )}
        {/* Mounted once set up and kept: the page stays connected, and
            whatever it shows survives a look at another tab. */}
        {pageOpen && page.state === 'open' && <PagePanel view={page} active={active && tab === 'chat'} side={side} />}
        {/* The stage in front of the page (kept, not reloaded): the same
            strip, its assistant tab chosen; a page's tab brings it back. */}
        {loaded && page.state === 'open' && page.stageFirst && <PageTabs tabs={page.tabs} assistantShown />}
        {side && (
          <div className="page-side-head">
            <div
              className="page-side-handle"
              role="separator"
              aria-orientation="vertical"
              aria-label={strings.pageView.resizePanel}
              aria-valuemin={PANEL_MIN}
              aria-valuemax={PANEL_MAX}
              aria-valuenow={shownWidth}
              tabIndex={collapsed ? -1 : 0}
              hidden={collapsed}
              onPointerDown={startDrag}
              onKeyDown={onHandleKey}
            />
            <button
              type="button"
              className="button button-ghost button-small page-icon page-side-toggle"
              aria-expanded={!collapsed}
              title={collapsed ? strings.pageView.expandPanel : strings.pageView.collapsePanel}
              aria-label={collapsed ? strings.pageView.expandPanel : strings.pageView.collapsePanel}
              onClick={toggleCollapsed}>
              <Icon name={collapsed ? 'back' : 'forward'} size={16} />
            </button>
            {!collapsed && <span className="page-side-title">{strings.pageView.sidePanel}</span>}
          </div>
        )}
        {actionOpen && embeddedAction && (
          <div className="assistant-action-shell">
            <div className="assistant-action-bar">
              <button
                type="button"
                className="button button-ghost button-small"
                onClick={closeEmbeddedAction}>
                <Icon name="back" size={16} />
                {strings.assistant.title}
              </button>
            </div>
            <div className="assistant-action-body">
              {renderAction?.(embeddedAction, {
                close: closeEmbeddedAction,
                open: setEmbeddedAction,
              })}
            </div>
          </div>
        )}
        {loaded && (
          <StagePanel
            active={active && tab === 'chat'}
            ready={canTranscribe}
            handsFree={handsFree}
            focusRequest={focusStage}
            onShown={onStageShown}
            onOpenSettings={() => setTab('brain')}
            onAction={handleAction}
            mini={stageMini}
          />
        )}
      </div>

      <div
        role="tabpanel"
        id={`${id}-panel-brain`}
        aria-labelledby={`${id}-tab-brain`}
        className="assistant-panel"
        hidden={tab !== 'brain'}>
        <div className="screen-body">
          <p className="lead">{strings.brain.lead}</p>
          {setupTarget && <button type="button" className="button" onClick={() => go('chat')}>{strings.brain.resumeSetup}</button>}
          {brain.loadError ? (
            <Notice tone="error" title={strings.brain.loadError}>
              {brain.loadError}
            </Notice>
          ) : (
            <>
              {!loaded ? (
                <Spinner size={18} />
              ) : (
                <>
                  <AssistantSettingsTab brain={brain} install={install} setupTarget={setupTarget} focusSection={focusSection} />
                  {(codex || workspace) && <DeveloperPanel workspace={workspace} onChange={setWorkspace} />}
                </>
              )}
            </>
          )}
        </div>
      </div>

      <div
        role="tabpanel"
        id={`${id}-panel-agents`}
        aria-labelledby={`${id}-tab-agents`}
        className="assistant-panel"
        hidden={tab !== 'agents'}>
        <div className="screen-body">
          <AgentsPanel active={active && tab === 'agents'} clones={clones} models={models} voices={voices} />
        </div>
      </div>
    </div>
  );
}
