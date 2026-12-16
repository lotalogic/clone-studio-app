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

// U+00A0 before ":" and U+202F (narrow) before "?", "!" and ";" and inside
// `« »`, as French typography wants, so the sign never wraps to a line of its own.
export const fr: Strings = {
  runtimes: {
    title: 'Commun',
    hint: 'Les moteurs dans lesquels tournent les modèles, partagés par plusieurs modèles : lequel fait tourner quel modèle, sa version et sa compilation, et quand il est téléchargé.',
    zonosTag: 'ZONOS natif',
    tagTitle: (name) => `Tourne dans ${name}`,
    processor: 'Processeur',
    state: {
      'in-app': 'Intégré à l’application',
      bundled: 'Fourni avec l’application',
      installed: 'Installé',
      installing: 'Téléchargement',
      'to-download': 'À télécharger',
      'with-model': 'Avec son modèle',
      failed: 'Échec',
      unavailable: 'Indisponible ici',
    },
    delivery: {
      'in-app': 'Intégré à l’application : rien à télécharger.',
      bundled: 'Fourni avec l’application, mis en place avec son modèle.',
      'at-launch': 'Téléchargé en arrière-plan au démarrage de l’application, quel que soit le modèle de voix choisi.',
      'with-model': 'Téléchargé avec le premier modèle qui en a besoin.',
    },
    runs: (models) => `Fait tourner ${models}.`,
    speechToText: 'Fait tourner la reconnaissance vocale, tous modèles.',
    assistant: 'Fait tourner le modèle local de l’assistant.',
    inSize: 'Compté dans la taille de chaque modèle',
    untested: 'Épinglé, pas encore lancé sur ce type d’ordinateur.',
    untestedShort: 'pas essayé ici',
    forChoice: 'Utilisé par votre choix',
    buildLabel: 'Compilation',
    setting: 'Compilation d’audio.cpp',
    auto: (build) => `Automatique (recommandé : ${build})`,
    cpuOption: (build) => `Processeur seul (${build})`,
    unsuited: 'Cet ordinateur n’a pas ce qu’il faut : elle échouera probablement, puis tournera sur le processeur.',
    unsuitedShort: 'échec probable',
    refused: (backend) => `${backend} a échoué sur cet ordinateur : exécution sur le processeur.`,
    refusedBefore: (backend) => `${backend} a déjà échoué sur cet ordinateur : elle tournerait sur le processeur.`,
    choiceUnknown: 'La compilation choisie auparavant n’existe pas sur cet ordinateur : le choix automatique est utilisé.',
    changeError: 'Impossible de changer de compilation',
    failedRetry: 'Nouvel essai au prochain lancement, et avec le premier modèle qui en a besoin.',
    progress: (done, total) => `${done} sur ${total}`,
    dependencyTitle: (name) => `Installé avec ce modèle, avant lui : ${name}`,
  },

  app: {
    name: 'Clone Studio',
    loading: 'Chargement…',
    loadErrorTitle: 'Clone Studio n’a pas pu démarrer',
    retry: 'Réessayer',
    firstRunBanner: "Mode premier lancement (données de test)",
    firstRunHint: "L’application tourne comme une nouvelle installation, dans un dossier de test ; vos vraies données ne sont pas utilisées.",
  },

  uiLanguage: {
    section: 'Interface',
    label: 'Langue de l’interface',
    help: 'La langue des menus, boutons et messages de cette fenêtre. La langue de l’assistant et celle de chaque voix se choisissent à part.',
    auto: (name) => `Suivre le système (${name})`,
    settingsTitle: 'Réglages',
    overridden: (name) =>
      `${name} pour cette session : Clone Studio a été lancé avec une langue imposée (--lang ou CLONE_STUDIO_LANG). Le choix ci-dessous s’appliquera au prochain lancement sans elle.`,
    firstRun: 'Langue',
    applying: 'Changement de langue…',
  },

  languageNames: {
    fr: 'Français',
    en: 'Anglais',
    de: 'Allemand',
    es: 'Espagnol',
    it: 'Italien',
    pt: 'Portugais',
    nl: 'Néerlandais',
  },

  steps: {
    label: 'Progression de la configuration',
    setup: 'Installation',
    audio: 'Audio',
    assistant: 'Assistant',
    stepOf: (n, total) => `Étape ${n} sur ${total}`,
  },

  common: {
    back: 'Retour',
    continue: 'Continuer',
    cancel: 'Annuler',
    close: 'Fermer',
    retry: 'Réessayer',
    save: 'Enregistrer',
    ok: 'OK',
    errorTitle: 'Une erreur s’est produite',
  },

  nav: {
    label: 'Navigation principale',
    voices: 'Voix',
    generate: 'Générer',
    models: 'Modèles',
    assistant: 'Assistant',
    projects: 'Projets',
    pendingRequests: (n) =>
      n === 1 ? '1 demande de clonage en attente' : `${n} demandes de clonage en attente`,
    artifacts: 'Artefacts',
    /** The categories of Models, entries under it. */
    modelsTts: 'Synthèse vocale',
    modelsStt: 'Reconnaissance vocale',
    modelsBrain: 'Intelligence',
    modelsCleaning: 'Nettoyage audio',
    modelsVoiceDetection: 'Détection de la voix',
    audioSettings: 'Réglages audio',
    handsFreeOn: 'Mains libres : le micro est ouvert',
    handsFreePaused: 'Mains libres en pause',
    busyTitle: 'Un instant, s’il vous plaît',
    busy: {
      recording:
        'Un enregistrement est en cours. Arrêtez-le avant de quitter cette page.',
      importing:
        'De l’audio est en cours d’importation depuis la vidéo. Attendez ' +
        'la fin ou annulez avant de quitter cette page.',
      transcribing:
        'La reconnaissance vocale est en cours. Elle sera terminée dans un instant.',
      cloning:
        'Une voix est en cours de création. Vous pourrez quitter cette page ' +
        'une fois qu’elle sera prête.',
      generating:
        'Un audio est en cours de génération. Vous pourrez quitter cette page ' +
        'une fois qu’il sera prêt.',
      answering:
        'L’assistant est en train de répondre. Attendez la fin, ou appuyez sur ' +
        'Arrêter avant de quitter cette page.',
    },
  },

  setup: {
    title: 'Préparer Clone Studio',
    sections: {
      hearing: {title: 'Reconnaissance vocale'},
      speaking: {title: 'Synthèse vocale'},
      recognition: {title: 'Reconnaissance de votre voix'},
      tools: {title: 'Outils audio'},
    },
    audio: 'Audio',
    video: 'Vidéo',
    comingSoon: 'Bientôt disponible',
    optional: 'Facultatif',
    stepNames: {
      'voice-model': 'Modèle vocal',
      'whisper-model': 'Modèle de reconnaissance vocale Whisper',
      'speaker-model': 'Modèle de reconnaissance du locuteur',
      'diarizer-model': 'Modèle de séparation des locuteurs',
    },
    totalTitle: 'Total à télécharger',
    status: {
      pending: 'En attente',
      running: 'En cours',
      done: 'Prêt',
      error: 'Échec',
    },
    alreadyInstalled: 'Déjà installé',
    forceDownload: 'Retélécharger les modèles',
    forceDownloadTitle: 'Ignorer les modèles déjà téléchargés sur cet ordinateur et les télécharger à nouveau depuis Internet',
    start: 'Télécharger et installer',
    cancel: 'Annuler',
    cancelling: 'Annulation…',
    cancelled:
      'Installation annulée. Les téléchargements reprendront là où ils se ' +
      'sont arrêtés.',
    retry: 'Réessayer',
    retryHint: 'Les téléchargements reprennent là où ils se sont arrêtés.',
    allDone: 'Tout est installé.',
    continue: 'Continuer',
    bytes: (done, total) => `${done} sur ${total}`,
    licence: (spdx) => `Licence ${spdx}`,
    licenceTitle: 'Ouvrir la page de la licence dans votre navigateur',
    codeLicence: (spdx) => `Code : ${spdx}`,
    speakerLater: 'Facultatif : tout le reste fonctionne sans. Vous pourrez l’installer plus tard depuis Modèles.',
    diarizerWhat: 'sépare les voix qui se chevauchent',
    diarizerLater: 'Facultatif : tout le reste fonctionne sans. L’isolation des voix le proposera de nouveau au besoin.',
    installInstead: (name, size) => `Installer ${name} à la place (${size})`,
    fallbackHint: (model, other) =>
      `${model} n’a pas pu être installé sur cet ordinateur. Vous pouvez installer ${other} à la place : il a des voix toutes prêtes, et ${model} pourra être ajouté plus tard depuis Modèles.`,
    /** The speech-to-text choice (a machine with none installed). */
    sttHint: 'Transcrit ce que vous dites. Les trois modèles proposés sont ceux retenus pour votre langue ; vous pourrez en choisir un autre plus tard dans Modèles.',
    sttOthers: 'Autres',
    sttOthersLabel: 'Un autre modèle de reconnaissance vocale',
    voiceOthersLabel: 'Un autre modèle de synthèse vocale',
    noCloning: 'sans clonage de voix',
    noCloningTitle: 'Ce modèle parle uniquement avec ses voix toutes prêtes : il ne peut pas cloner une voix.',
    runsOnGpu: (backend) => `GPU (${backend})`,
    runsOnGpuTitle: 'Fonctionne sur la carte graphique de cet ordinateur.',
    runsOnCpu: 'processeur uniquement',
    runsOnCpuTitle: 'Sur cet ordinateur, il fonctionne sur le processeur, sans la carte graphique : plus lent.',
    noRuntime: 'indisponible sur cet ordinateur',
    noRuntimeTitle: 'Rien ne fait encore fonctionner ce modèle sur ce système.',
    runtimeUntested: 'La variante de son moteur pour cet ordinateur n’a pas encore été essayée.',
    gpuMemoryShort: (need) => `Il faut environ ${need} de mémoire vidéo, plus que n'en a cette carte graphique.`,
    memoryNeed: (size) => `mémoire : environ ${size}`,
    sttMadeFor: (lang) => `Spécialisé en ${lang}`,
    sttGeneral: 'Généraliste et multilingue',
    sttOther: (lang) => `Sans ${lang}`,
    sttLanguages: (n) => `${n} langues`,
    sttAnyLanguage: 'Une centaine de langues',
    sttTooLarge: (need, available, total) => `Trop lourd pour cet ordinateur : il faut environ ${need}, ${available} disponibles (${total} au total).`,
    sttTooLargeTotal: (need, total) => `Trop lourd pour cet ordinateur : il faut environ ${need}, ${total} au total.`,
    sttTooLargeShort: 'Trop lourd pour cet ordinateur',
    sttCaution: {'may-answer': 'Peut répondre à ce qui a été dit au lieu de le transcrire (une question ou une commande courte) : peu adapté aux commandes vocales.'},
  },

  /** The install page's choice of the default voice (Kokoro's ready-made voices). */
  voiceChoice: {
    label: 'Voix par défaut',
    hint: 'L’assistant parle avec elle, et Générer la propose. Vous pourrez en changer à tout moment.',
    listen: 'Écouter',
    stop: 'Arrêter',
    preparing: 'Préparation…',
    listenLabel: (name: string) => `Écouter ${name}`,
    current: 'Voix actuelle',
    otherLanguages: 'Autres langues',
    gender: {female: 'Voix féminine', male: 'Voix masculine'} as Record<string, string>,
    noVoiceForLanguage: (language: string) => `Il n’y a pas encore de voix prête en ${language} : les voix anglaises sont proposées. Vous pourrez cloner une voix en ${language} plus tard.`,
    limited: 'Utilisable avec des limites : certains mots sont mal prononcés.',
    siwisCredit: 'Entraînée sur le corpus SIWIS (CC BY 4.0) : citez-le quand vous publiez un audio fait avec cette voix.',
    playFailed: (error: string) => `L’extrait n’a pas pu être joué. ${error}`,
    loadError: 'Les voix n’ont pas pu être listées.',
    saving: 'Enregistrement…',
    currentNamed: (name) => `Voix actuelle : ${name}`,
    languageLabel: 'Langue de la voix',
  },

  voiceCredits: {
    link: 'Crédits',
    title: 'Crédits des voix par défaut',
    lead: 'Chaque voix par défaut est calculée à partir d’un enregistrement public ; aucun enregistrement n’est livré avec l’application. Leurs licences demandent ces crédits.',
    source: 'Source',
  },

  /** The wizard's last page: use the assistant, and if so its language model. */
  assistantStep: {
    title: 'Utiliser l’assistant ?',
    /** Said by the assistant's voice on the page, and written under its animation. */
    intro: 'Pour le moment je n’ai pas d’intelligence et si vous le souhaitez vous pouvez me brancher à un modèle d’intelligence pour que je devienne votre assistant.',
    lead: 'L’assistant est un assistant vocal : il répond à voix haute et peut piloter l’application pour vous (voix, génération, réglages). Il lui faut un modèle de langage : un agent en ligne de commande comme Claude Code ou Codex avec votre abonnement, une clé d’API, ou un modèle sur cet ordinateur.',
    label: 'Utiliser l’assistant',
    yes: 'Oui',
    yesHint: 'Choisissez son modèle de langage maintenant.',
    no: 'Non',
    noHint: 'Voix, Générer et Modèles fonctionnent sans lui. Ouvrez Assistant quand vous voudrez le configurer.',
    finish: 'Terminer',
    waiting: 'Choisissez un modèle de langage ci-dessus, ou répondez « Non ».',
    nameLabel: 'Comment voulez-vous appeler l’assistant ?',
    nameHint: 'Vous direz ce nom pour lui parler, le mettre en veille et le réveiller.',
    /** The name offered for the assistant, by its voice's gender (a name typed by the user wins). */
    defaultName: {female: 'Emma', male: 'Ted'},
    introPreparing: 'Préparation de la voix…',
    nameContinue: 'Continuer',
    nameInvalid: 'Un nom compte de 1 à 24 lettres (espaces, traits d’union et apostrophes à l’intérieur).',
  },

  audio: {
    systemVolume: 'Volume de sortie du système',
    title: 'Vérifiez votre micro et vos haut-parleurs',
    lead:
      'Choisissez les appareils à utiliser, puis parlez normalement. La barre ' +
      'doit bien monter dans le vert sans atteindre le rouge.',
    input: 'Micro',
    output: 'Haut-parleurs ou casque',
    systemDefault: 'Appareil par défaut du système',
    systemDefaultNamed: (name) => `Appareil par défaut (${name})`,
    testSound: 'Écouter un son de test',
    testSoundPlaying: 'Lecture…',
    meterLabel: 'Niveau du micro',
    clip: 'Saturé',
    devicesError: 'Impossible d’obtenir la liste des appareils audio.',
    monitorError: 'Impossible d’ouvrir le micro.',
    continue: 'Continuer',
    settingsTitle: 'Réglages audio',
    fallbackInput: (chosen: string, using: string) => `${chosen} n’est pas disponible : écoute avec ${using} en attendant.`,
    fallbackOutput: (chosen: string, using: string) => `${chosen} n’est pas disponible : lecture sur ${using} en attendant.`,
    fallbackHint: 'Indisponible : l’appareil par défaut est utilisé',
    fallbackRetry: 'Réessayer',
    chosenInput: 'Le micro choisi',
    chosenOutput: 'La sortie choisie',
  },

  stages: {
    'starting-engine': 'Démarrage du moteur vocal',
    'loading-model': 'Chargement du modèle de voix',
    transcribing: 'Transcription de l’enregistrement',
    cloning: 'Création du profil vocal',
    generating: 'Génération de la parole',
  },

  voices: {
    title: 'Voix',
    voiceHint: 'Dites : « clone ma voix » ou « clone la voix de ce vocal ».',
    lead:
      'Chaque voix est clonée à partir d’un court enregistrement. Créez-en ' +
      'autant que vous voulez, puis choisissez-en une au moment de générer.',
    newVoice: 'Nouvelle voix',
    listLabel: 'Vos voix',
    meta: (language, date) => `${language} · créée le ${date}`,
    modelTitle: 'Modèle de voix',
    /** The tag of the assistant's voice, listed first. */
    assistantVoice: 'Voix de l’assistant',
    sectionCount: (n: number) => `${n} modèles`,
    renameSection: 'Renommer toutes les voix de ce nom',
    renameSectionLead: (models: string) => `Toutes les voix de ce nom sont renommées : ${models}.`,
    conflictTitle: (name: string) => `« ${name} » existe déjà`,
    conflictLead: (name: string) =>
      `Une voix nommée « ${name} » existe déjà avec les modèles ci-dessous. La nouvelle voix peut la remplacer, ou les deux peuvent être gardées sous un autre nom.`,
    conflictLine: (model: string, language: string) => `${model} · ${language}`,
    conflictAssistant: 'C’est la voix avec laquelle l’assistant parle : il parlera avec la nouvelle.',
    conflictJoins: (models: string, name: string) => `Cela ajoute ${models} à « ${name} ».`,
    conflictCheck:
      'Je veux la remplacer : son enregistrement et son profil sont remplacés par les nouveaux ; ses réglages et l’audio généré restent.',
    conflictOverwrite: 'Écraser',
    conflictKeepBoth: 'Garder les deux (choisir un autre nom)',
    conflictAnotherName: 'Choisissez un autre nom pour la nouvelle voix.',
    makeAgainReplaces: (models: string) =>
      `Ce nom existe déjà avec ${models} : la refaire remplace cette voix.`,
    rename: 'Renommer',
    renameTitle: 'Renommer la voix',
    delete: 'Supprimer',
    deleteTitle: (name) => `Supprimer « ${name} » ?`,
    deleteBody:
      'Une voix supprimée ne peut pas être recréée à l’identique, même à ' +
      'partir d’un nouvel enregistrement de la même personne. Les audios déjà ' +
      'générés avec elle sont conservés.',
    deleteConfirm: 'Supprimer la voix',
    makeAgain: 'Refaire avec d’autres modèles',
    makeAgainTitle: (name) => `Refaire « ${name} »`,
    makeAgainLead: 'À partir de l’enregistrement gardé avec cette voix, une nouvelle voix est créée avec chaque modèle coché. Cette voix reste telle quelle.',
    makeAgainNone: 'Aucun autre modèle installé ne peut créer cette voix.',
    makeAgainTranscript: 'Texte de l’enregistrement (vérifiez-le)',
    makeAgainConsent: 'J’ai l’accord de la personne dont c’est la voix.',
    makeAgainGo: (n) => (n === 1 ? 'Créer la voix' : `Créer ${n} voix`),
    madeIn: (name, model, secs) => `${name} · ${model} · créée en ${secs} s`,
    notMade: (model, error) => `${model} : voix non créée. ${error}`,
    deleteOriginal: 'Supprimer l’enregistrement d’origine',
    deleteAssistantVoice: 'C’est la voix de l’assistant : choisissez-lui une autre voix avant de supprimer celle-ci.',
    deleteOriginalTitle: (name) => `Supprimer l’enregistrement de « ${name} » ?`,
    deleteOriginalBody: 'La voix et son profil restent, mais elle ne pourra plus être refaite avec d’autres modèles.',
    deleteOriginalConfirm: 'Supprimer l’enregistrement',
    originalKept: (secs) => `Enregistrement d’origine gardé (${secs})`,
    originalDropped: 'Enregistrement d’origine non gardé : elle ne peut pas être refaite avec d’autres modèles.',
    cloneTime: (secs) => `créée en ${secs} s`,
    emptyTitle: 'Aucune voix pour l’instant',
    emptyBody:
      'Parlez une dizaine de secondes et Clone Studio apprend la voix. Vous ' +
      'pouvez en créer plusieurs, dans différentes langues, et choisir ' +
      'laquelle utiliser à chaque génération.',
    emptyAction: 'Créer une voix',
    sourceVideo: (video, start, end) => `Tirée de « ${video} », de ${start} à ${end}`,
    sourceFile: (file, start, end) => `Tirée de « ${file} », de ${start} à ${end}`,
    sourceCleaned: 'nettoyée',
    sourceDesigned: (label) => `Voix toute prête : ${label} · synthétique`,
    sourceDefault: (licence) => `Voix par défaut fournie avec l’application · ${licence}`,
    creditsEntry: 'Crédits des voix par défaut',
    editFileMissingTitle: 'Le fichier est introuvable',
    editFileMissing: (file, path) =>
      `« ${file} » n’est plus dans ${path} : il a peut-être été déplacé, ` +
      'renommé ou supprimé, ou se trouve sur un disque non connecté. Choisissez ' +
      'de nouveau le fichier pour modifier l’extrait ; les temps sont conservés.',
    editFileChoose: 'Choisir de nouveau le fichier',
    tuningTitle: 'Réglages de la voix',
    tuningReset: 'Réinitialiser',
    tuningNatural: 'rythme naturel',
    editExcerpt: 'Modifier l’extrait',
    editExcerptUnavailableTitle: 'Impossible de modifier l’extrait',
    editExcerptUnavailable: (model) =>
      `Cette voix parle avec ${model}, qui n’est pas installé. Installez-le ` +
      'depuis « Nouvelle voix », puis modifiez l’extrait.',
    loadError: 'Impossible de charger les voix.',
  },

  voiceName: {
    label: 'Nom',
    hint: '80 caractères au maximum.',
    required: 'Donnez un nom à la voix.',
    defaultName: (n) => `Voix ${n}`,
  },

  newVoice: {
    cancel: 'Annuler',
    discardTitle: 'Abandonner cette nouvelle voix ?',
    discardBody: 'L’enregistrement que vous avez fait sera perdu.',
    discardBodyVideo: 'La sélection que vous avez importée sera perdue.',
    discardConfirm: 'Abandonner',
    keepGoing: 'Continuer',
    stepOf: (n, total) => `Nouvelle voix · étape ${n} sur ${total}`,

    detailsTitle: 'Nommez la voix, choisissez sa langue et son modèle',
    detailsLead:
      'Le nom ne sert qu’à vous, pour retrouver la voix plus tard. Vous ' +
      'pourrez le changer à tout moment.',
    languageLabel: 'Dans quelle langue parle cette voix ?',
    languageHint:
      'Ce choix détermine le texte à lire et la langue utilisée pour ' +
      'reconnaître la parole.',
    languageChangeWarning:
      'Changer de langue supprime la prise que vous avez enregistrée.',

    modelCurrent: 'Modèle actuel',
    modelNoClone: 'Ne clone pas : propose seulement des voix toutes prêtes',
    modelNeedsToken: 'Le clonage demande un jeton Hugging Face',
    modelNeedsTerms: 'Hugging Face a refusé le jeton pour ses fichiers de clonage : acceptez les conditions sur sa page',
    modelEnterToken: 'Saisir le jeton',
    modelInstallCloning: (s: string) => `Installer le clonage (${s})`,
    modelLabel: 'Quel modèle doit créer la voix ?',
    modelHint:
      'Chaque modèle coché crée sa propre voix à partir du même enregistrement. Une voix reste liée à son modèle : elle ne pourra pas passer à un autre plus tard.',
    modelPickOne: 'Cochez au moins un modèle.',
    modelDescriptions: {
      omnivoice: 'A besoin du texte de l’enregistrement, lu ou vérifié par vous.',
      'zonos3-mini': 'Pas besoin de transcription : l’enregistrement suffit.',
    },
    modelNonCommercial: 'Usage non commercial uniquement',
    modelNotInstalled: 'Non installé',
    modelDownload: (size) => `Télécharger (${size})`,
    modelDownloading: (model) => `Téléchargement de ${model}`,
    modelPreparing: 'Préparation du téléchargement…',
    modelCancelling: 'Annulation…',
    modelDownloadError: 'Le téléchargement a échoué.',
    modelLanguageUnsupported: (language) =>
      `Ne parle pas ${language.toLocaleLowerCase('fr')}.`,
    modelNoneUsable:
      'Aucun modèle installé ne parle cette langue. Téléchargez-en un ' +
      'ci-dessus pour continuer.',

    recordTitle: 'Enregistrez la voix',
    modeLabel: 'Comment voulez-vous enregistrer ?',
    modeScript: 'Lire le texte proposé',
    modeScriptHint: 'Un court texte écrit pour faire ressortir votre accent.',
    modeFree: 'Parler librement',
    modeFreeHint:
      'Dites ce que vous voulez, la reconnaissance vocale le retranscrit.',
    modeFreeHintNoText: 'Dites ce que vous voulez, comme vous parlez d’habitude.',
    modeVideo: 'Depuis un lien vidéo ou audio',
    modeVideoHint: 'Choisissez un moment où la personne parle. Pas besoin de micro.',
    modeFile: 'Depuis un fichier audio',
    modeFileHint: 'Un enregistrement, un message vocal ou une vidéo sur cet ordinateur.',
    modeDesigned: 'Choisir une voix toute prête',
    modeDesignedHint: 'Une voix synthétique, sans enregistrement : elle n’imite personne.',
    modeDesignedOff: 'Nécessite OmniVoice, qui n’est pas installé.',
    linkWayTitle: 'Que faire de ce lien ?',
    linkWayIsolate: 'Isoler les voix et en choisir une',
    linkWayIsolateHint: 'L’assistant sépare les voix (musique, plusieurs personnes), puis vous choisissez celle à cloner.',
    linkWayRange: 'Choisir un extrait (début et fin)',
    linkWayRangeHint: 'Vous indiquez le moment où la personne parle seule, de 3 à 20 secondes.',
    isolateError: 'L’isolement d’une voix n’a pas pu démarrer.',
    galleryTitle: 'Choisissez une voix toute prête',
    galleryLead:
      'Des voix décrites à OmniVoice plutôt qu’enregistrées. Écoutez-en quelques-unes, puis ajoutez celle qui vous plaît.',
    gallerySynthetic:
      'Ces voix sont synthétiques : elles n’imitent personne, il n’y a donc pas de consentement à donner.',
    galleryLicence: 'Les poids d’OmniVoice sont sous licence CC-BY-NC : usage non commercial uniquement.',
    galleryUnchecked: (language) =>
      `OmniVoice a appris à décrire des voix en anglais et en chinois. En ${language.toLowerCase()}, ces voix n’ont pas été vérifiées et peuvent être instables : écoutez avant d’en ajouter une.`,
    galleryOmnivoiceOnly: (model) =>
      `Les voix toutes prêtes sont des voix OmniVoice : ${model}, choisi plus tôt, ne sert pas pour celle-ci.`,
    galleryNeedsOmnivoice:
      'Les voix toutes prêtes ont besoin d’OmniVoice, qui n’est pas installé. Installez-le depuis Modèles.',
    galleryListen: 'Écouter',
    galleryPreparing: 'Préparation…',
    galleryFirstTime: 'La première écoute de chaque voix prend une dizaine de secondes.',
    gallerySynthTag: 'Synthétique',
    galleryPickFirst: 'Écoutez une voix pour la choisir.',
    galleryAdd: 'Ajouter à mes voix',
    galleryAdding: 'Ajout de la voix…',
    designLabel: (s) =>
      [
        s.gender === 'female' ? 'Femme' : 'Homme',
        s.age &&
          {
            child: 'enfant',
            teenager: s.gender === 'female' ? 'adolescente' : 'adolescent',
            'young-adult': 'jeune adulte',
            'middle-aged': 'd’âge moyen',
            elderly: s.gender === 'female' ? 'âgée' : 'âgé',
          }[s.age],
        s.pitch &&
          {'very-low': 'voix très grave', low: 'voix grave', moderate: 'voix médium', high: 'voix aiguë', 'very-high': 'voix très aiguë'}[s.pitch],
      ]
        .filter(Boolean)
        .join(' · '),
    modeChangeTitle: 'Changer de mode d’enregistrement ?',
    modeChangeBody: 'La prise que vous avez enregistrée sera supprimée.',
    modeChangeConfirm: 'Supprimer et changer',
    scriptLead:
      'Installez-vous dans une pièce calme et lisez à votre rythme ' +
      'habituel, comme vous parlez d’ordinaire. Dites les nombres à votre ' +
      'façon. Lisez le texte en entier : les 10 premières secondes environ ' +
      'servent à la voix.',
    scriptLabel: 'Texte à lire',
    freeLead: (language) =>
      `Parlez naturellement en ${language.toLocaleLowerCase('fr')} pendant 10 ` +
      'à 15 secondes, dans une pièce calme, comme si vous vous adressiez à ' +
      'quelqu’un que vous connaissez.',
    freeIdeasTitle: 'Vous ne savez pas quoi dire ? Par exemple :',
    freeIdeas: [
      'décrivez la pièce où vous êtes, ou la vue depuis votre fenêtre ;',
      'racontez votre dernier week-end.',
    ],
    consent:
      'C’est ma propre voix, ou j’ai l’autorisation de la personne qui parle ' +
      'pour la cloner.',
    consentNeeded: 'Cochez la case ci-dessus pour commencer l’enregistrement.',
    record: 'Enregistrer',
    stop: 'Arrêter',
    starting: 'Démarrage…',
    recordAgain: 'Recommencer',
    listen: 'Écouter',
    stopListening: 'Arrêter',
    elapsed: (elapsed, max) => `${elapsed} / ${max}`,
    recordingStatus: 'Enregistrement en cours',
    takeLength: (d) => `Votre prise : ${d}`,
    trimmed: 'Les silences du début et de la fin ont été supprimés.',
    cutNote: (kept) =>
      `Seules les ${kept} du début sont gardées pour la voix : c’est ` +
      'suffisant, et la génération reste rapide.',
    takeGood: 'La prise semble exploitable. Écoutez-la, puis continuez.',
    warnShort: (duration) =>
      `Cette prise ne dure que ${duration}. Au moins 8 secondes de parole ` +
      'donnent une voix bien plus fidèle.',
    tooShort:
      'Trop court pour cloner la voix : il faut au moins 3 secondes de parole. Recommencez.',
    warnCapped:
      'L’enregistrement s’est arrêté à la limite de 30 secondes : ' +
      'la fin est peut-être coupée. Essayez d’être un peu plus bref.',
    warnQuiet:
      'Le niveau était très faible. Rapprochez-vous du micro ou montez son ' +
      'volume d’entrée, puis recommencez.',
    warnClipped:
      'Le niveau a atteint le maximum et le son a saturé. Éloignez-vous un ' +
      'peu ou baissez le volume d’entrée, puis recommencez.',
    createVoice: 'Créer la voix',

    videoTitle: 'Prenez la voix dans une vidéo',
    videoLead: 'Collez le lien d’une page vidéo ou audio (YouTube ou un autre site), trouvez un moment où la personne parle seule, et sélectionnez-le.',
    linkLabel: 'Lien vidéo ou audio',
    linkPaste: 'Coller',
    linkPlaceholder: 'https://…',
    linkHint: 'Un lien YouTube, ou celui d’une page publique contenant une vidéo ou un audio. Un temps de début dans le lien (t=) devient le début de la sélection.',
    linkErrors: {
      empty: 'Collez le lien d’une vidéo ou d’un audio.',
      'not-https': 'Le lien doit commencer par https://.',
      malformed: 'Ce n’est pas un lien valide.',
      local: 'Ce lien mène à cet ordinateur ou au réseau local.',
      'no-video':
        'Ce lien ne mène pas à une vidéo précise. Ouvrez la vidéo et ' +
        'copiez son lien.',
      'bad-id':
        'L’identifiant de vidéo de ce lien n’est pas valide. Copiez à ' +
        'nouveau le lien.',
    },
    noPlayerForLink: 'Pas d’aperçu pour ce site : regardez ou écoutez dans votre navigateur pour trouver le moment, puis tapez le début et la fin ci-dessous.',
    playerTitle: 'Lecteur vidéo YouTube',
    playerLoading: 'Chargement du lecteur…',
    previewUnavailable: 'L’aperçu n’est pas disponible pour cette vidéo',
    previewReasons: {
      offline:
        'Vous semblez hors ligne. Connectez-vous à Internet pour regarder ' +
        'et importer la vidéo.',
      embed:
        'YouTube refuse de lire cette vidéo dans Clone Studio : son ' +
        'propriétaire ne l’autorise peut-être pas, ou elle est privée ou ' +
        'supprimée. Regardez-la dans votre navigateur pour trouver le ' +
        'moment, puis saisissez le début et la fin ci-dessous.',
      'not-found':
        'YouTube indique que cette vidéo n’est pas disponible : elle est ' +
        'peut-être privée, supprimée ou soumise à des restrictions. ' +
        'Vérifiez le lien.',
      timeout:
        'Le lecteur YouTube ne s’est pas chargé. Regardez la vidéo dans ' +
        'votre navigateur pour trouver le moment, puis saisissez le début ' +
        'et la fin ci-dessous.',
      failed:
        'Le lecteur YouTube n’a pas pu être chargé. Regardez la vidéo dans ' +
        'votre navigateur pour trouver le moment, puis saisissez le début ' +
        'et la fin ci-dessous.',
    },
    playerErrorCode: (code) => `Erreur YouTube ${code}`,
    openInBrowser: 'Ouvrir dans le navigateur',
    openFailed: 'Le navigateur n’a pas pu être ouvert. Copiez plutôt ce lien :',
    reloadPlayer: 'Recharger le lecteur',
    rangeTitle: 'Sélection',
    rangeWhy:
      'Une dizaine de secondes d’une seule personne qui parle ' +
      'distinctement, sans musique ni autres voix, suffit au clone ; ' +
      'au-delà, le reste est coupé.',
    rangeStart: 'Début',
    rangeEnd: 'Fin',
    setStartHere: 'Placer le début ici',
    setEndHere: 'Placer la fin ici',
    nudgeBack: (field, amount) => `${field} : ${amount} plus tôt`,
    nudgeForward: (field, amount) => `${field} : ${amount} plus tard`,
    timeInvalid: 'Saisissez un temps comme 1:05,3.',
    playerAt: (time) => `Lecteur à ${time}`,
    selectionLength: (length) => `Sélection : ${length}`,
    preview: 'Lire la sélection',
    stopPreview: 'Arrêter la lecture',
    rangeErrors: {
      endBeforeStart: 'La fin doit venir après le début.',
      tooShort: (min) => `Trop court : sélectionnez au moins ${min}.`,
      tooLong: (max) => `Trop long : sélectionnez au plus ${max}.`,
      pastEnd: (length) => `La fin dépasse la fin de la vidéo (${length}).`,
    },
    consentVideo:
      'C’est ma propre voix, ou la personne qui parle dans cette vidéo m’a ' +
      'donné l’autorisation de cloner sa voix.',
    consentVideoRule:
      'Il est interdit de cloner la voix de quelqu’un sans son ' +
      'autorisation.',
    consentNeededVideo: 'Cochez la case ci-dessus pour utiliser la sélection.',
    useSelection: 'Utiliser cette sélection',
    backToTake: 'Garder la sélection actuelle',
    importStages: {
      preparing: 'Préparation',
      downloading: 'Téléchargement de l’audio',
      extracting: 'Extraction de la sélection',
    },
    importBytes: (done, total) => `${done} sur ${total}`,
    importCancel: 'Annuler',
    importCancelling: 'Annulation…',
    importError: 'L’audio n’a pas pu être importé.',
    videoTakeFrom: (start, end) => `Extrait de la vidéo, de ${start} à ${end}`,
    videoTakeWarning:
      'De la musique, du bruit ou plusieurs voix dans la sélection donnent ' +
      'un mauvais clone, et Clone Studio ne peut pas les détecter. ' +
      'Écoutez-la : si vous entendez autre chose qu’une seule personne qui ' +
      'parle, choisissez un autre moment.',
    videoTooShort:
      'Trop court pour cloner la voix : il faut au moins 3 secondes de ' +
      'parole. Choisissez un moment plus long.',
    chooseAnotherMoment: 'Choisir un autre moment',
    fileTitle: 'Prendre la voix dans un fichier',
    fileLead:
      'Choisissez un enregistrement où la personne parle seule : un message ' +
      'vocal, une interview, une vidéo. Puis sélectionnez-en 3 à 20 secondes. ' +
      'Le fichier reste où il est ; Clone Studio ne fait que le lire.',
    pickFile: 'Choisir un fichier…',
    pickAnotherFile: 'Choisir un autre fichier',
    dropHint: 'ou déposez-le ici',
    dropActive: 'Déposez le fichier pour l’utiliser',
    dropOne: 'Déposez un seul fichier à la fois.',
    fileDialogTitle: 'Choisir un fichier audio ou vidéo',
    fileFilter: 'Fichiers audio et vidéo',
    fileFormats:
      'MP3, M4A, WAV, FLAC, OGG, Opus (WhatsApp, Telegram), AIFF, CAF, et le ' +
      'son des vidéos MP4, MOV, MKV et WebM.',
    fileReading: 'Lecture du fichier…',
    fileError: 'Ce fichier ne peut pas être utilisé.',
    fileFacts: (duration, rate, channels, codec) => `${duration} · ${codec} · ${rate} · ${channels}`,
    fileRate: (khz) => `${khz} kHz`,
    fileChannels: (n) => (n === 1 ? 'mono' : n === 2 ? 'stéréo' : `${n} canaux`),
    fileIsVideo: 'Une vidéo : seul son son est utilisé.',
    fileTooShort:
      'Ce fichier est trop court pour cloner la voix : il faut au moins ' +
      '3 secondes de parole. Choisissez un enregistrement plus long.',
    fileChangedSince:
      'Ce fichier a changé depuis la création de la voix : les temps ' +
      'ci-dessous ne tombent peut-être plus sur les mêmes mots. Écoutez avant ' +
      'de les utiliser.',
    fileTakeFrom: (name, start, end) => `Extrait de « ${name} », de ${start} à ${end}`,
    listenSelection: 'Écouter la sélection',
    stopListenSelection: 'Arrêter',
    rangeWhyFile:
      'Dix secondes d’une seule personne qui parle clairement suffisent au ' +
      'clone ; au-delà, c’est coupé.',
    pastEndFile: (length) => `La fin dépasse la fin du fichier (${length}).`,
    consentFile:
      'C’est ma propre voix, ou la personne qui parle dans cet enregistrement ' +
      'm’a donné l’autorisation de cloner sa voix.',
    chooseAnotherRange: 'Choisir une autre sélection',
    fileTakeWarning:
      'De la musique, du bruit ou plusieurs voix dans la sélection donnent ' +
      'un mauvais clone. Écoutez-la : si vous entendez autre chose qu’une ' +
      'seule personne qui parle, choisissez une autre sélection ou nettoyez ' +
      'l’audio.',

    cleanLabel: 'Nettoyer l’audio : retirer la musique de fond et le bruit',
    cleanHint:
      'Vous entendrez les deux versions et choisirez. Le nettoyage peut rendre ' +
      'une voix fine ou métallique.',
    cleanUnavailable: 'Aucun modèle de nettoyage n’est encore installé.',
    cleanLabelNoise: 'Nettoyer l’audio : réduire le bruit de fond',
    cleanHintNoise:
      'Réduit les bruits continus (souffle, ronflement, pièce, circulation) ' +
      'et la musique restée discrète sous la voix ; ne retire ni une musique ' +
      'forte ni une seconde voix. Vous entendrez les deux versions et ' +
      'choisirez. Le nettoyage peut rendre une voix mince ou métallique.',
    cleanNeedsDownload: (name: string, size: string) =>
      `Cocher cette case télécharge ${name} une fois (${size}). Il réduit le ` +
      'bruit de fond, pas une musique forte ni une seconde voix.',
    cleaning: 'Nettoyage de l’audio…',
    cleanError: 'L’audio n’a pas pu être nettoyé.',
    cleanKeptOriginal: 'L’audio d’origine est conservé.',
    cleanTake: 'Nettoyer cette prise',
    choiceTitle: 'Quelle version faut-il cloner ?',
    choiceLead:
      'Écoutez les deux. Gardez la version nettoyée si la voix ressemble ' +
      'toujours à la personne ; gardez l’originale si le nettoyage l’a abîmée.',
    versionCleaned: 'Nettoyée',
    versionCleanedDetail: (by, secs) => `· ${by}, en ${secs}`,
    versionOriginal: 'Originale',
    versionOriginalDetail: '· telle qu’importée',

    transcriptTitle: 'Vérifiez ce que vous avez dit',
    transcribing: 'Reconnaissance de ce que vous avez dit…',
    transcribingFirst:
      'La première fois, le chargement du modèle de reconnaissance vocale ' +
      'prend une dizaine de secondes.',
    transcribeError: 'La reconnaissance vocale a échoué.',
    transcriptLabel: 'Ce que vous avez dit',
    transcriptHint:
      'Le clone est meilleur quand ce texte correspond mot pour mot à ce que ' +
      'vous avez dit. Corrigez-le si nécessaire.',
    nothingRecognised: 'Aucune parole n’a été reconnue dans cette prise.',
    nothingRecognisedHint:
      'Recommencez en vous rapprochant un peu du micro, ou tapez vous-même ' +
      'ce que vous avez dit.',
    typeItMyself: 'Le taper moi-même',
    transcriptRequired: 'Tapez ce que vous avez dit pour continuer.',

    transcriptTitleVideo: 'Vérifiez ce qui est dit',
    transcribingVideo: 'Reconnaissance de ce qui est dit…',
    transcriptLabelVideo: 'Ce qui est dit dans la sélection',
    transcriptHintVideo:
      'Le clone est meilleur quand ce texte correspond mot pour mot à la ' +
      'sélection, y compris les mots coupés au début ou à la fin. ' +
      'Corrigez-le si nécessaire.',
    transcriptCutHint:
      'Seule la partie gardée pour la voix a été transcrite : n’ajoutez pas ' +
      'ce qui vient après.',
    nothingRecognisedHintVideo:
      'Choisissez un autre moment où la personne parle distinctement, ou ' +
      'tapez vous-même ce qui est dit.',
    transcriptRequiredVideo: 'Tapez ce qui est dit pour continuer.',
    listenReference: 'Écouter',
    stopReference: 'Arrêter',
    listenShortcutMac: '⌥P',
    listenShortcutOther: 'Alt+P',
    listenReferenceHint: (shortcut) =>
      `Fait entendre l’audio transcrit, celui qui sera cloné (${shortcut}, même pendant la saisie).`,
    referenceLength: (d) => `Audio : ${d}`,

    cloningTitle: 'Création de la voix',
    keepOriginal: 'Garder l’enregistrement d’origine',
    keepOriginalOn: 'Gardé avec la voix, sur cet ordinateur seulement : elle pourra être refaite plus tard avec d’autres modèles. Décochez et l’enregistrement est supprimé une fois les voix créées.',
    keepOriginalOff: 'L’enregistrement est supprimé une fois les voix créées : elles ne pourront pas être refaites avec d’autres modèles.',
    madeTitle: 'Voix créées',
    madeContinue: 'Continuer',
    cloningLead: (model) =>
      `${model} apprend la voix sur cet ordinateur. La première fois, le ` +
      'chargement du modèle peut prendre une à deux minutes.',
    cloningElapsed: (t) => `Temps écoulé : ${t}`,
    doneTitle: (name) => `« ${name} » est prête`,
    doneLead:
      'Dictez ou tapez ce que vous voulez, et Clone Studio le dira avec cette voix.',
    generateNow: 'Générer avec cette voix',
    backToVoices: 'Revenir aux voix',
    optionsSummary: (model: string, language: string) => `${model} · ${language}`,
    optionsToggle: 'Modèle et options',
    noisyDetected: (snr: string) => `Bruit de fond détecté (RSB ${snr} dB). Le nettoyage est recommandé avant le clonage.`,
    noisyCleanNow: 'Nettoyer le bruit de fond',
    testPlaying: 'Lecture d’une phrase de test…',
    testAgain: 'Réécouter le test',
    testStop: 'Arrêter le test',
    rangeTrackLabel: 'Frise de sélection audio',
    editStepOf: (n, total) => `Modifier l’extrait · étape ${n} sur ${total}`,
    editTitle: (name) => `Changer l’extrait de « ${name} »`,
    editIntro: (name, model) =>
      `Changez le lien ou les temps, puis utilisez la sélection. ${model} ` +
      `clone à nouveau « ${name} » à partir du nouvel extrait ; son nom, sa ` +
      'langue et son modèle ne changent pas, et tant que cela n’a pas réussi, ' +
      'la voix reste telle quelle.',
    editIntroFile: (name, model) =>
      `Changez les temps, ou choisissez de nouveau le fichier, puis utilisez la ` +
      `sélection. ${model} clone de nouveau « ${name} » à partir du nouvel ` +
      'extrait ; son nom, sa langue et son modèle ne changent pas, et tant que ' +
      'cela n’a pas réussi, la voix reste telle quelle.',
    editModelMissing: (model) =>
      `${model} n’est pas installé : cette voix ne peut pas être clonée à ` +
      'nouveau. Installez-le d’abord depuis « Nouvelle voix ».',
    updateVoice: 'Mettre à jour la voix',
    recloningTitle: 'Mise à jour de la voix',
    recloningLead: (model) =>
      `${model} apprend à nouveau la voix à partir du nouvel extrait. Tant ` +
      'que ce n’est pas terminé, la voix reste telle qu’elle était.',
    editDoneTitle: (name) => `« ${name} » est à jour`,
    editDoneLead:
      'Désormais, elle parle comme dans le nouvel extrait. Les audios déjà ' +
      'générés ne changent pas.',
    editDiscardTitle: 'Arrêter de modifier l’extrait ?',
    editDiscardBody:
      'La voix reste telle qu’elle était. La sélection importée sera perdue.',
    retry: 'Réessayer',
  },

  generate: {
    generatedIn: (secs) => `générée en ${secs} s`,
    title: 'Générer',
    voiceLabel: 'Voix',
    voiceOption: (name, language, model) => `${name} · ${language} · ${model}`,
    noVoiceTitle: 'Créez d’abord une voix',
    noVoiceBody:
      'Pour générer un audio, il faut une voix clonée. Un enregistrement ' +
      'd’une dizaine de secondes suffit.',
    noVoiceAction: 'Aller aux voix',
    modelMissing: (model) =>
      `Cette voix a besoin de ${model}, qui n’est pas installé. Choisissez ` +
      `une autre voix, ou téléchargez ${model} en créant une nouvelle voix.`,
    textLabel: 'Que doit dire la voix ?',
    textPlaceholder: 'Tapez ici, ou cliquez sur le micro et parlez.',
    dictate: 'Dicter',
    dictateHint:
      'Cliquez pour commencer, cliquez de nouveau pour arrêter. ' +
      'Ou maintenez enfoncé pendant que vous parlez.',
    dictateStop: 'Arrêter la dictée',
    clearText: 'Effacer le texte',
    undoClear: 'Rétablir le texte précédent',
    dictating: (t) => `À l’écoute… ${t}`,
    transcribing: 'Transcription…',
    nothingHeard: 'Aucune parole détectée. Vérifiez le micro dans les réglages audio.',
    generate: 'Générer',
    generateShortcut: '⌘/Ctrl + Entrée',
    generateShortcutOther: 'Ctrl + Entrée',
    generating: 'Génération…',
    emptyText: 'Tapez ou dictez d’abord un texte.',
    play: 'Lire',
    stop: 'Arrêter',
    export: 'Exporter en WAV',
    exported: (path) => `Enregistré dans ${path}`,
    generatedTitle: 'Audios générés',
    generatedEmpty: 'Chaque audio généré s’ajoute ici.',
    reuse: 'Reprendre ce texte',
    delete: 'Supprimer',
    exportDialogTitle: 'Exporter l’audio',
    exportFilter: 'Audio WAV',
  },

  models: {
    title: 'Modèles',
    lead:
      'Choisissez les modèles qu’utilise Clone Studio, et essayez-les sur votre ' +
      'propre voix pour trouver le compromis entre fidélité et rapidité qui vous ' +
      'convient.',

    sttTitle: 'Reconnaissance vocale',
    sttLead:
      'Elle transcrit vos dictées et les prises où vous parlez librement. Un ' +
      'seul modèle est actif à la fois.',
    installedTitle: 'Installés',
    variant: 'Variante',
    availableTitle: (n) => `Disponibles à l’installation (${n})`,
    inUse: 'Actif',
    use: 'Utiliser',
    remove: 'Supprimer',
    removeTitle: (name) => `Supprimer ${name} ?`,
    removeBody: (size) =>
      `Son fichier (${size}) est effacé de cet ordinateur. Vous pourrez le ` +
      'réinstaller à tout moment.',
    removeActiveReason: 'Actif : choisissez un autre modèle avant de supprimer celui-ci.',
    removeOnlyReason: 'Seul modèle installé : la reconnaissance vocale en a besoin.',
    sizeClass: (size) => `taille ${size}`,
    fullPrecision: 'pleine précision',
    multilingual: 'multilingue',
    languagesOnly: (languages) => `${languages} uniquement`,
    license: (id) => `licence ${id}`,
    languagesCount: (n) => `${n} langues`,
    detectsLanguage:
      'détecte lui-même la langue, un clip très court peut ressortir dans une autre langue',
    listError: 'Impossible de charger les modèles de reconnaissance vocale.',
    actionError: 'La modification n’a pas pu être faite.',
    timing: (secs, model, load) =>
      load === null
        ? `Transcrit en ${secs} par ${model}`
        : `Transcrit en ${secs} par ${model}, après l’avoir chargé en ${load}`,

    ttsTitle: 'Modèles de voix (synthèse vocale)',
    ttsLead:
      'Ils clonent une voix et parlent avec elle. Une voix garde le modèle avec ' +
      'lequel elle a été créée ; le modèle par défaut décide seulement de ce ' +
      'que propose « Nouvelle voix ».',
    defaultLabel: 'Par défaut pour les nouvelles voix',
    installed: 'Installé',
    commercialUse: 'Usage commercial autorisé',
    clonesTag: 'Clone une voix',
    otherLanguages: (n: number) => 'Autres langues (' + n + ')',
    licenceUnknown: 'licence non précisée',
    languagesInstalled: (list: string) => 'Langues installées : ' + list,
    addLanguage: 'Ajouter une langue…',
    addLanguageInstall: 'Installer',
    installedWithoutCloning: 'Installé sans le clonage',
    installedWithoutCloningToken: 'Installé sans le clonage : le clonage demande un jeton Hugging Face',
    installedWithoutCloningTerms: 'Installé sans le clonage : Hugging Face a refusé le jeton (acceptez les conditions sur la page du modèle)',
    gatePage: 'Page du modèle',
    candidatesTitle: 'Modèle de voix',
    candidatesHelp: 'ZONOS3-Mini est le choix par défaut. Pocket TTS est plus léger ; son clonage de voix demande un jeton Hugging Face gratuit (pas ses voix toutes prêtes).',
    perLanguage: (size: string) => '' + size + ' pour votre langue',
    needsTokenToClone: 'clonage : jeton Hugging Face',
    presetsTag: (n: number) => `${n} voix prêtes à l’emploi`,
    noCloneTag: 'Ne clone pas',
    designsTag: 'Crée des voix à partir d’une description',
    designStatedTag: 'Création de voix par description : annoncée en amont, non essayée, absente de l’app',
    userEntryTag: 'Votre fiche',
    userEntriesInvalidTitle: 'Fiches du catalogue non utilisées',
    userEntriesInvalidLead: 'Fiches de votre dossier de catalogue que l’app n’a pas pu accepter, avec la raison. Corrigez ou supprimez le dossier, puis redémarrez l’app.',
    userEntryInvalidTag: 'Non utilisée',
    installedIn: (path: string) => `Installé dans ${path}`,
    envIn: (path: string) => `Environnement Python : ${path}`,
    reveal: 'Afficher dans le dossier',
    removeModelTitle: (name: string) => `Supprimer ${name} ?`,
    removeModelBody: (size: string, voices: number) =>
      `Ses fichiers et son propre environnement Python (${size}) sont effacés ` +
      'de cet ordinateur.' +
      (voices > 0
        ? ` ${voices} de vos voix l’utilisent : elles restent, mais ne pourront plus parler tant qu’il n’est pas réinstallé.`
        : ''),
    removeAssistantReason: 'L’assistant parle avec l’une de ses voix : choisissez d’abord une autre voix pour l’assistant.',
    presetsTitle: 'Voix prêtes à l’emploi',
    listen: 'Écouter',
    addVoice: 'Ajouter à mes voix',
    added: 'Ajoutée',
    removalBanner: (name: string) => `L’assistant demande de supprimer ${name}`,
    keepIt: 'Le garder',
    entryBanner: (name: string) => `L’assistant propose une fiche de catalogue : ${name}`,
    entryTitle: (name: string) => `Ajouter ${name} au catalogue des modèles ?`,
    entryUnverified: 'Créée par l’assistant, non vérifiée par Clone Studio.',
    entryFacts: (adapter: string, sources: string, licence: string, code: string, size: string, languages: string) =>
      `Un modèle de voix exécuté par l’adaptateur ${adapter} de Clone Studio. Source : ${sources}. Licence des poids (lue sur la fiche du modèle) : ${licence} ; code : ${code}. Téléchargement : ${size}. Langues : ${languages}.`,
    entryClaimed: (claimed: string) => `L’assistant a indiqué la licence ${claimed} ; la fiche du modèle dit autre chose.`,
    entryNonCommercial: 'Cette licence n’autorise pas l’usage commercial.',
    entryAfter: 'Rien n’est téléchargé maintenant : une fois la fiche ajoutée, son installation vous est proposée.',
    entryAdd: 'Ajouter au catalogue',
    entryRefuse: 'Refuser',
    entryReadCard: 'Lire la fiche du modèle',
    defaultError: 'Le modèle par défaut n’a pas pu être enregistré.',

    cleanTitle: 'Nettoyage de l’audio',
    cleanLead:
      '« Nettoyer l’audio », dans Nouvelle voix, passe ces modèles sur une ' +
      'référence avant de la cloner ; vous écoutez les deux versions et ' +
      'choisissez.',
    cleanNone: 'Aucun modèle de nettoyage n’est disponible dans cette version.',
    cleanerDenoiser:
      'Débruiteur de parole : réduit les bruits continus et la musique ' +
      'discrète sous la voix ; pas une musique forte ni une seconde voix',
    cleanerSeparator: 'Séparateur de voix : retire la musique de fond',
    cleanRemoveBody: (size: string) =>
      `Son modèle (${size}) est supprimé de cet ordinateur. « Nettoyer ` +
      'l’audio » proposera de le télécharger à nouveau.',

    detectorTitle: 'Détection de la parole',

    detectorLead:

      'L’écoute mains libres s’en sert pour savoir quand quelqu’un parle. Il est téléchargé la première fois que l’écoute mains libres est activée et fonctionne sur cet ordinateur.',

    speakerTitle: 'Reconnaissance de la voix',
    speakerLead:
      'Le filtre « voix du propriétaire uniquement » a besoin de ce modèle ' +
      'pour reconnaître votre voix, afin que l’assistant n’écoute que vous. ' +
      'Il fonctionne sur cet ordinateur.',
    speakerPrintWaiting:
      'Votre empreinte vocale sera calculée dès que le modèle sera installé.',
    speakerRemoveBody: (size: string) =>
      `Son modèle (${size}) est supprimé de cet ordinateur. Le filtre ` +
      '« voix du propriétaire uniquement » ne reconnaîtra plus votre voix ' +
      'tant qu’il ne sera pas réinstallé.',

    isolationTitle: 'Séparation des voix',
    isolationLead:
      'Isoler une voix d’une vidéo utilise ces modèles, sur cet ordinateur. ' +
      'Le séparateur est nécessaire ; le diariseur est facultatif et ne sert ' +
      'que lorsque plusieurs personnes parlent en même temps.',
    isolationSeparator: 'Séparateur, nécessaire pour isoler une voix',
    isolationDiarizer: 'Diariseur, facultatif : paroles qui se chevauchent',
    isolationWithEnv: (size: string) => `${size} avec son environnement Python`,
    isolationRemoveBody: (size: string) =>
      `Ses fichiers (${size}) sont supprimés de cet ordinateur. Isoler une ` +
      'voix d’une vidéo en aura de nouveau besoin.',

    llmTitle: 'Modèles de langage (assistant)',
    llmLead:
      'L’intelligence de l’assistant quand il tourne sur cet ordinateur. Ils ' +
      's’installent et se choisissent dans les réglages de l’assistant.',
    llmInstalled: (list: string) => `Installés : ${list}.`,
    llmInUse: (name: string) => `${name} (utilisé)`,
    llmNone: 'Aucun installé.',
    llmManage: 'Ouvrir les réglages de l’assistant',

    /** The tip at the top of the screen, and the brains of the Brain category. */
    askAssistant: 'Si l’assistant est configuré, vous pouvez lui demander d’afficher les modèles.',
    brainsTitle: 'Modèles d’intelligence de l’assistant',
    brainsLead: 'Le modèle qui répond. Un seul est utilisé à la fois.',
    brainsNone: 'Aucun n’est encore configuré.',
    brainState: {
      'in-use': 'Utilisé',
      ready: 'Prêt',
    },
    /** The cards of the assistant's providers (the stage's list of brains, same texts). */
    brainCards: {
      groupReady: 'Prêts à utiliser',
      groupToSetUp: 'À configurer',
      onThisComputer: 'Sur cet ordinateur',
      withApiKey: 'Avec une clé d’API',
      accessSubscription: (account: string) => `Avec votre abonnement ${account}`,
      accessThisComputer: 'Modèle local, rien n’est envoyé',
      accessEndpoint: 'Un service compatible, à son adresse',
      modelsCount: (n: number) => plural('fr', n, {one: `1 modèle`, other: `${n} modèles`}),
      modelsNotKnownYet: 'ses modèles sont listés une fois configuré',
      state: {
        needs_key: 'Clé à ajouter',
        needs_endpoint: 'Adresse à indiquer',
        not_signed_in: 'Connexion requise',
        cli_missing: 'Programme à installer',
        runtime_missing: 'Moteur à installer',
        model_not_installed: 'Modèle à installer',
      },
      showOlder: (count: number) => `Afficher les modèles plus anciens (${count})`,
      model: 'Modèle',
      variant: 'Variante',
      effort: 'Effort de raisonnement',
      effortAt: (level: string) => `effort : ${level}`,
      recommended: 'Recommandé pour la conversation',
      defaultModel: 'Le modèle par défaut du programme',
    },
  },

  assistant: {
    title: 'Assistant',
    lead:
      'Des programmes de cet ordinateur, comme un agent d’IA, peuvent utiliser ' +
      'vos voix : dire un texte, transcrire de l’audio, voir ce qui est ' +
      'installé. Rien n’est accessible depuis le réseau, et aucune voix n’est ' +
      'jamais clonée sans votre accord ici.',

    connectionTitle: 'Accès pour les agents',
    connectionLead:
      'Un serveur local auquel les agents d’IA se connectent par MCP, le ' +
      'Model Context Protocol. Seuls les programmes de cet ordinateur qui ont ' +
      'le jeton d’accès peuvent l’utiliser.',
    switchLabel: 'Autoriser les agents de cet ordinateur',
    statusOff: 'Désactivé. Aucun programme ne peut utiliser Clone Studio.',
    statusRunning: 'En service à l’adresse',
    statusErrorTitle: 'Le serveur n’a pas pu démarrer',
    statusErrorHint: 'Choisissez un autre port ci-dessous, puis appliquez-le.',
    statusLoadError: 'Impossible de lire l’état du serveur local.',
    actionError: 'La modification n’a pas pu être faite.',
    portLabel: 'Port',
    portHint:
      'Entre 1024 et 65535. Après un changement, les agents doivent être ' +
      'configurés à nouveau.',
    portInvalid: 'Tapez un nombre entier entre 1024 et 65535.',
    portApply: 'Appliquer',
    tokenLabel: 'Jeton d’accès',
    tokenHint: 'Un mot de passe pour les agents. Ne le partagez pas.',
    tokenShow: 'Afficher le jeton',
    tokenHide: 'Masquer le jeton',
    tokenCopy: 'Copier le jeton',
    regenerate: 'Nouveau jeton',
    regenerateTitle: 'Remplacer le jeton d’accès ?',
    regenerateBody:
      'Les agents configurés avec le jeton actuel cessent aussitôt de ' +
      'fonctionner, jusqu’à ce que vous leur donniez la nouvelle configuration.',
    regenerateConfirm: 'Remplacer le jeton',
    configLabel: 'Configuration pour un client MCP',
    configHint:
      'Collez-la dans les réglages MCP du client, par exemple un fichier ' +
      '.mcp.json. Elle contient le jeton.',
    configCopy: 'Copier la configuration',
    commandLabel: 'Ou avec la ligne de commande de Claude Code',
    commandCopy: 'Copier la commande',
    copied: 'Copié',
    copyFailed: 'Impossible de copier dans le presse-papiers.',

    toolsTitle: 'Ce qu’un agent peut faire',
    tools: {
      list_voices: 'Voir vos voix : nom, langue, modèle.',
      list_models: 'Voir quels modèles sont installés.',
      speak:
        'Dire un texte avec l’une de vos voix. L’audio est ajouté à Générer ' +
        'et joué sur vos haut-parleurs.',
      stop_speaking: 'Arrêter ce qu’il dit, jamais vos propres sons.',
      transcribe_file: 'Écrire ce qui est dit dans un fichier audio de cet ordinateur.',
      listen: 'Enregistrer votre micro quelques secondes et écrire ce que vous dites.',
      request_voice_clone:
        'Demander à cloner une voix à partir d’un fichier audio. Sur demande ' +
        'seulement : vous l’approuvez ou la refusez ici.',
      get_clone_request: 'Savoir ce que vous avez répondu à sa demande.',
    },
    onRequest: 'Vous approuvez',

    requestsTitle: 'Demandes de clonage',
    requestsLead:
      'Une demande attend votre réponse 10 minutes, puis expire. Les ' +
      'demandes sont oubliées quand Clone Studio se ferme.',
    requestsEmpty: 'Aucun agent n’a demandé à cloner une voix.',
    requestsLoadError: 'Impossible de charger les demandes de clonage.',
    requestMeta: (language, model, when) => `${language} · ${model} · ${when}`,
    review: 'Examiner',
    states: {
      pending: 'Attend votre réponse',
      cloning: 'En création',
      approved: 'Approuvée',
      rejected: 'Refusée',
      failed: 'Échec',
      expired: 'Expirée',
    },
    expiresIn: (time) => `Expire dans ${time}`,
    approvedVoice: (name) => `Voix « ${name} » créée`,
    approvedVoiceGone: (id) => `Voix créée (id ${id}), supprimée depuis`,

    bannerPending: (name) => `Un agent demande à cloner une voix : « ${name} »`,
    bannerMore: (n) => (n === 1 ? 'et 1 autre demande' : `et ${n} autres demandes`),
    bannerCloning: (name) => `Création de la voix « ${name} » pour un agent…`,
    bannerDone: (name) => `La voix « ${name} » est prête`,
    bannerFailed: (name) => `La voix « ${name} » n’a pas pu être créée`,
    bannerRecording: 'Terminez votre enregistrement pour l’examiner.',
    deletionBanner: (n: number) =>
      n === 1 ? 'L’assistant demande de supprimer 1 voix.' : `L’assistant demande de supprimer ${n} voix.`,
    deletionTitle: (n: number) => (n === 1 ? 'Supprimer 1 voix ?' : `Supprimer ${n} voix ?`),
    deletionConfirm: (n: number) => (n === 1 ? 'Supprimer la voix' : `Supprimer les ${n} voix`),
    deletionKeep: 'Les garder',
    deletionBody:
      'L’assistant a demandé de supprimer ces voix. Sa propre voix n’est ' +
      'jamais supprimée. Les audios déjà générés sont conservés. C’est ' +
      'définitif.',
    deletionDone: (n: number) => (n === 1 ? '1 voix supprimée.' : `${n} voix supprimées.`),
    deletionKept: (name: string) => `« ${name} » a été gardée : c’est la voix de l’assistant.`,
    deletionFailed: (list: string) => `Non supprimées : ${list}.`,
    installKindVoice: 'modèle de voix (synthèse vocale)',
    installLanguages: (list: string) => 'Langues : ' + list + '.',
    installPresetsOnly: 'Sans jeton Hugging Face, seules ses voix toutes prêtes sont installées ; ajoutez un jeton dans les Réglages, puis réinstallez-le pour cloner.',
    installCloningToo: 'Installer aussi le clonage (jeton requis)',
    installPresetsOnlyConfirm: (s: string) => `Installer les voix toutes prêtes seulement (${s})`,
    installWithCloning: 'Votre jeton Hugging Face sert pour les fichiers de clonage protégés.',
    installRuntime: (runtime: string, size: string) => `Il nécessite le moteur ${runtime} (${size}), installé juste avant lui.`,
    installGatePage: 'Les fichiers de clonage sont protégés : acceptez les conditions de l’auteur avec votre compte Hugging Face sur la page du modèle (lien ci-dessus).',
    installGateTerms: 'Conditions de l’auteur (en anglais) :',
    installKindStt: 'modèle de transcription',
    installPhases: {
      preparing: 'Préparation',
      downloading: 'Téléchargement des fichiers',
      installing: 'Installation des dépendances',
      finishing: 'Finalisation',
      cancelled: 'Installation annulée',
    },
    installRunning: (name: string) => `Installation de ${name}…`,
    installBanner: (name: string, size: string) => `L’assistant demande d’installer ${name} (${size}).`,
    useBanner: (name: string) => `L’assistant demande d’utiliser ${name}.`,
    installDoneUsed: (name: string) => `${name} est installé et utilisé.`,
    installDone: (name: string) => `${name} est installé.`,
    installTitle: (name: string) => `Installer ${name} ?`,
    useTitle: (name: string) => `Utiliser ${name} ?`,
    installHide: 'Masquer',
    installRefuse: 'Pas maintenant',
    offerAfterInstall: 'Après l’installation, tu pourras choisir de l’utiliser.',
    acceptDownload: (licence: string, size: string) => `Accepter la licence ${licence} et télécharger (${size})`,
    installConfirm: (size: string) => `Télécharger (${size})`,
    useConfirm: 'L’utiliser',
    installBody: (kind: string, licence: string) => `Un ${kind}, licence ${licence}, téléchargé sur cet ordinateur.`,
    installUseVoice: 'Il deviendra ensuite le modèle par défaut des nouvelles voix.',
    installUseStt: 'Il deviendra ensuite le modèle de transcription utilisé.',
    installFailed: (name: string, error: string) =>
      `${name} n’a pas pu être installé : ${error} Le téléchargement reprend depuis l’écran Modèles.`,
    show: 'Afficher',
    dismiss: 'Fermer',
    expiredNotice: (name) =>
      `La demande de clonage de « ${name} » a expiré avant votre réponse. ` +
      'L’agent peut la refaire.',

    dialogTitle: 'Un agent demande à cloner une voix',
    dialogCount: (n, total) => `Demande ${n} sur ${total}`,
    dialogWho:
      'L’assistant de Clone Studio, ou un agent d’IA de cet ordinateur ' +
      'connecté par l’accès local, demande à cloner la voix de cet ' +
      'enregistrement.',
    dialogWarning:
      'Il peut s’agir de la voix de quelqu’un d’autre. Écoutez-la. ' +
      'N’approuvez que si c’est votre propre voix, ou si cette personne vous ' +
      'a donné l’autorisation de la cloner.',
    fieldName: 'Nom proposé',
    fieldLanguage: 'Langue',
    fieldModel: 'Modèle',
    fieldFile: 'Fichier audio',
    fieldDuration: 'Durée',
    fieldTranscript: 'Ce qui est dit, selon l’agent',
    transcriptNone:
      'Aucun texte fourni : la reconnaissance vocale l’écrira si vous approuvez.',
    transcriptNotNeeded: 'Aucun texte fourni ; ce modèle n’en a pas besoin.',
    cutNote: 'Seules les 10 premières secondes de parole environ sont gardées pour la voix.',
    timeLeft: (time) => `Expire dans ${time}`,
    listen: 'Écouter',
    stopListening: 'Arrêter',
    listenDuringRecording: 'Pas pendant un enregistrement.',
    modelNotInstalled: (model) =>
      `${model} n’est pas installé. Installez-le depuis Modèles, puis revenez ` +
      'avant que la demande expire.',
    consent:
      'C’est ma propre voix, ou la personne qui parle dans cet enregistrement ' +
      'm’a donné l’autorisation de cloner sa voix.',
    consentNeeded: 'Cochez la case ci-dessus pour approuver.',
    approve: 'Approuver et cloner',
    reject: 'Refuser',
    later: 'Décider plus tard',
    otherCloning: 'Une autre voix est en cours de création. Attendez la fin.',
    cloningTitle: (name) => `Création de « ${name} »`,
    doneTitle: (name) => `« ${name} » est prête`,
    doneBody:
      'La voix est dans Voix. L’agent peut maintenant parler avec elle ; il ' +
      'obtient son id en consultant sa demande.',
    failedTitle: 'La voix n’a pas pu être créée',
    failedBody: 'La demande est close. L’agent peut la refaire.',
    openVoices: 'Ouvrir Voix',
    next: 'Demande suivante',
  },

  /** The assistant's brain: where its language model runs, and how. */
  brain: {
    lead:
      'Choisissez où l’assistant réfléchit. L’écoute et la parole restent ' +
      'toujours sur cet ordinateur ; seule la réflexion peut être confiée à ' +
      'un service en ligne.',
    loadError: 'Impossible de lire les réglages de l’assistant.',
    setupNeedsStt: 'Choisis une carte ou installe un modèle de transcription pour répondre à la voix.',
    resumeSetup: 'Reprendre la configuration',
    setupTitle: 'Configurer l’assistant',
    setupLead:
      'L’assistant a besoin d’un modèle de langage pour vous comprendre et ' +
      'vous répondre. Il peut tourner sur cet ordinateur, ou sur un service ' +
      'en ligne auprès duquel vous avez un compte.',
    setupInChat: 'Terminez la configuration dans l’onglet Conversation.',
    readyTitle: 'L’assistant est prêt',
    readyBody: 'Vous pourrez changer ces choix plus tard dans Réglages.',
    start: 'Commencer la conversation',
    providerSection: 'Fournisseur d’intelligence',
    sideLocal: 'Sur cet ordinateur',
    sideLocalHint:
      'Privé : rien ne quitte cet ordinateur. Un téléchargement de 6 à 7 Go, ' +
      'et 8 à 9 Go de mémoire pendant qu’il réfléchit.',
    sideHosted: 'Un modèle en ligne',
    sideHostedHint:
      "Claude, ChatGPT ou un autre service, avec votre propre clé d’API, ou via Claude Code ou Codex avec votre abonnement. Vos messages lui sont envoyés ; l’audio, jamais.",
    providerLabel: 'Service',
    providerNames: {
      local: 'Modèle local',
      anthropic: 'Claude (Anthropic)',
      openai: 'ChatGPT (OpenAI)',
      google: 'Gemini (Google)',
      custom: 'Point d’accès personnalisé',
      'claude-cli': "Claude Code (votre compte)",
      'codex-cli': "Codex (votre compte)",
      'agy-cli': "Antigravity (votre compte)",
      'opencode-cli': "opencode (vos fournisseurs)",
    },
    onThisComputer: 'sur cet ordinateur',
    use: (name: string) => `Utiliser ${name}`,
    isActive: (name: string) => `${name} est l’intelligence de l’assistant.`,
    activeButMissing: (reason: string) => `Utilisé, mais pas prêt : ${reason}`,
    missing: {
      cli: "le programme doit être installé et connecté (voir plus haut).",
      'runtime-unsupported': 'les modèles locaux ne peuvent pas tourner sur cet ordinateur.',
      'local-model': 'installez un modèle ci-dessous.',
      'base-url': 'saisissez l’adresse du point d’accès.',
      'api-key': 'saisissez une clé d’API.',
      model: 'choisissez un modèle.',
    },

    unsupportedTitle: 'Les modèles locaux ne sont pas disponibles sur cet ordinateur',
    unsupportedBody:
      'Clone Studio n’a pas encore de moteur local pour ce système. Choisissez ' +
      'plutôt un modèle en ligne.',
    localMemory:
      'Un modèle local occupe 8 à 9 Go de mémoire pendant qu’il réfléchit : il ' +
      'ne peut donc pas rester en mémoire à côté du modèle de voix OmniVoice, ' +
      'et l’un est déchargé pendant que l’autre travaille. Pour des réponses ' +
      'rapides, faites parler l’assistant avec une voix ZONOS3-Mini, qui tient ' +
      'à côté.',
    localSpeed:
      'La vitesse dépend de cet ordinateur : la première réponse attend ' +
      'quelques secondes le chargement du modèle, qui est déchargé après ' +
      '5 minutes d’inactivité.',
    recommended: 'Recommandé',
    inMemory: 'En mémoire',
    modelDownloadSize: (size: string) => `téléchargement de ${size}`,
    modelMemory: (size: string) => `${size} de mémoire`,
    modelContext: (tokens: string) => `contexte de ${tokens} tokens`,
    otherDownload: 'Un autre modèle est en cours de téléchargement ; attendez la fin.',
    removeDuringDownload: 'Pas pendant le téléchargement d’un modèle.',
    downloadTitle: (name: string) => `Télécharger ${name} ?`,
    downloadBody: (size: string, memory: string, runtime: string) =>
      `${size} vont être téléchargés, plus le moteur llama.cpp (${runtime}) ` +
      `la première fois. Pendant qu’il réfléchit, le modèle occupe ${memory} ` +
      'de mémoire. Le téléchargement peut être annulé et repris plus tard.',
    removeSelectedBody: (size: string) =>
      `Son fichier (${size}) est supprimé de cet ordinateur. C’est le modèle ` +
      'utilisé : l’assistant ne pourra plus répondre en local tant qu’un autre ' +
      'n’est pas installé et choisi.',
    runtimeInstalled: (build: string, size: string) =>
      `Moteur llama.cpp ${build} installé (${size}).`,
    runtimeMissing: (runtime: string) =>
      `Le moteur llama.cpp (${runtime}) est téléchargé avec le premier modèle.`,
    unload: 'Libérer la mémoire maintenant',
    thinking: 'Réflexion',
    thinkingOff: 'Réflexion désactivée',
    thinkingOn: 'Réflexion activée',
    thinkingOffHint: 'Désactivée : répond plus vite (recommandé)',
    thinkingOnHint: 'Activée : réfléchit avant de répondre, plus lent',

    baseUrl: 'Adresse du point d’accès',
    vision: 'Le modèle lit les images',
    visionHint:
      'À activer seulement si le modèle de ce service accepte les images : les images collées sur la vue de l’assistant lui sont alors envoyées.',
    baseUrlHint:
      'La base d’une API compatible OpenAI, par exemple https://hote/v1. ' +
      'https est obligatoire, sauf sur cet ordinateur (localhost).',
    apiKey: 'Clé d’API',
    apiKeyOptional: 'Clé d’API (si le point d’accès en demande une)',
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
      'Gardée dans les réglages de cet ordinateur et envoyée uniquement à ce ' +
      'service. Elle n’est plus jamais affichée en entier.',
    cliTitle: "Programme",
    cliHint:
      "Clone Studio lance ce programme avec votre propre connexion (votre abonnement) : aucune clé d’API ici. Il consomme les limites d’utilisation de votre abonnement, pas des crédits d’API.",
    cliFound: (path, version) =>
      `Trouvé : ${path}, version ${version}.`,
    cliAccount: (account) => `Connecté (${account}).`,
    cliAccountUnknown: "Sa connexion n’a pas pu être vérifiée ; la première réponse le dira.",
    cliInstallGuide: (program) => `Guide d’installation de ${program}`,
    cliNotFound: (program) =>
      `La commande ${program} est introuvable. Installez-la, ou indiquez son chemin complet ci-dessous.`,
    cliTooOld: (found, minimum, update) =>
      `La version ${found} est trop ancienne : Clone Studio demande la ${minimum} ou plus récente. Lancez ${update} dans un terminal.`,
    cliUntested: (found, tested, install) =>
      `La version ${found} n'a pas été testée avec Clone Studio : seule la ${tested} est acceptée. Lancez ${install} dans un terminal.`,
    cliSignedOut: (command) =>
      `Non connecté. Ouvrez un terminal, lancez ${command} et connectez-vous, puis testez à nouveau.`,
    cliPath: "Chemin du programme (facultatif)",
    cliPathPlaceholder: "Trouvé automatiquement",
    cliPathHint: "Seulement s’il est installé à un endroit inhabituel : son chemin complet.",
    modelListCliAliases:
      "Les modèles de Claude Code, par nom et version ; le nom court qui lui est passé suit les mises à jour de Claude Code. Tout autre identifiant de modèle peut être saisi.",
    /** One per model note key (`ProviderModel.noteKey`): Claude Code's own descriptions. */
    modelRecommended: "Recommandé pour la conversation",
    modelSpeedHint:
      "Les modèles plus lents répondent plus tard : le modèle recommandé offre le meilleur équilibre entre temps de réponse et intelligence pour une conversation.",
    modelNotes: {
      fastest: "Le plus rapide, pour des réponses courtes",
      efficient: "Le plus efficace pour les tâches simples",
      everyday: "Pour le travail complexe et le quotidien",
      toughest: "Pour les défis les plus difficiles",
      earlier: "Version précédente",
    },
    privacyAgent: {
      'claude-code':
        "Claude Code est l’agent de programmation d’Anthropic. Ici, il tourne avec tous ses outils intégrés désactivés (pas de commandes, pas d’accès aux fichiers, pas de web) et ne peut utiliser que les outils de Clone Studio.",
      codex:
        "Codex est l’agent de programmation d’OpenAI. Ici, il tourne avec tous ses outils intégrés désactivés (pas de commandes, pas d’accès aux fichiers, pas de web), dans son bac à sable en lecture seule, et ne peut utiliser que les outils de Clone Studio.",
      antigravity:
        "Antigravity CLI est l’agent de programmation de Google. Ici, il tourne avec tous ses outils intégrés désactivés (pas de commandes, pas d’accès aux fichiers, pas de web) et ne peut utiliser que les outils de Clone Studio.",
    },
    privacyCliTerms: "L’envoi se fait selon les conditions et la politique de données de votre abonnement.",
    privacyCliHistory:
      "Le programme garde aussi sa propre trace de ces conversations sur cet ordinateur, dans son dossier (~/.claude, ~/.codex ou ~/.gemini).",
    apiKeySaved: (hint: string) => `Clé enregistrée : ${hint}`,
    apiKeyReplace: 'Remplacer',
    apiKeyClear: 'Supprimer la clé',
    apiKeyClearTitle: 'Supprimer la clé d’API ?',
    apiKeyClearBody:
      'L’assistant ne pourra plus utiliser ce service tant que vous n’aurez ' +
      'pas saisi de nouveau une clé.',
    test: 'Tester la connexion',
    testOk: 'Connecté',
    testFailed: 'La connexion a échoué',
    testOkBody: (models: number | null, ms: number | null) =>
      [
        models !== null ? `${models} modèle(s) disponible(s)` : null,
        ms !== null ? `réponse en ${ms} ms` : null,
      ]
        .filter(Boolean)
        .join(', ') || 'Le service a accepté la clé.',
    model: 'Modèle',
    modelChoose: 'Choisir…',
    modelOther: 'Un autre modèle (saisir son identifiant)…',
    modelPlaceholder: 'Identifiant du modèle',
    modelBackToList: 'Revenir à la liste',
    modelRefresh: 'Actualiser la liste des modèles',
    apply: 'Appliquer',
    modelListFetched: (n: number, when: string) =>
      `${n} modèle(s) listé(s) par le service, ${when}.`,
    modelListSuggested:
      'Modèles suggérés ; actualisez pour lister ceux de votre compte.',
    modelListNeedsKey: 'Saisissez une clé d’API pour lister les modèles de votre compte.',
    modelListNeedsUrl: 'Saisissez l’adresse du point d’accès pour lister ses modèles.',
    modelListError: (reason: string) => `La liste n’a pas pu être obtenue : ${reason}`,
    effort: 'Effort',
    effortHint:
      'Plus d’effort peut donner de meilleures réponses, mais plus lentes et ' +
      'plus coûteuses.',
    effortDefault: (level: string) => `Par défaut du modèle (${level})`,
    effortDefaultUnknown: 'Par défaut du modèle',
    effortShort: (level: string) => `effort ${level}`,
    effortUnverified: 'Non vérifié',
    effortUnverifiedHint:
      'Le service n’indique pas quels niveaux ce modèle accepte : certains ' +
      'peuvent être refusés, et la réponse échoue alors avec une erreur claire.',
    effortLevels: {
      none: 'aucun',
      minimal: 'minimal',
      low: 'faible',
      medium: 'moyen',
      high: 'élevé',
      xhigh: 'très élevé',
      max: 'maximal',
    },

    privacyLocal: 'Ce point d’accès est sur cet ordinateur : rien n’en sort.',
    privacyTitle: (where: string) => `Ce que reçoit ${where}`,
    privacyLead: (where: string) =>
      `Avec ce service, le modèle de langage de l’assistant tourne sur les ` +
      `serveurs de ${where}. Pour vous répondre, il reçoit :`,
    privacySent: {
      conversation: 'Ce que vous tapez et ce que l’assistant répond.',
      transcriptions:
        'Le texte de ce que vous dites, et celui des fichiers audio que ' +
        'l’assistant transcrit (jamais l’audio lui-même).',
      'voice-list':
        'Les noms et les langues de vos voix (aucun enregistrement, aucun ' +
        'chemin de fichier).',
      'tool-results':
        'Ce que renvoient les outils de l’application : listes de voix et de ' +
        'modèles, transcriptions, état des demandes de clonage, chemins de ' +
        'fichiers que vous mentionnez, emplacement des modèles de voix ' +
        'installés sur cet ordinateur.',
      pasted: 'Ce que vous collez ou déposez sur la vue de l’assistant : textes et images.',
      guides: 'Les guides de tâches utilisés pour une demande (fournis avec l’app ou les vôtres).',
      instructions: 'Les instructions de l’assistant (son prompt système).',
    },
    privacyNeverTitle: 'Il ne reçoit jamais :',
    privacyNever: {
      audio:
        'L’audio : vos enregistrements, vos voix et la parole qu’elles ' +
        'produisent. La reconnaissance et la synthèse vocales restent sur cet ' +
        'ordinateur.',
      'api-keys-of-other-providers': 'Les clés d’API des autres services.',
    },
    privacyGoogleFreeTier:
      'Avec l’offre gratuite de Google (une clé sans facturation), Google utilise ce qu’il reçoit et les réponses pour fournir, améliorer et développer ses produits, et des personnes chez Google peuvent les lire : n’envoyez pas d’informations sensibles, confidentielles ou personnelles. Avec la facturation activée (offre payante), Google ne les utilise pas pour améliorer ses produits et ne les garde que pour une durée limitée.',
    privacyTerms:
      'Les conditions et la politique de données du service s’appliquent à ce ' +
      'qu’il reçoit.',

    languageTitle: 'Langue',
    language: 'L’assistant parle',
    languageHint:
      'La langue de ses instructions, et celle qu’il écoute quand vous lui ' +
      'parlez.',
    handsFreeTitle: 'Conversation mains libres',
    handsFreeLead:
      'S’active avec l’interrupteur Mains libres, à côté du champ de message. ' +
      'Le détecteur de parole (0,9 Mo) est téléchargé la première fois.',
    responsiveness: 'Répondre après une pause de',
    responsivenessNames: {
      quick: 'Rapide (0,5 s)',
      balanced: 'Équilibré (0,7 s)',
      patient: 'Patient (1,1 s)',
    },
    responsivenessHints: {
      quick: 'Répond plus tôt ; une hésitation peut couper votre phrase en deux.',
      balanced: 'La pause habituelle en fin de phrase.',
      patient: 'Si vous marquez des pauses pour réfléchir au milieu d’une phrase.',
    },
    interruption: 'Interrompre à la voix',
    interruptionNames: {
      off: 'Désactivé',
      speakers: 'Sur haut-parleurs',
      headphones: 'Avec un casque',
    },
    interruptionHint:
      'Parlez pendant que l’assistant répond pour le couper ; « stop » seul le ' +
      'fait simplement taire. Sur haut-parleurs, l’annulation d’écho retire sa ' +
      'propre voix du micro ; avec un casque, il n’y a rien à retirer. ' +
      'Désactivé, il ne vous entend pas avant d’avoir fini.',
    atLaunch: 'Activer le mode mains libres au démarrage de Clone Studio',
    atLaunchHint: 'Le micro s’ouvre alors dès le lancement de l’application.',
    otherSounds: 'Ignorer le son des autres programmes',
  },

  /** The conversation with the assistant. */
  chat: {
    pauseAssistant: 'Mettre en pause',
    usingVoice: (name: string) => `Utilisation de la voix ${name}`,
    clearActiveVoice: 'Arrêter d’utiliser cette voix',
    resumeListening: 'Reprendre l’écoute',
    tabChat: 'Conversation',
    tabBrain: 'Réglages',
    tabAgents: 'Accès pour les agents',
    loadError: 'Impossible de charger la conversation.',
    openSettings: 'Ouvrir les réglages',

    voiceLabel: 'Réponses dites par',
    voiceAuto: 'Automatique',
    voiceFast: 'rapide',
    voiceSlow: 'plus lente',
    voiceNotInstalled: 'modèle non installé',
    speakAnswers: 'Lire les réponses à voix haute',
    voiceSlowWarning: (name: string) =>
      `« ${name} » est une voix OmniVoice : avec le modèle local, chaque ` +
      'réponse attend plusieurs secondes de plus, le temps d’échanger les ' +
      'modèles en mémoire.',
    noVoice: 'Pas encore de voix : les réponses s’affichent seulement en texte.',
    slowVoiceTitle: (name: string) => `Parler avec « ${name} » ?`,
    slowVoiceBody:
      'Cette voix utilise OmniVoice, qui ne peut pas rester en mémoire à côté ' +
      'du modèle de langage local. Chaque réponse attend alors plusieurs ' +
      'secondes de plus, le temps de décharger un modèle et de charger ' +
      'l’autre. Une voix ZONOS3-Mini l’évite.',
    slowVoiceConfirm: 'Utiliser quand même cette voix',

    tools: {
      list_voices: 'Liste de vos voix',
      list_models: 'Vérification des modèles installés',
      speak: 'Parle avec une voix',
      stop_speaking: 'Arrêt de la parole',
      transcribe_file: 'Transcription d’un fichier audio',
      listen: 'Écoute du micro',
      request_voice_clone: 'Demande de clonage d’une voix',
      get_clone_request: 'Vérification d’une demande de clonage',
      request_voice_deletion: 'Demande de suppression de voix',
      request_model_install: 'Demande d’installation d’un modèle',
    },

    retry: 'Réessayer',

    /** One per `AssistantErrorKind`. */
    errors: {
      'not-configured': 'L’assistant n’est pas entièrement configuré pour ce service.',
      auth: 'La clé d’API a été refusée.',
      'permission-denied': 'Cette clé n’a pas le droit d’utiliser ce modèle.',
      'model-not-found': 'Ce modèle n’existe pas, ou votre compte ne peut pas l’utiliser.',
      'unsupported-effort': 'Ce modèle n’accepte pas le niveau d’effort choisi.',
      'invalid-request': 'Le service a refusé la requête.',
      'rate-limited': 'Trop de requêtes pour le moment.',
      'quota-exceeded': 'Plus de crédit, ou la limite de dépenses est atteinte.',
      overloaded: 'Le service est surchargé.',
      server: 'Le service n’a pas réussi à répondre.',
      network: 'Le service est injoignable. Vérifiez la connexion à Internet.',
      timeout: 'Le service a mis trop de temps à répondre.',
      interrupted: 'La connexion a été coupée au milieu de la réponse.',
      cancelled: 'Arrêté.',
      'local-model': 'Le modèle local n’est pas installé, ou n’a pas pu démarrer.',
      'insufficient-memory':
        'Pas assez de mémoire libre pour charger le modèle local. Fermez des applications, ou utilisez un modèle hébergé.',
      protocol: 'La réponse n’a pas pu être lue.',
      refusal: 'Le modèle a décliné cette demande.',
      'max-tokens': 'La réponse a été coupée : elle a atteint la limite de longueur.',
      transcription: 'La reconnaissance vocale a échoué.',
      audio: 'Le micro n’a pas pu être utilisé.',
      'cli-not-found':
        "Le programme en ligne de commande est introuvable sur cet ordinateur.",
      'cli-not-logged-in':
        "Le programme en ligne de commande n’est pas connecté : connectez-vous depuis un terminal, puis réessayez.",
      'cli-too-old':
        "Le programme en ligne de commande est trop ancien : mettez-le à jour.",
      'cli-untested':
        "Cette version du programme en ligne de commande n'a pas été testée avec Clone Studio : installez la version testée.",
      'cli-unsafe':
        "Arrêté par sécurité : le programme a tenté autre chose qu’utiliser les outils de Clone Studio.",
    },
  },

  assistantVoice: {
    title: 'Voix de l’assistant',
    lead:
      'Une voix appartient au modèle de synthèse qui l’a créée, donc choisir ' +
      'un modèle restreint les voix proposées.',
    modelLegend: 'Modèle de synthèse vocale',
    autoSub: 'L’assistant choisit une voix, de préférence une rapide.',
    voiceCount: (n: number) =>
      n === 0 ? 'Aucune voix pour l’instant' : n === 1 ? '1 de vos voix' : `${n} de vos voix`,
    notInstalled: 'non installé',
    fast: 'rapide pour l’assistant',
    slow: 'plus lent avec le modèle local',
    noVoiceHint: 'Créez une voix avec ce modèle dans Voix pour l’utiliser ici.',
    notInstalledHint: 'Installez-le dans Modèles pour l’utiliser ici.',
    voiceLegend: 'Voix',
    autoNow: (name: string, detail: string) =>
      `Pour l’instant, l’assistant parle avec « ${name} » (${detail}). Choisissez ` +
      'un modèle pour choisir vous-même la voix.',
    inUse: 'utilisée',
    pickedCurrent: (name: string) => `« ${name} » est gardée : l’assistant l’utilisait déjà.`,
    pickedRecent: (name: string) =>
      `Voix choisie : « ${name} », la dernière de ce modèle avec laquelle vous avez généré.`,
    pickedNewest: (name: string) => `Voix choisie : « ${name} », la plus récente de ce modèle.`,
  },

  // Projects screen (projects branch).
  projects: {
    title: 'Projets',
    lead: 'Ce sur quoi vous avez travaillé avec l’assistant, le dernier utilisé en premier. Reprenez-en un pour y retravailler avec son intelligence.',
    errorTitle: 'Projets',
    emptyTitle: 'Aucun projet pour l’instant',
    empty: 'Démarrez-en un à la voix : dites « démarre un nouveau projet », puis ce que vous voulez faire (« … je veux que tu optimises ton code »), ou « je souhaite travailler sur Clone Studio ». L’assistant demande avec quel LLM travailler.',
    current: 'Actuel',
    brain: (brain: string) => 'Avec ' + brain + '',
    lastUsed: (when: string) => 'utilisé ' + when + '',
    noCode: 'Aucun dépôt associé pour l’instant. Choisissez un dépôt pour lancer des tâches de code dans une session séparée.',
    resume: 'Reprendre',
    remove: 'Supprimer',
    removeTitle: (name: string) => 'Supprimer « ' + name + ' » ?',
    removeBody: 'Le projet quitte cette liste. Les fichiers et l’historique du programme de l’éditeur restent.',
    removeConfirm: 'Supprimer',
    chooseRepo: "Choisir un dépôt",
    repoAttached: (path: string) => 'Dépôt : ' + path,
    startTask: "Nouvelle tâche",
    taskGoalPlaceholder: "Décrivez ce que l’agent doit développer ou corriger…",
    launchTask: "Lancer",
    cancelTask: "Annuler",
    tasksTitle: "Boîte de réception dev",
    tasksEmpty: "Aucune tâche de développement en arrière-plan.",
    allowOnce: "Autoriser une fois",
    deny: "Refuser",
    replyPlaceholder: "Répondre à cette tâche…",
    sendReply: "Envoyer",
    merge: "Fusionner",
    keepBranch: "Garder la branche",
    discard: "Abandonner",
    settleConfirmTitle: (title: string) => 'Clôturer « ' + title + ' » ?',
    settleMergeBody: "Fusionne cette branche dans la branche courante et supprime le worktree.",
    settleDiscardBody: "Supprime ce worktree et sa branche locale.",
    diffStats: (commits: number, files: number, ins: number, del: number) => commits + ' commits · ' + files + ' fichiers · +' + ins + ' -' + del,
    voiceHint: 'Dites : « démarre un projet » ou « reprends le projet … » pour démarrer ou reprendre un projet à la voix.',
    providersUsed: (list: string) => 'Fournisseurs utilisés : ' + list,
    resumeReady: (program: string) => 'Session enregistrée (' + program + ')',
    quotaRemaining: (detail: string) => 'Quota restant : ' + detail,
    quotaLowTitle: 'Quota restant faible',
    quotaLowBody: (provider: string, pct: number) => provider + ' n’a plus que ' + pct + ' % de quota restant. Pensez à changer de fournisseur.',
    quotaLowGeneric: (provider: string) => 'Le quota restant est faible pour ' + provider + '. Pensez à changer de fournisseur.',
    quotaWindowFiveHour: '5 h',
    quotaWindowWeekly: 'semaine',
    composerPlaceholder: 'Décrivez ou dictez ce que vous voulez faire sur ce projet…',
    composerContinuePlaceholder: 'Continuez avec l’agent ou dictez la suite…',
    composerHint: 'Entrée pour envoyer · Maj+Entrée pour un saut de ligne',
    repoRequiredTitle: 'Choisissez d’abord le dossier du projet',
    repoRequiredBody: 'Associez le dossier Git local de ce projet pour que son agent puisse lire et modifier le code dans une branche séparée.',
    changeRepo: 'Changer de dossier',
    dictate: 'Dicter',
    stopDictate: 'Arrêter',
    transcribing: 'Transcription…',
    send: 'Envoyer',
    policySupervised: 'Demander validation',
    policyAuto: 'Auto dans la branche',
    continuingSession: 'Suite de la session active',
    newBranch: 'Nouvelle branche',
    openChat: 'Ouvrir la discussion',
    activityTitle: 'Activité du projet',
    otherProjectsActivity: 'Autres projets',
    statusQueued: 'En attente',
    statusRunning: 'En cours',
    statusNeedsInput: 'Validation requise',
    statusDone: 'Terminé',
    statusFailed: 'Échec',
    statusSettled: 'Clôturé',
    newProject: 'Nouveau projet',
    allProjects: 'Tous les projets',
    openProject: 'Ouvrir',
    projectNameLabel: 'Nom du projet',
    projectNamePlaceholder: 'Ex. Clone Studio, Refonte du site…',
    projectGoalLabel: 'Objectif (facultatif)',
    projectGoalPlaceholder: 'Sur quoi porte ce projet ?',
    projectProviderLabel: 'Fournisseur',
    projectModelLabel: 'Modèle',
    create: 'Créer',
    noReadyProvider: 'Aucun fournisseur n’est prêt. Configurez-en un d’abord dans les réglages de l’assistant.',
  },

  artifacts: {
    title: 'Artefacts',
    lead:
      'Tout ce que Clone Studio garde sur cet ordinateur : les modèles, les ' +
      'programmes qui les font tourner, vos voix et vos audios. Rien n’est ' +
      'stocké ailleurs.',
    dataDir: 'Dossier des données de l’app',
    total: 'Total sur le disque',
    totalNote:
      'L’environnement Python et le cache de paquets partagent des fichiers ' +
      ': le total peut dépasser l’espace réellement occupé.',
    refresh: 'Actualiser',
    measuring: 'Calcul de l’espace disque…',
    loadErrorTitle: 'Impossible de lister les fichiers',
    kinds: {
      model: 'Modèles',
      runtime: 'Moteurs d’exécution',
      'user-data': 'Vos données',
      cache: 'Caches',
    },
    names: {
      'omnivoice-model': 'OmniVoice (poids du modèle)',
      'whisper-model': 'Whisper (reconnaissance vocale)',
      'parakeet-model': 'Parakeet (reconnaissance vocale)',
      'qwen3-asr-model': 'Qwen3-ASR (reconnaissance vocale)',
      'voxtral-model': 'Voxtral (reconnaissance vocale)',
      'nemotron-model': 'Nemotron (reconnaissance vocale)',
      'cohere-model': 'Cohere Transcribe (reconnaissance vocale)',
      'granite-model': 'IBM Granite Speech (reconnaissance vocale)',
      'canary-qwen-model': 'NVIDIA Canary-Qwen (reconnaissance vocale)',
      'vad-model': 'Silero VAD (détection de la parole, mains libres)',
      'zonos3-mini-model': 'ZONOS3-Mini (poids du modèle)',
      'chatterbox-model': 'Chatterbox (poids du modèle)',
      'audiocpp-model': 'Voxtral TTS, Ming, Breeze (poids du modèle)',
      'llm-model': 'Modèles de langage de l’assistant',
      'cleaner-model': 'Modèles de nettoyage de l’audio',
      'separator-model': 'Modèles de séparation des voix',
      'diarize-model': 'Modèle des paroles qui se chevauchent',
      'owner-voice': "Votre empreinte de voix et vos phrases enregistrées",
      'speaker-model': "Modèle de reconnaissance du locuteur",
      'tts-models': 'Modèles de voix ajoutés (Kokoro, Chatterbox, Qwen3-TTS…)',
      'tts-envs': 'Environnements Python des modèles de voix ajoutés',
      'python-env': 'Environnement Python (OmniVoice)',
      uv: 'uv (installeur Python)',
      python: 'Python',
      'zonos3-mini-runtime': 'Moteur ZONOS3-Mini',
      'chatterbox-runtime': 'Moteur Chatterbox',
      'audiocpp-runtime': 'Moteur audio.cpp',
      'llama-runtime': 'Moteur llama.cpp (assistant)',
      'yt-dlp': 'yt-dlp (téléchargement vidéo)',
      voices: 'Profils de voix',
      generated: 'Audios générés',
      settings: 'Réglages',
      cache: 'Caches de téléchargement et de bibliothèques',
      recordings: 'Enregistrements en cours',
      downloads: 'Mémoire des téléchargements (audio des vidéos, voix isolées)',
      guides: 'Vos guides de tâches',
      languages: 'Vos corrections de langues',
      catalogue: 'Vos fiches du catalogue de modèles',
      stats: 'Durées des clonages et des générations',
      'messaging-sites': 'Vos messageries',
    },
    notInstalled: 'Non installé',
    incomplete: (size: string) => `Incomplet · ${size}`,
    empty: 'Vide',
    reveal: 'Afficher dans le dossier',
    copy: 'Copier le chemin',
    copied: 'Chemin copié',
    copyFailed: 'Le chemin n’a pas pu être copié.',
    revealErrorTitle: 'Impossible d’afficher cet élément',
    /** The download memory's row: links remembered. */
    sources: (n: number) => `${n} ${n <= 1 ? 'lien gardé' : 'liens gardés'}`,
    build: (backend: string) => `Variante : ${backend}`,
    buildCpu: 'Variante : processeur seul',
    buildUntested: 'Pas encore essayée sur ce type d’ordinateur.',
    overCap: 'Une seule vidéo dépasse l’espace prévu : elle est gardée jusqu’à ce qu’elle soit remplacée.',
  },
  presence: {
    states: {
      idle: 'en attente',
      paused: 'écoute en pause',
      sleeping: 'en veille, n’écoute que son nom',
      armed: 'à l’écoute de votre voix',
      loading: 'en train de démarrer',
      listening: 'vous entend',
      working: 'traite votre demande',
      speaking: 'parle',
    },
    styleLabel: 'Style visuel',
    styles: {
      ring: 'Anneau',
      bars: 'Barres',
      wave: 'Onde',
      orb: 'Sphère',
      prism: 'Prisme',
    },
  },
  /** The stage inside the Assistant's Conversation tab, and its settings. */
  stagePanel: {
    frameTitle: 'L’assistant',
    presenceTitle: 'L’animation vocale de l’assistant',
    starting: 'L’assistant démarre…',
    offTitle: 'La scène est désactivée',
    offBody: 'L’assistant s’affiche sur la scène, une page que l’application sert sur cet ordinateur. Elle est désactivée dans les réglages.',
    failedTitle: 'La scène n’a pas pu démarrer',
    /** `reason` comes from the app, in English. */
    failedBody: (reason: string) => `La page de l’assistant n’a pas pu être servie : ${reason}`,
    retry: 'Réessayer',
    openSettings: 'Ouvrir les réglages',
    section: 'Scène',
    enabled: 'Afficher la scène de l’assistant',
    enabledHelp: 'La page de l’assistant, servie sur cet ordinateur seulement : l’onglet Conversation, ou une fenêtre de navigateur.',
    surface: 'Afficher la scène',
    surfaceHelp: 'Où « affiche-toi » amène l’assistant.',
    surfaces: {
      app: 'Dans cette fenêtre',
      browser: 'Dans une fenêtre de navigateur',
    },
    port: 'Port de la scène',
    token: 'Jeton de la scène',
    tokenGenerated: 'Créé par l’application et donné seulement à la page de la scène.',
    captions: 'Afficher le texte de la conversation',
    captionsHelp: 'Sous-titres en direct sur la scène : ce que vous dites et ce que l’assistant répond. Désactivé, aucun texte n’est affiché sauf si vous le demandez (« affiche le texte »).',
    showIgnored: 'Afficher pourquoi une phrase est ignorée',
    showIgnoredHelp: 'Quand l’assistant entend quelque chose sans y donner suite (pas votre voix, trop court, sa propre voix, en veille…), une courte ligne dit pourquoi pendant quelques secondes. Jamais ce qui a été dit.',
    ignoredDetail: 'Ajouter le score et la règle (réglage)',
    ignoredDetailHelp: 'Pour régler le filtre de voix : la ligne donne aussi le score de la voix et la règle appliquée.',
    /** The line shown when something heard is ignored (`onIgnored`), by reason. */
    ignoredReasons: {
      'not-recognised': 'Voix non reconnue : phrase trop courte pour être sûr que c’est vous',
      'other-voice': 'Ce n’était pas votre voix',
      'own-voice': 'C’était ma propre voix',
      'clip-echo': 'C’était le son de l’extrait',
      'no-words': 'Je n’ai pas compris de mots',
      asleep: (n: string) => `En veille : dites « ${n} » pour me réveiller`,
      /** Without a name (the user has not given one yet). */
      hintUnnamed: 'dites une phrase plus longue',
      asleepUnnamed: 'En veille : appuyez sur « Réveiller » pour me réveiller',
      blocked: 'Je suis bloqué : voir l’explication',
      busy: 'J’étais occupé : redemandez',
      'not-handled': 'Je vous ai entendu sans rien en faire : redites-le',
    },
  },

  /** A web page shown in place of the assistant view (`PageView` in api.ts). */
  pageView: {
    region: 'Page web',
    secure: 'Connexion sécurisée',
    notSecure: 'Non sécurisé',
    /** Followed by the host's punycode (`xn--…`) form. */
    idn: 'Nom international. Sa forme sur le réseau, qui distingue les noms qui se ressemblent :',
    back: 'Précédente',
    forward: 'Suivante',
    reload: 'Recharger',
    openInBrowser: 'Ouvrir dans mon navigateur',
    close: 'Fermer la page',
    closeTitle: 'Revenir à l’assistant (Échap)',
    keepSession: 'Rester connecté',
    forgetSession: 'Oublier la session de ce site',
    keepSessionHelp: (host: string) => 'Clone Studio gardera la session de ' + host + ' sur cet ordinateur (cookies et données du site, pour ce site seulement). Toute personne utilisant cette session du Mac pourra alors l’ouvrir connectée.',
    sessionKept: 'Session gardée pour ce site. Cliquez pour l’oublier.',
    sidePanel: 'Assistant',
    collapsePanel: 'Réduire le panneau de l’assistant',
    expandPanel: 'Agrandir le panneau de l’assistant',
    resizePanel: 'Largeur du panneau de l’assistant (flèches pour la changer)',
    backToStep: 'Revenir à l’étape',
    stepWaiting: 'Une étape de l’assistant attend votre réponse.',
    loading: 'Chargement…',
    hidden: 'La page est masquée tant qu’une fenêtre est ouverte par-dessus.',
    unsupported: 'La page elle-même ne s’affiche que dans l’application Clone Studio.',
    blocked: {
      private: (host: string) => `Bloqué : ${host} est sur cet ordinateur ou sur le réseau local.`,
      scheme: 'Bloqué : ce type de lien ne s’ouvre pas ici.',
      credentials: 'Bloqué : les adresses avec un mot de passe ne sont pas ouvertes.',
      unresolved: (host: string) => `Bloqué : l’adresse de ${host} n’a pas pu être vérifiée.`,
      invalid: 'Bloqué : ce n’est pas une adresse web.',
    },
    download: 'Fichier enregistré.',
    downloadFailed: 'Impossible d’enregistrer le fichier.',
    popup: 'La page a demandé une nouvelle fenêtre : elle s’ouvre ici.',
    dismiss: 'Fermer',
    /** The host, when a notice has none. */
    someSite: 'ce site',
    tabs: 'Pages ouvertes',
    /** The strip's first tab, always there: the assistant's own view. */
    assistantTab: 'Assistant',
    /** The badge of a tab a task holds. */
    tabTask: {watching: 'Surveille', autoReplying: 'Répond seul', outreach: 'Envoie'},
    closeTab: (host: string) => `Fermer ${host}`,
    /** `task`: the badge's text. */
    closeTaskTab: (host: string, task: string) => `Fermer ${host} : cela arrête « ${task} »`,
  },

  settingsUi: {
    groups: {
      assistant: 'Assistant',
      voice: 'Voix et audio',
      models: 'Modèles',
      privacy: 'Confidentialité et web',
      connections: 'Connexions',
      advanced: 'Avancé',
    },
    advanced: 'Options avancées',
    search: 'Rechercher un réglage',
    details: 'En savoir plus',
    searchResults: 'Résultats de recherche',
    noResults: 'Aucun réglage correspondant',
    voiceHint: 'Dites : « montre-moi les réglages » ou « montre-moi les options »',

    sections: {
      conversation: 'Nom et langue',
      presence: 'Vue vocale',
      models: 'Modèles',
      audio: 'Périphériques audio',
    },
    localModel: 'Modèle local',
    name: 'Nom',
    nameHelp: 'Le nom que vous donnez à l’assistant ; il n’en a pas tant que vous ne lui en donnez pas. Dites son nom puis « pause » pour le mettre en veille, et son nom seul ou suivi de « réveille-toi » pour le réveiller.',
    spellings: 'Autres orthographes du nom',
    spellingsHelp: 'Si la reconnaissance vocale écrit le nom à sa façon, ajoutez cette orthographe ici.',
    acknowledgements: 'Le dire en se mettant en veille et au réveil',
    greeting: 'Dire bonjour au lancement',
    greetingHelp: 'Au démarrage de Clone Studio, l’assistant charge sa voix et dit « Bonjour ! Comment puis-je vous aider ? » : sa première réponse arrive plus vite.',
    interpreter: 'Comprendre les demandes avec un modèle d’IA rapide',
    interpreterHelp: 'Chaque demande est d’abord lue par un petit modèle rapide (Haiku de Claude Code, sur votre abonnement) qui choisit ce que Clone Studio doit faire ; l’application vérifie puis agit. Désactivé : les demandes sont lues comme avant.',
    atLaunchHelp: 'Le micro s’ouvre au démarrage de Clone Studio, une fois l’assistant configuré.',
    otherSoundsHelp: 'Sur haut-parleurs, ce que jouent les autres programmes (une vidéo, un message vocal) est retiré du micro comme la voix de l\'assistant, pour qu\'il ne soit pas pris pour votre parole. Windows uniquement.',
    sttModel: 'Modèle de transcription',
    defaultVoiceModel: 'Modèle des nouvelles voix',
    notInstalled: 'Non installé.',
    notApplicable: 'Ce modèle n’a pas ce réglage.',
    regenerateOnly: 'Il ne peut qu’être remplacé.',
    localApiConfirm: 'Les agents de cet ordinateur pourront parler avec vos voix, transcrire de l’audio et vous demander de cloner des voix.',
    save: 'Enregistrer',
    add: 'Ajouter',
    remove: 'Retirer',
    confirmTitle: 'Confirmer ?',
    confirm: 'Continuer',
    notNow: (reason: string) => `Indisponible pour l’instant : ${reason}`,
    reasons: {
      'no-voice': 'Aucune voix ne parle encore cette langue.',
      'main-language': 'La voix principale parle cette langue.',
      'automatic': 'Faite par l’application avec la voix de l’assistant ; rien à régler.',
      'page-bar': 'Choisi site par site avec « Rester connecté » dans la barre de la page.',
      'guides-files': 'Modifiés comme fichiers dans le dossier des guides ; les changements s’appliquent à la requête suivante.',
      'language-files': 'Corrigées comme fichiers dans le dossier des langues ; les changements s’appliquent en quelques secondes.',
      'recorded-by-voice': 'Enregistrez-la avec « Enregistrer ma voix ».',
      'state': 'C’est l’état actuel du filtre.',
      'record-first': 'Enregistrez d’abord votre voix.',
      'no-print': 'Il n’y a pas d’empreinte de voix.',
    },
    userOnly: 'Vous seul pouvez changer ce réglage ; l’assistant ne le peut pas.',
    changeFailed: 'Le changement n’a pas été fait.',
    loadError: 'Impossible de lire les réglages.',
    privacyAgreed: 'Vous avez accepté d’envoyer ces données.',
    showDetails: 'Afficher les réglages',
    retry: 'Réessayer',
    blocked: (reason: string) => `L’assistant ne peut pas répondre : ${reason}`,
    railAsleep: 'Mains libres : en veille, n’écoute que son nom',
    agentSettings: 'Lire vos réglages et changer ceux de voix et de présentation : jamais les clés, les services, la confidentialité, les périphériques ni les modèles.',
  },
  developer: {
    title: "Mode développeur",
    help: "Choisir le dépôt ouvre une branche dédiée dans ce même dossier. L’assistant et ton éditeur partagent les fichiers, y compris les modifications en cours. Le code consulté peut être transmis à Codex.",
    choose: "Choisir le dépôt Clone Studio",
    close: "Quitter le mode développeur",
    launch: "Compiler et lancer la version de test",
    building: "Compilation en cours…",
    launched: "Version de test lancée.",
    runHelp: "Le lancement exécute le code du dépôt sur ton ordinateur avec un dossier de données dédié.",
  },
  /** "My voice": the owner's name, voice print and voice filter (Assistant settings). */
  owner: {
    section: "Ma voix",
    filterSection: "Filtre de voix",
    filterOff: "Désactiver le filtre de voix",
    name: "Votre prénom",
    nameHelp: "L’assistant vous appelle par ce prénom.",
    voicePrint: "Empreinte de voix",
    recorded: "Enregistrée",
    notRecorded: "Non enregistrée",
    assistantPrint: "Empreinte de la voix de l’assistant",
    assistantPrintNames: {recorded: "Enregistrée", pending: "En attente", unavailable: "Indisponible"},
    assistantPrintOn: (date: string) => `Enregistrée le ${date}. L’assistant connaît sa propre voix et ne prend pas son écho pour la vôtre.`,
    printOn: (date: string, model: string) => `Enregistrée le ${date}, modèle ${model}.`,
    printWaiting: (date: string) => `Enregistrée le ${date} ; en attente du modèle de reconnaissance du locuteur.`,
    printKept: (date: string, model: string) => `Enregistrée le ${date}, modèle ${model} : conservée, utilisée de nouveau quand le filtre est activé.`,
    voiceGate: "N’écouter que ma voix",
    voiceGateHelp: "L’assistant n’écoute alors que votre voix : les phrases des autres sont ignorées, y compris quand elles tentent de l’interrompre. C’est un filtre, pas un verrou : un enregistrement de votre voix passerait, et parfois une voix très proche. Votre empreinte reste sur cet ordinateur, n’est jamais envoyée à un assistant ou un service, et aucun outil ne peut la lire.",
    gateState: "Filtre de voix",
    gateHelp: {
      on: "Actif : seule votre voix parvient à l’assistant ; les autres voix sont ignorées.",
      'off-disabled': "Désactivé : vous l’avez coupé.",
      'off-no-profile': "Désactivé : enregistrez d’abord votre voix.",
      'off-no-model': "Désactivé : votre voix est enregistrée ; le filtre s’activera quand le modèle de reconnaissance du locuteur sera installé.",
      'off-needs-reenrolment': "Désactivé : le modèle de reconnaissance a changé ; enregistrez de nouveau votre voix.",
      'off-assistant-voice-is-yours': "Désactivé : l’assistant parle avec un clone de votre propre voix, il ne pourrait pas distinguer son écho de vous. Choisissez une autre voix d’assistant pour retrouver le filtre.",
      'off-enrolling': "Désactivé pendant l’enregistrement de votre voix.",
    },
    gateNames: {
      on: "Actif",
      'off-disabled': "Désactivé",
      'off-no-profile': "Désactivé : pas d’empreinte",
      'off-no-model': "Désactivé : en attente du modèle",
      'off-needs-reenrolment': "Désactivé : réenregistrez votre voix",
      'off-assistant-voice-is-yours': "Désactivé : la voix de l’assistant est la vôtre",
      'off-enrolling': "Désactivé pendant l’enregistrement",
    },
    strictness: "Exigence",
    strictnessHelp: "Souple laisse passer plus de vos phrases dans le bruit ; strict refuse plus souvent une voix proche.",
    strictnessNames: {lenient: "Souple", balanced: "Équilibré", strict: "Strict"},
    recordVoice: "Enregistrer ma voix",
    recordHelp: "Une trentaine de secondes de courtes phrases à lire, sur la scène de l’assistant.",
    deleteVoicePrint: "Supprimer mon empreinte de voix",
    replay: "Rejouer l’initialisation",
    replayHelp: "Montre de nouveau les étapes du premier lancement : la langue de l’interface, les modèles (ceux déjà installés ne sont pas retéléchargés), le test audio, le choix de l’intelligence, votre prénom, la voix de l’assistant et l’enregistrement de votre voix. Modèles, voix et réglages sont gardés. Pour essayer une vraie installation depuis zéro sans toucher à vos données, lancez l’application avec --first-run.",
    replayConfirm: "Les étapes du premier lancement vont être montrées de nouveau, en commençant par l’écran d’installation. Rien n’est supprimé : modèles, voix et réglages restent. Les rejouer ?",
  },
  storage: {
    section: "Dossier des modèles",
    folder: "Dossier des modèles",
    folderHelp: "Où sont gardés les modèles téléchargés, les environnements Python, les moteurs et les caches : ils prennent plusieurs gigaoctets. Vide : dans le dossier de données de l'application. Un autre dossier (vide, par exemple sur un autre disque) s'applique au prochain démarrage de Clone Studio : ils y sont déplacés et l'application les retrouve depuis son dossier de données comme avant. Vos voix, enregistrements et réglages restent dans le dossier de données.",
    location: "Où ils sont maintenant",
    inDataFolder: (p: string) => `Dans le dossier de données de l'application : ${p}.`,
    inModelsFolder: (p: string) => `Dans votre dossier des modèles : ${p}.`,
    inSharedFolder: (p: string) => `Dans le dossier partagé par tous les comptes de cet ordinateur : ${p}.`,
    installedIn: (p: string) => `Installé dans ${p}`,
    free: (gb: string) => `${gb} Go libres sur ce disque.`,
    moved: (mb: string) => `Déplacés à ce démarrage : ${mb} Mo.`,
    refused: (why: string) => `Non déplacés à ce démarrage : ${why}.`,
    pending: "Un changement attend le prochain démarrage.",
    restart: "Redémarrer Clone Studio pour les déplacer maintenant",
    restartTitle: "Redémarrer pour déplacer les modèles ?",
    restartBody: "Clone Studio se ferme puis se rouvre ; à son démarrage, les modèles, environnements Python et moteurs sont déplacés dans le dossier choisi. Un déplacement vers un autre disque peut prendre plusieurs minutes.",
    restartConfirm: "Redémarrer maintenant",
    firstRun: "Pas en mode premier lancement : les données de test gardent leurs modèles dans leur propre dossier.",
    lowSpace: (free: string, need: string) => `Seulement ${free} libres sur ce disque pour environ ${need} à télécharger. Vous pouvez garder les modèles dans un dossier vide sur un autre disque.`,
    placeholder: "Dossier, par exemple D:\\Modeles",
    use: "Utiliser ce dossier",
    willRestart: "Clone Studio redémarre pour l'utiliser, puis vous pourrez installer.",
  },
  webAccess: {
    privacySection: 'Noms envoyés aux modèles d’IA',
    privacyNames: 'Noms lus par les modèles d’IA',
    privacyNamesHelp: 'Les noms que Clone Studio connaît (vos voix, les discussions qu’il a ouvertes, les contacts d’un fichier, votre prénom) parviennent aux modèles d’IA sous forme de pseudonymes (P1, D1) ; l’application remet les vrais noms dans ce qui est affiché et dit. Vrais noms pour le modèle local : ils ne sont envoyés qu’au modèle de cet ordinateur ; Claude, ChatGPT, Gemini, un point d’accès personnalisé et les agents en ligne de commande reçoivent toujours des pseudonymes. Les noms que l’application ne connaît pas (dans un message ou une page) ne sont pas remplacés.',
    privacyLevels: {strict: 'Pseudonymes uniquement', 'local-model': 'Vrais noms pour le modèle local'},
    section: 'Accès au web',
    web: 'Laisser l’assistant chercher sur le web',
    webHelp: 'Quand une question demande une information récente, l’assistant cherche sur le web et lit des pages, puis répond brièvement ; demandez-lui les sources pour les voir. Ce qui quitte cet ordinateur : les recherches et l’adresse des pages lues (jamais votre audio, vos voix ni vos clés). Avec Claude ou ChatGPT (API), la recherche se fait sur les serveurs d’Anthropic ou d’OpenAI, qui la facturent à chaque recherche ; avec Claude Code ou Codex, elle passe par votre abonnement ; avec le modèle local, l’application cherche elle-même (Wikipédia, ou le service ci-dessous) et télécharge les pages depuis cet ordinateur. Les pages sont lues comme des informations, jamais comme des instructions.',
    searchUrl: 'Service de recherche pour le modèle local (SearXNG)',
    searchUrlHelp: 'Le modèle local et un point d’accès personnalisé n’ont pas de recherche web à eux : sans adresse ici, ils ne cherchent que dans Wikipédia (et peuvent lire toute page publique). Indiquez une instance SearXNG que vous gérez ou en qui vous avez confiance (son format JSON doit être activé) pour chercher dans tout le web. Vos recherches lui sont envoyées.',
    downloads: 'Mémoire des téléchargements',
    downloadsMax: 'Espace gardé pour les vidéos téléchargées',
    downloadsMaxHelp: 'L’audio des vidéos que vous donnez et les voix qui en ont été isolées sont gardés : le même lien n’est ni téléchargé ni traité de nouveau, l’application demande s’il faut le reprendre. Au-delà de cette taille, les vidéos utilisées le moins récemment sont supprimées. Les fichiers enregistrés dans vos dossiers sont mémorisés mais jamais supprimés d’ici.',
    downloadsClear: 'Vider la mémoire des téléchargements',
    hfSection: 'Hugging Face',
    hfToken: 'Jeton Hugging Face',
    hfTokenHelp: 'Certains fichiers de modèles sont protégés sur Hugging Face : leurs auteurs demandent d’accepter leurs conditions avec votre compte Hugging Face (le clonage de Pocket TTS). Acceptez-les sur la page du modèle, créez un jeton de lecture dans vos réglages Hugging Face et collez-le ici. Gardé dans le fichier des réglages, lisible par vous seul ; envoyé seulement à huggingface.co, jamais à l’assistant.',
    hfImport: 'Utiliser le jeton enregistré par le CLI Hugging Face sur cet ordinateur',
    hfImportHelp: 'Lit une fois, maintenant, le fichier de jeton de l’outil en ligne de commande Hugging Face (hf auth login) et l’enregistre ici. Jamais lu autrement.',
    voiceFollows: 'Voix pour une autre langue',
    voiceFollowsAsk: 'Demander une fois par langue',
    voiceFollowsAlways: 'Utiliser la voix de cette langue',
    voiceFollowsNever: 'Toujours la voix principale',
    voiceFor: (lang: string) => 'Voix quand je parle ' + lang + '',
    voiceForMain: 'Garder la voix principale',
    voiceForAuto: 'Demander (automatique)',
    voicesPerLanguage: 'Voix par langue',
    voiceForGone: 'Voix plus disponible',
    voiceForOffersDefault: 'propose une voix toute prête',
    voicesNone: (n: number) => n === 1 ? 'Une langue n’a pas encore de voix : clonez ou ajoutez une voix dans cette langue pour la choisir ici.' : `${n} langues n’ont pas encore de voix : clonez ou ajoutez une voix dans l’une d’elles pour la choisir ici.`,
    voicesNoneTip: (names: string) => `Pas encore de voix : ${names}`,
    voiceFollowsHelp: 'Quand une réponse est dans une autre langue que celle de la voix principale, Clone Studio demande une fois s’il faut la dire avec une voix de cette langue (ou le fait toujours, ou jamais). La voix principale reste votre choix et revient avec sa langue.',
    webSessions: 'Sites où vous restez connecté',
    webSessionsForget: 'Oublier toutes les sessions des sites',
    webSessionsForgetTitle: 'Oublier toutes les sessions des sites ?',
    webSessionsForgetBody: 'Chaque session de site gardée est supprimée de cet ordinateur (cookies, données du site et sa clé) : vous vous reconnecterez sur ces sites.',
    webSessionsForgetConfirm: 'Les oublier',
    webSessionsHelp: 'Désactivé par défaut : chaque site s’ouvre dans une vue privée et vous oublie à la fermeture de la page. Pour un site que vous choisissez (« Rester connecté » dans la barre de la page), Clone Studio garde sa session sur cet ordinateur : ses cookies et ses données, dans un espace à part qu’aucun autre site ni l’app ne voient, et sa clé de chiffrement dans le dossier de données de l’app. Toute personne utilisant cette session du Mac et Clone Studio peut alors ouvrir ce site connectée. Oubliez-en une dans la barre de la page sur ce site, ou toutes ici.',
    downloadsClearTitle: 'Vider la mémoire des téléchargements ?',
    downloadsClearBody: 'L’audio téléchargé des vidéos et leurs voix isolées sont supprimés, et le souvenir des téléchargements web est oublié. Les fichiers enregistrés dans vos dossiers et les voix déjà clonées restent.',
    downloadsClearConfirm: 'Vider',
    guides: 'Guides de tâches',
    guidesList: 'Vos guides de tâches',
    guidesListHelp: 'Des fichiers texte, dans le dossier des guides, qui disent à l’assistant comment faire une tâche sur un site (par exemple un message vocal sur WhatsApp Web) ; modifiez-les sans recompiler l’app, le README explique le format. Un guide n’est utilisé que si la page affichée ou vos mots lui correspondent. Les guides orientent seulement l’assistant : le consentement, les confirmations et les autres règles de sécurité de l’app restent appliqués.',
    guidesOpenFolder: 'Ouvrir le dossier des guides',
    languages: 'Langues',
    languagesList: 'Langues',
    languagesListHelp: 'Ce que l’app affiche, dit et reconnaît dans chaque langue : relu par des personnes ou écrit par un programme, et la part des textes et des mots que chaque langue possède (l’anglais sert pour le reste). Corrigez un mot ou un texte sans recompiler : un fichier dans le dossier des langues remplace celui fourni, clé par clé (le README explique le format). Les instructions de l’assistant et les règles de sécurité n’y sont jamais lues.',
    languagesOpenFolder: 'Ouvrir le dossier des langues',
  },
  channels: {
    telegramSection: "Bot Telegram",
    telegramEnabled: "Activer le bot Telegram pour les tâches dev",
    telegramEnabledHelp: "Utilise un long-polling HTTPS sortant (aucun port entrant ouvert) pour envoyer les rapports de tâches et recevoir les réponses ou notes vocales de votre compte Telegram épinglé.",
    telegramBotToken: "Jeton du bot Telegram",
    telegramBotTokenHelp: "Jeton fourni par BotFather. Stocké dans le fichier de réglages lisible par vous seul ; jamais journalisé ni transmis aux modèles.",
    telegramAllowedUserId: "ID utilisateur Telegram autorisé",
    telegramAllowedUserIdHelp: "Seuls les messages et validations provenant de cet identifiant numérique Telegram sont acceptés ; tous les autres expéditeurs sont ignorés.",
    telegramChatId: "ID de discussion Telegram",
    telegramChatIdHelp: "Identifiant de la discussion ou du groupe privé Telegram où sont envoyés les rapports et demandes de validation.",
    telegramTest: "Envoyer un message de test",
    telegramTestHelp: "Envoie un message de vérification dans la discussion Telegram configurée.",
    voiceSummaries: "Joindre un résumé vocal Ogg/Opus aux notifications distantes",
    voiceSummariesHelp: "Synthétise un court résumé parlé avec la voix de votre assistant et le joint en note vocale Ogg/Opus aux notifications Telegram et Discord.",
    discordSection: "Bot Discord",
    discordEnabled: "Activer le bot Discord pour les tâches dev",
    discordEnabledHelp: "Se connecte en sortant au WebSocket Discord Gateway (aucun port entrant ouvert), crée un fil par tâche et accepte les réponses ou validations de votre identifiant Discord épinglé.",
    discordBotToken: "Jeton du bot Discord",
    discordBotTokenHelp: "Jeton issu du Discord Developer Portal. Stocké dans le fichier de réglages lisible par vous seul ; jamais journalisé ni transmis aux modèles.",
    discordAllowedUserId: "Votre identifiant personnel Discord",
    discordAllowedUserIdHelp: "Utilisez votre propre compte Discord. Seul ce compte pourra répondre au bot et valider ses demandes. Le guide peut retrouver cet identifiant pour vous.",
    discordChannelId: "Salon Discord",
    discordChannelIdHelp: "Le bot publiera les rapports et les fils de discussion dans ce salon.",
    discordTest: "Envoyer un message de test",
    discordTestHelp: "Envoie un message de vérification dans le salon Discord configuré.",
    missingConfig: "Enregistrez d’abord le jeton du bot et l’identifiant de destination.",
  },
};
