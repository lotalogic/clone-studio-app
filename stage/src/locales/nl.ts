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

// Stage page words in Dutch. Machine-produced: needs review by a native speaker.
import type {Strings} from '../i18n';

export const NL: Strings = {
  install: {preparing: 'Voorbereiden', downloading: 'Downloaden', installing: 'Installeren',
    finishing: 'Afronden', installed: 'Geïnstalleerd', cancelled: 'Installatie geannuleerd', failed: 'Installatie mislukt'},
  ignored: {
    'not-recognised': "Stem niet herkend: te kort om zeker te zijn dat u het bent",
    'other-voice': "Dat was niet uw stem",
    'own-voice': "Dat was mijn eigen stem",
    'clip-echo': "Dat was het geluid van het fragment",
    'no-words': "Ik heb geen woorden verstaan",
    asleep: (n: string) => `In slaap: zeg „${n}” om me te wekken`,
    // Without a name (the user has not given one yet).
    hintUnnamed: 'zeg een langere zin',
    asleepUnnamed: 'In slaap: druk op „Wekken” om me te wekken',
    blocked: "Ik ben geblokkeerd: zie de uitleg",
    busy: "Ik was bezig: vraag het opnieuw",
    'not-handled': "Ik hoorde u, maar deed er niets mee: zeg het nog eens",
    filterOff: "Stemfilter uitzetten",
  },
  reconnecting: 'Opnieuw verbinden…',
  connecting: 'Verbinden…',
  disconnected: 'Verbinding verbroken',
  noToken: 'Open het podium vanuit Clone Studio: deze link heeft geen toegangstoken.',
  refused: 'Het podium heeft deze pagina geweigerd. Open hem opnieuw vanuit Clone Studio.',
  listening: 'Luistert',
  consentHelper: 'Vink het vakje aan om verder te gaan.',
  volume: 'Uitvoervolume van het systeem',
  usingVoice: (name: string) => `Stem ${name} in gebruik`,
  clearActiveVoice: 'Stop met het gebruiken van deze stem',
  close: 'Sluiten',
  cancel: 'Annuleren',
  record: 'Opnemen',
  stop: 'Stoppen',
  recordAgain: 'Opnieuw opnemen',
  play: 'Afspelen',
  stopPlaying: 'Stoppen',
  pausePlaying: 'Pauzeren',
  resumePlaying: 'Hervatten',
  playerPosition: 'Afspeelpositie',
  navBack: 'Terug',
  navForward: 'Vooruit',
  rangeStart: 'Begin',
  rangeEnd: 'Einde',
  rangeLength: 'Duur',
  listenSelection: 'Selectie beluisteren',
  selected: 'Geselecteerd',
  verified: 'Clone Studio',
  verifiedHint: 'Getoond door Clone Studio zelf, niet door de assistent.',
  requestOf: (i: number, n: number) => `Verzoek ${i} van ${n}`,
  secretSet: 'Ingesteld',
  secretUnset: 'Niet ingesteld',
  run: 'Uitvoeren',
  searchingWeb: 'Zoekt op het web',
  openPage: 'Openen',
  openPageLabel: (site: string) => `${site} openen in de browser`,
  you: 'Jij',
  assistant: 'Assistent',
  showMore: 'Alles tonen',
  showLess: 'Minder tonen',
  copy: 'Kopiëren',
  copied: 'Gekopieerd',
  current: {inUse: 'In gebruik', assistant: 'Stem van de assistent', default: 'Standaard'},
  zoomImage: 'Afbeelding vergroten',
  pasteRefused: (why: string) => `Niet geplakt: ${why}`,
  pasteFailed: 'Wat je hebt geplakt kon niet naar de app worden gestuurd.',
  dropHere: 'Loslaten om het aan de assistent te geven',
  files: {
    places: 'Locaties',
    up: 'Omhoog',
    upHint: 'Bovenliggende map',
    name: 'Naam',
    date: 'Datum',
    size: 'Grootte',
    length: 'Duur',
    sortBy: 'Sorteren op',
    showAll: 'Alle bestanden tonen',
    hidden: (n: number) => (n === 1 ? '1 ander bestand verborgen' : `${n} andere bestanden verborgen`),
    empty: 'Niets bruikbaars hier.',
    page: (i: number, n: number) => `Pagina ${i} van ${n}`,
    prev: 'Vorige',
    next: 'Volgende',
    folder: 'Map',
    cannotRead: 'Niet leesbaar',
    link: 'Koppeling',
    list: 'Bestanden',
    back: 'Terug',
    forward: 'Vooruit',
    backHint: (apple: boolean) => `Vorige map (${apple ? '⌘' : 'Alt'}+←)`,
    forwardHint: (apple: boolean) => `Volgende map (${apple ? '⌘' : 'Alt'}+→)`,
    navigation: 'Navigatie',
    selection: 'Selectie',
    remove: (name: string) => `${name} verwijderen`,
    clear: 'Alles deselecteren',
    open: 'Openen',
    openCount: (n: number) => `Openen (${n})`,
    selected: (n: number) => (n === 1 ? '1 item geselecteerd' : `${n} items geselecteerd`),
    noneSelected: 'Niets geselecteerd',
    selectRow: (name: string) => `${name} selecteren`,
  },
  press: {
    stop: 'Antwoord stoppen',
    retry: 'Opnieuw proberen',
    wake: 'Wekken',
    finish: 'Nu versturen',
    pause: 'Luisteren pauzeren',
    resume: 'Luisteren hervatten',
  },
  state: {
    idle: 'In rust',
    waiting: 'Wacht op je stem',
    hearing: 'Luistert',
    transcribing: 'Transcriberen',
    thinking: 'Denkt na',
    tool: 'Bezig',
    speaking: 'Spreekt',
    sleeping: 'Slaapt',
    paused: 'Gepauzeerd',
    blocked: 'Geblokkeerd',
    loading: 'Laden',
    ignored: 'Een andere stem is genegeerd',
  },
  models: {
    group: 'Actieve modellen',
    stt: 'Spraakherkenning',
    brain: 'Intelligentie',
    tts: 'Spraaksynthese',
    notInstalled: 'Niet geïnstalleerd',
    notConfigured: 'Niet ingesteld',
  },
  actions: {
    sub: 'Snelkoppelingen',
    title: 'Acties',
    heading: 'Wat wil je doen?',
    voices: 'Stem maken / klonen',
    voicesHint: 'Beheer je stemmen of kloon een nieuwe stem',
    generate: 'Spraakbericht genereren',
    generateHint: 'Schrijf of dicteer tekst gesproken met een gekloonde stem',
    whatsapp: 'WhatsApp',
    whatsappHint: 'WhatsApp openen in de assistent',
    projects: 'Projecten',
    projectsHint: 'Werk aan je projecten en codeertaken',
  },
};
