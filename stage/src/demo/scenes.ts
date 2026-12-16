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
 * The demo scripts (`?demo=<name>`). Each plays what a host and its model
 * would send: scenes built from the catalogue, patches, presence states,
 * and answers to the page's events. The clone-voice demo is a sequence of
 * small scenes, as the model drives it with `ui_ask`; recorder, player and
 * range are answered with patches as the host would.
 */
import type {EventMsg, PresenceState, StageNode} from '../protocol';
import type {Demo, DemoCtl} from './runner';

type Props = Record<string, unknown>;
const n = (type: string, id: string, props?: Props, children?: StageNode[], trusted?: boolean): StageNode =>
  ({id, type, ...(props ? {props} : {}), ...(children ? {children} : {}), ...(trusted ? {trusted: true} : {})}) as StageNode;

const stack = (id: string, children: StageNode[], props: Props = {}) => n('stack', id, {direction: 'column', gap: 'lg', ...props}, children);
const heading = (id: string, text: string, level = 1) => n('heading', id, {text, level});
const text = (id: string, t: string, props: Props = {}) => n('text', id, {text: t, ...props});
const card = (id: string, title: string | undefined, children: StageNode[], props: Props = {}) =>
  n('card', id, {...(title ? {title} : {}), ...props}, children);
const button = (id: string, label: string, tone = 'primary') => n('button', id, {label, tone});

/** A host-built subtree: every node trusted, as the server's `set_trust` does. */
const trustAll = (node: StageNode): StageNode => ({...node, trusted: true, ...(node.children ? {children: node.children.map(trustAll)} : {})}) as StageNode;

/** An approval card as the host builds it (`approvals.rs`): ids under `host-`. */
const approvalCard = (k: number, title: string, body: string, confirmLabel: string, cancelLabel: string, check?: string, listen = false, danger = false) =>
  trustAll(
    n('card', `host-card-${k}`, {tone: danger ? 'danger' : 'warning'}, [
      ...(listen ? [n('button', `host-card-${k}-listen`, {label: 'Écouter', tone: 'secondary'})] : []),
      n('confirm', `host-card-${k}-confirm`, {title, body, confirmLabel, cancelLabel, danger, ...(check ? {check: {label: check}} : {})}),
    ]),
  );

const back = (id = 'back') => button(id, 'Retour aux démos', 'secondary');

/** Every demo answers `back` the same way. */
const withBack = (ctl: DemoCtl, fn?: (e: EventMsg) => void) =>
  ctl.onEvent((e) => {
    if (e.id === 'back') ctl.goto('index');
    else fn?.(e);
  });

// ------------------------------------------------------------ index

const LIST: [string, string, string][] = [
  ['presence', 'La présence', 'Tous les états, avec un son synthétique'],
  ['clone', 'Cloner une voix', 'Le parcours complet, scène par scène'],
  ['voices', 'Liste de voix', 'Sélection et actions'],
  ['choice', 'Choix', 'Cartes et puces'],
  ['confirm', 'Confirmation', 'Avec case de consentement, et dans le cadre de confiance'],
  ['form', 'Formulaire', 'Tous les types de champ'],
  ['progress', 'Progression', 'Déterminée et indéterminée'],
  ['recorder', 'Enregistreur', 'Niveau du micro en direct'],
  ['range', 'Sélection d’extrait', 'Deux poignées, clavier compris'],
  ['files', 'Choisir un fichier', 'Parcourir les dossiers, trier, filtrer'],
  ['transcript', 'Transcription', 'La conversation en texte'],
  ['settings', 'Réglages', 'Une section du document de réglages'],
  ['custom', 'Bac à sable', 'Code généré qui suit le son'],
  ['patch', 'Mises à jour', 'Des patchs en continu ne font pas perdre la saisie'],
  ['empty', 'Rien à montrer', 'La présence seule, en plein écran'],
  ['terminal', 'Terminal', 'L’écran d’un programme, avec ses couleurs et ses choix'],
  ['terminal-code', 'Terminal, code', 'Une longue adresse, puis la ligne où coller un code'],
  ['terminal-starting', 'Terminal, démarrage', 'La fenêtre pendant que le programme démarre'],
  ['backend', 'Fixtures du serveur', 'Les scènes réelles du serveur, dont le clonage'],
];

const index: Demo = (ctl) => {
  ctl.scene(
    stack('root', [
      n('presence', 'p', {size: 'sm'}),
      heading('h', 'Démos de la scène'),
      text('lead', 'Chaque démo joue les scènes qu’enverrait l’application, sans serveur.', {tone: 'muted'}),
      n('choice', 'demos', {
        layout: 'cards',
        options: LIST.map(([id, label, description]) => ({id, label, description})),
      }),
    ]),
    'Démos',
  );
  ctl.onEvent((e) => {
    if (e.id === 'demos' && typeof e.value === 'string') ctl.goto(e.value);
  });
};

// ------------------------------------------------------------ presence

const STATES: PresenceState[] = [
  'idle',
  'waiting',
  'hearing',
  'transcribing',
  'thinking',
  'tool',
  'speaking',
  'loading',
  'blocked',
  'paused',
  'sleeping',
];

const presence: Demo = (ctl) => {
  ctl.scene(null);
  let i = 0;
  const step = () => {
    const s = STATES[i % STATES.length];
    ctl.presence(s);
    ctl.toast(s, 'neutral');
    if (s === 'hearing') ctl.caption('user', 'Montre-moi mes voix', false);
    if (s === 'transcribing') ctl.caption('user', 'Montre-moi mes voix.', true);
    if (s === 'speaking') ctl.caption('assistant', 'Voici vos trois voix.', true);
    if (i % STATES.length === STATES.length - 1) {
      const styles = ['prism', 'ring', 'bars', 'wave', 'orb'] as const;
      ctl.style(styles[(Math.floor(i / STATES.length) + 1) % styles.length]);
    }
    i++;
  };
  step();
  // A press on the presence stops the tour so its answer can be seen
  // (speaking → idle, hearing → transcribing → thinking, idle → paused →
  // idle); a reload starts it again.
  const stop = ctl.every(3500, step);
  ctl.onPress((a) => {
    stop();
    ctl.toast(`press: ${a}`, 'neutral');
  });
};

/** Every provider icon, as cards and as list rows: to look at them on both themes. */
const icons: Demo = (ctl) => {
  const names = ['chip', 'endpoint', 'claude', 'chatgpt', 'gemini', 'antigravity', 'opencode', 'grok', 'copilot', 'brain'];
  ctl.scene(
    stack('root', [
      n('choice', 'cards', {layout: 'cards', options: names.map((id) => ({id, label: id, icon: id}))}),
      n('list', 'rows', {items: names.map((id) => ({id: `row-${id}`, title: id, icon: id, meta: id}))}),
      n('list', 'again', {density: 'compact', items: names.map((id) => ({id: `again-${id}`, title: id, icon: id}))}),
    ]),
  );
};

/** The presence alone, held in `?state=<state>` (idle without it): for a still look at it. */
const still: Demo = (ctl) => {
  ctl.scene(null);
  const s = new URLSearchParams(location.search).get('state');
  ctl.presence(STATES.find((x) => x === s) ?? 'idle');
};

const empty: Demo = (ctl) => {
  ctl.scene(null);
  ctl.presence('waiting');
  ctl.after(3000, () => ctl.presence('hearing'));
  ctl.after(5000, () => ctl.caption('user', 'Affiche-toi', true));
  ctl.after(5200, () => ctl.presence('thinking'));
  ctl.after(6500, () => ctl.presence('speaking'));
  ctl.after(6600, () => ctl.caption('assistant', 'Je suis là.', true));
  ctl.after(8500, () => ctl.presence('waiting'));
};

// ------------------------------------------------------------ blocks

const voices: Demo = (ctl) => {
  const items = [
    {id: 'v1', title: 'Marie', subtitle: 'Français · OmniVoice', meta: 'il y a 2 jours', badge: 'défaut', actions: [{id: 'rename', label: 'Renommer'}, {id: 'delete', label: 'Supprimer', tone: 'danger'}]},
    {id: 'v2', title: 'Paul', subtitle: 'Français · ZONOS3-Mini', meta: 'hier', actions: [{id: 'rename', label: 'Renommer'}, {id: 'delete', label: 'Supprimer', tone: 'danger'}]},
    {id: 'v4', title: 'Marie-Christine de La Tour-d’Auvergne-Lauraguais (lecture du matin)', subtitle: 'Français · OmniVoice', meta: 'il y a 3 semaines', actions: [{id: 'rename', label: 'Renommer'}, {id: 'delete', label: 'Supprimer', tone: 'danger'}]},
    {id: 'v3', title: 'Alice', subtitle: 'English · ZONOS3-Mini', meta: 'aujourd’hui', badge: 'rapide', actions: [{id: 'rename', label: 'Renommer'}, {id: 'delete', label: 'Supprimer', tone: 'danger'}]},
  ];
  ctl.scene(
    stack('root', [
      heading('h', 'Vos voix'),
      n('list', 'voices', {items, select: 'single', empty: 'Aucune voix pour l’instant.'}),
      n('stack', 'row', {direction: 'row', gap: 'md'}, [button('new', 'Nouvelle voix'), back()]),
    ]),
    'Vos voix',
  );
  ctl.presence('speaking');
  ctl.after(1800, () => ctl.presence('waiting'));
  withBack(ctl, (e) => {
    if (e.id === 'voices' && e.name === 'press') {
      const v = e.value as {item: string; action: string};
      if (v.action === 'delete') {
        const rest = items.filter((i) => i.id !== v.item);
        items.splice(0, items.length, ...rest);
        ctl.patch([{op: 'set', id: 'voices', props: {items: rest}}]);
        ctl.toast('Voix supprimée (démo).', 'success');
      } else ctl.toast(`Renommer ${v.item} (démo)`, 'info');
    }
    if (e.id === 'voices' && e.name === 'select') ctl.toast(`Choisie : ${String(e.value)}`, 'neutral');
    if (e.id === 'new') ctl.goto('clone');
  });
};

