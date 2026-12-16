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

import {useCallback, useEffect, useRef, useState, type KeyboardEvent} from 'react';
import {
  closePageTab,
  closePageView,
  getPageView,
  onPageViewChanged,
  openPageInBrowser,
  pageGo,
  setPageFrame,
  setPageInFront,
  setSiteSession,
  showPageTab,
  type PageFrame,
  type PageNotice,
  type PageTab,
  type PageTabTask,
  type PageView,
} from '../../lib/api';
import {isTauri} from '../../lib/env';
import {pageFrame} from '../../lib/pageLayout';
import {useBackendEvent} from '../../lib/hooks';
import {Icon, Spinner} from '../../components/Icon';
import {strings} from '../../i18n';

const t = strings.pageView;

/** The page the assistant shows in place of its view, kept in step with the backend. */
export function usePageView(): PageView {
  const [view, setView] = useState<PageView>({state: 'closed'});
  useEffect(() => {
    getPageView()
      .then(setView)
      .catch(() => setView({state: 'closed'}));
  }, []);
  useBackendEvent(onPageViewChanged, setView);
  return view;
}

/** A dialog of the app is open: the page (a native view above the window) must not cover it. */
const dialogOpen = () => document.querySelector('dialog[open]') !== null;

const sameFrame = (a: PageFrame | null, b: PageFrame | null) =>
  a === b ||
  (a !== null &&
    b !== null &&
    a.x === b.x &&
    a.y === b.y &&
    a.width === b.width &&
    a.height === b.height);

function noticeText(n: PageNotice): string {
  const host = n.host ?? t.someSite;
  if (n.kind === 'download') return n.reason === 'failed' ? t.downloadFailed : t.download;
  if (n.kind === 'popup') return t.popup;
  switch (n.reason) {
    case 'private':
      return t.blocked.private(host);
    case 'scheme':
      return t.blocked.scheme;
    case 'credentials':
      return t.blocked.credentials;
    case 'unresolved':
      return t.blocked.unresolved(host);
    default:
      return t.blocked.invalid;
  }
}

function taskText(task: PageTabTask): string {
  switch (task) {
    case 'watching':
      return t.tabTask.watching;
    case 'auto-replying':
      return t.tabTask.autoReplying;
    case 'outreach':
      return t.tabTask.outreach;
  }
}

/**
 * The page view's tabs, drawn by the app (never by a page): first the
 * assistant's own tab, always there and never closed (chosen, the stage
 * takes the page's place), then one per page. A page tab's badge says what
 * the task holding it does, and its close button says when it stops one.
 * `assistantShown`: the stage is in front (the page's `stageFirst`).
 */
export function PageTabs({tabs, assistantShown}: {tabs: PageTab[]; assistantShown: boolean}) {
  return (
    <div className="page-tabs" role="tablist" aria-label={t.tabs}>
      <div className={assistantShown ? 'page-tab is-shown is-assistant' : 'page-tab is-assistant'}>
        <button
          type="button"
          role="tab"
          aria-selected={assistantShown}
          className="page-tab-button"
          onClick={() => {
            if (!assistantShown) void setPageInFront(false).catch(() => undefined);
          }}>
          <span className="page-tab-host">{t.assistantTab}</span>
        </button>
      </div>
      {tabs.map((tab) => {
        const shown = tab.shown && !assistantShown;
        const task = tab.task ? taskText(tab.task) : null;
        const closeLabel = task ? t.closeTaskTab(tab.host, task) : t.closeTab(tab.host);
        return (
          <div key={tab.id} className={shown ? 'page-tab is-shown' : 'page-tab'}>
            <button
              type="button"
              role="tab"
              aria-selected={shown}
              className="page-tab-button"
              title={tab.title ? `${tab.host} — ${tab.title}` : tab.host}
              onClick={() => {
                if (!shown) void showPageTab(tab.id).catch(() => undefined);
              }}>
              {tab.loading && <Spinner size={11} />}
              <span className="page-tab-host">{tab.host}</span>
              {task && <span className="page-tab-badge">{task}</span>}
            </button>
            <button
              type="button"
              className="page-tab-close"
              title={closeLabel}
              aria-label={closeLabel}
              onClick={() => void closePageTab(tab.id).catch(() => undefined)}>
              <Icon name="close" size={12} />
            </button>
          </div>
        );
      })}
    </div>
  );
}

/**
 * The web page in place of the assistant view: a bar drawn by the app (the
 * site's address, always visible, with a lock or "Not secure"; back,
 * forward, reload, open in the browser, close), and below it the area the
 * page's own webview covers. That webview is a native view laid over the
 * window, so this component reports where the area is (`setPageFrame`) as
 * the layout moves, and hides the page (`null`) while the tab is not shown
 * or any dialog is open. In a narrow window the left of the bar is kept
 * free for the assistant's small presence (the stage frame, placed there by
 * `StagePanel`); in a wide one (`side`) the assistant's panel is beside the
 * page and the page keeps its frame while a step waits.
 */
