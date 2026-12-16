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
import {getStageEmbed, onStageChanged, retryStage, type StageEmbed} from '../../lib/api';
import {errorMessage} from '../../lib/format';
import {useBackendEvent} from '../../lib/hooks';
import {Spinner} from '../../components/Icon';
import {Notice} from '../../components/Notice';
import {locale, strings} from '../../i18n';
import type {HandsFree} from './useHandsFree';

const t = strings.stagePanel;

export type AssistantAction = 'voices' | 'generate' | 'whatsapp' | 'projects';

const ASSISTANT_ACTIONS = new Set<AssistantAction>(['voices', 'generate', 'whatsapp', 'projects']);

/**
 * The frame's address with `?ui=` (the window's interface language): the
 * page's own words and direction follow the app's, OS-derived ones included,
 * which the host does not know. The fragment (the token) is kept as it is.
 */
const withUiLocale = (url: string, extra?: Record<string, string>) => {
  try {
    const u = new URL(url);
    u.searchParams.set('ui', locale);
    for (const [k, v] of Object.entries(extra ?? {})) u.searchParams.set(k, v);
    return u.toString();
  } catch {
    return url;
  }
};

/**
 * The stage's voice animation alone, for a place outside the stage's own
 * frame (the wizard's title line): a second frame on the same page in its
 * compact look (`?mini=1`: the presence only, still the press control,
 * following the same events; `docs/stage.md`, change 60). The stage frame
 * beside it is then given `presence="outside"` and draws none. Nothing
 * while the stage is not ready: the stage frame says why.
 */
export function StagePresence({className}: {className?: string}) {
  const [embed, setEmbed] = useState<StageEmbed | null>(null);
  const load = useCallback(() => {
    getStageEmbed()
      .then(setEmbed)
      .catch(() => setEmbed(null));
  }, []);
  useEffect(load, [load]);
  useBackendEvent(onStageChanged, load);
  useEffect(() => {
    if (embed?.state !== 'starting') return;
    const id = setTimeout(load, 500);
    return () => clearTimeout(id);
  }, [embed, load]);
  if (embed?.state !== 'ready') return null;
  return (
    <iframe
      key={embed.url}
      className={className ? `stage-presence-frame ${className}` : 'stage-presence-frame'}
      aria-label={t.presenceTitle}
      src={withUiLocale(embed.url, {mini: '1'})}
      referrerPolicy="no-referrer"
    />
  );
}

/**
 * The conversation: the stage page itself (`docs/stage.md`), served by the
 * app on 127.0.0.1 and shown in a frame, so the app and the browser have
 * one interface. The page holds the voice animation, the scenes, the
 * approval cards and the captions; it talks to the host over its own
 * WebSocket, with the token the frame's address carries in its fragment
 * (never in this app's own address, storage or logs). When the stage is off
 * or could not start, the tab says why, with a way to fix it.
 *
 * While a web page is shown in place of the assistant view (`mini`), the
 * same frame (never reloaded: it stays connected) shrinks to the left of the
 * page's bar, and the page inside is told to draw only the voice animation,
 * still the press control; its approval cards are left to the app's banners.
 *
 * While shown with voice input available, hands-free listening turns itself on,
 * unless the user paused it with a press on the voice animation (here or in
 * a browser: `userPaused` is the host's) or it failed (then it waits to be
 * resumed).
 */
