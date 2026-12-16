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
 * A pretend host for `?demo=<name>`: it speaks the protocol to the page
 * (welcome, scenes, patches, presence, synthetic audio) and answers the
 * page's events from a local script, so the look can be reviewed with no
 * server. Development only (`main.ts` loads it in dev builds).
 */
import {MIC_SYNTH, VOICE_SYNTH, synthFrame} from '../presence/spectrumSynth';
import {BANDS, encodeBands} from '../bands';
import type {Transport} from '../connection';
import type {
  ClientMessage,
  CustomMsg,
  EventMsg,
  Op,
  PresenceState,
  PresenceStyleId,
  ServerMessage,
  StageNode,
  ToastTone,
} from '../protocol';
import {PRESENCE_ID} from '../protocol';
import {pressOfState} from '../presence/control';
import {applyOps} from '../scene';
import type {PasteIO, Pasted} from '../paste';
import {DEMOS} from './scenes';

export interface DemoCtl {
  scene(root: StageNode | null, title?: string): void;
  patch(ops: Op[]): void;
  /** Any server message as is (the backend's fixtures). */
  raw(m: unknown): void;
  /** The approval cards (host nodes, all trusted), drawn in the system layer. */
  cards(nodes: StageNode[]): void;
  presence(state: PresenceState): void;
  style(id: PresenceStyleId): void;
  toast(text: string, tone?: ToastTone): void;
  caption(role: 'user' | 'assistant', text: string, final: boolean): void;
  /** Microphone frames flow while true (the recorder; hearing and waiting turn it on too). */
  mic(on: boolean): void;
  after(ms: number, fn: () => void): void;
  every(ms: number, fn: () => void): () => void;
  /** Cancels every pending timer (a scene change in a flow). */
  clearTimers(): void;
  onEvent(fn: (e: EventMsg) => void): void;
  onCustom(fn: (e: CustomMsg) => void): void;
  /** A press on the presence (after the transport answered it: speaking → idle, hearing → transcribing → thinking, idle → paused → idle). */
  onPress(fn: (action: string) => void): void;
  /** A paste the page uploaded (`paste {id}`), with what it holds. */
  onPaste(fn: (id: string, p: Pasted) => void): void;
  /** Pretends the user pasted `p` (as a real paste: upload, then `paste`). */
  paste(p: Pasted): void;
  goto(demo: string): void;
  lang: 'fr' | 'en';
}

export type Demo = (ctl: DemoCtl) => void;

export class DemoTransport implements Transport {
  private rev = 0;
  private root: StageNode | null = null;
  private state: PresenceState = 'idle';
  private styleId: PresenceStyleId = 'prism';
  private micOn = false;
  private timers = new Set<ReturnType<typeof setTimeout>>();
  private eventFns: ((e: EventMsg) => void)[] = [];
  private customFns: ((e: CustomMsg) => void)[] = [];
  private pressFns: ((action: string) => void)[] = [];
  private pasteFns: ((id: string, p: Pasted) => void)[] = [];
  private pastes = new Map<string, Pasted>();
  /** Pastes stay in the page: uploaded to this map, images served from it. */
  readonly pasteIO: PasteIO = {
    upload: async (p) => {
      const id = `p${this.pastes.size + 1}`;
      this.pastes.set(id, p);
      return {id};
    },
    image: async (id) => {
      const p = this.pastes.get(id);
      return p?.kind === 'image' ? p.blob : null;
    },
  };
  private t0 = performance.now();
  private bands = new Float32Array(BANDS);
  private lang: 'fr' | 'en';

  constructor(
    private name: string,
    private deliver: (m: ServerMessage) => void,
  ) {
    const q = new URLSearchParams(location.search);
    this.lang = q.get('lang') === 'en' ? 'en' : 'fr';
    const style = q.get('style');
    if (style === 'bars' || style === 'wave' || style === 'orb' || style === 'ring' || style === 'prism')
      this.styleId = style;
  }

  start() {
    // Through JSON, as the socket would: the page sees exactly what the wire carries.
    const send = (m: ServerMessage) => this.deliver(JSON.parse(JSON.stringify(m)));
    this.out = send;
    const theme = new URLSearchParams(location.search).get('theme');
    send({type: 'welcome', protocol: 1, sessionId: 'demo', locale: this.lang, theme: theme === 'light' || theme === 'dark' ? theme : 'auto'});
    send(this.presenceMsg());
    // `?brain=<icon>&brainName=…&brainModel=…&brainEffort=…` and
    // `?stt=<name>&sttInstalled=0|1&tts=<name>&ttsInstalled=0|1`: the active
    // models shown on the three cards above the presence, as the host sends them.
    const q = new URLSearchParams(location.search);
    const brain = q.get('brain');
    if (brain === 'none') send({type: 'brain', brain: null});
    else if (brain) send({type: 'brain', brain: {provider: 'demo', icon: brain, name: q.get('brainName') ?? 'Demo', model: q.get('brainModel') ?? '', ...(q.get('brainEffort') ? {effort: q.get('brainEffort')!} : {})}});
    const sttParam = q.get('stt');
    const ttsParam = q.get('tts');
    if (sttParam !== null || ttsParam !== null) {
      const card = (name: string | null, id: string, installedParam: string | null) =>
        !name || name === 'none' ? null : {id, name, installed: installedParam !== '0'};
      send({
        type: 'models',
        stt: card(sttParam, 'demo-stt', q.get('sttInstalled')),
        tts: card(ttsParam, 'demo-tts', q.get('ttsInstalled')),
      });
    }
    setInterval(() => this.audioFrame(), 1000 / 30);
    const demo = DEMOS[this.name] ?? DEMOS.index;
    demo(this.ctl());
  }

