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

import {AR} from './locales/ar';
import {DE} from './locales/de';
import {ES} from './locales/es';
import {HE} from './locales/he';
import {IT} from './locales/it';
import {JA} from './locales/ja';
import {KO} from './locales/ko';
import {NL} from './locales/nl';
import {PT} from './locales/pt';
import {ZH} from './locales/zh';

/**
 * The page's own few words. Everything else on the stage is text the
 * server sends, already in the user's language.
 */
const EN = {
  install: {preparing: 'Preparing', downloading: 'Downloading', installing: 'Installing',
    finishing: 'Finishing', installed: 'Installed', cancelled: 'Installation cancelled', failed: 'Installation failed'},
  ignored: {
    'not-recognised': "Voice not recognised: too short to be sure it's you",
    'other-voice': "That was not your voice",
    'own-voice': "That was my own voice",
    'clip-echo': "That was the sound of the excerpt",
    'no-words': "I did not catch any words",
    asleep: (n: string) => `Asleep: say “${n}” to wake me`,
    // Without a name (the user has not given one yet).
    hintUnnamed: 'say a longer sentence',
    asleepUnnamed: 'Asleep: press “Wake up” to wake me',
    blocked: "I am blocked: see the explanation",
    busy: "I was busy: ask again",
    'not-handled': "I heard you but did nothing with it: say it again",
    filterOff: "Turn off the voice filter",
  },
  reconnecting: 'Reconnecting…',
  connecting: 'Connecting…',
  disconnected: 'Disconnected',
  noToken: 'Open the stage from Clone Studio: this link has no access token.',
  refused: 'The stage refused this page. Open it again from Clone Studio.',
  listening: 'Listening',
  consentHelper: 'Tick the box to continue.',
  volume: 'System output volume',
  usingVoice: (name: string) => `Using voice ${name}`,
  clearActiveVoice: 'Stop using this voice',
  close: 'Close',
  cancel: 'Cancel',
  record: 'Record',
  stop: 'Stop',
  recordAgain: 'Record again',
  play: 'Play',
  stopPlaying: 'Stop',
  pausePlaying: 'Pause',
  resumePlaying: 'Resume',
  playerPosition: 'Playback position',
  navBack: 'Back',
  navForward: 'Forward',
  rangeStart: 'Start',
  rangeEnd: 'End',
  rangeLength: 'Length',
  listenSelection: 'Listen to the selection',
  selected: 'Selected',
  verified: 'Clone Studio',
  verifiedHint: 'Shown by Clone Studio itself, not by the assistant.',
  requestOf: (i: number, n: number) => `Request ${i} of ${n}`,
  secretSet: 'Set',
  secretUnset: 'Not set',
  run: 'Run',
  /** The spoken status while the assistant searches the web (`presence.activity`). */
  searchingWeb: 'Searching the web',
  /** A source's button: opens the page in the browser. */
  openPage: 'Open',
  openPageLabel: (site: string) => `Open ${site} in the browser`,
  you: 'You',
  assistant: 'Assistant',
  showMore: 'Show all',
  showLess: 'Show less',
  copy: 'Copy',
  copied: 'Copied',
  /** The mark of a list item in use (`current` on a `list` item). */
  current: {inUse: 'In use', assistant: "Assistant's voice", default: 'Default'},
  zoomImage: 'Enlarge the image',
  pasteRefused: (why: string) => `Not pasted: ${why}`,
  pasteFailed: 'The paste could not be sent to the app.',
  dropHere: 'Drop to give it to the assistant',
  files: {
    places: 'Places',
    up: 'Up',
    upHint: 'Parent folder',
    name: 'Name',
    date: 'Date',
    size: 'Size',
    length: 'Length',
    sortBy: 'Sort by',
    showAll: 'Show all files',
    hidden: (n: number) => (n === 1 ? '1 other file hidden' : `${n} other files hidden`),
    empty: 'Nothing here that can be used.',
    page: (i: number, n: number) => `Page ${i} of ${n}`,
    prev: 'Previous',
    next: 'Next',
    folder: 'Folder',
    cannotRead: 'Cannot be read',
    link: 'Link',
    list: 'Files',
    back: 'Back',
    forward: 'Forward',
    backHint: (apple: boolean) => `Previous folder (${apple ? '⌘' : 'Alt'}+←)`,
    forwardHint: (apple: boolean) => `Next folder (${apple ? '⌘' : 'Alt'}+→)`,
    navigation: 'Navigation',
    selection: 'Selection',
    remove: (name: string) => `Remove ${name}`,
    clear: 'Unselect all',
    open: 'Open',
    openCount: (n: number) => `Open (${n})`,
    selected: (n: number) => (n === 1 ? '1 item selected' : `${n} items selected`),
    noneSelected: 'Nothing selected',
    selectRow: (name: string) => `Select ${name}`,
  },
  press: {
    stop: 'Stop the answer',
    retry: 'Try again',
    wake: 'Wake up',
    finish: 'Send now',
    pause: 'Pause listening',
    resume: 'Resume listening',
  },
  state: {
    idle: 'Idle',
    waiting: 'Waiting for your voice',
    hearing: 'Listening',
    transcribing: 'Transcribing',
    thinking: 'Thinking',
    tool: 'Working',
    speaking: 'Speaking',
    sleeping: 'Asleep',
    paused: 'Paused',
    blocked: 'Blocked',
    loading: 'Loading',
    ignored: 'Another voice was ignored',
  },
  models: {
    group: 'Active models',
    stt: 'Speech recognition',
    brain: 'Intelligence',
    tts: 'Speech synthesis',
    notInstalled: 'Not installed',
    notConfigured: 'Not configured',
  },
  actions: {
    sub: 'Shortcuts',
    title: 'Actions',
    heading: 'What would you like to do?',
    voices: 'Create / clone a voice',
    voicesHint: 'Manage your voices or clone a new one',
    generate: 'Generate a voice message',
    generateHint: 'Write or dictate text spoken with a cloned voice',
    whatsapp: 'WhatsApp',
    whatsappHint: 'Open WhatsApp inside the assistant',
    projects: 'Projects',
    projectsHint: 'Work on your projects and coding tasks',
  },
};

