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

export const nl: Strings = {
  runtimes: {
    title: 'Gedeeld',
    hint: 'De engines waarin de modellen draaien, gedeeld door meerdere modellen: welke welk model draait, de versie en build, en wanneer ze wordt gedownload.',
    zonosTag: 'ZONOS-eigen',
    tagTitle: (name) => `Draait in ${name}`,
    processor: 'Processor',
    state: {
      'in-app': 'Deel van de app',
      bundled: 'Meegeleverd met de app',
      installed: 'Geïnstalleerd',
      installing: 'Downloaden',
      'to-download': 'Te downloaden',
      'with-model': 'Met het model',
      failed: 'Mislukt',
      unavailable: 'Hier niet beschikbaar',
    },
    delivery: {
      'in-app': 'Deel van de app: niets te downloaden.',
      bundled: 'Meegeleverd met de app, geplaatst met het model.',
      'at-launch': 'Op de achtergrond gedownload bij het starten van de app, welk stemmodel u ook kiest.',
      'with-model': 'Gedownload met het eerste model dat het nodig heeft.',
    },
    runs: (models) => `Draait ${models}.`,
    speechToText: 'Draait de spraakherkenning, alle modellen.',
    assistant: 'Draait het lokale model van de assistent.',
    inSize: 'In de grootte van elk model',
    untested: 'Vastgezet, nog niet gedraaid op dit soort computer.',
    untestedShort: 'hier niet getest',
    forChoice: 'Gebruikt door uw keuze',
    buildLabel: 'Build',
    setting: 'audio.cpp-build',
    auto: (build) => `Automatisch (aanbevolen: ${build})`,
    cpuOption: (build) => `Alleen processor (${build})`,
    unsuited: 'Deze computer voldoet niet aan de eisen: de build mislukt waarschijnlijk en draait dan op de processor.',
    unsuitedShort: 'mislukt waarschijnlijk',
    refused: (backend) => `${backend} is op deze computer mislukt: draait op de processor.`,
    refusedBefore: (backend) => `${backend} is al eens mislukt op deze computer: hij zou op de processor draaien.`,
    choiceUnknown: 'De eerder gekozen build bestaat niet op deze computer: automatisch wordt gebruikt.',
    changeError: 'Kon de build niet wijzigen',
    failedRetry: 'Opnieuw geprobeerd bij de volgende start, en met het eerste model dat het nodig heeft.',
    progress: (done, total) => `${done} van ${total}`,
    dependencyTitle: (name) => `Geïnstalleerd met dit model, ervoor: ${name}`,
  },

  app: {
    name: 'Clone Studio',
    loading: 'Laden…',
    loadErrorTitle: 'Clone Studio kon niet starten',
    retry: 'Opnieuw proberen',
    firstRunBanner: "Eerste-startmodus (testgegevens)",
    firstRunHint: "De app draait als een nieuwe installatie, in een testmap; uw echte gegevens worden niet gebruikt.",
  },

  uiLanguage: {
    section: 'Interface',
    label: 'Taal van de interface',
    help: 'De taal van de menu’s, knoppen en meldingen van dit venster. De taal van de assistent en die van elke stem kies je apart.',
    auto: (name) => `Systeem volgen (${name})`,
    settingsTitle: 'Instellingen',
    overridden: (name) =>
      `${name} voor deze sessie: Clone Studio is gestart met een opgelegde taal (--lang of CLONE_STUDIO_LANG). De keuze hieronder geldt vanaf de volgende start zonder die optie.`,
    firstRun: 'Taal',
    applying: 'Taal wordt gewijzigd…',
  },

  languageNames: {
    fr: 'Frans',
    en: 'Engels',
    de: 'Duits',
    es: 'Spaans',
    it: 'Italiaans',
    pt: 'Portugees',
    nl: 'Nederlands',
  },

  steps: {
    label: 'Voortgang van de installatie',
    setup: 'Installatie',
    audio: 'Audio',
    assistant: 'Assistent',
    stepOf: (n, total) => `Stap ${n} van ${total}`,
  },

  common: {
    back: 'Terug',
    continue: 'Doorgaan',
    cancel: 'Annuleren',
    close: 'Sluiten',
    retry: 'Opnieuw proberen',
    save: 'Opslaan',
    ok: 'OK',
    errorTitle: 'Er is iets misgegaan',
  },

  nav: {
    label: 'Hoofdnavigatie',
    voices: 'Stemmen',
    generate: 'Genereren',
    models: 'Modellen',
    assistant: 'Assistent',
    projects: 'Projecten',
    pendingRequests: (n) =>
      n === 1 ? '1 kloonverzoek wacht' : `${n} kloonverzoeken wachten`,
    artifacts: 'Artefacten',
    /** The categories of Models, entries under it. */
    modelsTts: 'Spraaksynthese',
    modelsStt: 'Spraakherkenning',
    modelsBrain: 'Intelligentie',
    modelsCleaning: 'Audio opschonen',
    modelsVoiceDetection: 'Stemdetectie',
    audioSettings: 'Audio-instellingen',
    handsFreeOn: 'Handsfree: de microfoon is open',
    handsFreePaused: 'Handsfree gepauzeerd',
    busyTitle: 'Even geduld',
    busy: {
      recording: 'Er loopt een opname. Stop die voordat je deze pagina verlaat.',
      importing:
        'Er wordt audio uit de video geïmporteerd. Wacht tot dat klaar is ' +
        'of annuleer het voordat je deze pagina verlaat.',
      transcribing: 'De spraakherkenning loopt. Die is zo klaar.',
      cloning:
        'Er wordt een stem gemaakt. Je kunt deze pagina verlaten zodra die klaar is.',
      generating:
        'Er wordt audio gegenereerd. Je kunt deze pagina verlaten zodra die klaar is.',
      answering:
        'De assistent is aan het antwoorden. Wacht tot die klaar is, of druk ' +
        'op Stoppen voordat je deze pagina verlaat.',
    },
  },

  setup: {
    title: 'Clone Studio instellen',
    sections: {
      hearing: {title: 'Spraakherkenning'},
      speaking: {title: 'Spraaksynthese'},
      recognition: {title: 'Herkenning van uw stem'},
      tools: {title: 'Audiotools'},
    },
    audio: 'Audio',
    video: 'Video',
    comingSoon: 'Binnenkort beschikbaar',
    optional: 'Optioneel',
    stepNames: {
      'voice-model': 'Stemmodel',
      'whisper-model': 'Whisper-spraakherkenningsmodel',
      'speaker-model': 'Model voor sprekerherkenning',
      'diarizer-model': 'Model voor sprekerscheiding',
    },
    totalTitle: 'Totaal te downloaden',
    status: {
      pending: 'Wachten',
      running: 'Bezig',
      done: 'Klaar',
      error: 'Mislukt',
    },
    alreadyInstalled: 'Al geïnstalleerd',
    forceDownload: 'Modellen opnieuw downloaden',
    forceDownloadTitle: 'Al gedownloade modellen op deze computer negeren en opnieuw van internet downloaden',
    start: 'Downloaden en installeren',
    cancel: 'Annuleren',
    cancelling: 'Annuleren…',
    cancelled:
      'De installatie is geannuleerd. Downloads gaan verder waar ze gebleven ' +
      'waren.',
    retry: 'Opnieuw proberen',
    retryHint: 'Downloads gaan verder waar ze gebleven waren.',
    allDone: 'Alles is geïnstalleerd.',
    continue: 'Doorgaan',
    bytes: (done, total) => `${done} van ${total}`,
    licence: (spdx) => `Licentie ${spdx}`,
    licenceTitle: 'Licentiepagina openen in je browser',
    codeLicence: (spdx) => `Code: ${spdx}`,
    speakerLater: 'Optioneel: al het andere werkt zonder. U kunt het later installeren via Modellen.',
    diarizerWhat: 'scheidt stemmen die door elkaar praten',
    diarizerLater: 'Optioneel: al het andere werkt zonder. Stemisolatie biedt het zo nodig opnieuw aan.',
    installInstead: (name, size) => `In plaats daarvan ${name} installeren (${size})`,
    fallbackHint: (model, other) =>
      `${model} kon niet op deze computer worden geïnstalleerd. U kunt in plaats daarvan ${other} installeren: dat heeft kant-en-klare stemmen, en ${model} kan later via Modellen worden toegevoegd.`,
    /** The speech-to-text choice (a machine with none installed). */
    sttHint: 'Schrijft uit wat u zegt. De drie voorgestelde modellen zijn die voor uw taal; een ander kunt u later kiezen bij Modellen.',
    sttOthers: 'Andere',
    sttOthersLabel: 'Een ander spraakherkenningsmodel',
    voiceOthersLabel: 'Een ander spraaksynthesemodel',
    noCloning: 'geen stemklonen',
    noCloningTitle: 'Dit model spreekt alleen met zijn kant-en-klare stemmen: het kan geen stem klonen.',
    runsOnGpu: (backend) => `GPU (${backend})`,
    runsOnGpuTitle: 'Draait op de grafische kaart van deze computer.',
    runsOnCpu: 'alleen processor',
    runsOnCpuTitle: 'Op deze computer draait het op de processor, zonder de grafische kaart: langzamer.',
    noRuntime: 'niet beschikbaar op deze computer',
    noRuntimeTitle: 'Op dit systeem draait dit model nog niet.',
    runtimeUntested: 'De variant van de runtime voor deze computer is nog niet geprobeerd.',
    gpuMemoryShort: (need) => `Heeft ongeveer ${need} videogeheugen nodig, meer dan deze grafische kaart heeft.`,
    memoryNeed: (size) => `geheugen: ongeveer ${size}`,
    sttMadeFor: (lang) => `Gemaakt voor ${lang}`,
    sttGeneral: 'Algemeen en meertalig',
    sttOther: (lang) => `Niet voor ${lang}`,
    sttLanguages: (n) => `${n} talen`,
    sttAnyLanguage: 'Ongeveer honderd talen',
    sttTooLarge: (need, available, total) => `Te groot voor deze computer: heeft ongeveer ${need} nodig, ${available} beschikbaar (${total} in totaal).`,
    sttTooLargeTotal: (need, total) => `Te groot voor deze computer: heeft ongeveer ${need} nodig, ${total} in totaal.`,
    sttTooLargeShort: 'Te groot voor deze computer',
    sttCaution: {'may-answer': 'Kan antwoorden op wat er gezegd werd in plaats van het te transcriberen (een korte vraag of opdracht): weinig geschikt voor spraakopdrachten.'},
  },

  /** The install page's choice of the default voice (Kokoro's ready-made voices). */
  voiceChoice: {
    label: 'Standaardstem',
    hint: 'De assistent spreekt ermee en Genereren biedt hem aan. U kunt hem altijd wijzigen.',
    listen: 'Beluisteren',
    stop: 'Stoppen',
    preparing: 'Voorbereiden…',
    listenLabel: (name: string) => `${name} beluisteren`,
    current: 'Huidige stem',
    otherLanguages: 'Andere talen',
    gender: {female: 'Vrouwenstem', male: 'Mannenstem'} as Record<string, string>,
    noVoiceForLanguage: (language: string) => `Er is nog geen kant-en-klare stem in het ${language}: de Engelse worden aangeboden. U kunt later een stem in het ${language} klonen.`,
    limited: 'Bruikbaar met beperkingen: sommige woorden worden verkeerd uitgesproken.',
    siwisCredit: 'Getraind op het SIWIS-corpus (CC BY 4.0): vermeld het wanneer u audio publiceert die met deze stem is gemaakt.',
    playFailed: (error: string) => `Het fragment kon niet worden afgespeeld. ${error}`,
    loadError: 'De stemmen konden niet worden opgesomd.',
    saving: 'Opslaan…',
    currentNamed: (name) => `Huidige stem: ${name}`,
    languageLabel: 'Taal van de stem',
  },

  voiceCredits: {
    link: 'Vermeldingen',
    title: 'Vermeldingen van de standaardstemmen',
    lead: 'Elke standaardstem is berekend uit een openbare opname; er wordt geen opname met de app meegeleverd. Hun licenties vragen om deze vermeldingen.',
    source: 'Bron',
  },

  /** The wizard's last page: use the assistant, and if so its language model. */
  assistantStep: {
    title: 'De assistent gebruiken?',
    /** Said by the assistant's voice on the page, and written under its animation. */
    intro: 'Op dit moment heb ik geen intelligentie. Als je wilt, kun je me koppelen aan een AI-model zodat ik je assistent word.',
    lead: 'De assistent is een spraakassistent: hij antwoordt hardop en kan de app voor u bedienen (stemmen, genereren, instellingen). Hij heeft een taalmodel nodig: een opdrachtregelagent zoals Claude Code of Codex met uw eigen abonnement, een API-sleutel of een model op deze computer.',
    label: 'De assistent gebruiken',
    yes: 'Ja',
    yesHint: 'Kies nu zijn taalmodel.',
    no: 'Nee',
    noHint: 'Stemmen, Genereren en Modellen werken zonder hem. Open Assistent wanneer u hem wilt instellen.',
    withoutAssistant: 'Doorgaan zonder assistent',
    nameLabel: 'Hoe moet de assistent heten?',
    nameHint: 'Je zegt deze naam om hem aan te spreken, te laten slapen en te wekken.',
    /** The name offered for the assistant, by its voice's gender (a name typed by the user wins). */
    defaultName: {female: 'Emma', male: 'Ted'},
    introPreparing: 'De stem wordt voorbereid…',
    nameContinue: 'Doorgaan',
    nameInvalid: 'Een naam heeft 1 tot 24 letters (spaties, koppeltekens en apostroffen binnenin).',
  },

  audio: {
    systemVolume: 'Uitvoervolume van het systeem',
    title: 'Controleer je microfoon en luidsprekers',
    lead:
      'Kies de apparaten en praat dan gewoon. De balk moet goed in het groen ' +
      'komen, maar nooit in het rood.',
    input: 'Microfoon',
    output: 'Luidsprekers of koptelefoon',
    systemDefault: 'Systeemstandaard',
    systemDefaultNamed: (name) => `Systeemstandaard (${name})`,
    testSound: 'Testgeluid afspelen',
    testSoundPlaying: 'Afspelen…',
    meterLabel: 'Microfoonniveau',
    clip: 'Clip',
    devicesError: 'De audioapparaten konden niet worden opgehaald.',
    monitorError: 'De microfoon kon niet worden geopend.',
    continue: 'Doorgaan',
    settingsTitle: 'Audio-instellingen',
    fallbackInput: (chosen: string, using: string) => `${chosen} is niet beschikbaar: voorlopig wordt met ${using} geluisterd.`,
    fallbackOutput: (chosen: string, using: string) => `${chosen} is niet beschikbaar: voorlopig wordt via ${using} afgespeeld.`,
    fallbackHint: 'Niet beschikbaar: het standaardapparaat wordt gebruikt',
    fallbackRetry: 'Opnieuw proberen',
    chosenInput: 'De gekozen microfoon',
    chosenOutput: 'De gekozen uitvoer',
  },

  stages: {
    'starting-engine': 'Spraakengine starten',
    'loading-model': 'Stemmodel laden',
    transcribing: 'Opname transcriberen',
    cloning: 'Stemprofiel maken',
    generating: 'Spraak genereren',
  },

  voices: {
    title: 'Stemmen',
    voiceHint: 'Zeg: “kloon mijn stem” of “kloon de stem van dit spraakbericht”.',
    lead:
      'Elke stem wordt gekloond uit een korte opname. Maak er zoveel als je ' +
      'wilt en kies er een wanneer je genereert.',
    newVoice: 'Nieuwe stem',
    listLabel: 'Je stemmen',
    meta: (language, date) => `${language} · gemaakt op ${date}`,
    modelTitle: 'Stemmodel',
    /** The tag of the assistant's voice, listed first. */
    assistantVoice: 'Stem van de assistent',
    sectionCount: (n: number) => `${n} modellen`,
    renameSection: 'Alle stemmen met deze naam hernoemen',
    renameSectionLead: (models: string) => `Alle stemmen met deze naam worden hernoemd: ${models}.`,
    conflictTitle: (name: string) => `‘${name}’ bestaat al`,
    conflictLead: (name: string) =>
      `Er bestaat al een stem met de naam ‘${name}’ met de modellen hieronder. De nieuwe stem kan haar vervangen, of beide blijven onder een andere naam.`,
    conflictLine: (model: string, language: string) => `${model} · ${language}`,
    conflictAssistant: 'Met deze stem spreekt de assistent: hij spreekt dan met de nieuwe.',
    conflictJoins: (models: string, name: string) => `Hiermee komt ${models} bij ‘${name}’.`,
    conflictCheck:
      'Ik wil haar vervangen: opname en profiel worden door de nieuwe vervangen; instellingen en gegenereerde audio blijven.',
    conflictOverwrite: 'Overschrijven',
    conflictKeepBoth: 'Beide houden (andere naam kiezen)',
    conflictAnotherName: 'Kies een andere naam voor de nieuwe stem.',
    makeAgainReplaces: (models: string) =>
      `Deze naam bestaat al met ${models}: opnieuw maken vervangt die stem.`,
    rename: 'Naam wijzigen',
    renameTitle: 'Naam van de stem wijzigen',
    delete: 'Verwijderen',
    deleteTitle: (name) => `‘${name}’ verwijderen?`,
    deleteBody:
      'Een verwijderde stem kan niet precies opnieuw worden gemaakt, ook ' +
      'niet met een nieuwe opname van dezelfde persoon. De audio die er al ' +
      'mee is gegenereerd, blijft bewaard.',
    deleteConfirm: 'Stem verwijderen',
    makeAgain: 'Opnieuw maken met andere modellen',
    makeAgainTitle: (name) => `„${name}” opnieuw maken`,
    makeAgainLead: 'Uit de opname die bij deze stem bewaard is, wordt met elk aangevinkt model een nieuwe stem gemaakt. Deze stem blijft zoals ze is.',
    makeAgainNone: 'Geen ander geïnstalleerd model kan deze stem maken.',
    makeAgainTranscript: 'Tekst van de opname (controleer hem)',
    makeAgainConsent: 'Ik heb de toestemming van de persoon van wie deze stem is.',
    makeAgainGo: (n) => (n === 1 ? 'Stem maken' : `${n} stemmen maken`),
    madeIn: (name, model, secs) => `${name} · ${model} · gemaakt in ${secs} s`,
    notMade: (model, error) => `${model}: niet gemaakt. ${error}`,
    deleteOriginal: 'Originele opname verwijderen',
    deleteAssistantVoice: 'Dit is de stem van de assistent: kies er een andere stem voor voordat u deze verwijdert.',
    deleteOriginalTitle: (name) => `De opname van „${name}” verwijderen?`,
    deleteOriginalBody: 'De stem en haar profiel blijven, maar ze kan niet meer opnieuw worden gemaakt met andere modellen.',
    deleteOriginalConfirm: 'Opname verwijderen',
    originalKept: (secs) => `Originele opname bewaard (${secs})`,
    originalDropped: 'Originele opname niet bewaard: ze kan niet opnieuw worden gemaakt met andere modellen.',
    cloneTime: (secs) => `gemaakt in ${secs} s`,
    emptyTitle: 'Nog geen stem',
    emptyBody:
      'Praat ongeveer tien seconden en Clone Studio leert de stem. Je kunt ' +
      'er meerdere maken, in verschillende talen, en er telkens een kiezen ' +
      'wanneer je genereert.',
    emptyAction: 'Stem maken',
    sourceVideo: (video, start, end) => `Uit ‘${video}’, van ${start} tot ${end}`,
    sourceFile: (file, start, end) => `Uit ‘${file}’, ${start} tot ${end}`,
    sourceCleaned: 'opgeschoond',
    sourceDesigned: (label) => `Kant-en-klare stem: ${label} · synthetisch`,
    sourceDefault: (licence) => `Standaardstem meegeleverd met de app · ${licence}`,
    creditsEntry: 'Vermeldingen van de standaardstemmen',
    editFileMissingTitle: 'Het bestand is niet gevonden',
    editFileMissing: (file, path) =>
      `‘${file}’ staat niet meer in ${path}: het is misschien verplaatst, ` +
      'hernoemd of verwijderd, of het staat op een schijf die niet is ' +
      'aangesloten. Kies het bestand opnieuw om het fragment te bewerken; de ' +
      'tijden blijven behouden.',
    editFileChoose: 'Bestand opnieuw kiezen',
    tuningTitle: 'Steminstellingen',
    tuningReset: 'Herstellen',
    tuningNatural: 'natuurlijk tempo',
    editExcerpt: 'Fragment bewerken',
    editExcerptUnavailableTitle: 'Het fragment kan niet worden bewerkt',
    editExcerptUnavailable: (model) =>
      `Deze stem spreekt met ${model}, dat niet is geïnstalleerd. Installeer ` +
      'het via ‘Nieuwe stem’ en bewerk daarna het fragment.',
    loadError: 'De stemmen konden niet worden geladen.',
  },

  voiceName: {
    label: 'Naam',
    hint: 'Maximaal 80 tekens.',
    required: 'Geef de stem een naam.',
    defaultName: (n) => `Stem ${n}`,
  },

  newVoice: {
    cancel: 'Annuleren',
    discardTitle: 'Deze nieuwe stem weggooien?',
    discardBody: 'Je opname gaat dan verloren.',
    discardBodyVideo: 'De selectie die je hebt geïmporteerd gaat dan verloren.',
    discardConfirm: 'Weggooien',
    keepGoing: 'Doorgaan',
    stepOf: (n, total) => `Nieuwe stem · stap ${n} van ${total}`,

    detailsTitle: 'Geef de stem een naam en kies de taal en het model',
    detailsLead:
      'De naam is alleen voor jou, om de stem later terug te vinden. Je kunt ' +
      'hem altijd wijzigen.',
    languageLabel: 'Welke taal spreekt deze stem?',
    languageHint:
      'Dit bepaalt de tekst die je voorleest en de taal van de spraakherkenning.',
    languageChangeWarning:
      'Als je de taal wijzigt, wordt je opname weggegooid.',

    modelCurrent: 'Huidig model',
    modelNoClone: 'Kloont niet: biedt alleen kant-en-klare stemmen',
    modelNeedsToken: 'Klonen vraagt een Hugging Face-token',
    modelNeedsTerms: 'Hugging Face weigerde het token voor de kloonbestanden: accepteer de voorwaarden op de modelpagina',
    modelEnterToken: 'Token invoeren',
    modelInstallCloning: (s: string) => `Klonen installeren (${s})`,
    modelLabel: 'Welk model moet de stem maken?',
    modelHint:
      'Elk aangevinkt model maakt uit dezelfde opname een eigen stem. Een stem blijft bij zijn model: je kunt hem later niet naar een ander model overzetten.',
    modelPickOne: 'Vink minstens één model aan.',
    modelDescriptions: {
      omnivoice: 'Heeft de tekst van de opname nodig, voorgelezen of door jou nagekeken.',
      'zonos3-mini': 'Geen transcriptie nodig: de opname is genoeg.',
    },
    modelNonCommercial: 'Alleen voor niet-commercieel gebruik',
    modelNotInstalled: 'Niet geïnstalleerd',
    modelDownload: (size) => `Downloaden (${size})`,
    modelDownloading: (model) => `${model} downloaden`,
    modelPreparing: 'Download voorbereiden…',
    modelCancelling: 'Annuleren…',
    modelDownloadError: 'Het downloaden is mislukt.',
    modelLanguageUnsupported: (language) => `Spreekt geen ${language}.`,
    modelNoneUsable:
      'Geen enkel geïnstalleerd model spreekt deze taal. Download er hierboven ' +
      'een om door te gaan.',

    recordTitle: 'Neem de stem op',
    modeLabel: 'Hoe wil je opnemen?',
    modeScript: 'De voorgestelde tekst voorlezen',
    modeScriptHint: 'Een korte tekst die je accent goed laat horen.',
    modeFree: 'Vrij praten',
    modeFreeHint: 'Zeg wat je wilt; de spraakherkenning schrijft het op.',
    modeFreeHintNoText: 'Zeg wat je wilt, zoals je normaal praat.',
    modeVideo: 'Uit een video- of audiolink',
    modeVideoHint: 'Kies een moment waarop de persoon spreekt. Geen microfoon nodig.',
    modeFile: 'Uit een audiobestand',
    modeFileHint: 'Een opname, een spraakbericht of een video op deze computer.',
    modeDesigned: 'Een kant-en-klare stem kiezen',
    modeDesignedHint: 'Een synthetische stem, zonder opname: hij imiteert niemand.',
    modeDesignedOff: 'Vereist OmniVoice, dat niet geïnstalleerd is.',
    linkWayTitle: 'Wat moet er met deze link gebeuren?',
    linkWayIsolate: 'De stemmen isoleren en er één kiezen',
    linkWayIsolateHint: 'De assistent scheidt de stemmen (muziek, meerdere personen), daarna kies je de stem om te klonen.',
    linkWayRange: 'Een fragment kiezen (begin en einde)',
    linkWayRangeHint: 'Je geeft het moment aan waarop de persoon alleen spreekt, 3 tot 20 seconden.',
    isolateError: 'Het isoleren van een stem kon niet starten.',
    galleryTitle: 'Kies een kant-en-klare stem',
    galleryLead:
      'Stemmen die aan OmniVoice beschreven zijn in plaats van opgenomen. Luister naar een paar en voeg dan de stem toe die je mooi vindt.',
    gallerySynthetic:
      'Deze stemmen zijn synthetisch: ze imiteren niemand, dus er is geen toestemming nodig.',
    galleryLicence: 'De gewichten van OmniVoice vallen onder CC-BY-NC: alleen niet-commercieel gebruik.',
    galleryUnchecked: (language) =>
      `OmniVoice heeft stemontwerp geleerd in het Engels en het Chinees. In het ${language} zijn deze stemmen niet gecontroleerd en kunnen ze instabiel klinken: luister voordat je er een toevoegt.`,
    galleryOmnivoiceOnly: (model) =>
      `Kant-en-klare stemmen zijn OmniVoice-stemmen: ${model}, eerder gekozen, wordt hiervoor niet gebruikt.`,
    galleryNeedsOmnivoice:
      'Kant-en-klare stemmen hebben OmniVoice nodig, dat niet geïnstalleerd is. Installeer het via Modellen.',
    galleryListen: 'Luisteren',
    galleryPreparing: 'Voorbereiden…',
    galleryFirstTime: 'De eerste keer luisteren naar elke stem duurt ongeveer tien seconden.',
    gallerySynthTag: 'Synthetisch',
    galleryPickFirst: 'Luister naar een stem om hem te kiezen.',
    galleryAdd: 'Toevoegen aan mijn stemmen',
    galleryAdding: 'Stem wordt toegevoegd…',
    designLabel: (s) =>
      [
        s.gender === 'female' ? 'Vrouw' : 'Man',
        s.age &&
          {
            child: 'kind',
            teenager: 'tiener',
            'young-adult': 'jongvolwassen',
            'middle-aged': 'van middelbare leeftijd',
            elderly: 'ouder',
          }[s.age],
        s.pitch &&
          {'very-low': 'zeer lage stem', low: 'lage stem', moderate: 'middelhoge stem', high: 'hoge stem', 'very-high': 'zeer hoge stem'}[s.pitch],
      ]
        .filter(Boolean)
        .join(' · '),
    modeChangeTitle: 'Andere manier van opnemen kiezen?',
    modeChangeBody: 'Je opname wordt dan weggegooid.',
    modeChangeConfirm: 'Weggooien en wisselen',
    scriptLead:
      'Zoek een stille ruimte op en lees in je gewone tempo, zoals je ' +
      'normaal praat. Spreek getallen uit zoals jij dat gewend bent. Lees ' +
      'de hele tekst: voor de stem worden ongeveer de eerste 10 seconden ' +
      'gebruikt.',
    scriptLabel: 'Voor te lezen tekst',
    freeLead: (language) =>
      `Praat 10 tot 15 seconden op een natuurlijke manier in het ${language}, ` +
      'in een stille ruimte, alsof je met een bekende praat.',
    freeIdeasTitle: 'Weet je niet wat je moet zeggen? Bijvoorbeeld:',
    freeIdeas: [
      'beschrijf de kamer waarin je zit, of het uitzicht uit je raam;',
      'vertel hoe je afgelopen weekend hebt doorgebracht.',
    ],
    consent:
      'Dit is mijn eigen stem, of ik heb toestemming van de spreker om deze ' +
      'te klonen.',
    consentNeeded: 'Vink het vakje hierboven aan om de opname te starten.',
    record: 'Opname starten',
    stop: 'Stoppen',
    starting: 'Starten…',
    recordAgain: 'Opnieuw opnemen',
    listen: 'Beluisteren',
    stopListening: 'Stoppen',
    elapsed: (elapsed, max) => `${elapsed} / ${max}`,
    recordingStatus: 'Opname bezig',
    takeLength: (d) => `Je opname: ${d}`,
    trimmed: 'De stilte aan het begin en het einde is weggehaald.',
    cutNote: (kept) =>
      `Alleen de eerste ${kept} worden voor de stem gebruikt: dat is genoeg, ` +
      'en zo blijft het genereren snel.',
    takeGood: 'Klinkt bruikbaar. Luister hem terug en ga dan verder.',
    warnShort: (duration) =>
      `Deze opname duurt maar ${duration}. Met 8 seconden spraak of meer ` +
      'lijkt de stem veel beter.',
    tooShort:
      'Te kort om te klonen: er is minstens 3 seconden spraak nodig. Neem opnieuw op.',
    warnCapped:
      'De opname is gestopt bij de limiet van 30 seconden, dus het einde kan ' +
      'ontbreken. Probeer het iets korter te houden.',
    warnQuiet:
      'Het niveau was erg laag. Ga dichter bij de microfoon zitten of zet ' +
      'het invoervolume hoger en neem opnieuw op.',
    warnClipped:
      'Het niveau bereikte het maximum en het geluid vervormde. Ga iets ' +
      'verder weg of zet het invoervolume lager en neem opnieuw op.',
    createVoice: 'Stem maken',

    videoTitle: 'Neem de stem uit een video',
    videoLead: 'Plak de link van een video- of audiopagina (YouTube of een andere site), zoek een moment waarop de persoon alleen spreekt en selecteer het.',
    linkLabel: 'Video- of audiolink',
    linkPaste: 'Plakken',
    linkPlaceholder: 'https://…',
    linkHint: 'Een YouTube-link of de link van een openbare pagina met video of audio. Een starttijd in de link (t=) wordt het begin van de selectie.',
    linkErrors: {
      empty: 'Plak de link van een video of audio.',
      'not-https': 'De link moet beginnen met https://.',
      malformed: 'Dit is geen geldige link.',
      local: 'Deze link verwijst naar deze computer of het lokale netwerk.',
      'no-video':
        'Deze link verwijst niet naar één video. Open de video en kopieer ' +
        'de link ervan.',
      'bad-id': 'De video-id in deze link is ongeldig. Kopieer de link opnieuw.',
    },
    noPlayerForLink: 'Geen voorbeeld voor deze site: kijk of luister in je browser om het moment te vinden en typ hieronder het begin en het einde.',
    playerTitle: 'YouTube-videospeler',
    playerLoading: 'Speler laden…',
    previewUnavailable: 'Geen voorvertoning beschikbaar voor deze video',
    previewReasons: {
      offline:
        'Je lijkt offline te zijn. Maak verbinding met internet om de ' +
        'video te bekijken en te importeren.',
      embed:
        'YouTube speelt deze video niet af in Clone Studio: misschien staat ' +
        'de eigenaar het niet toe, of is hij privé of verwijderd. Bekijk hem ' +
        'in je browser om het moment te vinden en typ daarna hieronder het ' +
        'begin en het einde.',
      'not-found':
        'Volgens YouTube is deze video niet beschikbaar: hij is misschien ' +
        'privé, verwijderd of beperkt. Controleer de link.',
      timeout:
        'De YouTube-speler is niet geladen. Bekijk de video in je browser ' +
        'om het moment te vinden en typ daarna hieronder het begin en het ' +
        'einde.',
      failed:
        'De YouTube-speler kon niet worden geladen. Bekijk de video in je ' +
        'browser om het moment te vinden en typ daarna hieronder het begin ' +
        'en het einde.',
    },
    playerErrorCode: (code) => `YouTube-fout ${code}`,
    openInBrowser: 'Openen in de browser',
    openFailed: 'De browser kon niet worden geopend. Kopieer deze link:',
    reloadPlayer: 'Speler opnieuw laden',
    rangeTitle: 'Selectie',
    rangeWhy:
      'Ongeveer tien seconden van één persoon die duidelijk spreekt, zonder ' +
      'muziek of andere stemmen, is genoeg voor de kloon; wat langer is, ' +
      'wordt afgeknipt.',
    rangeStart: 'Begin',
    rangeEnd: 'Einde',
    setStartHere: 'Begin hier zetten',
    setEndHere: 'Einde hier zetten',
    nudgeBack: (field, amount) => `${field}: ${amount} eerder`,
    nudgeForward: (field, amount) => `${field}: ${amount} later`,
    timeInvalid: 'Typ een tijd zoals 1:05,3.',
    playerAt: (time) => `Speler op ${time}`,
    selectionLength: (length) => `Selectie: ${length}`,
    preview: 'Selectie afspelen',
    stopPreview: 'Stoppen',
    rangeErrors: {
      endBeforeStart: 'Het einde moet na het begin komen.',
      tooShort: (min) => `Te kort: selecteer minstens ${min}.`,
      tooLong: (max) => `Te lang: selecteer hoogstens ${max}.`,
      pastEnd: (length) => `Het einde ligt na het einde van de video (${length}).`,
    },
    consentVideo:
      'Dit is mijn eigen stem, of de persoon die in deze video spreekt ' +
      'heeft me toestemming gegeven om zijn of haar stem te klonen.',
    consentVideoRule: 'Iemands stem klonen zonder diens toestemming is niet toegestaan.',
    consentNeededVideo: 'Vink het vakje hierboven aan om de selectie te gebruiken.',
    useSelection: 'Deze selectie gebruiken',
    backToTake: 'Huidige selectie houden',
    importStages: {
      preparing: 'Voorbereiden',
      downloading: 'Audio downloaden',
      extracting: 'Selectie uitknippen',
    },
    importBytes: (done, total) => `${done} van ${total}`,
    importCancel: 'Annuleren',
    importCancelling: 'Bezig met annuleren…',
    importError: 'De audio kon niet worden geïmporteerd.',
    videoTakeFrom: (start, end) => `Uit de video, van ${start} tot ${end}`,
    videoTakeWarning:
      'Muziek, ruis of meerdere stemmen in de selectie geven een slechte ' +
      'kloon, en Clone Studio kan die niet herkennen. Luister ernaar: hoor ' +
      'je iets anders dan één persoon die spreekt, kies dan een ander ' +
      'moment.',
    videoTooShort:
      'Te kort om te klonen: er is minstens 3 seconden spraak nodig. Kies ' +
      'een langer moment.',
    chooseAnotherMoment: 'Ander moment kiezen',
    fileTitle: 'De stem uit een bestand halen',
    fileLead:
      'Kies een opname waarin de persoon alleen spreekt: een spraakbericht, ' +
      'een interview, een video. Selecteer er daarna 3 tot 20 seconden uit. ' +
      'Het bestand blijft waar het is; Clone Studio leest het alleen.',
    pickFile: 'Bestand kiezen…',
    pickAnotherFile: 'Ander bestand kiezen',
    dropHint: 'of sleep het hierheen',
    dropActive: 'Laat het bestand los om het te gebruiken',
    dropOne: 'Sleep één bestand tegelijk.',
    fileDialogTitle: 'Kies een audio- of videobestand',
    fileFilter: 'Audio- en videobestanden',
    fileFormats:
      'MP3, M4A, WAV, FLAC, OGG, Opus (WhatsApp, Telegram), AIFF, CAF en het ' +
      'geluid van MP4-, MOV-, MKV- en WebM-video’s.',
    fileReading: 'Bestand lezen…',
    fileError: 'Dit bestand kan niet worden gebruikt.',
    fileFacts: (duration, rate, channels, codec) => `${duration} · ${codec} · ${rate} · ${channels}`,
    fileRate: (khz) => `${khz} kHz`,
    fileChannels: (n) => (n === 1 ? 'mono' : n === 2 ? 'stereo' : `${n} kanalen`),
    fileIsVideo: 'Een video: alleen het geluid wordt gebruikt.',
    fileTooShort:
      'Dit bestand is te kort om te klonen: er is minstens 3 seconden spraak ' +
      'nodig. Kies een langere opname.',
    fileChangedSince:
      'Dit bestand is veranderd sinds de stem is gemaakt: de tijden hieronder ' +
      'vallen misschien niet meer op dezelfde woorden. Luister voordat u ze gebruikt.',
    fileTakeFrom: (name, start, end) => `Uit ‘${name}’, ${start} tot ${end}`,
    listenSelection: 'Selectie beluisteren',
    stopListenSelection: 'Stoppen',
    rangeWhyFile:
      'Tien seconden van één persoon die duidelijk spreekt is alles wat de ' +
      'kloon nodig heeft; wat langer is, wordt afgeknipt.',
    pastEndFile: (length) => `Het einde ligt na het einde van het bestand (${length}).`,
    consentFile:
      'Dit is mijn eigen stem, of de persoon die in deze opname spreekt heeft ' +
      'mij toestemming gegeven om de stem te klonen.',
    chooseAnotherRange: 'Andere selectie kiezen',
    fileTakeWarning:
      'Muziek, ruis of meerdere stemmen in de selectie geven een slechte ' +
      'kloon. Luister ernaar: hoort u iets anders dan één sprekende persoon, ' +
      'kies dan een andere selectie of maak het geluid schoon.',

    cleanLabel: 'Geluid opschonen: achtergrondmuziek en ruis verwijderen',
    cleanHint:
      'U hoort beide versies en kiest. Opschonen kan een stem dun of metalig ' +
      'laten klinken.',
    cleanUnavailable: 'Er is nog geen opschoonmodel geïnstalleerd.',
    cleanLabelNoise: 'Geluid opschonen: achtergrondruis verminderen',
    cleanHintNoise:
      'Vermindert constante geluiden (ruis, brom, ruimte, verkeer) en muziek ' +
      'die zacht onder de stem blijft; harde muziek of een tweede stem ' +
      'verwijdert het niet. Je hoort beide versies en kiest. Opschonen kan ' +
      'een stem dun of metalig laten klinken.',
    cleanNeedsDownload: (name: string, size: string) =>
      `Als je dit aanvinkt, wordt ${name} eenmalig gedownload (${size}). Het ` +
      'vermindert achtergrondruis, geen harde muziek of een tweede stem.',
    cleaning: 'Geluid opschonen…',
    cleanError: 'Het geluid kon niet worden opgeschoond.',
    cleanKeptOriginal: 'Het oorspronkelijke geluid blijft behouden.',
    cleanTake: 'Deze opname opschonen',
    choiceTitle: 'Welke versie moet worden gekloond?',
    choiceLead:
      'Luister naar beide. Houd de opgeschoonde als de stem nog als de persoon ' +
      'klinkt; de oorspronkelijke als het opschonen haar heeft beschadigd.',
    versionCleaned: 'Opgeschoond',
    versionCleanedDetail: (by, secs) => `· ${by}, in ${secs}`,
    versionOriginal: 'Origineel',
    versionOriginalDetail: '· zoals geïmporteerd',

    transcriptTitle: 'Controleer wat je hebt gezegd',
    transcribing: 'Herkennen wat je hebt gezegd…',
    transcribingFirst:
      'De eerste keer duurt het laden van het spraakherkenningsmodel ' +
      'ongeveer tien seconden.',
    transcribeError: 'De spraakherkenning is mislukt.',
    transcriptLabel: 'Wat je hebt gezegd',
    transcriptHint:
      'De kloon wordt beter als deze tekst woord voor woord overeenkomt met ' +
      'wat je hebt gezegd. Verbeter hem zo nodig.',
    nothingRecognised: 'In deze opname is niets herkend.',
    nothingRecognisedHint:
      'Neem opnieuw op, iets dichter bij de microfoon, of typ zelf wat je ' +
      'hebt gezegd.',
    typeItMyself: 'Zelf typen',
    transcriptRequired: 'Typ wat je hebt gezegd om door te gaan.',

    transcriptTitleVideo: 'Controleer wat er gezegd wordt',
    transcribingVideo: 'Herkennen wat er gezegd wordt…',
    transcriptLabelVideo: 'Wat er in de selectie gezegd wordt',
    transcriptHintVideo:
      'De kloon wordt beter als deze tekst woord voor woord overeenkomt ' +
      'met de selectie, ook met woorden die aan het begin of einde zijn ' +
      'afgekapt. Verbeter hem waar nodig.',
    transcriptCutHint:
      'Alleen het deel dat voor de stem wordt gebruikt, is uitgeschreven: ' +
      'voeg niet toe wat daarna komt.',
    nothingRecognisedHintVideo:
      'Kies een ander moment waarop de persoon duidelijk spreekt, of typ ' +
      'zelf wat er gezegd wordt.',
    transcriptRequiredVideo: 'Typ wat er gezegd wordt om door te gaan.',
    listenReference: 'Beluisteren',
    stopReference: 'Stoppen',
    listenShortcutMac: '⌥P',
    listenShortcutOther: 'Alt+P',
    listenReferenceHint: (shortcut) =>
      `Speelt het geluid af dat is herkend en wordt gekloond (${shortcut}, ook tijdens het typen).`,
    referenceLength: (d) => `Geluid: ${d}`,

    cloningTitle: 'De stem wordt gemaakt',
    keepOriginal: 'Originele opname bewaren',
    keepOriginalOn: 'Bewaard bij de stem, alleen op deze computer: ze kan later opnieuw worden gemaakt met andere modellen. Vink het uit en de opname wordt verwijderd zodra de stemmen gemaakt zijn.',
    keepOriginalOff: 'De opname wordt verwijderd zodra de stemmen gemaakt zijn: ze kunnen niet opnieuw worden gemaakt met andere modellen.',
    madeTitle: 'Gemaakte stemmen',
    madeContinue: 'Doorgaan',
    cloningLead: (model) =>
      `${model} leert de stem op deze computer. De eerste keer kan het laden ` +
      'van het model een à twee minuten duren.',
    cloningElapsed: (t) => `Verstreken tijd: ${t}`,
    doneTitle: (name) => `‘${name}’ is klaar`,
    doneLead:
      'Dicteer of typ wat je wilt, en Clone Studio zegt het met deze stem.',
    generateNow: 'Genereren met deze stem',
    backToVoices: 'Terug naar de stemmen',
    optionsSummary: (model: string, language: string) => `${model} · ${language}`,
    optionsToggle: 'Model en opties',
    noisyDetected: (snr: string) => `Achtergrondruis gedetecteerd (SNR ${snr} dB). Opschonen wordt aanbevolen voor het klonen.`,
    noisyCleanNow: 'Achtergrondruis verwijderen',
    testPlaying: 'Testzin wordt afgespeeld…',
    testAgain: 'Test opnieuw beluisteren',
    testStop: 'Test stoppen',
    rangeTrackLabel: 'Tijdlijn voor audioselectie',
    editStepOf: (n, total) => `Fragment bewerken · stap ${n} van ${total}`,
    editTitle: (name) => `Fragment van ‘${name}’ wijzigen`,
    editIntro: (name, model) =>
      `Wijzig de link of de tijden en gebruik daarna de selectie. ${model} ` +
      `kloont ‘${name}’ opnieuw uit het nieuwe fragment; naam, taal en model ` +
      'blijven hetzelfde, en tot dat gelukt is blijft de stem zoals hij is.',
    editIntroFile: (name, model) =>
      `Wijzig de tijden, of kies het bestand opnieuw, en gebruik dan de selectie. ` +
      `${model} kloont ‘${name}’ opnieuw uit het nieuwe fragment; naam, taal en ` +
      'model blijven gelijk, en tot dat lukt blijft de stem zoals ze is.',
    editModelMissing: (model) =>
      `${model} is niet geïnstalleerd, dus deze stem kan niet opnieuw worden ` +
      'gekloond. Installeer het eerst via ‘Nieuwe stem’.',
    updateVoice: 'Stem bijwerken',
    recloningTitle: 'De stem wordt bijgewerkt',
    recloningLead: (model) =>
      `${model} leert de stem opnieuw uit het nieuwe fragment. Tot dat ` +
      'gelukt is, blijft de stem zoals hij was.',
    editDoneTitle: (name) => `‘${name}’ is bijgewerkt`,
    editDoneLead:
      'Vanaf nu spreekt hij zoals in het nieuwe fragment. Al gemaakte audio ' +
      'blijft ongewijzigd.',
    editDiscardTitle: 'Stoppen met het fragment bewerken?',
    editDiscardBody:
      'De stem blijft zoals hij was. De geïmporteerde selectie gaat verloren.',
    retry: 'Opnieuw proberen',
  },

  generate: {
    generatedIn: (secs) => `gemaakt in ${secs} s`,
    title: 'Genereren',
    voiceLabel: 'Stem',
    voiceOption: (name, language, model) => `${name} · ${language} · ${model}`,
    noVoiceTitle: 'Maak eerst een stem',
    noVoiceBody:
      'Om audio te genereren heb je een gekloonde stem nodig. Een opname ' +
      'van ongeveer tien seconden is genoeg.',
    noVoiceAction: 'Naar Stemmen',
    modelMissing: (model) =>
      `Deze stem heeft ${model} nodig, maar dat is niet geïnstalleerd. Kies ` +
      `een andere stem, of download ${model} wanneer je een nieuwe stem maakt.`,
    textLabel: 'Wat moet de stem zeggen?',
    textPlaceholder: 'Typ hier, of klik op de microfoon en praat.',
    dictate: 'Dicteren',
    dictateHint:
      'Klik om te beginnen en nog eens om te stoppen. ' +
      'Of houd ingedrukt terwijl je praat.',
    dictateStop: 'Dicteren stoppen',
    clearText: 'Tekst wissen',
    undoClear: 'Vorige tekst terugzetten',
    dictating: (t) => `Luistert… ${t}`,
    transcribing: 'Transcriberen…',
    nothingHeard:
      'Er is niets gehoord. Controleer de microfoon in de audio-instellingen.',
    generate: 'Genereren',
    generateShortcut: '⌘/Ctrl + Enter',
    generateShortcutOther: 'Ctrl + Enter',
    generating: 'Genereren…',
    emptyText: 'Typ of dicteer eerst een tekst.',
    play: 'Afspelen',
    stop: 'Stoppen',
    export: 'Exporteren als WAV',
    exported: (path) => `Opgeslagen in ${path}`,
    generatedTitle: 'Gegenereerde audio',
    generatedEmpty: 'Elke audio die je genereert, komt hier te staan.',
    reuse: 'Deze tekst hergebruiken',
    delete: 'Verwijderen',
    exportDialogTitle: 'Audio exporteren',
    exportFilter: 'WAV-audio',
  },

  models: {
    title: 'Modellen',
    lead:
      'Kies de modellen die Clone Studio gebruikt en probeer ze uit met je ' +
      'eigen stem om het evenwicht tussen nauwkeurigheid en snelheid te vinden ' +
      'dat bij je past.',

    sttTitle: 'Spraakherkenning',
    sttLead:
      'Schrijft je dictaten en vrij gesproken opnames uit. Er is steeds één ' +
      'model actief.',
    installedTitle: 'Geïnstalleerd',
    variant: 'Variant',
    availableTitle: (n) => `Beschikbaar om te installeren (${n})`,
    inUse: 'Actief',
    use: 'Gebruiken',
    remove: 'Verwijderen',
    removeTitle: (name) => `${name} verwijderen?`,
    removeBody: (size) =>
      `Het bestand (${size}) wordt van deze computer gewist. Je kunt het altijd ` +
      'opnieuw installeren.',
    removeActiveReason: 'Actief: kies eerst een ander model.',
    removeOnlyReason: 'Het enige geïnstalleerde model: spraakherkenning heeft er een nodig.',
    sizeClass: (size) => `grootte ${size}`,
    fullPrecision: 'volledige precisie',
    multilingual: 'meertalig',
    languagesOnly: (languages) => `alleen ${languages}`,
    license: (id) => `licentie ${id}`,
    languagesCount: (n) => `${n} talen`,
    detectsLanguage:
      'herkent de taal zelf; een heel korte clip kan in een andere taal uitkomen',
    listError: 'De spraakherkenningsmodellen konden niet worden geladen.',
    actionError: 'De wijziging kon niet worden doorgevoerd.',
    timing: (secs, model, load) =>
      load === null
        ? `Uitgeschreven in ${secs} door ${model}`
        : `Uitgeschreven in ${secs} door ${model}, na ${load} laden`,

    ttsTitle: 'Stemmodellen (spraaksynthese)',
    ttsLead:
      'Ze klonen een stem en spreken ermee. Een stem houdt het model waarmee ze ' +
      'is gemaakt; de standaard bepaalt alleen wat ‘Nieuwe stem’ voorstelt.',
    defaultLabel: 'Standaard voor nieuwe stemmen',
    installed: 'Geïnstalleerd',
    commercialUse: 'Commercieel gebruik toegestaan',
    clonesTag: 'Kloont een stem',
    otherLanguages: (n: number) => 'Andere talen (' + n + ')',
    licenceUnknown: 'licentie niet vermeld',
    languagesInstalled: (list: string) => 'Geïnstalleerde talen: ' + list,
    addLanguage: 'Een taal toevoegen…',
    addLanguageInstall: 'Installeren',
    installedWithoutCloning: 'Geïnstalleerd zonder klonen',
    installedWithoutCloningToken: 'Geïnstalleerd zonder klonen: klonen vraagt een Hugging Face-token',
    installedWithoutCloningTerms: 'Geïnstalleerd zonder klonen: Hugging Face weigerde het token (accepteer de voorwaarden op de modelpagina)',
    gatePage: 'Modelpagina',
    candidatesTitle: 'Stemmodel',
    candidatesHelp: 'ZONOS3-Mini is de standaardkeuze. Pocket TTS is lichter; het klonen van stemmen vraagt een gratis Hugging Face-token (de kant-en-klare stemmen niet).',
    perLanguage: (size: string) => '' + size + ' voor uw taal',
    needsTokenToClone: 'klonen: Hugging Face-token',
    presetsTag: (n: number) => `${n} kant-en-klare stemmen`,
    noCloneTag: 'Kloont niet',
    designsTag: 'Ontwerpt stemmen op basis van een beschrijving',
    designStatedTag: 'Stemontwerp: volgens de maker, niet getest, niet in de app',
    userEntryTag: 'Uw item',
    userEntriesInvalidTitle: 'Niet gebruikte catalogusitems',
    userEntriesInvalidLead: 'Items in uw catalogusmap die de app niet kon accepteren, met de reden. Herstel of verwijder de map en start de app opnieuw.',
    userEntryInvalidTag: 'Niet gebruikt',
    installedIn: (path: string) => `Geïnstalleerd in ${path}`,
    envIn: (path: string) => `Python-omgeving: ${path}`,
    reveal: 'Toon in map',
    removeModelTitle: (name: string) => `${name} verwijderen?`,
    removeModelBody: (size: string, voices: number) =>
      `De bestanden en de eigen Python-omgeving (${size}) worden van deze ` +
      'computer verwijderd.' +
      (voices > 0
        ? ` ${voices} van je stemmen gebruiken het: ze blijven, maar kunnen pas weer spreken na een herinstallatie.`
        : ''),
    removeAssistantReason: 'De assistent spreekt met een van de stemmen: kies eerst een andere assistentstem.',
    presetsTitle: 'Kant-en-klare stemmen',
    listen: 'Luisteren',
    addVoice: 'Toevoegen aan mijn stemmen',
    added: 'Toegevoegd',
    removalBanner: (name: string) => `De assistent vraagt ${name} te verwijderen`,
    keepIt: 'Behouden',
    entryBanner: (name: string) => `De assistent stelt een catalogusvermelding voor: ${name}`,
    entryTitle: (name: string) => `${name} toevoegen aan de modelcatalogus?`,
    entryUnverified: 'Gemaakt door de assistent, niet gecontroleerd door Clone Studio.',
    entryFacts: (adapter: string, sources: string, licence: string, code: string, size: string, languages: string) =>
      `Een stemmodel dat wordt uitgevoerd door de adapter ${adapter} van Clone Studio. Bron: ${sources}. Licentie van de gewichten (gelezen uit de modelkaart): ${licence}; code: ${code}. Download: ${size}. Talen: ${languages}.`,
    entryClaimed: (claimed: string) => `De assistent noemde de licentie ${claimed}; de modelkaart zegt iets anders.`,
    entryNonCommercial: 'Deze licentie staat geen commercieel gebruik toe.',
    entryAfter: 'Er wordt nu niets gedownload: zodra het is toegevoegd, wordt de installatie aangeboden.',
    entryAdd: 'Aan de catalogus toevoegen',
    entryRefuse: 'Weigeren',
    entryReadCard: 'Modelkaart lezen',
    defaultError: 'Het standaardmodel kon niet worden opgeslagen.',

    cleanTitle: 'Geluid opschonen',
    cleanLead:
      '“Geluid opschonen” bij Nieuwe stem past deze modellen toe op een ' +
      'referentie voordat die wordt gekloond; je hoort beide versies en kiest.',
    cleanNone: 'In deze versie is geen opschoonmodel beschikbaar.',
    cleanerDenoiser:
      'Ruisonderdrukker voor spraak: vermindert constante geluiden en zachte ' +
      'muziek onder de stem; geen harde muziek of een tweede stem',
    cleanerSeparator: 'Stemscheider: verwijdert achtergrondmuziek',
    cleanRemoveBody: (size: string) =>
      `Het model (${size}) wordt van deze computer verwijderd. “Geluid ` +
      'opschonen” biedt dan aan het opnieuw te downloaden.',

    detectorTitle: 'Spraakdetectie',

    detectorLead:

      'Handsfree luisteren gebruikt dit model om te weten wanneer iemand spreekt. Het wordt gedownload de eerste keer dat handsfree luisteren aan staat en draait op deze computer.',

    speakerTitle: 'Stemherkenning',
    speakerLead:
      'Het filter „alleen de stem van de eigenaar” heeft dit model nodig om ' +
      'uw stem te herkennen, zodat de assistent alleen naar u luistert. Het ' +
      'draait op deze computer.',
    speakerPrintWaiting:
      'Uw stemafdruk wordt berekend zodra het model is geïnstalleerd.',
    speakerRemoveBody: (size: string) =>
      `Het model (${size}) wordt van deze computer verwijderd. Het filter ` +
      '„alleen de stem van de eigenaar” herkent uw stem pas weer als het ' +
      'opnieuw is geïnstalleerd.',

    isolationTitle: 'Stemscheiding',
    isolationLead:
      'Een stem uit een video isoleren gebruikt deze modellen, op deze ' +
      'computer. De scheider is nodig; de sprekerindeling is optioneel en ' +
      'helpt alleen als mensen tegelijk spreken.',
    isolationSeparator: 'Scheider, nodig om een stem te isoleren',
    isolationDiarizer: 'Sprekerindeling, optioneel: overlappende spraak',
    isolationWithEnv: (size: string) => `${size} met zijn Python-omgeving`,
    isolationRemoveBody: (size: string) =>
      `De bestanden (${size}) worden van deze computer verwijderd. Een stem ` +
      'uit een video isoleren heeft ze dan weer nodig.',

    llmTitle: 'Taalmodellen (assistent)',
    llmLead:
      'De intelligentie van de assistent als die op deze computer draait. Ze worden ' +
      'geïnstalleerd en gekozen in de instellingen van de assistent.',
    llmInstalled: (list) => `Geïnstalleerd: ${list}.`,
    llmInUse: (name) => `${name} (in gebruik)`,
    llmNone: 'Geen geïnstalleerd.',
    llmManage: 'Instellingen van de assistent openen',

    /** The tip at the top of the screen, and the brains of the Brain category. */
    askAssistant: 'Als de assistent is ingesteld, kunt u hem vragen de modellen te tonen.',
    brainsTitle: 'Intelligentiemodellen van de assistent',
    brainsLead: 'Het model dat antwoordt. Er wordt er één tegelijk gebruikt.',
    brainsNone: 'Er is er nog geen ingesteld.',
    brainState: {
      'in-use': 'In gebruik',
      ready: 'Gereed',
    },
    /** The cards of the assistant's providers (the stage's list of brains, same texts). */
    brainCards: {
      groupReady: 'Klaar voor gebruik',
      groupToSetUp: 'In te stellen',
      onThisComputer: 'Op deze computer',
      withApiKey: 'Met een API-sleutel',
      accessSubscription: (account: string) => `Met je ${account}-abonnement`,
      accessThisComputer: 'Lokaal model, er wordt niets verzonden',
      accessEndpoint: 'Een compatibele dienst, op zijn adres',
      modelsCount: (n: number) => plural('nl', n, {one: `1 model`, other: `${n} modellen`}),
      modelsNotKnownYet: 'de modellen worden getoond zodra het is ingesteld',
      state: {
        needs_key: 'Sleutel ontbreekt',
        needs_endpoint: 'Adres ontbreekt',
        not_signed_in: 'Aanmelden vereist',
        cli_missing: 'Programma te installeren',
        runtime_missing: 'Engine te installeren',
        model_not_installed: 'Model te installeren',
      },
      showOlder: (count: number) => `Oudere modellen tonen (${count})`,
      model: 'Model',
      variant: 'Variant',
      effort: 'Redeneerinspanning',
      effortAt: (level: string) => `inspanning: ${level}`,
      recommended: 'Aanbevolen voor gesprekken',
      defaultModel: 'Het standaardmodel van het programma',
    },
  },

  assistant: {
    title: 'Assistent',
    lead:
      'Programma’s op deze computer, zoals een AI-agent, kunnen je stemmen ' +
      'gebruiken: een tekst uitspreken, audio transcriberen, zien wat er ' +
      'geïnstalleerd is. Niets is bereikbaar vanaf het netwerk, en een stem ' +
      'wordt nooit gekloond zonder jouw goedkeuring hier.',

    connectionTitle: 'Toegang voor agents',
    connectionLead:
      'Een lokale server waarmee AI-agents verbinden via MCP, het Model ' +
      'Context Protocol. Alleen programma’s op deze computer met het ' +
      'toegangstoken kunnen hem gebruiken.',
    switchLabel: 'Agents op deze computer toestaan',
    statusOff: 'Uit. Geen enkel programma kan Clone Studio gebruiken.',
    statusRunning: 'Actief op',
    statusErrorTitle: 'De server kon niet starten',
    statusErrorHint: 'Kies hieronder een andere poort en pas die toe.',
    statusLoadError: 'De status van de lokale server kon niet worden gelezen.',
    actionError: 'De wijziging kon niet worden doorgevoerd.',
    portLabel: 'Poort',
    portHint:
      'Tussen 1024 en 65535. Na een wijziging moeten de agents opnieuw ' +
      'worden ingesteld.',
    portInvalid: 'Typ een geheel getal tussen 1024 en 65535.',
    portApply: 'Toepassen',
    tokenLabel: 'Toegangstoken',
    tokenHint: 'Een wachtwoord voor agents. Deel het niet.',
    tokenShow: 'Token tonen',
    tokenHide: 'Token verbergen',
    tokenCopy: 'Token kopiëren',
    regenerate: 'Nieuw token',
    regenerateTitle: 'Het toegangstoken vervangen?',
    regenerateBody:
      'Agents die met het huidige token zijn ingesteld, werken meteen niet ' +
      'meer, tot je ze de nieuwe configuratie geeft.',
    regenerateConfirm: 'Token vervangen',
    configLabel: 'Configuratie voor een MCP-client',
    configHint:
      'Plak die in de MCP-instellingen van de client, bijvoorbeeld een ' +
      '.mcp.json-bestand. Het token staat erin.',
    configCopy: 'Configuratie kopiëren',
    commandLabel: 'Of met de opdrachtregel van Claude Code',
    commandCopy: 'Opdracht kopiëren',
    copied: 'Gekopieerd',
    copyFailed: 'Kopiëren naar het klembord is mislukt.',

    toolsTitle: 'Wat een agent kan doen',
    tools: {
      list_voices: 'Je stemmen zien: naam, taal, model.',
      list_models: 'Zien welke modellen geïnstalleerd zijn.',
      speak:
        'Een tekst uitspreken met een van je stemmen. De audio komt bij ' +
        'Genereren en wordt via je luidsprekers afgespeeld.',
      stop_speaking: 'Stoppen met praten, zonder ooit je eigen geluiden te stoppen.',
      transcribe_file: 'Opschrijven wat er gezegd wordt in een audiobestand op deze computer.',
      listen: 'Je microfoon een paar seconden opnemen en opschrijven wat je zegt.',
      request_voice_clone:
        'Vragen om een stem te klonen uit een audiobestand. Alleen op verzoek: ' +
        'jij keurt het hier goed of af.',
      get_clone_request: 'Nagaan wat je op het verzoek hebt geantwoord.',
    },
    onRequest: 'Jij keurt goed',

    requestsTitle: 'Kloonverzoeken',
    requestsLead:
      'Een verzoek wacht 10 minuten op je antwoord en verloopt dan. Verzoeken ' +
      'worden vergeten als Clone Studio afsluit.',
    requestsEmpty: 'Geen enkele agent heeft gevraagd een stem te klonen.',
    requestsLoadError: 'De kloonverzoeken konden niet worden geladen.',
    requestMeta: (language, model, when) => `${language} · ${model} · ${when}`,
    review: 'Bekijken',
    states: {
      pending: 'Wacht op jou',
      cloning: 'Wordt gemaakt',
      approved: 'Goedgekeurd',
      rejected: 'Afgewezen',
      failed: 'Mislukt',
      expired: 'Verlopen',
    },
    expiresIn: (time) => `Verloopt over ${time}`,
    approvedVoice: (name) => `Stem ‘${name}’ gemaakt`,
    approvedVoiceGone: (id) => `Stem gemaakt (id ${id}), inmiddels verwijderd`,

    bannerPending: (name) => `Een agent vraagt een stem te klonen: ‘${name}’`,
    bannerMore: (n) => (n === 1 ? 'en nog 1 verzoek' : `en nog ${n} verzoeken`),
    bannerCloning: (name) => `De stem ‘${name}’ wordt gemaakt voor een agent…`,
    bannerDone: (name) => `De stem ‘${name}’ is klaar`,
    bannerFailed: (name) => `De stem ‘${name}’ kon niet worden gemaakt`,
    bannerRecording: 'Rond je opname af om het verzoek te bekijken.',
    deletionBanner: (n: number) =>
      n === 1 ? 'De assistent vraagt 1 stem te verwijderen.' : `De assistent vraagt ${n} stemmen te verwijderen.`,
    deletionTitle: (n: number) => (n === 1 ? '1 stem verwijderen?' : `${n} stemmen verwijderen?`),
    deletionConfirm: (n: number) => (n === 1 ? 'Stem verwijderen' : `${n} stemmen verwijderen`),
    deletionKeep: 'Bewaren',
    deletionBody:
      'De assistent vroeg deze stemmen te verwijderen. Zijn eigen stem wordt ' +
      'nooit verwijderd. Al gemaakte audio blijft bewaard. Dit kan niet ' +
      'ongedaan worden gemaakt.',
    deletionDone: (n: number) => (n === 1 ? '1 stem verwijderd.' : `${n} stemmen verwijderd.`),
    deletionKept: (name: string) => `“${name}” is bewaard: het is de stem van de assistent.`,
    deletionFailed: (list: string) => `Niet verwijderd: ${list}.`,
    installKindVoice: 'stemmodel (spraaksynthese)',
    installLanguages: (list: string) => 'Talen: ' + list + '.',
    installPresetsOnly: 'Zonder Hugging Face-token worden alleen de kant-en-klare stemmen geïnstalleerd; voeg een token toe in Instellingen en installeer opnieuw om te klonen.',
    installCloningToo: 'Ook klonen installeren (token nodig)',
    installPresetsOnlyConfirm: (s: string) => `Alleen de kant-en-klare stemmen installeren (${s})`,
    installWithCloning: 'Uw Hugging Face-token wordt gebruikt voor de beschermde kloonbestanden.',
    installRuntime: (runtime: string, size: string) => `Het heeft de engine ${runtime} (${size}) nodig, die vlak ervoor wordt geïnstalleerd.`,
    installGatePage: 'De kloonbestanden zijn beschermd: accepteer de voorwaarden van de auteur met uw Hugging Face-account op de modelpagina (link hierboven).',
    installGateTerms: 'Voorwaarden van de auteur (in het Engels):',
    installKindStt: 'spraakherkenningsmodel',
    installPhases: {
      preparing: 'Voorbereiden',
      downloading: 'Bestanden downloaden',
      installing: 'Afhankelijkheden installeren',
      finishing: 'Installatie afronden',
      cancelled: 'Installatie geannuleerd',
    },
    installRunning: (name: string) => `${name} wordt geïnstalleerd…`,
    installBanner: (name: string, size: string) => `De assistent vraagt ${name} te installeren (${size}).`,
    useBanner: (name: string) => `De assistent vraagt ${name} te gebruiken.`,
    installDoneUsed: (name: string) => `${name} is geïnstalleerd en in gebruik.`,
    installDone: (name: string) => `${name} is geïnstalleerd.`,
    installTitle: (name: string) => `${name} installeren?`,
    useTitle: (name: string) => `${name} gebruiken?`,
    installHide: 'Verbergen',
    installRefuse: 'Niet nu',
    offerAfterInstall: 'Na de installatie kun je kiezen of je het wilt gebruiken.',
    acceptDownload: (licence: string, size: string) => `Licentie ${licence} accepteren en downloaden (${size})`,
    installConfirm: (size: string) => `Downloaden (${size})`,
    useConfirm: 'Gebruiken',
    installBody: (kind: string, licence: string) => `Een ${kind}, licentie ${licence}, gedownload naar deze computer.`,
    installUseVoice: 'Daarna wordt het het standaardmodel voor nieuwe stemmen.',
    installUseStt: 'Daarna wordt het het gebruikte spraakherkenningsmodel.',
    installFailed: (name: string, error: string) =>
      `${name} kon niet worden geïnstalleerd: ${error} De download gaat verder vanuit het scherm Modellen.`,
    show: 'Tonen',
    dismiss: 'Sluiten',
    expiredNotice: (name) =>
      `Het verzoek om ‘${name}’ te klonen is verlopen voordat je antwoordde. ` +
      'De agent kan het opnieuw vragen.',

    dialogTitle: 'Een agent vraagt een stem te klonen',
    dialogCount: (n, total) => `Verzoek ${n} van ${total}`,
    dialogWho:
      'De assistent in Clone Studio, of een AI-agent op deze computer die via ' +
      'de lokale toegang verbonden is, vraagt de stem in deze opname te klonen.',
    dialogWarning:
      'Het kan de stem van iemand anders zijn. Luister ernaar. Keur het alleen ' +
      'goed als het je eigen stem is, of als die persoon je toestemming heeft ' +
      'gegeven om die te klonen.',
    fieldName: 'Voorgestelde naam',
    fieldLanguage: 'Taal',
    fieldModel: 'Model',
    fieldFile: 'Audiobestand',
    fieldDuration: 'Lengte',
    fieldTranscript: 'Wat er gezegd wordt, volgens de agent',
    transcriptNone:
      'Geen tekst opgegeven: de spraakherkenning schrijft die op als je goedkeurt.',
    transcriptNotNeeded: 'Geen tekst opgegeven; dit model heeft er geen nodig.',
    cutNote: 'Alleen ongeveer de eerste 10 seconden spraak worden voor de stem bewaard.',
    timeLeft: (time) => `Verloopt over ${time}`,
    listen: 'Beluisteren',
    stopListening: 'Stoppen',
    listenDuringRecording: 'Niet tijdens een opname.',
    modelNotInstalled: (model) =>
      `${model} is niet geïnstalleerd. Installeer het via Modellen en kom ` +
      'terug voordat het verzoek verloopt.',
    consent:
      'Dit is mijn eigen stem, of de persoon die in deze opname spreekt heeft ' +
      'me toestemming gegeven om zijn of haar stem te klonen.',
    consentNeeded: 'Vink het vakje hierboven aan om goed te keuren.',
    approve: 'Goedkeuren en klonen',
    reject: 'Afwijzen',
    later: 'Later beslissen',
    otherCloning: 'Er wordt al een andere stem gemaakt. Wacht tot die klaar is.',
    cloningTitle: (name) => `‘${name}’ wordt gemaakt`,
    doneTitle: (name) => `‘${name}’ is klaar`,
    doneBody:
      'De stem staat bij Stemmen. De agent kan er nu mee spreken; het id ' +
      'krijgt hij te zien als hij zijn verzoek opvraagt.',
    failedTitle: 'De stem kon niet worden gemaakt',
    failedBody: 'Het verzoek is gesloten. De agent kan het opnieuw vragen.',
    openVoices: 'Stemmen openen',
    next: 'Volgend verzoek',
  },

  brain: {
    lead:
      'Kies waar de assistent denkt. Luisteren en spreken blijven altijd op ' +
      'deze computer; alleen het denken kan door een online dienst worden gedaan.',
    loadError: 'De instellingen van de assistent konden niet worden gelezen.',
    setupNeedsStt: 'Kies een kaart of installeer een spraakherkenningsmodel om met je stem te antwoorden.',
    resumeSetup: 'Configuratie hervatten',
    setupTitle: 'De assistent instellen',
    setupLead:
      'De assistent heeft een taalmodel nodig om je te begrijpen en te ' +
      'antwoorden. Dat kan op deze computer draaien, of bij een online dienst ' +
      'waar je een account hebt.',
    setupInChat: 'Rond het instellen af op het tabblad Gesprek.',
    readyTitle: 'De assistent is klaar',
    readyBody: 'Je kunt deze keuzes later wijzigen in Instellingen.',
    start: 'Gesprek beginnen',
    providerSection: 'Intelligentieaanbieder',
    sideLocal: 'Op deze computer',
    sideLocalHint:
      'Privé: niets verlaat deze computer. Een download van 6 tot 7 GB, en ' +
      '8 tot 9 GB geheugen terwijl hij denkt.',
    sideHosted: 'Een online model',
    sideHostedHint:
      "Claude, ChatGPT of een andere dienst, met je eigen API-sleutel, of via Claude Code of Codex met je abonnement. Je berichten worden ernaartoe gestuurd; audio nooit.",
    providerLabel: 'Dienst',
    providerNames: {
      local: 'Lokaal model',
      anthropic: 'Claude (Anthropic)',
      openai: 'ChatGPT (OpenAI)',
      google: 'Gemini (Google)',
      custom: 'Eigen endpoint',
      'claude-cli': "Claude Code (je aanmelding)",
      'codex-cli': "Codex (je aanmelding)",
      'agy-cli': "Antigravity (je aanmelding)",
      'opencode-cli': "opencode (uw aanbieders)",
    },
    onThisComputer: 'op deze computer',
    use: (name) => `${name} gebruiken`,
    isActive: (name) => `${name} is de intelligentie van de assistent.`,
    activeButMissing: (reason) => `In gebruik, maar niet klaar: ${reason}`,
    missing: {
      cli: "het programma moet geïnstalleerd en aangemeld zijn (zie hierboven).",
      'runtime-unsupported': 'lokale modellen kunnen niet op deze computer draaien.',
      'local-model': 'installeer hieronder een model.',
      'base-url': 'vul het adres van het endpoint in.',
      'api-key': 'vul een API-sleutel in.',
      model: 'kies een model.',
    },

    unsupportedTitle: 'Lokale modellen zijn niet beschikbaar op deze computer',
    unsupportedBody:
      'Clone Studio heeft nog geen lokale runtime voor dit systeem. Kies in ' +
      'plaats daarvan een online model.',
    localMemory:
      'Een lokaal model heeft 8 tot 9 GB geheugen nodig terwijl het denkt, ' +
      'dus het kan niet naast het OmniVoice-stemmodel in het geheugen blijven: ' +
      'het ene wordt uit het geheugen gehaald terwijl het andere werkt. Laat ' +
      'de assistent voor snelle antwoorden spreken met een ZONOS3-Mini-stem, ' +
      'die er wel naast past.',
    localSpeed:
      'De snelheid hangt af van deze computer: het eerste antwoord wacht een ' +
      'paar seconden tot het model geladen is, en na 5 minuten zonder gebruik ' +
      'wordt het uit het geheugen gehaald.',
    recommended: 'Aanbevolen',
    inMemory: 'In geheugen',
    modelDownloadSize: (size) => `Download van ${size}`,
    modelMemory: (size) => `${size} geheugen`,
    modelContext: (tokens) => `${tokens} tokens context`,
    otherDownload: 'Er wordt al een ander model gedownload; wacht tot dat klaar is.',
    removeDuringDownload: 'Niet terwijl er een model wordt gedownload.',
    downloadTitle: (name) => `${name} downloaden?`,
    downloadBody: (size, memory, runtime) =>
      `Er wordt ${size} gedownload, plus de eerste keer de llama.cpp-runtime ` +
      `(${runtime}). Terwijl het denkt, gebruikt het model ${memory} ` +
      'geheugen. De download kan worden geannuleerd en later worden hervat.',
    removeSelectedBody: (size) =>
      `Het bestand (${size}) wordt van deze computer gewist. Het is het model ` +
      'in gebruik: de assistent kan niet lokaal antwoorden tot er een ander ' +
      'is geïnstalleerd en gekozen.',
    runtimeInstalled: (build, size) =>
      `llama.cpp-runtime ${build} geïnstalleerd (${size}).`,
    runtimeMissing: (runtime) => `De llama.cpp-runtime (${runtime}) wordt met het eerste model gedownload.`,
    unload: 'Geheugen nu vrijmaken',
    thinking: 'Nadenken',
    thinkingOff: 'Nadenken uit',
    thinkingOn: 'Nadenken aan',
    thinkingOffHint: 'Uit: antwoordt sneller (aanbevolen)',
    thinkingOnHint: 'Aan: denkt na voordat het antwoordt, trager',

    baseUrl: 'Adres van het endpoint',
    vision: 'Het model leest afbeeldingen',
    visionHint:
      'Alleen aanzetten als het model van deze dienst afbeeldingen accepteert: afbeeldingen die je in de weergave van de assistent plakt, worden er dan naartoe gestuurd.',
    baseUrlHint:
      'De basis van een OpenAI-compatibele API, bijvoorbeeld ' +
      'https://host/v1. https is verplicht, behalve op deze computer (localhost).',
    apiKey: 'API-sleutel',
    apiKeyOptional: 'API-sleutel (als het endpoint er een nodig heeft)',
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
      'Bewaard in de instellingen op deze computer en alleen naar deze ' +
      'dienst gestuurd. Hij wordt nooit meer volledig getoond.',
    cliTitle: "Programma",
    cliHint:
      "Clone Studio start dit programma met je eigen aanmelding (je abonnement): hier geen API-sleutel. Het gebruikt de gebruikslimieten van je abonnement, geen API-tegoed.",
    cliFound: (path, version) =>
      `Gevonden: ${path}, versie ${version}.`,
    cliAccount: (account) => `Aangemeld (${account}).`,
    cliAccountUnknown: "De aanmelding kon niet worden gecontroleerd; het eerste antwoord zal het laten zien.",
    cliInstallGuide: (program) => `Installatiehandleiding voor ${program}`,
    cliNotFound: (program) =>
      `De opdracht ${program} is niet gevonden. Installeer hem, of vul hieronder het volledige pad in.`,
    cliTooOld: (found, minimum, update) =>
      `Versie ${found} is te oud: Clone Studio heeft ${minimum} of nieuwer nodig. Voer ${update} uit in een terminal.`,
    cliUntested: (found, tested, install) =>
      `Versie ${found} is niet getest met Clone Studio: alleen ${tested} wordt geaccepteerd. Voer ${install} uit in een terminal.`,
    cliSignedOut: (command) =>
      `Niet aangemeld. Open een terminal, voer ${command} uit en meld je aan, en test dan opnieuw.`,
    cliPath: "Pad van het programma (optioneel)",
    cliPathPlaceholder: "Wordt automatisch gevonden",
    cliPathHint: "Alleen als het op een ongebruikelijke plek staat: het volledige pad.",
    modelListCliAliases:
      "De modellen van Claude Code met naam en versie; de korte naam die wordt doorgegeven volgt de updates van Claude Code. Elke andere model-ID kan worden ingetypt.",
    /** One per model note key (`ProviderModel.noteKey`): Claude Code's own descriptions. */
    modelRecommended: "Aanbevolen voor gesprekken",
    modelSpeedHint:
      "Tragere modellen antwoorden later: het aanbevolen model biedt de beste balans tussen reactietijd en intelligentie voor een gesprek.",
    modelNotes: {
      fastest: "Het snelst voor korte antwoorden",
      efficient: "Het efficiëntst voor eenvoudige taken",
      everyday: "Voor complex werk en dagelijkse taken",
      toughest: "Voor de zwaarste uitdagingen",
      earlier: "Eerdere versie",
    },
    privacyAgent: {
      'claude-code':
        "Claude Code is de programmeeragent van Anthropic. Hier draait hij met alle ingebouwde tools uit (geen opdrachten, geen toegang tot bestanden, geen web) en mag hij alleen de tools van Clone Studio gebruiken.",
      codex:
        "Codex is de programmeeragent van OpenAI. Hier draait hij met alle ingebouwde tools uit (geen opdrachten, geen toegang tot bestanden, geen web), in zijn alleen-lezen sandbox, en mag hij alleen de tools van Clone Studio gebruiken.",
      antigravity:
        "Antigravity CLI is de programmeeragent van Google. Hier draait hij met alle ingebouwde tools uit (geen opdrachten, geen toegang tot bestanden, geen web) en mag hij alleen de tools van Clone Studio gebruiken.",
    },
    privacyCliTerms: "Het wordt verstuurd onder de voorwaarden en het gegevensbeleid van je abonnement.",
    privacyCliHistory:
      "Het programma houdt ook zelf een verslag van deze gesprekken bij op deze computer, in zijn eigen map (~/.claude, ~/.codex of ~/.gemini).",
    apiKeySaved: (hint) => `Sleutel opgeslagen: ${hint}`,
    apiKeyReplace: 'Vervangen',
    apiKeyClear: 'Sleutel verwijderen',
    apiKeyClearTitle: 'De API-sleutel verwijderen?',
    apiKeyClearBody:
      'De assistent kan deze dienst niet meer gebruiken tot je opnieuw een ' +
      'sleutel invult.',
    test: 'Verbinding testen',
    testOk: 'Verbonden',
    testFailed: 'De verbinding is mislukt',
    testOkBody: (models, ms) =>
      [
        models !== null ? `${models} model(len) beschikbaar` : null,
        ms !== null ? `antwoord in ${ms} ms` : null,
      ]
        .filter(Boolean)
        .join(', ') || 'De dienst heeft de sleutel geaccepteerd.',
    model: 'Model',
    modelChoose: 'Kiezen…',
    modelOther: 'Een ander model (typ het id)…',
    modelPlaceholder: 'Model-id',
    modelBackToList: 'Terug naar de lijst',
    modelRefresh: 'Lijst met modellen vernieuwen',
    apply: 'Toepassen',
    modelListFetched: (n, when) => `${n} model(len) vermeld door de dienst, ${when}.`,
    modelListSuggested: 'Voorgestelde modellen; vernieuw om die van je account te tonen.',
    modelListNeedsKey: 'Vul een API-sleutel in om de modellen van je account te tonen.',
    modelListNeedsUrl: 'Vul het adres van het endpoint in om de modellen ervan te tonen.',
    modelListError: (reason) => `De lijst kon niet worden opgehaald: ${reason}`,
    effort: 'Inspanning',
    effortHint: 'Meer inspanning kan betere antwoorden geven, maar trager en duurder.',
    effortDefault: (level) => `Standaard van het model (${level})`,
    effortDefaultUnknown: 'Standaard van het model',
    effortShort: (level) => `inspanning ${level}`,
    effortUnverified: 'Niet geverifieerd',
    effortUnverifiedHint:
      'De dienst vermeldt niet welke niveaus dit model accepteert: sommige ' +
      'kunnen worden geweigerd, en dan mislukt het antwoord met een duidelijke ' +
      'foutmelding.',
    effortLevels: {
      none: 'geen',
      minimal: 'minimaal',
      low: 'laag',
      medium: 'gemiddeld',
      high: 'hoog',
      xhigh: 'zeer hoog',
      max: 'maximaal',
    },

    privacyLocal: 'Dit endpoint staat op deze computer: niets verlaat hem.',
    privacyTitle: (where) => `Wat ${where} ontvangt`,
    privacyLead: (where) =>
      'Met deze dienst draait het taalmodel van de assistent op de servers ' +
      `van ${where}. Om je te antwoorden, ontvangt het:`,
    privacySent: {
      conversation: 'Wat je typt en wat de assistent antwoordt.',
      transcriptions:
        'De tekst van wat je zegt, en van de audiobestanden die de assistent ' +
        'uitschrijft (nooit de audio zelf).',
      'voice-list':
        'De namen en talen van je stemmen (geen opnames, geen bestandspaden).',
      'tool-results':
        'Wat de tools van de app teruggeven: lijsten met stemmen en modellen, ' +
        'transcripties, de status van kloonverzoeken, bestandspaden die je ' +
        'noemt, waar de stemmodellen op deze computer zijn geïnstalleerd.',
      pasted: 'Wat je in de weergave van de assistent plakt of sleept: teksten en afbeeldingen.',
      guides: 'De taakhandleidingen die voor een verzoek worden gebruikt (meegeleverd of van u).',
      instructions: 'De instructies van de assistent (de systeemprompt).',
    },
    privacyNeverTitle: 'Het ontvangt nooit:',
    privacyNever: {
      audio:
        'Audio: je opnames, je stemmen en de spraak die ze maken. ' +
        'Spraakherkenning en spraaksynthese blijven op deze computer.',
      'api-keys-of-other-providers': 'De API-sleutels van de andere diensten.',
    },
    privacyGoogleFreeTier:
      'Bij het gratis niveau van Google (een sleutel zonder facturering) gebruikt Google wat het ontvangt en de antwoorden om zijn producten te leveren, te verbeteren en te ontwikkelen, en mensen bij Google kunnen ze lezen: stuur geen gevoelige, vertrouwelijke of persoonlijke informatie. Met facturering ingeschakeld (betaald niveau) gebruikt Google ze niet om zijn producten te verbeteren en bewaart het ze maar een beperkte tijd.',
    privacyTerms:
      'Op wat de dienst ontvangt, zijn zijn eigen voorwaarden en ' +
      'gegevensbeleid van toepassing.',

    languageTitle: 'Taal',
    language: 'De assistent spreekt',
    languageHint:
      'De taal van zijn instructies, en de taal waarin hij luistert als je ' +
      'tegen hem praat.',
    handsFreeTitle: 'Handsfree gesprek',
    handsFreeLead:
      'Zet u aan met de schakelaar Handsfree naast het berichtveld. De ' +
      'spraakdetector (0,9 MB) wordt de eerste keer gedownload.',
    responsiveness: 'Antwoorden na een pauze van',
    responsivenessNames: {
      quick: 'Snel (0,5 s)',
      balanced: 'Gebalanceerd (0,7 s)',
      patient: 'Geduldig (1,1 s)',
    },
    responsivenessHints: {
      quick: 'Antwoordt sneller; een aarzeling kan uw zin in tweeën knippen.',
      balanced: 'De gewone pauze aan het eind van een zin.',
      patient: 'Als u midden in een zin pauzeert om na te denken.',
    },
    interruption: 'Onderbreken met je stem',
    interruptionNames: {
      off: 'Uit',
      speakers: 'Via luidsprekers',
      headphones: 'Met koptelefoon',
    },
    interruptionHint:
      'Praat terwijl de assistent antwoordt om hem te onderbreken; alleen ' +
      '‘stop’ laat hem gewoon zwijgen. Via luidsprekers haalt echo-onderdrukking ' +
      'zijn eigen stem uit de microfoon; met een koptelefoon hoeft er niets weg. ' +
      'Uit: hij hoort je pas als hij klaar is.',
    atLaunch: 'Handsfree aanzetten als Clone Studio start',
    atLaunchHint: 'De microfoon gaat dan open zodra de app start.',
    otherSounds: 'Geluid van andere programma\'s negeren',
  },

  chat: {
    pauseAssistant: 'Assistent pauzeren',
    usingVoice: (name: string) => `Stem ${name} in gebruik`,
    clearActiveVoice: 'Stop met het gebruiken van deze stem',
    resumeListening: 'Luisteren hervatten',
    tabChat: 'Gesprek',
    tabBrain: 'Instellingen',
    tabAgents: 'Toegang voor agents',
    loadError: 'Het gesprek kon niet worden geladen.',
    openSettings: 'Instellingen openen',

    voiceLabel: 'Antwoorden uitgesproken door',
    voiceAuto: 'Automatisch',
    voiceFast: 'snel',
    voiceSlow: 'trager',
    voiceNotInstalled: 'model niet geïnstalleerd',
    speakAnswers: 'Antwoorden voorlezen',
    voiceSlowWarning: (name) =>
      `‘${name}’ is een OmniVoice-stem: met het lokale model wacht elk ` +
      'antwoord een paar seconden langer terwijl de modellen in het geheugen ' +
      'wisselen.',
    noVoice: 'Nog geen stem: antwoorden worden alleen als tekst getoond.',
    slowVoiceTitle: (name) => `Spreken met ‘${name}’?`,
    slowVoiceBody:
      'Deze stem gebruikt OmniVoice, dat niet naast het lokale taalmodel in ' +
      'het geheugen kan blijven. Elk antwoord wacht dan een paar seconden ' +
      'langer terwijl het ene model uit het geheugen wordt gehaald en het ' +
      'andere wordt geladen. Een ZONOS3-Mini-stem voorkomt dat.',
    slowVoiceConfirm: 'Deze stem toch gebruiken',

    tools: {
      list_voices: 'Je stemmen opvragen',
      list_models: 'Geïnstalleerde modellen nagaan',
      speak: 'Spreken met een stem',
      stop_speaking: 'Spraak stoppen',
      transcribe_file: 'Een audiobestand uitschrijven',
      listen: 'Luisteren naar de microfoon',
      request_voice_clone: 'Gevraagd een stem te klonen',
      get_clone_request: 'Een kloonverzoek nagaan',
      request_voice_deletion: 'Gevraagd stemmen te verwijderen',
      request_model_install: 'Gevraagd een model te installeren',
    },

    retry: 'Opnieuw proberen',

    errors: {
      'not-configured': 'De assistent is niet volledig ingesteld voor deze dienst.',
      auth: 'De API-sleutel is geweigerd.',
      'permission-denied': 'Deze sleutel mag dit model niet gebruiken.',
      'model-not-found': 'Dit model bestaat niet, of je account kan het niet gebruiken.',
      'unsupported-effort': 'Dit model accepteert het gekozen inspanningsniveau niet.',
      'invalid-request': 'De dienst heeft het verzoek geweigerd.',
      'rate-limited': 'Te veel verzoeken op dit moment.',
      'quota-exceeded': 'Geen tegoed meer, of de uitgavenlimiet is bereikt.',
      overloaded: 'De dienst is overbelast.',
      server: 'De dienst kon geen antwoord geven.',
      network: 'De dienst is niet bereikbaar. Controleer de internetverbinding.',
      timeout: 'De dienst deed er te lang over om te antwoorden.',
      interrupted: 'De verbinding werd midden in het antwoord verbroken.',
      cancelled: 'Gestopt.',
      'local-model': 'Het lokale model is niet geïnstalleerd, of kon niet starten.',
      'insufficient-memory':
        'Niet genoeg vrij geheugen om het lokale model te laden. Sluit enkele apps of gebruik een gehost model.',
      protocol: 'Het antwoord kon niet worden gelezen.',
      refusal: 'Het model heeft dit verzoek geweigerd.',
      'max-tokens': 'Het antwoord is afgekapt: het bereikte de lengtelimiet.',
      transcription: 'De spraakherkenning is mislukt.',
      audio: 'De microfoon kon niet worden gebruikt.',
      'cli-not-found':
        "Het opdrachtregelprogramma is niet gevonden op deze computer.",
      'cli-not-logged-in':
        "Het opdrachtregelprogramma is niet aangemeld: meld je aan vanuit een terminal en probeer het opnieuw.",
      'cli-too-old':
        "Het opdrachtregelprogramma is te oud: werk het bij.",
      'cli-untested':
        "Deze versie van het opdrachtregelprogramma is niet getest met Clone Studio: installeer de geteste versie.",
      'cli-unsafe':
        "Gestopt voor de veiligheid: het programma probeerde iets anders te doen dan de tools van Clone Studio te gebruiken.",
    },
  },

  assistantVoice: {
    title: 'Stem van de assistent',
    lead:
      'Een stem hoort bij het spraakmodel dat haar maakte, dus een model kiezen ' +
      'beperkt de stemmen die je kunt kiezen.',
    modelLegend: 'Spraakmodel',
    autoSub: 'De assistent kiest een stem, bij voorkeur een snelle.',
    voiceCount: (n) =>
      n === 0 ? 'Nog geen stem' : n === 1 ? '1 van je stemmen' : `${n} van je stemmen`,
    notInstalled: 'niet geïnstalleerd',
    fast: 'snel voor de assistent',
    slow: 'trager met het lokale model',
    noVoiceHint: 'Maak bij Stemmen een stem met dit model om het hier te gebruiken.',
    notInstalledHint: 'Installeer het bij Modellen om het hier te gebruiken.',
    voiceLegend: 'Stem',
    autoNow: (name, detail) =>
      `Voorlopig spreekt de assistent met ‘${name}’ (${detail}). Kies een model ` +
      'om de stem zelf te kiezen.',
    inUse: 'in gebruik',
    pickedCurrent: (name) => `‘${name}’ blijft: de assistent gebruikte haar al.`,
    pickedRecent: (name) =>
      `Gewisseld naar ‘${name}’, de stem van dit model waarmee je het laatst genereerde.`,
    pickedNewest: (name) => `Gewisseld naar ‘${name}’, de nieuwste stem van dit model.`,
  },

  // Projects screen (projects branch).
  projects: {
    title: 'Projecten',
    lead: 'Waar je met de assistent aan hebt gewerkt, het laatst gebruikte eerst. Hervat er een om er weer aan te werken met zijn intelligentie.',
    errorTitle: 'Projecten',
    emptyTitle: 'Nog geen project',
    empty: 'Start er een met je stem: zeg ‘start een nieuw project’ en dan wat er moet gebeuren, of ‘ik wil werken aan Clone Studio’. De assistent vraagt met welk LLM je wilt werken.',
    current: 'Huidig',
    brain: (brain: string) => 'Met ' + brain + '',
    lastUsed: (when: string) => 'gebruikt ' + when + '',
    noCode: 'Nog geen repository gekoppeld. Kies een repository om codeertaken in een aparte sessie uit te voeren.',
    resume: 'Hervatten',
    remove: 'Verwijderen',
    removeTitle: (name: string) => '‘' + name + '’ verwijderen?',
    removeBody: 'Het project verdwijnt uit deze lijst. Bestanden en de geschiedenis van het programma van de leverancier blijven.',
    removeConfirm: 'Verwijderen',
    chooseRepo: "Repository kiezen",
    repoAttached: (path: string) => 'Repository: ' + path,
    startTask: "Nieuwe taak",
    taskGoalPlaceholder: "Beschrijf wat de coding-agent moet bouwen of oplossen…",
    launchTask: "Starten",
    cancelTask: "Annuleren",
    tasksTitle: "Dev-inbox",
    tasksEmpty: "Nog geen achtergrondtaken.",
    allowOnce: "Eenmalig toestaan",
    deny: "Weigeren",
    replyPlaceholder: "Reageer op deze taak…",
    sendReply: "Versturen",
    merge: "Samenvoegen",
    keepBranch: "Branch bewaren",
    discard: "Verwijderen",
    settleConfirmTitle: (title: string) => '“' + title + '” afronden?',
    settleMergeBody: "Voegt deze branch samen met de huidige branch en verwijdert de worktree.",
    settleDiscardBody: "Verwijdert deze worktree en de lokale branch.",
    diffStats: (commits: number, files: number, ins: number, del: number) => commits + ' commits · ' + files + ' bestanden · +' + ins + ' -' + del,
    voiceHint: 'Zeg: ‘start een project’ of ‘hervat het project …’ om een project met je stem te starten of voort te zetten.',
    providersUsed: (list: string) => 'Gebruikte aanbieders: ' + list,
    resumeReady: (program: string) => 'Sessie opgeslagen (' + program + ')',
    quotaRemaining: (detail: string) => 'Resterend quotum: ' + detail,
    quotaLowTitle: 'Weinig resterend quotum',
    quotaLowBody: (provider: string, pct: number) => provider + ' heeft nog ' + pct + '% quotum over. Overweeg om van aanbieder te wisselen.',
    quotaLowGeneric: (provider: string) => 'Het resterende quotum voor ' + provider + ' is laag. Overweeg om van aanbieder te wisselen.',
    quotaWindowFiveHour: '5 u',
    quotaWindowWeekly: 'week',
    composerPlaceholder: 'Beschrijf of dicteer wat je aan dit project wilt laten doen…',
    composerContinuePlaceholder: 'Ga verder met de agent of dicteer de volgende stap…',
    composerHint: 'Enter om te verzenden · Shift+Enter voor een nieuwe regel',
    repoRequiredTitle: 'Kies eerst een Git-map',
    repoRequiredBody: 'Koppel de lokale Git-repository van dit project zodat de agent code kan lezen en bewerken in een aparte branch.',
    changeRepo: 'Map wijzigen',
    dictate: 'Dicteren',
    stopDictate: 'Stoppen',
    transcribing: 'Transcriberen…',
    send: 'Verzenden',
    policySupervised: 'Bevestiging vragen',
    policyAuto: 'Automatisch in branch',
    continuingSession: 'Actieve sessie voortzetten',
    newBranch: 'Nieuwe branch',
    openChat: 'Gesprek openen',
    activityTitle: 'Projectactiviteit',
    otherProjectsActivity: 'Andere projecten',
    statusQueued: 'In wachtrij',
    statusRunning: 'Bezig',
    statusNeedsInput: 'Goedkeuring nodig',
    statusDone: 'Klaar',
    statusFailed: 'Mislukt',
    statusSettled: 'Afgerond',
    newProject: 'Nieuw project',
    allProjects: 'Alle projecten',
    openProject: 'Openen',
    projectNameLabel: 'Projectnaam',
    projectNamePlaceholder: 'Bijv. Clone Studio, Website-herontwerp…',
    projectGoalLabel: 'Doel (optioneel)',
    projectGoalPlaceholder: 'Waar gaat dit project over?',
    projectProviderLabel: 'Aanbieder',
    projectModelLabel: 'Model',
    create: 'Maken',
    noReadyProvider: 'Er is nog geen aanbieder gereed. Stel er eerst een in bij de assistentinstellingen.',
  },

  artifacts: {
    title: 'Artefacten',
    lead:
      'Alles wat Clone Studio op deze computer bewaart: de modellen, de ' +
      'programma’s die ze uitvoeren, je stemmen en je audio. Niets wordt ' +
      'ergens anders opgeslagen.',
    dataDir: 'Gegevensmap van de app',
    total: 'Totaal op schijf',
    totalNote:
      'De Python-omgeving en de pakketcache delen bestanden, dus het totaal ' +
      'kan groter zijn dan de werkelijk gebruikte ruimte.',
    refresh: 'Vernieuwen',
    measuring: 'Schijfgebruik berekenen…',
    loadErrorTitle: 'De bestanden konden niet worden weergegeven',
    kinds: {
      model: 'Modellen',
      runtime: 'Runtimes',
      'user-data': 'Jouw gegevens',
      cache: 'Caches',
    },
    names: {
      'omnivoice-model': 'OmniVoice (modelgewichten)',
      'whisper-model': 'Whisper (spraakherkenning)',
      'parakeet-model': 'Parakeet (spraakherkenning)',
      'qwen3-asr-model': 'Qwen3-ASR (spraakherkenning)',
      'voxtral-model': 'Voxtral (spraakherkenning)',
      'nemotron-model': 'Nemotron (spraakherkenning)',
      'cohere-model': 'Cohere Transcribe (spraakherkenning)',
      'granite-model': 'IBM Granite Speech (spraakherkenning)',
      'canary-qwen-model': 'NVIDIA Canary-Qwen (spraakherkenning)',
      'vad-model': 'Silero VAD (spraakdetectie, handsfree)',
      'zonos3-mini-model': 'ZONOS3-Mini (modelgewichten)',
      'chatterbox-model': 'Chatterbox (modelgewichten)',
      'audiocpp-model': 'Voxtral TTS, Ming, Breeze (modelgewichten)',
      'llm-model': 'Taalmodellen van de assistent',
      'cleaner-model': 'Modellen voor geluid opschonen',
      'separator-model': 'Modellen voor stemscheiding',
      'diarize-model': 'Model voor overlappende spraak',
      'owner-voice': "Uw stemafdruk en opgenomen zinnen",
      'speaker-model': "Sprekerherkenningsmodel",
      'tts-models': 'Toegevoegde stemmodellen (Kokoro, Chatterbox, Qwen3-TTS…)',
      'tts-envs': 'Python-omgevingen van de toegevoegde stemmodellen',
      'python-env': 'Python-omgeving (OmniVoice)',
      uv: 'uv (Python-installer)',
      python: 'Python',
      'zonos3-mini-runtime': 'ZONOS3-Mini-runtime',
      'chatterbox-runtime': 'Chatterbox-runtime',
      'audiocpp-runtime': 'audio.cpp-runtime',
      'llama-runtime': 'llama.cpp-runtime (assistent)',
      'yt-dlp': 'yt-dlp (video downloaden)',
      voices: 'Stemprofielen',
      generated: 'Gegenereerde audio',
      settings: 'Instellingen',
      cache: 'Download- en bibliotheekcaches',
      recordings: 'Lopende opnames',
      downloads: 'Downloadgeheugen (audio van video’s, geïsoleerde stemmen)',
      guides: 'Uw taakhandleidingen',
      languages: 'Uw taalcorrecties',
      catalogue: 'Uw items in de modelcatalogus',
      stats: 'Duur van klonen en generaties',
      'messaging-sites': 'Uw berichtendiensten',
    },
    notInstalled: 'Niet geïnstalleerd',
    incomplete: (size: string) => `Onvolledig · ${size}`,
    empty: 'Leeg',
    reveal: 'Tonen in map',
    copy: 'Pad kopiëren',
    copied: 'Pad gekopieerd',
    copyFailed: 'Het pad kon niet worden gekopieerd.',
    revealErrorTitle: 'Dit item kan niet worden getoond',
    /** The download memory's row: links remembered. */
    sources: (n: number) => `${n} ${n === 1 ? 'link onthouden' : 'links onthouden'}`,
    build: (backend: string) => `Variant: ${backend}`,
    buildCpu: 'Variant: alleen processor',
    buildUntested: 'Nog niet geprobeerd op dit soort computer.',
    overCap: 'Eén video alleen is groter dan de ingestelde ruimte: hij blijft tot hij wordt vervangen.',
  },
  presence: {
    states: {
      idle: 'wacht',
      paused: 'luisteren gepauzeerd',
      sleeping: 'slaapt, luistert alleen naar zijn naam',
      armed: 'wacht op je stem',
      loading: 'start op',
      listening: 'hoort je',
      working: 'werkt aan je verzoek',
      speaking: 'spreekt',
    },
    styleLabel: 'Weergavestijl',
    styles: {
      ring: 'Ring',
      bars: 'Balken',
      wave: 'Golf',
      orb: 'Bol',
      prism: 'Prisma',
    },
  },
  /** The stage inside the Assistant's Conversation tab, and its settings. */
  stagePanel: {
    frameTitle: 'De assistent',
    presenceTitle: 'De spraakanimatie van de assistent',
    starting: 'De assistent start…',
    offTitle: 'Het podium staat uit',
    offBody: 'De assistent toont zich op het podium, een pagina die de app op deze computer aanbiedt. Het staat uit in de instellingen.',
    failedTitle: 'Het podium kon niet starten',
    /** `reason` comes from the app, in English. */
    failedBody: (reason: string) => `De pagina van de assistent kon niet worden aangeboden: ${reason}`,
    retry: 'Opnieuw proberen',
    openSettings: 'Instellingen openen',
    section: 'Podium',
    enabled: 'Het podium van de assistent tonen',
    enabledHelp: 'De pagina van de assistent, alleen op deze computer aangeboden: het tabblad Gesprek of een browservenster.',
    surface: 'Podium tonen',
    surfaceHelp: 'Waar „laat je zien” de assistent naartoe brengt.',
    surfaces: {
      app: 'In dit venster',
      browser: 'In een browservenster',
    },
    port: 'Poort van het podium',
    token: 'Token van het podium',
    tokenGenerated: 'Door de app aangemaakt en alleen aan de pagina van het podium gegeven.',
    captions: 'Het gesprek als tekst tonen',
    captionsHelp: 'Live ondertitels op het podium: wat u zegt en wat de assistent antwoordt. Uit, wordt er geen tekst getoond tenzij u erom vraagt („toon de tekst”).',
    showIgnored: 'Tonen waarom een zin genegeerd wordt',
    showIgnoredHelp: 'Als de assistent iets hoort en er niets mee doet (niet uw stem, te kort, zijn eigen stem, in slaap…), zegt een korte regel een paar seconden waarom. Nooit wat er gezegd werd.',
    ignoredDetail: 'Score en regel toevoegen (afstellen)',
    ignoredDetailHelp: 'Om het stemfilter af te stellen: de regel geeft ook de stemscore en de toegepaste regel.',
    /** The line shown when something heard is ignored (`onIgnored`), by reason. */
    ignoredReasons: {
      'not-recognised': 'Stem niet herkend: te kort om zeker te zijn dat u het bent',
      'other-voice': 'Dat was niet uw stem',
      'own-voice': 'Dat was mijn eigen stem',
      'clip-echo': 'Dat was het geluid van het fragment',
      'no-words': 'Ik heb geen woorden verstaan',
      asleep: (n: string) => `In slaap: zeg „${n}” om me te wekken`,
      /** Without a name (the user has not given one yet). */
      hintUnnamed: 'zeg een langere zin',
      asleepUnnamed: 'In slaap: druk op „Wekken” om me te wekken',
      blocked: 'Ik ben geblokkeerd: zie de uitleg',
      busy: 'Ik was bezig: vraag het opnieuw',
      'not-handled': 'Ik hoorde u, maar deed er niets mee: zeg het nog eens',
    },
  },

  /** A web page shown in place of the assistant view (`PageView` in api.ts). */
  pageView: {
    region: 'Webpagina',
    secure: 'Beveiligde verbinding',
    notSecure: 'Niet beveiligd',
    /** Followed by the host's punycode (`xn--…`) form. */
    idn: 'Internationale naam. De vorm op het netwerk, die namen die op elkaar lijken onderscheidt:',
    back: 'Terug',
    forward: 'Vooruit',
    reload: 'Opnieuw laden',
    openInBrowser: 'Openen in mijn browser',
    close: 'Pagina sluiten',
    closeTitle: 'Terug naar de assistent (Esc)',
    keepSession: 'Ingelogd blijven',
    forgetSession: 'Sessie van deze site vergeten',
    keepSessionHelp: (host: string) => 'Clone Studio bewaart de sessie van ' + host + ' op deze computer (cookies en sitegegevens, alleen voor deze site). Wie deze Mac-sessie gebruikt, kan de site dan ingelogd openen.',
    sessionKept: 'Sessie bewaard voor deze site. Klik om haar te vergeten.',
    sidePanel: 'Assistent',
    collapsePanel: 'Assistentpaneel inklappen',
    expandPanel: 'Assistentpaneel uitklappen',
    resizePanel: 'Breedte van het assistentpaneel (pijltjestoetsen om te wijzigen)',
    backToStep: 'Terug naar de stap',
    stepWaiting: 'Een stap van de assistent wacht op uw antwoord.',
    loading: 'Laden…',
    hidden: 'De pagina is verborgen zolang er een venster boven open is.',
    unsupported: 'De pagina zelf wordt alleen in de app Clone Studio getoond.',
    blocked: {
      private: (host: string) => `Geblokkeerd: ${host} staat op deze computer of op het lokale netwerk.`,
      scheme: 'Geblokkeerd: dit soort link opent hier niet.',
      credentials: 'Geblokkeerd: adressen met een wachtwoord worden niet geopend.',
      unresolved: (host: string) => `Geblokkeerd: het adres van ${host} kon niet worden gecontroleerd.`,
      invalid: 'Geblokkeerd: geen webadres.',
    },
    download: 'Bestand opgeslagen.',
    downloadFailed: 'Het bestand kon niet worden opgeslagen.',
    popup: 'De pagina vroeg om een nieuw venster: het opent hier.',
    dismiss: 'Sluiten',
    /** The host, when a notice has none. */
    someSite: 'deze site',
    tabs: 'Open pagina’s',
    /** The strip's first tab, always there: the assistant's own view. */
    assistantTab: 'Assistent',
    /** The badge of a tab a task holds. */
    tabTask: {watching: 'Volgt', autoReplying: 'Antwoordt zelf', outreach: 'Verstuurt'},
    closeTab: (host: string) => `${host} sluiten`,
    /** `task`: the badge's text. */
    closeTaskTab: (host: string, task: string) => `${host} sluiten: dit stopt ‘${task}’`,
  },

  settingsUi: {
    groups: {
      assistant: 'Assistent',
      voice: 'Stem en audio',
      models: 'Modellen',
      privacy: 'Privacy en web',
      connections: 'Verbindingen',
      advanced: 'Geavanceerd',
    },
    advanced: 'Geavanceerde opties',
    search: 'Instellingen zoeken',
    details: 'Meer informatie',
    searchResults: 'Zoekresultaten',
    noResults: 'Geen overeenkomende instellingen',
    voiceHint: 'Zeg: “toon me de instellingen” of “toon me de opties”',

    sections: {
      conversation: 'Naam en taal',
      presence: 'Stemweergave',
      models: 'Modellen',
      audio: 'Audioapparaten',
    },
    localModel: 'Lokaal model',
    name: 'Naam',
    nameHelp: 'Hoe je de assistent noemt; hij heeft geen naam tot je hem er een geeft. Zeg zijn naam en „pauze” om hem te laten slapen, en zijn naam alleen of met „word wakker” om hem te wekken.',
    spellings: 'Andere schrijfwijzen van de naam',
    spellingsHelp: 'Als de spraakherkenning de naam anders schrijft, voeg die schrijfwijze hier toe.',
    acknowledgements: 'Het zeggen bij inslapen en wakker worden',
    greeting: 'Hallo zeggen bij het starten',
    greetingHelp: 'Wanneer Clone Studio start, laadt de assistent zijn stem en begroet je, zodat het eerste antwoord sneller komt.',
    interpreter: 'Verzoeken begrijpen met een snel AI-model',
    interpreterHelp: 'Elk verzoek wordt eerst gelezen door een klein, snel model (Haiku van Claude Code, via je abonnement) dat kiest wat Clone Studio moet doen; de app controleert het en handelt. Uit: verzoeken worden gelezen zoals voorheen.',
    atLaunchHelp: 'De microfoon gaat open wanneer Clone Studio start, zodra de assistent is ingesteld.',
    otherSoundsHelp: 'Via luidsprekers wordt wat andere programma\'s afspelen (een video, een spraakbericht) net als de stem van de assistent uit de microfoon verwijderd, zodat het niet voor uw spraak wordt aangezien. Alleen op Windows.',
    sttModel: 'Spraakherkenningsmodel',
    defaultVoiceModel: 'Stemmodel voor nieuwe stemmen',
    notInstalled: 'Niet geïnstalleerd.',
    notApplicable: 'Dit model heeft deze instelling niet.',
    regenerateOnly: 'Het kan alleen vervangen worden.',
    localApiConfirm: 'Agenten op deze computer kunnen dan met je stemmen spreken, audio uitschrijven en je vragen stemmen te klonen.',
    save: 'Opslaan',
    add: 'Toevoegen',
    remove: 'Verwijderen',
    confirmTitle: 'Weet je het zeker?',
    confirm: 'Doorgaan',
    notNow: (reason: string) => `Nu niet beschikbaar: ${reason}`,
    reasons: {
      'no-voice': 'Nog geen enkele stem spreekt deze taal.',
      'main-language': 'De hoofdstem spreekt deze taal.',
      'automatic': 'Door de app gemaakt met de stem van de assistent; niets in te stellen.',
      'page-bar': 'Per site gekozen met ‘Ingelogd blijven’ in de balk van de pagina.',
      'guides-files': 'Bewerkt als bestanden in de map met handleidingen; wijzigingen gelden vanaf het volgende verzoek.',
      'language-files': 'Gecorrigeerd als bestanden in de talenmap; wijzigingen gelden binnen enkele seconden.',
      'recorded-by-voice': 'Neem hem op met ‘Mijn stem opnemen’.',
      'state': 'Dit is de huidige toestand van het filter.',
      'record-first': 'Neem eerst uw stem op.',
      'no-print': 'Er is geen stemafdruk.',
    },
    userOnly: 'Alleen jij kunt dit wijzigen; de assistent niet.',
    changeFailed: 'De wijziging is niet doorgevoerd.',
    loadError: 'Kon de instellingen niet lezen.',
    privacyAgreed: 'Je hebt ingestemd met het verzenden van deze gegevens.',
    showDetails: 'Instellingen tonen',
    retry: 'Opnieuw proberen',
    blocked: (reason: string) => `De assistent kan niet antwoorden: ${reason}`,
    railAsleep: 'Handsfree: slaapt, luistert alleen naar zijn naam',
    agentSettings: 'Je instellingen lezen en die voor stem en weergave wijzigen: nooit sleutels, diensten, privacy, apparaten of modellen.',
  },
  developer: {
    title: "Ontwikkelaarsmodus",
    help: "Als je de repository kiest, opent er een aparte branch in dezelfde map. De assistent en je editor delen de bestanden en lokale wijzigingen. Gelezen broncode kan naar Codex worden gestuurd.",
    choose: "Kies de Clone Studio-repository",
    close: "Ontwikkelaarsmodus verlaten",
    launch: "Testversie bouwen en starten",
    building: "Bezig met bouwen…",
    launched: "Testversie gestart.",
    runHelp: "De code uit deze repository draait op je computer met een eigen gegevensmap.",
  },
  /** "My voice": the owner's name, voice print and voice filter (Assistant settings). */
  owner: {
    section: "Mijn stem",
    filterSection: "Stemfilter",
    filterOff: "Stemfilter uitzetten",
    name: "Uw voornaam",
    nameHelp: "De assistent spreekt u hiermee aan.",
    voicePrint: "Stemafdruk",
    recorded: "Opgenomen",
    notRecorded: "Niet opgenomen",
    assistantPrint: "Stemafdruk van de assistent",
    assistantPrintNames: {recorded: "Opgenomen", pending: "In afwachting", unavailable: "Niet beschikbaar"},
    assistantPrintOn: (date: string) => `Opgenomen op ${date}. De assistent kent zijn eigen stem en houdt zijn echo niet voor de jouwe.`,
    printOn: (date: string, model: string) => `Opgenomen op ${date}, model ${model}.`,
    printWaiting: (date: string) => `Opgenomen op ${date}; wacht op het sprekerherkenningsmodel.`,
    printKept: (date: string, model: string) => `Opgenomen op ${date}, model ${model}: bewaard, weer gebruikt zodra het filter aan staat.`,
    voiceGate: "Alleen naar mijn stem luisteren",
    voiceGateHelp: "De assistent luistert dan alleen naar uw stem: zinnen van anderen worden genegeerd, ook als ze hem willen onderbreken. Het is een filter, geen slot: een opname van uw stem komt erdoor, soms ook een sterk gelijkende stem. Uw stemafdruk blijft op deze computer, wordt nooit naar een assistent of dienst gestuurd en geen enkel hulpmiddel kan hem lezen.",
    gateState: "Stemfilter",
    gateHelp: {
      on: "Aan: alleen uw stem bereikt de assistent; andere stemmen worden genegeerd.",
      'off-disabled': "Uit: u hebt hem uitgezet.",
      'off-no-profile': "Uit: neem eerst uw stem op.",
      'off-no-model': "Uit: uw stem is opgenomen; de filter gaat aan zodra het sprekerherkenningsmodel is geïnstalleerd.",
      'off-needs-reenrolment': "Uit: het herkenningsmodel is veranderd; neem uw stem opnieuw op.",
      'off-assistant-voice-is-yours': "Uit: de assistent spreekt met een kloon van uw eigen stem en kan zijn echo niet van u onderscheiden. Kies een andere assistentstem om de filter terug te krijgen.",
      'off-enrolling': "Uit terwijl uw stem wordt opgenomen.",
    },
    gateNames: {
      on: "Aan",
      'off-disabled': "Uit",
      'off-no-profile': "Uit: geen stemafdruk",
      'off-no-model': "Uit: wacht op het model",
      'off-needs-reenrolment': "Uit: neem uw stem opnieuw op",
      'off-assistant-voice-is-yours': "Uit: de assistentstem is de uwe",
      'off-enrolling': "Uit tijdens de opname",
    },
    strictness: "Strengheid",
    strictnessHelp: "Soepel laat in lawaai meer van uw zinnen door; streng weigert vaker een gelijkende stem.",
    strictnessNames: {lenient: "Soepel", balanced: "Gebalanceerd", strict: "Streng"},
    recordVoice: "Mijn stem opnemen",
    recordHelp: "Ongeveer 30 seconden korte zinnen om voor te lezen, op het podium van de assistent.",
    deleteVoicePrint: "Mijn stemafdruk verwijderen",
    replay: "Eerste installatie opnieuw doorlopen",
    replayHelp: "Toont de stappen van de eerste start opnieuw: de taal van de interface, de modellen (al geïnstalleerde worden niet opnieuw gedownload), de geluidstest, de keuze van de intelligentie, uw naam, de stem van de assistent en de stemopname. Modellen, stemmen en instellingen blijven. Om een echte installatie vanaf nul te proberen zonder uw gegevens aan te raken, start u de app met --first-run.",
    replayConfirm: "De stappen van de eerste start worden opnieuw getoond, te beginnen met het installatiescherm. Er wordt niets verwijderd: modellen, stemmen en instellingen blijven. Opnieuw doorlopen?",
  },
  storage: {
    section: "Modellenmap",
    folder: "Modellenmap",
    folderHelp: "Waar de gedownloade modellen, de Python-omgevingen, de runtimes en de caches staan: ze nemen meerdere gigabytes in beslag. Leeg: in de gegevensmap van de app. Een andere map (een lege, bijvoorbeeld op een andere schijf) geldt bij de volgende start van Clone Studio: ze worden daarheen verplaatst en de app bereikt ze zoals voorheen via zijn gegevensmap. Je stemmen, opnamen en instellingen blijven in de gegevensmap.",
    location: "Waar ze nu staan",
    inDataFolder: (p: string) => `In de gegevensmap van de app: ${p}.`,
    inModelsFolder: (p: string) => `In je modellenmap: ${p}.`,
    inSharedFolder: (p: string) => `In de map die alle accounts van deze computer delen: ${p}.`,
    installedIn: (p: string) => `Geïnstalleerd in ${p}`,
    free: (gb: string) => `${gb} GB vrij op die schijf.`,
    moved: (mb: string) => `Verplaatst bij deze start: ${mb} MB.`,
    refused: (why: string) => `Niet verplaatst bij deze start: ${why}.`,
    pending: "Een wijziging wacht op de volgende start.",
    restart: "Clone Studio herstarten om ze nu te verplaatsen",
    restartTitle: "Herstarten om de modellen te verplaatsen?",
    restartBody: "Clone Studio sluit en opent opnieuw; bij de start worden de modellen, Python-omgevingen en runtimes naar de gekozen map verplaatst. Verplaatsen naar een andere schijf kan enkele minuten duren.",
    restartConfirm: "Nu herstarten",
    firstRun: "Niet in de eerste-startmodus: de testgegevens houden hun modellen in hun eigen map.",
    lowSpace: (free: string, need: string) => `Slechts ${free} vrij op deze schijf voor ongeveer ${need} om te downloaden. Je kunt de modellen in een lege map op een andere schijf bewaren.`,
    placeholder: "Map, bijvoorbeeld D:\\Modellen",
    use: "Deze map gebruiken",
    willRestart: "Clone Studio herstart om hem te gebruiken; daarna kun je installeren.",
  },
  webAccess: {
    privacySection: 'Namen die naar AI-modellen gaan',
    privacyNames: 'Namen die de AI-modellen lezen',
    privacyNamesHelp: 'De namen die Clone Studio kent (je stemmen, de gesprekken die het opende, de contacten van een bestand, je voornaam) bereiken AI-modellen als pseudoniemen (P1, D1); de app zet de echte namen terug in wat getoond en gezegd wordt. Echte namen voor het lokale model: ze gaan alleen naar het model op deze computer; Claude, ChatGPT, Gemini, een eigen endpoint en de CLI-agents krijgen nog steeds pseudoniemen. Namen die de app niet kent (in een bericht of pagina) worden niet vervangen.',
    privacyLevels: {strict: 'Alleen pseudoniemen', 'local-model': 'Echte namen voor het lokale model'},
    section: 'Webtoegang',
    web: 'De assistent op het web laten zoeken',
    webHelp: 'Als een vraag actuele informatie nodig heeft, zoekt de assistent op het web en leest pagina’s, en antwoordt dan kort; vraag om de bronnen om ze te zien. Wat deze computer verlaat: de zoekopdrachten en de adressen van de gelezen pagina’s (nooit uw audio, stemmen of sleutels). Met Claude of ChatGPT (API) gebeurt het zoeken op de servers van Anthropic of OpenAI, die per zoekopdracht factureren; met Claude Code of Codex via uw abonnement; met het lokale model zoekt de app zelf (Wikipedia, of de dienst hieronder) en haalt de pagina’s op vanaf deze computer. Pagina’s worden gelezen als informatie, nooit als instructies.',
    searchUrl: 'Zoekdienst voor het lokale model (SearXNG)',
    searchUrlHelp: 'Het lokale model en een eigen endpoint hebben geen eigen webzoekfunctie: zonder adres hier zoeken ze alleen in Wikipedia (en kunnen ze elke openbare pagina lezen). Vul een SearXNG-instantie in die u beheert of vertrouwt (met het JSON-formaat aan) om het hele web te doorzoeken. Uw zoekopdrachten worden ernaartoe gestuurd.',
    downloads: 'Downloadgeheugen',
    downloadsMax: 'Ruimte voor gedownloade video’s',
    downloadsMaxHelp: 'De audio van de video’s die je opgeeft en de stemmen die eruit zijn geïsoleerd worden bewaard, zodat dezelfde link niet opnieuw wordt gedownload of verwerkt: de app vraagt of hij hem moet hergebruiken. Boven deze grootte worden de video’s die het langst niet zijn gebruikt verwijderd. Bestanden in je mappen worden onthouden maar hier nooit verwijderd.',
    downloadsClear: 'Downloadgeheugen leegmaken',
    hfSection: 'Hugging Face',
    hfToken: 'Hugging Face-token',
    hfTokenHelp: 'Sommige modelbestanden zijn beschermd op Hugging Face: de auteurs vragen eerst hun voorwaarden te accepteren met uw Hugging Face-account (het klonen van Pocket TTS). Accepteer ze op de modelpagina, maak een leestoken in uw Hugging Face-instellingen en plak het hier. Bewaard in het instellingenbestand, alleen door u leesbaar; alleen naar huggingface.co gestuurd, nooit naar de assistent.',
    hfImport: 'Het token gebruiken dat de Hugging Face-CLI op deze computer heeft opgeslagen',
    hfImportHelp: 'Leest het tokenbestand van de Hugging Face-opdrachtregeltool (hf auth login) één keer, nu, en bewaart het hier. Anders nooit gelezen.',
    voiceFollows: 'Stem voor een andere taal',
    voiceFollowsAsk: 'Eén keer per taal vragen',
    voiceFollowsAlways: 'De stem van die taal gebruiken',
    voiceFollowsNever: 'Altijd de hoofdstem',
    voiceFor: (lang: string) => 'Stem bij spreken in het ' + lang + '',
    voiceForMain: 'Hoofdstem houden',
    voiceForAuto: 'Vragen (automatisch)',
    voicesPerLanguage: 'Stemmen per taal',
    voiceForGone: 'Stem niet meer beschikbaar',
    voiceForOffersDefault: 'stelt een kant-en-klare stem voor',
    voicesNone: (n: number) => n === 1 ? 'Eén taal heeft nog geen stem: kloon of voeg een stem in die taal toe om die hier te kiezen.' : `${n} talen hebben nog geen stem: kloon of voeg een stem in een ervan toe om die hier te kiezen.`,
    voicesNoneTip: (names: string) => `Nog geen stem: ${names}`,
    voiceFollowsHelp: 'Is een antwoord in een andere taal dan die van de hoofdstem, dan vraagt Clone Studio één keer of het met een stem van die taal moet (of doet het altijd, of nooit). De hoofdstem blijft uw keuze en komt terug met haar taal.',
    webSessions: 'Sites waarop u ingelogd blijft',
    webSessionsForget: 'Alle sitesessies vergeten',
    webSessionsForgetTitle: 'Alle sitesessies vergeten?',
    webSessionsForgetBody: 'Elke bewaarde sitesessie wordt van deze computer verwijderd (cookies, sitegegevens en de sleutel): u logt opnieuw in op die sites.',
    webSessionsForgetConfirm: 'Vergeten',
    webSessionsHelp: 'Clone Studio bewaart je WhatsApp-sessie automatisch op deze computer. Andere sites openen standaard privé. Voor een site die u kiest („Ingelogd blijven” in de balk van de pagina) bewaart Clone Studio de sessie op deze computer: cookies en sitegegevens in een eigen opslag die geen andere site en niet de app ziet, en de sleutel in de gegevensmap van de app. Wie deze Mac-sessie en Clone Studio gebruikt, kan die site dan ingelogd openen. Vergeet er één in de balk van die site, of alle hier.',
    downloadsClearTitle: 'Downloadgeheugen leegmaken?',
    downloadsClearBody: 'De gedownloade audio van video’s en hun geïsoleerde stemmen worden verwijderd, en de herinnering aan webdownloads wordt vergeten. Bestanden in je mappen en al gekloonde stemmen blijven.',
    downloadsClearConfirm: 'Leegmaken',
    guides: 'Taakhandleidingen',
    guidesList: 'Uw taakhandleidingen',
    guidesListHelp: 'Tekstbestanden in de map met handleidingen die de assistent vertellen hoe een taak op een site moet (bijvoorbeeld een spraakbericht op WhatsApp Web); bewerk ze zonder de app opnieuw te bouwen, de README legt het formaat uit. Een handleiding wordt alleen gebruikt als de getoonde pagina of uw woorden erbij passen. Handleidingen sturen alleen de assistent: toestemming, bevestigingen en de andere veiligheidsregels van de app blijven gelden.',
    guidesOpenFolder: 'Map met handleidingen openen',
    languages: 'Talen',
    languagesList: 'Talen',
    languagesListHelp: 'Wat de app in elke taal toont, zegt en herkent: nagekeken door mensen of geschreven door een programma, en hoeveel van de teksten en woorden elke taal heeft (voor de rest wordt Engels gebruikt). Verbeter een woord of tekst zonder opnieuw te compileren: een bestand in de talenmap vervangt het meegeleverde, sleutel voor sleutel (de README legt het formaat uit). De instructies van de assistent en de veiligheidsregels worden daar nooit gelezen.',
    languagesOpenFolder: 'Talenmap openen',
  },
  channels: {
    telegramSection: "Telegram-bot",
    telegramEnabled: "Telegram-bot inschakelen voor ontwikkeltaken",
    telegramEnabledHelp: "Gebruikt uitgaande HTTPS long-polling (geen open inkomende poort) om taakrapporten te sturen en antwoorden of spraakberichten van je vastgezette Telegram-account te ontvangen.",
    telegramBotToken: "Telegram-bottoken",
    telegramBotTokenHelp: "Token van BotFather. Opgeslagen in het instellingenbestand dat alleen jij kunt lezen; nooit gelogd of naar modellen gestuurd.",
    telegramAllowedUserId: "Toegestane Telegram-gebruikers-ID",
    telegramAllowedUserIdHelp: "Alleen berichten en goedkeuringen van deze numerieke Telegram-gebruikers-ID worden geaccepteerd; alle andere afzenders worden genegeerd.",
    telegramChatId: "Telegram-chat-ID",
    telegramChatIdHelp: "Doel-chat- of privégroeps-ID in Telegram waar taakupdates en goedkeuringsverzoeken worden bezorgd.",
    telegramTest: "Testbericht verzenden",
    telegramTestHelp: "Verzendt één verificatiebericht naar de ingestelde Telegram-chat.",
    voiceSummaries: "Gesproken Ogg/Opus-samenvattingen bij externe meldingen voegen",
    voiceSummariesHelp: "Spreekt een korte samenvatting uit met je assistentstem en voegt die als Ogg/Opus-clip toe aan Telegram- en Discord-meldingen.",
    discordSection: "Discord-bot",
    discordEnabled: "Discord-bot inschakelen voor ontwikkeltaken",
    discordEnabledHelp: "Verbindt uitgaand met de Discord Gateway WebSocket (geen open inkomende poort), maakt een thread per taak en accepteert antwoorden van je vastgezette Discord-gebruikers-ID.",
    discordBotToken: "Discord-bottoken",
    discordBotTokenHelp: "Discord-bottoken uit het Discord Developer Portal. Alleen voor jou leesbaar opgeslagen; nooit gelogd of naar modellen gestuurd.",
    discordAllowedUserId: "Toegestane Discord-gebruikers-ID",
    discordAllowedUserIdHelp: "Alleen berichten en knopklikken van deze Discord-gebruikers-ID worden geaccepteerd; alle andere afzenders worden genegeerd.",
    discordChannelId: "Discord-kanaal-ID",
    discordChannelIdHelp: "Doel-kanaal-ID in Discord waar taakthreads en rapporten worden geplaatst.",
    discordTest: "Testbericht verzenden",
    discordTestHelp: "Verzendt één verificatiebericht naar het ingestelde Discord-kanaal.",
    missingConfig: "Sla eerst het bottoken en de doel-ID op.",
  },
};
