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

import type {Strings} from './en';
import {plural} from './plural';

export const de: Strings = {
  runtimes: {
    title: 'Gemeinsam',
    hint: 'Die Engines, in denen die Modelle laufen, von mehreren Modellen geteilt: welche welches Modell ausführt, ihre Version und ihr Build und wann sie heruntergeladen wird.',
    zonosTag: 'ZONOS nativ',
    tagTitle: (name) => `Läuft in ${name}`,
    processor: 'Prozessor',
    state: {
      'in-app': 'Teil der App',
      bundled: 'Mit der App geliefert',
      installed: 'Installiert',
      installing: 'Wird heruntergeladen',
      'to-download': 'Herunterzuladen',
      'with-model': 'Mit seinem Modell',
      failed: 'Fehlgeschlagen',
      unavailable: 'Hier nicht verfügbar',
    },
    delivery: {
      'in-app': 'Teil der App: nichts herunterzuladen.',
      bundled: 'Mit der App geliefert, mit seinem Modell eingerichtet.',
      'at-launch': 'Beim Start der App im Hintergrund heruntergeladen, egal welches Stimmmodell Sie wählen.',
      'with-model': 'Mit dem ersten Modell heruntergeladen, das sie braucht.',
    },
    runs: (models) => `Führt ${models} aus.`,
    speechToText: 'Führt die Spracherkennung aus, alle Modelle.',
    assistant: 'Führt das lokale Modell des Assistenten aus.',
    inSize: 'In der Größe jedes Modells enthalten',
    untested: 'Festgelegt, auf dieser Art von Computer noch nicht ausgeführt.',
    untestedShort: 'hier nicht getestet',
    forChoice: 'Von Ihrer Wahl genutzt',
    buildLabel: 'Build',
    setting: 'audio.cpp-Build',
    auto: (build) => `Automatisch (empfohlen: ${build})`,
    cpuOption: (build) => `Nur Prozessor (${build})`,
    unsuited: 'Dieser Computer erfüllt die Voraussetzungen nicht: Der Build schlägt wahrscheinlich fehl und läuft dann auf dem Prozessor.',
    unsuitedShort: 'Fehler erwartet',
    refused: (backend) => `${backend} ist auf diesem Computer fehlgeschlagen: läuft auf dem Prozessor.`,
    refusedBefore: (backend) => `${backend} ist auf diesem Computer schon fehlgeschlagen: Er würde auf dem Prozessor laufen.`,
    choiceUnknown: 'Der zuvor gewählte Build existiert auf diesem Computer nicht: Automatisch wird verwendet.',
    changeError: 'Build konnte nicht geändert werden',
    failedRetry: 'Neuer Versuch beim nächsten Start und mit dem ersten Modell, das sie braucht.',
    progress: (done, total) => `${done} von ${total}`,
    dependencyTitle: (name) => `Wird mit diesem Modell installiert, vor ihm: ${name}`,
  },

  app: {
    name: 'Clone Studio',
    loading: 'Wird geladen…',
    loadErrorTitle: 'Clone Studio konnte nicht starten',
    retry: 'Erneut versuchen',
    firstRunBanner: "Erststart-Modus (Testdaten)",
    firstRunHint: "Die App läuft wie eine neue Installation in einem Testordner; Ihre echten Daten werden nicht verwendet.",
  },

  uiLanguage: {
    section: 'Oberfläche',
    label: 'Sprache der Oberfläche',
    help: 'Die Sprache der Menüs, Schaltflächen und Meldungen dieses Fensters. Die Sprache des Assistenten und die jeder Stimme werden getrennt gewählt.',
    auto: (name) => `Wie das System (${name})`,
    settingsTitle: 'Einstellungen',
    overridden: (name) =>
      `${name} für diese Sitzung: Clone Studio wurde mit einer festgelegten Sprache gestartet (--lang oder CLONE_STUDIO_LANG). Die Auswahl unten gilt ab dem nächsten Start ohne sie.`,
    firstRun: 'Sprache',
    applying: 'Sprache wird gewechselt…',
  },

  languageNames: {
    fr: 'Französisch',
    en: 'Englisch',
    de: 'Deutsch',
    es: 'Spanisch',
    it: 'Italienisch',
    pt: 'Portugiesisch',
    nl: 'Niederländisch',
  },

  steps: {
    label: 'Fortschritt der Einrichtung',
    setup: 'Installation',
    audio: 'Audio',
    assistant: 'Assistent',
    stepOf: (n, total) => `Schritt ${n} von ${total}`,
  },

  common: {
    back: 'Zurück',
    continue: 'Weiter',
    cancel: 'Abbrechen',
    close: 'Schließen',
    retry: 'Erneut versuchen',
    save: 'Speichern',
    ok: 'OK',
    errorTitle: 'Etwas ist schiefgelaufen',
  },

  nav: {
    label: 'Hauptnavigation',
    voices: 'Stimmen',
    generate: 'Erzeugen',
    models: 'Modelle',
    assistant: 'Assistent',
    projects: 'Projekte',
    pendingRequests: (n) =>
      n === 1 ? '1 Klon-Anfrage wartet' : `${n} Klon-Anfragen warten`,
    artifacts: 'Artefakte',
    /** The categories of Models, entries under it. */
    modelsTts: 'Sprachsynthese',
    modelsStt: 'Spracherkennung',
    modelsBrain: 'KI',
    modelsCleaning: 'Audiobereinigung',
    modelsVoiceDetection: 'Stimmerkennung',
    audioSettings: 'Audioeinstellungen',
    handsFreeOn: 'Freihändig: das Mikrofon ist offen',
    handsFreePaused: 'Freihändig pausiert',
    busyTitle: 'Einen Moment bitte',
    busy: {
      recording:
        'Eine Aufnahme läuft. Beenden Sie sie, bevor Sie diese Seite verlassen.',
      importing:
        'Audio wird aus dem Video importiert. Warten Sie, bis der Import ' +
        'abgeschlossen ist, oder brechen Sie ihn ab, bevor Sie diese Seite ' +
        'verlassen.',
      transcribing: 'Die Spracherkennung läuft. Sie ist gleich fertig.',
      cloning:
        'Eine Stimme wird gerade erstellt. Sie können diese Seite verlassen, ' +
        'sobald sie fertig ist.',
      generating:
        'Gerade wird ein Audio erzeugt. Sie können diese Seite verlassen, ' +
        'sobald es fertig ist.',
      answering:
        'Der Assistent antwortet gerade. Warten Sie, bis er fertig ist, oder ' +
        'drücken Sie Stopp, bevor Sie diese Seite verlassen.',
    },
  },

  setup: {
    title: 'Clone Studio einrichten',
    sections: {
      hearing: {title: 'Spracherkennung'},
      speaking: {title: 'Sprachsynthese'},
      recognition: {title: 'Erkennung Ihrer Stimme'},
      tools: {title: 'Audiowerkzeuge'},
    },
    audio: 'Audio',
    video: 'Video',
    comingSoon: 'Demnächst verfügbar',
    optional: 'Optional',
    stepNames: {
      'voice-model': 'Stimmmodell',
      'whisper-model': 'Whisper-Spracherkennungsmodell',
      'speaker-model': 'Modell zur Sprechererkennung',
      'diarizer-model': 'Modell zur Sprechertrennung',
    },
    totalTitle: 'Insgesamt herunterzuladen',
    status: {
      pending: 'Wartet',
      running: 'Läuft',
      done: 'Bereit',
      error: 'Fehlgeschlagen',
    },
    alreadyInstalled: 'Bereits installiert',
    forceDownload: 'Modelle erneut herunterladen',
    forceDownloadTitle: 'Bereits heruntergeladene Modelle ignorieren und aus dem Internet neu herunterladen',
    start: 'Herunterladen und installieren',
    cancel: 'Abbrechen',
    cancelling: 'Wird abgebrochen…',
    cancelled:
      'Die Einrichtung wurde abgebrochen. Downloads werden dort fortgesetzt, ' +
      'wo sie unterbrochen wurden.',
    retry: 'Erneut versuchen',
    retryHint: 'Downloads werden dort fortgesetzt, wo sie unterbrochen wurden.',
    allDone: 'Alles ist installiert.',
    continue: 'Weiter',
    bytes: (done, total) => `${done} von ${total}`,
    licence: (spdx) => `Lizenz ${spdx}`,
    licenceTitle: 'Lizenzseite im Browser öffnen',
    codeLicence: (spdx) => `Code: ${spdx}`,
    speakerLater: 'Optional: Alles andere funktioniert ohne. Sie können es später unter Modelle installieren.',
    diarizerWhat: 'trennt sich überlagernde Stimmen',
    diarizerLater: 'Optional: Alles andere funktioniert ohne. Die Stimmisolierung bietet es bei Bedarf erneut an.',
    installInstead: (name, size) => `Stattdessen ${name} installieren (${size})`,
    fallbackHint: (model, other) =>
      `${model} konnte auf diesem Computer nicht installiert werden. Sie können stattdessen ${other} installieren: Es hat fertige Stimmen, und ${model} lässt sich später unter Modelle hinzufügen.`,
    /** The speech-to-text choice (a machine with none installed). */
    sttHint: 'Schreibt auf, was Sie sagen. Die drei vorgeschlagenen Modelle sind die für Ihre Sprache aufgeführten; ein anderes können Sie später unter Modelle wählen.',
    sttOthers: 'Andere',
    sttOthersLabel: 'Ein anderes Spracherkennungsmodell',
    voiceOthersLabel: 'Ein anderes Sprachsynthesemodell',
    noCloning: 'kein Stimmklonen',
    noCloningTitle: 'Dieses Modell spricht nur mit seinen fertigen Stimmen: Es kann keine Stimme klonen.',
    runsOnGpu: (backend) => `GPU (${backend})`,
    runsOnGpuTitle: 'Läuft auf der Grafikkarte dieses Computers.',
    runsOnCpu: 'nur Prozessor',
    runsOnCpuTitle: 'Auf diesem Computer läuft es auf dem Prozessor, ohne die Grafikkarte: langsamer.',
    noRuntime: 'auf diesem Computer nicht verfügbar',
    noRuntimeTitle: 'Auf diesem System läuft dieses Modell noch nicht.',
    runtimeUntested: 'Die Variante seiner Laufzeitumgebung für diesen Computer wurde noch nicht ausprobiert.',
    gpuMemoryShort: (need) => `Benötigt etwa ${need} Grafikspeicher, mehr als diese Grafikkarte hat.`,
    memoryNeed: (size) => `Speicher: etwa ${size}`,
    sttMadeFor: (lang) => `Für ${lang} gemacht`,
    sttGeneral: 'Allgemein und mehrsprachig',
    sttOther: (lang) => `Nicht für ${lang}`,
    sttLanguages: (n) => `${n} Sprachen`,
    sttAnyLanguage: 'Rund hundert Sprachen',
    sttTooLarge: (need, available, total) => `Zu groß für diesen Computer: braucht etwa ${need}, ${available} verfügbar (${total} insgesamt).`,
    sttTooLargeTotal: (need, total) => `Zu groß für diesen Computer: braucht etwa ${need}, ${total} insgesamt.`,
    sttTooLargeShort: 'Zu groß für diesen Computer',
    sttCaution: {'may-answer': 'Kann auf das Gesagte antworten, statt es zu transkribieren (eine kurze Frage oder ein Befehl): für Sprachbefehle wenig geeignet.'},
  },

  /** The install page's choice of the default voice (Kokoro's ready-made voices). */
  voiceChoice: {
    label: 'Standardstimme',
    hint: 'Der Assistent spricht mit ihr, und Erzeugen bietet sie an. Sie können sie jederzeit ändern.',
    listen: 'Anhören',
    stop: 'Stopp',
    preparing: 'Wird vorbereitet…',
    listenLabel: (name: string) => `${name} anhören`,
    current: 'Aktuelle Stimme',
    otherLanguages: 'Andere Sprachen',
    gender: {female: 'Weibliche Stimme', male: 'Männliche Stimme'} as Record<string, string>,
    noVoiceForLanguage: (language: string) => `Es gibt noch keine fertige Stimme auf ${language}: Die englischen werden angeboten. Sie können später eine Stimme auf ${language} klonen.`,
    limited: 'Mit Einschränkungen nutzbar: Einige Wörter werden falsch ausgesprochen.',
    siwisCredit: 'Mit dem SIWIS-Korpus trainiert (CC BY 4.0): nennen Sie ihn, wenn Sie mit dieser Stimme erzeugtes Audio veröffentlichen.',
    playFailed: (error: string) => `Die Hörprobe konnte nicht abgespielt werden. ${error}`,
    loadError: 'Die Stimmen konnten nicht aufgelistet werden.',
    saving: 'Wird gespeichert…',
    currentNamed: (name) => `Aktuelle Stimme: ${name}`,
    languageLabel: 'Sprache der Stimme',
  },

  voiceCredits: {
    link: 'Danksagungen',
    title: 'Danksagungen für die Standardstimmen',
    lead: 'Jede Standardstimme wird aus einer öffentlichen Aufnahme berechnet; mit der App wird keine Aufnahme ausgeliefert. Ihre Lizenzen verlangen diese Nennungen.',
    source: 'Quelle',
  },

  /** The wizard's last page: use the assistant, and if so its language model. */
  assistantStep: {
    title: 'Den Assistenten verwenden?',
    /** Said by the assistant's voice on the page, and written under its animation. */
    intro: 'Im Moment habe ich keine Intelligenz. Wenn Sie möchten, können Sie mich mit einem KI-Modell verbinden, damit ich Ihr Assistent werde.',
    lead: 'Der Assistent ist ein Sprachassistent: Er antwortet laut und kann die App für Sie bedienen (Stimmen, Erzeugung, Einstellungen). Er braucht ein Sprachmodell: einen Kommandozeilen-Agenten wie Claude Code oder Codex mit Ihrem eigenen Abonnement, einen API-Schlüssel oder ein Modell auf diesem Computer.',
    label: 'Den Assistenten verwenden',
    yes: 'Ja',
    yesHint: 'Wählen Sie jetzt sein Sprachmodell.',
    no: 'Nein',
    noHint: 'Stimmen, Erzeugen und Modelle funktionieren ohne ihn. Öffnen Sie Assistent, wann immer Sie ihn einrichten möchten.',
    finish: 'Fertig',
    waiting: 'Wählen Sie oben ein Sprachmodell oder antworten Sie „Nein“.',
    nameLabel: 'Wie soll der Assistent heißen?',
    nameHint: 'Mit diesem Namen sprechen Sie ihn an, legen ihn schlafen und wecken ihn.',
    /** The name offered for the assistant, by its voice's gender (a name typed by the user wins). */
    defaultName: {female: 'Emma', male: 'Ted'},
    introPreparing: 'Die Stimme wird vorbereitet…',
    nameContinue: 'Weiter',
    nameInvalid: 'Ein Name hat 1 bis 24 Buchstaben (Leerzeichen, Bindestriche und Apostrophe innen).',
  },

  audio: {
    systemVolume: 'Systemausgabelautstärke',
    title: 'Mikrofon und Lautsprecher prüfen',
    lead:
      'Wählen Sie die Geräte aus und sprechen Sie dann ganz normal. Der ' +
      'Balken sollte deutlich in den grünen Bereich gehen, aber nie den roten ' +
      'erreichen.',
    input: 'Mikrofon',
    output: 'Lautsprecher oder Kopfhörer',
    systemDefault: 'Systemstandard',
    systemDefaultNamed: (name) => `Systemstandard (${name})`,
    testSound: 'Testton abspielen',
    testSoundPlaying: 'Wird abgespielt…',
    meterLabel: 'Mikrofonpegel',
    clip: 'Clip',
    devicesError: 'Die Audiogeräte konnten nicht abgefragt werden.',
    monitorError: 'Das Mikrofon konnte nicht geöffnet werden.',
    continue: 'Weiter',
    settingsTitle: 'Audioeinstellungen',
    fallbackInput: (chosen: string, using: string) => `${chosen} ist nicht verfügbar: vorerst wird mit ${using} zugehört.`,
    fallbackOutput: (chosen: string, using: string) => `${chosen} ist nicht verfügbar: vorerst wird über ${using} wiedergegeben.`,
    fallbackHint: 'Nicht verfügbar: das Standardgerät wird verwendet',
    fallbackRetry: 'Erneut versuchen',
    chosenInput: 'Das gewählte Mikrofon',
    chosenOutput: 'Die gewählte Ausgabe',
  },

  stages: {
    'starting-engine': 'Sprach-Engine wird gestartet',
    'loading-model': 'Stimmmodell wird geladen',
    transcribing: 'Aufnahme wird transkribiert',
    cloning: 'Stimmprofil wird erstellt',
    generating: 'Sprache wird erzeugt',
  },

  voices: {
    title: 'Stimmen',
    voiceHint: 'Sagen Sie: „klone meine Stimme“ oder „klone die Stimme dieser Sprachnachricht“.',
    lead:
      'Jede Stimme wird aus einer kurzen Aufnahme geklont. Erstellen Sie so ' +
      'viele, wie Sie möchten, und wählen Sie beim Erzeugen eine davon aus.',
    newVoice: 'Neue Stimme',
    listLabel: 'Ihre Stimmen',
    meta: (language, date) => `${language} · erstellt am ${date}`,
    modelTitle: 'Stimmmodell',
    /** The tag of the assistant's voice, listed first. */
    assistantVoice: 'Stimme des Assistenten',
    sectionCount: (n: number) => `${n} Modelle`,
    renameSection: 'Alle Stimmen dieses Namens umbenennen',
    renameSectionLead: (models: string) => `Alle Stimmen dieses Namens werden umbenannt: ${models}.`,
    conflictTitle: (name: string) => `„${name}“ gibt es bereits`,
    conflictLead: (name: string) =>
      `Eine Stimme namens „${name}“ gibt es bereits mit den folgenden Modellen. Die neue Stimme kann sie ersetzen, oder beide bleiben unter einem anderen Namen erhalten.`,
    conflictLine: (model: string, language: string) => `${model} · ${language}`,
    conflictAssistant: 'Mit dieser Stimme spricht der Assistent: Er spricht dann mit der neuen.',
    conflictJoins: (models: string, name: string) => `Damit kommt ${models} zu „${name}“ hinzu.`,
    conflictCheck:
      'Ich möchte sie ersetzen: Aufnahme und Profil werden durch die neuen ersetzt; Einstellungen und erzeugtes Audio bleiben.',
    conflictOverwrite: 'Überschreiben',
    conflictKeepBoth: 'Beide behalten (anderen Namen wählen)',
    conflictAnotherName: 'Wählen Sie einen anderen Namen für die neue Stimme.',
    makeAgainReplaces: (models: string) =>
      `Diesen Namen gibt es bereits mit ${models}: Neu erstellen ersetzt diese Stimme.`,
    rename: 'Umbenennen',
    renameTitle: 'Stimme umbenennen',
    delete: 'Löschen',
    deleteTitle: (name) => `„${name}“ löschen?`,
    deleteBody:
      'Eine gelöschte Stimme lässt sich nicht exakt wiederherstellen, auch ' +
      'nicht mit einer neuen Aufnahme derselben Person. Die damit bereits ' +
      'erzeugten Audios bleiben erhalten.',
    deleteConfirm: 'Stimme löschen',
    makeAgain: 'Mit anderen Modellen neu erstellen',
    makeAgainTitle: (name) => `„${name}“ neu erstellen`,
    makeAgainLead: 'Aus der mit dieser Stimme gespeicherten Aufnahme wird mit jedem angehakten Modell eine neue Stimme erstellt. Diese Stimme bleibt unverändert.',
    makeAgainNone: 'Kein anderes installiertes Modell kann diese Stimme erstellen.',
    makeAgainTranscript: 'Text der Aufnahme (bitte prüfen)',
    makeAgainConsent: 'Ich habe die Zustimmung der Person, deren Stimme das ist.',
    makeAgainGo: (n) => (n === 1 ? 'Stimme erstellen' : `${n} Stimmen erstellen`),
    madeIn: (name, model, secs) => `${name} · ${model} · erstellt in ${secs} s`,
    notMade: (model, error) => `${model}: nicht erstellt. ${error}`,
    deleteOriginal: 'Originalaufnahme löschen',
    deleteAssistantVoice: 'Das ist die Stimme des Assistenten: Wählen Sie ihm eine andere Stimme, bevor Sie diese löschen.',
    deleteOriginalTitle: (name) => `Aufnahme von „${name}“ löschen?`,
    deleteOriginalBody: 'Die Stimme und ihr Profil bleiben, sie kann aber nicht mehr mit anderen Modellen neu erstellt werden.',
    deleteOriginalConfirm: 'Aufnahme löschen',
    originalKept: (secs) => `Originalaufnahme gespeichert (${secs})`,
    originalDropped: 'Originalaufnahme nicht gespeichert: Sie kann nicht mit anderen Modellen neu erstellt werden.',
    cloneTime: (secs) => `erstellt in ${secs} s`,
    emptyTitle: 'Noch keine Stimme',
    emptyBody:
      'Sprechen Sie etwa zehn Sekunden lang, und Clone Studio lernt die ' +
      'Stimme. Sie können mehrere erstellen, auch in verschiedenen ' +
      'Sprachen, und bei jedem Erzeugen eine auswählen.',
    emptyAction: 'Stimme erstellen',
    sourceVideo: (video, start, end) => `Aus „${video}“, ${start} bis ${end}`,
    sourceFile: (file, start, end) => `Aus „${file}“, ${start} bis ${end}`,
    sourceCleaned: 'bereinigt',
    sourceDesigned: (label) => `Fertige Stimme: ${label} · synthetisch`,
    sourceDefault: (licence) => `Mit der App gelieferte Standardstimme · ${licence}`,
    creditsEntry: 'Danksagungen für die Standardstimmen',
    editFileMissingTitle: 'Die Datei wurde nicht gefunden',
    editFileMissing: (file, path) =>
      `„${file}“ liegt nicht mehr unter ${path}: Sie wurde vielleicht verschoben, ` +
      'umbenannt oder gelöscht, oder sie liegt auf einem nicht verbundenen ' +
      'Laufwerk. Wählen Sie die Datei erneut, um den Ausschnitt zu bearbeiten; ' +
      'die Zeiten bleiben erhalten.',
    editFileChoose: 'Datei erneut wählen',
    tuningTitle: 'Stimmeinstellungen',
    tuningReset: 'Zurücksetzen',
    tuningNatural: 'natürliches Tempo',
    editExcerpt: 'Ausschnitt bearbeiten',
    editExcerptUnavailableTitle: 'Der Ausschnitt kann nicht bearbeitet werden',
    editExcerptUnavailable: (model) =>
      `Diese Stimme spricht mit ${model}, das nicht installiert ist. ` +
      'Installieren Sie es unter „Neue Stimme“ und bearbeiten Sie dann den ' +
      'Ausschnitt.',
    loadError: 'Die Stimmen konnten nicht geladen werden.',
  },

  voiceName: {
    label: 'Name',
    hint: 'Höchstens 80 Zeichen.',
    required: 'Geben Sie der Stimme einen Namen.',
    defaultName: (n) => `Stimme ${n}`,
  },

  newVoice: {
    cancel: 'Abbrechen',
    discardTitle: 'Diese neue Stimme verwerfen?',
    discardBody: 'Ihre Aufnahme geht dabei verloren.',
    discardBodyVideo: 'Der importierte Ausschnitt geht dabei verloren.',
    discardConfirm: 'Verwerfen',
    keepGoing: 'Weitermachen',
    stepOf: (n, total) => `Neue Stimme · Schritt ${n} von ${total}`,

    detailsTitle: 'Stimme benennen, Sprache und Modell wählen',
    detailsLead:
      'Der Name dient nur Ihnen, um die Stimme später wiederzufinden. Sie ' +
      'können ihn jederzeit ändern.',
    languageLabel: 'Welche Sprache spricht diese Stimme?',
    languageHint:
      'Davon hängen der vorzulesende Text und die Sprache der Spracherkennung ab.',
    languageChangeWarning:
      'Wenn Sie die Sprache ändern, wird Ihre bisherige Aufnahme verworfen.',

    modelCurrent: 'Aktuelles Modell',
    modelNoClone: 'Klont nicht: bietet nur fertige Stimmen',
    modelNeedsToken: 'Klonen braucht ein Hugging-Face-Token',
    modelNeedsTerms: 'Hugging Face hat das Token für die Klondateien abgelehnt: Akzeptieren Sie die Bedingungen auf der Modellseite',
    modelEnterToken: 'Token eingeben',
    modelInstallCloning: (s: string) => `Klonen installieren (${s})`,
    modelLabel: 'Welches Modell soll die Stimme erstellen?',
    modelHint:
      'Jedes angehakte Modell erstellt aus derselben Aufnahme eine eigene Stimme. Eine Stimme bleibt an ihr Modell gebunden und lässt sich später nicht auf ein anderes übertragen.',
    modelPickOne: 'Haken Sie mindestens ein Modell an.',
    modelDescriptions: {
      omnivoice: 'Braucht den Text der Aufnahme, vorgelesen oder von Ihnen geprüft.',
      'zonos3-mini': 'Keine Transkription nötig: Die Aufnahme genügt.',
    },
    modelNonCommercial: 'Nur für nicht-kommerzielle Nutzung',
    modelNotInstalled: 'Nicht installiert',
    modelDownload: (size) => `Herunterladen (${size})`,
    modelDownloading: (model) => `${model} wird heruntergeladen`,
    modelPreparing: 'Download wird vorbereitet…',
    modelCancelling: 'Wird abgebrochen…',
    modelDownloadError: 'Der Download ist fehlgeschlagen.',
    modelLanguageUnsupported: (language) => `Spricht kein ${language}.`,
    modelNoneUsable:
      'Kein installiertes Modell spricht diese Sprache. Laden Sie oben eines ' +
      'herunter, um fortzufahren.',

    recordTitle: 'Stimme aufnehmen',
    modeLabel: 'Wie möchten Sie aufnehmen?',
    modeScript: 'Vorgeschlagenen Text vorlesen',
    modeScriptHint: 'Ein kurzer Text, der Ihren Akzent gut hörbar macht.',
    modeFree: 'Frei sprechen',
    modeFreeHint: 'Sagen Sie, was Sie möchten; die Spracherkennung schreibt mit.',
    modeFreeHintNoText: 'Sagen Sie, was Sie möchten, so wie Sie sonst sprechen.',
    modeVideo: 'Aus einem Video- oder Audio-Link',
    modeVideoHint:
      'Wählen Sie eine Stelle, an der die Person spricht. Kein Mikrofon ' +
      'nötig.',
    modeFile: 'Aus einer Audiodatei',
    modeFileHint: 'Eine Aufnahme, eine Sprachnachricht oder ein Video auf diesem Computer.',
    modeDesigned: 'Eine fertige Stimme wählen',
    modeDesignedHint: 'Eine synthetische Stimme, ohne Aufnahme: Sie ahmt niemanden nach.',
    modeDesignedOff: 'Benötigt OmniVoice, das nicht installiert ist.',
    linkWayTitle: 'Was soll mit diesem Link geschehen?',
    linkWayIsolate: 'Stimmen isolieren und eine auswählen',
    linkWayIsolateHint: 'Der Assistent trennt die Stimmen (Musik, mehrere Personen), dann wählen Sie die zu klonende aus.',
    linkWayRange: 'Einen Ausschnitt wählen (Anfang und Ende)',
    linkWayRangeHint: 'Sie geben die Stelle an, an der die Person allein spricht, 3 bis 20 Sekunden.',
    isolateError: 'Das Isolieren einer Stimme konnte nicht starten.',
    galleryTitle: 'Wählen Sie eine fertige Stimme',
    galleryLead:
      'Stimmen, die OmniVoice beschrieben statt aufgenommen wurden. Hören Sie sich einige an und fügen Sie die hinzu, die Ihnen gefällt.',
    gallerySynthetic:
      'Diese Stimmen sind synthetisch: Sie ahmen niemanden nach, deshalb ist keine Einwilligung nötig.',
    galleryLicence: 'Die Gewichte von OmniVoice stehen unter CC-BY-NC: nur nicht kommerzielle Nutzung.',
    galleryUnchecked: (language) =>
      `OmniVoice hat das Beschreiben von Stimmen auf Englisch und Chinesisch gelernt. Auf ${language} wurden diese Stimmen nicht geprüft und können instabil klingen: Hören Sie sie an, bevor Sie eine hinzufügen.`,
    galleryOmnivoiceOnly: (model) =>
      `Fertige Stimmen sind OmniVoice-Stimmen: Das zuvor gewählte ${model} wird für diese nicht verwendet.`,
    galleryNeedsOmnivoice:
      'Fertige Stimmen benötigen OmniVoice, das nicht installiert ist. Installieren Sie es unter Modelle.',
    galleryListen: 'Anhören',
    galleryPreparing: 'Wird vorbereitet…',
    galleryFirstTime: 'Das erste Anhören jeder Stimme dauert etwa zehn Sekunden.',
    gallerySynthTag: 'Synthetisch',
    galleryPickFirst: 'Hören Sie eine Stimme an, um sie zu wählen.',
    galleryAdd: 'Zu meinen Stimmen hinzufügen',
    galleryAdding: 'Stimme wird hinzugefügt…',
    designLabel: (s) =>
      [
        s.gender === 'female' ? 'Frau' : 'Mann',
        s.age &&
          {
            child: 'Kind',
            teenager: s.gender === 'female' ? 'Jugendliche' : 'Jugendlicher',
            'young-adult': s.gender === 'female' ? 'junge Erwachsene' : 'junger Erwachsener',
            'middle-aged': 'mittleren Alters',
            elderly: 'älter',
          }[s.age],
        s.pitch &&
          {'very-low': 'sehr tiefe Stimme', low: 'tiefe Stimme', moderate: 'mittlere Stimme', high: 'hohe Stimme', 'very-high': 'sehr hohe Stimme'}[s.pitch],
      ]
        .filter(Boolean)
        .join(' · '),
    modeChangeTitle: 'Aufnahmeart wechseln?',
    modeChangeBody: 'Ihre bisherige Aufnahme wird dabei verworfen.',
    modeChangeConfirm: 'Verwerfen und wechseln',
    scriptLead:
      'Suchen Sie sich einen ruhigen Raum und lesen Sie in Ihrem gewohnten ' +
      'Tempo, so wie Sie normalerweise sprechen. Sprechen Sie Zahlen so ' +
      'aus, wie Sie es gewohnt sind. Lesen Sie den ganzen Text: Für die ' +
      'Stimme werden etwa die ersten 10 Sekunden verwendet.',
    scriptLabel: 'Vorzulesender Text',
    freeLead: (language) =>
      `Sprechen Sie 10 bis 15 Sekunden lang ganz natürlich auf ${language}, ` +
      'in einem ruhigen Raum, so als würden Sie mit einem Bekannten reden.',
    freeIdeasTitle: 'Sie wissen nicht, was Sie sagen sollen? Zum Beispiel:',
    freeIdeas: [
      'Beschreiben Sie den Raum, in dem Sie sind, oder den Blick aus dem Fenster.',
      'Erzählen Sie, wie Sie Ihr letztes Wochenende verbracht haben.',
    ],
    consent:
      'Das ist meine eigene Stimme, oder die sprechende Person hat mir ' +
      'erlaubt, sie zu klonen.',
    consentNeeded: 'Setzen Sie oben das Häkchen, um die Aufnahme zu starten.',
    record: 'Aufnahme starten',
    stop: 'Stopp',
    starting: 'Wird gestartet…',
    recordAgain: 'Neu aufnehmen',
    listen: 'Anhören',
    stopListening: 'Stopp',
    elapsed: (elapsed, max) => `${elapsed} / ${max}`,
    recordingStatus: 'Aufnahme läuft',
    takeLength: (d) => `Ihre Aufnahme: ${d}`,
    trimmed: 'Die Stille am Anfang und am Ende wurde entfernt.',
    cutNote: (kept) =>
      `Für die Stimme werden nur die ersten ${kept} verwendet: Das genügt ` +
      'und hält die Erzeugung schnell.',
    takeGood: 'Klingt brauchbar. Hören Sie sie an und fahren Sie dann fort.',
    warnShort: (duration) =>
      `Diese Aufnahme ist nur ${duration} lang. Mit 8 Sekunden Sprache oder ` +
      'mehr klingt die Stimme deutlich ähnlicher.',
    tooShort:
      'Zu kurz zum Klonen: Es sind mindestens 3 Sekunden Sprache nötig. Nehmen Sie neu auf.',
    warnCapped:
      'Die Aufnahme wurde beim Limit von 30 Sekunden beendet, das Ende fehlt ' +
      'also vielleicht. Fassen Sie sich etwas kürzer.',
    warnQuiet:
      'Der Pegel war sehr niedrig. Gehen Sie näher ans Mikrofon oder erhöhen ' +
      'Sie die Eingangslautstärke und nehmen Sie dann neu auf.',
    warnClipped:
      'Der Pegel war am Anschlag und hat verzerrt. Gehen Sie etwas zurück ' +
      'oder senken Sie die Eingangslautstärke und nehmen Sie dann neu auf.',
    createVoice: 'Stimme erstellen',

    videoTitle: 'Stimme aus einem Video übernehmen',
    videoLead: 'Fügen Sie den Link einer Video- oder Audioseite ein (YouTube oder eine andere Website), suchen Sie eine Stelle, an der die Person allein spricht, und wählen Sie sie aus.',
    linkLabel: 'Video- oder Audio-Link',
    linkPaste: 'Einfügen',
    linkPlaceholder: 'https://…',
    linkHint: 'Ein YouTube-Link oder der Link einer öffentlichen Seite mit Video oder Audio. Eine Startzeit im Link (t=) wird zum Beginn der Auswahl.',
    linkErrors: {
      empty: 'Fügen Sie den Link eines Videos oder Audios ein.',
      'not-https': 'Der Link muss mit https:// beginnen.',
      malformed: 'Das ist kein gültiger Link.',
      local: 'Dieser Link führt zu diesem Computer oder ins lokale Netzwerk.',
      'no-video':
        'Dieser Link führt nicht zu einem einzelnen Video. Öffnen Sie das ' +
        'Video und kopieren Sie dessen Link.',
      'bad-id': 'Die Video-ID in diesem Link ist ungültig. Kopieren Sie den Link erneut.',
    },
    noPlayerForLink: 'Keine Vorschau für diese Website: Sehen oder hören Sie im Browser, um die Stelle zu finden, und geben Sie dann Anfang und Ende unten ein.',
    playerTitle: 'YouTube-Videoplayer',
    playerLoading: 'Player wird geladen…',
    previewUnavailable: 'Für dieses Video ist keine Vorschau verfügbar',
    previewReasons: {
      offline:
        'Sie scheinen offline zu sein. Stellen Sie eine Internetverbindung ' +
        'her, um das Video anzusehen und zu importieren.',
      embed:
        'YouTube spielt dieses Video nicht in Clone Studio ab: Vielleicht ' +
        'erlaubt der Eigentümer es nicht, oder es ist privat oder gelöscht. ' +
        'Sehen Sie es sich im Browser an, um die Stelle zu finden, und geben ' +
        'Sie dann unten Anfang und Ende ein.',
      'not-found':
        'Laut YouTube ist dieses Video nicht verfügbar: Es ist vielleicht ' +
        'privat, gelöscht oder eingeschränkt. Prüfen Sie den Link.',
      timeout:
        'Der YouTube-Player wurde nicht geladen. Sehen Sie sich das Video ' +
        'im Browser an, um die Stelle zu finden, und geben Sie dann unten ' +
        'Anfang und Ende ein.',
      failed:
        'Der YouTube-Player konnte nicht geladen werden. Sehen Sie sich ' +
        'das Video im Browser an, um die Stelle zu finden, und geben Sie ' +
        'dann unten Anfang und Ende ein.',
    },
    playerErrorCode: (code) => `YouTube-Fehler ${code}`,
    openInBrowser: 'Im Browser öffnen',
    openFailed:
      'Der Browser konnte nicht geöffnet werden. Kopieren Sie stattdessen ' +
      'diesen Link:',
    reloadPlayer: 'Player neu laden',
    rangeTitle: 'Auswahl',
    rangeWhy:
      'Etwa zehn Sekunden, in denen eine einzige Person deutlich spricht, ' +
      'ohne Musik oder andere Stimmen, reichen für den Klon; was darüber ' +
      'hinausgeht, wird abgeschnitten.',
    rangeStart: 'Anfang',
    rangeEnd: 'Ende',
    setStartHere: 'Anfang hier setzen',
    setEndHere: 'Ende hier setzen',
    nudgeBack: (field, amount) => `${field}: ${amount} früher`,
    nudgeForward: (field, amount) => `${field}: ${amount} später`,
    timeInvalid: 'Geben Sie eine Zeit wie 1:05,3 ein.',
    playerAt: (time) => `Player bei ${time}`,
    selectionLength: (length) => `Auswahl: ${length}`,
    preview: 'Auswahl abspielen',
    stopPreview: 'Wiedergabe stoppen',
    rangeErrors: {
      endBeforeStart: 'Das Ende muss nach dem Anfang liegen.',
      tooShort: (min) => `Zu kurz: Wählen Sie mindestens ${min} aus.`,
      tooLong: (max) => `Zu lang: Wählen Sie höchstens ${max} aus.`,
      pastEnd: (length) => `Das Ende liegt nach dem Ende des Videos (${length}).`,
    },
    consentVideo:
      'Das ist meine eigene Stimme, oder die Person, die in diesem Video ' +
      'spricht, hat mir erlaubt, ihre Stimme zu klonen.',
    consentVideoRule:
      'Es ist nicht erlaubt, die Stimme einer Person ohne deren Erlaubnis ' +
      'zu klonen.',
    consentNeededVideo: 'Setzen Sie oben das Häkchen, um die Auswahl zu verwenden.',
    useSelection: 'Diese Auswahl verwenden',
    backToTake: 'Aktuelle Auswahl behalten',
    importStages: {
      preparing: 'Vorbereitung',
      downloading: 'Audio wird heruntergeladen',
      extracting: 'Auswahl wird ausgeschnitten',
    },
    importBytes: (done, total) => `${done} von ${total}`,
    importCancel: 'Abbrechen',
    importCancelling: 'Wird abgebrochen…',
    importError: 'Das Audio konnte nicht importiert werden.',
    videoTakeFrom: (start, end) => `Aus dem Video, ${start} bis ${end}`,
    videoTakeWarning:
      'Musik, Geräusche oder mehrere Stimmen in der Auswahl ergeben einen ' +
      'schlechten Klon, und Clone Studio kann sie nicht erkennen. Hören ' +
      'Sie sie an: Wenn Sie etwas anderes hören als eine einzelne ' +
      'sprechende Person, wählen Sie eine andere Stelle.',
    videoTooShort:
      'Zu kurz zum Klonen: Es sind mindestens 3 Sekunden Sprache nötig. ' +
      'Wählen Sie eine längere Stelle.',
    chooseAnotherMoment: 'Andere Stelle wählen',
    fileTitle: 'Die Stimme aus einer Datei nehmen',
    fileLead:
      'Wählen Sie eine Aufnahme, in der die Person allein spricht: eine ' +
      'Sprachnachricht, ein Interview, ein Video. Wählen Sie dann 3 bis ' +
      '20 Sekunden daraus. Die Datei bleibt, wo sie ist; Clone Studio liest sie nur.',
    pickFile: 'Datei wählen…',
    pickAnotherFile: 'Andere Datei wählen',
    dropHint: 'oder hier ablegen',
    dropActive: 'Datei ablegen, um sie zu verwenden',
    dropOne: 'Bitte nur eine Datei auf einmal ablegen.',
    fileDialogTitle: 'Audio- oder Videodatei wählen',
    fileFilter: 'Audio- und Videodateien',
    fileFormats:
      'MP3, M4A, WAV, FLAC, OGG, Opus (WhatsApp, Telegram), AIFF, CAF und der ' +
      'Ton von MP4-, MOV-, MKV- und WebM-Videos.',
    fileReading: 'Datei wird gelesen…',
    fileError: 'Diese Datei kann nicht verwendet werden.',
    fileFacts: (duration, rate, channels, codec) => `${duration} · ${codec} · ${rate} · ${channels}`,
    fileRate: (khz) => `${khz} kHz`,
    fileChannels: (n) => (n === 1 ? 'Mono' : n === 2 ? 'Stereo' : `${n} Kanäle`),
    fileIsVideo: 'Ein Video: Nur sein Ton wird verwendet.',
    fileTooShort:
      'Diese Datei ist zu kurz zum Klonen: Mindestens 3 Sekunden Sprache ' +
      'werden benötigt. Wählen Sie eine längere Aufnahme.',
    fileChangedSince:
      'Diese Datei hat sich seit dem Erstellen der Stimme geändert: Die Zeiten ' +
      'unten treffen vielleicht nicht mehr dieselben Wörter. Hören Sie vor dem ' +
      'Verwenden hinein.',
    fileTakeFrom: (name, start, end) => `Aus „${name}“, ${start} bis ${end}`,
    listenSelection: 'Auswahl anhören',
    stopListenSelection: 'Stopp',
    rangeWhyFile:
      'Zehn Sekunden einer einzelnen, deutlich sprechenden Person genügen ' +
      'dem Klon; alles Längere wird abgeschnitten.',
    pastEndFile: (length) => `Das Ende liegt nach dem Ende der Datei (${length}).`,
    consentFile:
      'Das ist meine eigene Stimme, oder die Person in dieser Aufnahme hat mir ' +
      'erlaubt, ihre Stimme zu klonen.',
    chooseAnotherRange: 'Andere Auswahl treffen',
    fileTakeWarning:
      'Musik, Geräusche oder mehrere Stimmen in der Auswahl ergeben einen ' +
      'schlechten Klon. Hören Sie hinein: Wenn Sie etwas anderes hören als ' +
      'eine einzelne sprechende Person, wählen Sie eine andere Auswahl oder ' +
      'bereinigen Sie das Audio.',

    cleanLabel: 'Audio bereinigen: Hintergrundmusik und Rauschen entfernen',
    cleanHint:
      'Sie hören beide Fassungen und wählen. Das Bereinigen kann eine Stimme ' +
      'dünn oder metallisch klingen lassen.',
    cleanUnavailable: 'Noch kein Bereinigungsmodell installiert.',
    cleanLabelNoise: 'Audio bereinigen: Hintergrundrauschen verringern',
    cleanHintNoise:
      'Verringert gleichmäßige Geräusche (Rauschen, Brummen, Raumklang, ' +
      'Verkehr) und Musik, die leise unter der Stimme bleibt; laute Musik ' +
      'oder eine zweite Stimme entfernt es nicht. Sie hören beide Fassungen ' +
      'und wählen. Bereinigen kann eine Stimme dünn oder metallisch klingen ' +
      'lassen.',
    cleanNeedsDownload: (name: string, size: string) =>
      `Wenn Sie dies ankreuzen, wird ${name} einmalig heruntergeladen (${size}). ` +
      'Es verringert Hintergrundrauschen, nicht laute Musik oder eine zweite Stimme.',
    cleaning: 'Audio wird bereinigt…',
    cleanError: 'Das Audio konnte nicht bereinigt werden.',
    cleanKeptOriginal: 'Das ursprüngliche Audio bleibt erhalten.',
    cleanTake: 'Diese Aufnahme bereinigen',
    choiceTitle: 'Welche Fassung soll geklont werden?',
    choiceLead:
      'Hören Sie beide an. Behalten Sie die bereinigte, wenn die Stimme noch ' +
      'nach der Person klingt; die ursprüngliche, wenn das Bereinigen ihr geschadet hat.',
    versionCleaned: 'Bereinigt',
    versionCleanedDetail: (by, secs) => `· ${by}, in ${secs}`,
    versionOriginal: 'Original',
    versionOriginalDetail: '· wie importiert',

    transcriptTitle: 'Prüfen Sie, was Sie gesagt haben',
    transcribing: 'Ihre Aufnahme wird erkannt…',
    transcribingFirst:
      'Beim ersten Mal dauert das Laden des Spracherkennungsmodells etwa ' +
      'zehn Sekunden.',
    transcribeError: 'Die Spracherkennung ist fehlgeschlagen.',
    transcriptLabel: 'Was Sie gesagt haben',
    transcriptHint:
      'Der Klon wird besser, wenn dieser Text Wort für Wort dem Gesagten ' +
      'entspricht. Korrigieren Sie ihn bei Bedarf.',
    nothingRecognised: 'In dieser Aufnahme wurde nichts erkannt.',
    nothingRecognisedHint:
      'Nehmen Sie etwas näher am Mikrofon neu auf, oder tippen Sie selbst ' +
      'ein, was Sie gesagt haben.',
    typeItMyself: 'Selbst eintippen',
    transcriptRequired: 'Tippen Sie ein, was Sie gesagt haben, um fortzufahren.',

    transcriptTitleVideo: 'Prüfen Sie, was gesagt wird',
    transcribingVideo: 'Das Gesagte wird erkannt…',
    transcriptLabelVideo: 'Was in der Auswahl gesagt wird',
    transcriptHintVideo:
      'Der Klon wird besser, wenn dieser Text Wort für Wort zur Auswahl ' +
      'passt, auch bei Wörtern, die am Anfang oder Ende abgeschnitten ' +
      'sind. Korrigieren Sie ihn bei Bedarf.',
    transcriptCutHint:
      'Transkribiert wurde nur der Teil, der für die Stimme verwendet wird: ' +
      'Fügen Sie nicht hinzu, was danach kommt.',
    nothingRecognisedHintVideo:
      'Wählen Sie eine andere Stelle, an der die Person deutlich spricht, ' +
      'oder tippen Sie selbst ein, was gesagt wird.',
    transcriptRequiredVideo: 'Tippen Sie ein, was gesagt wird, um fortzufahren.',
    listenReference: 'Anhören',
    stopReference: 'Stopp',
    listenShortcutMac: '⌥P',
    listenShortcutOther: 'Alt+P',
    listenReferenceHint: (shortcut) =>
      `Spielt das Audio ab, das erkannt wurde und geklont wird (${shortcut}, auch beim Tippen).`,
    referenceLength: (d) => `Audio: ${d}`,

    cloningTitle: 'Die Stimme wird erstellt',
    keepOriginal: 'Originalaufnahme behalten',
    keepOriginalOn: 'Mit der Stimme gespeichert, nur auf diesem Computer: Sie kann später mit anderen Modellen neu erstellt werden. Ohne Haken wird die Aufnahme gelöscht, sobald die Stimmen erstellt sind.',
    keepOriginalOff: 'Die Aufnahme wird gelöscht, sobald die Stimmen erstellt sind: Sie können nicht mit anderen Modellen neu erstellt werden.',
    madeTitle: 'Erstellte Stimmen',
    madeContinue: 'Weiter',
    cloningLead: (model) =>
      `${model} lernt die Stimme auf diesem Computer. Beim ersten Mal kann ` +
      'das Laden des Modells ein bis zwei Minuten dauern.',
    cloningElapsed: (t) => `Vergangene Zeit: ${t}`,
    doneTitle: (name) => `„${name}“ ist bereit`,
    doneLead:
      'Diktieren oder tippen Sie, was Sie möchten, und Clone Studio spricht ' +
      'es mit dieser Stimme.',
    generateNow: 'Mit dieser Stimme erzeugen',
    backToVoices: 'Zurück zu den Stimmen',
    optionsSummary: (model: string, language: string) => `${model} · ${language}`,
    optionsToggle: 'Modell & Optionen',
    noisyDetected: (snr: string) => `Hintergrundgeräusche erkannt (SNR ${snr} dB). Reinigung vor dem Klonen empfohlen.`,
    noisyCleanNow: 'Hintergrundgeräusche entfernen',
    testPlaying: 'Testsatz wird abgespielt…',
    testAgain: 'Test erneut anhören',
    testStop: 'Test stoppen',
    rangeTrackLabel: 'Audio-Auswahlleiste',
    editStepOf: (n, total) => `Ausschnitt bearbeiten · Schritt ${n} von ${total}`,
    editTitle: (name) => `Ausschnitt von „${name}“ ändern`,
    editIntro: (name, model) =>
      `Ändern Sie den Link oder die Zeiten und übernehmen Sie dann die ` +
      `Auswahl. ${model} klont „${name}“ neu aus dem neuen Ausschnitt; Name, ` +
      'Sprache und Modell bleiben gleich, und bis das gelungen ist, bleibt die ' +
      'Stimme, wie sie ist.',
    editIntroFile: (name, model) =>
      `Ändern Sie die Zeiten oder wählen Sie die Datei erneut, dann verwenden Sie ` +
      `die Auswahl. ${model} klont „${name}“ aus dem neuen Ausschnitt neu; Name, ` +
      'Sprache und Modell bleiben gleich, und bis das gelingt, bleibt die Stimme, wie sie ist.',
    editModelMissing: (model) =>
      `${model} ist nicht installiert, daher kann diese Stimme nicht neu ` +
      'geklont werden. Installieren Sie es zuerst unter „Neue Stimme“.',
    updateVoice: 'Stimme aktualisieren',
    recloningTitle: 'Die Stimme wird aktualisiert',
    recloningLead: (model) =>
      `${model} lernt die Stimme aus dem neuen Ausschnitt neu. Bis das ` +
      'gelungen ist, bleibt die Stimme, wie sie war.',
    editDoneTitle: (name) => `„${name}“ ist aktualisiert`,
    editDoneLead:
      'Ab jetzt spricht sie wie im neuen Ausschnitt. Bereits erzeugte Audios ' +
      'bleiben unverändert.',
    editDiscardTitle: 'Bearbeitung des Ausschnitts beenden?',
    editDiscardBody:
      'Die Stimme bleibt, wie sie war. Die importierte Auswahl geht verloren.',
    retry: 'Erneut versuchen',
  },

  generate: {
    generatedIn: (secs) => `erzeugt in ${secs} s`,
    title: 'Erzeugen',
    voiceLabel: 'Stimme',
    voiceOption: (name, language, model) => `${name} · ${language} · ${model}`,
    noVoiceTitle: 'Erstellen Sie zuerst eine Stimme',
    noVoiceBody:
      'Zum Erzeugen von Audio brauchen Sie eine geklonte Stimme. Dafür ' +
      'genügt eine Aufnahme von etwa zehn Sekunden.',
    noVoiceAction: 'Zu den Stimmen',
    modelMissing: (model) =>
      `Diese Stimme braucht ${model}, das nicht installiert ist. Wählen Sie ` +
      `eine andere Stimme, oder laden Sie ${model} beim Erstellen einer neuen ` +
      'Stimme herunter.',
    textLabel: 'Was soll die Stimme sagen?',
    textPlaceholder: 'Hier tippen oder auf das Mikrofon klicken und sprechen.',
    dictate: 'Diktieren',
    dictateHint:
      'Klicken zum Starten, erneut klicken zum Beenden. ' +
      'Oder beim Sprechen gedrückt halten.',
    dictateStop: 'Diktat beenden',
    clearText: 'Text löschen',
    undoClear: 'Vorherigen Text wiederherstellen',
    dictating: (t) => `Hört zu… ${t}`,
    transcribing: 'Wird transkribiert…',
    nothingHeard:
      'Es wurde nichts gehört. Prüfen Sie das Mikrofon in den Audioeinstellungen.',
    generate: 'Erzeugen',
    generateShortcut: '⌘/Strg + Enter',
    generateShortcutOther: 'Strg + Enter',
    generating: 'Wird erzeugt…',
    emptyText: 'Tippen oder diktieren Sie zuerst einen Text.',
    play: 'Abspielen',
    stop: 'Stopp',
    export: 'Als WAV exportieren',
    exported: (path) => `Gespeichert unter ${path}`,
    generatedTitle: 'Erzeugte Audios',
    generatedEmpty: 'Jedes erzeugte Audio wird hier hinzugefügt.',
    reuse: 'Diesen Text wiederverwenden',
    delete: 'Löschen',
    exportDialogTitle: 'Audio exportieren',
    exportFilter: 'WAV-Audio',
  },

  models: {
    title: 'Modelle',
    lead:
      'Wählen Sie die Modelle, die Clone Studio verwendet, und probieren Sie ' +
      'sie mit Ihrer eigenen Stimme aus, um den Kompromiss zwischen Genauigkeit ' +
      'und Geschwindigkeit zu finden, der zu Ihnen passt.',

    sttTitle: 'Spracherkennung',
    sttLead:
      'Sie schreibt Ihre Diktate und frei gesprochenen Aufnahmen mit. Es ist ' +
      'immer ein Modell aktiv.',
    installedTitle: 'Installiert',
    variant: 'Variante',
    availableTitle: (n) => `Zur Installation verfügbar (${n})`,
    inUse: 'Aktiv',
    use: 'Verwenden',
    remove: 'Entfernen',
    removeTitle: (name) => `${name} entfernen?`,
    removeBody: (size) =>
      `Die Datei (${size}) wird von diesem Computer gelöscht. Sie können das ` +
      'Modell jederzeit erneut installieren.',
    removeActiveReason: 'Aktiv: Wählen Sie zuerst ein anderes Modell.',
    removeOnlyReason: 'Das einzige installierte Modell: Die Spracherkennung braucht eines.',
    sizeClass: (size) => `Größe ${size}`,
    fullPrecision: 'volle Genauigkeit',
    multilingual: 'mehrsprachig',
    languagesOnly: (languages) => `nur ${languages}`,
    license: (id) => `Lizenz ${id}`,
    languagesCount: (n) => `${n} Sprachen`,
    detectsLanguage:
      'erkennt die Sprache selbst; sehr kurze Clips können in einer anderen Sprache herauskommen',
    listError: 'Die Spracherkennungsmodelle konnten nicht geladen werden.',
    actionError: 'Die Änderung konnte nicht vorgenommen werden.',
    timing: (secs, model, load) =>
      load === null
        ? `In ${secs} von ${model} erkannt`
        : `In ${secs} von ${model} erkannt, nach ${load} Ladezeit`,

    ttsTitle: 'Stimmmodelle (Sprachsynthese)',
    ttsLead:
      'Sie klonen eine Stimme und sprechen mit ihr. Eine Stimme behält das ' +
      'Modell, mit dem sie erstellt wurde; der Standard legt nur fest, was ' +
      '„Neue Stimme“ vorschlägt.',
    defaultLabel: 'Standard für neue Stimmen',
    installed: 'Installiert',
    commercialUse: 'Kommerzielle Nutzung erlaubt',
    clonesTag: 'Klont eine Stimme',
    otherLanguages: (n: number) => 'Andere Sprachen (' + n + ')',
    licenceUnknown: 'Lizenz nicht angegeben',
    languagesInstalled: (list: string) => 'Installierte Sprachen: ' + list,
    addLanguage: 'Sprache hinzufügen…',
    addLanguageInstall: 'Installieren',
    installedWithoutCloning: 'Ohne Klonen installiert',
    installedWithoutCloningToken: 'Ohne Klonen installiert: Klonen braucht ein Hugging-Face-Token',
    installedWithoutCloningTerms: 'Ohne Klonen installiert: Hugging Face hat das Token abgelehnt (Bedingungen auf der Modellseite akzeptieren)',
    gatePage: 'Modellseite',
    candidatesTitle: 'Stimmmodell',
    candidatesHelp: 'ZONOS3-Mini ist die Standardwahl. Pocket TTS ist leichter; sein Stimmenklonen braucht ein kostenloses Hugging-Face-Token (die fertigen Stimmen nicht).',
    perLanguage: (size: string) => '' + size + ' für Ihre Sprache',
    needsTokenToClone: 'Klonen: Hugging-Face-Token',
    presetsTag: (n: number) => `${n} fertige Stimmen`,
    noCloneTag: 'Klont nicht',
    designsTag: 'Entwirft Stimmen aus einer Beschreibung',
    designStatedTag: 'Stimmdesign: laut Hersteller, nicht getestet, nicht in der App',
    userEntryTag: 'Ihr Eintrag',
    userEntriesInvalidTitle: 'Nicht verwendete Katalogeinträge',
    userEntriesInvalidLead: 'Einträge in Ihrem Katalogordner, die die App nicht annehmen konnte, mit Grund. Korrigieren oder entfernen Sie den Ordner und starten Sie die App neu.',
    userEntryInvalidTag: 'Nicht verwendet',
    installedIn: (path: string) => `Installiert in ${path}`,
    envIn: (path: string) => `Python-Umgebung: ${path}`,
    reveal: 'Im Ordner zeigen',
    removeModelTitle: (name: string) => `${name} entfernen?`,
    removeModelBody: (size: string, voices: number) =>
      `Seine Dateien und seine eigene Python-Umgebung (${size}) werden von ` +
      'diesem Computer gelöscht.' +
      (voices > 0
        ? ` ${voices} Ihrer Stimmen nutzen es: Sie bleiben, können aber erst nach einer Neuinstallation wieder sprechen.`
        : ''),
    removeAssistantReason: 'Der Assistent spricht mit einer seiner Stimmen: Wählen Sie zuerst eine andere Assistentenstimme.',
    presetsTitle: 'Fertige Stimmen',
    listen: 'Anhören',
    addVoice: 'Zu meinen Stimmen hinzufügen',
    added: 'Hinzugefügt',
    removalBanner: (name: string) => `Der Assistent möchte ${name} entfernen`,
    keepIt: 'Behalten',
    entryBanner: (name: string) => `Der Assistent schlägt einen Katalogeintrag vor: ${name}`,
    entryTitle: (name: string) => `${name} zum Modellkatalog hinzufügen?`,
    entryUnverified: 'Vom Assistenten erstellt, nicht von Clone Studio geprüft.',
    entryFacts: (adapter: string, sources: string, licence: string, code: string, size: string, languages: string) =>
      `Ein Stimmmodell, das vom Adapter ${adapter} von Clone Studio ausgeführt wird. Quelle: ${sources}. Lizenz der Gewichte (aus der Modellkarte gelesen): ${licence}; Code: ${code}. Download: ${size}. Sprachen: ${languages}.`,
    entryClaimed: (claimed: string) => `Der Assistent nannte die Lizenz ${claimed}; die Modellkarte sagt etwas anderes.`,
    entryNonCommercial: 'Diese Lizenz erlaubt keine kommerzielle Nutzung.',
    entryAfter: 'Jetzt wird nichts heruntergeladen: Sobald der Eintrag hinzugefügt ist, wird die Installation angeboten.',
    entryAdd: 'Zum Katalog hinzufügen',
    entryRefuse: 'Ablehnen',
    entryReadCard: 'Modellkarte lesen',
    defaultError: 'Das Standardmodell konnte nicht gespeichert werden.',

    cleanTitle: 'Audiobereinigung',
    cleanLead:
      '„Audio bereinigen“ unter „Neue Stimme“ wendet diese Modelle vor dem ' +
      'Klonen auf eine Referenz an; Sie hören beide Fassungen und wählen.',
    cleanNone: 'In dieser Version ist kein Bereinigungsmodell verfügbar.',
    cleanerDenoiser:
      'Sprachentrauscher: verringert gleichmäßige Geräusche und leise Musik ' +
      'unter der Stimme; nicht laute Musik oder eine zweite Stimme',
    cleanerSeparator: 'Stimmtrenner: entfernt Hintergrundmusik',
    cleanRemoveBody: (size: string) =>
      `Sein Modell (${size}) wird von diesem Computer gelöscht. „Audio ` +
      'bereinigen“ bietet dann an, es erneut herunterzuladen.',

    detectorTitle: 'Spracherkennung',

    detectorLead:

      'Das Freisprech-Zuhören erkennt damit, wann jemand spricht. Es wird beim ersten Einschalten des Freisprech-Zuhörens heruntergeladen und läuft auf diesem Computer.',

    speakerTitle: 'Stimmerkennung',
    speakerLead:
      'Der Filter „Nur die Stimme des Besitzers“ braucht dieses Modell, um ' +
      'Ihre Stimme zu erkennen, damit der Assistent nur Ihnen zuhört. Es ' +
      'läuft auf diesem Computer.',
    speakerPrintWaiting:
      'Ihr Stimmabdruck wird berechnet, sobald das Modell installiert ist.',
    speakerRemoveBody: (size: string) =>
      `Sein Modell (${size}) wird von diesem Computer gelöscht. Der Filter ` +
      '„Nur die Stimme des Besitzers“ erkennt Ihre Stimme erst wieder, wenn ' +
      'es neu installiert ist.',

    isolationTitle: 'Stimmtrennung',
    isolationLead:
      'Das Isolieren einer Stimme aus einem Video nutzt diese Modelle auf ' +
      'diesem Computer. Der Trenner ist nötig; die Sprecherzuordnung ist ' +
      'optional und hilft nur, wenn mehrere gleichzeitig sprechen.',
    isolationSeparator: 'Trenner, nötig zum Isolieren einer Stimme',
    isolationDiarizer: 'Sprecherzuordnung, optional: überlappende Sprache',
    isolationWithEnv: (size: string) => `${size} mit seiner Python-Umgebung`,
    isolationRemoveBody: (size: string) =>
      `Seine Dateien (${size}) werden von diesem Computer gelöscht. Das ` +
      'Isolieren einer Stimme aus einem Video braucht es wieder.',

    llmTitle: 'Sprachmodelle (Assistent)',
    llmLead:
      'Die KI des Assistenten, wenn er auf diesem Computer läuft. Sie ' +
      'werden in den Einstellungen des Assistenten installiert und ausgewählt.',
    llmInstalled: (list) => `Installiert: ${list}.`,
    llmInUse: (name) => `${name} (aktiv)`,
    llmNone: 'Keines installiert.',
    llmManage: 'Einstellungen des Assistenten öffnen',

    /** The tip at the top of the screen, and the brains of the Brain category. */
    askAssistant: 'Wenn der Assistent eingerichtet ist, können Sie ihn bitten, die Modelle anzuzeigen.',
    brainsTitle: 'KI-Modelle des Assistenten',
    brainsLead: 'Das Modell, das antwortet. Es wird immer nur eines verwendet.',
    brainsNone: 'Noch keines eingerichtet.',
    brainState: {
      'in-use': 'Aktiv',
      ready: 'Bereit',
    },
    /** The cards of the assistant's providers (the stage's list of brains, same texts). */
    brainCards: {
      groupReady: 'Einsatzbereit',
      groupToSetUp: 'Einzurichten',
      onThisComputer: 'Auf diesem Computer',
      withApiKey: 'Mit einem API-Schlüssel',
      accessSubscription: (account: string) => `Mit Ihrem ${account}-Abo`,
      accessThisComputer: 'Lokales Modell, nichts wird gesendet',
      accessEndpoint: 'Ein kompatibler Dienst, unter seiner Adresse',
      modelsCount: (n: number) => plural('de', n, {one: `1 Modell`, other: `${n} Modelle`}),
      modelsNotKnownYet: 'seine Modelle werden nach der Einrichtung aufgelistet',
      state: {
        needs_key: 'Schlüssel fehlt',
        needs_endpoint: 'Adresse fehlt',
        not_signed_in: 'Anmeldung erforderlich',
        cli_missing: 'Programm zu installieren',
        runtime_missing: 'Engine zu installieren',
        model_not_installed: 'Modell zu installieren',
      },
      showOlder: (count: number) => `Ältere Modelle anzeigen (${count})`,
      model: 'Modell',
      variant: 'Variante',
      effort: 'Denkaufwand',
      effortAt: (level: string) => `Aufwand: ${level}`,
      recommended: 'Empfohlen für Gespräche',
      defaultModel: 'Das Standardmodell des Programms',
    },
  },

  assistant: {
    title: 'Assistent',
    lead:
      'Programme auf diesem Computer, etwa ein KI-Agent, können Ihre Stimmen ' +
      'nutzen: einen Text sprechen, Audio transkribieren, sehen, was ' +
      'installiert ist. Nichts ist aus dem Netzwerk erreichbar, und eine ' +
      'Stimme wird nie ohne Ihre Zustimmung hier geklont.',

    connectionTitle: 'Zugang für Agenten',
    connectionLead:
      'Ein lokaler Server, mit dem sich KI-Agenten über MCP, das Model ' +
      'Context Protocol, verbinden. Nur Programme auf diesem Computer mit dem ' +
      'Zugriffstoken können ihn nutzen.',
    switchLabel: 'Agenten auf diesem Computer zulassen',
    statusOff: 'Aus. Kein Programm kann Clone Studio nutzen.',
    statusRunning: 'Läuft unter',
    statusErrorTitle: 'Der Server konnte nicht starten',
    statusErrorHint: 'Wählen Sie unten einen anderen Port und übernehmen Sie ihn.',
    statusLoadError: 'Der Zustand des lokalen Servers konnte nicht gelesen werden.',
    actionError: 'Die Änderung konnte nicht vorgenommen werden.',
    portLabel: 'Port',
    portHint:
      'Zwischen 1024 und 65535. Nach einer Änderung müssen die Agenten neu ' +
      'eingerichtet werden.',
    portInvalid: 'Geben Sie eine ganze Zahl zwischen 1024 und 65535 ein.',
    portApply: 'Übernehmen',
    tokenLabel: 'Zugriffstoken',
    tokenHint: 'Ein Passwort für Agenten. Geben Sie es nicht weiter.',
    tokenShow: 'Token anzeigen',
    tokenHide: 'Token verbergen',
    tokenCopy: 'Token kopieren',
    regenerate: 'Neues Token',
    regenerateTitle: 'Zugriffstoken ersetzen?',
    regenerateBody:
      'Agenten, die mit dem aktuellen Token eingerichtet sind, funktionieren ' +
      'sofort nicht mehr, bis Sie ihnen die neue Konfiguration geben.',
    regenerateConfirm: 'Token ersetzen',
    configLabel: 'Konfiguration für einen MCP-Client',
    configHint:
      'Fügen Sie sie in die MCP-Einstellungen des Clients ein, zum Beispiel ' +
      'in eine .mcp.json-Datei. Sie enthält das Token.',
    configCopy: 'Konfiguration kopieren',
    commandLabel: 'Oder mit der Befehlszeile von Claude Code',
    commandCopy: 'Befehl kopieren',
    copied: 'Kopiert',
    copyFailed: 'Kopieren in die Zwischenablage fehlgeschlagen.',

    toolsTitle: 'Was ein Agent tun kann',
    tools: {
      list_voices: 'Ihre Stimmen sehen: Name, Sprache, Modell.',
      list_models: 'Sehen, welche Modelle installiert sind.',
      speak:
        'Einen Text mit einer Ihrer Stimmen sprechen. Das Audio kommt zu ' +
        'Erzeugen und wird über Ihre Lautsprecher abgespielt.',
      stop_speaking: 'Aufhören zu sprechen, ohne je Ihre eigenen Töne anzuhalten.',
      transcribe_file: 'Aufschreiben, was in einer Audiodatei auf diesem Computer gesagt wird.',
      listen: 'Ihr Mikrofon einige Sekunden aufnehmen und aufschreiben, was Sie sagen.',
      request_voice_clone:
        'Darum bitten, eine Stimme aus einer Audiodatei zu klonen. Nur auf ' +
        'Anfrage: Sie stimmen hier zu oder lehnen ab.',
      get_clone_request: 'Nachsehen, was Sie auf seine Anfrage geantwortet haben.',
    },
    onRequest: 'Sie stimmen zu',

    requestsTitle: 'Klon-Anfragen',
    requestsLead:
      'Eine Anfrage wartet 10 Minuten auf Ihre Antwort und läuft dann ab. ' +
      'Anfragen werden vergessen, wenn Clone Studio beendet wird.',
    requestsEmpty: 'Kein Agent hat darum gebeten, eine Stimme zu klonen.',
    requestsLoadError: 'Die Klon-Anfragen konnten nicht geladen werden.',
    requestMeta: (language, model, when) => `${language} · ${model} · ${when}`,
    review: 'Prüfen',
    states: {
      pending: 'Wartet auf Sie',
      cloning: 'Wird erstellt',
      approved: 'Zugestimmt',
      rejected: 'Abgelehnt',
      failed: 'Fehlgeschlagen',
      expired: 'Abgelaufen',
    },
    expiresIn: (time) => `Läuft ab in ${time}`,
    approvedVoice: (name) => `Stimme „${name}“ erstellt`,
    approvedVoiceGone: (id) => `Stimme erstellt (ID ${id}), inzwischen gelöscht`,

    bannerPending: (name) => `Ein Agent möchte eine Stimme klonen: „${name}“`,
    bannerMore: (n) => (n === 1 ? 'und 1 weitere Anfrage' : `und ${n} weitere Anfragen`),
    bannerCloning: (name) => `Die Stimme „${name}“ wird für einen Agenten erstellt…`,
    bannerDone: (name) => `Die Stimme „${name}“ ist bereit`,
    bannerFailed: (name) => `Die Stimme „${name}“ konnte nicht erstellt werden`,
    bannerRecording: 'Beenden Sie Ihre Aufnahme, um sie zu prüfen.',
    deletionBanner: (n: number) =>
      n === 1 ? 'Der Assistent möchte 1 Stimme löschen.' : `Der Assistent möchte ${n} Stimmen löschen.`,
    deletionTitle: (n: number) => (n === 1 ? '1 Stimme löschen?' : `${n} Stimmen löschen?`),
    deletionConfirm: (n: number) => (n === 1 ? 'Stimme löschen' : `${n} Stimmen löschen`),
    deletionKeep: 'Behalten',
    deletionBody:
      'Der Assistent hat gebeten, diese Stimmen zu löschen. Seine eigene ' +
      'Stimme wird nie gelöscht. Bereits erzeugte Audios bleiben erhalten. ' +
      'Das lässt sich nicht rückgängig machen.',
    deletionDone: (n: number) => (n === 1 ? '1 Stimme gelöscht.' : `${n} Stimmen gelöscht.`),
    deletionKept: (name: string) => `„${name}“ wurde behalten: Es ist die Stimme des Assistenten.`,
    deletionFailed: (list: string) => `Nicht gelöscht: ${list}.`,
    installKindVoice: 'Stimmmodell (Sprachsynthese)',
    installLanguages: (list: string) => 'Sprachen: ' + list + '.',
    installPresetsOnly: 'Ohne Hugging-Face-Token werden nur die fertigen Stimmen installiert; fügen Sie in den Einstellungen ein Token hinzu und installieren Sie erneut, um zu klonen.',
    installCloningToo: 'Auch das Klonen installieren (Token nötig)',
    installPresetsOnlyConfirm: (s: string) => `Nur die fertigen Stimmen installieren (${s})`,
    installWithCloning: 'Ihr Hugging-Face-Token wird für die geschützten Klon-Dateien verwendet.',
    installRuntime: (runtime: string, size: string) => `Es benötigt die Engine ${runtime} (${size}), die direkt davor installiert wird.`,
    installGatePage: 'Die Klon-Dateien sind geschützt: Akzeptieren Sie die Bedingungen des Autors mit Ihrem Hugging-Face-Konto auf der Modellseite (Link oben).',
    installGateTerms: 'Bedingungen des Autors (auf Englisch):',
    installKindStt: 'Spracherkennungsmodell',
    installPhases: {
      preparing: 'Vorbereitung',
      downloading: 'Dateien herunterladen',
      installing: 'Abhängigkeiten installieren',
      finishing: 'Installation abschließen',
      cancelled: 'Installation abgebrochen',
    },
    installRunning: (name: string) => `${name} wird installiert…`,
    installBanner: (name: string, size: string) => `Der Assistent möchte ${name} installieren (${size}).`,
    useBanner: (name: string) => `Der Assistent möchte ${name} verwenden.`,
    installDoneUsed: (name: string) => `${name} ist installiert und wird verwendet.`,
    installDone: (name: string) => `${name} ist installiert.`,
    installTitle: (name: string) => `${name} installieren?`,
    useTitle: (name: string) => `${name} verwenden?`,
    installHide: 'Ausblenden',
    installRefuse: 'Nicht jetzt',
    offerAfterInstall: 'Nach der Installation kannst du entscheiden, ob du es verwenden möchtest.',
    acceptDownload: (licence: string, size: string) => `Lizenz ${licence} akzeptieren und herunterladen (${size})`,
    installConfirm: (size: string) => `Herunterladen (${size})`,
    useConfirm: 'Verwenden',
    installBody: (kind: string, licence: string) => `Ein ${kind}, Lizenz ${licence}, auf diesen Computer heruntergeladen.`,
    installUseVoice: 'Danach wird es das Standardmodell für neue Stimmen.',
    installUseStt: 'Danach wird es das verwendete Spracherkennungsmodell.',
    installFailed: (name: string, error: string) =>
      `${name} konnte nicht installiert werden: ${error} Der Download wird im Bildschirm Modelle fortgesetzt.`,
    show: 'Anzeigen',
    dismiss: 'Schließen',
    expiredNotice: (name) =>
      `Die Anfrage, „${name}“ zu klonen, ist vor Ihrer Antwort abgelaufen. ` +
      'Der Agent kann erneut fragen.',

    dialogTitle: 'Ein Agent möchte eine Stimme klonen',
    dialogCount: (n, total) => `Anfrage ${n} von ${total}`,
    dialogWho:
      'Der Assistent in Clone Studio oder ein KI-Agent auf diesem Computer, ' +
      'der über den lokalen Zugang verbunden ist, bittet darum, die Stimme ' +
      'in dieser Aufnahme zu klonen.',
    dialogWarning:
      'Es kann die Stimme einer anderen Person sein. Hören Sie sie an. ' +
      'Stimmen Sie nur zu, wenn es Ihre eigene Stimme ist oder diese Person ' +
      'Ihnen erlaubt hat, sie zu klonen.',
    fieldName: 'Vorgeschlagener Name',
    fieldLanguage: 'Sprache',
    fieldModel: 'Modell',
    fieldFile: 'Audiodatei',
    fieldDuration: 'Länge',
    fieldTranscript: 'Was gesagt wird, laut dem Agenten',
    transcriptNone:
      'Kein Text angegeben: Die Spracherkennung schreibt ihn auf, wenn Sie zustimmen.',
    transcriptNotNeeded: 'Kein Text angegeben; dieses Modell braucht keinen.',
    cutNote: 'Nur etwa die ersten 10 Sekunden Sprache werden für die Stimme behalten.',
    timeLeft: (time) => `Läuft ab in ${time}`,
    listen: 'Anhören',
    stopListening: 'Stopp',
    listenDuringRecording: 'Nicht während einer Aufnahme.',
    modelNotInstalled: (model) =>
      `${model} ist nicht installiert. Installieren Sie es unter Modelle und ` +
      'kommen Sie zurück, bevor die Anfrage abläuft.',
    consent:
      'Das ist meine eigene Stimme, oder die Person, die in dieser Aufnahme ' +
      'spricht, hat mir erlaubt, ihre Stimme zu klonen.',
    consentNeeded: 'Setzen Sie oben das Häkchen, um zuzustimmen.',
    approve: 'Zustimmen und klonen',
    reject: 'Ablehnen',
    later: 'Später entscheiden',
    otherCloning: 'Eine andere Stimme wird gerade erstellt. Warten Sie, bis sie fertig ist.',
    cloningTitle: (name) => `„${name}“ wird erstellt`,
    doneTitle: (name) => `„${name}“ ist bereit`,
    doneBody:
      'Die Stimme ist unter Stimmen. Der Agent kann jetzt mit ihr sprechen; ' +
      'ihre ID erfährt er, wenn er seine Anfrage abfragt.',
    failedTitle: 'Die Stimme konnte nicht erstellt werden',
    failedBody: 'Die Anfrage ist geschlossen. Der Agent kann erneut fragen.',
    openVoices: 'Stimmen öffnen',
    next: 'Nächste Anfrage',
  },

  brain: {
    lead:
      'Wählen Sie, wo der Assistent denkt. Zuhören und Sprechen bleiben immer ' +
      'auf diesem Computer; nur das Denken kann ein gehosteter Dienst übernehmen.',
    loadError: 'Die Einstellungen des Assistenten konnten nicht gelesen werden.',
    setupNeedsStt: 'Wähle eine Karte oder installiere ein Spracherkennungsmodell für die Spracheingabe.',
    resumeSetup: 'Einrichtung fortsetzen',
    setupTitle: 'Assistenten einrichten',
    setupLead:
      'Der Assistent braucht ein Sprachmodell, um Sie zu verstehen und zu ' +
      'antworten. Es kann auf diesem Computer laufen oder bei einem gehosteten ' +
      'Dienst, bei dem Sie ein Konto haben.',
    setupInChat: 'Schließen Sie die Einrichtung im Tab „Unterhaltung“ ab.',
    readyTitle: 'Der Assistent ist bereit',
    readyBody: 'Sie können diese Auswahl später in den Einstellungen ändern.',
    start: 'Unterhaltung beginnen',
    providerSection: 'KI-Anbieter',
    sideLocal: 'Auf diesem Computer',
    sideLocalHint:
      'Privat: Nichts verlässt diesen Computer. Ein Download von 6 bis 7 GB ' +
      'und 8 bis 9 GB Arbeitsspeicher, während er denkt.',
    sideHosted: 'Ein gehostetes Modell',
    sideHostedHint:
      "Claude, ChatGPT oder ein anderer Dienst, mit Ihrem eigenen API-Schlüssel oder über Claude Code oder Codex mit Ihrem Abonnement. Ihre Nachrichten werden an ihn gesendet, Audio nie.",
    providerLabel: 'Dienst',
    providerNames: {
      local: 'Lokales Modell',
      anthropic: 'Claude (Anthropic)',
      openai: 'ChatGPT (OpenAI)',
      google: 'Gemini (Google)',
      custom: 'Eigener Endpunkt',
      'claude-cli': "Claude Code (Ihre Anmeldung)",
      'codex-cli': "Codex (Ihre Anmeldung)",
      'agy-cli': "Antigravity (Ihre Anmeldung)",
      'opencode-cli': "opencode (Ihre Anbieter)",
    },
    onThisComputer: 'auf diesem Computer',
    use: (name) => `${name} verwenden`,
    isActive: (name) => `${name} ist die KI des Assistenten.`,
    activeButMissing: (reason) => `Aktiv, aber nicht bereit: ${reason}`,
    missing: {
      cli: "das Programm muss installiert und angemeldet sein (siehe oben).",
      'runtime-unsupported': 'Lokale Modelle können auf diesem Computer nicht laufen.',
      'local-model': 'Installieren Sie unten ein Modell.',
      'base-url': 'Geben Sie die Adresse des Endpunkts ein.',
      'api-key': 'Geben Sie einen API-Schlüssel ein.',
      model: 'Wählen Sie ein Modell.',
    },

    unsupportedTitle: 'Lokale Modelle sind auf diesem Computer nicht verfügbar',
    unsupportedBody:
      'Clone Studio hat für dieses System noch keine lokale Laufzeit. Wählen ' +
      'Sie stattdessen ein gehostetes Modell.',
    localMemory:
      'Ein lokales Modell braucht beim Denken 8 bis 9 GB Arbeitsspeicher und ' +
      'kann daher nicht neben dem Stimmmodell OmniVoice im Speicher bleiben: ' +
      'Eines wird entladen, während das andere arbeitet. Damit die Antworten ' +
      'schnell kommen, lassen Sie den Assistenten mit einer ZONOS3-Mini-Stimme ' +
      'sprechen, die daneben Platz hat.',
    localSpeed:
      'Die Geschwindigkeit hängt von diesem Computer ab: Die erste Antwort ' +
      'wartet einige Sekunden, bis das Modell geladen ist, und nach 5 Minuten ' +
      'ohne Nutzung wird es entladen.',
    recommended: 'Empfohlen',
    inMemory: 'Im Speicher',
    modelDownloadSize: (size) => `${size} Download`,
    modelMemory: (size) => `${size} Arbeitsspeicher`,
    modelContext: (tokens) => `${tokens} Tokens Kontext`,
    otherDownload: 'Ein anderes Modell wird heruntergeladen; warten Sie, bis es fertig ist.',
    removeDuringDownload: 'Nicht während ein Modell heruntergeladen wird.',
    downloadTitle: (name) => `${name} herunterladen?`,
    downloadBody: (size, memory, runtime) =>
      `Es werden ${size} heruntergeladen, beim ersten Mal dazu die ` +
      `llama.cpp-Laufzeit (${runtime}). Beim Denken belegt das Modell ` +
      `${memory} Arbeitsspeicher. Der Download kann abgebrochen und später ` +
      'fortgesetzt werden.',
    removeSelectedBody: (size) =>
      `Die Datei (${size}) wird von diesem Computer gelöscht. Es ist das ` +
      'aktive Modell: Der Assistent kann erst wieder lokal antworten, wenn ' +
      'ein anderes installiert und ausgewählt ist.',
    runtimeInstalled: (build, size) => `llama.cpp-Laufzeit ${build} installiert (${size}).`,
    runtimeMissing: (runtime) =>
      `Die llama.cpp-Laufzeit (${runtime}) wird mit dem ersten Modell heruntergeladen.`,
    unload: 'Speicher jetzt freigeben',
    thinking: 'Denken',
    thinkingOff: 'Denken aus',
    thinkingOn: 'Denken an',
    thinkingOffHint: 'Aus: antwortet schneller (empfohlen)',
    thinkingOnHint: 'An: denkt vor dem Antworten nach, langsamer',

    baseUrl: 'Adresse des Endpunkts',
    vision: 'Das Modell liest Bilder',
    visionHint:
      'Nur einschalten, wenn das Modell dieses Dienstes Bilder annimmt: In die Ansicht des Assistenten eingefügte Bilder werden ihm dann gesendet.',
    baseUrlHint:
      'Die Basis einer OpenAI-kompatiblen API, zum Beispiel https://host/v1. ' +
      'https ist erforderlich, außer auf diesem Computer (localhost).',
    apiKey: 'API-Schlüssel',
    apiKeyOptional: 'API-Schlüssel (falls der Endpunkt einen braucht)',
    apiKeyPlaceholder: {
      local: '',
      anthropic: 'sk-ant-…',
      openai: 'sk-…',
      google: 'AIza…',
      custom: '',
      'claude-cli': '',
      'codex-cli': '',
      'agy-cli': '',
      'opencode-cli': '',
    },
    apiKeyHint:
      'Wird in den Einstellungen auf diesem Computer gespeichert und nur an ' +
      'diesen Dienst gesendet. Er wird nie wieder vollständig angezeigt.',
    cliTitle: "Programm",
    cliHint:
      "Clone Studio startet dieses Programm mit Ihrer eigenen Anmeldung (Ihrem Abonnement): kein API-Schlüssel hier. Es verbraucht die Nutzungslimits Ihres Abonnements, kein API-Guthaben.",
    cliFound: (path, version) =>
      `Gefunden: ${path}, Version ${version}.`,
    cliAccount: (account) => `Angemeldet (${account}).`,
    cliAccountUnknown: "Die Anmeldung konnte nicht geprüft werden; die erste Antwort zeigt es.",
    cliInstallGuide: (program) => `Installationsanleitung für ${program}`,
    cliNotFound: (program) =>
      `Der Befehl ${program} wurde nicht gefunden. Installieren Sie ihn oder geben Sie unten seinen vollständigen Pfad ein.`,
    cliTooOld: (found, minimum, update) =>
      `Version ${found} ist zu alt: Clone Studio braucht ${minimum} oder neuer. Führen Sie ${update} in einem Terminal aus.`,
    cliUntested: (found, tested, install) =>
      `Version ${found} wurde mit Clone Studio nicht getestet: Nur ${tested} wird akzeptiert. Führen Sie ${install} in einem Terminal aus.`,
    cliSignedOut: (command) =>
      `Nicht angemeldet. Öffnen Sie ein Terminal, führen Sie ${command} aus und melden Sie sich an, dann testen Sie erneut.`,
    cliPath: "Programmpfad (optional)",
    cliPathPlaceholder: "Wird automatisch gefunden",
    cliPathHint: "Nur wenn es an einem ungewöhnlichen Ort installiert ist: sein vollständiger Pfad.",
    modelListCliAliases:
      "Die Modelle von Claude Code mit Name und Version; der übergebene Kurzname folgt den Updates von Claude Code. Jede andere Modell-ID kann eingegeben werden.",
    /** One per model note key (`ProviderModel.noteKey`): Claude Code's own descriptions. */
    modelRecommended: "Empfohlen für Gespräche",
    modelSpeedHint:
      "Langsamere Modelle antworten später: Das empfohlene bietet das beste Verhältnis von Antwortzeit und Intelligenz für ein Gespräch.",
    modelNotes: {
      fastest: "Am schnellsten für kurze Antworten",
      efficient: "Am effizientesten für einfachere Aufgaben",
      everyday: "Für komplexe Arbeit und den Alltag",
      toughest: "Für die schwierigsten Aufgaben",
      earlier: "Frühere Version",
    },
    privacyAgent: {
      'claude-code':
        "Claude Code ist der Programmier-Agent von Anthropic. Hier läuft er mit allen eingebauten Werkzeugen ausgeschaltet (keine Befehle, kein Dateizugriff, kein Web) und darf nur die Werkzeuge von Clone Studio nutzen.",
      codex:
        "Codex ist der Programmier-Agent von OpenAI. Hier läuft er mit allen eingebauten Werkzeugen ausgeschaltet (keine Befehle, kein Dateizugriff, kein Web), in seiner schreibgeschützten Sandbox, und darf nur die Werkzeuge von Clone Studio nutzen.",
      antigravity:
        "Antigravity CLI ist der Programmier-Agent von Google. Hier läuft er mit allen eingebauten Werkzeugen ausgeschaltet (keine Befehle, kein Dateizugriff, kein Web) und darf nur die Werkzeuge von Clone Studio nutzen.",
    },
    privacyCliTerms: "Die Übermittlung erfolgt nach den Bedingungen und der Datenrichtlinie Ihres Abonnements.",
    privacyCliHistory:
      "Das Programm speichert außerdem einen eigenen Verlauf dieser Gespräche auf diesem Computer, in seinem Ordner (~/.claude, ~/.codex oder ~/.gemini).",
    apiKeySaved: (hint) => `Schlüssel gespeichert: ${hint}`,
    apiKeyReplace: 'Ersetzen',
    apiKeyClear: 'Schlüssel entfernen',
    apiKeyClearTitle: 'API-Schlüssel entfernen?',
    apiKeyClearBody:
      'Der Assistent kann diesen Dienst erst wieder nutzen, wenn Sie erneut ' +
      'einen Schlüssel eingeben.',
    test: 'Verbindung testen',
    testOk: 'Verbunden',
    testFailed: 'Die Verbindung ist fehlgeschlagen',
    testOkBody: (models, ms) =>
      [
        models !== null ? `${models} Modell(e) verfügbar` : null,
        ms !== null ? `Antwort in ${ms} ms` : null,
      ]
        .filter(Boolean)
        .join(', ') || 'Der Dienst hat den Schlüssel akzeptiert.',
    model: 'Modell',
    modelChoose: 'Auswählen…',
    modelOther: 'Anderes Modell (ID eingeben)…',
    modelPlaceholder: 'Modell-ID',
    modelBackToList: 'Zurück zur Liste',
    modelRefresh: 'Modellliste aktualisieren',
    apply: 'Übernehmen',
    modelListFetched: (n, when) => `${n} Modell(e) vom Dienst aufgelistet, ${when}.`,
    modelListSuggested:
      'Vorgeschlagene Modelle; aktualisieren Sie, um die Ihres Kontos aufzulisten.',
    modelListNeedsKey:
      'Geben Sie einen API-Schlüssel ein, um die Modelle Ihres Kontos aufzulisten.',
    modelListNeedsUrl:
      'Geben Sie die Adresse des Endpunkts ein, um seine Modelle aufzulisten.',
    modelListError: (reason) => `Die Liste konnte nicht abgerufen werden: ${reason}`,
    effort: 'Aufwand',
    effortHint:
      'Mehr Aufwand kann bessere Antworten geben, ist aber langsamer und teurer.',
    effortDefault: (level) => `Standard des Modells (${level})`,
    effortDefaultUnknown: 'Standard des Modells',
    effortShort: (level) => `Aufwand ${level}`,
    effortUnverified: 'Nicht geprüft',
    effortUnverifiedHint:
      'Der Dienst gibt nicht an, welche Stufen dieses Modell akzeptiert: ' +
      'Manche werden vielleicht abgelehnt, und die Antwort schlägt dann mit ' +
      'einer klaren Fehlermeldung fehl.',
    effortLevels: {
      none: 'keiner',
      minimal: 'minimal',
      low: 'niedrig',
      medium: 'mittel',
      high: 'hoch',
      xhigh: 'sehr hoch',
      max: 'maximal',
    },

    privacyLocal: 'Dieser Endpunkt ist auf diesem Computer: Nichts verlässt ihn.',
    privacyTitle: (where) => `Was ${where} erhält`,
    privacyLead: (where) =>
      'Mit diesem Dienst läuft das Sprachmodell des Assistenten auf den ' +
      `Servern von ${where}. Um Ihnen zu antworten, erhält es:`,
    privacySent: {
      conversation: 'Was Sie tippen und was der Assistent antwortet.',
      transcriptions:
        'Den Text dessen, was Sie sagen, und der Audiodateien, die der ' +
        'Assistent transkribiert (nie das Audio selbst).',
      'voice-list':
        'Die Namen und Sprachen Ihrer Stimmen (keine Aufnahmen, keine Dateipfade).',
      'tool-results':
        'Was die Werkzeuge der App zurückgeben: Listen von Stimmen und ' +
        'Modellen, Transkripte, den Stand von Klon-Anfragen, Dateipfade, die ' +
        'Sie erwähnen, wo die Stimmmodelle auf diesem Computer installiert ' +
        'sind.',
      pasted: 'Was Sie in die Ansicht des Assistenten einfügen oder ziehen: Texte und Bilder.',
      guides: 'Die für eine Anfrage verwendeten Aufgabenanleitungen (mitgelieferte oder Ihre eigenen).',
      instructions: 'Die Anweisungen des Assistenten (seinen System-Prompt).',
    },
    privacyNeverTitle: 'Es erhält nie:',
    privacyNever: {
      audio:
        'Audio: Ihre Aufnahmen, Ihre Stimmen und die Sprache, die sie ' +
        'erzeugen. Spracherkennung und Sprachsynthese bleiben auf diesem Computer.',
      'api-keys-of-other-providers': 'Die API-Schlüssel der anderen Dienste.',
    },
    privacyGoogleFreeTier:
      'Im kostenlosen Angebot von Google (ein Schlüssel ohne Abrechnung) nutzt Google das Empfangene und die Antworten, um seine Produkte bereitzustellen, zu verbessern und zu entwickeln, und Menschen bei Google können sie lesen: Senden Sie keine sensiblen, vertraulichen oder persönlichen Informationen. Mit aktivierter Abrechnung (kostenpflichtig) nutzt Google sie nicht zur Verbesserung seiner Produkte und bewahrt sie nur begrenzte Zeit auf.',
    privacyTerms:
      'Für das, was der Dienst erhält, gelten seine eigenen Nutzungsbedingungen ' +
      'und Datenschutzrichtlinien.',

    languageTitle: 'Sprache',
    language: 'Der Assistent spricht',
    languageHint:
      'Die Sprache seiner Anweisungen und die, auf die er hört, wenn Sie mit ' +
      'ihm sprechen.',
    handsFreeTitle: 'Freihändige Unterhaltung',
    handsFreeLead:
      'Wird mit dem Schalter „Freihändig“ neben dem Nachrichtenfeld ' +
      'eingeschaltet. Der Spracherkenner (0,9 MB) wird beim ersten Mal geladen.',
    responsiveness: 'Antworten nach einer Pause von',
    responsivenessNames: {
      quick: 'Schnell (0,5 s)',
      balanced: 'Ausgewogen (0,7 s)',
      patient: 'Geduldig (1,1 s)',
    },
    responsivenessHints: {
      quick: 'Antwortet früher; ein Zögern kann Ihren Satz teilen.',
      balanced: 'Die übliche Pause am Satzende.',
      patient: 'Wenn Sie mitten im Satz zum Nachdenken pausieren.',
    },
    interruption: 'Per Stimme unterbrechen',
    interruptionNames: {
      off: 'Aus',
      speakers: 'Über Lautsprecher',
      headphones: 'Mit Kopfhörern',
    },
    interruptionHint:
      'Sprechen Sie, während der Assistent antwortet, um ihn zu unterbrechen; ' +
      '„Stopp“ allein bringt ihn nur zum Schweigen. Über Lautsprecher entfernt ' +
      'die Echounterdrückung seine eigene Stimme aus dem Mikrofon; mit ' +
      'Kopfhörern gibt es nichts zu entfernen. Ausgeschaltet hört er Sie erst, ' +
      'wenn er fertig ist.',
    atLaunch: 'Freihändig beim Start von Clone Studio einschalten',
    atLaunchHint: 'Das Mikrofon öffnet sich dann gleich beim Start der App.',
    otherSounds: 'Ton anderer Programme ignorieren',
  },

  chat: {
    pauseAssistant: 'Assistent pausieren',
    usingVoice: (name: string) => `Stimme ${name} wird verwendet`,
    clearActiveVoice: 'Diese Stimme nicht mehr verwenden',
    resumeListening: 'Zuhören fortsetzen',
    tabChat: 'Unterhaltung',
    tabBrain: 'Einstellungen',
    tabAgents: 'Zugang für Agenten',
    loadError: 'Die Unterhaltung konnte nicht geladen werden.',
    openSettings: 'Einstellungen öffnen',

    voiceLabel: 'Antworten gesprochen von',
    voiceAuto: 'Automatisch',
    voiceFast: 'schnell',
    voiceSlow: 'langsamer',
    voiceNotInstalled: 'Modell nicht installiert',
    speakAnswers: 'Antworten vorlesen',
    voiceSlowWarning: (name) =>
      `„${name}“ ist eine OmniVoice-Stimme: Mit dem lokalen Modell wartet ` +
      'jede Antwort einige Sekunden länger, während die Modelle im Speicher ' +
      'getauscht werden.',
    noVoice: 'Noch keine Stimme: Antworten werden nur als Text angezeigt.',
    slowVoiceTitle: (name) => `Mit „${name}“ sprechen?`,
    slowVoiceBody:
      'Diese Stimme nutzt OmniVoice, das nicht neben dem lokalen Sprachmodell ' +
      'im Speicher bleiben kann. Jede Antwort wartet dann einige Sekunden ' +
      'länger, während ein Modell entladen und das andere geladen wird. Eine ' +
      'ZONOS3-Mini-Stimme vermeidet das.',
    slowVoiceConfirm: 'Diese Stimme trotzdem verwenden',

    tools: {
      list_voices: 'Ihre Stimmen werden aufgelistet',
      list_models: 'Installierte Modelle werden geprüft',
      speak: 'Spricht mit einer Stimme',
      stop_speaking: 'Sprachausgabe wird gestoppt',
      transcribe_file: 'Eine Audiodatei wird transkribiert',
      listen: 'Hört dem Mikrofon zu',
      request_voice_clone: 'Hat darum gebeten, eine Stimme zu klonen',
      get_clone_request: 'Eine Klon-Anfrage wird geprüft',
      request_voice_deletion: 'Löschen von Stimmen angefragt',
      request_model_install: 'Installation eines Modells angefragt',
    },

    retry: 'Erneut versuchen',

    errors: {
      'not-configured': 'Der Assistent ist für diesen Dienst nicht vollständig eingerichtet.',
      auth: 'Der API-Schlüssel wurde abgelehnt.',
      'permission-denied': 'Dieser Schlüssel darf dieses Modell nicht nutzen.',
      'model-not-found': 'Dieses Modell existiert nicht, oder Ihr Konto kann es nicht nutzen.',
      'unsupported-effort': 'Dieses Modell akzeptiert die gewählte Aufwandsstufe nicht.',
      'invalid-request': 'Der Dienst hat die Anfrage abgelehnt.',
      'rate-limited': 'Im Moment zu viele Anfragen.',
      'quota-exceeded': 'Kein Guthaben mehr, oder das Ausgabenlimit ist erreicht.',
      overloaded: 'Der Dienst ist überlastet.',
      server: 'Der Dienst konnte nicht antworten.',
      network: 'Der Dienst ist nicht erreichbar. Prüfen Sie die Internetverbindung.',
      timeout: 'Der Dienst hat zu lange für die Antwort gebraucht.',
      interrupted: 'Die Verbindung ist mitten in der Antwort abgebrochen.',
      cancelled: 'Gestoppt.',
      'local-model': 'Das lokale Modell ist nicht installiert oder konnte nicht starten.',
      'insufficient-memory':
        'Nicht genug freier Arbeitsspeicher, um das lokale Modell zu laden. Schließen Sie einige Apps oder verwenden Sie ein gehostetes Modell.',
      protocol: 'Die Antwort konnte nicht gelesen werden.',
      refusal: 'Das Modell hat diese Anfrage abgelehnt.',
      'max-tokens': 'Die Antwort wurde abgeschnitten: Sie hat die Längengrenze erreicht.',
      transcription: 'Die Spracherkennung ist fehlgeschlagen.',
      audio: 'Das Mikrofon konnte nicht verwendet werden.',
      'cli-not-found':
        "Das Kommandozeilenprogramm wurde auf diesem Computer nicht gefunden.",
      'cli-not-logged-in':
        "Das Kommandozeilenprogramm ist nicht angemeldet: Melden Sie sich in einem Terminal an und versuchen Sie es erneut.",
      'cli-too-old':
        "Das Kommandozeilenprogramm ist zu alt: Aktualisieren Sie es.",
      'cli-untested':
        "Diese Version des Kommandozeilenprogramms wurde mit Clone Studio nicht getestet: Installieren Sie die getestete.",
      'cli-unsafe':
        "Aus Sicherheitsgründen gestoppt: Das Programm wollte etwas anderes tun, als die Werkzeuge von Clone Studio zu nutzen.",
    },
  },

  assistantVoice: {
    title: 'Stimme des Assistenten',
    lead:
      'Eine Stimme gehört zum Sprachmodell, das sie erstellt hat; die Wahl ' +
      'des Modells grenzt also die wählbaren Stimmen ein.',
    modelLegend: 'Sprachmodell',
    autoSub: 'Der Assistent wählt eine Stimme, bevorzugt eine schnelle.',
    voiceCount: (n) =>
      n === 0 ? 'Noch keine Stimme' : n === 1 ? '1 deiner Stimmen' : `${n} deiner Stimmen`,
    notInstalled: 'nicht installiert',
    fast: 'schnell für den Assistenten',
    slow: 'langsamer mit dem lokalen Modell',
    noVoiceHint: 'Erstelle unter Stimmen eine Stimme mit diesem Modell, um es hier zu nutzen.',
    notInstalledHint: 'Installiere es unter Modelle, um es hier zu nutzen.',
    voiceLegend: 'Stimme',
    autoNow: (name, detail) =>
      `Derzeit spricht der Assistent mit „${name}“ (${detail}). Wähle ein ` +
      'Modell, um die Stimme selbst auszusuchen.',
    inUse: 'in Verwendung',
    pickedCurrent: (name) => `„${name}“ bleibt: Der Assistent nutzte sie schon.`,
    pickedRecent: (name) =>
      `Gewechselt zu „${name}“, der Stimme dieses Modells, mit der du zuletzt erzeugt hast.`,
    pickedNewest: (name) => `Gewechselt zu „${name}“, der neuesten Stimme dieses Modells.`,
  },

  // Projects screen (projects branch).
  projects: {
    title: 'Projekte',
    lead: 'Woran du mit dem Assistenten gearbeitet hast, das zuletzt verwendete zuerst. Nimm eines wieder auf, um mit seiner KI weiterzuarbeiten.',
    errorTitle: 'Projekte',
    emptyTitle: 'Noch kein Projekt',
    empty: 'Starte eines per Stimme: sag „starte ein neues Projekt“ und dann, was getan werden soll, oder „ich möchte an Clone Studio arbeiten“. Der Assistent fragt, mit welchem LLM gearbeitet werden soll.',
    current: 'Aktuell',
    brain: (brain: string) => 'Mit ' + brain + '',
    lastUsed: (when: string) => 'verwendet ' + when + '',
    noCode: 'Noch kein Repository zugeordnet. Wähle ein Repository, um Programmieraufgaben in einer eigenen Sitzung auszuführen.',
    resume: 'Fortsetzen',
    remove: 'Entfernen',
    removeTitle: (name: string) => '„' + name + '“ entfernen?',
    removeBody: 'Das Projekt verschwindet aus dieser Liste. Dateien und der Verlauf des Herstellerprogramms bleiben.',
    removeConfirm: 'Entfernen',
    chooseRepo: "Repository wählen",
    repoAttached: (path: string) => 'Repository: ' + path,
    startTask: "Neue Aufgabe",
    taskGoalPlaceholder: "Beschreiben Sie, was der Coding-Agent umsetzen oder beheben soll…",
    launchTask: "Starten",
    cancelTask: "Abbrechen",
    tasksTitle: "Dev-Posteingang",
    tasksEmpty: "Noch keine Hintergrundaufgaben.",
    allowOnce: "Einmal erlauben",
    deny: "Ablehnen",
    replyPlaceholder: "Auf diese Aufgabe antworten…",
    sendReply: "Senden",
    merge: "Zusammenführen",
    keepBranch: "Branch behalten",
    discard: "Verwerfen",
    settleConfirmTitle: (title: string) => '„' + title + '“ abschließen?',
    settleMergeBody: "Führt diesen Branch in den aktuellen Branch zusammen und entfernt den Worktree.",
    settleDiscardBody: "Entfernt diesen Worktree und seinen lokalen Branch.",
    diffStats: (commits: number, files: number, ins: number, del: number) => commits + ' Commits · ' + files + ' Dateien · +' + ins + ' -' + del,
    voiceHint: 'Sag: „starte ein Projekt“ oder „setze das Projekt … fort“, um ein Projekt per Sprache zu starten oder fortzusetzen.',
    providersUsed: (list: string) => 'Verwendete Anbieter: ' + list,
    resumeReady: (program: string) => 'Sitzung gespeichert (' + program + ')',
    quotaRemaining: (detail: string) => 'Verbleibendes Kontingent: ' + detail,
    quotaLowTitle: 'Wenig verbleibendes Kontingent',
    quotaLowBody: (provider: string, pct: number) => provider + ' hat nur noch ' + pct + ' % Kontingent übrig. Erwäge einen Wechsel zu einem anderen Anbieter.',
    quotaLowGeneric: (provider: string) => 'Das verbleibende Kontingent für ' + provider + ' ist niedrig. Erwäge einen Wechsel zu einem anderen Anbieter.',
    quotaWindowFiveHour: '5 Std.',
    quotaWindowWeekly: 'Woche',
    composerPlaceholder: 'Beschreibe oder diktiere, was in diesem Projekt getan werden soll…',
    composerContinuePlaceholder: 'Mit dem Agenten weitermachen oder den nächsten Schritt diktieren…',
    composerHint: 'Enter zum Senden · Umschalt+Enter für Zeilenumbruch',
    repoRequiredTitle: 'Zuerst einen Git-Ordner wählen',
    repoRequiredBody: 'Verknüpfe das lokale Git-Repository dieses Projekts, damit sein Agent Code in einem eigenen Branch bearbeiten kann.',
    changeRepo: 'Ordner ändern',
    dictate: 'Diktieren',
    stopDictate: 'Stopp',
    transcribing: 'Transkribiere…',
    send: 'Senden',
    policySupervised: 'Vor Änderungen fragen',
    policyAuto: 'Automatisch im Branch',
    continuingSession: 'Aktive Sitzung fortsetzen',
    newBranch: 'Neuer Branch',
    openChat: 'Gespräch öffnen',
    activityTitle: 'Projektaktivität',
    otherProjectsActivity: 'Andere Projekte',
    statusQueued: 'In Warteschlange',
    statusRunning: 'Läuft',
    statusNeedsInput: 'Freigabe nötig',
    statusDone: 'Fertig',
    statusFailed: 'Fehlgeschlagen',
    statusSettled: 'Abgeschlossen',
    newProject: 'Neues Projekt',
    allProjects: 'Alle Projekte',
    openProject: 'Öffnen',
    projectNameLabel: 'Projektname',
    projectNamePlaceholder: 'z. B. Clone Studio, Website-Redesign…',
    projectGoalLabel: 'Ziel (optional)',
    projectGoalPlaceholder: 'Worum geht es in diesem Projekt?',
    projectProviderLabel: 'Anbieter',
    projectModelLabel: 'Modell',
    create: 'Erstellen',
    noReadyProvider: 'Noch kein Anbieter bereit. Richte zuerst einen in den Assistent-Einstellungen ein.',
  },

  artifacts: {
    title: 'Artefakte',
    lead:
      'Alles, was Clone Studio auf diesem Computer speichert: die Modelle, ' +
      'die Programme, die sie ausführen, Ihre Stimmen und Ihre Audios. ' +
      'Nichts wird anderswo gespeichert.',
    dataDir: 'App-Datenordner',
    total: 'Insgesamt auf dem Datenträger',
    totalNote:
      'Die Python-Umgebung und der Paket-Cache teilen sich Dateien, daher ' +
      'kann die Summe größer sein als der tatsächlich belegte Platz.',
    refresh: 'Aktualisieren',
    measuring: 'Speicherplatz wird ermittelt…',
    loadErrorTitle: 'Die Dateien konnten nicht aufgelistet werden',
    kinds: {
      model: 'Modelle',
      runtime: 'Laufzeitumgebungen',
      'user-data': 'Ihre Daten',
      cache: 'Caches',
    },
    names: {
      'omnivoice-model': 'OmniVoice (Modellgewichte)',
      'whisper-model': 'Whisper (Spracherkennung)',
      'parakeet-model': 'Parakeet (Spracherkennung)',
      'qwen3-asr-model': 'Qwen3-ASR (Spracherkennung)',
      'voxtral-model': 'Voxtral (Spracherkennung)',
      'nemotron-model': 'Nemotron (Spracherkennung)',
      'cohere-model': 'Cohere Transcribe (Spracherkennung)',
      'granite-model': 'IBM Granite Speech (Spracherkennung)',
      'canary-qwen-model': 'NVIDIA Canary-Qwen (Spracherkennung)',
      'vad-model': 'Silero VAD (Spracherkennung für freihändig)',
      'zonos3-mini-model': 'ZONOS3-Mini (Modellgewichte)',
      'chatterbox-model': 'Chatterbox (Modellgewichte)',
      'audiocpp-model': 'Voxtral TTS, Ming, Breeze (Modellgewichte)',
      'llm-model': 'Sprachmodelle des Assistenten',
      'cleaner-model': 'Modelle zur Audiobereinigung',
      'separator-model': 'Modelle zur Stimmtrennung',
      'diarize-model': 'Modell für überlappende Sprache',
      'owner-voice': "Ihr Stimmabdruck und die aufgenommenen Sätze",
      'speaker-model': "Sprechererkennungsmodell",
      'tts-models': 'Hinzugefügte Stimmmodelle (Kokoro, Chatterbox, Qwen3-TTS…)',
      'tts-envs': 'Python-Umgebungen der hinzugefügten Stimmmodelle',
      'python-env': 'Python-Umgebung (OmniVoice)',
      uv: 'uv (Python-Installer)',
      python: 'Python',
      'zonos3-mini-runtime': 'ZONOS3-Mini-Laufzeit',
      'chatterbox-runtime': 'Chatterbox-Laufzeit',
      'audiocpp-runtime': 'audio.cpp-Laufzeit',
      'llama-runtime': 'llama.cpp-Laufzeit (Assistent)',
      'yt-dlp': 'yt-dlp (Video-Download)',
      voices: 'Stimmprofile',
      generated: 'Erzeugte Audios',
      settings: 'Einstellungen',
      cache: 'Download- und Bibliotheks-Caches',
      recordings: 'Laufende Aufnahmen',
      downloads: 'Download-Speicher (Audio von Videos, isolierte Stimmen)',
      guides: 'Ihre Aufgabenanleitungen',
      languages: 'Ihre Sprachkorrekturen',
      catalogue: 'Ihre Einträge im Modellkatalog',
      stats: 'Dauer der Klone und Generierungen',
      'messaging-sites': 'Ihre Messaging-Dienste',
    },
    notInstalled: 'Nicht installiert',
    incomplete: (size: string) => `Unvollständig · ${size}`,
    empty: 'Leer',
    reveal: 'Im Ordner zeigen',
    copy: 'Pfad kopieren',
    copied: 'Pfad kopiert',
    copyFailed: 'Der Pfad konnte nicht kopiert werden.',
    revealErrorTitle: 'Dieses Element kann nicht angezeigt werden',
    /** The download memory's row: links remembered. */
    sources: (n: number) => `${n} ${n === 1 ? 'Link' : 'Links'} gemerkt`,
    build: (backend: string) => `Variante: ${backend}`,
    buildCpu: 'Variante: nur Prozessor',
    buildUntested: 'Auf dieser Art von Computer noch nicht ausprobiert.',
    overCap: 'Ein einzelnes Video ist größer als der eingestellte Platz: Es bleibt, bis es ersetzt wird.',
  },
  presence: {
    states: {
      idle: 'wartet',
      paused: 'Zuhören pausiert',
      sleeping: 'schläft, hört nur auf seinen Namen',
      armed: 'wartet auf Ihre Stimme',
      loading: 'startet',
      listening: 'hört Sie',
      working: 'bearbeitet Ihre Anfrage',
      speaking: 'spricht',
    },
    styleLabel: 'Darstellung',
    styles: {
      ring: 'Ring',
      bars: 'Balken',
      wave: 'Welle',
      orb: 'Kugel',
      prism: 'Prisma',
    },
  },
  /** The stage inside the Assistant's Conversation tab, and its settings. */
  stagePanel: {
    frameTitle: 'Der Assistent',
    presenceTitle: 'Die Sprachanimation des Assistenten',
    starting: 'Der Assistent startet…',
    offTitle: 'Die Bühne ist aus',
    offBody: 'Der Assistent zeigt sich auf der Bühne, einer Seite, die die App auf diesem Computer bereitstellt. Sie ist in den Einstellungen ausgeschaltet.',
    failedTitle: 'Die Bühne konnte nicht starten',
    /** `reason` comes from the app, in English. */
    failedBody: (reason: string) => `Die Seite des Assistenten konnte nicht bereitgestellt werden: ${reason}`,
    retry: 'Erneut versuchen',
    openSettings: 'Einstellungen öffnen',
    section: 'Bühne',
    enabled: 'Bühne des Assistenten anzeigen',
    enabledHelp: 'Die Seite des Assistenten, nur auf diesem Computer bereitgestellt: der Tab Unterhaltung oder ein Browserfenster.',
    surface: 'Bühne anzeigen',
    surfaceHelp: 'Wohin „zeig dich“ den Assistenten bringt.',
    surfaces: {
      app: 'In diesem Fenster',
      browser: 'In einem Browserfenster',
    },
    port: 'Port der Bühne',
    token: 'Token der Bühne',
    tokenGenerated: 'Von der App erzeugt und nur der Seite der Bühne gegeben.',
    captions: 'Das Gespräch als Text zeigen',
    captionsHelp: 'Live-Untertitel auf der Bühne: was Sie sagen und was der Assistent antwortet. Aus, wird kein Text gezeigt, außer Sie bitten darum („zeig den Text“).',
    showIgnored: 'Anzeigen, warum ein Satz ignoriert wird',
    showIgnoredHelp: 'Wenn der Assistent etwas hört und nicht darauf reagiert (nicht Ihre Stimme, zu kurz, seine eigene Stimme, Ruhemodus…), sagt eine kurze Zeile für einige Sekunden, warum. Nie, was gesagt wurde.',
    ignoredDetail: 'Wert und Regel hinzufügen (Feinabstimmung)',
    ignoredDetailHelp: 'Zum Einstellen des Stimmfilters: Die Zeile nennt auch den Stimmwert und die angewandte Regel.',
    /** The line shown when something heard is ignored (`onIgnored`), by reason. */
    ignoredReasons: {
      'not-recognised': 'Stimme nicht erkannt: zu kurz, um sicher zu sein, dass Sie es sind',
      'other-voice': 'Das war nicht Ihre Stimme',
      'own-voice': 'Das war meine eigene Stimme',
      'clip-echo': 'Das war der Ton des Ausschnitts',
      'no-words': 'Ich habe keine Wörter verstanden',
      asleep: (n: string) => `Ruhemodus: sagen Sie „${n}“, um mich zu wecken`,
      /** Without a name (the user has not given one yet). */
      hintUnnamed: 'sagen Sie einen längeren Satz',
      asleepUnnamed: 'Ruhemodus: drücken Sie „Aufwecken“, um mich zu wecken',
      blocked: 'Ich bin blockiert: siehe Erklärung',
      busy: 'Ich war beschäftigt: fragen Sie noch einmal',
      'not-handled': 'Ich habe Sie gehört, aber nichts damit gemacht: sagen Sie es noch einmal',
    },
  },

  /** A web page shown in place of the assistant view (`PageView` in api.ts). */
  pageView: {
    region: 'Webseite',
    secure: 'Sichere Verbindung',
    notSecure: 'Nicht sicher',
    /** Followed by the host's punycode (`xn--…`) form. */
    idn: 'Internationaler Name. Seine Form im Netz, die ähnlich aussehende Namen unterscheidet:',
    back: 'Zurück',
    forward: 'Vorwärts',
    reload: 'Neu laden',
    openInBrowser: 'In meinem Browser öffnen',
    close: 'Seite schließen',
    closeTitle: 'Zurück zum Assistenten (Esc)',
    keepSession: 'Angemeldet bleiben',
    forgetSession: 'Sitzung dieser Website vergessen',
    keepSessionHelp: (host: string) => 'Clone Studio behält die Sitzung von ' + host + ' auf diesem Computer (Cookies und Website-Daten, nur für diese Website). Wer diese Mac-Sitzung nutzt, kann sie dann angemeldet öffnen.',
    sessionKept: 'Sitzung für diese Website behalten. Klicken, um sie zu vergessen.',
    sidePanel: 'Assistent',
    collapsePanel: 'Assistentenbereich einklappen',
    expandPanel: 'Assistentenbereich ausklappen',
    resizePanel: 'Breite des Assistentenbereichs (mit Pfeiltasten ändern)',
    backToStep: 'Zurück zum Schritt',
    stepWaiting: 'Ein Schritt des Assistenten wartet auf Sie.',
    loading: 'Wird geladen…',
    hidden: 'Die Seite ist ausgeblendet, solange ein Fenster darüber geöffnet ist.',
    unsupported: 'Die Seite selbst wird nur in der App Clone Studio angezeigt.',
    blocked: {
      private: (host: string) => `Blockiert: ${host} liegt auf diesem Computer oder im lokalen Netzwerk.`,
      scheme: 'Blockiert: Diese Art von Link öffnet sich hier nicht.',
      credentials: 'Blockiert: Adressen mit Passwort werden nicht geöffnet.',
      unresolved: (host: string) => `Blockiert: Die Adresse von ${host} konnte nicht geprüft werden.`,
      invalid: 'Blockiert: keine Webadresse.',
    },
    download: 'Datei gespeichert.',
    downloadFailed: 'Die Datei konnte nicht gespeichert werden.',
    popup: 'Die Seite wollte ein neues Fenster: Es öffnet sich hier.',
    dismiss: 'Schließen',
    /** The host, when a notice has none. */
    someSite: 'diese Website',
    tabs: 'Geöffnete Seiten',
    /** The strip's first tab, always there: the assistant's own view. */
    assistantTab: 'Assistent',
    /** The badge of a tab a task holds. */
    tabTask: {watching: 'Beobachtet', autoReplying: 'Antwortet selbst', outreach: 'Sendet'},
    closeTab: (host: string) => `${host} schließen`,
    /** `task`: the badge's text. */
    closeTaskTab: (host: string, task: string) => `${host} schließen: beendet „${task}“`,
  },

  settingsUi: {
    groups: {
      assistant: 'Assistent',
      voice: 'Stimme und Audio',
      models: 'Modelle',
      privacy: 'Datenschutz und Web',
      connections: 'Verbindungen',
      advanced: 'Erweitert',
    },
    advanced: 'Erweiterte Optionen',
    search: 'Einstellungen suchen',
    details: 'Mehr erfahren',
    searchResults: 'Suchergebnisse',
    noResults: 'Keine passenden Einstellungen',
    voiceHint: 'Sagen Sie: „Zeig mir die Einstellungen“ oder „Zeig mir die Optionen“',

    sections: {
      conversation: 'Name und Sprache',
      presence: 'Sprachansicht',
      models: 'Modelle',
      audio: 'Audiogeräte',
    },
    localModel: 'Lokales Modell',
    name: 'Name',
    nameHelp: 'So nennen Sie den Assistenten; er hat keinen Namen, bis Sie ihm einen geben. Sagen Sie seinen Namen und „Pause“, um ihn schlafen zu legen, und seinen Namen allein oder mit „wach auf“, um ihn zu wecken.',
    spellings: 'Andere Schreibweisen des Namens',
    spellingsHelp: 'Wenn die Spracherkennung den Namen anders schreibt, fügen Sie diese Schreibweise hier hinzu.',
    acknowledgements: 'Beim Einschlafen und Aufwachen Bescheid sagen',
    greeting: 'Beim Start Hallo sagen',
    greetingHelp: 'Beim Start von Clone Studio lädt der Assistent seine Stimme und sagt eine Begrüßung, damit seine erste Antwort schneller kommt.',
    interpreter: 'Anfragen mit einem schnellen KI-Modell verstehen',
    interpreterHelp: 'Jede Anfrage wird zuerst von einem kleinen, schnellen Modell gelesen (Haiku von Claude Code, über Ihr Abonnement), das wählt, was Clone Studio tun soll; die App prüft es und handelt. Aus: Anfragen werden wie bisher gelesen.',
    atLaunchHelp: 'Das Mikrofon öffnet sich beim Start von Clone Studio, sobald der Assistent eingerichtet ist.',
    otherSoundsHelp: 'Über Lautsprecher wird, was andere Programme abspielen (ein Video, eine Sprachnachricht), wie die Stimme des Assistenten aus dem Mikrofon entfernt, damit es nicht für Ihre Sprache gehalten wird. Nur unter Windows.',
    sttModel: 'Spracherkennungsmodell',
    defaultVoiceModel: 'Stimmmodell für neue Stimmen',
    notInstalled: 'Nicht installiert.',
    notApplicable: 'Dieses Modell hat diese Einstellung nicht.',
    regenerateOnly: 'Es kann nur ersetzt werden.',
    localApiConfirm: 'Agenten auf diesem Computer können dann mit Ihren Stimmen sprechen, Audio transkribieren und Sie bitten, Stimmen zu klonen.',
    save: 'Speichern',
    add: 'Hinzufügen',
    remove: 'Entfernen',
    confirmTitle: 'Sind Sie sicher?',
    confirm: 'Fortfahren',
    notNow: (reason: string) => `Derzeit nicht verfügbar: ${reason}`,
    reasons: {
      'no-voice': 'Noch keine Stimme spricht diese Sprache.',
      'main-language': 'Die Hauptstimme spricht diese Sprache.',
      'automatic': 'Von der App mit der Stimme des Assistenten erstellt; nichts einzustellen.',
      'page-bar': 'Pro Website mit „Angemeldet bleiben“ in der Leiste der Seite gewählt.',
      'guides-files': 'Als Dateien im Ordner der Anleitungen bearbeitet; Änderungen gelten ab der nächsten Anfrage.',
      'language-files': 'Als Dateien im Sprachordner korrigiert; Änderungen gelten nach wenigen Sekunden.',
      'recorded-by-voice': 'Nehmen Sie ihn mit „Meine Stimme aufnehmen“ auf.',
      'state': 'Das ist der aktuelle Zustand des Filters.',
      'record-first': 'Nehmen Sie zuerst Ihre Stimme auf.',
      'no-print': 'Es gibt keinen Stimmabdruck.',
    },
    userOnly: 'Nur Sie können das ändern, der Assistent nicht.',
    changeFailed: 'Die Änderung wurde nicht vorgenommen.',
    loadError: 'Die Einstellungen konnten nicht gelesen werden.',
    privacyAgreed: 'Sie haben dem Senden dieser Daten zugestimmt.',
    showDetails: 'Einstellungen anzeigen',
    retry: 'Erneut versuchen',
    blocked: (reason: string) => `Der Assistent kann nicht antworten: ${reason}`,
    railAsleep: 'Freisprechen: schläft, hört nur auf seinen Namen',
    agentSettings: 'Ihre Einstellungen lesen und die zu Stimme und Darstellung ändern: nie Schlüssel, Dienste, Datenschutz, Geräte oder Modelle.',
  },
  developer: {
    title: "Entwicklermodus",
    help: "Die Auswahl öffnet einen eigenen Branch im selben Ordner. Der Assistent und dein Editor teilen sich die Dateien und alle lokalen Änderungen. Gelesener Quellcode kann an Codex gesendet werden.",
    choose: "Clone-Studio-Repository wählen",
    close: "Entwicklermodus beenden",
    launch: "Testversion bauen und starten",
    building: "Wird kompiliert…",
    launched: "Testversion gestartet.",
    runHelp: "Der Code dieses Repositorys läuft auf deinem Computer mit einem eigenen Datenordner.",
  },
  /** "My voice": the owner's name, voice print and voice filter (Assistant settings). */
  owner: {
    section: "Meine Stimme",
    filterSection: "Stimmfilter",
    filterOff: "Stimmfilter ausschalten",
    name: "Ihr Vorname",
    nameHelp: "Der Assistent spricht Sie damit an.",
    voicePrint: "Stimmabdruck",
    recorded: "Aufgenommen",
    notRecorded: "Nicht aufgenommen",
    assistantPrint: "Stimmabdruck des Assistenten",
    assistantPrintNames: {recorded: "Aufgenommen", pending: "Ausstehend", unavailable: "Nicht verfügbar"},
    assistantPrintOn: (date: string) => `Aufgenommen am ${date}. Der Assistent kennt seine eigene Stimme und hält sein Echo nicht für Ihre.`,
    printOn: (date: string, model: string) => `Aufgenommen am ${date}, Modell ${model}.`,
    printWaiting: (date: string) => `Aufgenommen am ${date}; wartet auf das Sprechererkennungsmodell.`,
    printKept: (date: string, model: string) => `Aufgenommen am ${date}, Modell ${model}: aufbewahrt, wieder verwendet, sobald der Filter eingeschaltet ist.`,
    voiceGate: "Nur auf meine Stimme hören",
    voiceGateHelp: "Der Assistent hört dann nur auf Ihre Stimme: Sätze anderer werden ignoriert, auch wenn sie ihn unterbrechen wollen. Es ist ein Filter, kein Schloss: eine Aufnahme Ihrer Stimme käme durch, manchmal auch eine sehr ähnliche Stimme. Ihr Stimmabdruck bleibt auf diesem Computer, wird nie an einen Assistenten oder Dienst gesendet, und kein Werkzeug kann ihn lesen.",
    gateState: "Stimmfilter",
    gateHelp: {
      on: "Ein: nur Ihre Stimme erreicht den Assistenten; andere Stimmen werden ignoriert.",
      'off-disabled': "Aus: Sie haben ihn ausgeschaltet.",
      'off-no-profile': "Aus: nehmen Sie zuerst Ihre Stimme auf.",
      'off-no-model': "Aus: Ihre Stimme ist aufgenommen; der Filter schaltet sich ein, sobald das Sprechererkennungsmodell installiert ist.",
      'off-needs-reenrolment': "Aus: das Erkennungsmodell hat sich geändert; nehmen Sie Ihre Stimme erneut auf.",
      'off-assistant-voice-is-yours': "Aus: der Assistent spricht mit einem Klon Ihrer eigenen Stimme und könnte sein Echo nicht von Ihnen unterscheiden. Wählen Sie eine andere Assistentenstimme, um den Filter zurückzubekommen.",
      'off-enrolling': "Aus, während Ihre Stimme aufgenommen wird.",
    },
    gateNames: {
      on: "Ein",
      'off-disabled': "Aus",
      'off-no-profile': "Aus: kein Stimmabdruck",
      'off-no-model': "Aus: wartet auf das Modell",
      'off-needs-reenrolment': "Aus: Stimme neu aufnehmen",
      'off-assistant-voice-is-yours': "Aus: die Assistentenstimme ist Ihre",
      'off-enrolling': "Aus während der Aufnahme",
    },
    strictness: "Strenge",
    strictnessHelp: "Locker lässt im Lärm mehr Ihrer Sätze durch; streng lehnt eine ähnliche Stimme öfter ab.",
    strictnessNames: {lenient: "Locker", balanced: "Ausgewogen", strict: "Streng"},
    recordVoice: "Meine Stimme aufnehmen",
    recordHelp: "Etwa 30 Sekunden kurze Sätze zum Vorlesen, auf der Bühne des Assistenten.",
    deleteVoicePrint: "Meinen Stimmabdruck löschen",
    replay: "Ersteinrichtung wiederholen",
    replayHelp: "Zeigt die Schritte des ersten Starts erneut: Sprache der Oberfläche, die Modelle (bereits installierte werden nicht erneut geladen), den Audiotest, die Wahl der KI, Ihren Namen, die Stimme des Assistenten und die Stimmaufnahme. Modelle, Stimmen und Einstellungen bleiben. Um eine echte Installation von Grund auf zu testen, ohne Ihre Daten anzufassen, starten Sie die App mit --first-run.",
    replayConfirm: "Die Schritte des ersten Starts werden erneut gezeigt, beginnend mit dem Installationsbildschirm. Nichts wird gelöscht: Modelle, Stimmen und Einstellungen bleiben. Wiederholen?",
  },
  storage: {
    section: "Modellordner",
    folder: "Modellordner",
    folderHelp: "Wo die heruntergeladenen Modelle, die Python-Umgebungen, die Laufzeiten und die Caches liegen: Sie belegen mehrere Gigabyte. Leer: im Datenordner der App. Ein anderer Ordner (ein leerer, zum Beispiel auf einem anderen Laufwerk) gilt ab dem nächsten Start von Clone Studio: Sie werden dorthin verschoben, und die App erreicht sie wie bisher über ihren Datenordner. Ihre Stimmen, Aufnahmen und Einstellungen bleiben im Datenordner.",
    location: "Wo sie jetzt liegen",
    inDataFolder: (p: string) => `Im Datenordner der App: ${p}.`,
    inModelsFolder: (p: string) => `In Ihrem Modellordner: ${p}.`,
    inSharedFolder: (p: string) => `Im Ordner, den alle Konten dieses Computers teilen: ${p}.`,
    installedIn: (p: string) => `Installiert in ${p}`,
    free: (gb: string) => `${gb} GB frei auf diesem Laufwerk.`,
    moved: (mb: string) => `Bei diesem Start verschoben: ${mb} MB.`,
    refused: (why: string) => `Bei diesem Start nicht verschoben: ${why}.`,
    pending: "Eine Änderung wartet auf den nächsten Start.",
    restart: "Clone Studio neu starten, um sie jetzt zu verschieben",
    restartTitle: "Neu starten, um die Modelle zu verschieben?",
    restartBody: "Clone Studio schließt sich und öffnet sich erneut; beim Start werden die Modelle, Python-Umgebungen und Laufzeiten in den gewählten Ordner verschoben. Ein Verschieben auf ein anderes Laufwerk kann mehrere Minuten dauern.",
    restartConfirm: "Jetzt neu starten",
    firstRun: "Nicht im Erststartmodus: Die Testdaten behalten ihre Modelle im eigenen Ordner.",
    lowSpace: (free: string, need: string) => `Nur ${free} frei auf diesem Laufwerk für etwa ${need} Download. Sie können die Modelle in einem leeren Ordner auf einem anderen Laufwerk ablegen.`,
    placeholder: "Ordner, zum Beispiel D:\\Modelle",
    use: "Diesen Ordner verwenden",
    willRestart: "Clone Studio startet neu, um ihn zu verwenden; danach können Sie installieren.",
  },
  webAccess: {
    privacySection: 'An KI-Modelle gesendete Namen',
    privacyNames: 'Namen, die die KI-Modelle lesen',
    privacyNamesHelp: 'Die Namen, die Clone Studio kennt (deine Stimmen, die geöffneten Unterhaltungen, die Kontakte einer Datei, dein Vorname), erreichen KI-Modelle als Pseudonyme (P1, D1); die App setzt die echten Namen wieder in das ein, was angezeigt und gesprochen wird. Echte Namen für das lokale Modell: Sie gehen nur an das Modell auf diesem Computer; Claude, ChatGPT, Gemini, ein eigener Endpunkt und die CLI-Agenten erhalten weiterhin Pseudonyme. Namen, die die App nicht kennt (in einer Nachricht oder Seite), werden nicht ersetzt.',
    privacyLevels: {strict: 'Nur Pseudonyme', 'local-model': 'Echte Namen für das lokale Modell'},
    section: 'Webzugriff',
    web: 'Den Assistenten im Web suchen lassen',
    webHelp: 'Wenn eine Frage aktuelle Informationen braucht, sucht der Assistent im Web und liest Seiten, dann antwortet er kurz; fragen Sie nach den Quellen, um sie zu sehen. Was diesen Computer verlässt: die Suchanfragen und die Adressen der gelesenen Seiten (nie Ihr Audio, Ihre Stimmen oder Schlüssel). Mit Claude oder ChatGPT (API) läuft die Suche auf den Servern von Anthropic oder OpenAI und wird von ihnen pro Suche abgerechnet; mit Claude Code oder Codex läuft sie über Ihr Abonnement; mit dem lokalen Modell sucht die App selbst (Wikipedia oder der Dienst unten) und lädt die Seiten von diesem Computer. Seiten werden als Information gelesen, nie als Anweisung.',
    searchUrl: 'Suchdienst für das lokale Modell (SearXNG)',
    searchUrlHelp: 'Das lokale Modell und ein eigener Endpunkt haben keine eigene Websuche: ohne Adresse hier durchsuchen sie nur Wikipedia (und können jede öffentliche Seite lesen). Geben Sie eine SearXNG-Instanz an, die Sie betreiben oder der Sie vertrauen (ihr JSON-Format muss aktiviert sein), um das ganze Web zu durchsuchen. Ihre Suchanfragen werden an sie gesendet.',
    downloads: 'Download-Speicher',
    downloadsMax: 'Platz für heruntergeladene Videos',
    downloadsMaxHelp: 'Das Audio der Videos, die Sie angeben, und die daraus isolierten Stimmen werden aufbewahrt, damit derselbe Link nicht erneut heruntergeladen oder verarbeitet wird: Die App fragt, ob sie es wiederverwenden soll. Über dieser Größe werden die am längsten nicht genutzten Videos gelöscht. In Ihren Ordnern gespeicherte Dateien werden gemerkt, aber hier nie gelöscht.',
    downloadsClear: 'Download-Speicher leeren',
    hfSection: 'Hugging Face',
    hfToken: 'Hugging-Face-Token',
    hfTokenHelp: 'Manche Modelldateien sind auf Hugging Face geschützt: Ihre Autoren verlangen, dass Sie zuerst ihre Bedingungen mit Ihrem Hugging-Face-Konto akzeptieren (Klonen mit Pocket TTS). Akzeptieren Sie sie auf der Modellseite, erstellen Sie ein Lese-Token in Ihren Hugging-Face-Einstellungen und fügen Sie es hier ein. In der Einstellungsdatei gespeichert, nur für Sie lesbar; nur an huggingface.co gesendet, nie an den Assistenten.',
    hfImport: 'Das vom Hugging-Face-CLI auf diesem Computer gespeicherte Token verwenden',
    hfImportHelp: 'Liest die Token-Datei des Hugging-Face-Befehlszeilenwerkzeugs (hf auth login) einmal, jetzt, und speichert es hier. Sonst nie gelesen.',
    voiceFollows: 'Stimme für eine andere Sprache',
    voiceFollowsAsk: 'Einmal pro Sprache fragen',
    voiceFollowsAlways: 'Die Stimme dieser Sprache verwenden',
    voiceFollowsNever: 'Immer die Hauptstimme',
    voiceFor: (lang: string) => 'Stimme für ' + lang + '',
    voiceForMain: 'Hauptstimme behalten',
    voiceForAuto: 'Fragen (automatisch)',
    voicesPerLanguage: 'Stimmen pro Sprache',
    voiceForGone: 'Stimme nicht mehr verfügbar',
    voiceForOffersDefault: 'schlägt eine fertige Stimme vor',
    voicesNone: (n: number) => n === 1 ? 'Eine Sprache hat noch keine Stimme: Klonen oder fügen Sie eine Stimme in dieser Sprache hinzu, um sie hier zu wählen.' : `${n} Sprachen haben noch keine Stimme: Klonen oder fügen Sie eine Stimme in einer davon hinzu, um sie hier zu wählen.`,
    voicesNoneTip: (names: string) => `Noch keine Stimme: ${names}`,
    voiceFollowsHelp: 'Ist eine Antwort in einer anderen Sprache als die der Hauptstimme, fragt Clone Studio einmal, ob sie mit einer Stimme dieser Sprache gesprochen werden soll (oder tut es immer oder nie). Die Hauptstimme bleibt Ihre Wahl und kehrt mit ihrer Sprache zurück.',
    webSessions: 'Websites, auf denen Sie angemeldet bleiben',
    webSessionsForget: 'Alle Website-Sitzungen vergessen',
    webSessionsForgetTitle: 'Alle Website-Sitzungen vergessen?',
    webSessionsForgetBody: 'Jede behaltene Website-Sitzung wird von diesem Computer gelöscht (Cookies, Website-Daten und ihr Schlüssel): Sie melden sich auf diesen Websites erneut an.',
    webSessionsForgetConfirm: 'Vergessen',
    webSessionsHelp: 'Standardmäßig aus: Jede Website öffnet sich privat und vergisst Sie beim Schließen. Für eine Website Ihrer Wahl („Angemeldet bleiben“ in der Leiste der Seite) behält Clone Studio die Sitzung auf diesem Computer: Cookies und Website-Daten in einem eigenen Speicher, den keine andere Website und nicht die App sieht, und ihren Schlüssel im Datenordner der App. Wer diese Mac-Sitzung und Clone Studio nutzt, kann die Website dann angemeldet öffnen. Vergessen Sie eine in der Leiste dieser Website oder alle hier.',
    downloadsClearTitle: 'Download-Speicher leeren?',
    downloadsClearBody: 'Das heruntergeladene Audio der Videos und ihre isolierten Stimmen werden gelöscht, die Erinnerung an Web-Downloads wird vergessen. In Ihren Ordnern gespeicherte Dateien und bereits geklonte Stimmen bleiben.',
    downloadsClearConfirm: 'Leeren',
    guides: 'Aufgabenanleitungen',
    guidesList: 'Ihre Aufgabenanleitungen',
    guidesListHelp: 'Textdateien im Ordner der Anleitungen, die dem Assistenten sagen, wie er eine Aufgabe auf einer Website erledigt (zum Beispiel eine Sprachnachricht auf WhatsApp Web); Sie können sie ohne Neubau der App bearbeiten, die README erklärt das Format. Eine Anleitung wird nur verwendet, wenn die angezeigte Seite oder Ihre Worte zu ihr passen. Anleitungen lenken nur den Assistenten: Einwilligung, Bestätigungen und die übrigen Sicherheitsregeln der App gelten weiter.',
    guidesOpenFolder: 'Ordner der Anleitungen öffnen',
    languages: 'Sprachen',
    languagesList: 'Sprachen',
    languagesListHelp: 'Was die App in jeder Sprache anzeigt, sagt und erkennt: von Menschen geprüft oder von einem Programm geschrieben, und wie viel der Texte und Wörter jede Sprache hat (für den Rest wird Englisch verwendet). Korrigieren Sie ein Wort oder einen Text ohne Neukompilieren: Eine Datei im Sprachordner ersetzt die mitgelieferte, Schlüssel für Schlüssel (die README erklärt das Format). Die Anweisungen des Assistenten und die Sicherheitsregeln werden dort nie gelesen.',
    languagesOpenFolder: 'Sprachordner öffnen',
  },
  channels: {
    telegramSection: "Telegram-Bot",
    telegramEnabled: "Telegram-Bot für Entwicklungsaufgaben aktivieren",
    telegramEnabledHelp: "Nutzt ausgehendes HTTPS-Long-Polling (kein offener eingehender Port), um Aufgabenberichte zu senden und Antworten oder Sprachnachrichten Ihres festgelegten Telegram-Kontos zu empfangen.",
    telegramBotToken: "Telegram-Bot-Token",
    telegramBotTokenHelp: "Token von BotFather. Wird nur für Sie lesbar in der Einstellungsdatei gespeichert; niemals protokolliert oder an Modelle gesendet.",
    telegramAllowedUserId: "Zugelassene Telegram-Benutzer-ID",
    telegramAllowedUserIdHelp: "Nur Nachrichten und Freigaben dieser numerischen Telegram-Benutzer-ID werden akzeptiert; alle anderen Absender werden ignoriert.",
    telegramChatId: "Telegram-Chat-ID",
    telegramChatIdHelp: "Ziel-Chat- oder private Gruppen-ID in Telegram für Aufgabenberichte und Freigabeanfragen.",
    telegramTest: "Testnachricht senden",
    telegramTestHelp: "Sendet eine Bestätigungsnachricht an den konfigurierten Telegram-Chat.",
    voiceSummaries: "Gesprochene Ogg/Opus-Zusammenfassungen anhängen",
    voiceSummariesHelp: "Erzeugt eine kurze Sprachzusammenfassung mit Ihrer Assistentenstimme und hängt sie als Ogg/Opus-Clip an Telegram- und Discord-Benachrichtigungen an.",
    discordSection: "Discord-Bot",
    discordEnabled: "Discord-Bot für Entwicklungsaufgaben aktivieren",
    discordEnabledHelp: "Verbindet sich ausgehend mit dem Discord Gateway WebSocket (kein offener eingehender Port), erstellt pro Aufgabe einen Thread und akzeptiert Antworten Ihrer festgelegten Discord-Benutzer-ID.",
    discordBotToken: "Discord-Bot-Token",
    discordBotTokenHelp: "Discord-Bot-Token aus dem Discord Developer Portal. Nur für Sie lesbar gespeichert; niemals protokolliert oder an Modelle gesendet.",
    discordAllowedUserId: "Zugelassene Discord-Benutzer-ID",
    discordAllowedUserIdHelp: "Nur Nachrichten und Button-Klicks dieser Discord-Benutzer-ID werden akzeptiert; alle anderen Absender werden ignoriert.",
    discordChannelId: "Discord-Kanal-ID",
    discordChannelIdHelp: "Ziel-Kanal-ID in Discord für Threads und Berichte zu Entwicklungsaufgaben.",
    discordTest: "Testnachricht senden",
    discordTestHelp: "Sendet eine Bestätigungsnachricht an den konfigurierten Discord-Kanal.",
    missingConfig: "Speichern Sie zuerst das Bot-Token und die Ziel-ID.",
  },
};