export type Strings = typeof EN;

const FR: Strings = {
  install: {preparing: 'Préparation', downloading: 'Téléchargement', installing: 'Installation',
    finishing: 'Finalisation', installed: 'Installé', cancelled: 'Installation annulée', failed: 'Échec de l’installation'},
  ignored: {
    'not-recognised': "Voix non reconnue : phrase trop courte pour être sûr que c’est vous",
    'other-voice': "Ce n’était pas votre voix",
    'own-voice': "C’était ma propre voix",
    'clip-echo': "C’était le son de l’extrait",
    'no-words': "Je n’ai pas compris de mots",
    asleep: (n: string) => `En veille : dites « ${n} » pour me réveiller`,
    // Without a name (the user has not given one yet).
    hintUnnamed: 'dites une phrase plus longue',
    asleepUnnamed: 'En veille : appuyez sur « Réveiller » pour me réveiller',
    blocked: "Je suis bloqué : voir l’explication",
    busy: "J’étais occupé : redemandez",
    'not-handled': "Je vous ai entendu sans rien en faire : redites-le",
    filterOff: "Désactiver le filtre de voix",
  },
  reconnecting: 'Reconnexion…',
  connecting: 'Connexion…',
  disconnected: 'Déconnecté',
  noToken: 'Ouvrez la scène depuis Clone Studio : ce lien n’a pas de jeton d’accès.',
  refused: 'La scène a refusé cette page. Rouvrez-la depuis Clone Studio.',
  listening: 'À l’écoute',
  consentHelper: 'Cochez la case pour continuer.',
  volume: 'Volume de sortie du système',
  usingVoice: (name: string) => `Utilisation de la voix ${name}`,
  clearActiveVoice: 'Arrêter d’utiliser cette voix',
  close: 'Fermer',
  cancel: 'Annuler',
  record: 'Enregistrer',
  stop: 'Arrêter',
  recordAgain: 'Recommencer',
  play: 'Écouter',
  stopPlaying: 'Arrêter',
  pausePlaying: 'Pause',
  resumePlaying: 'Reprendre',
  playerPosition: 'Position de lecture',
  navBack: 'Retour',
  navForward: 'Suivant',
  rangeStart: 'Début',
  rangeEnd: 'Fin',
  rangeLength: 'Durée',
  listenSelection: 'Écouter la sélection',
  selected: 'Sélectionné',
  verified: 'Clone Studio',
  verifiedHint: 'Affiché par Clone Studio lui-même, pas par l’assistant.',
  requestOf: (i: number, n: number) => `Demande ${i} sur ${n}`,
  secretSet: 'Défini',
  secretUnset: 'Non défini',
  run: 'Lancer',
  searchingWeb: 'Recherche sur le web',
  openPage: 'Ouvrir',
  openPageLabel: (site: string) => `Ouvrir ${site} dans le navigateur`,
  you: 'Vous',
  assistant: 'Assistant',
  showMore: 'Tout afficher',
  showLess: 'Réduire',
  copy: 'Copier',
  copied: 'Copié',
  current: {inUse: 'En cours d’utilisation', assistant: 'Voix de l’assistant', default: 'Par défaut'},
  zoomImage: 'Agrandir l’image',
  pasteRefused: (why: string) => `Non collé : ${why}`,
  pasteFailed: 'Le contenu collé n’a pas pu être envoyé à l’application.',
  dropHere: 'Déposez pour le donner à l’assistant',
  files: {
    places: 'Emplacements',
    up: 'Remonter',
    upHint: 'Dossier parent',
    name: 'Nom',
    date: 'Date',
    size: 'Taille',
    length: 'Durée',
    sortBy: 'Trier par',
    showAll: 'Afficher tous les fichiers',
    hidden: (n: number) => (n === 1 ? '1 autre fichier masqué' : `${n} autres fichiers masqués`),
    empty: 'Rien d’utilisable ici.',
    page: (i: number, n: number) => `Page ${i} sur ${n}`,
    prev: 'Précédente',
    next: 'Suivante',
    folder: 'Dossier',
    cannotRead: 'Illisible',
    link: 'Lien',
    list: 'Fichiers',
    back: 'Précédent',
    forward: 'Suivant',
    backHint: (apple: boolean) => `Dossier précédent (${apple ? '⌘' : 'Alt'}+←)`,
    forwardHint: (apple: boolean) => `Dossier suivant (${apple ? '⌘' : 'Alt'}+→)`,
    navigation: 'Navigation',
    selection: 'Sélection',
    remove: (name: string) => `Retirer ${name}`,
    clear: 'Tout désélectionner',
    open: 'Ouvrir',
    openCount: (n: number) => `Ouvrir (${n})`,
    selected: (n: number) => (n === 1 ? '1 élément sélectionné' : `${n} éléments sélectionnés`),
    noneSelected: 'Rien de sélectionné',
    selectRow: (name: string) => `Sélectionner ${name}`,
  },
  press: {
    stop: 'Arrêter la réponse',
    retry: 'Réessayer',
    wake: 'Réveiller',
    finish: 'Envoyer maintenant',
    pause: 'Mettre l’écoute en pause',
    resume: 'Reprendre l’écoute',
  },
  state: {
    idle: 'Au repos',
    waiting: 'En attente de votre voix',
    hearing: 'À l’écoute',
    transcribing: 'Transcription',
    thinking: 'Réflexion',
    tool: 'Action en cours',
    speaking: 'Parle',
    sleeping: 'En veille',
    paused: 'En pause',
    blocked: 'Bloqué',
    ignored: 'Une autre voix a été ignorée',
    loading: 'Chargement',
  },
  models: {
    group: 'Modèles actifs',
    stt: 'Reconnaissance vocale',
    brain: 'Intelligence',
    tts: 'Synthèse vocale',
    notInstalled: 'Non installé',
    notConfigured: 'Non configuré',
  },
  actions: {
    sub: 'Raccourcis',
    title: 'Actions',
    heading: 'Que souhaitez-vous faire ?',
    voices: 'Créer / cloner une voix',
    voicesHint: 'Gérer vos voix ou en cloner une nouvelle',
    generate: 'Générer un message vocal',
    generateHint: 'Écrire ou dicter un message lu avec une voix clonée',
    whatsapp: 'WhatsApp',
    whatsappHint: 'Ouvrir WhatsApp dans l’assistant',
    projects: 'Projets',
    projectsHint: 'Travailler sur vos projets et tâches de code',
  },
};

