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

// Stage page words in German. Machine-produced: needs review by a native speaker.
import type {Strings} from '../i18n';

export const DE: Strings = {
  install: {preparing: 'Vorbereitung', downloading: 'Download', installing: 'Installation',
    finishing: 'Abschluss', installed: 'Installiert', cancelled: 'Installation abgebrochen', failed: 'Installation fehlgeschlagen'},
  ignored: {
    'not-recognised': "Stimme nicht erkannt: zu kurz, um sicher zu sein, dass Sie es sind",
    'other-voice': "Das war nicht Ihre Stimme",
    'own-voice': "Das war meine eigene Stimme",
    'clip-echo': "Das war der Ton des Ausschnitts",
    'no-words': "Ich habe keine Wörter verstanden",
    asleep: (n: string) => `Ruhemodus: sagen Sie „${n}“, um mich zu wecken`,
    // Without a name (the user has not given one yet).
    hintUnnamed: 'sagen Sie einen längeren Satz',
    asleepUnnamed: 'Ruhemodus: drücken Sie „Aufwecken“, um mich zu wecken',
    blocked: "Ich bin blockiert: siehe Erklärung",
    busy: "Ich war beschäftigt: fragen Sie noch einmal",
    'not-handled': "Ich habe Sie gehört, aber nichts damit gemacht: sagen Sie es noch einmal",
    filterOff: "Stimmfilter ausschalten",
  },
  reconnecting: 'Verbindung wird wiederhergestellt…',
  connecting: 'Verbindung wird hergestellt…',
  disconnected: 'Getrennt',
  noToken: 'Öffnen Sie die Bühne aus Clone Studio: Dieser Link hat kein Zugriffstoken.',
  refused: 'Die Bühne hat diese Seite abgelehnt. Öffnen Sie sie erneut aus Clone Studio.',
  listening: 'Hört zu',
  consentHelper: 'Setzen Sie das Häkchen, um fortzufahren.',
  volume: 'Ausgabelautstärke des Systems',
  usingVoice: (name: string) => `Stimme ${name} wird verwendet`,
  clearActiveVoice: 'Diese Stimme nicht mehr verwenden',
  close: 'Schließen',
  cancel: 'Abbrechen',
  record: 'Aufnehmen',
  stop: 'Stopp',
  recordAgain: 'Neu aufnehmen',
  play: 'Abspielen',
  stopPlaying: 'Stopp',
  pausePlaying: 'Pause',
  resumePlaying: 'Fortsetzen',
  playerPosition: 'Wiedergabeposition',
  navBack: 'Zurück',
  navForward: 'Vor',
  rangeStart: 'Anfang',
  rangeEnd: 'Ende',
  rangeLength: 'Dauer',
  listenSelection: 'Auswahl anhören',
  selected: 'Ausgewählt',
  verified: 'Clone Studio',
  verifiedHint: 'Von Clone Studio selbst angezeigt, nicht vom Assistenten.',
  requestOf: (i: number, n: number) => `Anfrage ${i} von ${n}`,
  secretSet: 'Festgelegt',
  secretUnset: 'Nicht festgelegt',
  run: 'Ausführen',
  searchingWeb: 'Sucht im Web',
  openPage: 'Öffnen',
  openPageLabel: (site: string) => `${site} im Browser öffnen`,
  you: 'Sie',
  assistant: 'Assistent',
  showMore: 'Alle anzeigen',
  showLess: 'Weniger anzeigen',
  copy: 'Kopieren',
  copied: 'Kopiert',
  current: {inUse: 'In Verwendung', assistant: 'Stimme des Assistenten', default: 'Standard'},
  zoomImage: 'Bild vergrößern',
  pasteRefused: (why: string) => `Nicht eingefügt: ${why}`,
  pasteFailed: 'Der eingefügte Inhalt konnte nicht an die App gesendet werden.',
  dropHere: 'Hier ablegen, um es dem Assistenten zu geben',
  files: {
    places: 'Orte',
    up: 'Nach oben',
    upHint: 'Übergeordneter Ordner',
    name: 'Name',
    date: 'Datum',
    size: 'Größe',
    length: 'Dauer',
    sortBy: 'Sortieren nach',
    showAll: 'Alle Dateien anzeigen',
    hidden: (n: number) => (n === 1 ? '1 weitere Datei ausgeblendet' : `${n} weitere Dateien ausgeblendet`),
    empty: 'Hier ist nichts Verwendbares.',
    page: (i: number, n: number) => `Seite ${i} von ${n}`,
    prev: 'Zurück',
    next: 'Weiter',
    folder: 'Ordner',
    cannotRead: 'Nicht lesbar',
    link: 'Verknüpfung',
    list: 'Dateien',
    back: 'Zurück',
    forward: 'Vorwärts',
    backHint: (apple: boolean) => `Vorheriger Ordner (${apple ? '⌘' : 'Alt'}+←)`,
    forwardHint: (apple: boolean) => `Nächster Ordner (${apple ? '⌘' : 'Alt'}+→)`,
    navigation: 'Navigation',
    selection: 'Auswahl',
    remove: (name: string) => `${name} entfernen`,
    clear: 'Auswahl aufheben',
    open: 'Öffnen',
    openCount: (n: number) => `Öffnen (${n})`,
    selected: (n: number) => (n === 1 ? '1 Element ausgewählt' : `${n} Elemente ausgewählt`),
    noneSelected: 'Nichts ausgewählt',
    selectRow: (name: string) => `${name} auswählen`,
  },
  press: {
    stop: 'Antwort stoppen',
    retry: 'Erneut versuchen',
    wake: 'Aufwecken',
    finish: 'Jetzt senden',
    pause: 'Zuhören pausieren',
    resume: 'Zuhören fortsetzen',
  },
  state: {
    idle: 'Bereit',
    waiting: 'Wartet auf Ihre Stimme',
    hearing: 'Hört zu',
    transcribing: 'Transkribiert',
    thinking: 'Denkt nach',
    tool: 'Arbeitet',
    speaking: 'Spricht',
    sleeping: 'Schläft',
    paused: 'Pausiert',
    blocked: 'Blockiert',
    loading: 'Wird geladen',
    ignored: 'Eine andere Stimme wurde ignoriert',
  },
  models: {
    group: 'Aktive Modelle',
    stt: 'Spracherkennung',
    brain: 'KI',
    tts: 'Sprachsynthese',
    notInstalled: 'Nicht installiert',
    notConfigured: 'Nicht konfiguriert',
  },
  actions: {
    sub: 'Schnellzugriff',
    title: 'Aktionen',
    heading: 'Was möchtest du tun?',
    voices: 'Stimme erstellen / klonen',
    voicesHint: 'Stimmen verwalten oder eine neue Stimme klonen',
    generate: 'Sprachnachricht erzeugen',
    generateHint: 'Text schreiben oder diktieren und mit einer geklonten Stimme sprechen',
    whatsapp: 'WhatsApp',
    whatsappHint: 'WhatsApp direkt im Assistenten öffnen',
    projects: 'Projekte',
    projectsHint: 'An Projekten und Programmieraufgaben arbeiten',
  },
};