const choice: Demo = (ctl) => {
  ctl.scene(
    stack('root', [
      heading('h', 'Un choix'),
      n('choice', 'c1', {
        question: 'Quelle voix pour les réponses ?',
        layout: 'cards',
        options: [
          {id: 'marie', label: 'Marie', description: 'OmniVoice, plus lente : chaque réponse échange les modèles.', icon: 'clock'},
          {id: 'paul', label: 'Paul', description: 'ZONOS3-Mini, rapide.', icon: 'bolt'},
          {id: 'long', label: 'Marie-Christine de La Tour-d’Auvergne-Lauraguais', description: 'Un nom très long pour vérifier que la carte reste entière.', icon: 'voice'},
          {id: 'alice', label: 'Alice', description: 'Anglais seulement.', disabled: true, reason: 'Cette voix parle anglais, l’assistant français.'},
        ],
      }),
      n('choice', 'c2', {
        question: 'Langues (plusieurs)',
        layout: 'chips',
        multi: true,
        value: ['fr'],
        options: [
          {id: 'fr', label: 'Français'},
          {id: 'en', label: 'English'},
          {id: 'de', label: 'Deutsch'},
          {id: 'es', label: 'Español'},
          {id: 'it', label: 'Italiano'},
        ],
      }),
      back(),
    ]),
  );
  withBack(ctl, (e) => ctl.toast(`${e.id} → ${JSON.stringify(e.value)}`, 'neutral'));
};

const CONSENT = 'C’est ma propre voix, ou la personne qui parle dans cet enregistrement m’a donné l’autorisation de cloner sa voix.';

const confirm: Demo = (ctl) => {
  ctl.scene(
    stack('root', [
      heading('h', 'Confirmations'),
      n('confirm', 'plain', {
        title: 'Effacer la conversation ?',
        body: 'Une confirmation ordinaire, envoyée par le modèle : dessinée dans la scène, sans sceau.',
        confirmLabel: 'Effacer',
        cancelLabel: 'Garder',
        danger: true,
      }),
      n('confirm', 'model-consent', {
        title: 'Une case dans la scène du modèle',
        body: 'Le modèle peut dessiner une case : elle n’approuve rien, seul le cadre de Clone Studio compte.',
        confirmLabel: 'Continuer',
        cancelLabel: 'Annuler',
        check: {label: 'Je comprends'},
      }),
      trustAll(
        n('confirm', 'step-consent', {
          title: 'Un consentement dans une étape (de confiance)',
          body: 'Un nœud de confiance au milieu d’une scène : dessiné dans le cadre doré, à sa place.',
          confirmLabel: 'Cloner la voix',
          cancelLabel: 'Annuler',
          check: {label: CONSENT},
        }),
      ),
      n('stack', 'row', {direction: 'row', gap: 'md'}, [
        button('open', 'Simuler 2 demandes en attente (calque système)'),
        back(),
      ]),
    ]),
  );
  const pending = [
    approvalCard(1, 'Cloner la voix « Jean » ?', 'Demandé par l’assistant. Français, OmniVoice, extrait de 8,4 s.', 'Approuver et cloner', 'Refuser', CONSENT, true),
    approvalCard(2, 'Supprimer la voix « Paul » ?', 'Demandé par l’assistant. Elle ne pourra pas être récupérée.', 'Supprimer', 'Garder', undefined, false, true),
  ];
  const ticked = new Set<string>();
  withBack(ctl, (e) => {
    if (e.id === 'open') return ctl.cards(pending.slice(0, 1));
    if (e.id.startsWith('host-card-')) {
      if (e.name === 'change') {
        if (e.value === true) ticked.add(e.id);
        else ticked.delete(e.id);
        return;
      }
      if (e.id.endsWith('-listen')) return ctl.toast('Lecture de l’extrait (démo).', 'neutral');
      // As the host: approving a clone needs the tick on that same card.
      if (e.value === 'confirm' && e.id === 'host-card-1-confirm' && !ticked.has(e.id)) return;
      const k = Number(e.id.split('-')[2]);
      const rest = pending.filter((c) => c.id !== `host-card-${k}`);
      pending.splice(0, pending.length, ...rest);
      ctl.cards(pending.slice(0, 1));
      ctl.toast(e.value === 'confirm' ? 'Approuvé (démo).' : 'Refusé.', e.value === 'confirm' ? 'success' : 'neutral');
      return;
    }
    ctl.toast(`${e.id} → ${JSON.stringify(e.value)}`, 'neutral');
  });
};

const form: Demo = (ctl) => {
  ctl.scene(
    stack('root', [
      heading('h', 'Un formulaire'),
      n('form', 'f', {
        submitLabel: 'Envoyer',
        fields: [
          {id: 'name', kind: 'text', label: 'Nom de la voix', placeholder: 'Marie', help: 'Comme vous l’appellerez.'},
          {id: 'lang', kind: 'select', label: 'Langue', value: 'fr', options: [{id: 'fr', label: 'Français'}, {id: 'en', label: 'English'}, {id: 'de', label: 'Deutsch'}]},
          {id: 'count', kind: 'number', label: 'Nombre de phrases', value: 3, min: 1, max: 10},
          {id: 'speed', kind: 'slider', label: 'Vitesse', value: 1, min: 0.5, max: 2, step: 0.1},
          {id: 'aloud', kind: 'toggle', label: 'Lire à voix haute', value: true},
        ],
      }),
      n('input', 'solo', {kind: 'text', label: 'Un champ seul (envoie « change » à la validation)', placeholder: 'Tapez puis Entrée'}),
      back(),
    ]),
  );
  withBack(ctl, (e) => ctl.toast(`${e.name} → ${JSON.stringify(e.value)}`, 'neutral'));
};

const progress: Demo = (ctl) => {
  ctl.scene(
    stack('root', [
      heading('h', 'Progression'),
      n('progress', 'p1', {label: 'Téléchargement de ZONOS3-Mini (1,2 Go)', fraction: 0, cancellable: true}),
      n('progress', 'p2', {label: 'Préparation du modèle…'}),
      back(),
    ]),
  );
  ctl.presence('loading');
  let f = 0;
  const stop = ctl.every(200, () => {
    f = Math.min(1, f + 0.015);
    ctl.patch([{op: 'set', id: 'p1', props: {fraction: f}}]);
    if (f >= 1) {
      stop();
      ctl.patch([{op: 'replace', id: 'p1', node: n('notice', 'p1', {tone: 'success', text: 'ZONOS3-Mini est installé.'})}]);
      ctl.presence('idle');
    }
  });
  withBack(ctl, (e) => {
    if (e.id === 'p1') {
      stop();
      ctl.patch([{op: 'replace', id: 'p1', node: n('notice', 'p1', {tone: 'warning', text: 'Téléchargement annulé.'})}]);
    }
  });
};

/** The host side of a recorder: start, elapsed ticks, stop at the cap. */
function recorderHost(ctl: DemoCtl, id: string, maxSecs: number, onDone: (secs: number) => void) {
  let stop: (() => void) | null = null;
  let elapsed = 0;
  const finish = () => {
    stop?.();
    stop = null;
    ctl.mic(false);
    ctl.presence('idle');
    ctl.patch([{op: 'set', id, props: {state: 'done', elapsed}}]);
    onDone(elapsed);
  };
  return (e: EventMsg) => {
    if (e.id !== id || e.name !== 'record') return false;
    if (e.value === 'start') {
      elapsed = 0;
      // The host takes a moment to open the microphone: the page shows it pending meanwhile.
      ctl.after(250, () => {
        ctl.mic(true);
        ctl.presence('hearing');
        ctl.patch([{op: 'set', id, props: {state: 'recording', elapsed: 0}}]);
        stop = ctl.every(1000, () => {
          elapsed = Math.min(maxSecs, elapsed + 1);
          ctl.patch([{op: 'set', id, props: {elapsed}}]);
          if (elapsed >= maxSecs) finish();
        });
      });
    } else if (e.value === 'stop') ctl.after(150, finish);
    return true;
  };
}

/** A demo player's playback: where it was at `since` and whether it is paused. */
const playbacks = new Map<string, {pos: number; since: number; paused: boolean; gen: number}>();

/**
 * The host side of a player, as the app's host does it: playing from the
 * place asked (`elapsed`), paused and resumed there, moved by a seek
 * (an idle one starts there), idle at the end.
 */
function playToggle(ctl: DemoCtl, e: EventMsg, secs: number) {
  if (e.name !== 'play' && e.name !== 'seek') return;
  const now = () => performance.now();
  const at = (p: {pos: number; since: number; paused: boolean}) =>
    Math.min(secs, p.paused ? p.pos : p.pos + (now() - p.since) / 1000);
  const run = (pos: number, paused: boolean) => {
    const gen = (playbacks.get(e.id)?.gen ?? 0) + 1;
    const p = {pos: Math.max(0, Math.min(secs, pos)), since: now(), paused, gen};
    playbacks.set(e.id, p);
    const elapsed = Math.round(p.pos * 100) / 100;
    ctl.patch([{op: 'set', id: e.id, props: {state: paused ? 'paused' : 'playing', elapsed, durationSecs: secs}}]);
    ctl.presence(paused ? 'idle' : 'speaking');
    if (!paused) {
      ctl.after((secs - p.pos) * 1000, () => {
        if (playbacks.get(e.id)?.gen !== gen) return;
        playbacks.delete(e.id);
        ctl.patch([{op: 'set', id: e.id, props: {state: 'idle'}}]);
        ctl.presence('idle');
      });
    }
  };
  const cur = playbacks.get(e.id);
  if (e.name === 'seek') return run(Number(e.value) || 0, cur?.paused ?? false);
  if (e.value === 'start' && !cur) return run(0, false);
  if ((e.value === 'pause' || e.value === 'resume' || e.value === 'start') && cur) {
    return run(at(cur), e.value === 'pause');
  }
  playbacks.delete(e.id);
  ctl.patch([{op: 'set', id: e.id, props: {state: 'idle'}}]);
  ctl.presence('idle');
}

