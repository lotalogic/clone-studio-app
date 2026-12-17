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

/**
 * The page: one presence, one scene, the trusted layer, captions, toasts
 * and the connection's state. Holds no application state of its own: the
 * scene and the presence are what the host last said.
 */
import {downloadPercent} from '../../src/lib/installation';
import {decodeBands} from './bands';
import {embedded, type ConnStatus, type Transport} from './connection';
import {setLocale, t} from './i18n';
import {ModelCardsBar} from './models';
import {brainAbout} from './presence/brain';
import {PresenceControl} from './presence/control';
import {StageAudio} from './presence/feed';
import {PresenceView} from './presence/view';
import {
  IGNORED_ACTION_ID,
  MODELS_ACTION_ID,
  PRESENCE_ID,
  PRESENCE_STATES,
  PRESENCE_STYLES,
  WORK_ACTION_ID,
  type CaptionMsg,
  type ClientMessage,
  type IgnoredMsg,
  type ModelCardKind,
  type PresenceState,
  type ServerMessage,
  type StageNode,
  type ToastMsg,
} from './protocol';
import {Renderer} from './render';
import {SandboxHost} from './sandbox';
import {SceneStore} from './scene';
import {IGNORED_MS, IGNORED_OFFER_MS, ignoredAction, ignoredText} from './ignored';
import {sizeMessage} from './size';
import {forwardedPaste, isEditable, readTransfer, MAX_IMAGE_BYTES, type PasteIO, type Pasted} from './paste';
import {h, setText} from './blocks/dom';
import {icon} from './blocks/icons';

/** `?ui=ja`: the interface language the app's frame passes (`StagePanel`). */
const uiParam = () =>
  typeof location === 'undefined' ? null : new URLSearchParams(location.search).get('ui');

const CAPTION_HOLD_MS = 6000;
const TOAST_MS = 4000;
const MAX_TOASTS = 3;

export class StageApp {
  readonly audio = new StageAudio();
  readonly presence: PresenceView;
  /** The presence as the stop / pause / resume control. */
  readonly control: PresenceControl;
  readonly store = new SceneStore();
  private renderer: Renderer;
  private sandbox: SandboxHost;
  private transport: Transport | null = null;
  /** Uploads pastes and fetches pasted images (absent: pasting does nothing). */
  private pasteIO: PasteIO | null = null;
  private resyncing = false;
  private lastRootId: string | null = null;