  private out: (m: ServerMessage) => void = () => {};

  send(m: ClientMessage) {
    console.info('stage demo ←', m);
    if (m.type === 'event' && m.id === PRESENCE_ID) this.pressed(String(m.value));
    else if (m.type === 'event') for (const f of this.eventFns) f(m);
    else if (m.type === 'custom') for (const f of this.customFns) f(m);
    else if (m.type === 'resync') this.out({type: 'scene', rev: this.rev, root: this.root});
    else if (m.type === 'paste') {
      const p = this.pastes.get(m.id);
      if (p) for (const f of this.pasteFns) f(m.id, p);
    }
  }

  private presenceMsg(): ServerMessage {
    return {type: 'presence', state: this.state, style: this.styleId, press: pressOfState(this.state)};
  }

  /** The host's answer to a press, made up: the answer stops, what is being said goes at once, listening pauses and resumes. */
  private pressed(action: string) {
    if (action === 'finish') {
      // "I have finished": transcribed at once, then the answer is thought.
      this.state = 'transcribing';
      setTimeout(() => {
        this.state = 'thinking';
        this.out(this.presenceMsg());
      }, 900);
    } else this.state = action === 'pause' ? 'paused' : 'idle';
    // A little later, as the host's answer would come.
    setTimeout(() => {
      this.out(this.presenceMsg());
      for (const f of this.pressFns) f(action);
    }, 120);
  }

  private ctl(): DemoCtl {
    return {
      onPaste: (fn) => this.pasteFns.push(fn),
      paste: (p) => {
        void this.pasteIO.upload(p).then((r) => {
          if ('id' in r) this.send({type: 'paste', id: r.id});
        });
      },
      lang: this.lang,
      scene: (root, title) => {
        this.root = root;
        this.out({type: 'scene', rev: ++this.rev, root, title});
      },
      patch: (ops) => {
        this.out({type: 'patch', rev: ++this.rev, ops});
        // Keep a copy for resyncs, applied the same way the page does.
        const r = applyOps(this.root, ops);
        if (r.ok) this.root = r.root;
      },
      cards: (nodes) => this.out({type: 'cards', cards: nodes}),
      raw: (m) => {
        const msg = m as ServerMessage;
        if (msg.type === 'scene') {
          this.root = msg.root;
          this.rev = msg.rev;
        }
        this.out(msg);
      },
      presence: (state) => {
        this.state = state;
        this.out(this.presenceMsg());
      },
      style: (id) => {
        this.styleId = id;
        this.out(this.presenceMsg());
      },
      toast: (text, tone = 'info') => this.out({type: 'toast', tone, text}),
      caption: (role, text, final) => this.out({type: 'caption', role, text, final}),
      mic: (on) => {
        this.micOn = on;
      },
      after: (ms, fn) => {
        const id = setTimeout(() => {
          this.timers.delete(id);
          fn();
        }, ms);
        this.timers.add(id);
      },
      every: (ms, fn) => {
        const id = setInterval(fn, ms);
        const stop = () => clearInterval(id);
        this.timers.add(id as unknown as ReturnType<typeof setTimeout>);
        return stop;
      },
      clearTimers: () => {
        for (const id of this.timers) {
          clearTimeout(id);
          clearInterval(id as unknown as ReturnType<typeof setInterval>);
        }
        this.timers.clear();
      },
      onEvent: (fn) => this.eventFns.push(fn),
      onCustom: (fn) => this.customFns.push(fn),
      onPress: (fn) => this.pressFns.push(fn),
      goto: (demo) => {
        const q = new URLSearchParams(location.search);
        q.set('demo', demo);
        location.search = `?${q.toString()}`;
      },
    };
  }

  /** ~30 frames a second of made-up sound, as the host's `audio` messages. */
  private audioFrame() {
    const t = (performance.now() - this.t0) / 1000;
    const s = this.state;
    if (s === 'speaking') this.emit('speech', synthFrame(t, this.bands, VOICE_SYNTH), 1);
    const micVoice = s === 'hearing' || this.micOn;
    if (micVoice) this.emit('mic', synthFrame(t * 0.97, this.bands, MIC_SYNTH), 1);
    else if (s === 'waiting') {
      // Room noise only: a low, flat level.
      synthFrame(t, this.bands, {...MIC_SYNTH, pauses: 1});
      for (let i = 0; i < BANDS; i++) this.bands[i] = 0.08 + 0.05 * Math.sin(t * 3 + i);
      this.emit('mic', 0.12, 1);
    }
  }

  private emit(source: 'mic' | 'speech', env: number, gain: number) {
    const bytes = Array.from(this.bands, (v) => v * 255 * gain);
    // env 0..1 to the level byte (dBFS -60..0 as 0..255): speech peaks around -12 dBFS.
    const level = Math.round(Math.max(0, Math.min(1, env)) * 0.8 * 255);
    this.out({type: 'audio', source, bands: encodeBands(bytes), level});
  }
}