/**
 * The page's own words follow the interface language (`welcome.uiLocale`,
 * else `?ui=`, else the browser's), the same twelve as the app; the texts
 * the host builds (workflow steps, cards) are in the assistant's language
 * (`welcome.locale`) and come as they are. Chinese of any script or region
 * gets Simplified; `iw` is Hebrew.
 */
const LOCALES: Record<string, Strings> = {en: EN, fr: FR, de: DE, es: ES, it: IT, pt: PT, nl: NL, zh: ZH, ja: JA, ko: KO, ar: AR, he: HE};
const RTL = new Set(['ar', 'he']);

let current: Strings = EN;
let currentLocale = 'en';

/** The supported language for a tag (`fr-BE` → `fr`, `zh-TW` → `zh`), or null. */
export function localeOf(tag: string | null | undefined): string | null {
  const primary = (tag ?? '').trim().toLowerCase().split(/[-_;.@]/)[0];
  const code = primary === 'iw' ? 'he' : primary;
  return Object.prototype.hasOwnProperty.call(LOCALES, code) ? code : null;
}

/** The first supported of `tags`, else English; sets `lang` and `dir`. */
export function setLocale(...tags: (string | null | undefined)[]) {
  currentLocale = tags.map(localeOf).find((l) => l !== null) ?? 'en';
  current = LOCALES[currentLocale];
  document.documentElement.lang = currentLocale;
  document.documentElement.dir = RTL.has(currentLocale) ? 'rtl' : 'ltr';
}

export const t = (): Strings => current;
export const locale = () => currentLocale;
/** For `Intl`: Arabic keeps Western digits, as in the app (`locales.ts`). */
export const intlLocale = () => (currentLocale === 'ar' ? 'ar-u-nu-latn' : currentLocale);

/** Seconds as m:ss. */
export function clock(secs: number) {
  const s = Math.max(0, Math.round(secs));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

/** Seconds with one decimal, in the page's locale ("4,5 s"). */
export function secs(v: number) {
  return `${v.toLocaleString(intlLocale(), {minimumFractionDigits: 1, maximumFractionDigits: 1})} s`;
}