  private root = h('div', {class: 'stage', 'data-mode': 'empty'});
  private fill = h('div', {class: 'stage-fill'});
  private fillSlot = h('div', {class: 'stage-fill-presence'});
  private modelsBar: ModelCardsBar;
  private modelLoadTimer: ReturnType<typeof setTimeout> | null = null;
  private hasModels = false;
  private setupLoading: HTMLElement | null = null;
  private sceneEl = h('main', {class: 'stage-scene', tabindex: -1});
  private corner = h('div', {class: 'stage-corner'});
  private presenceLabel = h('span', {class: 'visually-hidden', role: 'status'});
  /** What the `tool` state is about (spoken status only). */
  private activity: 'web' | undefined = undefined;
  private captions = h('div', {class: 'stage-captions', 'aria-hidden': 'true'});
  private captionLive = h('div', {class: 'visually-hidden', 'aria-live': 'polite'});
  private captionEls = {user: h('p', {class: 'caption role-user'}), assistant: h('p', {class: 'caption role-assistant'})};
  private captionTimers: Record<'user' | 'assistant', ReturnType<typeof setTimeout> | null> = {user: null, assistant: null};
  private installLabel = h('span', {role: 'status'});
  private installBar = h('progress', {max: 100});
  private installDetail = h('small');
  private install = h('details', {class: 'stage-install', open: true, hidden: true}, h('summary', {}, this.installLabel), this.installBar, this.installDetail);
  // Work going on in the background: the install strip's look, with optional
  // host Edit / Stop buttons (`host-work` `press` `"edit"` / `"stop"`).
  private workLabel = h('span', {class: 'stage-work-label', role: 'status'});
  private workEdit = h('button', {type: 'button', class: 'stage-work-stop stage-work-edit', hidden: true});
  private workStop = h('button', {type: 'button', class: 'stage-work-stop', hidden: true});
  private workActions = h('span', {class: 'stage-work-actions'}, this.workEdit, this.workStop);
  private workBar = h('progress', {max: 100});
  private work = h('details', {class: 'stage-install stage-work', open: true, hidden: true}, h('summary', {}, this.workLabel, this.workActions), this.workBar);
  private activeVoiceText = h('span', {class: 'stage-active-voice-text'});
  private activeVoiceClose = h('button', {type: 'button', class: 'stage-active-voice-close'}, '×');
  private activeVoiceBanner = h('div', {class: 'stage-active-voice', role: 'status', hidden: true}, this.activeVoiceText, this.activeVoiceClose);
  private activeVoiceName: string | null = null;
  private volumeName = h('label', {for: 'system-output-level'});
  private level = h('input', {id: 'system-output-level', type: 'range', min: 0, max: 100, step: 1});
  private levelText = h('output', {for: 'system-output-level'});
  private volumeClose = h('button', {type: 'button'}, '×');
  private volume = h('section', {class: 'stage-volume', hidden: true}, this.volumeName, this.volumeClose, this.level, this.levelText);
  /** The session's back and forward (the host says when each can move). */
  private navBack = h('button', {type: 'button', class: 'stage-nav-btn', disabled: true});
  private navForward = h('button', {type: 'button', class: 'stage-nav-btn', disabled: true});
  private nav = h('nav', {class: 'stage-nav', hidden: true}, this.navBack, this.navForward);
  private installRevision = 0;
  /** The last install status shown in the strip, while it runs. */
  private installModel: string | null = null;
  private sessionId = '';
  private toasts = h('div', {class: 'stage-toasts', role: 'status', 'aria-live': 'polite'});
  private conn = h('div', {class: 'stage-conn', role: 'status', hidden: true});
  private trustedEl = h('div', {class: 'trusted-layer', hidden: true});
  /** The waiting list: a red badge that opens the set-aside questions and messages. */
  private pendingBadge = h('button', {type: 'button', class: 'stage-pending-badge', hidden: true});
  private pendingHeading = h('h2', {class: 'stage-pending-heading', id: 'stage-pending-heading'});
  private pendingClose = h('button', {type: 'button', class: 'stage-pending-close'});
  private pendingBody = h('div', {class: 'stage-pending-body'});
  private pendingLayer = h(
    'div',
    {class: 'trusted-layer stage-pending-layer', hidden: true},
    h(
      'div',
      {class: 'trusted-dialog', role: 'dialog', 'aria-labelledby': 'stage-pending-heading'},
      Renderer.sealed(),
      h('div', {class: 'trusted-body'}, h('div', {class: 'stage-pending-top'}, this.pendingHeading, this.pendingClose), this.pendingBody),
    ),
  );
  private actionsOpen = false;
  private actionsTitle = h('h2', {class: 'b-card-title', id: 'stage-actions-heading'});
  private actionsTopClose = h('button', {type: 'button', class: 'b-card-close'});
  private actionsQuestion = h('p', {class: 'b-choice-question'});
  private actionsOpts = h('div', {class: 'b-choice-options'});
  private actionsBottomClose = h('button', {type: 'button', class: 'btn tone-secondary'});
  private actionsEl = h(
    'div',
    {class: 'stage-scene stage-actions-scene', hidden: true},
    h(
      'section',
      {
        class: 'b-card tone-neutral look-plain',
        'aria-labelledby': 'stage-actions-heading',
        'data-dismissible': '1',
      },
      h('div', {class: 'b-card-head'}, this.actionsTitle, this.actionsTopClose),
      h(
        'div',
        {class: 'b-card-body'},
        h('div', {class: 'b-choice layout-cards', role: 'group'}, this.actionsQuestion, this.actionsOpts),
        h('div', {class: 'b-stack dir-row gap-md align-between'}, this.actionsBottomClose),
      ),
    ),
  );
  /**
   * The compact look: only the presence, filling the page, still the press
   * control. The app asks for it while a web page takes the assistant's
   * place and this frame is a small tile in the page's bar (a message from
   * the parent window); `?mini=1` asks for it too (checks, shots).
   */
  private mini = false;
  /**
   * The presence is drawn elsewhere (`?presence=out`, change 60): the app
   * frames a second copy of this page in its compact look beside its own
   * title, and this one draws none, in the corner or filling the page, and
   * keeps no room for it above the scene.
   */
  private readonly presenceOut =
    typeof location !== 'undefined' && new URLSearchParams(location.search).get('presence') === 'out';