const SCRIPT =
  'Ce matin, j’ai pris le bus de 7 h 45 pour aller voir ma grand-mère, qui fête ses 92 ans. Elle habite au 70, rue des Lilas, ' +
  'au troisième étage, et nous avons mangé une tarte aux pommes en regardant les photos de 1980.';

const recorder: Demo = (ctl) => {
  ctl.scene(
    stack('root', [
      heading('h', 'Lisez le texte'),
      n('text', 'script', {text: SCRIPT, size: 'lg'}),
      n('recorder', 'rec', {maxSecs: 30, state: 'idle', label: 'Votre prise'}),
      n('stack', 'after', {direction: 'column', gap: 'md'}, []),
      back(),
    ]),
  );
  const host = recorderHost(ctl, 'rec', 30, (secs) => {
    ctl.patch([
      {op: 'replace', id: 'after', node: n('stack', 'after', {direction: 'column', gap: 'md'}, [n('player', 'take', {clip: 'reference', label: 'Votre prise', durationSecs: secs, state: 'idle'})])},
    ]);
  });
  withBack(ctl, (e) => {
    if (host(e)) return;
    if (e.id === 'take') playToggle(ctl, e, 4);
  });
};

const range: Demo = (ctl) => {
  ctl.scene(
    stack('root', [
      heading('h', 'Choisissez l’extrait'),
      text('t', 'Entre 3 et 20 secondes où la personne parle seule.', {tone: 'muted'}),
      n('player', 'pv', {clip: 'video-1', label: 'Interview — 12:40', durationSecs: 760, state: 'idle'}),
      n('range', 'r', {durationSecs: 760, start: 62, end: 71.5, minSecs: 3, maxSecs: 20, source: 'video-1', label: 'L’extrait'}),
      back(),
    ]),
  );
  withBack(ctl, (e) => {
    if (e.id === 'r' && e.name === 'range') {
      const v = e.value as {start: number; end: number};
      // The host accepts the range and patches it back, with the new length on the preview.
      ctl.patch([{op: 'set', id: 'r', props: {start: v.start, end: v.end}}]);
    } else if (e.id === 'r' && e.name === 'play') {
      ctl.presence(e.value === 'start' ? 'speaking' : 'idle');
      if (e.value === 'start') ctl.after(4000, () => ctl.presence('idle'));
    } else if (e.id === 'pv') playToggle(ctl, e, 6);
  });
};

const transcript: Demo = (ctl) => {
  const turns = [
    {role: 'user', text: 'Affiche-toi.'},
    {role: 'assistant', text: 'Je suis là. Que puis-je faire ?'},
    {role: 'user', text: 'Montre-moi mes voix.'},
    {role: 'assistant', text: 'Vous avez trois voix : Marie, Paul et Alice.'},
  ];
  ctl.scene(stack('root', [heading('h', 'La conversation'), n('transcript', 'tr', {turns: turns.slice()}), back()]));
  const more = [
    {role: 'user', text: 'Lis ce texte avec la voix de Paul.'},
    {role: 'assistant', text: 'D’accord, je le lis avec la voix de Paul.'},
    {role: 'user', text: 'Merci, c’est parfait.'},
  ];
  let i = 0;
  const stop = ctl.every(2500, () => {
    if (i >= more.length) return stop();
    turns.push(more[i++]);
    ctl.patch([{op: 'set', id: 'tr', props: {turns: turns.slice()}}]);
  });
  withBack(ctl);
};

const settings: Demo = (ctl) => {
  const doc = {
    id: 'assistant.voice',
    label: 'Voix de l’assistant',
    settings: [
      {
        key: 'assistant.voiceId',
        label: 'Voix',
        descriptor: {type: 'enum', style: 'select', options: [{value: 'v1', label: 'Marie', hint: 'plus lente'}, {value: 'v2', label: 'Paul', hint: 'rapide'}]},
        value: 'v2',
        writable: true,
      },
      {key: 'assistant.readAloud', label: 'Lire les réponses à voix haute', descriptor: {type: 'boolean'}, value: true, writable: true},
      {
        key: 'handsFree.responsiveness',
        label: 'Réactivité',
        descriptor: {type: 'enum', style: 'segmented', options: [{value: 'quick', label: 'Rapide', hint: '0,5 s'}, {value: 'balanced', label: 'Équilibrée', hint: '0,7 s'}, {value: 'patient', label: 'Patiente', hint: '1,1 s'}]},
        value: 'balanced',
        writable: true,
      },
      {key: 'assistant.name', label: 'Nom', descriptor: {type: 'string', maxLength: 40}, value: 'Nova', writable: true},
      {key: 'assistant.nameSpellings', label: 'Autres orthographes', descriptor: {type: 'string-list', maxItems: 8, maxLength: 40}, value: ['Novah', 'Nowa'], writable: true},
      {key: 'audio.volume', label: 'Volume', descriptor: {type: 'integer', min: 0, max: 100, step: 5, unit: '%'}, value: 80, writable: true},
      {key: 'assistant.anthropic.apiKey', label: 'Clé d’API Anthropic', descriptor: {type: 'secret', set: true, hint: 'sk-…3f9a'}, value: null, writable: false, reason: {code: 'user-only', message: 'Seulement depuis les réglages de l’application.'}},
      {key: 'assistant.freeMemory', label: 'Libérer la mémoire maintenant', descriptor: {type: 'action'}, value: null, writable: true},
    ],
  };
  ctl.scene(stack('root', [heading('h', 'Réglages'), text('ro', 'Affichage seul : le catalogue 1 ne donne pas d’événements au bloc réglages.', {tone: 'muted'}), n('settings', 's', {document: doc}), back()]));
  // Display only in catalogue version 1: the section answers nothing.
  withBack(ctl);
};

const CUSTOM_HTML = `<!doctype html><html><head><style>
  body{display:flex;flex-direction:column;align-items:center;justify-content:center;height:100vh;font:16px system-ui;color:var(--t,#ddd)}
  canvas{width:100%;height:80%}
  button{font:inherit;padding:10px 18px;border-radius:999px;border:0;cursor:pointer}
</style></head><body>
<canvas id="c"></canvas><button id="b">Envoyer un événement</button>
<script>
  const c = document.getElementById('c'); const g = c.getContext('2d');
  let bands = new Array(24).fill(0), level = 0, state = 'idle';
  stage.onAudio((f) => { bands = f.bands; level = f.level; });
  stage.onPresence((p) => { state = p.state; });
  document.getElementById('b').onclick = () => stage.emit('hello', {at: Date.now(), state});
  // Network is refused by the frame's CSP: this fetch must fail.
  fetch('https://example.com/').then(() => stage.emit('leak', 'fetch worked'), () => stage.emit('blocked', 'fetch refused'));
  let shown = new Array(24).fill(0);
  function draw(t) {
    const w = c.width = c.clientWidth * devicePixelRatio, h = c.height = c.clientHeight * devicePixelRatio;
    const th = stage.theme; document.body.style.setProperty('--t', th.text || '#ddd');
    document.getElementById('b').style.background = th.accent || '#7f95ff';
    g.clearRect(0, 0, w, h);
    for (let i = 0; i < 24; i++) {
      shown[i] += ((bands[i] || 0) / 255 - shown[i]) * 0.25;
      const r = Math.min(w, h) * (0.12 + 0.3 * shown[i]);
      const a = t / 1000 * 0.4 + i / 24 * Math.PI * 2;
      g.fillStyle = th.accent || '#7f95ff'; g.globalAlpha = 0.35 + 0.6 * shown[i];
      g.beginPath(); g.arc(w/2 + Math.cos(a) * r, h/2 + Math.sin(a) * r, 4 * devicePixelRatio + 10 * shown[i] * devicePixelRatio, 0, Math.PI * 2); g.fill();
    }
    requestAnimationFrame(draw);
  }
  requestAnimationFrame(draw);
</script></body></html>`;

const custom: Demo = (ctl) => {
  ctl.scene(
    stack('root', [
      heading('h', 'Une animation générée'),
      text('t', 'Code écrit par le modèle, dans un cadre isolé : pas de réseau, pas d’accès à la page.', {tone: 'muted'}),
      n('custom', 'anim', {html: CUSTOM_HTML, height: 360}),
      n('stack', 'row', {direction: 'row', gap: 'md'}, [button('speak', 'Faire parler', 'secondary'), button('trust', 'Ouvrir le cadre de confiance', 'secondary'), back()]),
    ]),
  );
  ctl.onCustom((m) => ctl.toast(`custom ${m.name} → ${JSON.stringify(m.value)}`, m.name === 'leak' ? 'danger' : 'neutral'));
  withBack(ctl, (e) => {
    if (e.id === 'speak') {
      ctl.presence('speaking');
      ctl.after(5000, () => ctl.presence('idle'));
    } else if (e.id === 'trust') {
      ctl.cards([approvalCard(9, 'Supprimer la voix « Paul » ?', 'Demandé par l’assistant. Le cadre généré ne peut ni couvrir ni actionner ce dialogue.', 'Supprimer', 'Garder', undefined, false, true)]);
    } else if (e.id.startsWith('host-card-9')) ctl.cards([]);
  });
};

