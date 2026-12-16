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

import type {VoiceSpec} from '../lib/api';
import {plural} from './plural';

/**
 * English UI strings: the reference shape every other locale must match, so a
 * missing or extra key is a compile error. Functions take values that are
 * already formatted for the locale (sizes, durations, dates).
 */
export const en = {
  runtimes: {
    title: 'Common',
    hint: 'The engines the models run in, shared by several models: which one runs which model, its version and build, and when it is downloaded.',
    zonosTag: 'ZONOS native',
    tagTitle: (name: string) => `Runs in ${name}`,
    processor: 'Processor',
    state: {
      'in-app': 'Part of the app',
      bundled: 'Comes with the app',
      installed: 'Installed',
      installing: 'Downloading',
      'to-download': 'To download',
      'with-model': 'With its model',
      failed: 'Failed',
      unavailable: 'Not available here',
    },
    delivery: {
      'in-app': 'Part of the app: nothing to download.',
      bundled: 'Comes with the app, put in place with its model.',
      'at-launch': 'Downloaded in the background when the app starts, whatever voice model you choose.',
      'with-model': 'Downloaded with the first model that needs it.',
    },
    runs: (models: string) => `Runs ${models}.`,
    speechToText: 'Runs speech recognition, every model.',
    assistant: "Runs the assistant's local model.",
    inSize: 'In each model’s size',
    untested: 'Pinned, not run on this kind of computer yet.',
    untestedShort: 'not tried here',
    forChoice: 'Used by your choice',
    buildLabel: 'Build',
    setting: 'audio.cpp build',
    auto: (build: string) => `Automatic (recommended: ${build})`,
    cpuOption: (build: string) => `Processor only (${build})`,
    unsuited: 'This computer does not meet its needs: it will probably fail, then run on the processor.',
    unsuitedShort: 'expected to fail',
    refused: (backend: string) => `${backend} failed on this computer: running on the processor.`,
    refusedBefore: (backend: string) => `${backend} already failed on this computer: it would run on the processor.`,
    choiceUnknown: 'The build chosen before does not exist on this computer: automatic is used.',
    changeError: 'Could not change the build',
    failedRetry: 'It is tried again at the next launch, and with the first model that needs it.',
    progress: (done: string, total: string) => `${done} of ${total}`,
    dependencyTitle: (name: string) => `Installed with this model, before it: ${name}`,
  },

  app: {
    name: 'Clone Studio',
    loading: 'Loading…',
    loadErrorTitle: 'Clone Studio could not start',
    retry: 'Try again',
    firstRunBanner: "First-run mode (test data)",
    firstRunHint: "The app runs as a new installation, on a test folder; your real data is not used.",
  },

  /**
   * The interface language (`ui.language`). Each language's own name is not
   * here: it is the same in every locale (`LANGUAGE_AUTONYMS`, `locales.ts`).
   */
  uiLanguage: {
    section: 'Interface',
    label: 'Interface language',
    help: 'The language of the menus, buttons and messages of this window. The assistant’s language and each voice’s language are chosen separately.',
    /** The option that follows the operating system; `name` is the language it gives now. */
    auto: (name: string) => `Follow the system (${name})`,
    settingsTitle: 'Settings',
    /** Shown when `--lang` or `CLONE_STUDIO_LANG` decides for this run. */
    overridden: (name: string) =>
      `${name} for this session: Clone Studio was started with a language override (--lang or CLONE_STUDIO_LANG). The choice below applies from the next launch without it.`,
    firstRun: 'Language',
    applying: 'Changing the language…',
  },

  /** Voice languages, named in the UI language. */
  languageNames: {
    fr: 'French',
    en: 'English',
    de: 'German',
    es: 'Spanish',
    it: 'Italian',
    pt: 'Portuguese',
    nl: 'Dutch',
  },

  steps: {
    label: 'Setup progress',
    setup: 'Install',
    audio: 'Audio',
    assistant: 'Assistant',
    stepOf: (n: number, total: number) => `Step ${n} of ${total}`,
  },

  common: {
    back: 'Back',
    continue: 'Continue',
    cancel: 'Cancel',
    close: 'Close',
    retry: 'Retry',
    save: 'Save',
    ok: 'OK',
    errorTitle: 'Something went wrong',
  },

  nav: {
    label: 'Main',
    voices: 'Voices',
    generate: 'Generate',
    models: 'Models',
    assistant: 'Assistant',
    projects: 'Projects',
    artifacts: 'Artifacts',
    /** The categories of Models, entries under it. */
    modelsTts: 'Speech synthesis',
    modelsStt: 'Speech recognition',
    modelsBrain: 'Intelligence',
    modelsCleaning: 'Audio cleaning',
    modelsVoiceDetection: 'Voice detection',
    /** Badge on the Assistant entry: clone requests waiting for the user. */
    pendingRequests: (n: number) =>
      n === 1 ? '1 clone request waiting' : `${n} clone requests waiting`,
    audioSettings: 'Audio settings',
    /** On the Assistant entry while hands-free holds the microphone. */
    handsFreeOn: 'Hands-free: the microphone is open',
    handsFreePaused: 'Hands-free paused',
    busyTitle: 'Please wait a moment',
    busy: {
      recording: 'A recording is in progress. Stop it before leaving this page.',
      importing:
        'Audio is being imported from the video. Wait for it to finish or ' +
        'cancel it before leaving this page.',
      transcribing: 'Speech recognition is running. It will be done in a moment.',
      cloning: 'A voice is being created. Leave this page once it is ready.',
      generating: 'Audio is being generated. Leave this page once it is ready.',
      answering:
        'The assistant is answering. Wait for it to finish, or press Stop ' +
        'before leaving this page.',
    },
  },

  setup: {
    title: 'Set up Clone Studio',
    sections: {
      hearing: {title: 'Speech recognition'},
      speaking: {title: 'Speech synthesis'},
      recognition: {title: 'Recognition of your voice'},
      tools: {title: 'Audio tools'},
    },
    audio: 'Audio',
    video: 'Video',
    comingSoon: 'Coming soon',
    optional: 'Optional',
    stepNames: {
      'voice-model': 'Voice model',
      'whisper-model': 'Whisper speech recognition model',
      'speaker-model': 'Speaker recognition model',
      'diarizer-model': 'Speaker separation model',
    },
    totalTitle: 'Total to download',
    status: {
      pending: 'Waiting',
      running: 'In progress',
      done: 'Ready',
      error: 'Failed',
    },
    alreadyInstalled: 'Already installed',
    forceDownload: 'Re-download models',
    forceDownloadTitle: 'Ignore models already downloaded on this computer and download them again from the internet',
    start: 'Download and install',
    cancel: 'Cancel',
    cancelling: 'Cancelling…',
    cancelled: 'Setup was cancelled. Downloads resume where they stopped.',
    retry: 'Retry',
    retryHint: 'Downloads resume where they stopped.',
    allDone: 'Everything is installed.',
    continue: 'Continue',
    bytes: (done: string, total: string) => `${done} of ${total}`,
    /** A model's licence (SPDX id), shown as information: nothing to accept. */
    licence: (spdx: string) => `License ${spdx}`,
    licenceTitle: 'Open the license page in your browser',
    codeLicence: (spdx: string) => `Code: ${spdx}`,
    speakerLater: 'Optional: everything else works without it. You can install it later from Models.',
    diarizerWhat: 'separates overlapping voices',
    diarizerLater: 'Optional: everything else works without it. Voice isolation offers it again when needed.',
    installInstead: (name: string, size: string) => `Install ${name} instead (${size})`,
    fallbackHint: (model: string, other: string) =>
      `${model} could not be installed on this computer. You can install ${other} instead: it has ready-made voices, and ${model} can be added later from Models.`,
    /** The speech-to-text choice (a machine with none installed). */
    sttHint: 'Transcribes what you say. The three models suggested are those listed for your language; another can be chosen later in Models.',
    sttOthers: 'Others',
    sttOthersLabel: 'Another speech recognition model',
    /** The voice model choice: the list of other models, and what a model can do here. */
    voiceOthersLabel: 'Another speech synthesis model',
    noCloning: 'no voice cloning',
    noCloningTitle: 'This model speaks with its ready-made voices only: it cannot clone a voice.',
    runsOnGpu: (backend: string) => `GPU (${backend})`,
    runsOnGpuTitle: 'Runs on this computer\'s graphics card.',
    runsOnCpu: 'processor only',
    runsOnCpuTitle: 'On this computer it runs on the processor, without the graphics card: slower.',
    noRuntime: 'not available on this computer',
    noRuntimeTitle: 'Nothing runs this model on this system yet.',
    runtimeUntested: 'The build of its runtime for this computer has not been tried yet.',
    gpuMemoryShort: (need: string) => `Needs about ${need} of video memory, more than this graphics card has.`,
    memoryNeed: (size: string) => `memory: about ${size}`,
    sttMadeFor: (lang: string) => `Made for ${lang}`,
    sttGeneral: 'General and multilingual',
    sttOther: (lang: string) => `Not for ${lang}`,
    sttLanguages: (n: number) => `${n} languages`,
    sttAnyLanguage: 'About a hundred languages',
    sttTooLarge: (need: string, available: string, total: string) => `Too large for this computer: needs about ${need}, ${available} available (${total} in all).`,
    sttTooLargeTotal: (need: string, total: string) => `Too large for this computer: needs about ${need}, ${total} in all.`,
    sttTooLargeShort: 'Too large for this computer',
    /** Behaviours measured on a model, by `SttCaution`. */
    sttCaution: {'may-answer': 'Can reply to what was said instead of transcribing it (a short question or command): not suited to spoken commands.'},
  },

  /** The install page's choice of the default voice (Kokoro's ready-made voices). */
  voiceChoice: {
    label: 'Default voice',
    hint: 'The assistant speaks with it, and Generate offers it. You can change it at any time.',
    listen: 'Listen',
    stop: 'Stop',
    preparing: 'Preparing…',
    listenLabel: (name: string) => `Listen to ${name}`,
    current: 'Current voice',
    otherLanguages: 'Other languages',
    gender: {female: 'Female voice', male: 'Male voice'} as Record<string, string>,
    noVoiceForLanguage: (language: string) => `There is no ready-made voice in ${language} yet: the English ones are offered. You can clone a voice in ${language} later.`,
    limited: 'Usable with limits: some words are mispronounced.',
    siwisCredit: 'Trained on the SIWIS corpus (CC BY 4.0): credit it when you publish audio made with this voice.',
    playFailed: (error: string) => `The sample could not be played. ${error}`,
    loadError: 'The voices could not be listed.',
    saving: 'Saving…',
    currentNamed: (name: string) => `Current voice: ${name}`,
    languageLabel: 'Language of the voice',
  },

  /** The credits of the default voices shipped with the app (CC BY asks for them). */
  voiceCredits: {
    link: 'Credits',
    title: 'Credits of the default voices',
    lead: 'Each default voice is computed from a public recording; no recording is shipped with the app. Their licences ask for these credits.',
    source: 'Source',
  },

  /** The wizard's last page: use the assistant, and if so its language model. */
  assistantStep: {
    title: 'Use the assistant?',
    /** Said by the assistant's voice on the page, and written under its animation. */
    intro: 'For now I have no intelligence. If you like, you can connect me to an AI model so that I become your assistant.',
    lead: 'The assistant is a voice assistant: it answers aloud and can drive the app for you (voices, generation, settings). It needs a language model: a command-line agent such as Claude Code or Codex on your own subscription, an API key, or a model on this computer.',
    label: 'Use the assistant',
    yes: 'Yes',
    yesHint: 'Choose its language model now.',
    no: 'No',
    noHint: 'Voices, Generate and Models work without it. Open Assistant whenever you want to set it up.',
    finish: 'Finish',
    waiting: 'Choose a language model above, or answer “No”.',
    nameLabel: 'What should the assistant be called?',
    nameHint: 'You will say this name to talk to it, put it to sleep and wake it.',
    /** The name offered for the assistant, by its voice's gender (a name typed by the user wins). */
    defaultName: {female: 'Emma', male: 'Ted'},
    introPreparing: 'Preparing the voice…',
    nameContinue: 'Continue',
    nameInvalid: 'A name is 1 to 24 letters (spaces, hyphens and apostrophes inside).',
  },

  audio: {
    systemVolume: 'System output volume',
    title: 'Check your microphone and speakers',
    lead:
      'Choose the devices to use, then speak normally. The bar should move ' +
      'well into the green and stay out of the red.',
    input: 'Microphone',
    output: 'Speakers or headphones',
    systemDefault: 'System default',
    systemDefaultNamed: (name: string) => `System default (${name})`,
    testSound: 'Play test sound',
    testSoundPlaying: 'Playing…',
    meterLabel: 'Microphone level',
    clip: 'Clip',
    devicesError: 'Could not list the audio devices.',
    monitorError: 'Could not open the microphone.',
    continue: 'Continue',
    settingsTitle: 'Audio settings',
    /** The chosen device stopped working: the system default meanwhile (the choice is kept). */
    fallbackInput: (chosen: string, using: string) => `${chosen} is not available: listening with ${using} for now.`,
    fallbackOutput: (chosen: string, using: string) => `${chosen} is not available: playing on ${using} for now.`,
    fallbackHint: 'Not available now: using the system default',
    fallbackRetry: 'Try again',
    chosenInput: 'The chosen microphone',
    chosenOutput: 'The chosen speakers',
  },

  /** Progress of the voice engine, shared by cloning and generation. */
  stages: {
    'starting-engine': 'Starting the voice engine',
    'loading-model': 'Loading the voice model',
    transcribing: 'Transcribing the recording',
    cloning: 'Building the voice profile',
    generating: 'Generating speech',
  },

  voices: {
    title: 'Voices',
    voiceHint: 'Say: “clone my voice” or “clone the voice of this voice note”.',
    lead:
      'Each voice is cloned from a short recording. Create as many as you ' +
      'like, then pick one when you generate.',
    newVoice: 'New voice',
    listLabel: 'Your voices',
    meta: (language: string, date: string) => `${language} · created ${date}`,
    modelTitle: 'Voice model',
    /** The tag of the assistant's voice, listed first. */
    assistantVoice: "Assistant's voice",
    /** A name section's count: the voices of that name, one per model. */
    sectionCount: (n: number) => `${n} models`,
    renameSection: 'Rename all the voices of this name',
    renameSectionLead: (models: string) => `Every voice of this name is renamed: ${models}.`,
    conflictTitle: (name: string) => `“${name}” already exists`,
    conflictLead: (name: string) =>
      `A voice named “${name}” already exists with the models below. The new voice can take its place, or both can be kept under another name.`,
    conflictLine: (model: string, language: string) => `${model} · ${language}`,
    conflictAssistant: 'This is the voice the assistant speaks with: it will speak with the new one.',
    conflictJoins: (models: string, name: string) => `This adds ${models} to “${name}”.`,
    conflictCheck:
      'I want to replace it: its recording and profile are replaced by the new ones; its settings, tuning and generated audio stay.',
    conflictOverwrite: 'Overwrite',
    conflictKeepBoth: 'Keep both (choose another name)',
    conflictAnotherName: 'Choose another name for the new voice.',
    makeAgainReplaces: (models: string) =>
      `This name already exists with ${models}: making it again replaces that voice.`,
    rename: 'Rename',
    renameTitle: 'Rename the voice',
    delete: 'Delete',
    deleteTitle: (name: string) => `Delete “${name}”?`,
    deleteBody:
      'A deleted voice cannot be recreated exactly, even from a new ' +
      'recording of the same person. The audios already generated with it ' +
      'are kept.',
    deleteConfirm: 'Delete the voice',
    makeAgain: 'Make again with other models',
    makeAgainTitle: (name: string) => `Make “${name}” again`,
    makeAgainLead: 'From the recording kept with this voice, a new voice is made with each model ticked. This voice stays as it is.',
    makeAgainNone: 'No other installed model can make this voice.',
    makeAgainTranscript: 'Text of the recording (check it)',
    makeAgainConsent: 'I have the consent of the person whose voice this is.',
    makeAgainGo: (n: number) => (n === 1 ? 'Make the voice' : `Make ${n} voices`),
    madeIn: (name: string, model: string, secs: string) => `${name} · ${model} · made in ${secs} s`,
    notMade: (model: string, error: string) => `${model}: not made. ${error}`,
    deleteOriginal: 'Delete the original recording',
    deleteAssistantVoice: 'This is the assistant\'s voice: choose another voice for it before deleting this one.',
    deleteOriginalTitle: (name: string) => `Delete the recording of “${name}”?`,
    deleteOriginalBody: 'The voice and its profile stay, but it can no longer be made again with other models.',
    deleteOriginalConfirm: 'Delete the recording',
    originalKept: (secs: string) => `Original recording kept (${secs})`,
    originalDropped: 'Original recording not kept: it cannot be made again with other models.',
    cloneTime: (secs: string) => `made in ${secs} s`,
    emptyTitle: 'No voice yet',
    emptyBody:
      'Speak for about ten seconds and Clone Studio learns the voice. You ' +
      'can create several, in different languages, and choose one each time ' +
      'you generate.',
    emptyAction: 'Create a voice',
    sourceVideo: (video: string, start: string, end: string) =>
      `From “${video}”, ${start} to ${end}`,
    sourceFile: (file: string, start: string, end: string) =>
      `From “${file}”, ${start} to ${end}`,
    sourceCleaned: 'cleaned',
    sourceDesigned: (label: string) => `Ready-made voice: ${label} · synthetic`,
    sourceDefault: (licence: string) => `Default voice shipped with the app · ${licence}`,
    creditsEntry: 'Credits of the default voices',
    editFileMissingTitle: 'The file cannot be found',
    editFileMissing: (file: string, path: string) =>
      `“${file}” is no longer at ${path}: it may have been moved, renamed or ` +
      'deleted, or be on a disk that is not connected. Choose the file again ' +
      'to edit the excerpt; the times are kept.',
    editFileChoose: 'Choose the file again',
    tuningTitle: 'Voice settings',
    tuningReset: 'Reset',
    tuningNatural: 'natural pace',
    editExcerpt: 'Edit the excerpt',
    editExcerptUnavailableTitle: 'The excerpt cannot be edited',
    editExcerptUnavailable: (model: string) =>
      `This voice speaks with ${model}, which is not installed. Install it ` +
      'from “New voice”, then edit the excerpt.',
    loadError: 'Could not load the voices.',
  },

  /** Name field, shared by voice creation and renaming. */
  voiceName: {
    label: 'Name',
    hint: 'Up to 80 characters.',
    required: 'Give the voice a name.',
    defaultName: (n: number) => `Voice ${n}`,
  },

  newVoice: {
    cancel: 'Cancel',
    discardTitle: 'Discard this new voice?',
    discardBody: 'The recording you made will be lost.',
    discardBodyVideo: 'The selection you imported will be lost.',
    discardConfirm: 'Discard',
    keepGoing: 'Keep going',
    stepOf: (n: number, total: number) => `New voice · step ${n} of ${total}`,

    detailsTitle: 'Name the voice and choose its language and model',
    detailsLead:
      'The name is only for you, to find the voice later. You can change it ' +
      'at any time.',
    languageLabel: 'Which language does this voice speak?',
    languageHint:
      'It sets the text to read and the language used to recognise speech.',
    languageChangeWarning:
      'Changing the language discards the take you recorded.',

    modelCurrent: 'Current model',
    modelNoClone: 'Does not clone: offers ready-made voices only',
    modelNeedsToken: 'Cloning needs a Hugging Face token',
    modelNeedsTerms: 'Hugging Face refused the token for its cloning files: accept the terms on its page',
    modelEnterToken: 'Enter the token',
    modelInstallCloning: (s: string) => `Install cloning (${s})`,
    modelLabel: 'Which model should create the voice?',
    modelHint:
      'Each model ticked makes its own voice from the same recording. A voice stays with its model: it cannot be moved to another one later.',
    modelPickOne: 'Tick at least one model.',
    /** One modest line each: nothing that has not been measured. */
    modelDescriptions: {
      omnivoice: 'Needs the text of the recording, read or checked by you.',
      'zonos3-mini': 'No transcript needed: the recording is enough.',
    },
    modelNonCommercial: 'Non-commercial use only',
    modelNotInstalled: 'Not installed',
    modelDownload: (size: string) => `Download (${size})`,
    modelDownloading: (model: string) => `Downloading ${model}`,
    modelPreparing: 'Preparing the download…',
    modelCancelling: 'Cancelling…',
    modelDownloadError: 'The download failed.',
    modelLanguageUnsupported: (language: string) => `Does not speak ${language}.`,
    modelNoneUsable:
      'No installed model speaks this language. Download one above to continue.',

    recordTitle: 'Record the voice',
    modeLabel: 'How do you want to record?',
    modeScript: 'Read the suggested text',
    modeScriptHint: 'A short text written to bring out your accent.',
    modeFree: 'Speak freely',
    modeFreeHint: 'Say what you like; speech recognition writes it down.',
    modeFreeHintNoText: 'Say what you like, the way you usually talk.',
    modeVideo: 'From a video or audio link',
    modeVideoHint: 'Pick a moment where the person speaks. No microphone needed.',
    modeFile: 'From an audio file',
    modeFileHint: 'A recording, a voice message or a video on this computer.',
    modeDesigned: 'Choose a ready-made voice',
    modeDesignedHint: 'A synthetic voice, no recording: it imitates nobody.',
    modeDesignedOff: 'Needs OmniVoice, which is not installed.',
    linkWayTitle: 'What should be done with this link?',
    linkWayIsolate: 'Isolate the voices and choose one',
    linkWayIsolateHint: 'The assistant separates the voices (music, several people), then you choose the one to clone.',
    linkWayRange: 'Choose an excerpt (start and end)',
    linkWayRangeHint: 'You give the moment where the person speaks alone, 3 to 20 seconds.',
    isolateError: 'Isolating a voice could not start.',
    galleryTitle: 'Choose a ready-made voice',
    galleryLead:
      'Voices described to OmniVoice rather than recorded. Listen to a few, then add the one you like.',
    gallerySynthetic:
      'These voices are synthetic: they imitate nobody, so there is nothing to consent to.',
    galleryLicence: 'OmniVoice’s weights are licensed CC-BY-NC: non-commercial use only.',
    galleryUnchecked: (language: string) =>
      `OmniVoice learned voice design in English and Chinese. In ${language} these voices were not checked and may sound unstable: listen before adding one.`,
    galleryOmnivoiceOnly: (model: string) =>
      `Ready-made voices are OmniVoice voices: ${model}, chosen earlier, is not used for this one.`,
    galleryNeedsOmnivoice: 'Ready-made voices need OmniVoice, which is not installed. Install it from Models.',
    galleryListen: 'Listen',
    galleryPreparing: 'Preparing…',
    galleryFirstTime: 'The first listen to each voice takes about ten seconds.',
    gallerySynthTag: 'Synthetic',
    galleryPickFirst: 'Listen to a voice to choose it.',
    galleryAdd: 'Add to my voices',
    galleryAdding: 'Adding the voice…',
    designLabel: (s: VoiceSpec) =>
      [
        s.gender === 'female' ? 'Woman' : 'Man',
        s.age &&
          {child: 'child', teenager: 'teenager', 'young-adult': 'young adult', 'middle-aged': 'middle-aged', elderly: 'older'}[s.age],
        s.pitch &&
          {'very-low': 'very low voice', low: 'low voice', moderate: 'medium voice', high: 'high voice', 'very-high': 'very high voice'}[s.pitch],
      ]
        .filter(Boolean)
        .join(' · '),
    modeChangeTitle: 'Change how you record?',
    modeChangeBody: 'The take you recorded will be discarded.',
    modeChangeConfirm: 'Discard and change',
    scriptLead:
      'Find a quiet room and read at your usual pace, the way you normally ' +
      'speak. Say the numbers your own way. Read the whole text: about the ' +
      'first 10 seconds are kept for the voice.',
    scriptLabel: 'Text to read',
    freeLead: (language: string) =>
      `Speak naturally in ${language} for 10 to 15 seconds, in a quiet room, ` +
      'as if you were talking to someone you know.',
    freeIdeasTitle: 'Not sure what to say? For example:',
    freeIdeas: [
      'describe the room you are in, or the view from your window;',
      'tell how you spent your last weekend.',
    ],
    consent:
      'This is my own voice, or I have the speaker’s permission to clone it.',
    consentNeeded: 'Tick the box above to start recording.',
    record: 'Start recording',
    stop: 'Stop',
    starting: 'Starting…',
    recordAgain: 'Record again',
    listen: 'Listen',
    stopListening: 'Stop',
    elapsed: (elapsed: string, max: string) => `${elapsed} / ${max}`,
    recordingStatus: 'Recording',
    takeLength: (d: string) => `Your take: ${d}`,
    trimmed: 'Silence at the start and end was removed.',
    cutNote: (kept: string) =>
      `Only the first ${kept} are kept for the voice: that is enough, and ` +
      'it keeps generation fast.',
    takeGood: 'Sounds usable. Listen to it, then continue.',
    warnShort: (duration: string) =>
      `This take is only ${duration} long. 8 seconds or more of speech ` +
      'gives a much closer voice.',
    tooShort:
      'Too short to clone: at least 3 seconds of speech are needed. Record again.',
    warnCapped:
      'The recording stopped at the 30 second limit, so the end may be cut ' +
      'off. Try to be a little shorter.',
    warnQuiet:
      'The level was very low. Move closer to the microphone or raise its ' +
      'input volume, then record again.',
    warnClipped:
      'The level hit the top and distorted. Move back a little or lower the ' +
      'input volume, then record again.',
    createVoice: 'Create the voice',

    videoTitle: 'Take the voice from a video',
    videoLead: 'Paste the link of a video or audio page (YouTube or another site), find a moment where the person speaks alone, and select it.',
    linkLabel: 'Video or audio link',
    linkPaste: 'Paste',
    linkPlaceholder: 'https://…',
    linkHint: 'A YouTube link, or the link of a public page with a video or audio. A start time in the link (t=) becomes the start of the selection.',
    linkErrors: {
      empty: 'Paste the link of a video or audio.',
      'not-https': 'The link must start with https://.',
      malformed: 'This is not a valid link.',
      local: 'This link points to this computer or the local network.',
      'no-video':
        'This link does not point to one video. Open the video and copy its link.',
      'bad-id': 'The video id in this link is not valid. Copy the link again.',
    },
    noPlayerForLink: 'No preview for this site: watch or listen in your browser to find the moment, then type the start and end below.',
    playerTitle: 'YouTube video player',
    playerLoading: 'Loading the player…',
    previewUnavailable: 'The preview is unavailable for this video',
    previewReasons: {
      offline:
        'You seem to be offline. Connect to the internet to watch and import ' +
        'the video.',
      embed:
        'YouTube refuses to play this video inside Clone Studio: its owner may ' +
        'not allow it, or it may be private or removed. Watch it in your ' +
        'browser to find the moment, then type the start and end below.',
      'not-found':
        'YouTube says this video is unavailable: it may be private, removed or ' +
        'restricted. Check the link.',
      timeout:
        'The YouTube player did not load. Watch the video in your browser to ' +
        'find the moment, then type the start and end below.',
      failed:
        'The YouTube player could not be loaded. Watch the video in your ' +
        'browser to find the moment, then type the start and end below.',
    },
    playerErrorCode: (code: number) => `YouTube error ${code}`,
    openInBrowser: 'Open in the browser',
    openFailed: 'The browser could not be opened. Copy this link instead:',
    reloadPlayer: 'Reload the player',
    rangeTitle: 'Selection',
    rangeWhy:
      'Ten seconds of one person speaking clearly, without music or other ' +
      'voices, is all the clone needs; anything longer is cut.',
    rangeStart: 'Start',
    rangeEnd: 'End',
    setStartHere: 'Set start here',
    setEndHere: 'Set end here',
    nudgeBack: (field: string, amount: string) => `${field}: ${amount} earlier`,
    nudgeForward: (field: string, amount: string) => `${field}: ${amount} later`,
    timeInvalid: 'Type a time such as 1:05.3.',
    playerAt: (time: string) => `Player at ${time}`,
    selectionLength: (length: string) => `Selection: ${length}`,
    preview: 'Preview selection',
    stopPreview: 'Stop preview',
    rangeErrors: {
      endBeforeStart: 'The end must come after the start.',
      tooShort: (min: string) => `Too short: select at least ${min}.`,
      tooLong: (max: string) => `Too long: select at most ${max}.`,
      pastEnd: (length: string) => `The end is after the end of the video (${length}).`,
    },
    consentVideo:
      'This is my own voice, or the person speaking in this video has given ' +
      'me permission to clone their voice.',
    consentVideoRule: 'Cloning someone’s voice without their permission is not allowed.',
    consentNeededVideo: 'Tick the box above to use the selection.',
    useSelection: 'Use this selection',
    backToTake: 'Keep the current selection',
    importStages: {
      preparing: 'Preparing',
      downloading: 'Downloading the audio',
      extracting: 'Extracting the selection',
    },
    importBytes: (done: string, total: string) => `${done} of ${total}`,
    importCancel: 'Cancel',
    importCancelling: 'Cancelling…',
    importError: 'The audio could not be imported.',
    videoTakeFrom: (start: string, end: string) => `From the video, ${start} to ${end}`,
    videoTakeWarning:
      'Music, noise or several voices in the selection make a poor clone, and ' +
      'Clone Studio cannot detect them. Listen to it: if you hear anything but ' +
      'one person speaking, choose another moment.',
    videoTooShort:
      'Too short to clone: at least 3 seconds of speech are needed. Choose a ' +
      'longer moment.',
    chooseAnotherMoment: 'Choose another moment',

    fileTitle: 'Take the voice from a file',
    fileLead:
      'Choose a recording where the person speaks alone: a voice message, an ' +
      'interview, a video. Then select 3 to 20 seconds of it. The file stays ' +
      'where it is; Clone Studio only reads it.',
    pickFile: 'Choose a file…',
    pickAnotherFile: 'Choose another file',
    dropHint: 'or drop it here',
    dropActive: 'Drop the file to use it',
    dropOne: 'Drop one file at a time.',
    fileDialogTitle: 'Choose an audio or video file',
    fileFilter: 'Audio and video files',
    fileFormats:
      'MP3, M4A, WAV, FLAC, OGG, Opus (WhatsApp, Telegram), AIFF, CAF, and ' +
      'the sound of MP4, MOV, MKV and WebM videos.',
    fileReading: 'Reading the file…',
    fileError: 'This file cannot be used.',
    fileFacts: (duration: string, rate: string, channels: string, codec: string) =>
      `${duration} · ${codec} · ${rate} · ${channels}`,
    fileRate: (khz: string) => `${khz} kHz`,
    fileChannels: (n: number) => (n === 1 ? 'mono' : n === 2 ? 'stereo' : `${n} channels`),
    fileIsVideo: 'A video: only its sound is used.',
    fileTooShort:
      'This file is too short to clone: at least 3 seconds of speech are ' +
      'needed. Choose a longer recording.',
    fileChangedSince:
      'This file has changed since the voice was created: the times below ' +
      'may not point at the same words any more. Listen before using them.',
    fileTakeFrom: (name: string, start: string, end: string) =>
      `From “${name}”, ${start} to ${end}`,
    listenSelection: 'Listen to the selection',
    stopListenSelection: 'Stop',
    rangeWhyFile:
      'Ten seconds of one person speaking clearly is all the clone needs; ' +
      'anything longer is cut.',
    pastEndFile: (length: string) => `The end is after the end of the file (${length}).`,
    consentFile:
      'This is my own voice, or the person speaking in this recording has ' +
      'given me permission to clone their voice.',
    chooseAnotherRange: 'Choose another selection',
    fileTakeWarning:
      'Music, noise or several voices in the selection make a poor clone. ' +
      'Listen to it: if you hear anything but one person speaking, choose ' +
      'another selection or clean the audio.',

    cleanLabel: 'Clean the audio: remove background music and noise',
    cleanHint:
      'You will hear both versions and choose. Cleaning can make a voice ' +
      'sound thin or metallic.',
    cleanUnavailable: 'No cleaning model is installed yet.',
    cleanLabelNoise: 'Clean the audio: reduce background noise',
    cleanHintNoise:
      'Reduces steady noise (hiss, hum, room, traffic) and music that stays ' +
      'quiet under the voice; it does not remove loud music or a second ' +
      'voice. You will hear both versions and choose. Cleaning can make a ' +
      'voice sound thin or metallic.',
    cleanNeedsDownload: (name: string, size: string) =>
      `Ticking this downloads ${name} once (${size}). It reduces background ` +
      'noise, not loud music or a second voice.',
    cleaning: 'Cleaning the audio…',
    cleanError: 'The audio could not be cleaned.',
    cleanKeptOriginal: 'The original audio is kept.',
    cleanTake: 'Clean this take',
    choiceTitle: 'Which version should be cloned?',
    choiceLead:
      'Listen to both. Keep the cleaned one if the voice still sounds like ' +
      'the person; keep the original if cleaning damaged it.',
    versionCleaned: 'Cleaned',
    versionCleanedDetail: (by: string, secs: string) => `· ${by}, in ${secs}`,
    versionOriginal: 'Original',
    versionOriginalDetail: '· as imported',

    transcriptTitle: 'Check what you said',
    transcribing: 'Recognising what you said…',
    transcribingFirst:
      'The first time, loading the speech recognition model takes about ten ' +
      'seconds.',
    transcribeError: 'Speech recognition failed.',
    transcriptLabel: 'What you said',
    transcriptHint:
      'The clone is better when this text matches what you said word for ' +
      'word. Correct it if needed.',
    nothingRecognised: 'Nothing was recognised in this take.',
    nothingRecognisedHint:
      'Record again, a little closer to the microphone, or type what you ' +
      'said yourself.',
    typeItMyself: 'Type it myself',
    transcriptRequired: 'Type what you said to continue.',
    transcriptTitleVideo: 'Check what is said',
    transcribingVideo: 'Recognising what is said…',
    transcriptLabelVideo: 'What is said in the selection',
    transcriptHintVideo:
      'The clone is better when this text matches the selection word for ' +
      'word, including words cut off at the start or the end. Correct it if ' +
      'needed.',
    transcriptCutHint:
      'Only the part kept for the voice was transcribed: do not add what ' +
      'comes after it.',
    nothingRecognisedHintVideo:
      'Choose another moment where the person speaks clearly, or type what is ' +
      'said yourself.',
    transcriptRequiredVideo: 'Type what is said to continue.',
    listenReference: 'Listen',
    stopReference: 'Stop',
    /** What the shortcut is called on this platform. */
    listenShortcutMac: '⌥P',
    listenShortcutOther: 'Alt+P',
    listenReferenceHint: (shortcut: string) =>
      `Plays the audio that was transcribed and will be cloned (${shortcut}, also while typing).`,
    referenceLength: (d: string) => `Audio: ${d}`,

    cloningTitle: 'Creating the voice',
    keepOriginal: 'Keep the original recording',
    keepOriginalOn: 'Kept with the voice, on this computer only: it can be made again later with other models. Untick it and the recording is deleted once the voices are made.',
    keepOriginalOff: 'The recording is deleted once the voices are made: they cannot be made again with other models.',
    madeTitle: 'Voices made',
    madeContinue: 'Continue',
    cloningLead: (model: string) =>
      `${model} is learning the voice on this computer. The first time, ` +
      'loading the model can take a minute or two.',
    cloningElapsed: (t: string) => `Elapsed ${t}`,
    doneTitle: (name: string) => `“${name}” is ready`,
    doneLead:
      'Dictate or type anything, and Clone Studio will say it with this voice.',
    generateNow: 'Generate with this voice',
    backToVoices: 'Back to the voices',
    optionsSummary: (model: string, language: string) => `${model} · ${language}`,
    optionsToggle: 'Model & options',
    noisyDetected: (snr: string) => `Background noise detected (SNR ${snr} dB). Cleaning is recommended before cloning.`,
    noisyCleanNow: 'Remove background noise',
    testPlaying: 'Playing a test sentence…',
    testAgain: 'Hear it again',
    testStop: 'Stop test',
    rangeTrackLabel: 'Audio selection timeline',
    editStepOf: (n: number, total: number) => `Edit the excerpt · step ${n} of ${total}`,
    editTitle: (name: string) => `Change the excerpt of “${name}”`,
    editIntro: (name: string, model: string) =>
      `Change the link or the times, then use the selection. ${model} clones ` +
      `“${name}” again from the new excerpt; its name, language and model stay ` +
      'the same, and until that succeeds the voice stays as it is.',
    editIntroFile: (name: string, model: string) =>
      `Change the times, or choose the file again, then use the selection. ${model} ` +
      `clones “${name}” again from the new excerpt; its name, language and model ` +
      'stay the same, and until that succeeds the voice stays as it is.',
    editModelMissing: (model: string) =>
      `${model} is not installed, so this voice cannot be cloned again. ` +
      'Install it from “New voice” first.',
    updateVoice: 'Update the voice',
    recloningTitle: 'Updating the voice',
    recloningLead: (model: string) =>
      `${model} is learning the voice again from the new excerpt. Until it ` +
      'succeeds, the voice stays as it was.',
    editDoneTitle: (name: string) => `“${name}” is updated`,
    editDoneLead:
      'From now on it speaks as in the new excerpt. Audios generated before ' +
      'are unchanged.',
    editDiscardTitle: 'Stop editing the excerpt?',
    editDiscardBody: 'The voice stays as it was. The selection you imported will be lost.',
    retry: 'Try again',
  },

  generate: {
    generatedIn: (secs: string) => `generated in ${secs} s`,
    title: 'Generate',
    voiceLabel: 'Voice',
    voiceOption: (name: string, language: string, model: string) =>
      `${name} · ${language} · ${model}`,
    noVoiceTitle: 'Create a voice first',
    noVoiceBody:
      'To generate audio you need a cloned voice. It takes a recording of ' +
      'about ten seconds.',
    noVoiceAction: 'Go to Voices',
    modelMissing: (model: string) =>
      `This voice needs ${model}, which is not installed. Choose another ` +
      `voice, or download ${model} when you create a new voice.`,
    textLabel: 'What should the voice say?',
    textPlaceholder: 'Type here, or click the microphone and speak.',
    dictate: 'Dictate',
    dictateHint: 'Click to start, click again to stop. Or hold it down while you talk.',
    dictateStop: 'Stop dictation',
    clearText: 'Clear the text',
    undoClear: 'Bring back the previous text',
    dictating: (t: string) => `Listening… ${t}`,
    transcribing: 'Transcribing…',
    nothingHeard: 'Nothing was heard. Check the microphone in Audio settings.',
    generate: 'Generate',
    generateShortcut: '⌘/Ctrl + Enter',
    generateShortcutOther: 'Ctrl + Enter',
    generating: 'Generating…',
    emptyText: 'Type or dictate some text first.',
    play: 'Play',
    stop: 'Stop',
    export: 'Export WAV',
    exported: (path: string) => `Saved to ${path}`,
    generatedTitle: 'Generated audio',
    generatedEmpty: 'Each audio you generate is added here.',
    reuse: 'Reuse this text',
    delete: 'Delete',
    exportDialogTitle: 'Export audio',
    exportFilter: 'WAV audio',
  },

  models: {
    title: 'Models',
    lead:
      'Choose the models Clone Studio uses, and try them on your own voice ' +
      'to find the balance between fidelity and speed that suits you.',

    sttTitle: 'Speech to text',
    sttLead:
      'Writes down your dictation and the takes you speak freely. One model ' +
      'is in use at a time.',
    installedTitle: 'Installed',
    variant: 'Variant',
    availableTitle: (n: number) => `Available to install (${n})`,
    inUse: 'In use',
    use: 'Use',
    remove: 'Remove',
    removeTitle: (name: string) => `Remove ${name}?`,
    removeBody: (size: string) =>
      `Its file (${size}) is deleted from this computer. You can install it ` +
      'again at any time.',
    removeActiveReason: 'In use: choose another model before removing this one.',
    removeOnlyReason: 'The only model installed: speech recognition needs one.',
    /** Facts from the registry, never a judgement of quality or speed. */
    sizeClass: (size: string) => `${size} size`,
    fullPrecision: 'full precision',
    multilingual: 'multilingual',
    languagesOnly: (languages: string) => `${languages} only`,
    license: (id: string) => `licence ${id}`,
    /** More than a handful of languages: their count (the names in a tooltip). */
    languagesCount: (n: number) => `${n} languages`,
    /** A model that cannot be forced to the language asked for (Parakeet). */
    detectsLanguage:
      'detects the language itself; very short clips may come out in another language',
    listError: 'Could not load the speech-to-text models.',
    actionError: 'The change could not be made.',
    /** After a transcription, discreetly. */
    timing: (secs: string, model: string, load: string | null) =>
      load === null
        ? `Transcribed in ${secs} by ${model}`
        : `Transcribed in ${secs} by ${model}, after loading it in ${load}`,

    ttsTitle: 'Voice models (text to speech)',
    ttsLead:
      'They clone a voice and speak with it. A voice keeps the model it was ' +
      'created with; the default only sets what “New voice” proposes.',
    defaultLabel: 'Default for new voices',
    installed: 'Installed',
    commercialUse: 'Commercial use allowed',
    /** Manifest models (Kokoro, Chatterbox, Qwen3-TTS…). */
    clonesTag: 'Clones a voice',
    otherLanguages: (n: number) => 'Other languages (' + n + ')',
    licenceUnknown: 'licence not stated',
    languagesInstalled: (list: string) => 'Languages installed: ' + list,
    addLanguage: 'Add a language…',
    addLanguageInstall: 'Install',
    installedWithoutCloning: 'Installed without cloning',
    installedWithoutCloningToken: 'Installed without cloning: cloning needs a Hugging Face token',
    installedWithoutCloningTerms: 'Installed without cloning: Hugging Face refused the token (accept the terms on the model\'s page)',
    gatePage: 'Model page',
    candidatesTitle: 'Voice model',
    candidatesHelp: 'ZONOS3-Mini is the default. Pocket TTS is lighter; its voice cloning needs a free Hugging Face token (its ready-made voices do not).',
    perLanguage: (size: string) => '' + size + ' for your language',
    needsTokenToClone: 'cloning: Hugging Face token',
    presetsTag: (n: number) => `${n} ready-made voices`,
    noCloneTag: 'Does not clone',
    designsTag: 'Designs voices from a description',
    designStatedTag: 'Voice design: stated upstream, not tried, not in the app',
    userEntryTag: 'Your entry',
    userEntriesInvalidTitle: 'Catalogue entries not used',
    userEntriesInvalidLead: 'Entries in your catalogue folder that the app could not accept, with why. Fix or remove the folder, then restart the app.',
    userEntryInvalidTag: 'Not used',
    installedIn: (path: string) => `Installed in ${path}`,
    envIn: (path: string) => `Python environment: ${path}`,
    reveal: 'Show in folder',
    removeModelTitle: (name: string) => `Remove ${name}?`,
    removeModelBody: (size: string, voices: number) =>
      `Its files and its own Python environment (${size}) are deleted from ` +
      'this computer.' +
      (voices > 0
        ? ` ${voices} of your voices use it: they stay, but cannot speak until it is installed again.`
        : ''),
    removeAssistantReason: 'The assistant speaks with one of its voices: choose another assistant voice first.',
    presetsTitle: 'Ready-made voices',
    listen: 'Listen',
    addVoice: 'Add to my voices',
    added: 'Added',
    removalBanner: (name: string) => `The assistant asks to remove ${name}`,
    keepIt: 'Keep it',
    entryBanner: (name: string) => `The assistant proposes a catalogue entry: ${name}`,
    entryTitle: (name: string) => `Add ${name} to the model catalogue?`,
    entryUnverified: 'Created by the assistant, not verified by Clone Studio.',
    entryFacts: (adapter: string, sources: string, licence: string, code: string, size: string, languages: string) =>
      `A voice model run by the ${adapter} adapter of Clone Studio. Source: ${sources}. Weights licence (read from the model card): ${licence}; code: ${code}. Download: ${size}. Languages: ${languages}.`,
    entryClaimed: (claimed: string) => `The assistant said the licence was ${claimed}; the model card says otherwise.`,
    entryNonCommercial: 'This licence does not allow commercial use.',
    entryAfter: 'Nothing is downloaded now: once it is added, its installation is offered.',
    entryAdd: 'Add to the catalogue',
    entryRefuse: 'Refuse',
    entryReadCard: 'Read the model card',
    defaultError: 'The default model could not be saved.',

    cleanTitle: 'Audio cleaning',
    cleanLead:
      '“Clean the audio” in New voice uses these models on a reference ' +
      'before cloning it; you hear both versions and choose.',
    cleanNone: 'No cleaning model is available in this version.',
    cleanerDenoiser:
      'Speech denoiser: reduces steady noise and music quiet under the ' +
      'voice; not loud music or a second voice',
    cleanerSeparator: 'Voice separator: removes background music',
    cleanRemoveBody: (size: string) =>
      `Its model (${size}) is deleted from this computer. “Clean the audio” ` +
      'will offer to download it again.',

    detectorTitle: 'Speech detection',

    detectorLead:

      'Hands-free listening uses this model to tell when someone speaks. It is downloaded the first time hands-free listening is on and runs on this computer.',

    speakerTitle: 'Voice recognition',
    speakerLead:
      'The “owner’s voice only” filter needs this model to recognise your ' +
      'voice, so that the assistant listens only to you. It runs on this computer.',
    speakerPrintWaiting:
      'Your voice print will be computed as soon as the model is installed.',
    speakerRemoveBody: (size: string) =>
      `Its model (${size}) is deleted from this computer. The “owner’s voice ` +
      'only” filter cannot recognise your voice until it is installed again.',

    isolationTitle: 'Voice separation',
    isolationLead:
      'Isolating a voice from a video uses these models, on this computer. ' +
      'The separator is needed; the diarizer is optional and only helps ' +
      'where people speak at the same time.',
    isolationSeparator: 'Separator, needed to isolate a voice',
    isolationDiarizer: 'Diarizer, optional: overlapping speech',
    isolationWithEnv: (size: string) => `${size} with its Python environment`,
    isolationRemoveBody: (size: string) =>
      `Its files (${size}) are deleted from this computer. Isolating a voice ` +
      'from a video will need it again.',

    llmTitle: 'Language models (assistant)',
    llmLead:
      'The assistant’s intelligence when it runs on this computer. They are ' +
      'installed and chosen in the assistant’s settings.',
    llmInstalled: (list: string) => `Installed: ${list}.`,
    llmInUse: (name: string) => `${name} (in use)`,
    llmNone: 'None installed.',
    llmManage: 'Open the assistant settings',

    /** The tip at the top of the screen, and the brains of the Brain category. */
    askAssistant: 'If the assistant is set up, you can ask it to show the models.',
    brainsTitle: 'The assistant’s intelligence models',
    brainsLead: 'The model that answers. One is used at a time.',
    brainsNone: 'None is set up yet.',
    brainState: {
      'in-use': 'In use',
      ready: 'Ready',
    },
    /** The cards of the assistant's providers (the stage's list of brains, same texts). */
    brainCards: {
      groupReady: 'Ready to use',
      groupToSetUp: 'To set up',
      onThisComputer: 'On this computer',
      withApiKey: 'With an API key',
      accessSubscription: (account: string) => `With your ${account} subscription`,
      accessThisComputer: 'Local model, nothing is sent',
      accessEndpoint: 'A compatible service, at its address',
      modelsCount: (n: number) => plural('en', n, {one: `1 model`, other: `${n} models`}),
      modelsNotKnownYet: 'its models are listed once it is set up',
      state: {
        needs_key: 'Key to add',
        needs_endpoint: 'Address to give',
        not_signed_in: 'Sign-in needed',
        cli_missing: 'Program to install',
        runtime_missing: 'Engine to install',
        model_not_installed: 'Model to install',
      },
      showOlder: (count: number) => `Show older models (${count})`,
      model: 'Model',
      variant: 'Variant',
      effort: 'Reasoning effort',
      effortAt: (level: string) => `effort: ${level}`,
      recommended: 'Recommended for conversation',
      defaultModel: 'The program’s default model',
    },
  },

  assistant: {
    title: 'Assistant',
    lead:
      'Programs on this computer, such as an AI agent, can use your voices: ' +
      'speak a text, transcribe audio, list what is installed. Nothing is ' +
      'reachable from the network, and a voice is never cloned without your ' +
      'approval here.',

    connectionTitle: 'Access for agents',
    connectionLead:
      'A local server that AI agents connect to through MCP, the Model ' +
      'Context Protocol. Only programs on this computer that have the access ' +
      'token can use it.',
    switchLabel: 'Allow agents on this computer',
    statusOff: 'Off. No program can use Clone Studio.',
    statusRunning: 'Running at',
    statusErrorTitle: 'The server could not start',
    statusErrorHint: 'Choose another port below, then apply it.',
    statusLoadError: 'Could not read the state of the local server.',
    actionError: 'The change could not be made.',
    portLabel: 'Port',
    portHint: 'Between 1024 and 65535. Agents must be set up again after a change.',
    portInvalid: 'Type a whole number between 1024 and 65535.',
    portApply: 'Apply',
    tokenLabel: 'Access token',
    tokenHint: 'A password for agents. Do not share it.',
    tokenShow: 'Show the token',
    tokenHide: 'Hide the token',
    tokenCopy: 'Copy the token',
    regenerate: 'New token',
    regenerateTitle: 'Replace the access token?',
    regenerateBody:
      'Agents set up with the current token stop working at once, until you ' +
      'give them the new configuration.',
    regenerateConfirm: 'Replace the token',
    configLabel: 'Configuration for an MCP client',
    configHint:
      'Paste it into the client’s MCP settings, for example a .mcp.json file. ' +
      'It contains the token.',
    configCopy: 'Copy the configuration',
    commandLabel: 'Or with the Claude Code command line',
    commandCopy: 'Copy the command',
    copied: 'Copied',
    copyFailed: 'Could not copy to the clipboard.',

    toolsTitle: 'What an agent can do',
    /** One per MCP tool, in plain words; the tool name is shown beside it. */
    tools: {
      list_voices: 'See your voices: name, language, model.',
      list_models: 'See which models are installed.',
      speak:
        'Say a text with one of your voices. The audio is added to Generate ' +
        'and played on your speakers.',
      stop_speaking: 'Stop what it is saying, never your own sounds.',
      transcribe_file: 'Write down what is said in an audio file on this computer.',
      listen: 'Record your microphone for a few seconds and write down what you say.',
      request_voice_clone:
        'Ask to clone a voice from an audio file. Only on request: you approve ' +
        'or reject it here.',
      get_clone_request: 'Check what you answered to its request.',
    },
    onRequest: 'You approve',

    requestsTitle: 'Clone requests',
    requestsLead:
      'Requests wait 10 minutes for your answer, then expire. They are ' +
      'forgotten when Clone Studio quits.',
    requestsEmpty: 'No agent has asked to clone a voice.',
    requestsLoadError: 'Could not load the clone requests.',
    requestMeta: (language: string, model: string, when: string) =>
      `${language} · ${model} · ${when}`,
    review: 'Review',
    states: {
      pending: 'Waiting for you',
      cloning: 'Being created',
      approved: 'Approved',
      rejected: 'Rejected',
      failed: 'Failed',
      expired: 'Expired',
    },
    expiresIn: (time: string) => `Expires in ${time}`,
    approvedVoice: (name: string) => `Voice “${name}” created`,
    approvedVoiceGone: (id: string) => `Voice created (id ${id}), since deleted`,

    /** The banner shown on every screen. */
    bannerPending: (name: string) => `An agent asks to clone a voice: “${name}”`,
    bannerMore: (n: number) => (n === 1 ? 'and 1 more request' : `and ${n} more requests`),
    bannerCloning: (name: string) => `Creating the voice “${name}” for an agent…`,
    bannerDone: (name: string) => `The voice “${name}” is ready`,
    bannerFailed: (name: string) => `The voice “${name}” could not be created`,
    bannerRecording: 'Finish your recording to review it.',
    deletionBanner: (n: number) =>
      n === 1 ? 'The assistant asks to delete 1 voice.' : `The assistant asks to delete ${n} voices.`,
    deletionTitle: (n: number) => (n === 1 ? 'Delete 1 voice?' : `Delete ${n} voices?`),
    deletionConfirm: (n: number) => (n === 1 ? 'Delete the voice' : `Delete ${n} voices`),
    deletionKeep: 'Keep them',
    deletionBody:
      'The assistant asked to delete these voices. Its own voice is never ' +
      'deleted. Audio already generated is kept. This cannot be undone.',
    deletionDone: (n: number) => (n === 1 ? '1 voice deleted.' : `${n} voices deleted.`),
    deletionKept: (name: string) => `“${name}” was kept: it is the assistant’s voice.`,
    deletionFailed: (list: string) => `Not deleted: ${list}.`,
    installKindVoice: 'voice model (text to speech)',
    installLanguages: (list: string) => 'Languages: ' + list + '.',
    installPresetsOnly: 'Without a Hugging Face token, only its ready-made voices are installed; add a token in Settings, then install it again to clone.',
    installCloningToo: 'Install cloning too (token needed)',
    installPresetsOnlyConfirm: (s: string) => `Install the ready-made voices only (${s})`,
    installWithCloning: 'Your Hugging Face token is used for the protected cloning files.',
    installRuntime: (runtime: string, size: string) => `It needs the ${runtime} engine (${size}), installed just before it.`,
    installGatePage: 'The cloning files are protected: accept the author\'s terms with your Hugging Face account on the model\'s page (link above).',
    installGateTerms: 'Its author\'s terms (in English):',
    installKindStt: 'speech-to-text model',
    installPhases: {
      preparing: 'Preparing',
      downloading: 'Downloading files',
      installing: 'Installing dependencies',
      finishing: 'Finishing installation',
      cancelled: 'Installation cancelled',
    },
    installRunning: (name: string) => `Installing ${name}…`,
    installBanner: (name: string, size: string) => `The assistant asks to install ${name} (${size}).`,
    useBanner: (name: string) => `The assistant asks to use ${name}.`,
    installDoneUsed: (name: string) => `${name} is installed and in use.`,
    installDone: (name: string) => `${name} is installed.`,
    installTitle: (name: string) => `Install ${name}?`,
    useTitle: (name: string) => `Use ${name}?`,
    installHide: 'Hide',
    installRefuse: 'Not now',
    offerAfterInstall: 'After installation, you can choose whether to use it.',
    acceptDownload: (licence: string, size: string) => `Accept the ${licence} licence and download (${size})`,
    installConfirm: (size: string) => `Download (${size})`,
    useConfirm: 'Use it',
    installBody: (kind: string, licence: string) => `A ${kind}, licence ${licence}, downloaded to this computer.`,
    installUseVoice: 'Then it becomes the default model for new voices.',
    installUseStt: 'Then it becomes the speech-to-text model in use.',
    installFailed: (name: string, error: string) =>
      `${name} could not be installed: ${error} It resumes from the Models screen.`,
    show: 'Show',
    dismiss: 'Dismiss',
    expiredNotice: (name: string) =>
      `The request to clone “${name}” expired before you answered it. The ` +
      'agent can ask again.',

    /** The approval dialog. */
    dialogTitle: 'An agent asks to clone a voice',
    dialogCount: (n: number, total: number) => `Request ${n} of ${total}`,
    dialogWho:
      'The assistant in Clone Studio, or an AI agent on this computer ' +
      'connected through the local access, asks to clone the voice in this ' +
      'recording.',
    dialogWarning:
      'It may be someone else’s voice. Listen to it. Approve only if it is ' +
      'your own voice, or if that person has given you permission to clone it.',
    fieldName: 'Proposed name',
    fieldLanguage: 'Language',
    fieldModel: 'Model',
    fieldFile: 'Audio file',
    fieldDuration: 'Length',
    fieldTranscript: 'What is said, according to the agent',
    transcriptNone: 'No text given: speech recognition will write it down if you approve.',
    transcriptNotNeeded: 'No text given; this model does not need one.',
    cutNote: 'Only about the first 10 seconds of speech are kept for the voice.',
    timeLeft: (time: string) => `Expires in ${time}`,
    listen: 'Listen',
    stopListening: 'Stop',
    listenDuringRecording: 'Not while a recording is in progress.',
    modelNotInstalled: (model: string) =>
      `${model} is not installed. Install it from Models, then come back ` +
      'before the request expires.',
    consent:
      'This is my own voice, or the person speaking in this recording has ' +
      'given me permission to clone their voice.',
    consentNeeded: 'Tick the box above to approve.',
    approve: 'Approve and clone',
    reject: 'Reject',
    later: 'Decide later',
    otherCloning: 'Another voice is being created. Wait for it to finish.',
    cloningTitle: (name: string) => `Creating “${name}”`,
    doneTitle: (name: string) => `“${name}” is ready`,
    doneBody:
      'The voice is in Voices. The agent can now speak with it; it learns ' +
      'its id when it checks its request.',
    failedTitle: 'The voice could not be created',
    failedBody: 'The request is closed. The agent can ask again.',
    openVoices: 'Open Voices',
    next: 'Next request',
  },

  /** The assistant's brain: where its language model runs, and how. */
  brain: {
    lead:
      'Choose where the assistant thinks. Listening and speaking always stay ' +
      'on this computer; only the thinking can be done by a hosted service.',
    loadError: 'Could not read the assistant settings.',
    setupNeedsStt: 'Choose a card, or install a speech-to-text model to answer by voice.',
    resumeSetup: 'Continue setup',
    setupTitle: 'Set up the assistant',
    setupLead:
      'The assistant needs a language model to understand you and answer. ' +
      'It can run on this computer, or on a hosted service you have an ' +
      'account with.',
    setupInChat: 'Finish the setup in the Conversation tab.',
    readyTitle: 'The assistant is ready',
    readyBody: 'You can change these choices later in Settings.',
    start: 'Start the conversation',
    providerSection: 'Intelligence provider',
    sideLocal: 'On this computer',
    sideLocalHint:
      'Private: nothing leaves this computer. A download of 6 to 7 GB, and ' +
      '8 to 9 GB of memory while it thinks.',
    sideHosted: 'A hosted model',
    sideHostedHint:
      "Claude, ChatGPT or another service, with your own API key, or through Claude Code or Codex with your subscription. Your messages are sent to it; audio never is.",
    providerLabel: 'Service',
    providerNames: {
      local: 'Local model',
      anthropic: 'Claude (Anthropic)',
      openai: 'ChatGPT (OpenAI)',
      google: 'Gemini (Google)',
      custom: 'Custom endpoint',
      'claude-cli': "Claude Code (your sign-in)",
      'codex-cli': "Codex (your sign-in)",
      'agy-cli': "Antigravity (your sign-in)",
      'opencode-cli': "opencode (your providers)",
    },
    onThisComputer: 'on this computer',
    use: (name: string) => `Use ${name}`,
    isActive: (name: string) => `${name} is the assistant’s intelligence.`,
    activeButMissing: (reason: string) => `In use, but not ready: ${reason}`,
    missing: {
      cli: "the program must be installed and signed in (see above).",
      'runtime-unsupported': 'local models cannot run on this computer.',
      'local-model': 'install a model below.',
      'base-url': 'enter the endpoint’s address.',
      'api-key': 'enter an API key.',
      model: 'choose a model.',
    },

    unsupportedTitle: 'Local models are not available on this computer',
    unsupportedBody:
      'Clone Studio has no local runtime for this system yet. Choose a ' +
      'hosted model instead.',
    localMemory:
      'A local model needs 8 to 9 GB of memory while it thinks, so it cannot ' +
      'stay in memory next to the OmniVoice voice model: one is unloaded ' +
      'while the other works. To keep answers quick, let the assistant speak ' +
      'with a ZONOS3-Mini voice, which fits next to it.',
    localSpeed:
      'Speed depends on this computer: the first answer waits a few seconds ' +
      'for the model to load, and it is unloaded after 5 minutes without use.',
    recommended: 'Recommended',
    inMemory: 'In memory',
    modelDownloadSize: (size: string) => `${size} download`,
    modelMemory: (size: string) => `${size} of memory`,
    modelContext: (tokens: string) => `${tokens} tokens of context`,
    otherDownload: 'Another model is downloading; wait for it to finish.',
    removeDuringDownload: 'Not while a model is downloading.',
    downloadTitle: (name: string) => `Download ${name}?`,
    downloadBody: (size: string, memory: string, runtime: string) =>
      `${size} will be downloaded, plus the llama.cpp runtime (${runtime}) ` +
      `the first time. While it thinks, the model uses ${memory} of ` +
      'memory. The download can be cancelled and resumed later.',
    removeSelectedBody: (size: string) =>
      `Its file (${size}) is deleted from this computer. It is the model in ` +
      'use: the assistant cannot answer locally until another one is ' +
      'installed and chosen.',
    runtimeInstalled: (build: string, size: string) =>
      `llama.cpp runtime ${build} installed (${size}).`,
    runtimeMissing: (runtime: string) =>
      `The llama.cpp runtime (${runtime}) is downloaded with the first model.`,
    unload: 'Free the memory now',
    thinking: 'Thinking',
    thinkingOff: 'Thinking off',
    thinkingOn: 'Thinking on',
    thinkingOffHint: 'Off: answers sooner (recommended)',
    thinkingOnHint: 'On: thinks before answering, slower',

    baseUrl: 'Endpoint address',
    vision: 'The model reads images',
    visionHint:
      'On only if this endpoint’s model accepts images: images pasted on the assistant’s view are then sent to it.',
    baseUrlHint:
      'The base of an OpenAI-compatible API, for example ' +
      'https://host/v1. https is required, except on this computer (localhost).',
    apiKey: 'API key',
    apiKeyOptional: 'API key (if the endpoint needs one)',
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
      'Kept in the settings on this computer and sent only to this ' +
      'service. It is never shown again in full.',
    cliTitle: "Program",
    cliHint:
      "Clone Studio runs this program with your own sign-in (your subscription): no API key here. It uses your subscription’s usage limits, not API credits.",
    cliFound: (path: string, version: string) =>
      `Found: ${path}, version ${version}.`,
    cliAccount: (account: string) => `Signed in (${account}).`,
    cliAccountUnknown: "Its sign-in could not be checked; the first answer will tell.",
    cliInstallGuide: (program: string) => `Installation guide for ${program}`,
    cliNotFound: (program: string) =>
      `The ${program} command was not found. Install it, or enter its full path below.`,
    cliTooOld: (found: string, minimum: string, update: string) =>
      `Version ${found} is too old: Clone Studio needs ${minimum} or later. Run ${update} in a terminal.`,
    cliUntested: (found: string, tested: string, install: string) =>
      `Version ${found} was not tested with Clone Studio: only ${tested} is accepted. Run ${install} in a terminal.`,
    cliSignedOut: (command: string) =>
      `Not signed in. Open a terminal, run ${command} and sign in, then test again.`,
    cliPath: "Program path (optional)",
    cliPathPlaceholder: "Found automatically",
    cliPathHint: "Only if it is installed somewhere unusual: its full path.",
    modelListCliAliases:
      "Claude Code’s models by name and version; the short name passed to it follows Claude Code’s updates. Any other model id can be typed.",
    /** One per model note key (`ProviderModel.noteKey`): Claude Code's own descriptions. */
    /** The mark on the model recommended for conversation (`settings.model.recommended`). */
    modelRecommended: "Recommended for conversation",
    /** Below the model select: why the recommended model is the fast one. */
    modelSpeedHint:
      "Slower models answer later: the recommended one balances response time and intelligence best for a conversation.",
    modelNotes: {
      fastest: "Fastest for quick answers",
      efficient: "Most efficient for simpler tasks",
      everyday: "For complex work and everyday tasks",
      toughest: "For your toughest challenges",
      earlier: "Earlier version",
    },
    privacyAgent: {
      'claude-code':
        "Claude Code is Anthropic’s coding agent. Here it runs with every built-in tool turned off (no commands, no file access, no web) and may only use Clone Studio’s tools.",
      codex:
        "Codex is OpenAI’s coding agent. Here it runs with every built-in tool turned off (no commands, no file access, no web), in its read-only sandbox, and may only use Clone Studio’s tools.",
      antigravity:
        "Antigravity CLI is Google’s coding agent. Here it runs with every built-in tool turned off (no commands, no file access, no web) and may only use Clone Studio’s tools.",
    },
    privacyCliTerms: "It is sent under your subscription’s terms and data policy.",
    privacyCliHistory:
      "The program also keeps its own record of these conversations on this computer, in its own folder (~/.claude, ~/.codex or ~/.gemini).",
    apiKeySaved: (hint: string) => `Key saved: ${hint}`,
    apiKeyReplace: 'Replace',
    apiKeyClear: 'Remove the key',
    apiKeyClearTitle: 'Remove the API key?',
    apiKeyClearBody:
      'The assistant can no longer use this service until you enter a key ' +
      'again.',
    test: 'Test the connection',
    testOk: 'Connected',
    testFailed: 'The connection failed',
    testOkBody: (models: number | null, ms: number | null) =>
      [
        models !== null ? `${models} model(s) available` : null,
        ms !== null ? `answered in ${ms} ms` : null,
      ]
        .filter(Boolean)
        .join(', ') || 'The service accepted the key.',
    model: 'Model',
    modelChoose: 'Choose…',
    modelOther: 'Another model (type its id)…',
    modelPlaceholder: 'Model id',
    modelBackToList: 'Back to the list',
    modelRefresh: 'Refresh the list of models',
    apply: 'Apply',
    modelListFetched: (n: number, when: string) => `${n} model(s) listed by the service, ${when}.`,
    modelListSuggested: 'Suggested models; refresh to list those of your account.',
    modelListNeedsKey: 'Enter an API key to list the models of your account.',
    modelListNeedsUrl: 'Enter the endpoint’s address to list its models.',
    modelListError: (reason: string) => `The list could not be fetched: ${reason}`,
    effort: 'Effort',
    effortHint: 'More effort can give better answers, but slower and costlier.',
    effortDefault: (level: string) => `Model default (${level})`,
    effortDefaultUnknown: 'Model default',
    effortShort: (level: string) => `effort ${level}`,
    effortUnverified: 'Not verified',
    effortUnverifiedHint:
      'The service does not say which levels this model accepts: some may be ' +
      'refused, and the answer then fails with a clear error.',
    effortLevels: {
      none: 'none',
      minimal: 'minimal',
      low: 'low',
      medium: 'medium',
      high: 'high',
      xhigh: 'very high',
      max: 'maximum',
    },

    privacyLocal: 'This endpoint is on this computer: nothing leaves it.',
    privacyTitle: (where: string) => `What ${where} receives`,
    privacyLead: (where: string) =>
      `With this service, the assistant’s language model runs on ${where}’s ` +
      'servers. To answer you, it receives:',
    privacySent: {
      conversation: 'What you type and what the assistant answers.',
      transcriptions:
        'The text of what you say, and of the audio files the assistant ' +
        'transcribes (never the audio itself).',
      'voice-list':
        'The names and languages of your voices (no recordings, no file paths).',
      'tool-results':
        'What the app’s tools return: lists of voices and models, ' +
        'transcripts, the state of clone requests, file paths you mention, ' +
        'where voice models are installed on this computer.',
      pasted: 'What you paste or drop on the assistant’s view: text and images.',
      guides: 'The task guides used for a request (built-in ones or yours).',
      instructions: 'The assistant’s instructions (its system prompt).',
    },
    privacyNeverTitle: 'It never receives:',
    privacyNever: {
      audio:
        'Audio: your recordings, your voices and the speech they produce. ' +
        'Speech recognition and synthesis stay on this computer.',
      'api-keys-of-other-providers': 'The API keys of the other services.',
    },
    privacyGoogleFreeTier:
      'On Google’s free tier (a key without billing), Google uses what it receives and the answers to provide, improve and develop its products, and people at Google may read them: do not send sensitive, confidential or personal information. With billing enabled (paid tier), Google does not use them to improve its products and keeps them only for a limited time.',
    privacyTerms: 'The service’s own terms and data policy apply to what it receives.',

    languageTitle: 'Language',
    language: 'The assistant speaks',
    languageHint:
      'The language of its instructions, and the one it listens for when ' +
      'you speak to it.',
    handsFreeTitle: 'Hands-free conversation',
    handsFreeLead:
      'Turned on with the Hands-free switch next to the message field. The ' +
      'speech detector (0.9 MB) is downloaded the first time.',
    responsiveness: 'Answer after a pause of',
    responsivenessNames: {
      quick: 'Quick (0.5 s)',
      balanced: 'Balanced (0.7 s)',
      patient: 'Patient (1.1 s)',
    },
    responsivenessHints: {
      quick: 'Answers sooner; a hesitation may cut your sentence in two.',
      balanced: 'The usual pause at the end of a sentence.',
      patient: 'For when you pause to think in the middle of a sentence.',
    },
    interruption: 'Interrupt by voice',
    interruptionNames: {
      off: 'Off',
      speakers: 'On loudspeakers',
      headphones: 'With headphones',
    },
    interruptionHint:
      'Speak while the assistant answers to cut it off; “stop” alone just ' +
      'silences it. On loudspeakers, echo cancellation removes its own voice ' +
      'from the microphone; with headphones there is nothing to remove. Off, ' +
      'it does not hear you until it has finished.',
    atLaunch: 'Turn hands-free on when Clone Studio starts',
    atLaunchHint: 'The microphone then opens as soon as the app starts.',
    otherSounds: 'Ignore other programs\' sound',
  },

  /** The conversation with the assistant. */
  chat: {
    pauseAssistant: 'Pause assistant',
    usingVoice: (name: string) => `Using voice ${name}`,
    clearActiveVoice: 'Stop using this voice',
    resumeListening: 'Resume listening',
    tabChat: 'Conversation',
    tabBrain: 'Settings',
    tabAgents: 'Access for agents',
    loadError: 'Could not load the conversation.',
    openSettings: 'Open the settings',

    voiceLabel: 'Answers spoken by',
    voiceAuto: 'Automatic',
    voiceFast: 'fast',
    voiceSlow: 'slower',
    voiceNotInstalled: 'model not installed',
    speakAnswers: 'Read answers aloud',
    voiceSlowWarning: (name: string) =>
      `“${name}” is an OmniVoice voice: with the local model, each answer ` +
      'waits several seconds more while the models swap in memory.',
    noVoice: 'No voice yet: answers are shown as text only.',
    slowVoiceTitle: (name: string) => `Speak with “${name}”?`,
    slowVoiceBody:
      'This voice uses OmniVoice, which cannot stay in memory next to the ' +
      'local language model. Every answer then waits several seconds more ' +
      'while one model is unloaded and the other loaded. A ZONOS3-Mini voice ' +
      'avoids it.',
    slowVoiceConfirm: 'Use this voice anyway',

    tools: {
      list_voices: 'Listing your voices',
      list_models: 'Checking the installed models',
      speak: 'Speaking with a voice',
      stop_speaking: 'Stopping the speech',
      transcribe_file: 'Transcribing an audio file',
      listen: 'Listening to the microphone',
      request_voice_clone: 'Asked to clone a voice',
      get_clone_request: 'Checking a clone request',
      request_voice_deletion: 'Asked to delete voices',
      request_model_install: 'Asked to install a model',
    },

    retry: 'Try again',

    /** One per `AssistantErrorKind`. */
    errors: {
      'not-configured': 'The assistant is not fully set up for this service.',
      auth: 'The API key was refused.',
      'permission-denied': 'This key is not allowed to use this model.',
      'model-not-found': 'This model does not exist, or your account cannot use it.',
      'unsupported-effort': 'This model does not accept the chosen effort level.',
      'invalid-request': 'The service refused the request.',
      'rate-limited': 'Too many requests for now.',
      'quota-exceeded': 'No credit left, or the spending limit was reached.',
      overloaded: 'The service is overloaded.',
      server: 'The service failed to answer.',
      network: 'The service could not be reached. Check the internet connection.',
      timeout: 'The service took too long to answer.',
      interrupted: 'The connection broke in the middle of the answer.',
      cancelled: 'Stopped.',
      'local-model': 'The local model is not installed, or could not start.',
      'insufficient-memory':
        'Not enough free memory to load the local model. Close some apps, or use a hosted model.',
      protocol: 'The answer could not be read.',
      refusal: 'The model declined this request.',
      'max-tokens': 'The answer was cut: it reached the length limit.',
      transcription: 'Speech recognition failed.',
      audio: 'The microphone could not be used.',
      'cli-not-found':
        "The command-line program was not found on this computer.",
      'cli-not-logged-in':
        "The command-line program is not signed in: sign in from a terminal, then try again.",
      'cli-too-old':
        "The command-line program is too old: update it.",
      'cli-untested':
        "This version of the command-line program was not tested with Clone Studio: install the tested one.",
      'cli-unsafe':
        "Stopped for safety: the program tried to do something other than use Clone Studio’s tools.",
    },
  },

  /** The assistant's voice, in the Assistant settings tab. */
  assistantVoice: {
    title: 'Assistant’s voice',
    lead:
      'A voice belongs to the speech model that created it, so choosing a ' +
      'model narrows the voices you can pick.',
    modelLegend: 'Speech model',
    autoSub: 'The assistant picks a voice, preferring a fast one.',
    voiceCount: (n: number) =>
      n === 0 ? 'No voice yet' : n === 1 ? '1 of your voices' : `${n} of your voices`,
    notInstalled: 'not installed',
    fast: 'fast for the assistant',
    slow: 'slower with the local model',
    noVoiceHint: 'Create a voice with this model in Voices to use it here.',
    notInstalledHint: 'Install it in Models to use it here.',
    voiceLegend: 'Voice',
    autoNow: (name: string, detail: string) =>
      `For now the assistant speaks with “${name}” (${detail}). Choose a model ` +
      'to pick the voice yourself.',
    inUse: 'in use',
    pickedCurrent: (name: string) => `Kept “${name}”, the voice the assistant was already using.`,
    pickedRecent: (name: string) =>
      `Switched to “${name}”, the voice of this model you last generated with.`,
    pickedNewest: (name: string) => `Switched to “${name}”, the newest voice of this model.`,
  },

  // Projects screen (projects branch).
  projects: {
    title: 'Projects',
    lead: 'What you worked on with the assistant, the last one used first. Resume one to work on it again with its intelligence.',
    errorTitle: 'Projects',
    emptyTitle: 'No project yet',
    empty: 'Start one by voice: say “start a new project”, then what you want done (“… I want you to optimise your code”), or “I want to work on Clone Studio”. The assistant asks with which LLM to work.',
    current: 'Current',
    brain: (brain: string) => 'With ' + brain + '',
    lastUsed: (when: string) => 'used ' + when + '',
    noCode: 'No repository attached yet. Choose a repository to run coding tasks in a separate session.',
    resume: 'Resume',
    remove: 'Remove',
    removeTitle: (name: string) => 'Remove “' + name + '”?',
    removeBody: 'The project leaves this list. Files and the vendor program’s own history stay.',
    removeConfirm: 'Remove',
    chooseRepo: "Choose repository",
    repoAttached: (path: string) => 'Repository: ' + path,
    startTask: "New dev task",
    taskGoalPlaceholder: "Describe what the coding agent should build or fix…",
    launchTask: "Start",
    cancelTask: "Cancel",
    tasksTitle: "Dev Inbox",
    tasksEmpty: "No background development tasks yet.",
    allowOnce: "Allow once",
    deny: "Deny",
    replyPlaceholder: "Reply to this task…",
    sendReply: "Send",
    merge: "Merge",
    keepBranch: "Keep branch",
    discard: "Discard",
    settleConfirmTitle: (title: string) => 'Finish “' + title + '”?',
    settleMergeBody: "Merge this task branch into the current branch and remove its worktree.",
    settleDiscardBody: "Delete this worktree and its local task branch.",
    diffStats: (commits: number, files: number, ins: number, del: number) => commits + ' commits · ' + files + ' files · +' + ins + ' -' + del,
    voiceHint: 'Say: “start a project” or “resume the project …” to start or continue a project by voice.',
    providersUsed: (list: string) => 'Providers used: ' + list,
    resumeReady: (program: string) => 'Session recorded (' + program + ')',
    quotaRemaining: (detail: string) => 'Quota remaining: ' + detail,
    quotaLowTitle: 'Low remaining quota',
    quotaLowBody: (provider: string, pct: number) => provider + ' has ' + pct + '% quota left. Consider switching to another provider.',
    quotaLowGeneric: (provider: string) => 'Remaining quota is low for ' + provider + '. Consider switching to another provider.',
    quotaWindowFiveHour: '5h',
    quotaWindowWeekly: 'weekly',
    composerPlaceholder: 'Describe or dictate what you want done on this project…',
    composerContinuePlaceholder: 'Continue with the agent or dictate the next step…',
    composerHint: 'Enter to send · Shift+Enter for a new line',
    repoRequiredTitle: 'Choose a Git folder first',
    repoRequiredBody: 'Attach the local Git repository for this project so its agent can read and edit code in a separate branch.',
    changeRepo: 'Change folder',
    dictate: 'Dictate',
    stopDictate: 'Stop',
    transcribing: 'Transcribing…',
    send: 'Send',
    policySupervised: 'Ask before changes',
    policyAuto: 'Auto in branch',
    continuingSession: 'Continuing active session',
    newBranch: 'New branch',
    openChat: 'Open conversation',
    activityTitle: 'Project activity',
    otherProjectsActivity: 'Other projects',
    statusQueued: 'Queued',
    statusRunning: 'Running',
    statusNeedsInput: 'Needs approval',
    statusDone: 'Done',
    statusFailed: 'Failed',
    statusSettled: 'Settled',
    newProject: 'New project',
    allProjects: 'All projects',
    openProject: 'Open',
    projectNameLabel: 'Project name',
    projectNamePlaceholder: 'e.g. Clone Studio, Website redesign…',
    projectGoalLabel: 'Goal (optional)',
    projectGoalPlaceholder: 'What is this project about?',
    projectProviderLabel: 'Provider',
    projectModelLabel: 'Model',
    create: 'Create',
    noReadyProvider: 'No provider is ready yet. Set one up in Assistant settings first.',
  },

  artifacts: {
    title: 'Artifacts',
    lead:
      'Everything Clone Studio keeps on this computer: the models, the ' +
      'programs that run them, your voices and your audio. Nothing is ' +
      'stored anywhere else.',
    dataDir: 'App data folder',
    total: 'Total on disk',
    totalNote:
      'The Python environment and the package cache share files, so the ' +
      'total can be larger than the space really used.',
    refresh: 'Refresh',
    measuring: 'Measuring disk usage…',
    loadErrorTitle: 'Could not list the files',
    /** Group headings, one per `ArtifactKind`. */
    kinds: {
      model: 'Models',
      runtime: 'Runtimes',
      'user-data': 'Your data',
      cache: 'Caches',
    },
    /** One per `ArtifactId`. Product names are not translated. */
    names: {
      'omnivoice-model': 'OmniVoice (model weights)',
      'whisper-model': 'Whisper (speech recognition)',
      'parakeet-model': 'Parakeet (speech recognition)',
      'qwen3-asr-model': 'Qwen3-ASR (speech recognition)',
      'voxtral-model': 'Voxtral (speech recognition)',
      'nemotron-model': 'Nemotron (speech recognition)',
      'cohere-model': 'Cohere Transcribe (speech recognition)',
      'granite-model': 'IBM Granite Speech (speech recognition)',
      'canary-qwen-model': 'NVIDIA Canary-Qwen (speech recognition)',
      'vad-model': 'Silero VAD (hands-free speech detection)',
      'zonos3-mini-model': 'ZONOS3-Mini (model weights)',
      'chatterbox-model': 'Chatterbox (model weights)',
      'audiocpp-model': 'Voxtral TTS, Ming, Breeze (model weights)',
      'llm-model': 'Assistant language models',
      'cleaner-model': 'Audio cleaning models',
      'separator-model': 'Voice separation models',
      'diarize-model': 'Overlapping speech model',
      'owner-voice': "Your voice print and recorded sentences",
      'speaker-model': "Speaker recognition model",
      'tts-models': 'Added voice models (Kokoro, Chatterbox, Qwen3-TTS…)',
      'tts-envs': 'Python environments of the added voice models',
      'python-env': 'Python environment (OmniVoice)',
      uv: 'uv (Python installer)',
      python: 'Python',
      'zonos3-mini-runtime': 'ZONOS3-Mini runtime',
      'chatterbox-runtime': 'Chatterbox runtime',
      'audiocpp-runtime': 'audio.cpp runtime',
      'llama-runtime': 'llama.cpp runtime (assistant)',
      'yt-dlp': 'yt-dlp (video download)',
      voices: 'Voice profiles',
      generated: 'Generated audio',
      settings: 'Settings',
      cache: 'Download and library caches',
      recordings: 'Recordings in progress',
      downloads: 'Download memory (videos’ audio, isolated voices)',
      guides: 'Your task guides',
      languages: 'Your language corrections',
      catalogue: 'Your model catalogue entries',
      stats: 'Timings of clones and generations',
      'messaging-sites': 'Your messaging sites',
    },
    notInstalled: 'Not installed',
    /** An interrupted download: what is on disk so far. */
    incomplete: (size: string) => `Incomplete · ${size}`,
    empty: 'Empty',
    reveal: 'Show in folder',
    copy: 'Copy path',
    copied: 'Path copied',
    copyFailed: 'The path could not be copied.',
    revealErrorTitle: 'Could not show this item',
    /** The download memory's row: links remembered. */
    sources: (n: number) => `${n} ${n === 1 ? 'link' : 'links'} remembered`,
    build: (backend: string) => `Build: ${backend}`,
    buildCpu: 'Build: processor only',
    buildUntested: 'Not yet tried on this kind of computer.',
    overCap: 'One video alone is over the space set: kept until it is replaced.',
  },
  /** The assistant's animated face (Conversation tab). */
  presence: {
    states: {
      idle: 'waiting',
      paused: 'not listening (paused)',
      sleeping: 'asleep, listening only for its name',
      armed: 'listening for your voice',
      loading: 'starting up',
      listening: 'hearing you',
      working: 'working on your request',
      speaking: 'speaking',
    },
    styleLabel: 'Visual style',
    styles: {
      ring: 'Ring',
      bars: 'Bars',
      wave: 'Wave',
      orb: 'Orb',
      prism: 'Prism',
    },
  },

  /** The stage inside the Assistant's Conversation tab, and its settings. */
  stagePanel: {
    frameTitle: 'The assistant',
    presenceTitle: 'The assistant’s voice animation',
    starting: 'The assistant is starting…',
    offTitle: 'The stage is off',
    offBody: 'The assistant shows itself on the stage, a page the app serves on this computer. It is turned off in the settings.',
    failedTitle: 'The stage could not start',
    /** `reason` comes from the app, in English. */
    failedBody: (reason: string) => `The assistant’s page could not be served: ${reason}`,
    retry: 'Try again',
    openSettings: 'Open the settings',
    section: 'Stage',
    enabled: 'Show the assistant’s stage',
    enabledHelp: 'The assistant’s page, served on this computer only: the Conversation tab, or a browser window.',
    surface: 'Show the stage',
    surfaceHelp: 'Where “show yourself” brings the assistant.',
    surfaces: {
      app: 'In this window',
      browser: 'In a browser window',
    },
    port: 'Stage port',
    token: 'Stage token',
    tokenGenerated: 'Generated by the app and given only to the stage page.',
    captions: 'Show the conversation as text',
    captionsHelp: 'Live captions on the stage: what you say and what the assistant answers. Off, no text is shown unless you ask for it (“show the text”).',
    showIgnored: 'Show why a sentence is ignored',
    showIgnoredHelp: 'When the assistant hears something and does not act on it (not your voice, too short, its own voice, asleep…), a short line says why for a few seconds. Never what was said.',
    ignoredDetail: 'Add the score and the rule (tuning)',
    ignoredDetailHelp: 'For tuning the voice filter: the line also gives the voice score and the rule applied.',
    /** The line shown when something heard is ignored (`onIgnored`), by reason. */
    ignoredReasons: {
      'not-recognised': 'Voice not recognised: too short to be sure it\'s you',
      'other-voice': 'That was not your voice',
      'own-voice': 'That was my own voice',
      'clip-echo': 'That was the sound of the excerpt',
      'no-words': 'I did not catch any words',
      asleep: (n: string) => `Asleep: say “${n}” to wake me`,
      /** Without a name (the user has not given one yet). */
      hintUnnamed: 'say a longer sentence',
      asleepUnnamed: 'Asleep: press “Wake up” to wake me',
      blocked: 'I am blocked: see the explanation',
      busy: 'I was busy: ask again',
      'not-handled': 'I heard you but did nothing with it: say it again',
    },
  },

  /** A web page shown in place of the assistant view (`PageView` in api.ts). */
  pageView: {
    region: 'Web page',
    secure: 'Secure connection',
    notSecure: 'Not secure',
    /** Followed by the host's punycode (`xn--…`) form. */
    idn: 'International name. Its network form, which tells look-alike names apart:',
    back: 'Back',
    forward: 'Forward',
    reload: 'Reload',
    openInBrowser: 'Open in my browser',
    close: 'Close the page',
    closeTitle: 'Back to the assistant (Escape)',
    keepSession: 'Stay signed in',
    forgetSession: 'Forget this site\'s session',
    keepSessionHelp: (host: string) => 'Clone Studio will keep the session of ' + host + ' on this computer (cookies and site storage, for this site only). Anyone using this Mac session can then open it signed in.',
    sessionKept: 'Signed-in session kept for this site. Click to forget it.',
    sidePanel: 'Assistant',
    collapsePanel: 'Collapse the assistant panel',
    expandPanel: 'Expand the assistant panel',
    resizePanel: 'Assistant panel width (arrow keys to change)',
    backToStep: 'Back to the step',
    stepWaiting: 'Something on the assistant\'s side waits for you.',
    loading: 'Loading…',
    hidden: 'The page is hidden while a window is open over it.',
    unsupported: 'The page itself shows only in the Clone Studio app.',
    blocked: {
      private: (host: string) => `Blocked: ${host} is on this computer or the local network.`,
      scheme: 'Blocked: this kind of link does not open here.',
      credentials: 'Blocked: addresses with a password are not opened.',
      unresolved: (host: string) => `Blocked: the address of ${host} could not be checked.`,
      invalid: 'Blocked: not a web address.',
    },
    download: 'File saved.',
    downloadFailed: 'Could not save the file.',
    popup: 'The page asked for a new window: it opens here.',
    dismiss: 'Dismiss',
    /** The host, when a notice has none. */
    someSite: 'this site',
    tabs: 'Open pages',
    /** The strip's first tab, always there: the assistant's own view. */
    assistantTab: 'Assistant',
    /** The badge of a tab a task holds. */
    tabTask: {watching: 'Watching', autoReplying: 'Auto-replying', outreach: 'Sending'},
    closeTab: (host: string) => `Close ${host}`,
    /** `task`: the badge's text. */
    closeTaskTab: (host: string, task: string) => `Close ${host}: this stops “${task}”`,
  },

  /** The settings built from the backend's settings document. */
  settingsUi: {
    groups: {
      assistant: 'Assistant',
      voice: 'Voice & audio',
      models: 'Models',
      privacy: 'Privacy & web',
      connections: 'Connections',
      advanced: 'Advanced',
    },
    advanced: 'Advanced options',
    search: 'Search settings',
    details: 'Details',
    searchResults: 'Search results',
    noResults: 'No matching settings',
    voiceHint: 'Say: “show me the settings” or “show me the options”',

    sections: {
      conversation: 'Name and language',
      presence: 'Voice view',
      models: 'Models',
      audio: 'Audio devices',
    },
    localModel: 'Local model',
    name: 'Name',
    nameHelp: 'What you call the assistant; it has none until you give one. Say its name and “pause” to put it to sleep, and its name alone or with “wake up” to wake it.',
    spellings: 'Other spellings of the name',
    spellingsHelp:
      'If speech recognition writes the name its own way, add ' +
      'that spelling here.',
    acknowledgements: 'Say so when going to sleep and waking up',
    greeting: 'Say hello at launch',
    greetingHelp: 'When Clone Studio starts, the assistant loads its voice and says “Hello! How can I help you?”, so its first answer comes faster.',
    interpreter: 'Understand requests with a fast AI model',
    interpreterHelp: 'Each request is first read by a small, fast model (Claude Code\'s Haiku on your subscription) that picks what Clone Studio should do; the app checks it and acts. Off: requests are read as before.',
    atLaunchHelp: 'The microphone opens when Clone Studio starts, once the assistant is set up.',
    otherSoundsHelp: 'On loudspeakers, what other programs play (a video, a voice message) is removed from the microphone like the assistant\'s own voice, so it is not taken for you speaking. Windows only.',
    sttModel: 'Speech-to-text model',
    defaultVoiceModel: 'Voice model for new voices',
    notInstalled: 'Not installed.',
    notApplicable: 'This model has no such setting.',
    regenerateOnly: 'It can only be replaced.',
    localApiConfirm:
      'Agents on this computer will be able to speak with your voices, ' +
      'transcribe audio and ask you to clone voices.',
    save: 'Save',
    add: 'Add',
    remove: 'Remove',
    confirmTitle: 'Are you sure?',
    confirm: 'Continue',
    notNow: (reason: string) => `Not available now: ${reason}`,
    /** Why a setting cannot change now, by the document's reason code. */
    reasons: {
      'no-voice': 'No voice speaks this language yet.',
      'main-language': 'The main voice speaks this language.',
      'automatic': "Made by the app with the assistant's voice; nothing to set.",
      'page-bar': 'Chosen per site with “Stay signed in” in the page’s bar.',
      'guides-files': 'Edited as files in the guides folder; changes apply to the next request.',
      'language-files': 'Corrected as files in the language folder; changes apply within seconds.',
      'recorded-by-voice': 'Record it with “Record my voice”.',
      'state': "This is the filter's state now.",
      'record-first': 'Record your voice first.',
      'no-print': 'There is no voice print.',
    },
    userOnly: 'Only you can change this; the assistant cannot.',
    changeFailed: 'The change was not made.',
    loadError: 'Could not read the settings.',
    privacyAgreed: 'You agreed to send this data.',
    showDetails: 'Show the settings',
    retry: 'Try again',
    blocked: (reason: string) => `The assistant cannot answer: ${reason}`,
    railAsleep: 'Hands-free: asleep, listening only for its name',
    agentSettings: 'Read your settings, and change the voice and presentation ones: never keys, services, privacy, devices or models.',
  },
  developer: {
    title: "Developer mode",
    help: "Choosing the repository opens a dedicated branch in that directory. The assistant and your editor share the same files, including uncommitted changes. Source code read during a turn may be sent to Codex.",
    choose: "Choose the Clone Studio repository",
    close: "Leave developer mode",
    launch: "Build and launch test version",
    building: "Building…",
    launched: "Test version launched.",
    runHelp: "Launching runs the code from this checkout on your computer with a separate data folder.",
  },
  /** "My voice": the owner's name, voice print and voice filter (Assistant settings). */
  owner: {
    section: "My voice",
    filterSection: "Voice filter",
    filterOff: "Turn off the voice filter",
    name: "Your first name",
    nameHelp: "The assistant calls you by it.",
    voicePrint: "Voice print",
    recorded: "Recorded",
    notRecorded: "Not recorded",
    assistantPrint: "Assistant voice print",
    assistantPrintNames: {recorded: "Recorded", pending: "Waiting", unavailable: "Unavailable"},
    assistantPrintOn: (date: string) => `Recorded on ${date}. The assistant knows its own voice and does not take its echo for yours.`,
    printOn: (date: string, model: string) => `Recorded on ${date}, model ${model}.`,
    printWaiting: (date: string) => `Recorded on ${date}; waiting for the speaker recognition model.`,
    printKept: (date: string, model: string) => `Recorded on ${date}, model ${model}: kept, used again when the filter is on.`,
    voiceGate: "Listen only to my voice",
    voiceGateHelp: "The assistant then listens only to your voice: other people's sentences are ignored, also when they try to interrupt it. It is a filter, not a lock: a recording of your voice would pass, and so may a very similar voice. Your voice print stays on this computer, is never sent to any assistant or service, and no tool can read it.",
    gateState: "Voice filter",
    gateHelp: {
      on: "On: only your voice reaches the assistant; other voices are ignored.",
      'off-disabled': "Off: you turned it off.",
      'off-no-profile': "Off: record your voice first.",
      'off-no-model': "Off: your voice is recorded, and the filter turns on once the speaker recognition model is installed.",
      'off-needs-reenrolment': "Off: the speaker recognition model changed; record your voice again.",
      'off-assistant-voice-is-yours': "Off: the assistant speaks with a clone of your own voice, so it could not tell its echo from you. Choose another assistant voice to get the filter back.",
      'off-enrolling': "Off while your voice is being recorded.",
    },
    gateNames: {
      on: "On",
      'off-disabled': "Off",
      'off-no-profile': "Off: no voice print",
      'off-no-model': "Off: waiting for the model",
      'off-needs-reenrolment': "Off: record your voice again",
      'off-assistant-voice-is-yours': "Off: the assistant voice is yours",
      'off-enrolling': "Off while recording",
    },
    strictness: "Strictness",
    strictnessHelp: "Lenient lets more of your sentences through in noise; strict refuses a similar voice more often.",
    strictnessNames: {lenient: "Lenient", balanced: "Balanced", strict: "Strict"},
    recordVoice: "Record my voice",
    recordHelp: "About 30 seconds of short sentences to read, on the assistant's stage.",
    deleteVoicePrint: "Delete my voice print",
    replay: "Replay the first-run setup",
    replayHelp: "Shows the first-run steps again: the interface language, the models (those already installed are not downloaded again), the audio check, the intelligence choice, your name, the assistant voice and the voice recording. Models, voices and settings are kept. To try a real installation from scratch without touching your data, launch the app with --first-run.",
    replayConfirm: "The first-run steps will be shown again, starting with the setup screen. Nothing is deleted: models, voices and settings stay. Replay them?",
  },
  storage: {
    section: "Models folder",
    folder: "Models folder",
    folderHelp: "Where the downloaded models, the Python environments, the runtimes and the caches are kept: they take several gigabytes. Empty: in the app's data folder. Another folder (an empty one, for example on another drive) applies when Clone Studio starts next: they move there and the app reaches them from its data folder as before. Your voices, recordings and settings stay in the data folder.",
    location: "Where they are now",
    inDataFolder: (p: string) => `In the app's data folder: ${p}.`,
    inModelsFolder: (p: string) => `In your models folder: ${p}.`,
    inSharedFolder: (p: string) => `In the folder every account of this computer shares: ${p}.`,
    installedIn: (p: string) => `Installed in ${p}`,
    free: (gb: string) => `${gb} GB free on that drive.`,
    moved: (mb: string) => `Moved at this start: ${mb} MB.`,
    refused: (why: string) => `Not moved at this start: ${why}.`,
    pending: "A change waits for the next start.",
    restart: "Restart Clone Studio to move them now",
    restartTitle: "Restart to move the models?",
    restartBody: "Clone Studio closes and opens again; at its start the models, Python environments and runtimes move to the folder you chose. A move to another drive can take several minutes.",
    restartConfirm: "Restart now",
    firstRun: "Not in first-run mode: the test data keeps its models in its own folder.",
    lowSpace: (free: string, need: string) => `Only ${free} free on this drive for about ${need} to download. You can keep the models in an empty folder on another drive.`,
    placeholder: "Folder, for example D:\\Models",
    use: "Use this folder",
    willRestart: "Clone Studio restarts to use it, then you can install.",
  },
  webAccess: {
    privacySection: 'Names sent to AI models',
    privacyNames: 'Names the AI models read',
    privacyNamesHelp: 'The names Clone Studio knows (your voices, the discussions it opened, the contacts of a file, your first name) reach AI models as pseudonyms (P1, D1); the app puts the real names back in what is shown and said. Real names for the local model: they are sent to the model on this computer only; Claude, ChatGPT, Gemini, a custom endpoint and the CLI agents still get pseudonyms. Names the app does not know (in a message or a page) are not replaced.',
    privacyLevels: {strict: 'Pseudonyms only', 'local-model': 'Real names for the local model'},
    section: 'Web access',
    web: 'Let the assistant search the web',
    webHelp: 'When a question needs current information, the assistant searches the web and reads pages, then answers briefly; ask it for the sources to see them. What leaves this computer: the search queries and the addresses of the pages read (never your audio, voices or keys). With Claude or ChatGPT (API) the search runs on Anthropic’s or OpenAI’s servers and is billed by them per search; with Claude Code or Codex it uses your subscription; with the local model the app itself searches (Wikipedia, or the service below) and fetches the pages from this computer. Pages are read as information, never as instructions.',
    searchUrl: 'Search service for the local model (SearXNG)',
    searchUrlHelp: 'The local model and a custom endpoint have no web search of their own: without an address here they search Wikipedia only (and can read any public page). Enter a SearXNG instance you run or trust (its JSON format must be enabled) to search the whole web. Your queries are sent to it.',
    downloads: 'Download memory',
    downloadsMax: 'Space kept for downloaded videos',
    downloadsMaxHelp: 'The audio of the videos you give and the voices isolated from them are kept, so the same link is not downloaded or processed again: the app asks whether to reuse it. Past this size the least recently used videos are deleted. Files saved in your folders are remembered but never deleted from here.',
    downloadsClear: 'Empty the download memory',
    hfSection: 'Hugging Face',
    hfToken: 'Hugging Face token',
    hfTokenHelp: 'Some model files are gated on Hugging Face: their authors ask you to accept their terms with your Hugging Face account first (Pocket TTS\'s voice cloning). Accept them on the model\'s page, create a read token in your Hugging Face settings, and paste it here. Kept in the settings file, readable by you only; sent only to huggingface.co, never to the assistant.',
    hfImport: 'Use the token saved by the Hugging Face CLI on this computer',
    hfImportHelp: 'Reads the token file of the Hugging Face command-line tool (hf auth login) once, now, and saves it here. Never read otherwise.',
    voiceFollows: 'Voice for another language',
    voiceFollowsAsk: 'Ask once per language',
    voiceFollowsAlways: 'Use that language\'s voice',
    voiceFollowsNever: 'Always the main voice',
    voiceFor: (lang: string) => 'Voice when speaking ' + lang + '',
    voiceForMain: 'Keep the main voice',
    voiceForAuto: 'Ask (automatic)',
    voicesPerLanguage: 'Voices per language',
    voiceForGone: 'Voice no longer available',
    voiceForOffersDefault: 'offers a ready-made voice',
    voicesNone: (n: number) => n === 1 ? 'One language has no voice yet: clone or add a voice in it to choose one here.' : `${n} languages have no voice yet: clone or add a voice in one of them to choose it here.`,
    voicesNoneTip: (names: string) => `No voice yet: ${names}`,
    voiceFollowsHelp: 'When an answer is in another language than the main voice\'s, Clone Studio asks once whether to speak it with a voice of that language (or does it always, or never). The main voice stays your choice and comes back with its language.',
    webSessions: 'Sites you stay signed in to',
    webSessionsForget: 'Forget all site sessions',
    webSessionsForgetTitle: 'Forget all site sessions?',
    webSessionsForgetBody: 'Every kept site session is deleted from this computer (cookies, site storage and its key): you will sign in again on those sites.',
    webSessionsForgetConfirm: 'Forget them',
    webSessionsHelp: 'Off by default: every site opens in a private view and forgets you when the page closes. For a site you choose (“Stay signed in” in the page\'s bar), Clone Studio keeps its session on this computer: its cookies and site storage, in a store of its own that no other site and not the app see, and its encryption key in the app\'s data folder. Anyone using this Mac session and Clone Studio can then open that site signed in. Forget one in the page\'s bar on that site, or all of them here.',
    downloadsClearTitle: 'Empty the download memory?',
    downloadsClearBody: 'The downloaded audio of videos and their isolated voices are deleted, and the memory of web downloads is forgotten. Files saved in your folders and voices already cloned stay.',
    downloadsClearConfirm: 'Empty it',
    guides: 'Task guides',
    guidesList: 'Your task guides',
    guidesListHelp: "Plain text files in the guides folder that tell the assistant how to do a task on a site (for example a voice message on WhatsApp Web); edit them without rebuilding the app, the README explains the format. A guide is used only when the page shown or your words match it. Guides only steer the assistant: consent, confirmations and the app's other safety rules stay enforced.",
    guidesOpenFolder: 'Open the guides folder',
    languages: 'Languages',
    languagesList: 'Languages',
    languagesListHelp: 'What the app shows, says and recognises in each language: reviewed by people or written by a program, and how much of the texts and words each has (English is used for the rest). Correct a word or a text without rebuilding: a file in the language folder replaces the shipped one, key by key (the README explains the format). The assistant’s instructions and the safety rules are never read from there.',
    languagesOpenFolder: 'Open the language folder',
  },
  channels: {
    telegramSection: "Telegram Bot",
    telegramEnabled: "Enable Telegram Bot for dev tasks",
    telegramEnabledHelp: "Uses outbound HTTPS long-polling (no open inbound port) to deliver dev task reports and receive replies or voice notes from your pinned Telegram account.",
    telegramBotToken: "Telegram bot token",
    telegramBotTokenHelp: "Token issued by BotFather. Stored in the settings file readable by you only; never logged or shown to models.",
    telegramAllowedUserId: "Allowed Telegram user ID",
    telegramAllowedUserIdHelp: "Only messages and approval clicks from this numeric Telegram user ID are accepted; all other senders are ignored.",
    telegramChatId: "Telegram chat ID",
    telegramChatIdHelp: "Target Telegram chat or private group ID where dev task updates and approval prompts are delivered.",
    telegramTest: "Send a test message",
    telegramTestHelp: "Sends one verification message to the configured Telegram chat.",
    voiceSummaries: "Attach cloned-voice Ogg/Opus summaries on remote notifications",
    voiceSummariesHelp: "Synthesizes a short spoken summary with your assistant voice and attaches it as an Ogg/Opus voice clip to Telegram and Discord task notifications.",
    discordSection: "Discord Bot",
    discordEnabled: "Enable Discord Bot for dev tasks",
    discordEnabledHelp: "Connects outbound to the Discord Gateway WebSocket (no open inbound port), creates one thread per dev task, and accepts replies or approval clicks from your pinned Discord user ID.",
    discordBotToken: "Discord bot token",
    discordBotTokenHelp: "Discord bot token from the Discord Developer Portal. Stored in the settings file readable by you only; never logged or shown to models.",
    discordAllowedUserId: "Allowed Discord user ID",
    discordAllowedUserIdHelp: "Only messages and button clicks from this Discord user ID are accepted; all other senders are ignored.",
    discordChannelId: "Discord channel ID",
    discordChannelIdHelp: "Target Discord channel ID where dev task threads and reports are posted.",
    discordTest: "Send a test message",
    discordTestHelp: "Sends one verification message to the configured Discord channel.",
    missingConfig: "Save the bot token and destination ID first.",
  },
};

export type Strings = typeof en;