  constructor(mount: HTMLElement) {
    setLocale(uiParam(), navigator.language);
    this.presence = new PresenceView(this.audio);
    this.modelsBar = new ModelCardsBar(
      (kind) => {
        this.setModelLoading(kind);
        this.send({type: 'event', rev: this.store.rev, id: MODELS_ACTION_ID, name: 'press', value: kind});
      },
      () => this.openActions(!this.actionsOpen),
    );
    const closeSvg = icon('close', 22);
    if (closeSvg) this.actionsTopClose.append(closeSvg);
    this.renderActionsMenu();
    this.actionsTopClose.addEventListener('click', () => this.openActions(false));
    this.actionsBottomClose.addEventListener('click', () => this.openActions(false));
    this.fill.append(this.modelsBar.el, this.fillSlot);
    this.control = new PresenceControl(this.presence.el, {
      send: (a) => this.send({type: 'event', rev: this.store.rev, id: PRESENCE_ID, name: 'press', value: a}),
      show: (s) => this.showPresence(s),
    });
    this.sandbox = new SandboxHost((m) => this.send({type: 'custom', id: m.id, name: m.name, value: m.value}));
    this.renderer = new Renderer(this.sceneEl, this.trustedEl, {
      emit: (id, name, value) => this.send({type: 'event', rev: this.store.rev, id, name, value}),
      audio: this.audio,
      sandbox: this.sandbox,
      pasteImage: (id) => this.pasteIO?.image(id) ?? Promise.resolve(null),
    });
    this.level.addEventListener('input', () => setText(this.levelText, this.level.value + ' %'));
    this.level.addEventListener('change', () => this.send({type: 'event', rev: this.store.rev, id: 'host-output-volume', name: 'change', value: this.level.valueAsNumber}));
    this.volumeClose.addEventListener('click', () => this.send({type: 'event', rev: this.store.rev, id: 'host-output-volume', name: 'dismiss'}));
    this.activeVoiceClose.addEventListener('click', () => this.send({type: 'event', rev: this.store.rev, id: 'host-active-voice', name: 'dismiss'}));
    this.pendingBadge.addEventListener('click', () => this.openPending(this.pendingLayer.hidden !== false));
    this.pendingClose.addEventListener('click', () => this.openPending(false));
    this.pendingLayer.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        this.openPending(false);
      }
    });
    this.workEdit.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      this.send({type: 'event', rev: this.store.rev, id: WORK_ACTION_ID, name: 'press', value: 'edit'});
    });
    this.workStop.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      this.send({type: 'event', rev: this.store.rev, id: WORK_ACTION_ID, name: 'press', value: 'stop'});
    });
    this.work.addEventListener('toggle', () => this.syncTopInset());
    this.install.addEventListener('toggle', () => this.syncTopInset());
    this.activeVoiceBanner.addEventListener('mouseenter', () => this.syncActiveVoiceTruncation());
    this.activeVoiceBanner.addEventListener('focusin', () => this.syncActiveVoiceTruncation());
    window.addEventListener('resize', () => {
      this.syncActiveVoiceTruncation();
      this.syncTopInset();
    });
    const backIcon = icon('back', 18);
    const forwardIcon = icon('forward', 18);
    if (backIcon) this.navBack.append(backIcon);
    if (forwardIcon) this.navForward.append(forwardIcon);
    this.navBack.addEventListener('click', () => this.go('back'));
    this.navForward.addEventListener('click', () => this.go('forward'));
    // Cmd/Alt + arrows while the stage has the keyboard and no field is edited.
    document.addEventListener('keydown', (e) => {
      if (e.defaultPrevented || !(e.metaKey || e.altKey) || e.ctrlKey || e.shiftKey) return;
      if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
      if (isEditable(document.activeElement)) return;
      const rtl = document.documentElement.dir === 'rtl';
      const back = (e.key === 'ArrowLeft') !== rtl;
      if (back ? this.navBack.disabled : this.navForward.disabled) return;
      e.preventDefault();
      this.go(back ? 'back' : 'forward');
    });
    this.captions.append(this.captionEls.user, this.captionEls.assistant);
    this.root.append(
      this.fill,
      // In the flow above the scene: the strips push the scene down and
      // never cover it.
      this.activeVoiceBanner,
      this.install,
      this.work,
      this.sceneEl,
      this.actionsEl,
      this.corner,
      this.presenceLabel,
      this.captions,
      this.captionLive,
      this.toasts,
      this.volume,
      this.nav,
      this.conn,
      this.pendingBadge,
      this.pendingLayer,
      this.trustedEl,
    );
    mount.replaceChildren(this.root);
    if (this.presenceOut) {
      this.root.dataset.presenceOut = '';
      // The setup frame can connect before the provider list exists.
      this.setupLoading = h('div', {class: 'stage-setup-loading', role: 'status'}, t().state.loading);
      this.root.append(this.setupLoading);
    }
    this.placePresence(null);
    this.setPresence('idle');

    // Escape: a block holding focus (a confirm, a dismissible card) and the
    // approval cards keep it; then it stops a running answer (never pauses
    // listening: a stray key must not close the microphone); then the last
    // dismissible card.
    document.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape' || e.defaultPrevented) return;
      if (this.actionsOpen) {
        e.preventDefault();
        this.openActions(false);
        return;
      }
      if (this.renderer.escape(false) || this.control.escape(e) || this.renderer.escape(true)) e.preventDefault();
    });
    window.matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => this.themeChanged());
    this.applyTheme('auto');

    if (new URLSearchParams(location.search).get('mini') === '1') this.setMini(true);
    // From the window framing this page only (the app: `frame-ancestors`
    // names no one else). It changes the layout and nothing more.
    window.addEventListener('message', (e) => {
      const mini = sizeMessage(e.data, e.source === window.parent, embedded);
      if (mini !== null) this.setMini(mini);
      // A paste the app's window received while its own shell had the
      // focus on this tab, forwarded here (from the parent only).
      const fwd = forwardedPaste(e.data, e.source === window.parent, embedded);
      if (fwd) void this.paste(fwd);
    });

    // Paste and drop: given to the assistant, unless a text field has the
    // focus (then it is that field's ordinary paste).
    document.addEventListener('paste', (e) => {
      if (e.defaultPrevented || isEditable(e.target) || isEditable(document.activeElement)) return;
      const p = readTransfer(e.clipboardData);
      if (!p) return;
      e.preventDefault();
      void this.paste(p);
    });
    this.root.addEventListener('dragover', (e) => {
      const types = Array.from(e.dataTransfer?.types ?? []);
      if (!types.some((t) => t === 'Files' || t === 'text/plain' || t === 'text/uri-list')) return;
      if (isEditable(e.target)) return;
      e.preventDefault();
      this.root.classList.add('is-dropping');
    });
    this.root.addEventListener('dragleave', () => this.root.classList.remove('is-dropping'));
    this.root.addEventListener('drop', (e) => {
      this.root.classList.remove('is-dropping');
      if (isEditable(e.target)) return;
      const p = readTransfer(e.dataTransfer);
      if (!p) return;
      e.preventDefault();
      void this.paste(p);
    });
  }

  /** Where pastes go (the host's upload route, with the token). */
  setPasteIO(io: PasteIO) {
    this.pasteIO = io;
  }

  /** Uploads a paste, then tells the host on the socket. Only a user's gesture calls this. */
  async paste(p: Pasted) {
    if (!this.pasteIO || this.mini) return;
    if (p.kind === 'image' && p.blob.size > MAX_IMAGE_BYTES) {
      this.toast({type: 'toast', tone: 'warning', text: t().pasteRefused('> 12 MB')});
      return;
    }
    const r = await this.pasteIO.upload(p);
    if ('id' in r) this.send({type: 'paste', id: r.id});
    else this.toast({type: 'toast', tone: 'warning', text: r.error ? t().pasteRefused(r.error) : t().pasteFailed});
  }

  /** The compact look on or off (see `mini`). */
  /** Back or forward in the session's history (the host decides). */
  private go(dir: 'back' | 'forward') {
    this.send({type: 'event', rev: this.store.rev, id: 'host-nav', name: 'press', value: dir});
  }

  setMini(on: boolean) {
    if (on === this.mini) return;
    this.mini = on;
    if (on) this.root.dataset.size = 'mini';
    else delete this.root.dataset.size;
    this.renderScene(false);
  }

  connect(transport: Transport) {
    this.transport = transport;
    transport.start();
  }

  send(m: ClientMessage) {
    this.transport?.send(m);
  }

  onStatus(s: ConnStatus) {
    const words: Partial<Record<ConnStatus, string>> = {
      connecting: t().connecting,
      reconnecting: t().reconnecting,
      refused: t().refused,
      closed: t().disconnected,
      'no-token': t().noToken,
    };
    const text = words[s];
    this.conn.hidden = !text;
    this.conn.dataset.status = s;
    setText(this.conn, text ?? '');
    this.root.classList.toggle('is-offline', s !== 'open');
    if (s !== 'open') this.setModelLoading(null);
  }

  private setModelLoading(kind: ModelCardKind | null) {
    if (this.modelLoadTimer) {
      clearTimeout(this.modelLoadTimer);
      this.modelLoadTimer = null;
    }
    this.modelsBar.setLoading(kind);
    if (kind !== null) {
      this.modelLoadTimer = setTimeout(() => {
        this.modelLoadTimer = null;
        this.modelsBar.setLoading(null);
      }, 15_000);
    }
  }

  onMessage(m: ServerMessage) {
    switch (m.type) {
      case 'brain':
        this.hasModels = true;
        this.modelsBar.setBrain(m.brain);
        this.control.setAbout(brainAbout(m.brain));
        this.syncModelsVisibility(!!this.store.root);
        break;
      case 'models':
        this.hasModels = true;
        this.modelsBar.setModels(m.stt, m.tts);
        this.syncModelsVisibility(!!this.store.root);
        break;
      case 'welcome':
        this.setModelLoading(null);
        this.volume.hidden = true;
        if (m.sessionId !== this.sessionId) {
          this.sessionId = m.sessionId;
          this.installRevision = 0;
          this.install.hidden = true;
          this.work.hidden = true;
          this.setActiveVoice(null);
          this.syncTopInset();
          this.modelsBar.reset();
          this.hasModels = false;
        }
        // The page's words: the interface language, not the assistant's
        // (`m.locale`, that of the texts the host sends).
        setLocale(m.uiLocale, uiParam(), navigator.language);
        if (this.setupLoading) setText(this.setupLoading, t().state.loading);
        this.modelsBar.refreshLocale();
        this.renderActionsMenu();
        this.setActiveVoice(this.activeVoiceName);
        this.applyTheme(m.theme);
        this.resyncing = false;
        this.syncModelsVisibility(!!this.store.root);
        break;
      case 'scene':
        this.setModelLoading(null);
        this.resyncing = false;
        if (m.root && this.actionsOpen) {
          this.actionsOpen = false;
          this.actionsEl.hidden = true;
          this.modelsBar.setActionsExpanded(false);
        }
        this.store.onScene(m);
        this.renderScene(true);
        break;
      case 'patch': {
        if (this.resyncing) return;
        const r = this.store.onPatch(m);
        if (r.kind === 'applied') this.renderScene(false);
        else if (r.kind === 'resync') {
          console.warn(`stage: resync (${r.why})`);
          this.resyncing = true;
          this.send({type: 'resync'});
        }
        break;
      }
      case 'presence':
        this.activity = m.activity === 'web' ? 'web' : undefined;
        if ((PRESENCE_STYLES as readonly string[]).includes(m.style)) this.presence.setStyle(m.style);
        this.setPresence((PRESENCE_STATES as readonly string[]).includes(m.state) ? m.state : 'idle', m.style, m.press);
        break;
      case 'audio': {
        this.audio.onAudio(m);
        if (this.sandbox.count > 0) {
          const bands = decodeBands(m.bands);
          if (bands) this.sandbox.audio(m.source, bands, m.level);
        }
        break;
      }
      case 'nav':
        this.navBack.disabled = !m.back;
        this.navForward.disabled = !m.forward;
        this.navBack.setAttribute('aria-label', t().navBack);
        this.navBack.title = t().navBack;
        this.navForward.setAttribute('aria-label', t().navForward);
        this.navForward.title = t().navForward;
        this.nav.hidden = !m.back && !m.forward;
        break;
      case 'outputVolume':
        this.volume.hidden = m.percent === null;
        if (m.percent !== null) {
          setText(this.volumeName, t().volume);
          this.volumeClose.setAttribute('aria-label', t().close);
          if (!this.level.matches(':active')) {
            this.level.value = String(m.percent);
            setText(this.levelText, m.percent + ' %');
          }
        }
        break;
      case 'activeVoice':
        this.setActiveVoice(m.name);
        this.syncTopInset();
        break;
      case 'work':
        this.work.hidden = !m.label;
        setText(this.workLabel, m.label ?? '');
        this.workEdit.hidden = !m.editLabel;
        setText(this.workEdit, m.editLabel ?? '');
        this.workStop.hidden = !m.stopLabel;
        setText(this.workStop, m.stopLabel ?? '');
        this.workActions.hidden = !m.editLabel && !m.stopLabel;
        if (m.fraction === null) this.workBar.removeAttribute('value');
        else this.workBar.value = Math.floor(m.fraction * 100);
        this.workBar.setAttribute('aria-label', m.label ?? '');
        this.syncTopInset();
        break;
      case 'installation': {
        const s = m.status;
        if (s.revision <= this.installRevision) break;
        this.installRevision = s.revision;
        const label = t().install[s.phase];
        const text = `${s.name} · ${label}`;
        const done = ['installed', 'failed', 'cancelled'].includes(s.phase);
        this.installModel = done ? null : s.model;
        // A scene showing this install (the host's install scene, a
        // workflow step) has it: one display. Otherwise the compact strip,
        // inside the app's window too (the window's banner steps aside).
        this.install.hidden = done || this.sceneShowsInstall(s.model);
        this.syncTopInset();
        // Inside the window the outcome is the install scene's, else the
        // window's banner.
        if (done && embedded) break;
        if (done) {
          this.toast({type: 'toast', text: s.phase === 'failed' && s.detail ? `${text} · ${s.detail}` : text,
            tone: s.phase === 'installed' ? 'success' : s.phase === 'failed' ? 'danger' : 'neutral', ttlMs: 8000});
        } else {
          const percent = downloadPercent(s);
          setText(this.installLabel, text);
          if (percent === null) this.installBar.removeAttribute('value');
          else this.installBar.value = percent;
          this.installBar.setAttribute('aria-label', text);
          setText(this.installDetail, [percent === null ? '' : `${percent} %`, s.detail].filter(Boolean).join(' · '));
        }
        break;
      }
      case 'cards':
        this.renderer.renderCards(m.cards);
        break;
      case 'pending': {
        const n = m.items.length;
        setText(this.pendingBadge, m.badge);
        setText(this.pendingHeading, m.heading);
        this.pendingClose.textContent = '×';
        this.pendingClose.setAttribute('aria-label', t().close);
        this.renderer.renderPending(m.items, this.pendingBody);
        this.pendingBadge.hidden = n === 0;
        if (n === 0) this.openPending(false);
        break;
      }
      case 'focus':
        window.focus();
        break;
      case 'caption':
        this.caption(m);
        break;
      case 'toast':
        this.setModelLoading(null);
        this.toast(m);
        break;
      case 'ignored':
        this.ignored(m);
        break;
      case 'bye': {
        this.setModelLoading(null);
        // The user asked to hide the stage: the window the host opened
        // closes. Inside the app's window the page stays (it is the
        // Assistant tab) and reconnects.
        const hidden = m.reason === 'hidden' && !embedded;
        if (hidden) window.close();
        this.onStatus(hidden ? 'closed' : m.reason === 'unauthorized' || m.reason === 'replaced' ? 'refused' : 'reconnecting');
        break;
      }
    }
  }

  private setActiveVoice(name: string | null) {
    this.activeVoiceName = name;
    this.activeVoiceBanner.hidden = !name;
    if (name) {
      const label = t().usingVoice(name);
      setText(this.activeVoiceText, label);
      this.activeVoiceBanner.title = label;
      this.activeVoiceBanner.dataset.fullText = label;
      this.activeVoiceClose.setAttribute('aria-label', t().clearActiveVoice);
      this.activeVoiceClose.title = t().clearActiveVoice;
      if (typeof requestAnimationFrame === 'function') {
        requestAnimationFrame(() => this.syncActiveVoiceTruncation());
      }
    } else {
      this.activeVoiceBanner.removeAttribute('title');
      delete this.activeVoiceBanner.dataset.fullText;
      delete this.activeVoiceBanner.dataset.truncated;
    }
  }

  private syncActiveVoiceTruncation() {
    if (this.activeVoiceBanner.hidden) {
      delete this.activeVoiceBanner.dataset.truncated;
      return;
    }
    const truncated = this.activeVoiceText.scrollWidth > this.activeVoiceText.clientWidth;
    if (truncated) this.activeVoiceBanner.dataset.truncated = 'true';
    else delete this.activeVoiceBanner.dataset.truncated;
  }

  private setPresence(s: PresenceState, style?: string, press?: string) {
    this.control.fromServer(s, press);
    this.sandbox.setPresence(s, style ?? 'prism');
  }

  /** What the animation draws: the host's state, or the look of a press until the host answers. */
  private showPresence(s: PresenceState) {
    this.presence.setState(s);
    this.root.dataset.presence = s;
    setText(this.presenceLabel, s === 'tool' && this.activity === 'web' ? t().searchingWeb : t().state[s]);
  }

  /** The scene's progress block shows install `model` (the host's step). */
  private sceneShowsInstall(model: string): boolean {
    let found = false;
    const visit = (n: StageNode | null | undefined) => {
      if (!n || found) return;
      if (n.type === 'progress' && (n.props as {install?: unknown} | undefined)?.install === model) found = true;
      for (const c of n.children ?? []) visit(c);
    };
    visit(this.store.root);
    return found;
  }

  private renderScene(isScene: boolean) {
    const root = this.store.root;
    if (this.installModel !== null) this.install.hidden = this.sceneShowsInstall(this.installModel);
    document.title = this.store.title || 'Clone Studio';
    const rootId = root?.id ?? null;
    const fresh = isScene && rootId !== this.lastRootId;
    this.lastRootId = rootId;
    const out = this.renderer.render(root);
    if (root && this.setupLoading) {
      this.setupLoading.remove();
      this.setupLoading = null;
    }
    this.sceneEl.hidden = !root && this.actionsOpen;
    this.root.dataset.mode = root || this.actionsOpen ? 'scene' : 'empty';
    if (fresh && root) {
      // A short entrance for a new scene; patches never animate the whole page.
      this.sceneEl.classList.remove('swap');
      void this.sceneEl.offsetWidth;
      this.sceneEl.classList.add('swap');
      this.renderer.focusScene();
    }
    this.placePresence(root ? out.presenceSlot : null, !!root);
  }

  /** The one presence goes to the scene's slot, the corner, or the whole page. */
  private placePresence(slot: HTMLElement | null, hasScene = false) {
    hasScene = hasScene || this.actionsOpen;
    // Compact: the presence alone, whatever the scene.
    if (this.mini) {
      slot = null;
      hasScene = false;
    }
    const target = slot ?? (hasScene ? this.corner : this.fillSlot);
    if (this.presence.el.parentElement !== target) target.prepend(this.presence.el);
    this.corner.hidden = !hasScene || !!slot || (this.presenceOut && !this.mini);
    this.root.classList.toggle('has-corner', !this.corner.hidden);
    this.syncModelsVisibility(hasScene);
  }

  /** The model cards appear only over the full presence, never behind a scene or in compact/out modes. */
  private syncModelsVisibility(hasScene: boolean) {
    const hide = !this.hasModels || hasScene || this.mini || this.presenceOut;
    this.modelsBar.el.hidden = hide;
    if ((this.mini || !!this.store.root) && this.actionsOpen) {
      this.actionsOpen = false;
      this.actionsEl.hidden = true;
      this.modelsBar.setActionsExpanded(false);
    }
  }

  private renderActionsMenu() {
    const a = t().actions;
    setText(this.actionsTitle, a.title);
    this.actionsTopClose.setAttribute('aria-label', t().close);
    this.actionsTopClose.title = t().close;
    setText(this.actionsQuestion, a.heading);
    const closeBtnIcon = icon('close', 18);
    this.actionsBottomClose.replaceChildren(...(closeBtnIcon ? [closeBtnIcon] : []), document.createTextNode(t().close));
    const items: Array<{id: 'voices' | 'generate' | 'whatsapp' | 'projects'; iconName: string; title: string; hint: string}> = [
      {id: 'voices', iconName: 'voice', title: a.voices, hint: a.voicesHint},
      {id: 'generate', iconName: 'wave', title: a.generate, hint: a.generateHint},
      {id: 'whatsapp', iconName: 'dialogue', title: a.whatsapp, hint: a.whatsappHint},
      {id: 'projects', iconName: 'folder', title: a.projects, hint: a.projectsHint},
    ];
    this.actionsOpts.replaceChildren(
      ...items.map((item) => {
        const iconWrap = h('span', {class: 'b-option-icon', 'aria-hidden': 'true', 'data-icon': item.iconName});
        const svg = icon(item.iconName);
        if (svg) iconWrap.append(svg);
        const btn = h(
          'button',
          {type: 'button', class: 'b-option', 'data-action': item.id},
          iconWrap,
          h(
            'span',
            {class: 'b-option-text'},
            h('span', {class: 'b-option-head'}, h('span', {class: 'b-option-label'}, item.title)),
            h('span', {class: 'b-option-desc'}, item.hint),
          ),
        );
        btn.addEventListener('click', (e) => {
          if (!e.isTrusted) return;
          this.openActions(false);
          if (window.parent && window.parent !== window) {
            window.parent.postMessage({type: 'clone-studio:assistant-action', action: item.id}, '*');
          }
        });
        return btn;
      }),
    );
  }

  private openActions(open: boolean) {
    this.actionsOpen = open && !this.store.root && !this.mini;
    this.actionsEl.hidden = !this.actionsOpen;
    this.sceneEl.hidden = this.actionsOpen && !this.store.root;
    this.root.dataset.mode = this.store.root || this.actionsOpen ? 'scene' : 'empty';
    this.modelsBar.setActionsExpanded(this.actionsOpen);
    this.placePresence(null, !!this.store.root);
    if (this.actionsOpen) (this.actionsOpts.querySelector('button') as HTMLElement | null)?.focus();
    else if (document.activeElement && this.actionsEl.contains(document.activeElement)) this.modelsBar.focusActions();
  }

  /** Opens or closes the waiting list (the page's own state: nothing is sent). */
  private openPending(open: boolean) {
    this.pendingLayer.hidden = !open;
    this.pendingBadge.setAttribute('aria-expanded', String(open));
    if (open) (this.pendingLayer.querySelector('button, [tabindex]') as HTMLElement | null)?.focus();
    else if (document.activeElement && this.pendingLayer.contains(document.activeElement)) this.pendingBadge.focus();
  }

  private caption(m: CaptionMsg) {
    const el = this.captionEls[m.role];
    setText(el, m.text);
    el.classList.add('is-shown');
    el.classList.toggle('is-final', m.final);
    if (m.final && m.text) setText(this.captionLive, m.text);
    const timer = this.captionTimers[m.role];
    if (timer) clearTimeout(timer);
    this.captionTimers[m.role] = m.final
      ? setTimeout(() => el.classList.remove('is-shown'), CAPTION_HOLD_MS)
      : null;
  }

  /** The line for something heard and not acted on: one at a time, a repeat updates it with a count. */
  private ignoredEl: HTMLElement | null = null;
  private ignoredTimer: ReturnType<typeof setTimeout> | null = null;

  /** The words for an `ignored` message (exported logic: `ignoredText`). */
  private ignored(m: IgnoredMsg) {
    const text = ignoredText(m);
    if (!text) return;
    if (!this.ignoredEl || !this.ignoredEl.isConnected) {
      this.ignoredEl = h('div', {class: 'toast tone-neutral toast-ignored'});
      this.toasts.append(this.ignoredEl);
      while (this.toasts.children.length > MAX_TOASTS) this.toasts.firstElementChild?.remove();
    }
    this.ignoredEl.classList.remove('is-leaving');
    const el = this.ignoredEl;
    const leave = () => {
      el.classList.add('is-leaving');
      setTimeout(() => {
        el.remove();
        if (this.ignoredEl === el) this.ignoredEl = null;
      }, 300);
    };
    // A line offering an action (the voice filter off): a click only,
    // carrying the host's one-time nonce; a later line without the offer
    // replaces it.
    const action = ignoredAction(m);
    el.replaceChildren(h('span', {}, text));
    if (action) {
      const b = h('button', {type: 'button', class: 'btn small tone-secondary ignored-action'}, action.label);
      b.addEventListener('click', () => {
        this.send({type: 'event', rev: this.store.rev, id: IGNORED_ACTION_ID, name: 'press', value: action.nonce});
        if (this.ignoredTimer) clearTimeout(this.ignoredTimer);
        leave();
      });
      el.append(b);
    }
    if (this.ignoredTimer) clearTimeout(this.ignoredTimer);
    this.ignoredTimer = setTimeout(leave, action ? IGNORED_OFFER_MS : IGNORED_MS);
  }

  private toast(m: ToastMsg) {
    const tone = ['neutral', 'info', 'success', 'warning', 'danger'].includes(m.tone) ? m.tone : 'neutral';
    const el = h('div', {class: `toast tone-${tone}`}, m.text);
    this.toasts.append(el);
    while (this.toasts.children.length > MAX_TOASTS) this.toasts.firstElementChild?.remove();
    const ttl = Math.max(1500, Math.min(20000, m.ttlMs ?? TOAST_MS));
    setTimeout(() => {
      el.classList.add('is-leaving');
      setTimeout(() => el.remove(), 300);
    }, ttl);
  }

  /** Keeps `.stage-fill` (model cards + presence) below any visible top strip. */
  private syncTopInset() {
    requestAnimationFrame(() => {
      let bottom = 0;
      for (const el of [this.activeVoiceBanner, this.install, this.work]) {
        if (!el.hidden) {
          const b = el.offsetTop + el.offsetHeight;
          if (b > bottom) bottom = b;
        }
      }
      if (bottom > 0) this.root.style.setProperty('--stage-top-inset', `${Math.ceil(bottom + 14)}px`);
      else this.root.style.removeProperty('--stage-top-inset');
    });
  }

  private applyTheme(theme: string) {
    const html = document.documentElement;
    if (theme === 'dark' || theme === 'light') html.dataset.theme = theme;
    else delete html.dataset.theme;
    this.themeChanged();
  }

  private themeChanged() {
    const html = document.documentElement;
    const dark = html.dataset.theme ? html.dataset.theme === 'dark' : window.matchMedia('(prefers-color-scheme: dark)').matches;
    html.dataset.scheme = dark ? 'dark' : 'light';
    this.presence.refreshTheme();
    this.sandbox.themeChanged();
  }
}