const patch: Demo = (ctl) => {
  ctl.scene(
    stack('root', [
      heading('h', 'Patchs en continu'),
      text('t', 'La barre avance par patchs toutes les 100 ms ; tapez dans le champ : ni la saisie ni le focus ne sont perdus.', {tone: 'muted'}),
      n('progress', 'p', {label: 'Travail', fraction: 0}),
      n('input', 'i', {kind: 'text', label: 'Tapez ici', placeholder: '…'}),
      n('list', 'l', {items: [{id: 'a', title: 'Élément A', meta: '0'}], select: 'single'}),
      back(),
    ]),
  );
  let k = 0;
  ctl.every(100, () => {
    k++;
    ctl.patch([
      {op: 'set', id: 'p', props: {fraction: (k % 100) / 100}},
      {op: 'set', id: 'l', props: {items: [{id: 'a', title: 'Élément A', meta: String(k)}, ...(k % 40 < 20 ? [{id: 'b', title: 'Élément B', meta: 'vient et va'}] : [])]}},
    ]);
  });
  withBack(ctl, (e) => ctl.toast(`${e.name} → ${JSON.stringify(e.value)}`, 'neutral'));
};

// ------------------------------------------------------------ the clone-voice flow

type Mode = 'read' | 'speak' | 'video' | 'file';
type Step = 'how' | 'name' | 'model' | 'take' | 'clean' | 'transcript' | 'consent' | 'cloning' | 'result';

/**
 * The clone-voice workflow as the server runs it: each step a trusted
 * scene (title, "step n of m", the question's block, then Back and Cancel
 * as buttons), advanced by the user's clicks; recorder, players and range
 * answered with patches. The page only draws what arrives.
 */
const clone: Demo = (ctl) => {
  const st: {mode: Mode; name: string; lang: string; model: string; take: number} = {mode: 'read', name: 'Marie', lang: 'fr', model: 'omnivoice', take: 0};
  let step: Step = 'how';
  const history: Step[] = [];
  let recHost: ((e: EventMsg) => boolean) | null = null;
  const TOTAL = 8;
  const numberOf: Record<Step, number> = {how: 1, name: 2, model: 3, take: 4, clean: 5, transcript: 6, consent: 7, cloning: 8, result: 8};

  /** The step's action row: `stack {direction: 'row', align: 'between'}` = [secondary actions, primary]. */
  const nav = (canBack: boolean, cancel: boolean, primary?: StageNode) =>
    n('stack', 'nav', {direction: 'row', gap: 'md', align: 'between'}, [
      n('stack', 'nav-2nd', {direction: 'row', gap: 'md'}, [
        ...(canBack ? [button('wf-back', 'Retour', 'secondary')] : []),
        ...(cancel ? [button('wf-cancel', 'Annuler', 'secondary')] : []),
      ]),
      ...(primary ? [primary] : []),
    ]);

  const show = (s: Step, title: string, main: StageNode[], opts: {back?: boolean; cancel?: boolean; primary?: StageNode} = {}) => {
    if (step !== s && s !== 'how') history.push(step);
    step = s;
    ctl.clearTimers();
    ctl.mic(false);
    recHost = null;
    const body = card('step', undefined, [
      n('stack', 'step-head', {direction: 'column', gap: 'sm'}, [
        text('step-n', `Étape ${numberOf[s]} sur ${TOTAL}`, {tone: 'muted', size: 'sm'}),
        heading('step-title', title, 2),
      ]),
      ...main,
      nav(opts.back ?? history.length > 0, opts.cancel ?? true, opts.primary),
    ]);
    ctl.scene(stack('root', [n('presence', 'pres', {size: 'sm'}), trustAll(body)], {gap: 'md'}), 'Nouvelle voix');
    ctl.presence('speaking');
    ctl.after(1400, () => ctl.presence('waiting'));
  };

  const how = () => {
    history.length = 0;
    show(
      'how',
      'Nouvelle voix',
      [
        n('choice', 'mode', {
          question: 'Comment voulez-vous enregistrer ?',
          layout: 'cards',
          options: [
            {id: 'read', label: 'Lire le texte proposé', description: 'Un court texte écrit pour faire ressortir votre accent.', icon: 'book'},
            {id: 'speak', label: 'Parler librement', description: 'Dites ce que vous voulez, la reconnaissance vocale le retranscrit.', icon: 'mic'},
            {id: 'video', label: 'Depuis un lien vidéo ou audio', description: 'Choisissez un moment où la personne parle. Pas besoin de micro.', icon: 'video'},
            {id: 'file', label: 'Depuis un fichier audio', description: 'Un enregistrement, un message vocal ou une vidéo sur cet ordinateur.', icon: 'file'},
          ],
        }),
      ],
      {back: false},
    );
  };

  const naming = () =>
    show('name', 'Le nom et la langue', [
      n('form', 'nl', {
        submitLabel: 'Continuer',
        fields: [
          {id: 'name', kind: 'text', label: 'Nom de la voix', value: st.name, placeholder: 'Marie'},
          {id: 'lang', kind: 'select', label: 'Langue parlée', value: st.lang, options: [{id: 'fr', label: 'Français'}, {id: 'en', label: 'English'}, {id: 'de', label: 'Deutsch'}, {id: 'es', label: 'Español'}]},
        ],
      }),
    ]);

  const model = () =>
    show('model', 'Le modèle', [
      n('choice', 'mdl', {
        question: 'Avec quel modèle cloner cette voix ?',
        layout: 'cards',
        value: st.model,
        options: [
          {id: 'omnivoice', label: 'OmniVoice', description: 'Très fidèle, plus lent. Demande la transcription de l’extrait. Licence non commerciale.', icon: 'voice'},
          {id: 'zonos3-mini', label: 'ZONOS3-Mini', description: 'Rapide. Pas besoin de transcription : l’enregistrement suffit.', icon: 'bolt'},
        ],
      }),
    ]);

  const take = () => {
    if (st.mode === 'read' || st.mode === 'speak') {
      show('take', st.mode === 'read' ? 'Lisez le texte' : 'Parlez librement', [
        st.mode === 'read'
          ? n('text', 'script', {text: SCRIPT, size: 'lg'})
          : text('lead', 'Parlez naturellement pendant 10 à 15 secondes, comme si vous vous adressiez à quelqu’un que vous connaissez.', {size: 'lg'}),
        n('recorder', 'rec', {maxSecs: 30, state: 'idle', label: 'Jusqu’à 30 s ; les 10 premières servent à la voix.'}),
        n('stack', 'take-after', {direction: 'column', gap: 'md'}, []),
      ]);
      let okShown = false;
      recHost = recorderHost(ctl, 'rec', 30, (secs) => {
        st.take = Math.min(10, secs);
        const ok = okShown ? [] : [{op: 'append' as const, parent: 'nav', node: trustAll(button('take-ok', 'Utiliser cette prise'))}];
        okShown = true;
        ctl.patch([
          {
            op: 'replace',
            id: 'take-after',
            node: trustAll(
              n('stack', 'take-after', {direction: 'column', gap: 'md'}, [
                n('player', 'take-play', {clip: 'reference', label: 'Votre prise, coupée à une pause', durationSecs: st.take, state: 'idle'}),
              ]),
            ),
          },
          ...ok,
        ]);
      });
    } else {
      const dur = st.mode === 'video' ? 760 : 94;
      st.take = 9;
      show('take', st.mode === 'video' ? 'L’extrait de la vidéo' : 'L’extrait du fichier', [
        text('src', st.mode === 'video' ? 'Interview — youtube.com/watch?v=…' : 'message-vocal.m4a', {tone: 'muted'}),
        n('range', 'rng', {durationSecs: dur, start: 12, end: 21, minSecs: 3, maxSecs: 20, source: 'src-1', label: 'Entre 3 et 20 secondes où la personne parle seule'}),
      ], {primary: button('take-ok', 'Utiliser cette sélection')});
    }
  };

  const cleaning = () =>
    show('clean', 'Nettoyer l’extrait ?', [
      text('c-lead', 'Le nettoyage retire le bruit de fond. Écoutez les deux, puis choisissez.'),
      n('stack', 'c-players', {direction: 'row', gap: 'md'}, [
        n('player', 'c-orig', {clip: 'reference-original', label: 'Original', durationSecs: st.take, state: 'idle'}),
        n('player', 'c-clean', {clip: 'reference-cleaned', label: 'Nettoyé', durationSecs: st.take, state: 'idle'}),
      ]),
      n('choice', 'cl', {layout: 'chips', options: [{id: 'original', label: 'Garder l’original', icon: 'wave'}, {id: 'cleaned', label: 'Utiliser la version nettoyée', icon: 'sparkle'}]}),
    ]);

  const transcriptCheck = () => {
    if (st.model !== 'omnivoice') return consent();
    show('transcript', 'Vérifiez ce que vous avez dit', [
      n('player', 't-play', {clip: 'reference', label: 'L’extrait', durationSecs: st.take, state: 'idle'}),
      n('form', 'tf', {
        submitLabel: 'C’est juste',
        fields: [{id: 'text', kind: 'text', label: 'Ce que vous avez dit', value: 'Ce matin, j’ai pris le bus de sept heures quarante-cinq pour aller voir ma grand-mère.', help: 'Corrigez les mots mal reconnus.'}],
      }),
    ]);
  };

  const consent = () =>
    show('consent', 'Le consentement', [
      n('confirm', 'consent', {title: `Cloner la voix « ${st.name} » ?`, body: 'Il est interdit de cloner la voix de quelqu’un sans son autorisation.', confirmLabel: 'Cloner la voix', cancelLabel: 'Annuler', check: {label: CONSENT}}),
    ], {cancel: false});

  const cloning = () => {
    show('cloning', 'Clonage en cours', [n('progress', 'cp', {label: `Création du profil de « ${st.name} »`, fraction: 0, cancellable: true})], {back: false, cancel: false});
    ctl.presence('tool');
    let f = 0;
    const stop = ctl.every(120, () => {
      f = Math.min(1, f + 0.02);
      ctl.patch([{op: 'set', id: 'cp', props: {fraction: f}}]);
      if (f >= 1) {
        stop();
        result();
      }
    });
  };

  const result = () =>
    show(
      'result',
      'La voix est prête',
      [
        n('notice', 'ok', {tone: 'success', text: `« ${st.name} » est clonée (${st.model === 'omnivoice' ? 'OmniVoice' : 'ZONOS3-Mini'}).`}),
        n('player', 'r-play', {clip: 'reference', label: 'L’entendre dire une phrase', durationSecs: 3.5, state: 'idle'}),
      ],
      {back: false, cancel: false, primary: button('done', 'Terminé')},
    );

  const cancelled = () => {
    ctl.toast('Clonage annulé : rien n’a été gardé.', 'neutral');
    how();
  };

  const steps: Record<Step, () => void> = {how, name: naming, model, take, clean: cleaning, transcript: transcriptCheck, consent, cloning, result};

  how();
  ctl.onEvent((e) => {
    if (recHost && step === 'take' && recHost(e)) return;
    if (e.name === 'dismiss') return cancelled();
    if (e.name === 'play' && e.id === 'rng') {
      ctl.presence(e.value === 'start' ? 'speaking' : 'waiting');
      return;
    }
    if (e.name === 'play' || e.name === 'seek') return playToggle(ctl, e, e.id === 'r-play' ? 3.5 : 4);
    if (e.name === 'change') return; // the consent tick, kept by the host
    switch (e.id) {
      case 'wf-cancel':
        return cancelled();
      case 'wf-back': {
        const prev = history.pop();
        if (!prev) return how();
        step = prev;
        // Re-show without pushing the step we leave.
        const before = history.length;
        steps[prev]();
        history.length = before;
        return;
      }
      case 'mode':
        st.mode = e.value as Mode;
        return naming();
      case 'nl': {
        const v = e.value as {name: string; lang: string};
        if (!v.name.trim()) return ctl.toast('Donnez un nom à la voix.', 'warning');
        st.name = v.name.trim();
        st.lang = v.lang;
        return model();
      }
      case 'mdl':
        st.model = String(e.value);
        return take();
      case 'rng': {
        const v = e.value as {start: number; end: number};
        st.take = Math.round((v.end - v.start) * 10) / 10;
        return ctl.patch([{op: 'set', id: 'rng', props: {start: v.start, end: v.end}}]);
      }
      case 'take-ok':
        return cleaning();
      case 'cl':
        return transcriptCheck();
      case 'tf':
        return consent();
      case 'consent':
        return e.value === 'confirm' ? cloning() : cancelled();
      case 'again':
        return how();
      case 'done':
        return ctl.goto('index');
    }
  });
};