export function StagePanel({
  active,
  ready,
  handsFree,
  focusRequest,
  onShown,
  onOpenSettings,
  onAction,
  mini = false,
  presence = 'inside',
}: {
  /** The tab is visible. */
  active: boolean;
  /** Voice input is available for setup or conversation. */
  ready: boolean;
  handsFree: HandsFree;
  /** Bumped to move the keyboard into the stage. */
  focusRequest: number;
  /** The stage itself is on screen (its approval cards with it). */
  onShown: (shown: boolean) => void;
  onOpenSettings: () => void;
  /** The user picked an entry from the stage's Actions card. */
  onAction?: (action: AssistantAction) => void;
  /** A web page is shown: only the small presence, in the page's bar. */
  mini?: boolean;
  /**
   * `outside`: the voice animation is drawn by a `StagePresence` elsewhere
   * on the screen, and this frame draws none.
   */
  presence?: 'inside' | 'outside';
}) {
  const [embed, setEmbed] = useState<StageEmbed | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [retrying, setRetrying] = useState(false);
  const frame = useRef<HTMLIFrameElement>(null);
  const loadedFrame = useRef<HTMLIFrameElement | null>(null);

  const load = useCallback(() => {
    getStageEmbed()
      .then((e) => {
        setEmbed(e);
        setError(null);
      })
      .catch((e) => setError(errorMessage(e)));
  }, []);
  useEffect(load, [load]);
  useBackendEvent(onStageChanged, load);
  // At launch the server may come a moment after the window.
  useEffect(() => {
    if (embed?.state !== 'starting') return;
    const id = setTimeout(load, 500);
    return () => clearTimeout(id);
  }, [embed, load]);

  const url = embed?.state === 'ready' ? embed.url : null;
  const shown = active && url !== null && !mini;
  useEffect(() => onShown(shown), [shown, onShown]);
  useEffect(() => () => onShown(false), [onShown]);

  // Listening follows the tab, as the voice view did.
  const {status, pending, error: hfError, setOn} = handsFree;
  useEffect(() => {
    if (!active || !ready || status.userPaused || pending || hfError || status.state !== 'off') return;
    setOn(true, true);
  }, [active, ready, status.userPaused, pending, hfError, status.state, setOn]);

  // Keys go to the frame's document only once it has the focus: Escape
  // (stop the answer), Space and Enter on the voice animation.
  useEffect(() => {
    if (focusRequest > 0 && shown) frame.current?.focus();
  }, [focusRequest, shown]);

  // The page draws its compact look on this message; a reload of the
  // frame asks again (`onLoad`). Only the stage's own origin gets it.
  const tellSize = useCallback(() => {
    if (!url || !frame.current || loadedFrame.current !== frame.current) return;
    frame.current.contentWindow?.postMessage({type: 'clone-studio:stage-size', mini}, new URL(url).origin);
  }, [url, mini]);
  useEffect(tellSize, [tellSize]);

  // Trusted action chosen from the stage's Actions card: verified by source
  // window and origin before dispatching inside the Assistant window.
  useEffect(() => {
    if (!url || !onAction) return;
    const expectedOrigin = new URL(url).origin;
    const onMessage = (e: MessageEvent) => {
      if (e.source !== frame.current?.contentWindow || e.origin !== expectedOrigin) return;
      const data = e.data as {type?: unknown; action?: unknown} | null;
      if (
        data &&
        data.type === 'clone-studio:assistant-action' &&
        typeof data.action === 'string' &&
        ASSISTANT_ACTIONS.has(data.action as AssistantAction)
      ) {
        onAction(data.action as AssistantAction);
      }
    };
    window.addEventListener('message', onMessage);
    return () => window.removeEventListener('message', onMessage);
  }, [url, onAction]);

  // A paste while the app's own shell has the focus on this tab (the frame
  // has not been clicked yet) is handed to the stage page, which uploads it
  // with its token like its own paste. Not from a text field, not while a
  // dialog is open; only to the stage's origin.
  useEffect(() => {
    if (!shown || !url) return;
    const onPaste = (e: ClipboardEvent) => {
      const target = e.target as HTMLElement | null;
      const editable =
        target?.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(target?.tagName ?? '');
      if (e.defaultPrevented || editable || document.querySelector('dialog[open]')) return;
      const win = frame.current?.contentWindow;
      const dt = e.clipboardData;
      if (!win || !dt) return;
      const image = Array.from(dt.files).find((f) => /^image\/(png|jpeg|webp|gif)$/.test(f.type))
        ?? Array.from(dt.items)
          .filter((i) => i.kind === 'file' && /^image\/(png|jpeg|webp|gif)$/.test(i.type))
          .map((i) => i.getAsFile())
          .find((f): f is File => f !== null);
      const text = dt.getData('text/plain');
      if (!image && !text.trim()) return;
      e.preventDefault();
      const origin = new URL(url).origin;
      if (image) win.postMessage({type: 'clone-studio:paste', blob: image, mime: image.type}, origin);
      else win.postMessage({type: 'clone-studio:paste', text}, origin);
      frame.current?.focus();
    };
    document.addEventListener('paste', onPaste);
    return () => document.removeEventListener('paste', onPaste);
  }, [shown, url]);

  const retry = () => {
    setRetrying(true);
    retryStage()
      .then(setEmbed)
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setRetrying(false));
  };

  const explain = (title: string, body: string, canRetry: boolean) => (
    <div className="screen-body stage-explain">
      <Notice
        tone={canRetry ? 'error' : 'info'}
        title={title}
        action={
          <span className="stage-explain-actions">
            {canRetry && (
              <button type="button" className="button" onClick={retry} disabled={retrying}>
                {retrying && <Spinner size={14} />}
                {t.retry}
              </button>
            )}
            <button type="button" className="button button-ghost" onClick={onOpenSettings}>
              {t.openSettings}
            </button>
          </span>
        }>
        {body}
      </Notice>
    </div>
  );

  if (error) return explain(t.failedTitle, t.failedBody(error), true);
  if (!embed || embed.state === 'starting') {
    return (
      <div className="centered" role="status">
        <Spinner size={20} />
        <span>{t.starting}</span>
      </div>
    );
  }
  if (embed.state === 'off') return explain(t.offTitle, t.offBody, false);
  if (embed.state === 'failed') return explain(t.failedTitle, t.failedBody(embed.reason), true);
  return (
    <iframe
      key={embed.url}
      ref={frame}
      className={mini ? 'stage-frame is-mini' : 'stage-frame'}
      onLoad={({currentTarget}) => {
        // The initial about:blank inherits the app origin. Only the loaded
        // cross-origin stage document can receive the targeted size message.
        if (currentTarget.contentDocument) return;
        loadedFrame.current = currentTarget;
        tellSize();
      }}
      // Named for assistive technology only: WebKit shows a frame's
      // `title` as a tooltip wherever the page beneath sets none, over the
      // step's own buttons in the narrow side panel.
      aria-label={t.frameTitle}
      src={withUiLocale(embed.url, presence === 'outside' ? {presence: 'out'} : undefined)}
      // The page reads the token from the fragment and sends no referrer.
      referrerPolicy="no-referrer"
      // Its "Copy" buttons (commands to paste in a terminal), and the
      // Paste button of a link field (a click; the app reads the clipboard
      // itself when the frame may not).
      allow="clipboard-read; clipboard-write"
    />
  );
}
