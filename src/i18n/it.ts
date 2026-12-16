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

export const it: Strings = {
  runtimes: {
    title: 'Comune',
    hint: 'I motori in cui girano i modelli, condivisi da più modelli: quale esegue quale modello, la sua versione e build, e quando viene scaricato.',
    zonosTag: 'ZONOS nativo',
    tagTitle: (name) => `Gira in ${name}`,
    processor: 'Processore',
    state: {
      'in-app': 'Parte dell’app',
      bundled: 'Incluso nell’app',
      installed: 'Installato',
      installing: 'Download in corso',
      'to-download': 'Da scaricare',
      'with-model': 'Con il suo modello',
      failed: 'Non riuscito',
      unavailable: 'Non disponibile qui',
    },
    delivery: {
      'in-app': 'Parte dell’app: niente da scaricare.',
      bundled: 'Incluso nell’app, installato con il suo modello.',
      'at-launch': 'Scaricato in background all’avvio dell’app, qualunque modello di voce si scelga.',
      'with-model': 'Scaricato con il primo modello che ne ha bisogno.',
    },
    runs: (models) => `Esegue ${models}.`,
    speechToText: 'Esegue il riconoscimento vocale, tutti i modelli.',
    assistant: 'Esegue il modello locale dell’assistente.',
    inSize: 'Compreso nella dimensione di ogni modello',
    untested: 'Fissato, non ancora eseguito su questo tipo di computer.',
    untestedShort: 'non provato qui',
    forChoice: 'Usato dalla sua scelta',
    buildLabel: 'Build',
    setting: 'Build di audio.cpp',
    auto: (build) => `Automatico (consigliato: ${build})`,
    cpuOption: (build) => `Solo processore (${build})`,
    unsuited: 'Questo computer non soddisfa i requisiti: probabilmente fallirà, poi girerà sul processore.',
    unsuitedShort: 'errore probabile',
    refused: (backend) => `${backend} non è riuscito su questo computer: gira sul processore.`,
    refusedBefore: (backend) => `${backend} non è già riuscito su questo computer: girerebbe sul processore.`,
    choiceUnknown: 'La build scelta prima non esiste su questo computer: si usa quella automatica.',
    changeError: 'Impossibile cambiare build',
    failedRetry: 'Nuovo tentativo al prossimo avvio e con il primo modello che ne ha bisogno.',
    progress: (done, total) => `${done} di ${total}`,
    dependencyTitle: (name) => `Installato con questo modello, prima di esso: ${name}`,
  },

  app: {
    name: 'Clone Studio',
    loading: 'Caricamento…',
    loadErrorTitle: 'Impossibile avviare Clone Studio',
    retry: 'Riprova',
    firstRunBanner: "Modalità primo avvio (dati di prova)",
    firstRunHint: "L’app funziona come una nuova installazione, in una cartella di prova; i suoi dati reali non vengono usati.",
  },

  uiLanguage: {
    section: 'Interfaccia',
    label: 'Lingua dell’interfaccia',
    help: 'La lingua di menu, pulsanti e messaggi di questa finestra. La lingua dell’assistente e quella di ogni voce si scelgono a parte.',
    auto: (name) => `Come il sistema (${name})`,
    settingsTitle: 'Impostazioni',
    overridden: (name) =>
      `${name} per questa sessione: Clone Studio è stato avviato con una lingua imposta (--lang o CLONE_STUDIO_LANG). La scelta qui sotto varrà dal prossimo avvio senza di essa.`,
    firstRun: 'Lingua',
    applying: 'Cambio della lingua…',
  },

  languageNames: {
    fr: 'Francese',
    en: 'Inglese',
    de: 'Tedesco',
    es: 'Spagnolo',
    it: 'Italiano',
    pt: 'Portoghese',
    nl: 'Olandese',
  },

  steps: {
    label: 'Avanzamento della configurazione',
    setup: 'Installazione',
    audio: 'Audio',
    assistant: 'Assistente',
    stepOf: (n, total) => `Passaggio ${n} di ${total}`,
  },

  common: {
    back: 'Indietro',
    continue: 'Continua',
    cancel: 'Annulla',
    close: 'Chiudi',
    retry: 'Riprova',
    save: 'Salva',
    ok: 'OK',
    errorTitle: 'Si è verificato un problema',
  },

  nav: {
    label: 'Navigazione principale',
    voices: 'Voci',
    generate: 'Genera',
    models: 'Modelli',
    assistant: 'Assistente',
    projects: 'Progetti',
    pendingRequests: (n) =>
      n === 1 ? '1 richiesta di clonazione in attesa' : `${n} richieste di clonazione in attesa`,
    artifacts: 'Artefatti',
    /** The categories of Models, entries under it. */
    modelsTts: 'Sintesi vocale',
    modelsStt: 'Riconoscimento vocale',
    modelsBrain: 'Intelligenza',
    modelsCleaning: 'Pulizia audio',
    modelsVoiceDetection: 'Rilevamento della voce',
    audioSettings: 'Impostazioni audio',
    handsFreeOn: 'Mani libere: il microfono è aperto',
    handsFreePaused: 'Mani libere in pausa',
    busyTitle: 'Un attimo, per favore',
    busy: {
      recording:
        'C’è una registrazione in corso. Fermala prima di lasciare questa pagina.',
      importing:
        'È in corso l’importazione dell’audio dal video. Attendi che ' +
        'finisca o annullala prima di lasciare questa pagina.',
      transcribing: 'Il riconoscimento vocale è in corso. Finirà tra un attimo.',
      cloning:
        'Si sta creando una voce. Potrai lasciare questa pagina quando sarà pronta.',
      generating:
        'Si sta generando un audio. Potrai lasciare questa pagina quando sarà pronto.',
      answering:
        'L’assistente sta rispondendo. Attendi che finisca, oppure premi ' +
        'Ferma prima di lasciare questa pagina.',
    },
  },

  setup: {
    title: 'Prepara Clone Studio',
    sections: {
      hearing: {title: 'Riconoscimento vocale'},
      speaking: {title: 'Sintesi vocale'},
      recognition: {title: 'Riconoscimento della tua voce'},
      tools: {title: 'Strumenti audio'},
    },
    audio: 'Audio',
    video: 'Video',
    comingSoon: 'Prossimamente',
    optional: 'Facoltativo',
    stepNames: {
      'voice-model': 'Modello vocale',
      'whisper-model': 'Modello di riconoscimento vocale Whisper',
      'speaker-model': 'Modello di riconoscimento del parlante',
      'diarizer-model': 'Modello di separazione dei parlanti',
    },
    totalTitle: 'Totale da scaricare',
    status: {
      pending: 'In attesa',
      running: 'In corso',
      done: 'Pronto',
      error: 'Non riuscito',
    },
    alreadyInstalled: 'Già installato',
    forceDownload: 'Scarica di nuovo i modelli',
    forceDownloadTitle: 'Ignora i modelli già scaricati su questo computer e scaricali di nuovo da Internet',
    start: 'Scarica e installa',
    cancel: 'Annulla',
    cancelling: 'Annullamento…',
    cancelled:
      'Installazione annullata. I download riprenderanno da dove si sono ' +
      'interrotti.',
    retry: 'Riprova',
    retryHint: 'I download riprendono da dove si sono interrotti.',
    allDone: 'È tutto installato.',
    continue: 'Continua',
    bytes: (done, total) => `${done} di ${total}`,
    licence: (spdx) => `Licenza ${spdx}`,
    licenceTitle: 'Apri la pagina della licenza nel browser',
    codeLicence: (spdx) => `Codice: ${spdx}`,
    speakerLater: 'Facoltativo: tutto il resto funziona senza. Potrai installarlo più tardi da Modelli.',
    diarizerWhat: 'separa le voci che si sovrappongono',
    diarizerLater: 'Facoltativo: tutto il resto funziona senza. L’isolamento delle voci lo riproporrà se serve.',
    installInstead: (name, size) => `Installa invece ${name} (${size})`,
    fallbackHint: (model, other) =>
      `Non è stato possibile installare ${model} su questo computer. Puoi installare invece ${other}: ha voci pronte, e ${model} si potrà aggiungere più tardi da Modelli.`,
    /** The speech-to-text choice (a machine with none installed). */
    sttHint: 'Trascrive ciò che dici. I tre modelli proposti sono quelli indicati per la tua lingua; potrai sceglierne un altro più tardi in Modelli.',
    sttOthers: 'Altri',
    sttOthersLabel: 'Un altro modello di riconoscimento vocale',
    voiceOthersLabel: 'Un altro modello di sintesi vocale',
    noCloning: 'senza clonazione vocale',
    noCloningTitle: 'Questo modello parla solo con le sue voci già pronte: non può clonare una voce.',
    runsOnGpu: (backend) => `GPU (${backend})`,
    runsOnGpuTitle: 'Funziona sulla scheda grafica di questo computer.',
    runsOnCpu: 'solo processore',
    runsOnCpuTitle: 'Su questo computer funziona sul processore, senza la scheda grafica: più lento.',
    noRuntime: 'non disponibile su questo computer',
    noRuntimeTitle: 'Niente fa ancora funzionare questo modello su questo sistema.',
    runtimeUntested: 'La variante del suo motore per questo computer non è ancora stata provata.',
    gpuMemoryShort: (need) => `Servono circa ${need} di memoria video, più di quanta ne ha questa scheda grafica.`,
    memoryNeed: (size) => `memoria: circa ${size}`,
    sttMadeFor: (lang) => `Fatto per ${lang}`,
    sttGeneral: 'Generale e multilingue',
    sttOther: (lang) => `Non per ${lang}`,
    sttLanguages: (n) => `${n} lingue`,
    sttAnyLanguage: 'Un centinaio di lingue',
    sttTooLarge: (need, available, total) => `Troppo grande per questo computer: servono circa ${need}, ${available} disponibili (${total} in tutto).`,
    sttTooLargeTotal: (need, total) => `Troppo grande per questo computer: servono circa ${need}, ${total} in tutto.`,
    sttTooLargeShort: 'Troppo grande per questo computer',
    sttCaution: {'may-answer': 'Può rispondere a ciò che è stato detto invece di trascriverlo (una domanda o un comando brevi): poco adatto ai comandi vocali.'},
  },

  /** The install page's choice of the default voice (Kokoro's ready-made voices). */
  voiceChoice: {
    label: 'Voce predefinita',
    hint: 'L’assistente parla con questa voce e Genera la propone. Può cambiarla in qualsiasi momento.',
    listen: 'Ascolta',
    stop: 'Ferma',
    preparing: 'Preparazione…',
    listenLabel: (name: string) => `Ascolta ${name}`,
    current: 'Voce attuale',
    otherLanguages: 'Altre lingue',
    gender: {female: 'Voce femminile', male: 'Voce maschile'} as Record<string, string>,
    noVoiceForLanguage: (language: string) => `Non c’è ancora nessuna voce pronta in ${language}: vengono proposte quelle inglesi. Più avanti potrai clonare una voce in ${language}.`,
    limited: 'Utilizzabile con dei limiti: alcune parole sono pronunciate male.',
    siwisCredit: 'Addestrata sul corpus SIWIS (CC BY 4.0): citalo quando pubblichi audio fatto con questa voce.',
    playFailed: (error: string) => `Non è stato possibile riprodurre l’esempio. ${error}`,
    loadError: 'Non è stato possibile elencare le voci.',
    saving: 'Salvataggio…',
    currentNamed: (name) => `Voce attuale: ${name}`,
    languageLabel: 'Lingua della voce',
  },

  voiceCredits: {
    link: 'Crediti',
    title: 'Crediti delle voci predefinite',
    lead: 'Ogni voce predefinita è calcolata da una registrazione pubblica; nessuna registrazione è fornita con l’app. Le loro licenze chiedono questi crediti.',
    source: 'Fonte',
  },

  /** The wizard's last page: use the assistant, and if so its language model. */
  assistantStep: {
    title: 'Usare l’assistente?',
    /** Said by the assistant's voice on the page, and written under its animation. */
    intro: 'Per ora non ho intelligenza. Se vuole, può collegarmi a un modello di intelligenza artificiale perché diventi il suo assistente.',
    lead: 'L’assistente è un assistente vocale: risponde ad alta voce e può guidare l’app per te (voci, generazione, impostazioni). Ha bisogno di un modello linguistico: un agente a riga di comando come Claude Code o Codex con il tuo abbonamento, una chiave API o un modello su questo computer.',
    label: 'Usare l’assistente',
    yes: 'Sì',
    yesHint: 'Scegli ora il suo modello linguistico.',
    no: 'No',
    noHint: 'Voci, Genera e Modelli funzionano senza. Apri Assistente quando vorrai configurarlo.',
    finish: 'Fine',
    waiting: 'Scegli un modello linguistico qui sopra, oppure rispondi «No».',
    nameLabel: 'Come vuole chiamare l’assistente?',
    nameHint: 'Dirà questo nome per parlargli, metterlo a riposo e svegliarlo.',
    /** The name offered for the assistant, by its voice's gender (a name typed by the user wins). */
    defaultName: {female: 'Emma', male: 'Ted'},
    introPreparing: 'Preparazione della voce…',
    nameContinue: 'Continua',
    nameInvalid: 'Un nome ha da 1 a 24 lettere (spazi, trattini e apostrofi all’interno).',
  },

  audio: {
    systemVolume: 'Volume di uscita del sistema',
    title: 'Controlla microfono e altoparlanti',
    lead:
      'Scegli i dispositivi da usare, poi parla normalmente. La barra deve ' +
      'entrare bene nel verde senza raggiungere il rosso.',
    input: 'Microfono',
    output: 'Altoparlanti o cuffie',
    systemDefault: 'Predefinito di sistema',
    systemDefaultNamed: (name) => `Predefinito di sistema (${name})`,
    testSound: 'Riproduci suono di prova',
    testSoundPlaying: 'Riproduzione…',
    meterLabel: 'Livello del microfono',
    clip: 'Saturo',
    devicesError: 'Impossibile elencare i dispositivi audio.',
    monitorError: 'Impossibile aprire il microfono.',
    continue: 'Continua',
    settingsTitle: 'Impostazioni audio',
    fallbackInput: (chosen: string, using: string) => `${chosen} non è disponibile: per ora si ascolta con ${using}.`,
    fallbackOutput: (chosen: string, using: string) => `${chosen} non è disponibile: per ora si riproduce su ${using}.`,
    fallbackHint: 'Non disponibile: si usa il dispositivo predefinito',
    fallbackRetry: 'Riprova',
    chosenInput: 'Il microfono scelto',
    chosenOutput: 'L’uscita scelta',
  },

  stages: {
    'starting-engine': 'Avvio del motore vocale',
    'loading-model': 'Caricamento del modello vocale',
    transcribing: 'Trascrizione della registrazione',
    cloning: 'Creazione del profilo vocale',
    generating: 'Generazione del parlato',
  },

  voices: {
    title: 'Voci',
    voiceHint: 'Di’: «clona la mia voce» o «clona la voce di questo vocale».',
    lead:
      'Ogni voce viene clonata da una breve registrazione. Creane quante ' +
      'vuoi, poi scegline una quando generi.',
    newVoice: 'Nuova voce',
    listLabel: 'Le tue voci',
    meta: (language, date) => `${language} · creata il ${date}`,
    modelTitle: 'Modello vocale',
    /** The tag of the assistant's voice, listed first. */
    assistantVoice: 'Voce dell’assistente',
    sectionCount: (n: number) => `${n} modelli`,
    renameSection: 'Rinomina tutte le voci con questo nome',
    renameSectionLead: (models: string) => `Tutte le voci con questo nome vengono rinominate: ${models}.`,
    conflictTitle: (name: string) => `«${name}» esiste già`,
    conflictLead: (name: string) =>
      `Esiste già una voce chiamata «${name}» con i modelli seguenti. La nuova voce può sostituirla, oppure si possono tenere entrambe con un altro nome.`,
    conflictLine: (model: string, language: string) => `${model} · ${language}`,
    conflictAssistant: 'È la voce con cui parla l’assistente: parlerà con quella nuova.',
    conflictJoins: (models: string, name: string) => `Questo aggiunge ${models} a «${name}».`,
    conflictCheck:
      'Voglio sostituirla: registrazione e profilo vengono sostituiti dai nuovi; impostazioni e audio generato restano.',
    conflictOverwrite: 'Sovrascrivi',
    conflictKeepBoth: 'Tieni entrambe (scegli un altro nome)',
    conflictAnotherName: 'Scegli un altro nome per la nuova voce.',
    makeAgainReplaces: (models: string) =>
      `Questo nome esiste già con ${models}: rifarla sostituisce quella voce.`,
    rename: 'Rinomina',
    renameTitle: 'Rinomina la voce',
    delete: 'Elimina',
    deleteTitle: (name) => `Eliminare «${name}»?`,
    deleteBody:
      'Una voce eliminata non può essere ricreata identica, nemmeno con una ' +
      'nuova registrazione della stessa persona. Gli audio già generati con ' +
      'questa voce vengono conservati.',
    deleteConfirm: 'Elimina la voce',
    makeAgain: 'Rifai con altri modelli',
    makeAgainTitle: (name) => `Rifai «${name}»`,
    makeAgainLead: 'Dalla registrazione conservata con questa voce, viene creata una nuova voce con ogni modello selezionato. Questa voce resta com’è.',
    makeAgainNone: 'Nessun altro modello installato può creare questa voce.',
    makeAgainTranscript: 'Testo della registrazione (controllalo)',
    makeAgainConsent: 'Ho il consenso della persona a cui appartiene questa voce.',
    makeAgainGo: (n) => (n === 1 ? 'Crea la voce' : `Crea ${n} voci`),
    madeIn: (name, model, secs) => `${name} · ${model} · creata in ${secs} s`,
    notMade: (model, error) => `${model}: non creata. ${error}`,
    deleteOriginal: 'Elimina la registrazione originale',
    deleteAssistantVoice: 'È la voce dell’assistente: scegline un’altra per lui prima di eliminare questa.',
    deleteOriginalTitle: (name) => `Eliminare la registrazione di «${name}»?`,
    deleteOriginalBody: 'La voce e il suo profilo restano, ma non potrà più essere rifatta con altri modelli.',
    deleteOriginalConfirm: 'Elimina la registrazione',
    originalKept: (secs) => `Registrazione originale conservata (${secs})`,
    originalDropped: 'Registrazione originale non conservata: non può essere rifatta con altri modelli.',
    cloneTime: (secs) => `creata in ${secs} s`,
    emptyTitle: 'Ancora nessuna voce',
    emptyBody:
      'Parla per una decina di secondi e Clone Studio impara la voce. Puoi ' +
      'crearne diverse, anche in lingue diverse, e sceglierne una ogni ' +
      'volta che generi.',
    emptyAction: 'Crea una voce',
    sourceVideo: (video, start, end) => `Da «${video}», da ${start} a ${end}`,
    sourceFile: (file, start, end) => `Da «${file}», da ${start} a ${end}`,
    sourceCleaned: 'pulita',
    sourceDesigned: (label) => `Voce pronta: ${label} · sintetica`,
    sourceDefault: (licence) => `Voce predefinita fornita con l’app · ${licence}`,
    creditsEntry: 'Crediti delle voci predefinite',
    editFileMissingTitle: 'Il file non si trova',
    editFileMissing: (file, path) =>
      `«${file}» non è più in ${path}: forse è stato spostato, rinominato o ` +
      'eliminato, oppure è su un disco non collegato. Scegli di nuovo il file ' +
      'per modificare l’estratto; i tempi vengono mantenuti.',
    editFileChoose: 'Scegli di nuovo il file',
    tuningTitle: 'Impostazioni della voce',
    tuningReset: 'Ripristina',
    tuningNatural: 'ritmo naturale',
    editExcerpt: 'Modifica l’estratto',
    editExcerptUnavailableTitle: 'Impossibile modificare l’estratto',
    editExcerptUnavailable: (model) =>
      `Questa voce parla con ${model}, che non è installato. Installalo da ` +
      '«Nuova voce», poi modifica l’estratto.',
    loadError: 'Impossibile caricare le voci.',
  },

  voiceName: {
    label: 'Nome',
    hint: 'Al massimo 80 caratteri.',
    required: 'Dai un nome alla voce.',
    defaultName: (n) => `Voce ${n}`,
  },

  newVoice: {
    cancel: 'Annulla',
    discardTitle: 'Scartare questa nuova voce?',
    discardBody: 'La registrazione che hai fatto andrà persa.',
    discardBodyVideo: 'La selezione che hai importato andrà persa.',
    discardConfirm: 'Scarta',
    keepGoing: 'Continua',
    stepOf: (n, total) => `Nuova voce · passaggio ${n} di ${total}`,

    detailsTitle: 'Dai un nome alla voce e scegli lingua e modello',
    detailsLead:
      'Il nome serve solo a te, per ritrovare la voce in seguito. Puoi ' +
      'cambiarlo in qualsiasi momento.',
    languageLabel: 'Che lingua parla questa voce?',
    languageHint:
      'Determina il testo da leggere e la lingua del riconoscimento vocale.',
    languageChangeWarning:
      'Se cambi lingua, la registrazione che hai fatto verrà scartata.',

    modelCurrent: 'Modello attuale',
    modelNoClone: 'Non clona: offre solo voci pronte',
    modelNeedsToken: 'Clonare richiede un token Hugging Face',
    modelNeedsTerms: 'Hugging Face ha rifiutato il token per i file di clonazione: accetta le condizioni sulla sua pagina',
    modelEnterToken: 'Inserisci il token',
    modelInstallCloning: (s: string) => `Installa la clonazione (${s})`,
    modelLabel: 'Quale modello deve creare la voce?',
    modelHint:
      'Ogni modello selezionato crea una propria voce dalla stessa registrazione. Una voce resta legata al suo modello: non potrà passare a un altro in seguito.',
    modelPickOne: 'Seleziona almeno un modello.',
    modelDescriptions: {
      omnivoice: 'Ha bisogno del testo della registrazione, letto o controllato da te.',
      'zonos3-mini': 'Nessuna trascrizione necessaria: basta la registrazione.',
    },
    modelNonCommercial: 'Solo per uso non commerciale',
    modelNotInstalled: 'Non installato',
    modelDownload: (size) => `Scarica (${size})`,
    modelDownloading: (model) => `Download di ${model}`,
    modelPreparing: 'Preparazione del download…',
    modelCancelling: 'Annullamento…',
    modelDownloadError: 'Il download non è riuscito.',
    modelLanguageUnsupported: (language) =>
      `Non parla ${language.toLocaleLowerCase('it')}.`,
    modelNoneUsable:
      'Nessun modello installato parla questa lingua. Scaricane uno qui sopra ' +
      'per continuare.',

    recordTitle: 'Registra la voce',
    modeLabel: 'Come vuoi registrare?',
    modeScript: 'Leggi il testo proposto',
    modeScriptHint: 'Un breve testo scritto per far emergere il tuo accento.',
    modeFree: 'Parla liberamente',
    modeFreeHint: 'Di’ quello che vuoi; il riconoscimento vocale lo trascrive.',
    modeFreeHintNoText: 'Di’ quello che vuoi, come parli di solito.',
    modeVideo: 'Da un link video o audio',
    modeVideoHint: 'Scegli un momento in cui la persona parla. Non serve il microfono.',
    modeFile: 'Da un file audio',
    modeFileHint: 'Una registrazione, un messaggio vocale o un video su questo computer.',
    modeDesigned: 'Scegliere una voce pronta',
    modeDesignedHint: 'Una voce sintetica, senza registrazione: non imita nessuno.',
    modeDesignedOff: 'Richiede OmniVoice, che non è installato.',
    linkWayTitle: 'Cosa fare con questo link?',
    linkWayIsolate: 'Isolare le voci e sceglierne una',
    linkWayIsolateHint: 'L’assistente separa le voci (musica, più persone), poi scegli quella da clonare.',
    linkWayRange: 'Scegliere un estratto (inizio e fine)',
    linkWayRangeHint: 'Indichi il momento in cui la persona parla da sola, da 3 a 20 secondi.',
    isolateError: 'Non è stato possibile avviare l’isolamento di una voce.',
    galleryTitle: 'Scegli una voce pronta',
    galleryLead:
      'Voci descritte a OmniVoice invece che registrate. Ascoltane alcune, poi aggiungi quella che ti piace.',
    gallerySynthetic:
      'Queste voci sono sintetiche: non imitano nessuno, quindi non c’è alcun consenso da dare.',
    galleryLicence: 'I pesi di OmniVoice sono sotto licenza CC-BY-NC: solo uso non commerciale.',
    galleryUnchecked: (language) =>
      `OmniVoice ha imparato a descrivere le voci in inglese e in cinese. In ${language.toLowerCase()} queste voci non sono state verificate e possono essere instabili: ascoltale prima di aggiungerne una.`,
    galleryOmnivoiceOnly: (model) =>
      `Le voci pronte sono voci OmniVoice: ${model}, scelto prima, non viene usato per questa.`,
    galleryNeedsOmnivoice:
      'Le voci pronte richiedono OmniVoice, che non è installato. Installalo da Modelli.',
    galleryListen: 'Ascolta',
    galleryPreparing: 'Preparazione…',
    galleryFirstTime: 'Il primo ascolto di ogni voce richiede una decina di secondi.',
    gallerySynthTag: 'Sintetica',
    galleryPickFirst: 'Ascolta una voce per sceglierla.',
    galleryAdd: 'Aggiungi alle mie voci',
    galleryAdding: 'Aggiunta della voce…',
    designLabel: (s) =>
      [
        s.gender === 'female' ? 'Donna' : 'Uomo',
        s.age &&
          {
            child: s.gender === 'female' ? 'bambina' : 'bambino',
            teenager: 'adolescente',
            'young-adult': s.gender === 'female' ? 'giovane adulta' : 'giovane adulto',
            'middle-aged': 'di mezza età',
            elderly: s.gender === 'female' ? 'anziana' : 'anziano',
          }[s.age],
        s.pitch &&
          {'very-low': 'voce molto grave', low: 'voce grave', moderate: 'voce media', high: 'voce acuta', 'very-high': 'voce molto acuta'}[s.pitch],
      ]
        .filter(Boolean)
        .join(' · '),
    modeChangeTitle: 'Cambiare modalità di registrazione?',
    modeChangeBody: 'La registrazione che hai fatto verrà scartata.',
    modeChangeConfirm: 'Scarta e cambia',
    scriptLead:
      'Mettiti in una stanza silenziosa e leggi con il tuo ritmo abituale, ' +
      'come parli di solito. Pronuncia i numeri a modo tuo. Leggi tutto il ' +
      'testo: per la voce si usano più o meno i primi 10 secondi.',
    scriptLabel: 'Testo da leggere',
    freeLead: (language) =>
      `Parla in modo naturale in ${language.toLocaleLowerCase('it')} per 10-15 ` +
      'secondi, in una stanza silenziosa, come se parlassi con una persona ' +
      'che conosci.',
    freeIdeasTitle: 'Non sai cosa dire? Per esempio:',
    freeIdeas: [
      'descrivi la stanza in cui ti trovi o la vista dalla finestra;',
      'racconta come hai passato l’ultimo fine settimana.',
    ],
    consent:
      'Questa è la mia voce, oppure ho il permesso della persona che parla ' +
      'per clonarla.',
    consentNeeded: 'Seleziona la casella qui sopra per iniziare a registrare.',
    record: 'Avvia registrazione',
    stop: 'Ferma',
    starting: 'Avvio…',
    recordAgain: 'Registra di nuovo',
    listen: 'Ascolta',
    stopListening: 'Ferma',
    elapsed: (elapsed, max) => `${elapsed} / ${max}`,
    recordingStatus: 'Registrazione in corso',
    takeLength: (d) => `Registrazione: ${d}`,
    trimmed: 'I silenzi all’inizio e alla fine sono stati rimossi.',
    cutNote: (kept) =>
      `Per la voce si usano solo i primi ${kept}: bastano, e la generazione ` +
      'resta veloce.',
    takeGood: 'Sembra utilizzabile. Ascoltala, poi continua.',
    warnShort: (duration) =>
      `Questa registrazione dura solo ${duration}. Con almeno 8 secondi di ` +
      'parlato la voce risulterà molto più somigliante.',
    tooShort:
      'Troppo breve per la clonazione: servono almeno 3 secondi di parlato. Registra di nuovo.',
    warnCapped:
      'La registrazione si è fermata al limite di 30 secondi, quindi la fine ' +
      'potrebbe essere tagliata. Cerca di essere un po’ più breve.',
    warnQuiet:
      'Il livello era molto basso. Avvicinati al microfono o alzane il ' +
      'volume di ingresso, poi registra di nuovo.',
    warnClipped:
      'Il livello ha raggiunto il massimo e il suono è distorto. Allontanati ' +
      'un po’ o abbassa il volume di ingresso, poi registra di nuovo.',
    createVoice: 'Crea la voce',

    videoTitle: 'Prendi la voce da un video',
    videoLead: 'Incolla il link di una pagina video o audio (YouTube o un altro sito), trova un momento in cui la persona parla da sola e selezionalo.',
    linkLabel: 'Link video o audio',
    linkPaste: 'Incolla',
    linkPlaceholder: 'https://…',
    linkHint: 'Un link di YouTube o quello di una pagina pubblica con un video o un audio. Un tempo di inizio nel link (t=) diventa l’inizio della selezione.',
    linkErrors: {
      empty: 'Incolla il link di un video o di un audio.',
      'not-https': 'Il link deve iniziare con https://.',
      malformed: 'Questo non è un link valido.',
      local: 'Questo link porta a questo computer o alla rete locale.',
      'no-video':
        'Questo link non porta a un singolo video. Apri il video e copia ' +
        'il suo link.',
      'bad-id':
        'L’identificativo del video in questo link non è valido. Copia di ' +
        'nuovo il link.',
    },
    noPlayerForLink: 'Nessuna anteprima per questo sito: guarda o ascolta nel browser per trovare il momento, poi scrivi qui sotto l’inizio e la fine.',
    playerTitle: 'Lettore video di YouTube',
    playerLoading: 'Caricamento del lettore…',
    previewUnavailable: 'L’anteprima non è disponibile per questo video',
    previewReasons: {
      offline:
        'Sembra che tu sia offline. Connettiti a internet per guardare e ' +
        'importare il video.',
      embed:
        'YouTube non riproduce questo video in Clone Studio: forse il ' +
        'proprietario non lo consente, oppure è privato o rimosso. Guardalo ' +
        'nel browser per trovare il momento, poi scrivi qui sotto l’inizio e ' +
        'la fine.',
      'not-found':
        'Secondo YouTube questo video non è disponibile: potrebbe essere ' +
        'privato, rimosso o soggetto a limitazioni. Controlla il link.',
      timeout:
        'Il lettore di YouTube non si è caricato. Guarda il video nel ' +
        'browser per trovare il momento, poi scrivi qui sotto l’inizio e ' +
        'la fine.',
      failed:
        'Non è stato possibile caricare il lettore di YouTube. Guarda il ' +
        'video nel browser per trovare il momento, poi scrivi qui sotto ' +
        'l’inizio e la fine.',
    },
    playerErrorCode: (code) => `Errore YouTube ${code}`,
    openInBrowser: 'Apri nel browser',
    openFailed: 'Non è stato possibile aprire il browser. Copia invece questo link:',
    reloadPlayer: 'Ricarica il lettore',
    rangeTitle: 'Selezione',
    rangeWhy:
      'Al clone basta una decina di secondi di una sola persona che parla ' +
      'chiaramente, senza musica né altre voci; quello che va oltre viene ' +
      'tagliato.',
    rangeStart: 'Inizio',
    rangeEnd: 'Fine',
    setStartHere: 'Imposta l’inizio qui',
    setEndHere: 'Imposta la fine qui',
    nudgeBack: (field, amount) => `${field}: ${amount} prima`,
    nudgeForward: (field, amount) => `${field}: ${amount} dopo`,
    timeInvalid: 'Scrivi un tempo come 1:05,3.',
    playerAt: (time) => `Lettore a ${time}`,
    selectionLength: (length) => `Selezione: ${length}`,
    preview: 'Riproduci la selezione',
    stopPreview: 'Ferma',
    rangeErrors: {
      endBeforeStart: 'La fine deve venire dopo l’inizio.',
      tooShort: (min) => `Troppo breve: seleziona almeno ${min}.`,
      tooLong: (max) => `Troppo lunga: seleziona al massimo ${max}.`,
      pastEnd: (length) => `La fine è oltre la fine del video (${length}).`,
    },
    consentVideo:
      'È la mia voce, oppure la persona che parla in questo video mi ha ' +
      'dato il permesso di clonare la sua voce.',
    consentVideoRule:
      'Non è consentito clonare la voce di qualcuno senza il suo permesso.',
    consentNeededVideo: 'Spunta la casella qui sopra per usare la selezione.',
    useSelection: 'Usa questa selezione',
    backToTake: 'Mantieni la selezione attuale',
    importStages: {
      preparing: 'Preparazione',
      downloading: 'Download dell’audio',
      extracting: 'Estrazione della selezione',
    },
    importBytes: (done, total) => `${done} di ${total}`,
    importCancel: 'Annulla',
    importCancelling: 'Annullamento…',
    importError: 'Non è stato possibile importare l’audio.',
    videoTakeFrom: (start, end) => `Dal video, da ${start} a ${end}`,
    videoTakeWarning:
      'Musica, rumore o più voci nella selezione danno un clone scadente, ' +
      'e Clone Studio non può rilevarli. Ascoltala: se senti altro oltre a ' +
      'una sola persona che parla, scegli un altro momento.',
    videoTooShort:
      'Troppo breve per clonare: servono almeno 3 secondi di parlato. ' +
      'Scegli un momento più lungo.',
    chooseAnotherMoment: 'Scegli un altro momento',
    fileTitle: 'Prendere la voce da un file',
    fileLead:
      'Scegli una registrazione in cui la persona parla da sola: un messaggio ' +
      'vocale, un’intervista, un video. Poi selezionane da 3 a 20 secondi. Il ' +
      'file resta dov’è; Clone Studio lo legge soltanto.',
    pickFile: 'Scegli un file…',
    pickAnotherFile: 'Scegli un altro file',
    dropHint: 'oppure trascinalo qui',
    dropActive: 'Rilascia il file per usarlo',
    dropOne: 'Rilascia un solo file alla volta.',
    fileDialogTitle: 'Scegli un file audio o video',
    fileFilter: 'File audio e video',
    fileFormats:
      'MP3, M4A, WAV, FLAC, OGG, Opus (WhatsApp, Telegram), AIFF, CAF e l’audio ' +
      'dei video MP4, MOV, MKV e WebM.',
    fileReading: 'Lettura del file…',
    fileError: 'Questo file non può essere usato.',
    fileFacts: (duration, rate, channels, codec) => `${duration} · ${codec} · ${rate} · ${channels}`,
    fileRate: (khz) => `${khz} kHz`,
    fileChannels: (n) => (n === 1 ? 'mono' : n === 2 ? 'stereo' : `${n} canali`),
    fileIsVideo: 'Un video: si usa solo il suo audio.',
    fileTooShort:
      'Questo file è troppo corto per clonare la voce: servono almeno ' +
      '3 secondi di parlato. Scegli una registrazione più lunga.',
    fileChangedSince:
      'Questo file è cambiato da quando la voce è stata creata: i tempi qui ' +
      'sotto potrebbero non cadere più sulle stesse parole. Ascolta prima di usarli.',
    fileTakeFrom: (name, start, end) => `Da «${name}», da ${start} a ${end}`,
    listenSelection: 'Ascolta la selezione',
    stopListenSelection: 'Ferma',
    rangeWhyFile:
      'Dieci secondi di una sola persona che parla chiaramente bastano al ' +
      'clone; il resto viene tagliato.',
    pastEndFile: (length) => `La fine è oltre la fine del file (${length}).`,
    consentFile:
      'È la mia voce, oppure la persona che parla in questa registrazione mi ha ' +
      'dato il permesso di clonare la sua voce.',
    chooseAnotherRange: 'Scegli un’altra selezione',
    fileTakeWarning:
      'Musica, rumore o più voci nella selezione danno un cattivo clone. ' +
      'Ascoltala: se senti altro che una sola persona che parla, scegli ' +
      'un’altra selezione o pulisci l’audio.',

    cleanLabel: 'Pulisci l’audio: togli la musica di sottofondo e il rumore',
    cleanHint:
      'Sentirai le due versioni e sceglierai. La pulizia può rendere una voce ' +
      'sottile o metallica.',
    cleanUnavailable: 'Non è ancora installato alcun modello di pulizia.',
    cleanLabelNoise: 'Pulisci l’audio: riduci il rumore di fondo',
    cleanHintNoise:
      'Riduce i rumori costanti (fruscio, ronzio, ambiente, traffico) e la ' +
      'musica che resta bassa sotto la voce; non toglie una musica forte né ' +
      'una seconda voce. Ascolterai le due versioni e sceglierai. La pulizia ' +
      'può rendere una voce sottile o metallica.',
    cleanNeedsDownload: (name: string, size: string) =>
      `Selezionando questa opzione si scarica ${name} una volta (${size}). ` +
      'Riduce il rumore di fondo, non una musica forte né una seconda voce.',
    cleaning: 'Pulizia dell’audio…',
    cleanError: 'Non è stato possibile pulire l’audio.',
    cleanKeptOriginal: 'L’audio originale viene mantenuto.',
    cleanTake: 'Pulisci questa registrazione',
    choiceTitle: 'Quale versione clonare?',
    choiceLead:
      'Ascoltale entrambe. Tieni quella pulita se la voce somiglia ancora alla ' +
      'persona; tieni l’originale se la pulizia l’ha rovinata.',
    versionCleaned: 'Pulita',
    versionCleanedDetail: (by, secs) => `· ${by}, in ${secs}`,
    versionOriginal: 'Originale',
    versionOriginalDetail: '· come importata',

    transcriptTitle: 'Controlla quello che hai detto',
    transcribing: 'Riconoscimento di quello che hai detto…',
    transcribingFirst:
      'La prima volta il caricamento del modello di riconoscimento vocale ' +
      'richiede una decina di secondi.',
    transcribeError: 'Il riconoscimento vocale non è riuscito.',
    transcriptLabel: 'Quello che hai detto',
    transcriptHint:
      'Il clone viene meglio se questo testo corrisponde parola per parola a ' +
      'quello che hai detto. Correggilo se serve.',
    nothingRecognised: 'In questa registrazione non è stato riconosciuto nulla.',
    nothingRecognisedHint:
      'Registra di nuovo un po’ più vicino al microfono, oppure scrivi tu ' +
      'quello che hai detto.',
    typeItMyself: 'Lo scrivo io',
    transcriptRequired: 'Scrivi quello che hai detto per continuare.',

    transcriptTitleVideo: 'Controlla cosa viene detto',
    transcribingVideo: 'Riconoscimento di ciò che viene detto…',
    transcriptLabelVideo: 'Cosa viene detto nella selezione',
    transcriptHintVideo:
      'Il clone è migliore quando questo testo corrisponde parola per ' +
      'parola alla selezione, comprese le parole tagliate all’inizio o ' +
      'alla fine. Correggilo se serve.',
    transcriptCutHint:
      'È stata trascritta solo la parte usata per la voce: non aggiungere ' +
      'quello che viene dopo.',
    nothingRecognisedHintVideo:
      'Scegli un altro momento in cui la persona parla chiaramente, oppure ' +
      'scrivi tu cosa viene detto.',
    transcriptRequiredVideo: 'Scrivi cosa viene detto per continuare.',
    listenReference: 'Ascolta',
    stopReference: 'Ferma',
    listenShortcutMac: '⌥P',
    listenShortcutOther: 'Alt+P',
    listenReferenceHint: (shortcut) =>
      `Riproduce l’audio trascritto, quello che verrà clonato (${shortcut}, anche mentre scrivi).`,
    referenceLength: (d) => `Audio: ${d}`,

    cloningTitle: 'Creazione della voce',
    keepOriginal: 'Conserva la registrazione originale',
    keepOriginalOn: 'Conservata con la voce, solo su questo computer: potrà essere rifatta più tardi con altri modelli. Se la deselezioni, la registrazione viene eliminata una volta create le voci.',
    keepOriginalOff: 'La registrazione viene eliminata una volta create le voci: non potranno essere rifatte con altri modelli.',
    madeTitle: 'Voci create',
    madeContinue: 'Continua',
    cloningLead: (model) =>
      `${model} sta imparando la voce su questo computer. La prima volta il ` +
      'caricamento del modello può richiedere un paio di minuti.',
    cloningElapsed: (t) => `Tempo trascorso: ${t}`,
    doneTitle: (name) => `«${name}» è pronta`,
    doneLead:
      'Detta o scrivi quello che vuoi e Clone Studio lo dirà con questa voce.',
    generateNow: 'Genera con questa voce',
    backToVoices: 'Torna alle voci',
    optionsSummary: (model: string, language: string) => `${model} · ${language}`,
    optionsToggle: 'Modello e opzioni',
    noisyDetected: (snr: string) => `Rumore di fondo rilevato (SNR ${snr} dB). La pulizia è consigliata prima della clonazione.`,
    noisyCleanNow: 'Rimuovi il rumore di fondo',
    testPlaying: 'Riproduzione frase di prova…',
    testAgain: 'Riascolta la prova',
    testStop: 'Ferma la prova',
    rangeTrackLabel: 'Barra di selezione audio',
    editStepOf: (n, total) => `Modifica l’estratto · passo ${n} di ${total}`,
    editTitle: (name) => `Cambia l’estratto di «${name}»`,
    editIntro: (name, model) =>
      `Cambia il link o i tempi, poi usa la selezione. ${model} clona di ` +
      `nuovo «${name}» dal nuovo estratto; nome, lingua e modello restano ` +
      'gli stessi e, finché non riesce, la voce resta com’è.',
    editIntroFile: (name, model) =>
      `Cambia i tempi, o scegli di nuovo il file, poi usa la selezione. ${model} ` +
      `clona di nuovo «${name}» dal nuovo estratto; nome, lingua e modello restano ` +
      'gli stessi, e finché non riesce la voce resta com’è.',
    editModelMissing: (model) =>
      `${model} non è installato, quindi questa voce non può essere clonata ` +
      'di nuovo. Installalo prima da «Nuova voce».',
    updateVoice: 'Aggiorna la voce',
    recloningTitle: 'Aggiornamento della voce',
    recloningLead: (model) =>
      `${model} sta imparando di nuovo la voce dal nuovo estratto. Finché ` +
      'non riesce, la voce resta com’era.',
    editDoneTitle: (name) => `«${name}» è aggiornata`,
    editDoneLead:
      'D’ora in poi parla come nel nuovo estratto. Gli audio già generati non ' +
      'cambiano.',
    editDiscardTitle: 'Smettere di modificare l’estratto?',
    editDiscardBody:
      'La voce resta com’era. La selezione importata andrà persa.',
    retry: 'Riprova',
  },

  generate: {
    generatedIn: (secs) => `generato in ${secs} s`,
    title: 'Genera',
    voiceLabel: 'Voce',
    voiceOption: (name, language, model) => `${name} · ${language} · ${model}`,
    noVoiceTitle: 'Prima crea una voce',
    noVoiceBody:
      'Per generare audio serve una voce clonata. Basta una registrazione ' +
      'di una decina di secondi.',
    noVoiceAction: 'Vai alle voci',
    modelMissing: (model) =>
      `Questa voce ha bisogno di ${model}, che non è installato. Scegli ` +
      `un’altra voce, oppure scarica ${model} quando crei una nuova voce.`,
    textLabel: 'Che cosa deve dire la voce?',
    textPlaceholder: 'Scrivi qui, oppure fai clic sul microfono e parla.',
    dictate: 'Detta',
    dictateHint:
      'Fai clic per iniziare e di nuovo per fermare. ' +
      'Oppure tieni premuto mentre parli.',
    dictateStop: 'Ferma la dettatura',
    clearText: 'Cancella il testo',
    undoClear: 'Ripristina il testo precedente',
    dictating: (t) => `In ascolto… ${t}`,
    transcribing: 'Trascrizione…',
    nothingHeard:
      'Non si è sentito nulla. Controlla il microfono nelle impostazioni audio.',
    generate: 'Genera',
    generateShortcut: '⌘/Ctrl + Invio',
    generateShortcutOther: 'Ctrl + Invio',
    generating: 'Generazione…',
    emptyText: 'Prima scrivi o detta un testo.',
    play: 'Riproduci',
    stop: 'Ferma',
    export: 'Esporta WAV',
    exported: (path) => `Salvato in ${path}`,
    generatedTitle: 'Audio generati',
    generatedEmpty: 'Ogni audio generato viene aggiunto qui.',
    reuse: 'Riusa questo testo',
    delete: 'Elimina',
    exportDialogTitle: 'Esporta audio',
    exportFilter: 'Audio WAV',
  },

  models: {
    title: 'Modelli',
    lead:
      'Scegli i modelli che Clone Studio usa e provali con la tua voce per ' +
      'trovare il compromesso tra fedeltà e velocità più adatto a te.',

    sttTitle: 'Riconoscimento vocale',
    sttLead:
      'Trascrive le tue dettature e le registrazioni in cui parli liberamente. ' +
      'È attivo un modello alla volta.',
    installedTitle: 'Installati',
    variant: 'Variante',
    availableTitle: (n) => `Disponibili da installare (${n})`,
    inUse: 'Attivo',
    use: 'Usa',
    remove: 'Rimuovi',
    removeTitle: (name) => `Rimuovere ${name}?`,
    removeBody: (size) =>
      `Il suo file (${size}) viene cancellato da questo computer. Puoi ` +
      'reinstallarlo in qualsiasi momento.',
    removeActiveReason: 'Attivo: scegli un altro modello prima di rimuovere questo.',
    removeOnlyReason: 'Unico modello installato: il riconoscimento vocale ne ha bisogno.',
    sizeClass: (size) => `dimensione ${size}`,
    fullPrecision: 'precisione piena',
    multilingual: 'multilingue',
    languagesOnly: (languages) => `solo ${languages.toLocaleLowerCase('it')}`,
    license: (id) => `licenza ${id}`,
    languagesCount: (n) => `${n} lingue`,
    detectsLanguage:
      'rileva da sé la lingua; una clip molto breve può uscire in un’altra lingua',
    listError: 'Impossibile caricare i modelli di riconoscimento vocale.',
    actionError: 'Non è stato possibile applicare la modifica.',
    timing: (secs, model, load) =>
      load === null
        ? `Trascritto in ${secs} da ${model}`
        : `Trascritto in ${secs} da ${model}, dopo averlo caricato in ${load}`,

    ttsTitle: 'Modelli vocali (sintesi)',
    ttsLead:
      'Clonano una voce e parlano con essa. Una voce mantiene il modello con cui ' +
      'è stata creata; il predefinito decide solo cosa propone «Nuova voce».',
    defaultLabel: 'Predefinito per le nuove voci',
    installed: 'Installato',
    commercialUse: 'Uso commerciale consentito',
    clonesTag: 'Clona una voce',
    otherLanguages: (n: number) => 'Altre lingue (' + n + ')',
    licenceUnknown: 'licenza non indicata',
    languagesInstalled: (list: string) => 'Lingue installate: ' + list,
    addLanguage: 'Aggiungi una lingua…',
    addLanguageInstall: 'Installa',
    installedWithoutCloning: 'Installato senza la clonazione',
    installedWithoutCloningToken: 'Installato senza la clonazione: clonare richiede un token Hugging Face',
    installedWithoutCloningTerms: 'Installato senza la clonazione: Hugging Face ha rifiutato il token (accetta le condizioni sulla pagina del modello)',
    gatePage: 'Pagina del modello',
    candidatesTitle: 'Modello vocale',
    candidatesHelp: 'ZONOS3-Mini è la scelta predefinita. Pocket TTS è più leggero; la sua clonazione vocale richiede un token Hugging Face gratuito (le voci pronte no).',
    perLanguage: (size: string) => '' + size + ' per la tua lingua',
    needsTokenToClone: 'clonazione: token Hugging Face',
    presetsTag: (n: number) => `${n} voci pronte`,
    noCloneTag: 'Non clona',
    designsTag: 'Crea voci da una descrizione',
    designStatedTag: 'Progettazione di voci: dichiarata dallo sviluppatore, non provata, non nell’app',
    userEntryTag: 'La tua scheda',
    userEntriesInvalidTitle: 'Schede del catalogo non usate',
    userEntriesInvalidLead: 'Schede della cartella del catalogo che l’app non ha potuto accettare, con il motivo. Correggi o elimina la cartella, poi riavvia l’app.',
    userEntryInvalidTag: 'Non usata',
    installedIn: (path: string) => `Installato in ${path}`,
    envIn: (path: string) => `Ambiente Python: ${path}`,
    reveal: 'Mostra nella cartella',
    removeModelTitle: (name: string) => `Rimuovere ${name}?`,
    removeModelBody: (size: string, voices: number) =>
      `I suoi file e il suo ambiente Python (${size}) vengono cancellati da ` +
      'questo computer.' +
      (voices > 0
        ? ` ${voices} delle tue voci lo usano: restano, ma non potranno parlare finché non viene reinstallato.`
        : ''),
    removeAssistantReason: 'L’assistente parla con una delle sue voci: scegli prima un’altra voce per l’assistente.',
    presetsTitle: 'Voci pronte',
    listen: 'Ascolta',
    addVoice: 'Aggiungi alle mie voci',
    added: 'Aggiunta',
    removalBanner: (name: string) => `L’assistente chiede di rimuovere ${name}`,
    keepIt: 'Tenerlo',
    entryBanner: (name: string) => `L’assistente propone una scheda di catalogo: ${name}`,
    entryTitle: (name: string) => `Aggiungere ${name} al catalogo dei modelli?`,
    entryUnverified: 'Creata dall’assistente, non verificata da Clone Studio.',
    entryFacts: (adapter: string, sources: string, licence: string, code: string, size: string, languages: string) =>
      `Un modello vocale eseguito dall’adattatore ${adapter} di Clone Studio. Fonte: ${sources}. Licenza dei pesi (letta dalla scheda del modello): ${licence}; codice: ${code}. Download: ${size}. Lingue: ${languages}.`,
    entryClaimed: (claimed: string) => `L’assistente ha indicato la licenza ${claimed}; la scheda del modello dice altro.`,
    entryNonCommercial: 'Questa licenza non consente l’uso commerciale.',
    entryAfter: 'Ora non viene scaricato nulla: una volta aggiunta, ne viene proposta l’installazione.',
    entryAdd: 'Aggiungi al catalogo',
    entryRefuse: 'Rifiuta',
    entryReadCard: 'Leggi la scheda del modello',
    defaultError: 'Impossibile salvare il modello predefinito.',

    cleanTitle: 'Pulizia dell’audio',
    cleanLead:
      '«Pulisci l’audio», in Nuova voce, applica questi modelli a un ' +
      'riferimento prima di clonarlo; ascolti le due versioni e scegli.',
    cleanNone: 'In questa versione non è disponibile alcun modello di pulizia.',
    cleanerDenoiser:
      'Riduttore di rumore per la voce: riduce i rumori costanti e la musica ' +
      'bassa sotto la voce; non una musica forte né una seconda voce',
    cleanerSeparator: 'Separatore della voce: toglie la musica di sottofondo',
    cleanRemoveBody: (size: string) =>
      `Il suo modello (${size}) viene eliminato da questo computer. «Pulisci ` +
      'l’audio» proporrà di scaricarlo di nuovo.',

    detectorTitle: 'Rilevamento del parlato',

    detectorLead:

      'L’ascolto a mani libere lo usa per capire quando qualcuno parla. Viene scaricato la prima volta che si attiva l’ascolto a mani libere e funziona su questo computer.',

    speakerTitle: 'Riconoscimento della voce',
    speakerLead:
      'Il filtro «solo la voce del proprietario» ha bisogno di questo modello ' +
      'per riconoscere la tua voce, così l’assistente ascolta solo te. ' +
      'Funziona su questo computer.',
    speakerPrintWaiting:
      'La tua impronta vocale sarà calcolata appena il modello sarà installato.',
    speakerRemoveBody: (size: string) =>
      `Il suo modello (${size}) viene eliminato da questo computer. Il filtro ` +
      '«solo la voce del proprietario» non riconoscerà la tua voce finché non ' +
      'sarà reinstallato.',

    isolationTitle: 'Separazione delle voci',
    isolationLead:
      'Isolare una voce da un video usa questi modelli, su questo computer. ' +
      'Il separatore è necessario; il diarizzatore è facoltativo e serve solo ' +
      'quando più persone parlano insieme.',
    isolationSeparator: 'Separatore, necessario per isolare una voce',
    isolationDiarizer: 'Diarizzatore, facoltativo: parlato sovrapposto',
    isolationWithEnv: (size: string) => `${size} con il suo ambiente Python`,
    isolationRemoveBody: (size: string) =>
      `I suoi file (${size}) vengono eliminati da questo computer. Isolare ` +
      'una voce da un video ne avrà di nuovo bisogno.',

    llmTitle: 'Modelli linguistici (assistente)',
    llmLead:
      'L’intelligenza dell’assistente quando funziona su questo computer. Si ' +
      'installano e si scelgono nelle impostazioni dell’assistente.',
    llmInstalled: (list) => `Installati: ${list}.`,
    llmInUse: (name) => `${name} (in uso)`,
    llmNone: 'Nessuno installato.',
    llmManage: 'Apri le impostazioni dell’assistente',

    /** The tip at the top of the screen, and the brains of the Brain category. */
    askAssistant: 'Se l’assistente è configurato, è possibile chiedergli di mostrare i modelli.',
    brainsTitle: 'Modelli di intelligenza dell’assistente',
    brainsLead: 'Il modello che risponde. Se ne usa uno alla volta.',
    brainsNone: 'Nessuno è ancora configurato.',
    brainState: {
      'in-use': 'In uso',
      ready: 'Pronto',
    },
    /** The cards of the assistant's providers (the stage's list of brains, same texts). */
    brainCards: {
      groupReady: 'Pronti all’uso',
      groupToSetUp: 'Da configurare',
      onThisComputer: 'Su questo computer',
      withApiKey: 'Con una chiave API',
      accessSubscription: (account: string) => `Con l’abbonamento ${account}`,
      accessThisComputer: 'Modello locale, non viene inviato nulla',
      accessEndpoint: 'Un servizio compatibile, al suo indirizzo',
      modelsCount: (n: number) => plural('it', n, {one: `1 modello`, other: `${n} modelli`}),
      modelsNotKnownYet: 'i suoi modelli sono elencati dopo la configurazione',
      state: {
        needs_key: 'Chiave da aggiungere',
        needs_endpoint: 'Indirizzo da indicare',
        not_signed_in: 'Accesso richiesto',
        cli_missing: 'Programma da installare',
        runtime_missing: 'Motore da installare',
        model_not_installed: 'Modello da installare',
      },
      showOlder: (count: number) => `Mostra i modelli precedenti (${count})`,
      model: 'Modello',
      variant: 'Variante',
      effort: 'Sforzo di ragionamento',
      effortAt: (level: string) => `sforzo: ${level}`,
      recommended: 'Consigliato per la conversazione',
      defaultModel: 'Il modello predefinito del programma',
    },
  },

  assistant: {
    title: 'Assistente',
    lead:
      'I programmi di questo computer, come un agente IA, possono usare le ' +
      'tue voci: dire un testo, trascrivere un audio, vedere cosa è ' +
      'installato. Niente è raggiungibile dalla rete, e una voce non viene ' +
      'mai clonata senza la tua approvazione qui.',

    connectionTitle: 'Accesso per gli agenti',
    connectionLead:
      'Un server locale a cui gli agenti IA si collegano tramite MCP, il ' +
      'Model Context Protocol. Possono usarlo solo i programmi di questo ' +
      'computer che hanno il token di accesso.',
    switchLabel: 'Consenti gli agenti di questo computer',
    statusOff: 'Disattivato. Nessun programma può usare Clone Studio.',
    statusRunning: 'Attivo su',
    statusErrorTitle: 'Il server non è riuscito ad avviarsi',
    statusErrorHint: 'Scegli un’altra porta qui sotto, poi applicala.',
    statusLoadError: 'Impossibile leggere lo stato del server locale.',
    actionError: 'Non è stato possibile fare la modifica.',
    portLabel: 'Porta',
    portHint:
      'Tra 1024 e 65535. Dopo una modifica gli agenti vanno configurati di nuovo.',
    portInvalid: 'Scrivi un numero intero tra 1024 e 65535.',
    portApply: 'Applica',
    tokenLabel: 'Token di accesso',
    tokenHint: 'Una password per gli agenti. Non condividerla.',
    tokenShow: 'Mostra il token',
    tokenHide: 'Nascondi il token',
    tokenCopy: 'Copia il token',
    regenerate: 'Nuovo token',
    regenerateTitle: 'Sostituire il token di accesso?',
    regenerateBody:
      'Gli agenti configurati con il token attuale smettono subito di ' +
      'funzionare, finché non dai loro la nuova configurazione.',
    regenerateConfirm: 'Sostituisci il token',
    configLabel: 'Configurazione per un client MCP',
    configHint:
      'Incollala nelle impostazioni MCP del client, per esempio un file ' +
      '.mcp.json. Contiene il token.',
    configCopy: 'Copia la configurazione',
    commandLabel: 'Oppure con la riga di comando di Claude Code',
    commandCopy: 'Copia il comando',
    copied: 'Copiato',
    copyFailed: 'Impossibile copiare negli appunti.',

    toolsTitle: 'Cosa può fare un agente',
    tools: {
      list_voices: 'Vedere le tue voci: nome, lingua, modello.',
      list_models: 'Vedere quali modelli sono installati.',
      speak:
        'Dire un testo con una delle tue voci. L’audio viene aggiunto a ' +
        'Genera e riprodotto dai tuoi altoparlanti.',
      stop_speaking: 'Smettere di parlare, senza mai fermare i tuoi suoni.',
      transcribe_file: 'Scrivere ciò che viene detto in un file audio di questo computer.',
      listen: 'Registrare il microfono per qualche secondo e scrivere ciò che dici.',
      request_voice_clone:
        'Chiedere di clonare una voce da un file audio. Solo su richiesta: ' +
        'la approvi o la rifiuti qui.',
      get_clone_request: 'Controllare cosa hai risposto alla sua richiesta.',
    },
    onRequest: 'Approvi tu',

    requestsTitle: 'Richieste di clonazione',
    requestsLead:
      'Una richiesta attende la tua risposta 10 minuti, poi scade. Le ' +
      'richieste vengono dimenticate alla chiusura di Clone Studio.',
    requestsEmpty: 'Nessun agente ha chiesto di clonare una voce.',
    requestsLoadError: 'Impossibile caricare le richieste di clonazione.',
    requestMeta: (language, model, when) => `${language} · ${model} · ${when}`,
    review: 'Esamina',
    states: {
      pending: 'Attende te',
      cloning: 'In creazione',
      approved: 'Approvata',
      rejected: 'Rifiutata',
      failed: 'Non riuscita',
      expired: 'Scaduta',
    },
    expiresIn: (time) => `Scade tra ${time}`,
    approvedVoice: (name) => `Voce «${name}» creata`,
    approvedVoiceGone: (id) => `Voce creata (id ${id}), poi eliminata`,

    bannerPending: (name) => `Un agente chiede di clonare una voce: «${name}»`,
    bannerMore: (n) => (n === 1 ? 'e 1 altra richiesta' : `e altre ${n} richieste`),
    bannerCloning: (name) => `Creazione della voce «${name}» per un agente…`,
    bannerDone: (name) => `La voce «${name}» è pronta`,
    bannerFailed: (name) => `Non è stato possibile creare la voce «${name}»`,
    bannerRecording: 'Termina la registrazione per esaminarla.',
    deletionBanner: (n: number) =>
      n === 1 ? 'L’assistente chiede di eliminare 1 voce.' : `L’assistente chiede di eliminare ${n} voci.`,
    deletionTitle: (n: number) => (n === 1 ? 'Eliminare 1 voce?' : `Eliminare ${n} voci?`),
    deletionConfirm: (n: number) => (n === 1 ? 'Elimina la voce' : `Elimina ${n} voci`),
    deletionKeep: 'Tienile',
    deletionBody:
      'L’assistente ha chiesto di eliminare queste voci. La sua voce non ' +
      'viene mai eliminata. Gli audio già generati restano. Non si può ' +
      'annullare.',
    deletionDone: (n: number) => (n === 1 ? '1 voce eliminata.' : `${n} voci eliminate.`),
    deletionKept: (name: string) => `«${name}» è stata tenuta: è la voce dell’assistente.`,
    deletionFailed: (list: string) => `Non eliminate: ${list}.`,
    installKindVoice: 'modello vocale (sintesi vocale)',
    installLanguages: (list: string) => 'Lingue: ' + list + '.',
    installPresetsOnly: 'Senza token Hugging Face si installano solo le voci pronte; aggiungi un token nelle Impostazioni e reinstallalo per clonare.',
    installCloningToo: 'Installa anche la clonazione (token necessario)',
    installPresetsOnlyConfirm: (s: string) => `Installa solo le voci pronte (${s})`,
    installWithCloning: 'Il tuo token Hugging Face serve per i file di clonazione protetti.',
    installRuntime: (runtime: string, size: string) => `Richiede il motore ${runtime} (${size}), installato subito prima.`,
    installGatePage: 'I file di clonazione sono protetti: accetta le condizioni dell’autore con il tuo account Hugging Face nella pagina del modello (link sopra).',
    installGateTerms: 'Condizioni dell’autore (in inglese):',
    installKindStt: 'modello di trascrizione',
    installPhases: {
      preparing: 'Preparazione',
      downloading: 'Download dei file',
      installing: 'Installazione delle dipendenze',
      finishing: 'Completamento',
      cancelled: 'Installazione annullata',
    },
    installRunning: (name: string) => `Installazione di ${name}…`,
    installBanner: (name: string, size: string) => `L’assistente chiede di installare ${name} (${size}).`,
    useBanner: (name: string) => `L’assistente chiede di usare ${name}.`,
    installDoneUsed: (name: string) => `${name} è installato e in uso.`,
    installDone: (name: string) => `${name} è installato.`,
    installTitle: (name: string) => `Installare ${name}?`,
    useTitle: (name: string) => `Usare ${name}?`,
    installHide: 'Nascondi',
    installRefuse: 'Non ora',
    offerAfterInstall: 'Dopo l’installazione potrai scegliere se usarlo.',
    acceptDownload: (licence: string, size: string) => `Accetta la licenza ${licence} e scarica (${size})`,
    installConfirm: (size: string) => `Scarica (${size})`,
    useConfirm: 'Usalo',
    installBody: (kind: string, licence: string) => `Un ${kind}, licenza ${licence}, scaricato su questo computer.`,
    installUseVoice: 'Poi diventerà il modello predefinito per le nuove voci.',
    installUseStt: 'Poi diventerà il modello di trascrizione in uso.',
    installFailed: (name: string, error: string) =>
      `Impossibile installare ${name}: ${error} Il download riprende dalla schermata Modelli.`,
    show: 'Mostra',
    dismiss: 'Chiudi',
    expiredNotice: (name) =>
      `La richiesta di clonare «${name}» è scaduta prima della tua risposta. ` +
      'L’agente può chiederlo di nuovo.',

    dialogTitle: 'Un agente chiede di clonare una voce',
    dialogCount: (n, total) => `Richiesta ${n} di ${total}`,
    dialogWho:
      'L’assistente di Clone Studio, o un agente IA di questo computer ' +
      'collegato tramite l’accesso locale, chiede di clonare la voce di ' +
      'questa registrazione.',
    dialogWarning:
      'Potrebbe essere la voce di qualcun altro. Ascoltala. Approva solo se è ' +
      'la tua voce, o se quella persona ti ha dato il permesso di clonarla.',
    fieldName: 'Nome proposto',
    fieldLanguage: 'Lingua',
    fieldModel: 'Modello',
    fieldFile: 'File audio',
    fieldDuration: 'Durata',
    fieldTranscript: 'Ciò che viene detto, secondo l’agente',
    transcriptNone:
      'Nessun testo fornito: il riconoscimento vocale lo scriverà se approvi.',
    transcriptNotNeeded: 'Nessun testo fornito; a questo modello non serve.',
    cutNote: 'Per la voce vengono tenuti solo i primi 10 secondi circa di parlato.',
    timeLeft: (time) => `Scade tra ${time}`,
    listen: 'Ascolta',
    stopListening: 'Ferma',
    listenDuringRecording: 'Non durante una registrazione.',
    modelNotInstalled: (model) =>
      `${model} non è installato. Installalo da Modelli, poi torna qui prima ` +
      'che la richiesta scada.',
    consent:
      'È la mia voce, oppure la persona che parla in questa registrazione mi ' +
      'ha dato il permesso di clonare la sua voce.',
    consentNeeded: 'Seleziona la casella qui sopra per approvare.',
    approve: 'Approva e clona',
    reject: 'Rifiuta',
    later: 'Decidi dopo',
    otherCloning: 'Si sta creando un’altra voce. Attendi che finisca.',
    cloningTitle: (name) => `Creazione di «${name}»`,
    doneTitle: (name) => `«${name}» è pronta`,
    doneBody:
      'La voce è in Voci. L’agente ora può parlare con essa; ne scopre l’id ' +
      'quando controlla la sua richiesta.',
    failedTitle: 'Non è stato possibile creare la voce',
    failedBody: 'La richiesta è chiusa. L’agente può chiederlo di nuovo.',
    openVoices: 'Apri Voci',
    next: 'Richiesta successiva',
  },

  brain: {
    lead:
      'Scegli dove pensa l’assistente. Ascoltare e parlare restano sempre su ' +
      'questo computer; solo il pensiero può essere svolto da un servizio online.',
    loadError: 'Impossibile leggere le impostazioni dell’assistente.',
    setupNeedsStt: 'Scegli una scheda o installa un modello di trascrizione per rispondere a voce.',
    resumeSetup: 'Continua la configurazione',
    setupTitle: 'Configura l’assistente',
    setupLead:
      'L’assistente ha bisogno di un modello linguistico per capirti e ' +
      'risponderti. Può funzionare su questo computer, oppure su un servizio ' +
      'online presso cui hai un account.',
    setupInChat: 'Completa la configurazione nella scheda Conversazione.',
    readyTitle: 'L’assistente è pronto',
    readyBody: 'Puoi cambiare queste scelte in seguito in Impostazioni.',
    start: 'Inizia la conversazione',
    providerSection: 'Fornitore di intelligenza',
    sideLocal: 'Su questo computer',
    sideLocalHint:
      'Privato: niente lascia questo computer. Un download di 6-7 GB, e ' +
      '8-9 GB di memoria mentre pensa.',
    sideHosted: 'Un modello online',
    sideHostedHint:
      "Claude, ChatGPT o un altro servizio, con la tua chiave API, oppure tramite Claude Code o Codex con il tuo abbonamento. I tuoi messaggi gli vengono inviati; l’audio mai.",
    providerLabel: 'Servizio',
    providerNames: {
      local: 'Modello locale',
      anthropic: 'Claude (Anthropic)',
      openai: 'ChatGPT (OpenAI)',
      google: 'Gemini (Google)',
      custom: 'Endpoint personalizzato',
      'claude-cli': "Claude Code (il tuo accesso)",
      'codex-cli': "Codex (il tuo accesso)",
      'agy-cli': "Antigravity (il tuo accesso)",
      'opencode-cli': "opencode (i suoi provider)",
    },
    onThisComputer: 'su questo computer',
    use: (name) => `Usa ${name}`,
    isActive: (name) => `${name} è l’intelligenza dell’assistente.`,
    activeButMissing: (reason) => `In uso, ma non pronto: ${reason}`,
    missing: {
      cli: "il programma deve essere installato e con l’accesso effettuato (vedi sopra).",
      'runtime-unsupported': 'i modelli locali non possono funzionare su questo computer.',
      'local-model': 'installa un modello qui sotto.',
      'base-url': 'inserisci l’indirizzo dell’endpoint.',
      'api-key': 'inserisci una chiave API.',
      model: 'scegli un modello.',
    },

    unsupportedTitle: 'I modelli locali non sono disponibili su questo computer',
    unsupportedBody:
      'Clone Studio non ha ancora un motore locale per questo sistema. ' +
      'Scegli invece un modello online.',
    localMemory:
      'Un modello locale ha bisogno di 8-9 GB di memoria mentre pensa, quindi ' +
      'non può restare in memoria accanto al modello vocale OmniVoice: uno ' +
      'viene rimosso dalla memoria mentre l’altro lavora. Per avere risposte ' +
      'rapide, fai parlare l’assistente con una voce ZONOS3-Mini, che ci sta ' +
      'accanto.',
    localSpeed:
      'La velocità dipende da questo computer: la prima risposta attende ' +
      'qualche secondo il caricamento del modello, che viene rimosso dalla ' +
      'memoria dopo 5 minuti di inattività.',
    recommended: 'Consigliato',
    inMemory: 'In memoria',
    modelDownloadSize: (size) => `Download di ${size}`,
    modelMemory: (size) => `${size} di memoria`,
    modelContext: (tokens) => `${tokens} tokens di contesto`,
    otherDownload: 'È in corso il download di un altro modello; attendi che finisca.',
    removeDuringDownload: 'Non durante il download di un modello.',
    downloadTitle: (name) => `Scaricare ${name}?`,
    downloadBody: (size, memory, runtime) =>
      `Verranno scaricati ${size}, più il motore llama.cpp (${runtime}) la ` +
      `prima volta. Mentre pensa, il modello usa ${memory} di ` +
      'memoria. Il download può essere annullato e ripreso in seguito.',
    removeSelectedBody: (size) =>
      `Il suo file (${size}) viene cancellato da questo computer. È il modello ` +
      'in uso: l’assistente non può rispondere in locale finché non ne viene ' +
      'installato e scelto un altro.',
    runtimeInstalled: (build, size) =>
      `Motore llama.cpp ${build} installato (${size}).`,
    runtimeMissing: (runtime) => `Il motore llama.cpp (${runtime}) viene scaricato con il primo modello.`,
    unload: 'Libera subito la memoria',
    thinking: 'Ragionamento',
    thinkingOff: 'Ragionamento disattivato',
    thinkingOn: 'Ragionamento attivo',
    thinkingOffHint: 'Disattivato: risponde prima (consigliato)',
    thinkingOnHint: 'Attivo: ragiona prima di rispondere, più lento',

    baseUrl: 'Indirizzo dell’endpoint',
    vision: 'Il modello legge le immagini',
    visionHint:
      'Attivalo solo se il modello di questo servizio accetta immagini: le immagini incollate nella vista dell’assistente gli vengono allora inviate.',
    baseUrlHint:
      'La base di un’API compatibile con OpenAI, per esempio ' +
      'https://host/v1. È richiesto https, tranne su questo computer (localhost).',
    apiKey: 'Chiave API',
    apiKeyOptional: 'Chiave API (se l’endpoint ne richiede una)',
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
      'Conservata nelle impostazioni su questo computer e inviata solo a ' +
      'questo servizio. Non viene mai più mostrata per intero.',
    cliTitle: "Programma",
    cliHint:
      "Clone Studio avvia questo programma con il tuo accesso (il tuo abbonamento): nessuna chiave API qui. Usa i limiti di utilizzo del tuo abbonamento, non crediti API.",
    cliFound: (path, version) =>
      `Trovato: ${path}, versione ${version}.`,
    cliAccount: (account) => `Accesso effettuato (${account}).`,
    cliAccountUnknown: "Non è stato possibile verificare l’accesso; lo dirà la prima risposta.",
    cliInstallGuide: (program) => `Guida all’installazione di ${program}`,
    cliNotFound: (program) =>
      `Il comando ${program} non è stato trovato. Installalo, oppure inserisci qui sotto il suo percorso completo.`,
    cliTooOld: (found, minimum, update) =>
      `La versione ${found} è troppo vecchia: Clone Studio richiede la ${minimum} o successiva. Esegui ${update} in un terminale.`,
    cliUntested: (found, tested, install) =>
      `La versione ${found} non è stata testata con Clone Studio: è accettata solo la ${tested}. Esegua ${install} in un terminale.`,
    cliSignedOut: (command) =>
      `Accesso non effettuato. Apri un terminale, esegui ${command} e accedi, poi prova di nuovo.`,
    cliPath: "Percorso del programma (facoltativo)",
    cliPathPlaceholder: "Trovato automaticamente",
    cliPathHint: "Solo se è installato in un posto insolito: il suo percorso completo.",
    modelListCliAliases:
      "I modelli di Claude Code per nome e versione; il nome breve che gli viene passato segue gli aggiornamenti di Claude Code. Si può digitare qualsiasi altro identificativo di modello.",
    /** One per model note key (`ProviderModel.noteKey`): Claude Code's own descriptions. */
    modelRecommended: "Consigliato per la conversazione",
    modelSpeedHint:
      "I modelli più lenti rispondono più tardi: quello consigliato offre il miglior equilibrio tra tempo di risposta e intelligenza per una conversazione.",
    modelNotes: {
      fastest: "Il più veloce per risposte brevi",
      efficient: "Il più efficiente per compiti semplici",
      everyday: "Per lavori complessi e di tutti i giorni",
      toughest: "Per le sfide più difficili",
      earlier: "Versione precedente",
    },
    privacyAgent: {
      'claude-code':
        "Claude Code è l’agente di programmazione di Anthropic. Qui funziona con tutti gli strumenti integrati disattivati (niente comandi, niente accesso ai file, niente web) e può usare solo gli strumenti di Clone Studio.",
      codex:
        "Codex è l’agente di programmazione di OpenAI. Qui funziona con tutti gli strumenti integrati disattivati (niente comandi, niente accesso ai file, niente web), nella sua sandbox in sola lettura, e può usare solo gli strumenti di Clone Studio.",
      antigravity:
        "Antigravity CLI è l’agente di programmazione di Google. Qui funziona con tutti gli strumenti integrati disattivati (niente comandi, niente accesso ai file, niente web) e può usare solo gli strumenti di Clone Studio.",
    },
    privacyCliTerms: "L’invio avviene secondo i termini e la politica sui dati del tuo abbonamento.",
    privacyCliHistory:
      "Il programma conserva anche una propria traccia di queste conversazioni su questo computer, nella sua cartella (~/.claude, ~/.codex o ~/.gemini).",
    apiKeySaved: (hint) => `Chiave salvata: ${hint}`,
    apiKeyReplace: 'Sostituisci',
    apiKeyClear: 'Rimuovi la chiave',
    apiKeyClearTitle: 'Rimuovere la chiave API?',
    apiKeyClearBody:
      'L’assistente non può più usare questo servizio finché non inserisci ' +
      'di nuovo una chiave.',
    test: 'Verifica la connessione',
    testOk: 'Connesso',
    testFailed: 'La connessione non è riuscita',
    testOkBody: (models, ms) =>
      [
        models !== null ? `modelli disponibili: ${models}` : null,
        ms !== null ? `risposta in ${ms} ms` : null,
      ]
        .filter(Boolean)
        .join(', ') || 'Il servizio ha accettato la chiave.',
    model: 'Modello',
    modelChoose: 'Scegli…',
    modelOther: 'Un altro modello (scrivi il suo id)…',
    modelPlaceholder: 'Id del modello',
    modelBackToList: 'Torna all’elenco',
    modelRefresh: 'Aggiorna l’elenco dei modelli',
    apply: 'Applica',
    modelListFetched: (n, when) => `Modelli elencati dal servizio: ${n}, ${when}.`,
    modelListSuggested: 'Modelli suggeriti; aggiorna per elencare quelli del tuo account.',
    modelListNeedsKey: 'Inserisci una chiave API per elencare i modelli del tuo account.',
    modelListNeedsUrl: 'Inserisci l’indirizzo dell’endpoint per elencarne i modelli.',
    modelListError: (reason) => `Impossibile ottenere l’elenco: ${reason}`,
    effort: 'Impegno',
    effortHint: 'Più impegno può dare risposte migliori, ma più lente e costose.',
    effortDefault: (level) => `Predefinito del modello (${level})`,
    effortDefaultUnknown: 'Predefinito del modello',
    effortShort: (level) => `impegno ${level}`,
    effortUnverified: 'Non verificato',
    effortUnverifiedHint:
      'Il servizio non indica quali livelli accetta questo modello: alcuni ' +
      'potrebbero essere rifiutati, e la risposta fallisce allora con un ' +
      'errore chiaro.',
    effortLevels: {
      none: 'nessuno',
      minimal: 'minimo',
      low: 'basso',
      medium: 'medio',
      high: 'alto',
      xhigh: 'molto alto',
      max: 'massimo',
    },

    privacyLocal: 'Questo endpoint è su questo computer: niente lo lascia.',
    privacyTitle: (where) => `Cosa riceve ${where}`,
    privacyLead: (where) =>
      'Con questo servizio, il modello linguistico dell’assistente funziona ' +
      `sui server di ${where}. Per risponderti, riceve:`,
    privacySent: {
      conversation: 'Ciò che scrivi e ciò che l’assistente risponde.',
      transcriptions:
        'Il testo di ciò che dici e dei file audio che l’assistente ' +
        'trascrive (mai l’audio stesso).',
      'voice-list':
        'I nomi e le lingue delle tue voci (nessuna registrazione, nessun ' +
        'percorso di file).',
      'tool-results':
        'Ciò che restituiscono gli strumenti dell’app: elenchi di voci e ' +
        'modelli, trascrizioni, lo stato delle richieste di clonazione, i ' +
        'percorsi di file che menzioni, dove sono installati i modelli ' +
        'vocali su questo computer.',
      pasted: 'Ciò che incolli o trascini nella vista dell’assistente: testi e immagini.',
      guides: 'Le guide alle attività usate per una richiesta (incluse o tue).',
      instructions: 'Le istruzioni dell’assistente (il suo prompt di sistema).',
    },
    privacyNeverTitle: 'Non riceve mai:',
    privacyNever: {
      audio:
        'L’audio: le tue registrazioni, le tue voci e il parlato che ' +
        'producono. Il riconoscimento vocale e la sintesi restano su questo ' +
        'computer.',
      'api-keys-of-other-providers': 'Le chiavi API degli altri servizi.',
    },
    privacyGoogleFreeTier:
      'Con il livello gratuito di Google (una chiave senza fatturazione), Google usa ciò che riceve e le risposte per fornire, migliorare e sviluppare i suoi prodotti, e persone di Google possono leggerli: non inviare informazioni sensibili, riservate o personali. Con la fatturazione attiva (livello a pagamento), Google non li usa per migliorare i suoi prodotti e li conserva solo per un tempo limitato.',
    privacyTerms:
      'A ciò che riceve si applicano i termini e la politica sui dati del ' +
      'servizio stesso.',

    languageTitle: 'Lingua',
    language: 'L’assistente parla',
    languageHint:
      'La lingua delle sue istruzioni, e quella che ascolta quando gli ' +
      'parli.',
    handsFreeTitle: 'Conversazione a mani libere',
    handsFreeLead:
      'Si attiva con l’interruttore Mani libere, accanto al campo del ' +
      'messaggio. Il rilevatore vocale (0,9 MB) viene scaricato la prima volta.',
    responsiveness: 'Rispondere dopo una pausa di',
    responsivenessNames: {
      quick: 'Rapida (0,5 s)',
      balanced: 'Equilibrata (0,7 s)',
      patient: 'Paziente (1,1 s)',
    },
    responsivenessHints: {
      quick: 'Risponde prima; un’esitazione può spezzare la frase in due.',
      balanced: 'La pausa abituale a fine frase.',
      patient: 'Se fa pause per riflettere a metà frase.',
    },
    interruption: 'Interrompere con la voce',
    interruptionNames: {
      off: 'Disattivato',
      speakers: 'Con gli altoparlanti',
      headphones: 'Con le cuffie',
    },
    interruptionHint:
      'Parli mentre l’assistente risponde per interromperlo; «stop» da solo lo ' +
      'fa solo tacere. Con gli altoparlanti, la cancellazione dell’eco toglie ' +
      'la sua voce dal microfono; con le cuffie non c’è nulla da togliere. ' +
      'Disattivato, non la sente finché non ha finito.',
    atLaunch: 'Attivare mani libere all’avvio di Clone Studio',
    atLaunchHint: 'Il microfono si apre allora appena l’app si avvia.',
    otherSounds: 'Ignora l\'audio degli altri programmi',
  },

  chat: {
    pauseAssistant: 'Metti in pausa',
    usingVoice: (name: string) => `Uso della voce ${name}`,
    clearActiveVoice: 'Smetti di usare questa voce',
    resumeListening: 'Riprendi l’ascolto',
    tabChat: 'Conversazione',
    tabBrain: 'Impostazioni',
    tabAgents: 'Accesso per gli agenti',
    loadError: 'Impossibile caricare la conversazione.',
    openSettings: 'Apri le impostazioni',

    voiceLabel: 'Risposte dette da',
    voiceAuto: 'Automatica',
    voiceFast: 'veloce',
    voiceSlow: 'più lenta',
    voiceNotInstalled: 'modello non installato',
    speakAnswers: 'Leggi le risposte ad alta voce',
    voiceSlowWarning: (name) =>
      `«${name}» è una voce OmniVoice: con il modello locale, ogni risposta ` +
      'attende qualche secondo in più mentre i modelli si alternano in memoria.',
    noVoice: 'Ancora nessuna voce: le risposte sono mostrate solo come testo.',
    slowVoiceTitle: (name) => `Parlare con «${name}»?`,
    slowVoiceBody:
      'Questa voce usa OmniVoice, che non può restare in memoria accanto al ' +
      'modello linguistico locale. Ogni risposta attende allora qualche ' +
      'secondo in più mentre un modello viene rimosso dalla memoria e l’altro ' +
      'caricato. Una voce ZONOS3-Mini lo evita.',
    slowVoiceConfirm: 'Usa comunque questa voce',

    tools: {
      list_voices: 'Elenco delle tue voci',
      list_models: 'Controllo dei modelli installati',
      speak: 'Parla con una voce',
      stop_speaking: 'Interruzione del parlato',
      transcribe_file: 'Trascrizione di un file audio',
      listen: 'Ascolto del microfono',
      request_voice_clone: 'Ha chiesto di clonare una voce',
      get_clone_request: 'Controllo di una richiesta di clonazione',
      request_voice_deletion: 'Chiesto di eliminare voci',
      request_model_install: 'Chiesto di installare un modello',
    },

    retry: 'Riprova',

    errors: {
      'not-configured': 'L’assistente non è configurato del tutto per questo servizio.',
      auth: 'La chiave API è stata rifiutata.',
      'permission-denied': 'Questa chiave non è autorizzata a usare questo modello.',
      'model-not-found': 'Questo modello non esiste, oppure il tuo account non può usarlo.',
      'unsupported-effort': 'Questo modello non accetta il livello di impegno scelto.',
      'invalid-request': 'Il servizio ha rifiutato la richiesta.',
      'rate-limited': 'Troppe richieste per il momento.',
      'quota-exceeded': 'Credito esaurito, oppure è stato raggiunto il limite di spesa.',
      overloaded: 'Il servizio è sovraccarico.',
      server: 'Il servizio non è riuscito a rispondere.',
      network: 'Impossibile raggiungere il servizio. Controlla la connessione a internet.',
      timeout: 'Il servizio ha impiegato troppo tempo a rispondere.',
      interrupted: 'La connessione si è interrotta a metà della risposta.',
      cancelled: 'Interrotto.',
      'local-model': 'Il modello locale non è installato, oppure non è riuscito ad avviarsi.',
      'insufficient-memory':
        'Memoria libera insufficiente per caricare il modello locale. Chiudi alcune app o usa un modello ospitato.',
      protocol: 'Impossibile leggere la risposta.',
      refusal: 'Il modello ha rifiutato questa richiesta.',
      'max-tokens': 'La risposta è stata troncata: ha raggiunto il limite di lunghezza.',
      transcription: 'Il riconoscimento vocale non è riuscito.',
      audio: 'Impossibile usare il microfono.',
      'cli-not-found':
        "Il programma a riga di comando non è stato trovato su questo computer.",
      'cli-not-logged-in':
        "Il programma a riga di comando non ha effettuato l’accesso: accedi da un terminale, poi riprova.",
      'cli-too-old':
        "Il programma a riga di comando è troppo vecchio: aggiornalo.",
      'cli-untested':
        "Questa versione del programma da riga di comando non è stata testata con Clone Studio: installi quella testata.",
      'cli-unsafe':
        "Fermato per sicurezza: il programma ha tentato di fare altro che usare gli strumenti di Clone Studio.",
    },
  },

  assistantVoice: {
    title: 'Voce dell’assistente',
    lead:
      'Una voce appartiene al modello di sintesi che l’ha creata, quindi ' +
      'scegliere un modello restringe le voci disponibili.',
    modelLegend: 'Modello vocale',
    autoSub: 'L’assistente sceglie una voce, preferibilmente una veloce.',
    voiceCount: (n) =>
      n === 0 ? 'Ancora nessuna voce' : n === 1 ? '1 delle tue voci' : `${n} delle tue voci`,
    notInstalled: 'non installato',
    fast: 'veloce per l’assistente',
    slow: 'più lento con il modello locale',
    noVoiceHint: 'Crea una voce con questo modello in Voci per usarlo qui.',
    notInstalledHint: 'Installalo in Modelli per usarlo qui.',
    voiceLegend: 'Voce',
    autoNow: (name, detail) =>
      `Per ora l’assistente parla con «${name}» (${detail}). Scegli un modello ` +
      'per scegliere tu la voce.',
    inUse: 'in uso',
    pickedCurrent: (name) => `Resta «${name}», la voce che l’assistente usava già.`,
    pickedRecent: (name) =>
      `Passato a «${name}», la voce di questo modello con cui hai generato per ultima.`,
    pickedNewest: (name) => `Passato a «${name}», la voce più recente di questo modello.`,
  },

  // Projects screen (projects branch).
  projects: {
    title: 'Progetti',
    lead: 'Ciò su cui hai lavorato con l’assistente, l’ultimo usato per primo. Riprendine uno per lavorarci di nuovo con la sua intelligenza.',
    errorTitle: 'Progetti',
    emptyTitle: 'Ancora nessun progetto',
    empty: 'Avviane uno a voce: di’ «avvia un nuovo progetto» e poi cosa vuoi fare, oppure «voglio lavorare su Clone Studio». L’assistente chiede con quale LLM lavorare.',
    current: 'Attuale',
    brain: (brain: string) => 'Con ' + brain + '',
    lastUsed: (when: string) => 'usato ' + when + '',
    noCode: 'Nessun repository associato al momento. Scegli un repository per avviare attività di codice in una sessione separata.',
    resume: 'Riprendi',
    remove: 'Rimuovi',
    removeTitle: (name: string) => 'Rimuovere «' + name + '»?',
    removeBody: 'Il progetto esce da questo elenco. I file e la cronologia del programma del fornitore restano.',
    removeConfirm: 'Rimuovi',
    chooseRepo: "Scegli repository",
    repoAttached: (path: string) => 'Repository: ' + path,
    startTask: "Nuova attività",
    taskGoalPlaceholder: "Descrivi cosa deve sviluppare o correggere l’agente…",
    launchTask: "Avvia",
    cancelTask: "Annulla",
    tasksTitle: "Posta sviluppo",
    tasksEmpty: "Nessuna attività in background.",
    allowOnce: "Consenti una volta",
    deny: "Rifiuta",
    replyPlaceholder: "Rispondi a questa attività…",
    sendReply: "Invia",
    merge: "Unisci",
    keepBranch: "Mantieni branch",
    discard: "Scarta",
    settleConfirmTitle: (title: string) => 'Chiudere «' + title + '»?',
    settleMergeBody: "Unisce questo branch nel branch corrente e rimuove il worktree.",
    settleDiscardBody: "Elimina questo worktree e il relativo branch locale.",
    diffStats: (commits: number, files: number, ins: number, del: number) => commits + ' commit · ' + files + ' file · +' + ins + ' -' + del,
    voiceHint: 'Di’: «avvia un progetto» o «riprendi il progetto …» per avviare o riprendere un progetto a voce.',
    providersUsed: (list: string) => 'Provider utilizzati: ' + list,
    resumeReady: (program: string) => 'Sessione salvata (' + program + ')',
    quotaRemaining: (detail: string) => 'Quota residua: ' + detail,
    quotaLowTitle: 'Quota residua bassa',
    quotaLowBody: (provider: string, pct: number) => provider + ' ha solo il ' + pct + '% di quota rimasta. Valuta di passare a un altro provider.',
    quotaLowGeneric: (provider: string) => 'La quota residua per ' + provider + ' è bassa. Valuta di passare a un altro provider.',
    quotaWindowFiveHour: '5 h',
    quotaWindowWeekly: 'settimana',
    composerPlaceholder: 'Descrivi o detta ciò che vuoi fare su questo progetto…',
    composerContinuePlaceholder: 'Continua con l’agente o detta il passo successivo…',
    composerHint: 'Invio per inviare · Maiusc+Invio per andare a capo',
    repoRequiredTitle: 'Scegli prima una cartella Git',
    repoRequiredBody: 'Associa il repository Git locale di questo progetto così l’agente può leggere e modificare il codice in un branch separato.',
    changeRepo: 'Cambia cartella',
    dictate: 'Detta',
    stopDictate: 'Ferma',
    transcribing: 'Trascrizione…',
    send: 'Invia',
    policySupervised: 'Chiedi conferma',
    policyAuto: 'Auto nel branch',
    continuingSession: 'Continuazione della sessione attiva',
    newBranch: 'Nuovo branch',
    openChat: 'Apri conversazione',
    activityTitle: 'Attività del progetto',
    otherProjectsActivity: 'Altri progetti',
    statusQueued: 'In coda',
    statusRunning: 'In corso',
    statusNeedsInput: 'Richiede approvazione',
    statusDone: 'Completato',
    statusFailed: 'Errore',
    statusSettled: 'Chiuso',
    newProject: 'Nuovo progetto',
    allProjects: 'Tutti i progetti',
    openProject: 'Apri',
    projectNameLabel: 'Nome del progetto',
    projectNamePlaceholder: 'Es. Clone Studio, Restyling sito…',
    projectGoalLabel: 'Obiettivo (facoltativo)',
    projectGoalPlaceholder: 'Di cosa tratta questo progetto?',
    projectProviderLabel: 'Provider',
    projectModelLabel: 'Modello',
    create: 'Crea',
    noReadyProvider: 'Nessun provider è pronto. Configurane prima uno nelle impostazioni dell’assistente.',
  },

  artifacts: {
    title: 'Artefatti',
    lead:
      'Tutto ciò che Clone Studio conserva su questo computer: i modelli, i ' +
      'programmi che li eseguono, le tue voci e i tuoi audio. Niente viene ' +
      'salvato altrove.',
    dataDir: 'Cartella dei dati dell’app',
    total: 'Totale su disco',
    totalNote:
      'L’ambiente Python e la cache dei pacchetti condividono dei file, ' +
      'quindi il totale può superare lo spazio realmente occupato.',
    refresh: 'Aggiorna',
    measuring: 'Calcolo dello spazio su disco…',
    loadErrorTitle: 'Impossibile elencare i file',
    kinds: {
      model: 'Modelli',
      runtime: 'Ambienti di esecuzione',
      'user-data': 'I tuoi dati',
      cache: 'Cache',
    },
    names: {
      'omnivoice-model': 'OmniVoice (pesi del modello)',
      'whisper-model': 'Whisper (riconoscimento vocale)',
      'parakeet-model': 'Parakeet (riconoscimento vocale)',
      'qwen3-asr-model': 'Qwen3-ASR (riconoscimento vocale)',
      'voxtral-model': 'Voxtral (riconoscimento vocale)',
      'nemotron-model': 'Nemotron (riconoscimento vocale)',
      'cohere-model': 'Cohere Transcribe (riconoscimento vocale)',
      'granite-model': 'IBM Granite Speech (riconoscimento vocale)',
      'canary-qwen-model': 'NVIDIA Canary-Qwen (riconoscimento vocale)',
      'vad-model': 'Silero VAD (rilevamento vocale, mani libere)',
      'zonos3-mini-model': 'ZONOS3-Mini (pesi del modello)',
      'chatterbox-model': 'Chatterbox (pesi del modello)',
      'audiocpp-model': 'Voxtral TTS, Ming, Breeze (pesi del modello)',
      'llm-model': 'Modelli linguistici dell’assistente',
      'cleaner-model': 'Modelli di pulizia dell’audio',
      'separator-model': 'Modelli di separazione delle voci',
      'diarize-model': 'Modello del parlato sovrapposto',
      'owner-voice': "La sua impronta vocale e le frasi registrate",
      'speaker-model': "Modello di riconoscimento del parlante",
      'tts-models': 'Modelli vocali aggiunti (Kokoro, Chatterbox, Qwen3-TTS…)',
      'tts-envs': 'Ambienti Python dei modelli vocali aggiunti',
      'python-env': 'Ambiente Python (OmniVoice)',
      uv: 'uv (installer Python)',
      python: 'Python',
      'zonos3-mini-runtime': 'Motore ZONOS3-Mini',
      'chatterbox-runtime': 'Motore Chatterbox',
      'audiocpp-runtime': 'Motore audio.cpp',
      'llama-runtime': 'Motore llama.cpp (assistente)',
      'yt-dlp': 'yt-dlp (download video)',
      voices: 'Profili vocali',
      generated: 'Audio generati',
      settings: 'Impostazioni',
      cache: 'Cache di download e librerie',
      recordings: 'Registrazioni in corso',
      downloads: 'Memoria dei download (audio dei video, voci isolate)',
      guides: 'Le tue guide alle attività',
      languages: 'Le tue correzioni di lingua',
      catalogue: 'Le tue schede del catalogo dei modelli',
      stats: 'Tempi di clonazioni e generazioni',
      'messaging-sites': 'I tuoi servizi di messaggistica',
    },
    notInstalled: 'Non installato',
    incomplete: (size: string) => `Incompleto · ${size}`,
    empty: 'Vuoto',
    reveal: 'Mostra nella cartella',
    copy: 'Copia il percorso',
    copied: 'Percorso copiato',
    copyFailed: 'Impossibile copiare il percorso.',
    revealErrorTitle: 'Impossibile mostrare questo elemento',
    /** The download memory's row: links remembered. */
    sources: (n: number) => `${n} ${n === 1 ? 'link ricordato' : 'link ricordati'}`,
    build: (backend: string) => `Variante: ${backend}`,
    buildCpu: 'Variante: solo processore',
    buildUntested: 'Non ancora provata su questo tipo di computer.',
    overCap: 'Un solo video supera lo spazio impostato: resta finché non viene sostituito.',
  },
  presence: {
    states: {
      idle: 'in attesa',
      paused: 'ascolto in pausa',
      sleeping: 'a riposo, ascolta solo il suo nome',
      armed: 'in attesa della tua voce',
      loading: 'in avvio',
      listening: 'ti sta ascoltando',
      working: 'sta elaborando la tua richiesta',
      speaking: 'sta parlando',
    },
    styleLabel: 'Stile visivo',
    styles: {
      ring: 'Anello',
      bars: 'Barre',
      wave: 'Onda',
      orb: 'Sfera',
      prism: 'Prisma',
    },
  },
  /** The stage inside the Assistant's Conversation tab, and its settings. */
  stagePanel: {
    frameTitle: 'L’assistente',
    presenceTitle: 'L’animazione vocale dell’assistente',
    starting: 'L’assistente si sta avviando…',
    offTitle: 'La scena è disattivata',
    offBody: 'L’assistente si mostra sulla scena, una pagina che l’app serve su questo computer. È disattivata nelle impostazioni.',
    failedTitle: 'La scena non si è avviata',
    /** `reason` comes from the app, in English. */
    failedBody: (reason: string) => `Non è stato possibile servire la pagina dell’assistente: ${reason}`,
    retry: 'Riprova',
    openSettings: 'Apri le impostazioni',
    section: 'Scena',
    enabled: 'Mostra la scena dell’assistente',
    enabledHelp: 'La pagina dell’assistente, servita solo su questo computer: la scheda Conversazione o una finestra del browser.',
    surface: 'Mostra la scena',
    surfaceHelp: 'Dove «mostrati» porta l’assistente.',
    surfaces: {
      app: 'In questa finestra',
      browser: 'In una finestra del browser',
    },
    port: 'Porta della scena',
    token: 'Token della scena',
    tokenGenerated: 'Generato dall’app e dato solo alla pagina della scena.',
    captions: 'Mostra la conversazione come testo',
    captionsHelp: 'Sottotitoli in diretta sulla scena: ciò che dici e ciò che risponde l’assistente. Disattivato, nessun testo è mostrato a meno che tu non lo chieda («mostra il testo»).',
    showIgnored: 'Mostra perché una frase viene ignorata',
    showIgnoredHelp: 'Quando l’assistente sente qualcosa e non agisce (non è la sua voce, troppo breve, la propria voce, in pausa…), una breve riga dice perché per qualche secondo. Mai ciò che è stato detto.',
    ignoredDetail: 'Aggiungi il punteggio e la regola (taratura)',
    ignoredDetailHelp: 'Per tarare il filtro vocale: la riga indica anche il punteggio della voce e la regola applicata.',
    /** The line shown when something heard is ignored (`onIgnored`), by reason. */
    ignoredReasons: {
      'not-recognised': 'Voce non riconosciuta: troppo breve per essere sicuro che sia lei',
      'other-voice': 'Non era la sua voce',
      'own-voice': 'Era la mia voce',
      'clip-echo': 'Era il suono dell’estratto',
      'no-words': 'Non ho capito nessuna parola',
      asleep: (n: string) => `In pausa: dica «${n}» per svegliarmi`,
      /** Without a name (the user has not given one yet). */
      hintUnnamed: 'dica una frase più lunga',
      asleepUnnamed: 'In pausa: prema «Risveglia» per svegliarmi',
      blocked: 'Sono bloccato: vedi la spiegazione',
      busy: 'Ero occupato: lo richieda',
      'not-handled': 'L\'ho sentita ma non ne ho fatto nulla: lo ripeta',
    },
  },

  /** A web page shown in place of the assistant view (`PageView` in api.ts). */
  pageView: {
    region: 'Pagina web',
    secure: 'Connessione sicura',
    notSecure: 'Non sicura',
    /** Followed by the host's punycode (`xn--…`) form. */
    idn: 'Nome internazionale. La sua forma in rete, che distingue i nomi che si somigliano:',
    back: 'Indietro',
    forward: 'Avanti',
    reload: 'Ricarica',
    openInBrowser: 'Apri nel mio browser',
    close: 'Chiudi la pagina',
    closeTitle: 'Torna all’assistente (Esc)',
    keepSession: 'Resta connesso',
    forgetSession: 'Dimentica la sessione di questo sito',
    keepSessionHelp: (host: string) => 'Clone Studio conserverà la sessione di ' + host + ' su questo computer (cookie e dati del sito, solo per questo sito). Chi usa questa sessione del Mac potrà aprirlo già connesso.',
    sessionKept: 'Sessione conservata per questo sito. Fai clic per dimenticarla.',
    sidePanel: 'Assistente',
    collapsePanel: 'Comprimi il pannello dell’assistente',
    expandPanel: 'Espandi il pannello dell’assistente',
    resizePanel: 'Larghezza del pannello dell’assistente (frecce per cambiarla)',
    backToStep: 'Torna al passaggio',
    stepWaiting: 'Un passaggio dell’assistente attende la sua risposta.',
    loading: 'Caricamento…',
    hidden: 'La pagina è nascosta finché una finestra è aperta sopra di essa.',
    unsupported: 'La pagina vera e propria si mostra solo nell’app Clone Studio.',
    blocked: {
      private: (host: string) => `Bloccato: ${host} si trova su questo computer o nella rete locale.`,
      scheme: 'Bloccato: questo tipo di link non si apre qui.',
      credentials: 'Bloccato: gli indirizzi con una password non vengono aperti.',
      unresolved: (host: string) => `Bloccato: non è stato possibile verificare l’indirizzo di ${host}.`,
      invalid: 'Bloccato: non è un indirizzo web.',
    },
    download: 'File salvato.',
    downloadFailed: 'Impossibile salvare il file.',
    popup: 'La pagina ha chiesto una nuova finestra: si apre qui.',
    dismiss: 'Chiudi',
    /** The host, when a notice has none. */
    someSite: 'questo sito',
    tabs: 'Pagine aperte',
    /** The strip's first tab, always there: the assistant's own view. */
    assistantTab: 'Assistente',
    /** The badge of a tab a task holds. */
    tabTask: {watching: 'In osservazione', autoReplying: 'Risponde da solo', outreach: 'Invio in corso'},
    closeTab: (host: string) => `Chiudi ${host}`,
    /** `task`: the badge's text. */
    closeTaskTab: (host: string, task: string) => `Chiudi ${host}: interrompe «${task}»`,
  },

  settingsUi: {
    groups: {
      assistant: 'Assistente',
      voice: 'Voce e audio',
      models: 'Modelli',
      privacy: 'Privacy e web',
      connections: 'Connessioni',
      advanced: 'Avanzate',
    },
    advanced: 'Opzioni avanzate',
    search: 'Cerca impostazioni',
    details: 'Dettagli',
    searchResults: 'Risultati della ricerca',
    noResults: 'Nessuna impostazione corrispondente',
    voiceHint: 'Di’: «mostrami le impostazioni» o «mostrami le opzioni»',

    sections: {
      conversation: 'Nome e lingua',
      presence: 'Vista vocale',
      models: 'Modelli',
      audio: 'Dispositivi audio',
    },
    localModel: 'Modello locale',
    name: 'Nome',
    nameHelp: 'Come chiami l’assistente; non ha un nome finché non gliene dai uno. Di il suo nome e «pausa» per metterlo a riposo, e il suo nome da solo o con «svegliati» per svegliarlo.',
    spellings: 'Altre grafie del nome',
    spellingsHelp: 'Se il riconoscimento vocale scrive il nome a modo suo, aggiungi qui quella grafia.',
    acknowledgements: 'Dirlo quando va a riposo e quando si sveglia',
    greeting: 'Salutare all’avvio',
    greetingHelp: 'All’avvio di Clone Studio l’assistente carica la sua voce e saluta, così la prima risposta arriva prima.',
    interpreter: 'Capire le richieste con un modello di IA veloce',
    interpreterHelp: 'Ogni richiesta viene letta prima da un modello piccolo e veloce (Haiku di Claude Code, con il tuo abbonamento) che sceglie cosa deve fare Clone Studio; l’app lo verifica e agisce. Disattivato: le richieste vengono lette come prima.',
    atLaunchHelp: 'Il microfono si apre all’avvio di Clone Studio, una volta configurato l’assistente.',
    otherSoundsHelp: 'Con gli altoparlanti, ciò che riproducono gli altri programmi (un video, un messaggio vocale) viene tolto dal microfono come la voce dell\'assistente, così non viene scambiato per la tua voce. Solo su Windows.',
    sttModel: 'Modello di trascrizione',
    defaultVoiceModel: 'Modello per le nuove voci',
    notInstalled: 'Non installato.',
    notApplicable: 'Questo modello non ha questa impostazione.',
    regenerateOnly: 'Può solo essere sostituito.',
    localApiConfirm: 'Gli agenti su questo computer potranno parlare con le tue voci, trascrivere audio e chiederti di clonare voci.',
    save: 'Salva',
    add: 'Aggiungi',
    remove: 'Rimuovi',
    confirmTitle: 'Sei sicuro?',
    confirm: 'Continua',
    notNow: (reason: string) => `Non disponibile per ora: ${reason}`,
    reasons: {
      'no-voice': 'Nessuna voce parla ancora questa lingua.',
      'main-language': 'La voce principale parla questa lingua.',
      'automatic': 'Creata dall’app con la voce dell’assistente; niente da impostare.',
      'page-bar': 'Scelto sito per sito con «Resta connesso» nella barra della pagina.',
      'guides-files': 'Si modificano come file nella cartella delle guide; le modifiche valgono dalla richiesta successiva.',
      'language-files': 'Si correggono come file nella cartella delle lingue; le modifiche valgono in pochi secondi.',
      'recorded-by-voice': 'Registrala con «Registra la mia voce».',
      'state': 'Questo è lo stato attuale del filtro.',
      'record-first': 'Registra prima la tua voce.',
      'no-print': 'Non c’è nessuna impronta vocale.',
    },
    userOnly: 'Solo tu puoi cambiarlo; l’assistente no.',
    changeFailed: 'La modifica non è stata fatta.',
    loadError: 'Impossibile leggere le impostazioni.',
    privacyAgreed: 'Hai accettato di inviare questi dati.',
    showDetails: 'Mostra le impostazioni',
    retry: 'Riprova',
    blocked: (reason: string) => `L’assistente non può rispondere: ${reason}`,
    railAsleep: 'Vivavoce: a riposo, ascolta solo il suo nome',
    agentSettings: 'Leggere le tue impostazioni e cambiare quelle di voce e presentazione: mai chiavi, servizi, privacy, dispositivi o modelli.',
  },
  developer: {
    title: "Modalità sviluppatore",
    help: "Scegliendo il repository si apre un ramo dedicato nella stessa cartella. L’assistente e il tuo editor condividono i file e le modifiche in corso. Il codice letto può essere inviato a Codex.",
    choose: "Scegli il repository di Clone Studio",
    close: "Esci dalla modalità sviluppatore",
    launch: "Compila e avvia la versione di prova",
    building: "Compilazione…",
    launched: "Versione di prova avviata.",
    runHelp: "Il codice del repository viene eseguito sul computer con una cartella dati separata.",
  },
  /** "My voice": the owner's name, voice print and voice filter (Assistant settings). */
  owner: {
    section: "La mia voce",
    filterSection: "Filtro vocale",
    filterOff: "Disattiva il filtro vocale",
    name: "Il suo nome",
    nameHelp: "L’assistente la chiama con questo nome.",
    voicePrint: "Impronta vocale",
    recorded: "Registrata",
    notRecorded: "Non registrata",
    assistantPrint: "Impronta della voce dell’assistente",
    assistantPrintNames: {recorded: "Registrata", pending: "In attesa", unavailable: "Non disponibile"},
    assistantPrintOn: (date: string) => `Registrata il ${date}. L’assistente conosce la propria voce e non scambia il suo eco per la tua.`,
    printOn: (date: string, model: string) => `Registrata il ${date}, modello ${model}.`,
    printWaiting: (date: string) => `Registrata il ${date}; in attesa del modello di riconoscimento del parlante.`,
    printKept: (date: string, model: string) => `Registrata il ${date}, modello ${model}: conservata, usata di nuovo quando il filtro è attivo.`,
    voiceGate: "Ascolta solo la mia voce",
    voiceGateHelp: "L’assistente ascolta allora solo la sua voce: le frasi degli altri vengono ignorate, anche quando cercano di interromperlo. È un filtro, non una serratura: una registrazione della sua voce passerebbe, e a volte una voce molto simile. La sua impronta resta su questo computer, non viene mai inviata ad alcun assistente o servizio e nessuno strumento può leggerla.",
    gateState: "Filtro vocale",
    gateHelp: {
      on: "Attivo: solo la sua voce raggiunge l’assistente; le altre voci vengono ignorate.",
      'off-disabled': "Disattivato: l’ha spento lei.",
      'off-no-profile': "Disattivato: registri prima la sua voce.",
      'off-no-model': "Disattivato: la sua voce è registrata; il filtro si attiverà quando sarà installato il modello di riconoscimento del parlante.",
      'off-needs-reenrolment': "Disattivato: il modello di riconoscimento è cambiato; registri di nuovo la sua voce.",
      'off-assistant-voice-is-yours': "Disattivato: l’assistente parla con un clone della sua stessa voce e non potrebbe distinguere la sua eco da lei. Scelga un’altra voce per l’assistente per riavere il filtro.",
      'off-enrolling': "Disattivato durante la registrazione della voce.",
    },
    gateNames: {
      on: "Attivo",
      'off-disabled': "Disattivato",
      'off-no-profile': "Disattivato: nessuna impronta",
      'off-no-model': "Disattivato: in attesa del modello",
      'off-needs-reenrolment': "Disattivato: registri di nuovo la voce",
      'off-assistant-voice-is-yours': "Disattivato: la voce dell’assistente è la sua",
      'off-enrolling': "Disattivato durante la registrazione",
    },
    strictness: "Rigore",
    strictnessHelp: "Tollerante lascia passare più frasi sue nel rumore; rigoroso rifiuta più spesso una voce simile.",
    strictnessNames: {lenient: "Tollerante", balanced: "Equilibrato", strict: "Rigoroso"},
    recordVoice: "Registra la mia voce",
    recordHelp: "Circa 30 secondi di brevi frasi da leggere, sulla scena dell’assistente.",
    deleteVoicePrint: "Elimina la mia impronta vocale",
    replay: "Ripeti la configurazione iniziale",
    replayHelp: "Mostra di nuovo i passi del primo avvio: la lingua dell’interfaccia, i modelli (quelli già installati non vengono riscaricati), la prova audio, la scelta dell’intelligenza, il suo nome, la voce dell’assistente e la registrazione della voce. Modelli, voci e impostazioni restano. Per provare una vera installazione da zero senza toccare i suoi dati, avvii l’app con --first-run.",
    replayConfirm: "I passi del primo avvio verranno mostrati di nuovo, a partire dalla schermata di installazione. Non viene eliminato nulla: modelli, voci e impostazioni restano. Ripeterli?",
  },
  storage: {
    section: "Cartella dei modelli",
    folder: "Cartella dei modelli",
    folderHelp: "Dove sono conservati i modelli scaricati, gli ambienti Python, i motori e le cache: occupano diversi gigabyte. Vuoto: nella cartella dati dell'app. Un'altra cartella (vuota, per esempio su un altro disco) si applica al prossimo avvio di Clone Studio: vengono spostati lì e l'app li raggiunge dalla sua cartella dati come prima. Le tue voci, registrazioni e impostazioni restano nella cartella dati.",
    location: "Dove sono ora",
    inDataFolder: (p: string) => `Nella cartella dati dell'app: ${p}.`,
    inModelsFolder: (p: string) => `Nella tua cartella dei modelli: ${p}.`,
    inSharedFolder: (p: string) => `Nella cartella condivisa da tutti gli account di questo computer: ${p}.`,
    installedIn: (p: string) => `Installato in ${p}`,
    free: (gb: string) => `${gb} GB liberi su quel disco.`,
    moved: (mb: string) => `Spostati a questo avvio: ${mb} MB.`,
    refused: (why: string) => `Non spostati a questo avvio: ${why}.`,
    pending: "Una modifica attende il prossimo avvio.",
    restart: "Riavvia Clone Studio per spostarli ora",
    restartTitle: "Riavviare per spostare i modelli?",
    restartBody: "Clone Studio si chiude e si riapre; all'avvio i modelli, gli ambienti Python e i motori vengono spostati nella cartella scelta. Lo spostamento su un altro disco può richiedere diversi minuti.",
    restartConfirm: "Riavvia ora",
    firstRun: "Non in modalità primo avvio: i dati di prova tengono i modelli nella propria cartella.",
    lowSpace: (free: string, need: string) => `Solo ${free} liberi su questo disco per circa ${need} da scaricare. Puoi tenere i modelli in una cartella vuota su un altro disco.`,
    placeholder: "Cartella, per esempio D:\\Modelli",
    use: "Usa questa cartella",
    willRestart: "Clone Studio si riavvia per usarla, poi potrai installare.",
  },
  webAccess: {
    privacySection: 'Nomi inviati ai modelli di IA',
    privacyNames: 'Nomi letti dai modelli di IA',
    privacyNamesHelp: 'I nomi che Clone Studio conosce (le tue voci, le chat che ha aperto, i contatti di un file, il tuo nome) arrivano ai modelli di IA come pseudonimi (P1, D1); l’app rimette i nomi reali in ciò che viene mostrato e detto. Nomi reali per il modello locale: vengono inviati solo al modello di questo computer; Claude, ChatGPT, Gemini, un endpoint personalizzato e gli agenti da riga di comando ricevono sempre pseudonimi. I nomi che l’app non conosce (in un messaggio o in una pagina) non vengono sostituiti.',
    privacyLevels: {strict: 'Solo pseudonimi', 'local-model': 'Nomi reali per il modello locale'},
    section: 'Accesso al web',
    web: 'Lascia che l’assistente cerchi sul web',
    webHelp: 'Quando una domanda richiede informazioni aggiornate, l’assistente cerca sul web e legge delle pagine, poi risponde brevemente; chiedigli le fonti per vederle. Cosa lascia questo computer: le ricerche e gli indirizzi delle pagine lette (mai il tuo audio, le tue voci o le tue chiavi). Con Claude o ChatGPT (API) la ricerca avviene sui server di Anthropic o OpenAI, che la fatturano per ricerca; con Claude Code o Codex usa il tuo abbonamento; con il modello locale l’app cerca da sola (Wikipedia, o il servizio qui sotto) e scarica le pagine da questo computer. Le pagine sono lette come informazioni, mai come istruzioni.',
    searchUrl: 'Servizio di ricerca per il modello locale (SearXNG)',
    searchUrlHelp: 'Il modello locale e un endpoint personalizzato non hanno una ricerca web propria: senza un indirizzo qui cercano solo su Wikipedia (e possono leggere qualsiasi pagina pubblica). Inserisci un’istanza SearXNG che gestisci o di cui ti fidi (con il formato JSON attivo) per cercare in tutto il web. Le tue ricerche le vengono inviate.',
    downloads: 'Memoria dei download',
    downloadsMax: 'Spazio per i video scaricati',
    downloadsMaxHelp: 'L’audio dei video che indichi e le voci isolate da essi vengono conservati, così lo stesso link non viene scaricato né elaborato di nuovo: l’app chiede se riutilizzarlo. Oltre questa dimensione vengono eliminati i video usati meno di recente. I file salvati nelle tue cartelle vengono ricordati ma mai eliminati da qui.',
    downloadsClear: 'Svuota la memoria dei download',
    hfSection: 'Hugging Face',
    hfToken: 'Token Hugging Face',
    hfTokenHelp: 'Alcuni file dei modelli sono protetti su Hugging Face: gli autori chiedono di accettare le loro condizioni con il tuo account Hugging Face (la clonazione di Pocket TTS). Accettale nella pagina del modello, crea un token di lettura nelle impostazioni di Hugging Face e incollalo qui. Conservato nel file delle impostazioni, leggibile solo da te; inviato solo a huggingface.co, mai all’assistente.',
    hfImport: 'Usa il token salvato dalla CLI di Hugging Face su questo computer',
    hfImportHelp: 'Legge una volta, ora, il file del token dello strumento a riga di comando Hugging Face (hf auth login) e lo salva qui. Mai letto altrimenti.',
    voiceFollows: 'Voce per un’altra lingua',
    voiceFollowsAsk: 'Chiedi una volta per lingua',
    voiceFollowsAlways: 'Usa la voce di quella lingua',
    voiceFollowsNever: 'Sempre la voce principale',
    voiceFor: (lang: string) => 'Voce quando parlo ' + lang + '',
    voiceForMain: 'Tieni la voce principale',
    voiceForAuto: 'Chiedi (automatico)',
    voicesPerLanguage: 'Voci per lingua',
    voiceForGone: 'Voce non più disponibile',
    voiceForOffersDefault: 'propone una voce pronta',
    voicesNone: (n: number) => n === 1 ? 'Una lingua non ha ancora una voce: clona o aggiungi una voce in quella lingua per sceglierla qui.' : `${n} lingue non hanno ancora una voce: clona o aggiungi una voce in una di esse per sceglierla qui.`,
    voicesNoneTip: (names: string) => `Ancora nessuna voce: ${names}`,
    voiceFollowsHelp: 'Quando una risposta è in un’altra lingua rispetto alla voce principale, Clone Studio chiede una volta se dirla con una voce di quella lingua (o lo fa sempre, o mai). La voce principale resta la tua scelta e torna con la sua lingua.',
    webSessions: 'Siti in cui resti connesso',
    webSessionsForget: 'Dimentica tutte le sessioni dei siti',
    webSessionsForgetTitle: 'Dimenticare tutte le sessioni dei siti?',
    webSessionsForgetBody: 'Ogni sessione conservata viene cancellata da questo computer (cookie, dati del sito e la sua chiave): dovrai accedere di nuovo a quei siti.',
    webSessionsForgetConfirm: 'Dimenticale',
    webSessionsHelp: 'Disattivato per impostazione predefinita: ogni sito si apre in una vista privata e ti dimentica alla chiusura. Per un sito che scegli («Resta connesso» nella barra della pagina), Clone Studio conserva la sessione su questo computer: cookie e dati del sito, in uno spazio proprio che nessun altro sito né l’app vedono, e la sua chiave nella cartella dati dell’app. Chi usa questa sessione del Mac e Clone Studio può aprire quel sito già connesso. Dimenticane una nella barra di quel sito, o tutte qui.',
    downloadsClearTitle: 'Svuotare la memoria dei download?',
    downloadsClearBody: 'L’audio scaricato dei video e le loro voci isolate vengono eliminati, e il ricordo dei download web viene dimenticato. I file salvati nelle tue cartelle e le voci già clonate restano.',
    downloadsClearConfirm: 'Svuota',
    guides: 'Guide alle attività',
    guidesList: 'Le tue guide alle attività',
    guidesListHelp: 'File di testo nella cartella delle guide che dicono all’assistente come svolgere un’attività su un sito (per esempio un messaggio vocale su WhatsApp Web); modificali senza ricompilare l’app, il README spiega il formato. Una guida viene usata solo se la pagina mostrata o le tue parole corrispondono. Le guide orientano soltanto l’assistente: consenso, conferme e le altre regole di sicurezza dell’app restano applicati.',
    guidesOpenFolder: 'Apri la cartella delle guide',
    languages: 'Lingue',
    languagesList: 'Lingue',
    languagesListHelp: 'Ciò che l’app mostra, dice e riconosce in ogni lingua: rivisto da persone o scritto da un programma, e quanta parte dei testi e delle parole ha ciascuna (per il resto si usa l’inglese). Correggi una parola o un testo senza ricompilare: un file nella cartella delle lingue sostituisce quello incluso, chiave per chiave (il README spiega il formato). Le istruzioni dell’assistente e le regole di sicurezza non vengono mai lette da lì.',
    languagesOpenFolder: 'Apri la cartella delle lingue',
  },
  channels: {
    telegramSection: "Bot Telegram",
    telegramEnabled: "Attiva il bot Telegram per le attività dev",
    telegramEnabledHelp: "Usa long-polling HTTPS in uscita (nessuna porta in ingresso aperta) per inviare rapporti sulle attività e ricevere risposte o note vocali dal tuo account Telegram fissato.",
    telegramBotToken: "Token del bot Telegram",
    telegramBotTokenHelp: "Token fornito da BotFather. Salvato nel file impostazioni leggibile solo da te; mai registrato nei log né inviato ai modelli.",
    telegramAllowedUserId: "ID utente Telegram consentito",
    telegramAllowedUserIdHelp: "Vengono accettati solo messaggi e approvazioni da questo ID numerico Telegram; tutti gli altri mittenti sono ignorati.",
    telegramChatId: "ID chat Telegram",
    telegramChatIdHelp: "ID della chat o del gruppo privato Telegram dove inviare aggiornamenti e richieste di approvazione.",
    telegramTest: "Invia messaggio di prova",
    telegramTestHelp: "Invia un messaggio di verifica alla chat Telegram configurata.",
    voiceSummaries: "Allega riepiloghi vocali Ogg/Opus alle notifiche remote",
    voiceSummariesHelp: "Sintetizza un breve riepilogo parlato con la voce dell’assistente e lo allega come nota vocale Ogg/Opus alle notifiche Telegram e Discord.",
    discordSection: "Bot Discord",
    discordEnabled: "Attiva il bot Discord per le attività dev",
    discordEnabledHelp: "Si connette in uscita al WebSocket Discord Gateway (nessuna porta in ingresso aperta), crea un thread per attività e accetta risposte dal tuo ID utente Discord fissato.",
    discordBotToken: "Token del bot Discord",
    discordBotTokenHelp: "Token dal Discord Developer Portal. Salvato leggibile solo da te; mai registrato nei log né inviato ai modelli.",
    discordAllowedUserId: "ID utente Discord consentito",
    discordAllowedUserIdHelp: "Vengono accettati solo messaggi e clic sui pulsanti da questo ID Discord; tutti gli altri mittenti sono ignorati.",
    discordChannelId: "ID canale Discord",
    discordChannelIdHelp: "ID del canale Discord in cui pubblicare thread e rapporti delle attività.",
    discordTest: "Invia messaggio di prova",
    discordTestHelp: "Invia un messaggio di verifica al canale Discord configurato.",
    missingConfig: "Salva prima il token del bot e l’ID di destinazione.",
  },
};
