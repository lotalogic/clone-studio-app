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

// Stage page words in Italian. Machine-produced: needs review by a native speaker.
import type {Strings} from '../i18n';

export const IT: Strings = {
  install: {preparing: 'Preparazione', downloading: 'Download', installing: 'Installazione',
    finishing: 'Completamento', installed: 'Installato', cancelled: 'Installazione annullata', failed: 'Installazione non riuscita'},
  ignored: {
    'not-recognised': "Voce non riconosciuta: troppo breve per essere sicuro che sia lei",
    'other-voice': "Non era la sua voce",
    'own-voice': "Era la mia voce",
    'clip-echo': "Era il suono dell’estratto",
    'no-words': "Non ho capito nessuna parola",
    asleep: (n: string) => `In pausa: dica «${n}» per svegliarmi`,
    // Without a name (the user has not given one yet).
    hintUnnamed: 'dica una frase più lunga',
    asleepUnnamed: 'In pausa: prema «Risveglia» per svegliarmi',
    blocked: "Sono bloccato: vedi la spiegazione",
    busy: "Ero occupato: lo richieda",
    'not-handled': "L'ho sentita ma non ne ho fatto nulla: lo ripeta",
    filterOff: "Disattiva il filtro vocale",
  },
  reconnecting: 'Riconnessione…',
  connecting: 'Connessione…',
  disconnected: 'Disconnesso',
  noToken: 'Apri la scena da Clone Studio: questo link non ha un token di accesso.',
  refused: 'La scena ha rifiutato questa pagina. Riaprila da Clone Studio.',
  listening: 'In ascolto',
  consentHelper: 'Seleziona la casella per continuare.',
  volume: 'Volume di uscita del sistema',
  usingVoice: (name: string) => `Uso della voce ${name}`,
  clearActiveVoice: 'Smetti di usare questa voce',
  close: 'Chiudi',
  cancel: 'Annulla',
  record: 'Registra',
  stop: 'Ferma',
  recordAgain: 'Registra di nuovo',
  play: 'Riproduci',
  stopPlaying: 'Ferma',
  pausePlaying: 'Pausa',
  resumePlaying: 'Riprendi',
  playerPosition: 'Posizione di riproduzione',
  navBack: 'Indietro',
  navForward: 'Avanti',
  rangeStart: 'Inizio',
  rangeEnd: 'Fine',
  rangeLength: 'Durata',
  listenSelection: 'Ascolta la selezione',
  selected: 'Selezionato',
  verified: 'Clone Studio',
  verifiedHint: 'Mostrato da Clone Studio stesso, non dall’assistente.',
  requestOf: (i: number, n: number) => `Richiesta ${i} di ${n}`,
  secretSet: 'Impostato',
  secretUnset: 'Non impostato',
  run: 'Esegui',
  searchingWeb: 'Ricerca sul web',
  openPage: 'Apri',
  openPageLabel: (site: string) => `Apri ${site} nel browser`,
  you: 'Tu',
  assistant: 'Assistente',
  showMore: 'Mostra tutto',
  showLess: 'Mostra meno',
  copy: 'Copia',
  copied: 'Copiato',
  current: {inUse: 'In uso', assistant: 'Voce dell’assistente', default: 'Predefinito'},
  zoomImage: 'Ingrandisci l’immagine',
  pasteRefused: (why: string) => `Non incollato: ${why}`,
  pasteFailed: 'Il contenuto incollato non è stato inviato all’app.',
  dropHere: 'Rilascia per darlo all’assistente',
  files: {
    places: 'Posizioni',
    up: 'Su',
    upHint: 'Cartella superiore',
    name: 'Nome',
    date: 'Data',
    size: 'Dimensione',
    length: 'Durata',
    sortBy: 'Ordina per',
    showAll: 'Mostra tutti i file',
    hidden: (n: number) => (n === 1 ? '1 altro file nascosto' : `Altri ${n} file nascosti`),
    empty: 'Niente di utilizzabile qui.',
    page: (i: number, n: number) => `Pagina ${i} di ${n}`,
    prev: 'Precedente',
    next: 'Successiva',
    folder: 'Cartella',
    cannotRead: 'Illeggibile',
    link: 'Collegamento',
    list: 'File',
    back: 'Indietro',
    forward: 'Avanti',
    backHint: (apple: boolean) => `Cartella precedente (${apple ? '⌘' : 'Alt'}+←)`,
    forwardHint: (apple: boolean) => `Cartella successiva (${apple ? '⌘' : 'Alt'}+→)`,
    navigation: 'Navigazione',
    selection: 'Selezione',
    remove: (name: string) => `Rimuovi ${name}`,
    clear: 'Deseleziona tutto',
    open: 'Apri',
    openCount: (n: number) => `Apri (${n})`,
    selected: (n: number) => (n === 1 ? '1 elemento selezionato' : `${n} elementi selezionati`),
    noneSelected: 'Nessuna selezione',
    selectRow: (name: string) => `Seleziona ${name}`,
  },
  press: {
    stop: 'Ferma la risposta',
    retry: 'Riprova',
    wake: 'Risveglia',
    finish: 'Invia ora',
    pause: 'Metti in pausa l’ascolto',
    resume: 'Riprendi l’ascolto',
  },
  state: {
    idle: 'A riposo',
    waiting: 'In attesa della tua voce',
    hearing: 'In ascolto',
    transcribing: 'Trascrizione',
    thinking: 'Sta pensando',
    tool: 'Al lavoro',
    speaking: 'Sta parlando',
    sleeping: 'Dorme',
    paused: 'In pausa',
    blocked: 'Bloccato',
    loading: 'Caricamento',
    ignored: 'Un’altra voce è stata ignorata',
  },
  models: {
    group: 'Modelli attivi',
    stt: 'Riconoscimento vocale',
    brain: 'Intelligenza',
    tts: 'Sintesi vocale',
    notInstalled: 'Non installato',
    notConfigured: 'Non configurato',
  },
  actions: {
    sub: 'Scorciatoie',
    title: 'Azioni',
    heading: 'Cosa vuoi fare?',
    voices: 'Crea / clona una voce',
    voicesHint: 'Gestisci le tue voci o clonane una nuova',
    generate: 'Genera un messaggio vocale',
    generateHint: 'Scrivi o detta un testo letto con una voce clonata',
    whatsapp: 'WhatsApp',
    whatsappHint: 'Apri WhatsApp nell’assistente',
    projects: 'Progetti',
    projectsHint: 'Lavora sui tuoi progetti e attività di codice',
  },
};