// ------------------------------------------------------------ the backend's own fixtures

/**
 * The JSON the backend writes in crates/server/tests/stage_fixtures/server/
 * (dev server only, read at build time by Vite): `?demo=backend` lists
 * them, `&f=clone_voice/4_range` plays one as the host would send it.
 */
const FIXTURES = import.meta.glob('../../../crates/server/tests/stage_fixtures/server/**/*.json', {eager: true, import: 'default'}) as Record<string, unknown>;

const backend: Demo = (ctl) => {
  const names = Object.keys(FIXTURES)
    .map((k) => k.replace(/^.*\/stage_fixtures\/server\//, '').replace(/\.json$/, ''))
    .sort();
  const want = new URLSearchParams(location.search).get('f');
  const key = Object.keys(FIXTURES).find((k) => k.endsWith(`/${want}.json`));
  if (!want || !key) {
    ctl.scene(
      stack('root', [
        heading('h', 'Fixtures du serveur'),
        text('t', names.length ? 'Les messages que le serveur écrit pour ses tests, joués tels quels.' : 'Aucun fixture pour l’instant.', {tone: 'muted'}),
        n('choice', 'pick', {layout: 'chips', options: names.map((id) => ({id: id.replace(/[^a-z0-9_-]/gi, '_'), label: id}))}),
        back(),
      ]),
    );
    withBack(ctl, (e) => {
      if (e.id !== 'pick') return;
      const name = names.find((x) => x.replace(/[^a-z0-9_-]/gi, '_') === e.value);
      if (!name) return;
      const q = new URLSearchParams(location.search);
      q.set('f', name);
      location.search = `?${q.toString()}`;
    });
    return;
  }
  // One message, or several played in order (a scene, then what follows it).
  const v = FIXTURES[key];
  for (const msg of Array.isArray(v) ? v : [v]) ctl.raw(msg);
  ctl.onEvent((e) => ctl.toast(`${e.id} · ${e.name} → ${JSON.stringify(e.value ?? null)}`, 'neutral'));
};

// ------------------------------------------------------------ mirrored terminal

/**
 * The sign-in step that mirrors a program's terminal (`?demo=terminal`),
 * to look at on both themes: the backend's own step
 * (`choose_brain/en/4t_sign_in_terminal`) with a screen that uses what a
 * terminal can draw: a logo of block characters coloured cell by cell,
 * the sixteen named colours as text and as backgrounds, the attributes,
 * 24-bit colours too dark or too light to be read as given, a row as wide
 * as the grid, and a link. The terminal takes the keyboard: what is typed
 * shows as a toast (the demo has no program).
 */
const terminalScreen = (cols = 100, rows = 40) => {
  type Look = {fg?: number | string; bg?: number | string; bold?: boolean; dim?: boolean; italic?: boolean; underline?: boolean; inverse?: boolean};
  const lines: string[] = [];
  const styles: (Look & {len: number})[][] = [];
  /** One row from its parts: a text and how it is drawn. */
  const row = (...parts: [string, Look?][]) => {
    lines.push(parts.map(([t]) => t).join(''));
    styles.push(parts.map(([t, look]) => ({len: Array.from(t).length, ...(look ?? {})})));
  };
  const hex = (r: number, g: number, b: number) => `#${[r, g, b].map((v) => Math.round(v).toString(16).padStart(2, '0')).join('')}`;
  const logo = [
    ' ██████╗██╗     ██╗',
    '██╔════╝██║     ██║',
    '██║     ██║     ██║',
    '██║     ██║     ██║',
    '╚██████╗███████╗██║',
    ' ╚═════╝╚══════╝╚═╝',
  ];
  for (const l of logo) {
    const cells = Array.from(l);
    // Blue to red across the width, one colour per cell.
    row(...cells.map((c, i): [string, Look] => {
      const t = i / (cells.length - 1);
      return [c, {fg: hex(66 + (234 - 66) * t, 133 + (67 - 133) * t, 244 + (53 - 244) * t)}];
    }));
  }
  row(['']);
  row(['Welcome to '], ['Example CLI', {bold: true}], ['. You are currently not signed in.']);
  row(['']);
  row(['Select login method:', {fg: 8}]);
  row(['> 1. Google OAuth', {fg: '#0ac85a'}]);
  row(['  2. Use a Google Cloud project']);
  row(['']);
  row(['↑/↓ Navigate · enter Select', {dim: true}]);
  row(['']);
  const two = (i: number) => String(i).padStart(2, '0');
  row(...Array.from({length: 16}, (_, i): [string, Look] => [` ${two(i)} `, {fg: i}]));
  row(...Array.from({length: 16}, (_, i): [string, Look] => [` ${two(i)} `, {bg: i}]));
  row(['bold', {bold: true}], [' '], ['dim', {dim: true}], [' '], ['italic', {italic: true}], [' '], ['underline', {underline: true}], [' '],
    ['inverse', {inverse: true}], [' '], ['red inverse', {fg: 1, inverse: true}]);
  row(['#000000', {fg: '#000000'}], [' '], ['#000080', {fg: '#000080'}], [' '], ['#400000', {fg: '#400000'}], [' '], ['#1a1a1a', {fg: '#1a1a1a'}],
    [' '], [' on white ', {bg: '#ffffff'}], [' on yellow ', {bg: '#ffff00'}], [' black on navy ', {fg: '#000000', bg: '#000080'}]);
  // A ruler as wide as the grid the page asked for: the last column shows.
  row(...Array.from({length: Math.ceil(cols / 10)}, (_, i): [string, Look] =>
    ['0123456789'.slice(0, Math.min(10, cols - i * 10)), {fg: i % 2 ? 6 : 4}]));
  const address = 'https://login.example.org/oauth?state=abc';
  row(['Open '], [address, {underline: true}]);
  row(['> ']);
  // A grid shorter than the screen shows its last rows, as a terminal
  // that scrolled.
  const cut = Math.max(0, lines.length - rows);
  const link = [{row: lines.length - 2 - cut, col: 5, len: address.length}];
  return {lines: lines.slice(cut), styles: styles.slice(cut), cursor: {row: lines.length - 1 - cut, col: 2}, label: 'Example CLI',
    interactive: true, link, linkLabel: 'Open the sign-in page'};
};

const terminalDemo: Demo = (ctl) => {
  const key = Object.keys(FIXTURES).find((k) => k.endsWith('/choose_brain/en/4t_sign_in_terminal.json'));
  if (!key) {
    ctl.scene(stack('root', [n('terminal', 'sign-in-screen', terminalScreen(), undefined, true)]));
    return;
  }
  // The backend's own step, its screen replaced; drawn again at the size
  // the page says fits, as a program does when its terminal is resized.
  const show = (cols: number, rows = 40) => {
    const msg = JSON.parse(JSON.stringify(FIXTURES[key])) as {root: StageNode};
    const visit = (node: StageNode) => {
      const any = node as {id: string; props?: Props; children?: StageNode[]};
      if (any.id === 'sign-in-screen') any.props = terminalScreen(cols, rows);
      any.children?.forEach(visit);
    };
    visit(msg.root);
    ctl.raw(msg);
  };
  show(100);
  ctl.onEvent((e) => {
    const size = (e.value as {size?: {cols: number; rows: number}} | null)?.size;
    if (e.name === 'input' && size) show(size.cols, size.rows);
    else ctl.toast(`${e.id} · ${e.name} → ${JSON.stringify(e.value ?? null)}`, 'neutral');
  });
};

/**
 * The same step with a program that writes its lines once
 * (`?demo=terminal-code`): a banner, an address far longer than the grid
 * is wide, wrapped at its columns, then the prompt a code is pasted on.
 * The rows above the grid's are its history (change 57): the screen area
 * scrolls back to them and returns to the cursor on a key. What is typed
 * or pasted is written on the prompt's row (the demo has no program).
 */
const terminalCodeDemo: Demo = (ctl) => {
  const key = Object.keys(FIXTURES).find((k) => k.endsWith('/choose_brain/en/4t_sign_in_terminal.json'));
  let size = {cols: 100, rows: 30};
  let typed = '';
  const props = (): Props => {
    const address = `https://login.example.org/o/oauth2/auth?state=${'a1b2c3d4e5'.repeat(36)}`;
    const all: string[] = Array.from({length: 40}, (_, i) => `banner ${i + 1}`);
    all.push('Open this address to sign in:', '');
    for (let i = 0; i < address.length; i += size.cols) all.push(address.slice(i, i + size.cols));
    const prompt = `Paste the code: ${typed}`.slice(0, size.cols - 1);
    all.push('', prompt);
    const cut = Math.max(0, all.length - size.rows);
    return {lines: all.slice(cut), history: all.slice(0, cut), cursor: {row: all.length - 1 - cut, col: prompt.length},
      label: 'Example CLI', interactive: true};
  };
  const show = () => {
    if (!key) {
      ctl.scene(stack('root', [n('terminal', 'sign-in-screen', props(), undefined, true)]));
      return;
    }
    const msg = JSON.parse(JSON.stringify(FIXTURES[key])) as {root: StageNode};
    const visit = (node: StageNode) => {
      const any = node as {id: string; props?: Props; children?: StageNode[]};
      if (any.id === 'sign-in-screen') any.props = props();
      any.children?.forEach(visit);
    };
    visit(msg.root);
    ctl.raw(msg);
  };
  show();
  ctl.onEvent((e) => {
    const v = (e.value ?? {}) as {size?: {cols: number; rows: number}; text?: string; paste?: string; key?: string};
    if (e.name !== 'input') return;
    if (v.size) size = v.size;
    else if (v.key === 'Backspace') typed = typed.slice(0, -1);
    else typed += v.text ?? v.paste ?? '';
    show();
  });
};

/**
 * The same step while its program starts (`?demo=terminal-starting`,
 * change 58): the window at its size, a spinner and the host's text in it,
 * and the step's progress under it with its Cancel.
 */
const terminalStartingDemo: Demo = (ctl) => {
  const label = 'Starting Example CLI’s sign-in…';
  ctl.scene(stack('root', [
    n('card', 'wf-card', {title: 'Sign in to Example CLI'}, [
      n('terminal', 'sign-in-screen', {lines: [], label: 'Example CLI', busy: label}, undefined, true),
      n('progress', 'wf-answer', {label, cancellable: true}, undefined, true),
    ], true),
  ]));
};

// ------------------------------------------------------------ file browser

/** A pretend disk for `?demo=files`, answered as the host would (opaque ids per listing). */
const files: Demo = (ctl) => {
  type F = {name: string; dir?: F[]; size?: number; days?: number; secs?: number};
  const day = 86_400;
  const now = Math.floor(Date.now() / 1000);
  const many: F[] = Array.from({length: 24}, (_, i) => ({name: `Message vocal ${String(i + 1).padStart(2, '0')}.opus`, size: 40_000 + i * 3_100, days: i, secs: 8 + i}));
  const disk: F = {
    name: '',
    dir: [
      {name: 'Desktop', dir: [{name: 'capture.mov', size: 48_200_000, days: 2, secs: 74}]},
      {name: 'Documents', dir: [{name: 'Contrat.pdf', size: 210_000, days: 40}]},
      {
        name: 'Downloads',
        dir: [
          {name: 'Interviews', dir: [{name: 'interview Marie.m4a', size: 8_400_000, days: 9, secs: 612}, {name: 'interview Paul.mp3', size: 5_100_000, days: 12, secs: 398}]},
          {name: 'WhatsApp', dir: many},
          {name: 'Podcast épisode 12 - la voix humaine, enregistrement complet.mp3', size: 61_000_000, days: 1, secs: 3_725},
          {name: 'annonce répondeur.m4a', size: 310_000, days: 0, secs: 11.4},
          {name: 'facture.pdf', size: 92_000, days: 3},
          {name: 'notes.txt', size: 2_100, days: 5},
          {name: 'XAVIER-AUDIO-2026-11-20-15-12-12.m4a', size: 268_770, days: 1, secs: 16.8},
        ],
      },
      {name: 'Music', dir: [{name: 'chorale.flac', size: 31_000_000, days: 200, secs: 182}]},
      {name: 'Movies', dir: []},
    ],
  };
  const playable = /\.(mp3|m4a|opus|wav|flac|mov|mp4|ogg)$/i;
  const places = [
    {id: 'p-home', label: 'Dossier personnel', kind: 'home', path: []},
    {id: 'p-desktop', label: 'Bureau', kind: 'desktop', path: ['Desktop']},
    {id: 'p-documents', label: 'Documents', kind: 'documents', path: ['Documents']},
    {id: 'p-downloads', label: 'Téléchargements', kind: 'downloads', path: ['Downloads']},
    {id: 'p-music', label: 'Musique', kind: 'music', path: ['Music']},
    {id: 'p-movies', label: 'Films', kind: 'movies', path: ['Movies']},
    {id: 'p-vol0', label: 'Clé USB', kind: 'volume', path: ['USB']},
  ];
  const names: Record<string, string> = {Desktop: 'Bureau', Documents: 'Documents', Downloads: 'Téléchargements', Music: 'Musique', Movies: 'Films'};
  let path = ['Downloads'];
  let listing = 1;
  let all = false;
  let byDate = false;
  let page = 0;
  const size = 12;
  const folder = (p: string[]) => p.reduce<F | undefined>((f, part) => f?.dir?.find((x) => x.name === part), disk);
  const visible = () => {
    const f = folder(path);
    const list = (f?.dir ?? []).filter((x) => all || x.dir || playable.test(x.name));
    return list.sort((a, b) => Number(!!b.dir) - Number(!!a.dir) || (byDate ? (a.days ?? 0) - (b.days ?? 0) : a.name.localeCompare(b.name)));
  };
  const node = () => {
    const vis = visible();
    const f = folder(path);
    const hidden = (f?.dir ?? []).filter((x) => !x.dir && !playable.test(x.name)).length;
    const pages = Math.max(1, Math.ceil(vis.length / size));
    const entries = vis.slice(page * size, page * size + size).map((x, k) => ({
      id: `e${listing}-${page * size + k}`,
      name: x.name,
      kind: x.dir ? 'dir' : 'file',
      ...(x.dir ? {} : {size: x.size}),
      modified: now - (x.days ?? 0) * day - 3_600,
      ...(x.secs !== undefined ? {duration: x.secs} : {}),
      ...(!x.dir && !playable.test(x.name) ? {disabled: true} : {}),
    }));
    const crumbs = [{id: `c${listing}-0`, label: 'Dossier personnel'}, ...path.map((p, i) => ({id: `c${listing}-${i + 1}`, label: names[p] ?? p}))];
    return n(
      'files',
      'files',
      {
        crumbs,
        places: places.map(({path: _p, ...rest}) => rest),
        entries,
        showAll: all,
        sort: byDate ? 'date' : 'name',
        page,
        pages,
        total: vis.length,
        hidden: all ? 0 : hidden,
        canUp: path.length > 0,
        ...(path[0] === 'USB' ? {error: 'Clone Studio n’a pas accès à ce dossier. macOS demande votre accord la première fois (Réglages Système, Confidentialité et sécurité, Fichiers et dossiers) ; choisissez un autre dossier ou autorisez-le.'} : {}),
      },
      undefined,
      true,
    );
  };
  const scene = () =>
    trustAll(
      card('wf', 'Prenez la voix dans un fichier', [
        text('wf-known', 'Compris : Depuis un fichier audio · « John » · Français', {tone: 'muted'}),
        node(),
        n('button', 'act-finder', {label: 'Parcourir avec le Finder', tone: 'secondary', icon: 'file'}),
        n('form', 'answer', {fields: [{id: 'path', kind: 'text', label: 'Ou collez le chemin du fichier', value: '', placeholder: '/Users/…/message.m4a'}], submitLabel: 'Continuer'}),
        n('stack', 'wf-nav', {direction: 'row', align: 'between'}, [
          n('stack', 'wf-nav-2nd', {direction: 'row', gap: 'md'}, [n('button', 'back', {label: 'Retour', tone: 'secondary'}), n('button', 'cancel', {label: 'Annuler', tone: 'secondary', icon: 'close'})]),
        ]),
      ]),
    );
  const show = () => ctl.patch([{op: 'replace', id: 'files', node: trustAll(node())}]);
  ctl.scene(scene(), 'Prenez la voix dans un fichier');
  ctl.onEvent((e) => {
    if (e.id === 'back' || e.id === 'cancel') return ctl.goto('index');
    if (e.id === 'act-finder') return ctl.toast('Le Finder s’ouvrirait ici.', 'neutral');
    if (e.id !== 'files') return;
    const v = (e.value ?? {}) as Record<string, unknown>;
    const fresh = () => {
      listing++;
      page = 0;
    };
    if (v.action === 'open') {
      const [l, i] = String(v.entry).slice(1).split('-').map(Number);
      const x = l === listing ? visible()[i] : undefined;
      if (!x) return ctl.toast('Identifiant périmé : refusé.', 'warning');
      if (x.dir) {
        path = [...path, x.name];
        fresh();
      } else return ctl.toast(`Choisi : ${x.name}`, 'success');
    } else if (v.action === 'up') {
      path = path.slice(0, -1);
      fresh();
    } else if (v.action === 'crumb') {
      path = path.slice(0, Number(String(v.crumb).split('-')[1]));
      fresh();
    } else if (v.action === 'place') {
      path = [...(places.find((p) => p.id === v.place)?.path ?? [])];
      fresh();
    } else if (v.action === 'sort') {
      byDate = v.by === 'date';
      fresh();
    } else if (v.action === 'filter') {
      all = !!v.all;
      fresh();
    } else if (v.action === 'page') page = Number(v.page);
    show();
  });
};

/** `?demo=paste`: a pasted text, then a pasted image, as the host shows them (try pasting too). */
const paste: Demo = (ctl) => {
  const fr = ctl.lang === 'fr';
  const sceneOf = (id: string, p: import('../paste').Pasted, analysis: string | null, extra: string[]) => {
    const isImage = p.kind === 'image';
    const body: StageNode = isImage
      ? {id: 'paste-image', type: 'image', props: {paste: id, alt: fr ? 'L’image collée' : 'The pasted image', width: 640, height: 400}, trusted: true}
      : {id: 'paste-body', type: 'text', props: {text: p.text, clamp: 40, mono: /^https?:\/\//.test(p.text)}, trusted: true};
    const options = (isImage
      ? [['describe', fr ? 'Décrire l’image' : 'Describe the image'], ['extract-text', fr ? 'Extraire le texte' : 'Extract the text']]
      : [['summarize', fr ? 'Résumer' : 'Summarise'], ['translate', fr ? 'Traduire' : 'Translate'], ['read-aloud', fr ? 'Lire à voix haute' : 'Read it aloud']]
    ).concat(extra.map((l, i) => [`m${i + 1}`, l]));
    return {
      id: 'paste', type: 'stack', props: {direction: 'column', gap: 'md'}, trusted: true,
      children: [
        {id: 'paste-card', type: 'card', props: {title: isImage ? (fr ? 'Image collée' : 'Pasted image') : (fr ? 'Texte collé' : 'Pasted text')}, trusted: true, children: [
          {id: 'paste-meta', type: 'text', props: {text: isImage ? 'PNG · 640 × 400 · 48 ko' : `${fr ? 'Texte' : 'Text'} · ${p.kind === 'text' ? p.text.length : 0} ${fr ? 'caractères' : 'characters'}`, tone: 'muted', size: 'sm'}, trusted: true},
          body,
          {id: 'paste-sent', type: 'text', props: {text: fr ? 'Envoyé à Claude (API)' : 'Sent to Claude (API)', tone: 'muted', size: 'sm'}, trusted: true},
        ]},
        {id: 'paste-analysis', type: 'text', props: analysis ? {text: analysis} : {text: fr ? 'Analyse en cours…' : 'Analysing…', tone: 'muted'}, trusted: true},
        {id: 'paste-actions', type: 'choice', props: {question: fr ? 'Que voulez-vous en faire ?' : 'What should I do with it?', layout: 'chips', options: options.map(([oid, label]) => ({id: oid, label}))}, trusted: true},
        {id: 'paste-close', type: 'button', props: {label: fr ? 'Fermer' : 'Close', tone: 'secondary', icon: 'close'}, trusted: true},
      ],
    } as StageNode;
  };
  ctl.onPaste((id, p) => {
    ctl.clearTimers();
    ctl.scene(sceneOf(id, p, null, []), fr ? 'Collé' : 'Pasted');
    ctl.presence('thinking');
    ctl.after(1400, () => {
      ctl.scene(sceneOf(id, p, p.kind === 'image'
        ? (fr ? 'Une capture d’écran d’un tableau de bord, avec trois courbes et une légende.' : 'A screenshot of a dashboard with three curves and a legend.')
        : (fr ? 'Un court article de presse sur la météo à Lyon, en français.' : 'A short news article about the weather in Lyon, in French.'),
        [fr ? 'En faire une liste' : 'Make it a list']), fr ? 'Collé' : 'Pasted');
      ctl.presence('speaking');
      ctl.after(1600, () => ctl.presence('idle'));
    });
  });
  ctl.onEvent((e) => {
    if (e.id === 'paste-close') ctl.scene(null);
    else if (e.id === 'paste-actions') ctl.toast(`${fr ? 'Choisi' : 'Chosen'} : ${String(e.value)}`, 'info');
  });
  const text = fr
    ? 'Lyon : après une semaine de pluie, le soleil revient ce week-end. Les températures remonteront jusqu’à 18 degrés dimanche, avant un nouveau rafraîchissement lundi.'
    : 'Lyon: after a week of rain, the sun is back this weekend. Temperatures will climb to 18 degrees on Sunday before cooling again on Monday.';
  ctl.after(300, () => ctl.paste({kind: 'text', text}));
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="640" height="400"><rect width="640" height="400" fill="#1d2433"/>'
    + '<polyline fill="none" stroke="#6cf" stroke-width="6" points="20,350 160,220 300,260 440,120 620,80"/>'
    + '<polyline fill="none" stroke="#fc6" stroke-width="6" points="20,300 160,320 300,180 440,200 620,160"/></svg>';
  ctl.after(6000, () => ctl.paste({kind: 'image', blob: new Blob([svg], {type: 'image/svg+xml'}), type: 'image/png'}));
};

/**
 * The assistant's models as cards that fold (change 64), with invented
 * data: a subscription program in use with six models (one with
 * variants), two more ready, the local model to install, no key.
 * `&open=<card>` unfolds another card, `&older=1` reveals its older
 * models, `&model=orchestrator` shows the variants, `&ui=ar` right to
 * left. The demo answers the events as the host does.
 */
const brains: Demo = (ctl) => {
  const q = new URLSearchParams(location.search);
  const arabic = q.get('ui') === 'ar';
  const fr = !arabic && ctl.lang === 'fr';
  const w = <T,>(en: T, french: T, ar: T): T => (arabic ? ar : fr ? french : en);
  let open: string | null = q.get('open') ?? 'agy-cli';
  let older = q.get('older') === '1';
  let model = q.get('model') ?? 'neon';
  let level = 'high';
  let variant = 'carbon';
  const claude = ['Claude Sonnet 5.5', 'Claude Haiku 5.5', 'Claude Opus 5.5', 'Claude Fable 5.2', 'Claude Fable 5.1', 'Claude Fable 5', 'Claude Opus 5', 'Claude Sonnet 5', 'Claude Opus 4.8', 'Claude Opus 4.7'];
  const codex = Array.from({length: 11}, (_, i) => `GPT-5.${11 - i} Codex`);
  const levels = effortLevels(arabic);
  const scene = (): StageNode => {
    const models = w('models', 'modèles', 'نماذج');
    const ready = w('Ready', 'Prêt', 'جاهز');
    const levelWord = levels.find((l) => l.id === level)?.label.toLowerCase() ?? '';
    const groups = [
      {
        id: 'agy-cli', title: 'Antigravity', icon: 'antigravity', current: true, open: open === 'agy-cli',
        subtitle: `${w('With your Google subscription', 'Avec votre abonnement Google', 'باشتراكك في Google')} · ${model === 'orchestrator' ? 'Orchestrator' : 'Gemini 4 Neon'}${model === 'neon' ? ` · ${w('effort', 'effort', 'الجهد')}${fr ? ' ' : ''}: ${levelWord}` : ''}`,
      },
      {
        id: 'claude-cli', title: 'Claude Code', icon: 'claude', meta: ready, tone: 'ok', open: open === 'claude-cli',
        section: w('Ready to use', 'Prêts à utiliser', 'جاهزة للاستخدام'),
        subtitle: `${w('With your Claude subscription', 'Avec votre abonnement Claude', 'باشتراكك في Claude')} · 10 ${models}`,
        ...(older ? {} : {more: w('Show older models (6)', 'Afficher les modèles plus anciens (6)', 'إظهار النماذج الأقدم (6)')}),
      },
      {
        id: 'codex-cli', title: 'Codex', icon: 'chatgpt', meta: ready, tone: 'ok', open: open === 'codex-cli',
        section: w('Ready to use', 'Prêts à utiliser', 'جاهزة للاستخدام'),
        subtitle: `${w('With your ChatGPT subscription', 'Avec votre abonnement ChatGPT', 'باشتراكك في ChatGPT')} · 11 ${models}`,
      },
      {
        id: 'local', title: w('On this computer', 'Sur cet ordinateur', 'على هذا الحاسوب'), icon: 'chip', tone: 'warn', open: open === 'local',
        meta: w('Engine to install', 'Moteur à installer', 'المحرّك بحاجة إلى تثبيت'),
        section: w('To set up', 'À configurer', 'بحاجة إلى إعداد'),
        subtitle: `${w('Local model, nothing is sent', 'Modèle local, rien n’est envoyé', 'نموذج محلي، لا يُرسَل شيء')} · 2 ${models}`,
      },
      {
        id: 'api-key', title: w('With an API key', 'Avec une clé d’API', 'بمفتاح API'), icon: 'key', tone: 'warn', actions: true, open: open === 'api-key',
        meta: w('Key to add', 'Clé à ajouter', 'المفتاح بحاجة إلى إضافة'),
        section: w('To set up', 'À configurer', 'بحاجة إلى إعداد'),
        subtitle: 'Anthropic (Claude) · OpenAI · Google (Gemini) · Custom endpoint',
      },
    ];
    const keyState = w('Key to add', 'Clé à ajouter', 'المفتاح بحاجة إلى إضافة');
    const options = [
      {id: 'neon', label: 'Gemini 4 Neon', group: 'agy-cli'},
      {id: 'carbon', label: 'Gemini 4 Carbon', group: 'agy-cli', badge: w('Recommended for conversation', 'Recommandé pour la conversation', 'موصى به للمحادثة')},
      {id: 'hydrogen', label: 'Gemini 4 Hydrogen', group: 'agy-cli'},
      {id: 'orchestrator', label: 'Orchestrator', group: 'agy-cli'},
      {id: 'opus', label: 'Claude Opus 5.5', group: 'agy-cli'},
      {id: 'sonnet', label: 'Claude Sonnet 5.5', group: 'agy-cli'},
      ...claude.map((label, i) => ({id: `c${i}`, label, group: 'claude-cli', ...(i > 3 && !older ? {extra: true} : {})})),
      ...codex.map((label, i) => ({id: `x${i}`, label, group: 'codex-cli'})),
      {id: 'l0', label: 'Gemma 4 12B', group: 'local', description: w('7.3 GB · to install', '7,3 Go · à installer', '7.3 غيغابايت · للتثبيت')},
      {id: 'l1', label: 'Qwen 3.5 9B', group: 'local', description: w('5.6 GB · to install', '5,6 Go · à installer', '5.6 غيغابايت · للتثبيت')},
      {id: 'anthropic', label: 'Anthropic (Claude)', icon: 'claude', group: 'api-key', description: keyState},
      {id: 'openai', label: 'OpenAI', icon: 'chatgpt', group: 'api-key', description: keyState},
      {id: 'google', label: 'Google (Gemini)', icon: 'gemini', group: 'api-key', description: keyState},
      {id: 'custom', label: 'Custom endpoint', icon: 'endpoint', group: 'api-key', description: w('Address to give', 'Adresse à indiquer', 'العنوان بحاجة إلى تحديد')},
    ];
    // The controls of the model in use, in its card: its effort, or its variants.
    const controls: StageNode[] =
      model === 'orchestrator'
        ? [n('choice', 'act-variant', {
            layout: 'chips', question: w('Variant', 'Variante', 'النسخة'), value: variant,
            options: [{id: 'neon', label: 'Neon'}, {id: 'carbon', label: 'Carbon'}, {id: 'argon', label: 'Argon'}],
          })]
        : model === 'neon'
          ? [n('input', 'act-effort', {kind: 'steps', label: w('Reasoning effort', 'Effort de raisonnement', 'جهد الاستدلال'), value: level, options: levels})]
          : [];
    return n('card', 'wf', {title: w('Assistant’s intelligence', 'Intelligence de l’assistant', 'ذكاء المساعد')}, [
      n('text', 'wf-sub', {text: w('The model that answers. One is used at a time.', 'Le modèle qui répond. Un seul est utilisé à la fois.', 'النموذج الذي يجيب. يُستخدم نموذج واحد في كل مرة.'), tone: 'muted'}),
      n('choice', 'answer', {layout: 'accordion', question: w('Model', 'Modèle', 'النموذج'), groups, options, value: model}, open === 'agy-cli' ? controls : []),
    ]);
  };
  ctl.scene(scene());
  ctl.onEvent((e) => {
    const v = e.value as Record<string, unknown> | string;
    if (e.id === 'answer' && e.name === 'press' && typeof v === 'object') {
      if (typeof v.group === 'string') open = v.open ? v.group : null;
      if (typeof v.more === 'string') older = true;
    } else if (e.id === 'answer' && e.name === 'select' && typeof v === 'string') {
      if (['neon', 'carbon', 'hydrogen', 'orchestrator', 'opus', 'sonnet'].includes(v)) model = v;
      else ctl.toast(`select → ${v}`, 'neutral');
    } else if (e.id === 'act-effort' && typeof v === 'string') level = v;
    else if (e.id === 'act-variant' && typeof v === 'string') variant = v;
    ctl.scene(scene());
  });
  ctl.presence('waiting');
};

/** The effort levels with their words and lines, as the host sends them. */
const effortLevels = (arabic: boolean) =>
  arabic
    ? [
        {id: 'low', label: 'منخفض', description: 'استدلال قليل: إجابات سريعة.'},
        {id: 'medium', label: 'متوسط', description: 'توازن بين الاستدلال والسرعة.'},
        {id: 'high', label: 'مرتفع', description: 'استدلال أكثر: إجابات أبطأ.'},
        {id: 'xhigh', label: 'مرتفع جدًا', description: 'استدلال أكثر بكثير: أبطأ من ذلك.'},
      ]
    : [
        {id: 'low', label: 'Low', description: 'Little reasoning: fast answers.'},
        {id: 'medium', label: 'Medium', description: 'Balanced reasoning and speed.'},
        {id: 'high', label: 'High', description: 'More reasoning: slower answers.'},
        {id: 'xhigh', label: 'Extra high', description: 'Much more reasoning: slower still.'},
      ];

/**
 * The setup's model step: the provider's models one per line and, under
 * them, the effort of the model selected (`&model=<id>&level=<id>` choose
 * what is shown selected; `&ui=ar` for right to left).
 */
const brainModel: Demo = (ctl) => {
  const q = new URLSearchParams(location.search);
  const arabic = q.get('ui') === 'ar';
  const model = q.get('model') ?? 'gemini-4-neon';
  const level = q.get('level') ?? undefined;
  const all = ['low', 'medium', 'high', 'xhigh'];
  const by: Record<string, {options: string[]; value?: string}> = {
    'gemini-4-neon': {options: all, value: 'high'},
    'gemini-4-carbon': {options: all.slice(0, 3), value: 'medium'},
    'gemini-4-hydrogen': {options: all, value: 'high'},
    'claude-opus-5-5': {options: all.slice(0, 3), value: 'low'},
    'claude-sonnet-5-5': {options: all.slice(0, 3), value: 'low'},
  };
  if (level && by[model]?.options.includes(level)) by[model].value = level;
  ctl.scene(
    n('card', 'wf', {title: arabic ? 'نموذج Antigravity' : 'Antigravity: model'}, [
      n('form', 'answer', {
        submitLabel: arabic ? 'متابعة' : 'Continue',
        fields: [
          {
            id: 'model', kind: 'radio', label: arabic ? 'النموذج' : 'Model', value: model,
            options: [
              {id: 'gemini-4-neon', label: 'Gemini 4 Neon', current: true},
              {id: 'gemini-4-carbon', label: 'Gemini 4 Carbon', badge: arabic ? 'موصى به للمحادثة' : 'Recommended for conversation'},
              {id: 'gemini-4-hydrogen', label: 'Gemini 4 Hydrogen'},
              {id: 'gemini-pro-orchestrator', label: 'Orchestrator (Carbon)'},
              {id: 'claude-opus-5-5', label: 'Claude Opus 5.5'},
              {id: 'claude-sonnet-5-5', label: 'Claude Sonnet 5.5'},
            ],
          },
          {id: 'effort', kind: 'steps', label: arabic ? 'جهد الاستدلال' : 'Reasoning effort', value: by[model]?.value, options: effortLevels(arabic), follows: 'model', by},
        ],
      }),
    ]),
  );
  ctl.onEvent((e) => ctl.toast(`${e.name} → ${JSON.stringify(e.value)}`, 'neutral'));
  ctl.presence('waiting');
};

const projectDemo: Demo = (ctl) => {
  ctl.scene(
    trustAll(
      n('card', 'wf', {title: 'Projet'}, [
        n('notice', 'voice-hint', {
          tone: 'danger',
          icon: 'mic',
          text: 'Dites : « démarre un projet » ou « reprends le projet … »',
        }),
        n('form', 'answer', {
          submitLabel: 'Oui',
          focus: 1,
          fields: [
            {
              id: 'text',
              kind: 'text',
              label: 'Nom du projet',
              value: 'Annonces immobilières',
              help: '« Annonces immobilières », c’est bien ça ?',
            },
          ],
        }),
        n('stack', 'confirm-actions', {direction: 'row', gap: 'sm'}, [
          n('button', 'act-correct', {label: 'Non, le corriger', tone: 'secondary'}),
        ]),
      ]),
    ),
    'Projet',
  );
  ctl.onEvent((e) => ctl.toast(`${e.name} → ${JSON.stringify(e.value)}`, 'neutral'));
  ctl.presence('waiting');
};

export const DEMOS: Record<string, Demo> = {
  brains,
  'brain-model': brainModel,
  project: projectDemo,
  paste,
  backend,
  index,
  presence,
  still,
  icons,
  terminal: terminalDemo,
  'terminal-code': terminalCodeDemo,
  'terminal-starting': terminalStartingDemo,
  empty,
  voices,
  choice,
  confirm,
  form,
  progress,
  recorder,
  range,
  transcript,
  settings,
  custom,
  patch,
  clone,
  files,
};