export function PagePanel({
  view,
  active,
  side = false,
}: {
  view: Extract<PageView, {state: 'open'}>;
  /** The Conversation tab is on screen. */
  active: boolean;
  /** The assistant's panel is beside the page (not in the bar's slot), and a step never hides the page. */
  side?: boolean;
}) {
  const area = useRef<HTMLDivElement>(null);
  const sent = useRef<PageFrame | null | undefined>(undefined);
  const [covered, setCovered] = useState(false);
  const [dismissed, setDismissed] = useState(0);

  const report = useCallback(() => {
    const el = area.current;
    const blocked = !active || dialogOpen();
    setCovered(active && blocked);
    const frame: PageFrame | null = pageFrame(el ? el.getBoundingClientRect() : null, !blocked);
    if (sent.current !== undefined && sameFrame(sent.current, frame)) return;
    sent.current = frame;
    setPageFrame(frame).catch(() => {
      sent.current = undefined;
    });
  }, [active]);

  useEffect(() => {
    report();
    const el = area.current;
    const ro = new ResizeObserver(report);
    if (el) ro.observe(el);
    // Dialogs opening or closing, banners pushing the screen down.
    const mo = new MutationObserver(report);
    mo.observe(document.body, {subtree: true, childList: true, attributes: true, attributeFilter: ['open', 'hidden']});
    window.addEventListener('resize', report);
    // A move that changes no size (a banner above) is caught here.
    const id = setInterval(report, 300);
    return () => {
      ro.disconnect();
      mo.disconnect();
      window.removeEventListener('resize', report);
      clearInterval(id);
    };
  }, [report]);

  // Leaving: the page hides (the backend keeps it until it is closed).
  useEffect(
    () => () => {
      sent.current = undefined;
      void setPageFrame(null).catch(() => undefined);
    },
    [],
  );

  const close = () => void closePageView().catch(() => undefined);
  const onBarKey = (e: KeyboardEvent) => {
    if (e.key !== 'Escape') return;
    e.preventDefault();
    close();
  };

  const {address} = view;
  const notice = view.notice && view.notice.at > dismissed ? view.notice : null;
  return (
    <section className="page-view" aria-label={t.region}>
      <div className="page-bar" onKeyDown={onBarKey}>
        {!side && <div className="page-bar-mini" aria-hidden="true" />}
        <div className="page-address" title={view.url}>
          <span
            className={address.secure ? 'page-lock is-secure' : 'page-lock is-insecure'}
            title={address.secure ? t.secure : t.notSecure}>
            <Icon name={address.secure ? 'lock' : 'lockOpen'} size={15} />
            {!address.secure && <span className="page-insecure-label">{t.notSecure}</span>}
            <span className="visually-hidden">{address.secure ? t.secure : ''}</span>
          </span>
          <span className="page-host">{address.host}</span>
          {address.idn && (
            <span className="page-ascii" title={`${t.idn} ${address.ascii}`}>
              <span className="visually-hidden">{t.idn}</span>
              {address.ascii}
            </span>
          )}
          {view.title && <span className="page-title">{view.title}</span>}
          {view.loading && (
            <span className="page-loading" role="status" aria-label={t.loading}>
              <Spinner size={13} />
            </span>
          )}
        </div>
        <div className="page-actions">
          <button type="button" className="button button-ghost button-small page-icon" title={t.back} aria-label={t.back} onClick={() => void pageGo('back')}>
            <Icon name="back" size={16} />
          </button>
          <button type="button" className="button button-ghost button-small page-icon" title={t.forward} aria-label={t.forward} onClick={() => void pageGo('forward')}>
            <Icon name="forward" size={16} />
          </button>
          <button type="button" className="button button-ghost button-small page-icon" title={t.reload} aria-label={t.reload} onClick={() => void pageGo('reload')}>
            <Icon name="refresh" size={16} />
          </button>
          {view.session !== 'unavailable' && (
            <button
              type="button"
              className={view.session === 'kept' ? 'button button-small page-session is-kept' : 'button button-ghost button-small page-session'}
              aria-pressed={view.session === 'kept'}
              title={view.session === 'kept' ? t.sessionKept : t.keepSessionHelp(address.host)}
              onClick={() => void setSiteSession(view.session !== 'kept').catch(() => undefined)}>
              <Icon name={view.session === 'kept' ? 'lock' : 'lockOpen'} size={15} />
              {view.session === 'kept' ? t.forgetSession : t.keepSession}
            </button>
          )}
          <button type="button" className="button button-ghost button-small page-icon" title={t.openInBrowser} aria-label={t.openInBrowser} onClick={() => void openPageInBrowser()}>
            <Icon name="external" size={16} />
          </button>
          <button type="button" className="button button-small page-close" title={t.closeTitle} onClick={close}>
            <Icon name="close" size={15} />
            {t.close}
          </button>
        </div>
      </div>
      <PageTabs tabs={view.tabs} assistantShown={false} />
      {view.stepWaiting && !view.stageFirst && !side && (
        <div className="page-notice" role="status">
          <Icon name="alert" size={15} />
          <span>{t.stepWaiting}</span>
          <button type="button" className="button button-small" onClick={() => void setPageInFront(false).catch(() => undefined)}>
            {t.backToStep}
          </button>
        </div>
      )}
      {notice && (
        <div className="page-notice" role="status">
          <Icon name="alert" size={15} />
          <span>{noticeText(notice)}</span>
          <button type="button" className="button button-ghost button-small" onClick={() => setDismissed(notice.at)}>
            {t.dismiss}
          </button>
        </div>
      )}
      <div ref={area} className="page-area">
        {covered && <p className="page-covered muted">{t.hidden}</p>}
        {!isTauri && <p className="page-covered muted">{t.unsupported}</p>}
      </div>
    </section>
  );
}
