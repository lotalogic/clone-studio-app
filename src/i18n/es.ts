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

// Neutral Spanish with "tú", avoiding words that differ between Spain and
// Latin America (equipo rather than ordenador or computadora).
export const es: Strings = {
  runtimes: {
    title: 'Común',
    hint: 'Los motores en los que funcionan los modelos, compartidos por varios modelos: cuál ejecuta cada modelo, su versión y compilación, y cuándo se descarga.',
    zonosTag: 'ZONOS nativo',
    tagTitle: (name) => `Funciona en ${name}`,
    processor: 'Procesador',
    state: {
      'in-app': 'Parte de la aplicación',
      bundled: 'Incluido con la aplicación',
      installed: 'Instalado',
      installing: 'Descargando',
      'to-download': 'Por descargar',
      'with-model': 'Con su modelo',
      failed: 'Error',
      unavailable: 'No disponible aquí',
    },
    delivery: {
      'in-app': 'Parte de la aplicación: nada que descargar.',
      bundled: 'Incluido con la aplicación, se instala con su modelo.',
      'at-launch': 'Se descarga en segundo plano al iniciar la aplicación, sea cual sea el modelo de voz elegido.',
      'with-model': 'Se descarga con el primer modelo que lo necesita.',
    },
    runs: (models) => `Ejecuta ${models}.`,
    speechToText: 'Ejecuta el reconocimiento de voz, todos los modelos.',
    assistant: 'Ejecuta el modelo local del asistente.',
    inSize: 'Incluido en el tamaño de cada modelo',
    untested: 'Fijado, aún no probado en este tipo de ordenador.',
    untestedShort: 'no probado aquí',
    forChoice: 'Usado por su elección',
    buildLabel: 'Compilación',
    setting: 'Compilación de audio.cpp',
    auto: (build) => `Automático (recomendado: ${build})`,
    cpuOption: (build) => `Solo procesador (${build})`,
    unsuited: 'Este ordenador no cumple sus requisitos: probablemente fallará y luego funcionará en el procesador.',
    unsuitedShort: 'fallo probable',
    refused: (backend) => `${backend} falló en este ordenador: funciona en el procesador.`,
    refusedBefore: (backend) => `${backend} ya falló en este ordenador: funcionaría en el procesador.`,
    choiceUnknown: 'La compilación elegida antes no existe en este ordenador: se usa la automática.',
    changeError: 'No se pudo cambiar la compilación',
    failedRetry: 'Se vuelve a intentar en el próximo inicio y con el primer modelo que lo necesite.',
    progress: (done, total) => `${done} de ${total}`,
    dependencyTitle: (name) => `Se instala con este modelo, antes que él: ${name}`,
  },

  app: {
    name: 'Clone Studio',
    loading: 'Cargando…',
    loadErrorTitle: 'No se pudo iniciar Clone Studio',
    retry: 'Reintentar',
    firstRunBanner: "Modo primer inicio (datos de prueba)",
    firstRunHint: "La aplicación funciona como una instalación nueva, en una carpeta de prueba; sus datos reales no se usan.",
  },

  uiLanguage: {
    section: 'Interfaz',
    label: 'Idioma de la interfaz',
    help: 'El idioma de los menús, botones y mensajes de esta ventana. El idioma del asistente y el de cada voz se eligen por separado.',
    auto: (name) => `Seguir el sistema (${name})`,
    settingsTitle: 'Ajustes',
    overridden: (name) =>
      `${name} en esta sesión: Clone Studio se inició con un idioma forzado (--lang o CLONE_STUDIO_LANG). La opción de abajo se aplicará en el próximo inicio sin él.`,
    firstRun: 'Idioma',
    applying: 'Cambiando el idioma…',
  },

  languageNames: {
    fr: 'Francés',
    en: 'Inglés',
    de: 'Alemán',
    es: 'Español',
    it: 'Italiano',
    pt: 'Portugués',
    nl: 'Neerlandés',
  },

  steps: {
    label: 'Progreso de la configuración',
    setup: 'Instalación',
    audio: 'Audio',
    assistant: 'Asistente',
    stepOf: (n, total) => `Paso ${n} de ${total}`,
  },

  common: {
    back: 'Atrás',
    continue: 'Continuar',
    cancel: 'Cancelar',
    close: 'Cerrar',
    retry: 'Reintentar',
    save: 'Guardar',
    ok: 'Aceptar',
    errorTitle: 'Algo ha salido mal',
  },

  nav: {
    label: 'Navegación principal',
    voices: 'Voces',
    generate: 'Generar',
    models: 'Modelos',
    assistant: 'Asistente',
    projects: 'Proyectos',
    pendingRequests: (n) =>
      n === 1 ? '1 petición de clonación pendiente' : `${n} peticiones de clonación pendientes`,
    artifacts: 'Artefactos',
    /** The categories of Models, entries under it. */
    modelsTts: 'Síntesis de voz',
    modelsStt: 'Reconocimiento de voz',
    modelsBrain: 'Inteligencia',
    modelsCleaning: 'Limpieza de audio',
    modelsVoiceDetection: 'Detección de voz',
    audioSettings: 'Ajustes de audio',
    handsFreeOn: 'Manos libres: el micrófono está abierto',
    handsFreePaused: 'Manos libres en pausa',
    busyTitle: 'Un momento, por favor',
    busy: {
      recording: 'Hay una grabación en curso. Detenla antes de salir de esta página.',
      importing:
        'Se está importando el audio del vídeo. Espera a que termine o ' +
        'cancélalo antes de salir de esta página.',
      transcribing: 'El reconocimiento de voz está en marcha. Terminará en un momento.',
      cloning:
        'Se está creando una voz. Podrás salir de esta página cuando esté lista.',
      generating:
        'Se está generando un audio. Podrás salir de esta página cuando esté listo.',
      answering:
        'El asistente está respondiendo. Espera a que termine, o pulsa ' +
        'Detener antes de salir de esta página.',
    },
  },

  setup: {
    title: 'Preparar Clone Studio',
    sections: {
      hearing: {title: 'Reconocimiento de voz'},
      speaking: {title: 'Síntesis de voz'},
      recognition: {title: 'Reconocimiento de su voz'},
      tools: {title: 'Herramientas de audio'},
    },
    audio: 'Audio',
    video: 'Vídeo',
    comingSoon: 'Próximamente',
    optional: 'Opcional',
    stepNames: {
      'voice-model': 'Modelo de voz',
      'whisper-model': 'Modelo de reconocimiento de voz Whisper',
      'speaker-model': 'Modelo de reconocimiento del hablante',
      'diarizer-model': 'Modelo de separación de hablantes',
    },
    totalTitle: 'Total por descargar',
    status: {
      pending: 'En espera',
      running: 'En curso',
      done: 'Listo',
      error: 'Error',
    },
    alreadyInstalled: 'Ya instalado',
    forceDownload: 'Volver a descargar los modelos',
    forceDownloadTitle: 'Ignorar los modelos ya descargados en este equipo y descargarlos de nuevo desde Internet',
    start: 'Descargar e instalar',
    cancel: 'Cancelar',
    cancelling: 'Cancelando…',
    cancelled:
      'Se canceló la instalación. Las descargas se reanudarán donde se quedaron.',
    retry: 'Reintentar',
    retryHint: 'Las descargas se reanudan donde se quedaron.',
    allDone: 'Todo está instalado.',
    continue: 'Continuar',
    bytes: (done, total) => `${done} de ${total}`,
    licence: (spdx) => `Licencia ${spdx}`,
    licenceTitle: 'Abrir la página de la licencia en el navegador',
    codeLicence: (spdx) => `Código: ${spdx}`,
    speakerLater: 'Opcional: todo lo demás funciona sin él. Puede instalarlo más tarde desde Modelos.',
    diarizerWhat: 'separa las voces que se superponen',
    diarizerLater: 'Opcional: todo lo demás funciona sin él. El aislamiento de voces lo volverá a ofrecer si hace falta.',
    installInstead: (name, size) => `Instalar ${name} en su lugar (${size})`,
    fallbackHint: (model, other) =>
      `No se pudo instalar ${model} en este ordenador. Puede instalar ${other} en su lugar: tiene voces listas, y ${model} se podrá añadir más tarde desde Modelos.`,
    /** The speech-to-text choice (a machine with none installed). */
    sttHint: 'Transcribe lo que dice. Los tres modelos propuestos son los indicados para su idioma; podrá elegir otro más tarde en Modelos.',
    sttOthers: 'Otros',
    sttOthersLabel: 'Otro modelo de reconocimiento de voz',
    voiceOthersLabel: 'Otro modelo de síntesis de voz',
    noCloning: 'sin clonación de voz',
    noCloningTitle: 'Este modelo solo habla con sus voces predefinidas: no puede clonar una voz.',
    runsOnGpu: (backend) => `GPU (${backend})`,
    runsOnGpuTitle: 'Funciona en la tarjeta gráfica de este ordenador.',
    runsOnCpu: 'solo procesador',
    runsOnCpuTitle: 'En este ordenador funciona en el procesador, sin la tarjeta gráfica: más lento.',
    noRuntime: 'no disponible en este ordenador',
    noRuntimeTitle: 'Todavía nada hace funcionar este modelo en este sistema.',
    runtimeUntested: 'La variante de su motor para este ordenador aún no se ha probado.',
    gpuMemoryShort: (need) => `Necesita unos ${need} de memoria de vídeo, más de la que tiene esta tarjeta gráfica.`,
    memoryNeed: (size) => `memoria: unos ${size}`,
    sttMadeFor: (lang) => `Hecho para ${lang}`,
    sttGeneral: 'General y multilingüe',
    sttOther: (lang) => `No para ${lang}`,
    sttLanguages: (n) => `${n} idiomas`,
    sttAnyLanguage: 'Un centenar de idiomas',
    sttTooLarge: (need, available, total) => `Demasiado grande para este ordenador: necesita unos ${need}, ${available} disponibles (${total} en total).`,
    sttTooLargeTotal: (need, total) => `Demasiado grande para este ordenador: necesita unos ${need}, ${total} en total.`,
    sttTooLargeShort: 'Demasiado grande para este ordenador',
    sttCaution: {'may-answer': 'Puede responder a lo dicho en lugar de transcribirlo (una pregunta u orden corta): poco adecuado para órdenes por voz.'},
  },

  /** The install page's choice of the default voice (Kokoro's ready-made voices). */
  voiceChoice: {
    label: 'Voz predeterminada',
    hint: 'El asistente habla con ella y Generar la propone. Puede cambiarla en cualquier momento.',
    listen: 'Escuchar',
    stop: 'Detener',
    preparing: 'Preparando…',
    listenLabel: (name: string) => `Escuchar ${name}`,
    current: 'Voz actual',
    otherLanguages: 'Otros idiomas',
    gender: {female: 'Voz femenina', male: 'Voz masculina'} as Record<string, string>,
    noVoiceForLanguage: (language: string) => `Todavía no hay ninguna voz lista en ${language}: se ofrecen las inglesas. Más adelante podrá clonar una voz en ${language}.`,
    limited: 'Utilizable con limitaciones: algunas palabras se pronuncian mal.',
    siwisCredit: 'Entrenada con el corpus SIWIS (CC BY 4.0): cítelo cuando publique audio hecho con esta voz.',
    playFailed: (error: string) => `No se pudo reproducir la muestra. ${error}`,
    loadError: 'No se pudieron listar las voces.',
    saving: 'Guardando…',
    currentNamed: (name) => `Voz actual: ${name}`,
    languageLabel: 'Idioma de la voz',
  },

  voiceCredits: {
    link: 'Créditos',
    title: 'Créditos de las voces predeterminadas',
    lead: 'Cada voz predeterminada se calcula a partir de una grabación pública; la aplicación no incluye ninguna grabación. Sus licencias piden estos créditos.',
    source: 'Fuente',
  },

  /** The wizard's last page: use the assistant, and if so its language model. */
  assistantStep: {
    title: '¿Usar el asistente?',
    /** Said by the assistant's voice on the page, and written under its animation. */
    intro: 'Por ahora no tengo inteligencia. Si lo desea, puede conectarme a un modelo de IA para que me convierta en su asistente.',
    lead: 'El asistente es un asistente de voz: responde en voz alta y puede manejar la aplicación por usted (voces, generación, ajustes). Necesita un modelo de lenguaje: un agente de línea de comandos como Claude Code o Codex con su propia suscripción, una clave de API o un modelo en este ordenador.',
    label: 'Usar el asistente',
    yes: 'Sí',
    yesHint: 'Elija ahora su modelo de lenguaje.',
    no: 'No',
    noHint: 'Voces, Generar y Modelos funcionan sin él. Abra Asistente cuando quiera configurarlo.',
    finish: 'Terminar',
    waiting: 'Elija un modelo de lenguaje arriba, o responda «No».',
    nameLabel: '¿Cómo quiere llamar al asistente?',
    nameHint: 'Dirá este nombre para hablarle, dormirlo y despertarlo.',
    /** The name offered for the assistant, by its voice's gender (a name typed by the user wins). */
    defaultName: {female: 'Emma', male: 'Ted'},
    introPreparing: 'Preparando la voz…',
    nameContinue: 'Continuar',
    nameInvalid: 'Un nombre tiene de 1 a 24 letras (espacios, guiones y apóstrofos en el interior).',
  },

  audio: {
    systemVolume: 'Volumen de salida del sistema',
    title: 'Comprueba el micrófono y los altavoces',
    lead:
      'Elige los dispositivos y habla con normalidad. La barra debe entrar ' +
      'bien en la zona verde sin llegar a la roja.',
    input: 'Micrófono',
    output: 'Altavoces o auriculares',
    systemDefault: 'Predeterminado del sistema',
    systemDefaultNamed: (name) => `Predeterminado del sistema (${name})`,
    testSound: 'Reproducir sonido de prueba',
    testSoundPlaying: 'Reproduciendo…',
    meterLabel: 'Nivel del micrófono',
    clip: 'Saturado',
    devicesError: 'No se pudieron obtener los dispositivos de audio.',
    monitorError: 'No se pudo abrir el micrófono.',
    continue: 'Continuar',
    settingsTitle: 'Ajustes de audio',
    fallbackInput: (chosen: string, using: string) => `${chosen} no está disponible: se escucha con ${using} por ahora.`,
    fallbackOutput: (chosen: string, using: string) => `${chosen} no está disponible: se reproduce en ${using} por ahora.`,
    fallbackHint: 'No disponible: se usa el dispositivo predeterminado',
    fallbackRetry: 'Reintentar',
    chosenInput: 'El micrófono elegido',
    chosenOutput: 'La salida elegida',
  },

  stages: {
    'starting-engine': 'Iniciando el motor de voz',
    'loading-model': 'Cargando el modelo de voz',
    transcribing: 'Transcribiendo la grabación',
    cloning: 'Creando el perfil de voz',
    generating: 'Generando la voz',
  },

  voices: {
    title: 'Voces',
    voiceHint: 'Di: «clona mi voz» o «clona la voz de esta nota de voz».',
    lead:
      'Cada voz se clona a partir de una grabación corta. Crea todas las que ' +
      'quieras y elige una al generar.',
    newVoice: 'Nueva voz',
    listLabel: 'Tus voces',
    meta: (language, date) => `${language} · creada el ${date}`,
    modelTitle: 'Modelo de voz',
    /** The tag of the assistant's voice, listed first. */
    assistantVoice: 'Voz del asistente',
    sectionCount: (n: number) => `${n} modelos`,
    renameSection: 'Renombrar todas las voces con este nombre',
    renameSectionLead: (models: string) => `Se renombran todas las voces con este nombre: ${models}.`,
    conflictTitle: (name: string) => `«${name}» ya existe`,
    conflictLead: (name: string) =>
      `Ya existe una voz llamada «${name}» con los modelos siguientes. La nueva voz puede reemplazarla, o pueden conservarse ambas con otro nombre.`,
    conflictLine: (model: string, language: string) => `${model} · ${language}`,
    conflictAssistant: 'Es la voz con la que habla el asistente: hablará con la nueva.',
    conflictJoins: (models: string, name: string) => `Esto añade ${models} a «${name}».`,
    conflictCheck:
      'Quiero reemplazarla: su grabación y su perfil se sustituyen por los nuevos; sus ajustes y el audio generado se conservan.',
    conflictOverwrite: 'Sobrescribir',
    conflictKeepBoth: 'Conservar ambas (elegir otro nombre)',
    conflictAnotherName: 'Elija otro nombre para la nueva voz.',
    makeAgainReplaces: (models: string) =>
      `Este nombre ya existe con ${models}: volver a crearla reemplaza esa voz.`,
    rename: 'Cambiar nombre',
    renameTitle: 'Cambiar el nombre de la voz',
    delete: 'Eliminar',
    deleteTitle: (name) => `¿Eliminar «${name}»?`,
    deleteBody:
      'Una voz eliminada no se puede volver a crear exactamente igual, ni ' +
      'siquiera con una nueva grabación de la misma persona. Los audios ya ' +
      'generados con ella se conservan.',
    deleteConfirm: 'Eliminar la voz',
    makeAgain: 'Rehacer con otros modelos',
    makeAgainTitle: (name) => `Rehacer «${name}»`,
    makeAgainLead: 'A partir de la grabación guardada con esta voz, se crea una voz nueva con cada modelo marcado. Esta voz queda como está.',
    makeAgainNone: 'Ningún otro modelo instalado puede crear esta voz.',
    makeAgainTranscript: 'Texto de la grabación (revísalo)',
    makeAgainConsent: 'Tengo el consentimiento de la persona a quien pertenece esta voz.',
    makeAgainGo: (n) => (n === 1 ? 'Crear la voz' : `Crear ${n} voces`),
    madeIn: (name, model, secs) => `${name} · ${model} · creada en ${secs} s`,
    notMade: (model, error) => `${model}: no creada. ${error}`,
    deleteOriginal: 'Eliminar la grabación original',
    deleteAssistantVoice: 'Es la voz del asistente: elija otra voz para él antes de eliminar esta.',
    deleteOriginalTitle: (name) => `¿Eliminar la grabación de «${name}»?`,
    deleteOriginalBody: 'La voz y su perfil se conservan, pero ya no podrá rehacerse con otros modelos.',
    deleteOriginalConfirm: 'Eliminar la grabación',
    originalKept: (secs) => `Grabación original guardada (${secs})`,
    originalDropped: 'Grabación original no guardada: no puede rehacerse con otros modelos.',
    cloneTime: (secs) => `creada en ${secs} s`,
    emptyTitle: 'Todavía no hay ninguna voz',
    emptyBody:
      'Habla unos diez segundos y Clone Studio aprenderá la voz. Puedes ' +
      'crear varias, en distintos idiomas, y elegir una cada vez que ' +
      'generes.',
    emptyAction: 'Crear una voz',
    sourceVideo: (video, start, end) => `De «${video}», de ${start} a ${end}`,
    sourceFile: (file, start, end) => `De «${file}», de ${start} a ${end}`,
    sourceCleaned: 'limpiada',
    sourceDesigned: (label) => `Voz lista para usar: ${label} · sintética`,
    sourceDefault: (licence) => `Voz predeterminada incluida en la aplicación · ${licence}`,
    creditsEntry: 'Créditos de las voces predeterminadas',
    editFileMissingTitle: 'No se encuentra el archivo',
    editFileMissing: (file, path) =>
      `«${file}» ya no está en ${path}: puede que se haya movido, renombrado o ` +
      'borrado, o que esté en un disco no conectado. Elija de nuevo el archivo ' +
      'para editar el fragmento; los tiempos se conservan.',
    editFileChoose: 'Elegir de nuevo el archivo',
    tuningTitle: 'Ajustes de la voz',
    tuningReset: 'Restablecer',
    tuningNatural: 'ritmo natural',
    editExcerpt: 'Editar el fragmento',
    editExcerptUnavailableTitle: 'No se puede editar el fragmento',
    editExcerptUnavailable: (model) =>
      `Esta voz habla con ${model}, que no está instalado. Instálalo desde ` +
      '«Nueva voz» y después edita el fragmento.',
    loadError: 'No se han podido cargar las voces.',
  },

  voiceName: {
    label: 'Nombre',
    hint: 'Hasta 80 caracteres.',
    required: 'Ponle un nombre a la voz.',
    defaultName: (n) => `Voz ${n}`,
  },

  newVoice: {
    cancel: 'Cancelar',
    discardTitle: '¿Descartar esta voz nueva?',
    discardBody: 'Se perderá la grabación que has hecho.',
    discardBodyVideo: 'Se perderá la selección que has importado.',
    discardConfirm: 'Descartar',
    keepGoing: 'Seguir',
    stepOf: (n, total) => `Nueva voz · paso ${n} de ${total}`,

    detailsTitle: 'Ponle nombre a la voz y elige su idioma y su modelo',
    detailsLead:
      'El nombre solo es para ti, para encontrar la voz más adelante. Puedes ' +
      'cambiarlo cuando quieras.',
    languageLabel: '¿Qué idioma habla esta voz?',
    languageHint:
      'Determina el texto que vas a leer y el idioma del reconocimiento de voz.',
    languageChangeWarning:
      'Si cambias el idioma, se descartará la toma que has grabado.',

    modelCurrent: 'Modelo actual',
    modelNoClone: 'No clona: solo ofrece voces listas para usar',
    modelNeedsToken: 'Clonar necesita un token de Hugging Face',
    modelNeedsTerms: 'Hugging Face rechazó el token para sus archivos de clonación: acepte las condiciones en su página',
    modelEnterToken: 'Introducir el token',
    modelInstallCloning: (s: string) => `Instalar la clonación (${s})`,
    modelLabel: '¿Qué modelo debe crear la voz?',
    modelHint:
      'Cada modelo marcado crea su propia voz a partir de la misma grabación. Una voz queda ligada a su modelo: no podrá pasarse a otro más adelante.',
    modelPickOne: 'Marca al menos un modelo.',
    modelDescriptions: {
      omnivoice: 'Necesita el texto de la grabación, leído o revisado por ti.',
      'zonos3-mini': 'No necesita transcripción: basta con la grabación.',
    },
    modelNonCommercial: 'Solo para uso no comercial',
    modelNotInstalled: 'No instalado',
    modelDownload: (size) => `Descargar (${size})`,
    modelDownloading: (model) => `Descargando ${model}`,
    modelPreparing: 'Preparando la descarga…',
    modelCancelling: 'Cancelando…',
    modelDownloadError: 'La descarga ha fallado.',
    modelLanguageUnsupported: (language) =>
      `No habla ${language.toLocaleLowerCase('es')}.`,
    modelNoneUsable:
      'Ningún modelo instalado habla este idioma. Descarga uno arriba para ' +
      'continuar.',

    recordTitle: 'Graba la voz',
    modeLabel: '¿Cómo quieres grabar?',
    modeScript: 'Leer el texto propuesto',
    modeScriptHint: 'Un texto corto escrito para que se note tu acento.',
    modeFree: 'Hablar libremente',
    modeFreeHint: 'Di lo que quieras; el reconocimiento de voz lo escribe.',
    modeFreeHintNoText: 'Di lo que quieras, como hablas normalmente.',
    modeVideo: 'Desde un enlace de vídeo o audio',
    modeVideoHint:
      'Elige un momento en el que hable la persona. No hace falta ' +
      'micrófono.',
    modeFile: 'Desde un archivo de audio',
    modeFileHint: 'Una grabación, un mensaje de voz o un vídeo de este ordenador.',
    modeDesigned: 'Elegir una voz lista para usar',
    modeDesignedHint: 'Una voz sintética, sin grabación: no imita a nadie.',
    modeDesignedOff: 'Necesita OmniVoice, que no está instalado.',
    linkWayTitle: '¿Qué hacer con este enlace?',
    linkWayIsolate: 'Aislar las voces y elegir una',
    linkWayIsolateHint: 'El asistente separa las voces (música, varias personas) y luego eliges la que quieres clonar.',
    linkWayRange: 'Elegir un fragmento (inicio y final)',
    linkWayRangeHint: 'Indicas el momento en que la persona habla sola, de 3 a 20 segundos.',
    isolateError: 'No se pudo iniciar el aislamiento de una voz.',
    galleryTitle: 'Elija una voz lista para usar',
    galleryLead:
      'Voces descritas a OmniVoice en lugar de grabadas. Escuche algunas y añada la que le guste.',
    gallerySynthetic:
      'Estas voces son sintéticas: no imitan a nadie, así que no hay consentimiento que dar.',
    galleryLicence: 'Los pesos de OmniVoice tienen licencia CC-BY-NC: solo uso no comercial.',
    galleryUnchecked: (language) =>
      `OmniVoice aprendió a describir voces en inglés y en chino. En ${language.toLowerCase()} estas voces no se han comprobado y pueden sonar inestables: escúchelas antes de añadir una.`,
    galleryOmnivoiceOnly: (model) =>
      `Las voces listas para usar son voces de OmniVoice: ${model}, elegido antes, no se usa para esta.`,
    galleryNeedsOmnivoice:
      'Las voces listas para usar necesitan OmniVoice, que no está instalado. Instálelo desde Modelos.',
    galleryListen: 'Escuchar',
    galleryPreparing: 'Preparando…',
    galleryFirstTime: 'La primera escucha de cada voz tarda unos diez segundos.',
    gallerySynthTag: 'Sintética',
    galleryPickFirst: 'Escuche una voz para elegirla.',
    galleryAdd: 'Añadir a mis voces',
    galleryAdding: 'Añadiendo la voz…',
    designLabel: (s) =>
      [
        s.gender === 'female' ? 'Mujer' : 'Hombre',
        s.age &&
          {
            child: s.gender === 'female' ? 'niña' : 'niño',
            teenager: 'adolescente',
            'young-adult': s.gender === 'female' ? 'joven adulta' : 'joven adulto',
            'middle-aged': 'de mediana edad',
            elderly: 'mayor',
          }[s.age],
        s.pitch &&
          {'very-low': 'voz muy grave', low: 'voz grave', moderate: 'voz media', high: 'voz aguda', 'very-high': 'voz muy aguda'}[s.pitch],
      ]
        .filter(Boolean)
        .join(' · '),
    modeChangeTitle: '¿Cambiar el modo de grabación?',
    modeChangeBody: 'Se descartará la toma que has grabado.',
    modeChangeConfirm: 'Descartar y cambiar',
    scriptLead:
      'Busca un lugar tranquilo y lee a tu ritmo habitual, como hablas ' +
      'normalmente. Di los números a tu manera. Lee el texto entero: para ' +
      'la voz se usan más o menos los primeros 10 segundos.',
    scriptLabel: 'Texto para leer',
    freeLead: (language) =>
      `Habla con naturalidad en ${language.toLocaleLowerCase('es')} durante ` +
      '10 a 15 segundos, en un lugar tranquilo, como si hablaras con alguien ' +
      'conocido.',
    freeIdeasTitle: '¿No sabes qué decir? Por ejemplo:',
    freeIdeas: [
      'describe la habitación en la que estás o lo que ves por la ventana;',
      'cuenta qué hiciste el último fin de semana.',
    ],
    consent:
      'Es mi propia voz, o tengo el permiso de la persona que habla para clonarla.',
    consentNeeded: 'Marca la casilla de arriba para empezar a grabar.',
    record: 'Empezar a grabar',
    stop: 'Detener',
    starting: 'Iniciando…',
    recordAgain: 'Volver a grabar',
    listen: 'Escuchar',
    stopListening: 'Detener',
    elapsed: (elapsed, max) => `${elapsed} / ${max}`,
    recordingStatus: 'Grabando',
    takeLength: (d) => `Tu toma: ${d}`,
    trimmed: 'Se han quitado los silencios del principio y del final.',
    cutNote: (kept) =>
      `Para la voz solo se usan los primeros ${kept}: es suficiente y la ` +
      'generación sigue siendo rápida.',
    takeGood: 'Parece utilizable. Escúchala y luego continúa.',
    warnShort: (duration) =>
      `Esta toma solo dura ${duration}. Con 8 segundos de voz o más, el ` +
      'resultado se parecerá mucho más.',
    tooShort:
      'Demasiado corta para clonar: hacen falta al menos 3 segundos de voz. Vuelve a grabar.',
    warnCapped:
      'La grabación se detuvo en el límite de 30 segundos, así que el final ' +
      'puede estar cortado. Intenta ser un poco más breve.',
    warnQuiet:
      'El nivel era muy bajo. Acércate al micrófono o sube su volumen de ' +
      'entrada y vuelve a grabar.',
    warnClipped:
      'El nivel llegó al máximo y el sonido se distorsionó. Aléjate un poco ' +
      'o baja el volumen de entrada y vuelve a grabar.',
    createVoice: 'Crear la voz',

    videoTitle: 'Toma la voz de un vídeo',
    videoLead: 'Pega el enlace de una página de vídeo o audio (YouTube u otro sitio), busca un momento en que la persona hable sola y selecciónalo.',
    linkLabel: 'Enlace de vídeo o audio',
    linkPaste: 'Pegar',
    linkPlaceholder: 'https://…',
    linkHint: 'Un enlace de YouTube o el de una página pública con vídeo o audio. Un tiempo de inicio en el enlace (t=) se convierte en el inicio de la selección.',
    linkErrors: {
      empty: 'Pega el enlace de un vídeo o audio.',
      'not-https': 'El enlace debe empezar por https://.',
      malformed: 'Esto no es un enlace válido.',
      local: 'Este enlace lleva a este ordenador o a la red local.',
      'no-video':
        'Este enlace no lleva a un solo vídeo. Abre el vídeo y copia su ' +
        'enlace.',
      'bad-id':
        'El identificador de vídeo de este enlace no es válido. Vuelve a ' +
        'copiar el enlace.',
    },
    noPlayerForLink: 'No hay vista previa para este sitio: mira o escucha en tu navegador para encontrar el momento y escribe abajo el inicio y el final.',
    playerTitle: 'Reproductor de vídeo de YouTube',
    playerLoading: 'Cargando el reproductor…',
    previewUnavailable: 'La vista previa no está disponible para este vídeo',
    previewReasons: {
      offline:
        'Parece que no tienes conexión. Conéctate a internet para ver e ' +
        'importar el vídeo.',
      embed:
        'YouTube no permite reproducir este vídeo dentro de Clone Studio: ' +
        'puede que su propietario no lo autorice o que sea privado o se haya ' +
        'eliminado. Míralo en tu navegador para encontrar el momento y luego ' +
        'escribe abajo el inicio y el final.',
      'not-found':
        'YouTube indica que este vídeo no está disponible: puede ser ' +
        'privado, haberse eliminado o tener restricciones. Comprueba el ' +
        'enlace.',
      timeout:
        'El reproductor de YouTube no se ha cargado. Mira el vídeo en tu ' +
        'navegador para encontrar el momento y luego escribe abajo el ' +
        'inicio y el final.',
      failed:
        'No se ha podido cargar el reproductor de YouTube. Mira el vídeo ' +
        'en tu navegador para encontrar el momento y luego escribe abajo ' +
        'el inicio y el final.',
    },
    playerErrorCode: (code) => `Error de YouTube ${code}`,
    openInBrowser: 'Abrir en el navegador',
    openFailed: 'No se ha podido abrir el navegador. Copia este enlace:',
    reloadPlayer: 'Recargar el reproductor',
    rangeTitle: 'Selección',
    rangeWhy:
      'Al clon le bastan unos diez segundos de una sola persona hablando ' +
      'con claridad, sin música ni otras voces; lo que pase de ahí se ' +
      'corta.',
    rangeStart: 'Inicio',
    rangeEnd: 'Final',
    setStartHere: 'Poner el inicio aquí',
    setEndHere: 'Poner el final aquí',
    nudgeBack: (field, amount) => `${field}: ${amount} antes`,
    nudgeForward: (field, amount) => `${field}: ${amount} después`,
    timeInvalid: 'Escribe un tiempo como 1:05,3.',
    playerAt: (time) => `Reproductor en ${time}`,
    selectionLength: (length) => `Selección: ${length}`,
    preview: 'Reproducir la selección',
    stopPreview: 'Detener',
    rangeErrors: {
      endBeforeStart: 'El final debe ir después del inicio.',
      tooShort: (min) => `Demasiado corta: selecciona al menos ${min}.`,
      tooLong: (max) => `Demasiado larga: selecciona como máximo ${max}.`,
      pastEnd: (length) => `El final queda después del final del vídeo (${length}).`,
    },
    consentVideo:
      'Es mi propia voz, o la persona que habla en este vídeo me ha dado ' +
      'permiso para clonar su voz.',
    consentVideoRule: 'No está permitido clonar la voz de alguien sin su permiso.',
    consentNeededVideo: 'Marca la casilla de arriba para usar la selección.',
    useSelection: 'Usar esta selección',
    backToTake: 'Mantener la selección actual',
    importStages: {
      preparing: 'Preparando',
      downloading: 'Descargando el audio',
      extracting: 'Extrayendo la selección',
    },
    importBytes: (done, total) => `${done} de ${total}`,
    importCancel: 'Cancelar',
    importCancelling: 'Cancelando…',
    importError: 'No se ha podido importar el audio.',
    videoTakeFrom: (start, end) => `Del vídeo, de ${start} a ${end}`,
    videoTakeWarning:
      'La música, el ruido o varias voces en la selección dan un mal clon, ' +
      'y Clone Studio no puede detectarlos. Escúchala: si oyes algo más ' +
      'que a una persona hablando, elige otro momento.',
    videoTooShort:
      'Demasiado corta para clonar: hacen falta al menos 3 segundos de ' +
      'voz. Elige un momento más largo.',
    chooseAnotherMoment: 'Elegir otro momento',
    fileTitle: 'Tomar la voz de un archivo',
    fileLead:
      'Elija una grabación en la que la persona hable sola: un mensaje de voz, ' +
      'una entrevista, un vídeo. Luego seleccione de 3 a 20 segundos. El ' +
      'archivo se queda donde está; Clone Studio solo lo lee.',
    pickFile: 'Elegir un archivo…',
    pickAnotherFile: 'Elegir otro archivo',
    dropHint: 'o suéltelo aquí',
    dropActive: 'Suelte el archivo para usarlo',
    dropOne: 'Suelte un solo archivo cada vez.',
    fileDialogTitle: 'Elegir un archivo de audio o vídeo',
    fileFilter: 'Archivos de audio y vídeo',
    fileFormats:
      'MP3, M4A, WAV, FLAC, OGG, Opus (WhatsApp, Telegram), AIFF, CAF y el ' +
      'sonido de vídeos MP4, MOV, MKV y WebM.',
    fileReading: 'Leyendo el archivo…',
    fileError: 'Este archivo no se puede usar.',
    fileFacts: (duration, rate, channels, codec) => `${duration} · ${codec} · ${rate} · ${channels}`,
    fileRate: (khz) => `${khz} kHz`,
    fileChannels: (n) => (n === 1 ? 'mono' : n === 2 ? 'estéreo' : `${n} canales`),
    fileIsVideo: 'Un vídeo: solo se usa su sonido.',
    fileTooShort:
      'Este archivo es demasiado corto para clonar: hacen falta al menos ' +
      '3 segundos de voz. Elija una grabación más larga.',
    fileChangedSince:
      'Este archivo ha cambiado desde que se creó la voz: puede que los ' +
      'tiempos de abajo ya no caigan en las mismas palabras. Escuche antes de usarlos.',
    fileTakeFrom: (name, start, end) => `De «${name}», de ${start} a ${end}`,
    listenSelection: 'Escuchar la selección',
    stopListenSelection: 'Detener',
    rangeWhyFile:
      'Diez segundos de una sola persona hablando con claridad bastan para el ' +
      'clon; lo que pase de ahí se corta.',
    pastEndFile: (length) => `El final está después del final del archivo (${length}).`,
    consentFile:
      'Es mi propia voz, o la persona que habla en esta grabación me ha dado ' +
      'permiso para clonar su voz.',
    chooseAnotherRange: 'Elegir otra selección',
    fileTakeWarning:
      'Música, ruido o varias voces en la selección dan un mal clon. Escúchela: ' +
      'si oye algo más que una sola persona hablando, elija otra selección o ' +
      'limpie el audio.',

    cleanLabel: 'Limpiar el audio: quitar la música de fondo y el ruido',
    cleanHint:
      'Oirá las dos versiones y elegirá. La limpieza puede hacer que una voz ' +
      'suene fina o metálica.',
    cleanUnavailable: 'Todavía no hay ningún modelo de limpieza instalado.',
    cleanLabelNoise: 'Limpiar el audio: reducir el ruido de fondo',
    cleanHintNoise:
      'Reduce los ruidos continuos (soplido, zumbido, sala, tráfico) y la ' +
      'música que queda baja bajo la voz; no quita una música fuerte ni una ' +
      'segunda voz. Oirás las dos versiones y elegirás. La limpieza puede ' +
      'hacer que una voz suene fina o metálica.',
    cleanNeedsDownload: (name: string, size: string) =>
      `Al marcar esta casilla se descarga ${name} una vez (${size}). Reduce el ` +
      'ruido de fondo, no una música fuerte ni una segunda voz.',
    cleaning: 'Limpiando el audio…',
    cleanError: 'No se pudo limpiar el audio.',
    cleanKeptOriginal: 'Se conserva el audio original.',
    cleanTake: 'Limpiar esta toma',
    choiceTitle: '¿Qué versión hay que clonar?',
    choiceLead:
      'Escuche las dos. Quédese con la limpia si la voz sigue sonando como la ' +
      'persona; con la original si la limpieza la ha estropeado.',
    versionCleaned: 'Limpia',
    versionCleanedDetail: (by, secs) => `· ${by}, en ${secs}`,
    versionOriginal: 'Original',
    versionOriginalDetail: '· tal como se importó',

    transcriptTitle: 'Comprueba lo que has dicho',
    transcribing: 'Reconociendo lo que has dicho…',
    transcribingFirst:
      'La primera vez, cargar el modelo de reconocimiento de voz tarda unos ' +
      'diez segundos.',
    transcribeError: 'El reconocimiento de voz ha fallado.',
    transcriptLabel: 'Lo que has dicho',
    transcriptHint:
      'El clon sale mejor si este texto coincide palabra por palabra con lo ' +
      'que dijiste. Corrígelo si hace falta.',
    nothingRecognised: 'No se ha reconocido nada en esta toma.',
    nothingRecognisedHint:
      'Vuelve a grabar un poco más cerca del micrófono, o escribe tú mismo ' +
      'lo que dijiste.',
    typeItMyself: 'Escribirlo yo',
    transcriptRequired: 'Escribe lo que dijiste para continuar.',

    transcriptTitleVideo: 'Comprueba lo que se dice',
    transcribingVideo: 'Reconociendo lo que se dice…',
    transcriptLabelVideo: 'Lo que se dice en la selección',
    transcriptHintVideo:
      'El clon sale mejor cuando este texto coincide palabra por palabra ' +
      'con la selección, incluidas las palabras cortadas al principio o al ' +
      'final. Corrígelo si hace falta.',
    transcriptCutHint:
      'Solo se ha transcrito la parte que se usa para la voz: no añadas lo ' +
      'que viene después.',
    nothingRecognisedHintVideo:
      'Elige otro momento en el que la persona hable con claridad, o ' +
      'escribe tú lo que se dice.',
    transcriptRequiredVideo: 'Escribe lo que se dice para continuar.',
    listenReference: 'Escuchar',
    stopReference: 'Detener',
    listenShortcutMac: '⌥P',
    listenShortcutOther: 'Alt+P',
    listenReferenceHint: (shortcut) =>
      `Reproduce el audio transcrito, el que se clonará (${shortcut}, también mientras escribe).`,
    referenceLength: (d) => `Audio: ${d}`,

    cloningTitle: 'Creando la voz',
    keepOriginal: 'Conservar la grabación original',
    keepOriginalOn: 'Se guarda con la voz, solo en este ordenador: podrá rehacerse más tarde con otros modelos. Si la desmarcas, la grabación se elimina una vez creadas las voces.',
    keepOriginalOff: 'La grabación se elimina una vez creadas las voces: no podrán rehacerse con otros modelos.',
    madeTitle: 'Voces creadas',
    madeContinue: 'Continuar',
    cloningLead: (model) =>
      `${model} está aprendiendo la voz en este equipo. La primera vez, ` +
      'cargar el modelo puede tardar uno o dos minutos.',
    cloningElapsed: (t) => `Tiempo transcurrido: ${t}`,
    doneTitle: (name) => `«${name}» está lista`,
    doneLead: 'Dicta o escribe lo que quieras y Clone Studio lo dirá con esta voz.',
    generateNow: 'Generar con esta voz',
    backToVoices: 'Volver a las voces',
    optionsSummary: (model: string, language: string) => `${model} · ${language}`,
    optionsToggle: 'Modelo y opciones',
    noisyDetected: (snr: string) => `Ruido de fondo detectado (SNR ${snr} dB). Se recomienda limpiarlo antes de clonar.`,
    noisyCleanNow: 'Eliminar el ruido de fondo',
    testPlaying: 'Reproduciendo frase de prueba…',
    testAgain: 'Escuchar de nuevo',
    testStop: 'Detener prueba',
    rangeTrackLabel: 'Línea de selección de audio',
    editStepOf: (n, total) => `Editar el fragmento · paso ${n} de ${total}`,
    editTitle: (name) => `Cambiar el fragmento de «${name}»`,
    editIntro: (name, model) =>
      `Cambia el enlace o los tiempos y usa la selección. ${model} vuelve a ` +
      `clonar «${name}» a partir del nuevo fragmento; su nombre, idioma y ` +
      'modelo no cambian y, hasta que termine bien, la voz sigue como está.',
    editIntroFile: (name, model) =>
      `Cambie los tiempos, o elija de nuevo el archivo, y use la selección. ` +
      `${model} vuelve a clonar «${name}» a partir del nuevo fragmento; su nombre, ` +
      'idioma y modelo no cambian, y hasta que lo consiga la voz queda como está.',
    editModelMissing: (model) =>
      `${model} no está instalado, así que esta voz no se puede volver a ` +
      'clonar. Instálalo primero desde «Nueva voz».',
    updateVoice: 'Actualizar la voz',
    recloningTitle: 'Actualizando la voz',
    recloningLead: (model) =>
      `${model} está aprendiendo de nuevo la voz a partir del nuevo ` +
      'fragmento. Hasta que termine bien, la voz sigue como estaba.',
    editDoneTitle: (name) => `«${name}» está actualizada`,
    editDoneLead:
      'A partir de ahora habla como en el nuevo fragmento. Los audios ya ' +
      'generados no cambian.',
    editDiscardTitle: '¿Dejar de editar el fragmento?',
    editDiscardBody:
      'La voz sigue como estaba. La selección importada se perderá.',
    retry: 'Reintentar',
  },

  generate: {
    generatedIn: (secs) => `generado en ${secs} s`,
    title: 'Generar',
    voiceLabel: 'Voz',
    voiceOption: (name, language, model) => `${name} · ${language} · ${model}`,
    noVoiceTitle: 'Primero crea una voz',
    noVoiceBody:
      'Para generar audio necesitas una voz clonada. Basta con una ' +
      'grabación de unos diez segundos.',
    noVoiceAction: 'Ir a Voces',
    modelMissing: (model) =>
      `Esta voz necesita ${model}, que no está instalado. Elige otra voz, o ` +
      `descarga ${model} al crear una voz nueva.`,
    textLabel: '¿Qué debe decir la voz?',
    textPlaceholder: 'Escribe aquí, o haz clic en el micrófono y habla.',
    dictate: 'Dictar',
    dictateHint:
      'Haz clic para empezar y otra vez para detener. ' +
      'O mantén pulsado mientras hablas.',
    dictateStop: 'Detener el dictado',
    clearText: 'Borrar el texto',
    undoClear: 'Recuperar el texto anterior',
    dictating: (t) => `Escuchando… ${t}`,
    transcribing: 'Transcribiendo…',
    nothingHeard:
      'No se ha oído nada. Comprueba el micrófono en los ajustes de audio.',
    generate: 'Generar',
    generateShortcut: '⌘/Ctrl + Intro',
    generateShortcutOther: 'Ctrl + Intro',
    generating: 'Generando…',
    emptyText: 'Primero escribe o dicta un texto.',
    play: 'Reproducir',
    stop: 'Detener',
    export: 'Exportar WAV',
    exported: (path) => `Guardado en ${path}`,
    generatedTitle: 'Audios generados',
    generatedEmpty: 'Cada audio que generes se añadirá aquí.',
    reuse: 'Reutilizar este texto',
    delete: 'Eliminar',
    exportDialogTitle: 'Exportar audio',
    exportFilter: 'Audio WAV',
  },

  models: {
    title: 'Modelos',
    lead:
      'Elige los modelos que usa Clone Studio y pruébalos con tu propia voz ' +
      'para encontrar el equilibrio entre fidelidad y rapidez que te convenga.',

    sttTitle: 'Reconocimiento de voz',
    sttLead:
      'Transcribe tus dictados y las tomas en las que hablas libremente. Solo ' +
      'hay un modelo activo a la vez.',
    installedTitle: 'Instalados',
    variant: 'Variante',
    availableTitle: (n) => `Disponibles para instalar (${n})`,
    inUse: 'Activo',
    use: 'Usar',
    remove: 'Eliminar',
    removeTitle: (name) => `¿Eliminar ${name}?`,
    removeBody: (size) =>
      `Su archivo (${size}) se borra de este ordenador. Puedes volver a ` +
      'instalarlo cuando quieras.',
    removeActiveReason: 'Activo: elige otro modelo antes de eliminar este.',
    removeOnlyReason: 'Es el único modelo instalado: el reconocimiento de voz necesita uno.',
    sizeClass: (size) => `tamaño ${size}`,
    fullPrecision: 'precisión completa',
    multilingual: 'multilingüe',
    languagesOnly: (languages) => `solo ${languages.toLocaleLowerCase('es')}`,
    license: (id) => `licencia ${id}`,
    languagesCount: (n) => `${n} idiomas`,
    detectsLanguage:
      'detecta el idioma por sí mismo; un clip muy corto puede salir en otro idioma',
    listError: 'No se pudieron cargar los modelos de reconocimiento de voz.',
    actionError: 'No se pudo hacer el cambio.',
    timing: (secs, model, load) =>
      load === null
        ? `Transcrito en ${secs} por ${model}`
        : `Transcrito en ${secs} por ${model}, tras cargarlo en ${load}`,

    ttsTitle: 'Modelos de voz (síntesis)',
    ttsLead:
      'Clonan una voz y hablan con ella. Una voz conserva el modelo con el que ' +
      'se creó; el predeterminado solo decide qué propone «Nueva voz».',
    defaultLabel: 'Predeterminado para voces nuevas',
    installed: 'Instalado',
    commercialUse: 'Uso comercial permitido',
    clonesTag: 'Clona una voz',
    otherLanguages: (n: number) => 'Otros idiomas (' + n + ')',
    licenceUnknown: 'licencia no indicada',
    languagesInstalled: (list: string) => 'Idiomas instalados: ' + list,
    addLanguage: 'Añadir un idioma…',
    addLanguageInstall: 'Instalar',
    installedWithoutCloning: 'Instalado sin la clonación',
    installedWithoutCloningToken: 'Instalado sin la clonación: clonar necesita un token de Hugging Face',
    installedWithoutCloningTerms: 'Instalado sin la clonación: Hugging Face rechazó el token (acepte las condiciones en la página del modelo)',
    gatePage: 'Página del modelo',
    candidatesTitle: 'Modelo de voz',
    candidatesHelp: 'ZONOS3-Mini es la opción predeterminada. Pocket TTS es más ligero; su clonación de voz necesita un token gratuito de Hugging Face (sus voces listas no).',
    perLanguage: (size: string) => '' + size + ' para su idioma',
    needsTokenToClone: 'clonación: token de Hugging Face',
    presetsTag: (n: number) => `${n} voces listas para usar`,
    noCloneTag: 'No clona',
    designsTag: 'Diseña voces a partir de una descripción',
    designStatedTag: 'Diseño de voz: según el desarrollador, no probado, no está en la app',
    userEntryTag: 'Su ficha',
    userEntriesInvalidTitle: 'Fichas del catálogo no utilizadas',
    userEntriesInvalidLead: 'Fichas de su carpeta de catálogo que la app no pudo aceptar, con el motivo. Corrija o elimine la carpeta y reinicie la app.',
    userEntryInvalidTag: 'No utilizada',
    installedIn: (path: string) => `Instalado en ${path}`,
    envIn: (path: string) => `Entorno Python: ${path}`,
    reveal: 'Mostrar en la carpeta',
    removeModelTitle: (name: string) => `¿Eliminar ${name}?`,
    removeModelBody: (size: string, voices: number) =>
      `Sus archivos y su propio entorno Python (${size}) se borran de este ` +
      'ordenador.' +
      (voices > 0
        ? ` ${voices} de tus voces lo usan: se quedan, pero no podrán hablar hasta que se reinstale.`
        : ''),
    removeAssistantReason: 'El asistente habla con una de sus voces: elige antes otra voz para el asistente.',
    presetsTitle: 'Voces listas para usar',
    listen: 'Escuchar',
    addVoice: 'Añadir a mis voces',
    added: 'Añadida',
    removalBanner: (name: string) => `El asistente pide eliminar ${name}`,
    keepIt: 'Conservarlo',
    entryBanner: (name: string) => `El asistente propone una ficha de catálogo: ${name}`,
    entryTitle: (name: string) => `¿Añadir ${name} al catálogo de modelos?`,
    entryUnverified: 'Creada por el asistente, no verificada por Clone Studio.',
    entryFacts: (adapter: string, sources: string, licence: string, code: string, size: string, languages: string) =>
      `Un modelo de voz ejecutado por el adaptador ${adapter} de Clone Studio. Fuente: ${sources}. Licencia de los pesos (leída en la ficha del modelo): ${licence}; código: ${code}. Descarga: ${size}. Idiomas: ${languages}.`,
    entryClaimed: (claimed: string) => `El asistente indicó la licencia ${claimed}; la ficha del modelo dice otra cosa.`,
    entryNonCommercial: 'Esta licencia no permite el uso comercial.',
    entryAfter: 'No se descarga nada ahora: una vez añadida, se ofrece su instalación.',
    entryAdd: 'Añadir al catálogo',
    entryRefuse: 'Rechazar',
    entryReadCard: 'Leer la ficha del modelo',
    defaultError: 'No se pudo guardar el modelo predeterminado.',

    cleanTitle: 'Limpieza del audio',
    cleanLead:
      '«Limpiar el audio», en Nueva voz, aplica estos modelos a una ' +
      'referencia antes de clonarla; oyes las dos versiones y eliges.',
    cleanNone: 'No hay ningún modelo de limpieza disponible en esta versión.',
    cleanerDenoiser:
      'Reductor de ruido de voz: reduce los ruidos continuos y la música baja ' +
      'bajo la voz; no una música fuerte ni una segunda voz',
    cleanerSeparator: 'Separador de voz: quita la música de fondo',
    cleanRemoveBody: (size: string) =>
      `Su modelo (${size}) se borra de este ordenador. «Limpiar el audio» ` +
      'ofrecerá descargarlo de nuevo.',

    detectorTitle: 'Detección del habla',

    detectorLead:

      'La escucha manos libres lo usa para saber cuándo habla alguien. Se descarga la primera vez que se activa la escucha manos libres y funciona en este ordenador.',

    speakerTitle: 'Reconocimiento de la voz',
    speakerLead:
      'El filtro «solo la voz del propietario» necesita este modelo para ' +
      'reconocer su voz, de modo que el asistente solo le escuche a usted. ' +
      'Funciona en este ordenador.',
    speakerPrintWaiting:
      'Su huella vocal se calculará en cuanto el modelo esté instalado.',
    speakerRemoveBody: (size: string) =>
      `Su modelo (${size}) se borra de este ordenador. El filtro «solo la voz ` +
      'del propietario» no reconocerá su voz hasta que se vuelva a instalar.',

    isolationTitle: 'Separación de voces',
    isolationLead:
      'Aislar una voz de un vídeo usa estos modelos, en este ordenador. El ' +
      'separador es necesario; el diarizador es opcional y solo ayuda cuando ' +
      'varias personas hablan a la vez.',
    isolationSeparator: 'Separador, necesario para aislar una voz',
    isolationDiarizer: 'Diarizador, opcional: habla superpuesta',
    isolationWithEnv: (size: string) => `${size} con su entorno de Python`,
    isolationRemoveBody: (size: string) =>
      `Sus archivos (${size}) se borran de este ordenador. Aislar una voz de ` +
      'un vídeo lo volverá a necesitar.',

    llmTitle: 'Modelos de lenguaje (asistente)',
    llmLead:
      'La inteligencia del asistente cuando funciona en este equipo. Se instalan ' +
      'y se eligen en los ajustes del asistente.',
    llmInstalled: (list) => `Instalados: ${list}.`,
    llmInUse: (name) => `${name} (activo)`,
    llmNone: 'Ninguno instalado.',
    llmManage: 'Abrir los ajustes del asistente',

    /** The tip at the top of the screen, and the brains of the Brain category. */
    askAssistant: 'Si el asistente está configurado, puede pedirle que muestre los modelos.',
    brainsTitle: 'Modelos de inteligencia del asistente',
    brainsLead: 'El modelo que responde. Solo se usa uno a la vez.',
    brainsNone: 'Ninguno está configurado todavía.',
    brainState: {
      'in-use': 'Activo',
      ready: 'Listo',
    },
    /** The cards of the assistant's providers (the stage's list of brains, same texts). */
    brainCards: {
      groupReady: 'Listos para usar',
      groupToSetUp: 'Por configurar',
      onThisComputer: 'En este equipo',
      withApiKey: 'Con una clave de API',
      accessSubscription: (account: string) => `Con la suscripción de ${account}`,
      accessThisComputer: 'Modelo local, no se envía nada',
      accessEndpoint: 'Un servicio compatible, en su dirección',
      modelsCount: (n: number) => plural('es', n, {one: `1 modelo`, other: `${n} modelos`}),
      modelsNotKnownYet: 'sus modelos se listan una vez configurado',
      state: {
        needs_key: 'Falta la clave',
        needs_endpoint: 'Falta la dirección',
        not_signed_in: 'Falta iniciar sesión',
        cli_missing: 'Programa por instalar',
        runtime_missing: 'Motor por instalar',
        model_not_installed: 'Modelo por instalar',
      },
      showOlder: (count: number) => `Mostrar modelos anteriores (${count})`,
      model: 'Modelo',
      variant: 'Variante',
      effort: 'Esfuerzo de razonamiento',
      effortAt: (level: string) => `esfuerzo: ${level}`,
      recommended: 'Recomendado para conversar',
      defaultModel: 'El modelo predeterminado del programa',
    },
  },

  assistant: {
    title: 'Asistente',
    lead:
      'Los programas de este ordenador, como un agente de IA, pueden usar tus ' +
      'voces: decir un texto, transcribir audio, ver qué está instalado. Nada ' +
      'es accesible desde la red, y nunca se clona una voz sin tu aprobación ' +
      'aquí.',

    connectionTitle: 'Acceso para agentes',
    connectionLead:
      'Un servidor local al que los agentes de IA se conectan mediante MCP, ' +
      'el Model Context Protocol. Solo pueden usarlo los programas de este ' +
      'ordenador que tengan el token de acceso.',
    switchLabel: 'Permitir los agentes de este ordenador',
    statusOff: 'Desactivado. Ningún programa puede usar Clone Studio.',
    statusRunning: 'En marcha en',
    statusErrorTitle: 'El servidor no ha podido iniciarse',
    statusErrorHint: 'Elige otro puerto abajo y aplícalo.',
    statusLoadError: 'No se ha podido leer el estado del servidor local.',
    actionError: 'No se ha podido hacer el cambio.',
    portLabel: 'Puerto',
    portHint:
      'Entre 1024 y 65535. Tras un cambio hay que volver a configurar los agentes.',
    portInvalid: 'Escribe un número entero entre 1024 y 65535.',
    portApply: 'Aplicar',
    tokenLabel: 'Token de acceso',
    tokenHint: 'Una contraseña para los agentes. No la compartas.',
    tokenShow: 'Mostrar el token',
    tokenHide: 'Ocultar el token',
    tokenCopy: 'Copiar el token',
    regenerate: 'Nuevo token',
    regenerateTitle: '¿Sustituir el token de acceso?',
    regenerateBody:
      'Los agentes configurados con el token actual dejan de funcionar al ' +
      'instante, hasta que les des la nueva configuración.',
    regenerateConfirm: 'Sustituir el token',
    configLabel: 'Configuración para un cliente MCP',
    configHint:
      'Pégala en los ajustes MCP del cliente, por ejemplo un archivo ' +
      '.mcp.json. Contiene el token.',
    configCopy: 'Copiar la configuración',
    commandLabel: 'O con la línea de comandos de Claude Code',
    commandCopy: 'Copiar el comando',
    copied: 'Copiado',
    copyFailed: 'No se ha podido copiar al portapapeles.',

    toolsTitle: 'Lo que puede hacer un agente',
    tools: {
      list_voices: 'Ver tus voces: nombre, idioma, modelo.',
      list_models: 'Ver qué modelos están instalados.',
      speak:
        'Decir un texto con una de tus voces. El audio se añade a Generar y ' +
        'suena por tus altavoces.',
      stop_speaking: 'Dejar de hablar, sin detener nunca tus propios sonidos.',
      transcribe_file: 'Escribir lo que se dice en un archivo de audio de este ordenador.',
      listen: 'Grabar tu micrófono unos segundos y escribir lo que dices.',
      request_voice_clone:
        'Pedir que se clone una voz a partir de un archivo de audio. Solo a ' +
        'petición: tú la apruebas o la rechazas aquí.',
      get_clone_request: 'Consultar qué has respondido a su petición.',
    },
    onRequest: 'Tú apruebas',

    requestsTitle: 'Peticiones de clonación',
    requestsLead:
      'Una petición espera tu respuesta 10 minutos y luego caduca. Las ' +
      'peticiones se olvidan al cerrar Clone Studio.',
    requestsEmpty: 'Ningún agente ha pedido clonar una voz.',
    requestsLoadError: 'No se han podido cargar las peticiones de clonación.',
    requestMeta: (language, model, when) => `${language} · ${model} · ${when}`,
    review: 'Revisar',
    states: {
      pending: 'Espera tu respuesta',
      cloning: 'Creándose',
      approved: 'Aprobada',
      rejected: 'Rechazada',
      failed: 'Fallida',
      expired: 'Caducada',
    },
    expiresIn: (time) => `Caduca en ${time}`,
    approvedVoice: (name) => `Voz «${name}» creada`,
    approvedVoiceGone: (id) => `Voz creada (id ${id}), eliminada después`,

    bannerPending: (name) => `Un agente pide clonar una voz: «${name}»`,
    bannerMore: (n) => (n === 1 ? 'y 1 petición más' : `y ${n} peticiones más`),
    bannerCloning: (name) => `Creando la voz «${name}» para un agente…`,
    bannerDone: (name) => `La voz «${name}» está lista`,
    bannerFailed: (name) => `No se ha podido crear la voz «${name}»`,
    bannerRecording: 'Termina la grabación para revisarla.',
    deletionBanner: (n: number) =>
      n === 1 ? 'El asistente pide borrar 1 voz.' : `El asistente pide borrar ${n} voces.`,
    deletionTitle: (n: number) => (n === 1 ? '¿Borrar 1 voz?' : `¿Borrar ${n} voces?`),
    deletionConfirm: (n: number) => (n === 1 ? 'Borrar la voz' : `Borrar ${n} voces`),
    deletionKeep: 'Conservarlas',
    deletionBody:
      'El asistente pidió borrar estas voces. Su propia voz nunca se borra. ' +
      'Los audios ya generados se conservan. No se puede deshacer.',
    deletionDone: (n: number) => (n === 1 ? '1 voz borrada.' : `${n} voces borradas.`),
    deletionKept: (name: string) => `Se conservó «${name}»: es la voz del asistente.`,
    deletionFailed: (list: string) => `No borradas: ${list}.`,
    installKindVoice: 'modelo de voz (síntesis de voz)',
    installLanguages: (list: string) => 'Idiomas: ' + list + '.',
    installPresetsOnly: 'Sin token de Hugging Face solo se instalan sus voces listas; añada un token en Ajustes y vuelva a instalarlo para clonar.',
    installCloningToo: 'Instalar también la clonación (token necesario)',
    installPresetsOnlyConfirm: (s: string) => `Instalar solo las voces listas (${s})`,
    installWithCloning: 'Su token de Hugging Face se usa para los archivos de clonación protegidos.',
    installRuntime: (runtime: string, size: string) => `Necesita el motor ${runtime} (${size}), que se instala justo antes.`,
    installGatePage: 'Los archivos de clonación están protegidos: acepte las condiciones del autor con su cuenta de Hugging Face en la página del modelo (enlace de arriba).',
    installGateTerms: 'Condiciones del autor (en inglés):',
    installKindStt: 'modelo de transcripción',
    installPhases: {
      preparing: 'Preparación',
      downloading: 'Descarga de archivos',
      installing: 'Instalación de dependencias',
      finishing: 'Finalizando la instalación',
      cancelled: 'Instalación cancelada',
    },
    installRunning: (name: string) => `Instalando ${name}…`,
    installBanner: (name: string, size: string) => `El asistente pide instalar ${name} (${size}).`,
    useBanner: (name: string) => `El asistente pide usar ${name}.`,
    installDoneUsed: (name: string) => `${name} está instalado y en uso.`,
    installDone: (name: string) => `${name} está instalado.`,
    installTitle: (name: string) => `¿Instalar ${name}?`,
    useTitle: (name: string) => `¿Usar ${name}?`,
    installHide: 'Ocultar',
    installRefuse: 'Ahora no',
    offerAfterInstall: 'Después de instalarlo podrás elegir si quieres usarlo.',
    acceptDownload: (licence: string, size: string) => `Aceptar la licencia ${licence} y descargar (${size})`,
    installConfirm: (size: string) => `Descargar (${size})`,
    useConfirm: 'Usarlo',
    installBody: (kind: string, licence: string) => `Un ${kind}, licencia ${licence}, descargado en este ordenador.`,
    installUseVoice: 'Después será el modelo predeterminado de las voces nuevas.',
    installUseStt: 'Después será el modelo de transcripción en uso.',
    installFailed: (name: string, error: string) =>
      `No se pudo instalar ${name}: ${error} La descarga se reanuda desde la pantalla Modelos.`,
    show: 'Mostrar',
    dismiss: 'Cerrar',
    expiredNotice: (name) =>
      `La petición de clonar «${name}» caducó antes de tu respuesta. El ` +
      'agente puede volver a pedirlo.',

    dialogTitle: 'Un agente pide clonar una voz',
    dialogCount: (n, total) => `Petición ${n} de ${total}`,
    dialogWho:
      'El asistente de Clone Studio, o un agente de IA de este equipo ' +
      'conectado mediante el acceso local, pide clonar la voz de esta ' +
      'grabación.',
    dialogWarning:
      'Puede ser la voz de otra persona. Escúchala. Apruébala solo si es tu ' +
      'propia voz o si esa persona te ha dado permiso para clonarla.',
    fieldName: 'Nombre propuesto',
    fieldLanguage: 'Idioma',
    fieldModel: 'Modelo',
    fieldFile: 'Archivo de audio',
    fieldDuration: 'Duración',
    fieldTranscript: 'Lo que se dice, según el agente',
    transcriptNone:
      'No se ha dado ningún texto: el reconocimiento de voz lo escribirá si apruebas.',
    transcriptNotNeeded: 'No se ha dado ningún texto; este modelo no lo necesita.',
    cutNote: 'Solo se conservan para la voz unos 10 primeros segundos de habla.',
    timeLeft: (time) => `Caduca en ${time}`,
    listen: 'Escuchar',
    stopListening: 'Detener',
    listenDuringRecording: 'No durante una grabación.',
    modelNotInstalled: (model) =>
      `${model} no está instalado. Instálalo desde Modelos y vuelve antes de ` +
      'que caduque la petición.',
    consent:
      'Es mi propia voz, o la persona que habla en esta grabación me ha dado ' +
      'permiso para clonar su voz.',
    consentNeeded: 'Marca la casilla de arriba para aprobar.',
    approve: 'Aprobar y clonar',
    reject: 'Rechazar',
    later: 'Decidir más tarde',
    otherCloning: 'Se está creando otra voz. Espera a que termine.',
    cloningTitle: (name) => `Creando «${name}»`,
    doneTitle: (name) => `«${name}» está lista`,
    doneBody:
      'La voz está en Voces. El agente ya puede hablar con ella; conoce su id ' +
      'al consultar su petición.',
    failedTitle: 'No se ha podido crear la voz',
    failedBody: 'La petición está cerrada. El agente puede volver a pedirlo.',
    openVoices: 'Abrir Voces',
    next: 'Siguiente petición',
  },

  brain: {
    lead:
      'Elige dónde piensa el asistente. Escuchar y hablar se hacen siempre en ' +
      'este equipo; solo la parte de pensar puede hacerla un servicio alojado.',
    loadError: 'No se pudieron leer los ajustes del asistente.',
    setupNeedsStt: 'Elige una tarjeta o instala un modelo de transcripción para responder por voz.',
    resumeSetup: 'Continuar la configuración',
    setupTitle: 'Configura el asistente',
    setupLead:
      'El asistente necesita un modelo de lenguaje para entenderte y ' +
      'responder. Puede funcionar en este equipo o en un servicio alojado en ' +
      'el que tengas una cuenta.',
    setupInChat: 'Termina la configuración en la pestaña «Conversación».',
    readyTitle: 'El asistente está listo',
    readyBody: 'Puedes cambiar estas opciones más tarde en Ajustes.',
    start: 'Empezar la conversación',
    providerSection: 'Proveedor de inteligencia',
    sideLocal: 'En este equipo',
    sideLocalHint:
      'Privado: nada sale de este equipo. Una descarga de 6 a 7 GB, y de 8 a ' +
      '9 GB de memoria mientras piensa.',
    sideHosted: 'Un modelo alojado',
    sideHostedHint:
      "Claude, ChatGPT u otro servicio, con tu propia clave de API, o mediante Claude Code o Codex con tu suscripción. Tus mensajes se le envían; el audio, nunca.",
    providerLabel: 'Servicio',
    providerNames: {
      local: 'Modelo local',
      anthropic: 'Claude (Anthropic)',
      openai: 'ChatGPT (OpenAI)',
      google: 'Gemini (Google)',
      custom: 'Punto de conexión personalizado',
      'claude-cli': "Claude Code (tu cuenta)",
      'codex-cli': "Codex (tu cuenta)",
      'agy-cli': "Antigravity (tu cuenta)",
      'opencode-cli': "opencode (sus proveedores)",
    },
    onThisComputer: 'en este equipo',
    use: (name) => `Usar ${name}`,
    isActive: (name) => `${name} es la inteligencia del asistente.`,
    activeButMissing: (reason) => `En uso, pero no está listo: ${reason}`,
    missing: {
      cli: "el programa debe estar instalado y con la sesión iniciada (ver arriba).",
      'runtime-unsupported': 'los modelos locales no pueden funcionar en este equipo.',
      'local-model': 'instala un modelo abajo.',
      'base-url': 'escribe la dirección del punto de conexión.',
      'api-key': 'escribe una clave de API.',
      model: 'elige un modelo.',
    },

    unsupportedTitle: 'Los modelos locales no están disponibles en este equipo',
    unsupportedBody:
      'Clone Studio todavía no tiene un motor local para este sistema. Elige ' +
      'un modelo alojado en su lugar.',
    localMemory:
      'Un modelo local necesita de 8 a 9 GB de memoria mientras piensa, así ' +
      'que no puede quedarse en memoria junto al modelo de voz OmniVoice: uno ' +
      'se quita de la memoria mientras el otro trabaja. Para que las ' +
      'respuestas sean rápidas, haz que el asistente hable con una voz de ' +
      'ZONOS3-Mini, que cabe a su lado.',
    localSpeed:
      'La velocidad depende de este equipo: la primera respuesta espera unos ' +
      'segundos a que se cargue el modelo, y este se quita de la memoria tras ' +
      '5 minutos sin uso.',
    recommended: 'Recomendado',
    inMemory: 'En memoria',
    modelDownloadSize: (size) => `Descarga de ${size}`,
    modelMemory: (size) => `${size} de memoria`,
    modelContext: (tokens) => `${tokens} tokens de contexto`,
    otherDownload: 'Se está descargando otro modelo; espera a que termine.',
    removeDuringDownload: 'No mientras se descarga un modelo.',
    downloadTitle: (name) => `¿Descargar ${name}?`,
    downloadBody: (size, memory, runtime) =>
      `Se descargarán ${size}, además del motor llama.cpp (${runtime}) la ` +
      `primera vez. Mientras piensa, el modelo usa ${memory} de memoria. ` +
      'La descarga se puede cancelar y reanudar más tarde.',
    removeSelectedBody: (size) =>
      `Su archivo (${size}) se borra de este equipo. Es el modelo en uso: el ` +
      'asistente no podrá responder en local hasta que se instale y se elija ' +
      'otro.',
    runtimeInstalled: (build, size) => `Motor llama.cpp ${build} instalado (${size}).`,
    runtimeMissing: (runtime) => `El motor llama.cpp (${runtime}) se descarga con el primer modelo.`,
    unload: 'Liberar la memoria ahora',
    thinking: 'Razonamiento',
    thinkingOff: 'Sin razonamiento',
    thinkingOn: 'Con razonamiento',
    thinkingOffHint: 'Desactivado: responde antes (recomendado)',
    thinkingOnHint: 'Activado: piensa antes de responder, más lento',

    baseUrl: 'Dirección del punto de conexión',
    vision: 'El modelo lee imágenes',
    visionHint:
      'Actívalo solo si el modelo de este servicio acepta imágenes: las imágenes pegadas en la vista del asistente se le envían entonces.',
    baseUrlHint:
      'La base de una API compatible con OpenAI, por ejemplo https://host/v1. ' +
      'https es obligatorio, salvo en este equipo (localhost).',
    apiKey: 'Clave de API',
    apiKeyOptional: 'Clave de API (si el punto de conexión la necesita)',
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
      'Se guarda en los ajustes de este equipo y solo se envía a este ' +
      'servicio. Nunca se vuelve a mostrar completa.',
    cliTitle: "Programa",
    cliHint:
      "Clone Studio ejecuta este programa con tu propia sesión (tu suscripción): aquí no hay clave de API. Consume los límites de uso de tu suscripción, no créditos de API.",
    cliFound: (path, version) =>
      `Encontrado: ${path}, versión ${version}.`,
    cliAccount: (account) => `Sesión iniciada (${account}).`,
    cliAccountUnknown: "No se ha podido comprobar su sesión; la primera respuesta lo dirá.",
    cliInstallGuide: (program) => `Guía de instalación de ${program}`,
    cliNotFound: (program) =>
      `No se ha encontrado el comando ${program}. Instálalo o escribe abajo su ruta completa.`,
    cliTooOld: (found, minimum, update) =>
      `La versión ${found} es demasiado antigua: Clone Studio necesita la ${minimum} o posterior. Ejecuta ${update} en un terminal.`,
    cliUntested: (found, tested, install) =>
      `La versión ${found} no se ha probado con Clone Studio: solo se acepta la ${tested}. Ejecute ${install} en un terminal.`,
    cliSignedOut: (command) =>
      `Sin sesión. Abre un terminal, ejecuta ${command} e inicia sesión; después vuelve a probar.`,
    cliPath: "Ruta del programa (opcional)",
    cliPathPlaceholder: "Se encuentra automáticamente",
    cliPathHint: "Solo si está instalado en un lugar poco habitual: su ruta completa.",
    modelListCliAliases:
      "Los modelos de Claude Code por nombre y versión; el nombre corto que se le pasa sigue las actualizaciones de Claude Code. Se puede escribir cualquier otro identificador de modelo.",
    /** One per model note key (`ProviderModel.noteKey`): Claude Code's own descriptions. */
    modelRecommended: "Recomendado para conversar",
    modelSpeedHint:
      "Los modelos más lentos responden más tarde: el recomendado ofrece el mejor equilibrio entre tiempo de respuesta e inteligencia para una conversación.",
    modelNotes: {
      fastest: "El más rápido para respuestas breves",
      efficient: "El más eficiente para tareas sencillas",
      everyday: "Para trabajo complejo y tareas diarias",
      toughest: "Para los retos más difíciles",
      earlier: "Versión anterior",
    },
    privacyAgent: {
      'claude-code':
        "Claude Code es el agente de programación de Anthropic. Aquí funciona con todas sus herramientas integradas desactivadas (sin comandos, sin acceso a archivos, sin web) y solo puede usar las herramientas de Clone Studio.",
      codex:
        "Codex es el agente de programación de OpenAI. Aquí funciona con todas sus herramientas integradas desactivadas (sin comandos, sin acceso a archivos, sin web), en su entorno aislado de solo lectura, y solo puede usar las herramientas de Clone Studio.",
      antigravity:
        "Antigravity CLI es el agente de programación de Google. Aquí funciona con todas sus herramientas integradas desactivadas (sin comandos, sin acceso a archivos, sin web) y solo puede usar las herramientas de Clone Studio.",
    },
    privacyCliTerms: "Se envía según las condiciones y la política de datos de tu suscripción.",
    privacyCliHistory:
      "El programa también guarda su propio registro de estas conversaciones en este ordenador, en su carpeta (~/.claude, ~/.codex o ~/.gemini).",
    apiKeySaved: (hint) => `Clave guardada: ${hint}`,
    apiKeyReplace: 'Sustituir',
    apiKeyClear: 'Quitar la clave',
    apiKeyClearTitle: '¿Quitar la clave de API?',
    apiKeyClearBody:
      'El asistente no podrá usar este servicio hasta que vuelvas a escribir ' +
      'una clave.',
    test: 'Probar la conexión',
    testOk: 'Conectado',
    testFailed: 'La conexión ha fallado',
    testOkBody: (models, ms) =>
      [
        models !== null ? `${models} modelo(s) disponible(s)` : null,
        ms !== null ? `respondió en ${ms} ms` : null,
      ]
        .filter(Boolean)
        .join(', ') || 'El servicio ha aceptado la clave.',
    model: 'Modelo',
    modelChoose: 'Elegir…',
    modelOther: 'Otro modelo (escribe su id)…',
    modelPlaceholder: 'Id del modelo',
    modelBackToList: 'Volver a la lista',
    modelRefresh: 'Actualizar la lista de modelos',
    apply: 'Aplicar',
    modelListFetched: (n, when) => `${n} modelo(s) listado(s) por el servicio, ${when}.`,
    modelListSuggested: 'Modelos sugeridos; actualiza para ver los de tu cuenta.',
    modelListNeedsKey: 'Escribe una clave de API para ver los modelos de tu cuenta.',
    modelListNeedsUrl: 'Escribe la dirección del punto de conexión para ver sus modelos.',
    modelListError: (reason) => `No se pudo obtener la lista: ${reason}`,
    effort: 'Esfuerzo',
    effortHint: 'Más esfuerzo puede dar mejores respuestas, pero más lentas y más caras.',
    effortDefault: (level) => `Predeterminado del modelo (${level})`,
    effortDefaultUnknown: 'Predeterminado del modelo',
    effortShort: (level) => `esfuerzo ${level}`,
    effortUnverified: 'Sin verificar',
    effortUnverifiedHint:
      'El servicio no indica qué niveles acepta este modelo: puede que ' +
      'rechace algunos, y entonces la respuesta falla con un error claro.',
    effortLevels: {
      none: 'ninguno',
      minimal: 'mínimo',
      low: 'bajo',
      medium: 'medio',
      high: 'alto',
      xhigh: 'muy alto',
      max: 'máximo',
    },

    privacyLocal: 'Este punto de conexión está en este equipo: nada sale de él.',
    privacyTitle: (where) => `Lo que recibe ${where}`,
    privacyLead: (where) =>
      'Con este servicio, el modelo de lenguaje del asistente funciona en los ' +
      `servidores de ${where}. Para responderte, recibe:`,
    privacySent: {
      conversation: 'Lo que escribes y lo que responde el asistente.',
      transcriptions:
        'El texto de lo que dices, y de los archivos de audio que transcribe ' +
        'el asistente (nunca el audio en sí).',
      'voice-list':
        'Los nombres e idiomas de tus voces (sin grabaciones ni rutas de archivo).',
      'tool-results':
        'Lo que devuelven las herramientas de la app: listas de voces y de ' +
        'modelos, transcripciones, el estado de las peticiones de clonación, ' +
        'las rutas de archivo que mencionas, dónde están instalados los ' +
        'modelos de voz en este ordenador.',
      pasted: 'Lo que pegas o sueltas en la vista del asistente: textos e imágenes.',
      guides: 'Las guías de tareas usadas para una petición (incluidas o suyas).',
      instructions: 'Las instrucciones del asistente (su prompt de sistema).',
    },
    privacyNeverTitle: 'Nunca recibe:',
    privacyNever: {
      audio:
        'El audio: tus grabaciones, tus voces y el habla que producen. El ' +
        'reconocimiento y la síntesis de voz se quedan en este equipo.',
      'api-keys-of-other-providers': 'Las claves de API de los demás servicios.',
    },
    privacyGoogleFreeTier:
      'En el nivel gratuito de Google (una clave sin facturación), Google usa lo que recibe y las respuestas para ofrecer, mejorar y desarrollar sus productos, y personas de Google pueden leerlos: no envíes información sensible, confidencial o personal. Con la facturación activada (nivel de pago), Google no los usa para mejorar sus productos y solo los guarda por un tiempo limitado.',
    privacyTerms:
      'A lo que recibe el servicio se le aplican sus propias condiciones y su ' +
      'política de datos.',

    languageTitle: 'Idioma',
    language: 'El asistente habla',
    languageHint:
      'El idioma de sus instrucciones, y el que espera oír cuando le hablas.',
    handsFreeTitle: 'Conversación manos libres',
    handsFreeLead:
      'Se activa con el interruptor Manos libres, junto al campo de mensaje. ' +
      'El detector de voz (0,9 MB) se descarga la primera vez.',
    responsiveness: 'Responder tras una pausa de',
    responsivenessNames: {
      quick: 'Rápido (0,5 s)',
      balanced: 'Equilibrado (0,7 s)',
      patient: 'Paciente (1,1 s)',
    },
    responsivenessHints: {
      quick: 'Responde antes; una vacilación puede cortar su frase en dos.',
      balanced: 'La pausa habitual al final de una frase.',
      patient: 'Si hace pausas para pensar en mitad de una frase.',
    },
    interruption: 'Interrumpir con la voz',
    interruptionNames: {
      off: 'Desactivado',
      speakers: 'Con altavoces',
      headphones: 'Con auriculares',
    },
    interruptionHint:
      'Hable mientras el asistente responde para cortarlo; «stop» a secas solo ' +
      'lo calla. Con altavoces, la cancelación de eco quita su propia voz del ' +
      'micrófono; con auriculares no hay nada que quitar. Desactivado, no le ' +
      'oye hasta que termina.',
    atLaunch: 'Activar manos libres al iniciar Clone Studio',
    atLaunchHint: 'El micrófono se abre entonces en cuanto se inicia la aplicación.',
    otherSounds: 'Ignorar el sonido de otros programas',
  },

  chat: {
    pauseAssistant: 'Pausar el asistente',
    usingVoice: (name: string) => `Usando la voz ${name}`,
    clearActiveVoice: 'Dejar de usar esta voz',
    resumeListening: 'Reanudar la escucha',
    tabChat: 'Conversación',
    tabBrain: 'Ajustes',
    tabAgents: 'Acceso para agentes',
    loadError: 'No se pudo cargar la conversación.',
    openSettings: 'Abrir los ajustes',

    voiceLabel: 'Respuestas dichas por',
    voiceAuto: 'Automática',
    voiceFast: 'rápida',
    voiceSlow: 'más lenta',
    voiceNotInstalled: 'modelo no instalado',
    speakAnswers: 'Leer las respuestas en voz alta',
    voiceSlowWarning: (name) =>
      `«${name}» es una voz de OmniVoice: con el modelo local, cada respuesta ` +
      'espera varios segundos más mientras los modelos se turnan en la memoria.',
    noVoice: 'Todavía no hay ninguna voz: las respuestas solo se muestran como texto.',
    slowVoiceTitle: (name) => `¿Hablar con «${name}»?`,
    slowVoiceBody:
      'Esta voz usa OmniVoice, que no puede quedarse en memoria junto al ' +
      'modelo de lenguaje local. Cada respuesta espera entonces varios ' +
      'segundos más mientras se quita un modelo de la memoria y se carga el ' +
      'otro. Una voz de ZONOS3-Mini lo evita.',
    slowVoiceConfirm: 'Usar esta voz de todos modos',

    tools: {
      list_voices: 'Listando tus voces',
      list_models: 'Comprobando los modelos instalados',
      speak: 'Hablando con una voz',
      stop_speaking: 'Deteniendo la voz',
      transcribe_file: 'Transcribiendo un archivo de audio',
      listen: 'Escuchando el micrófono',
      request_voice_clone: 'Ha pedido clonar una voz',
      get_clone_request: 'Consultando una petición de clonación',
      request_voice_deletion: 'Pidió borrar voces',
      request_model_install: 'Pidió instalar un modelo',
    },

    retry: 'Reintentar',

    errors: {
      'not-configured': 'El asistente no está configurado del todo para este servicio.',
      auth: 'La clave de API ha sido rechazada.',
      'permission-denied': 'Esta clave no tiene permiso para usar este modelo.',
      'model-not-found': 'Este modelo no existe, o tu cuenta no puede usarlo.',
      'unsupported-effort': 'Este modelo no acepta el nivel de esfuerzo elegido.',
      'invalid-request': 'El servicio ha rechazado la petición.',
      'rate-limited': 'Demasiadas peticiones por ahora.',
      'quota-exceeded': 'No queda saldo, o se ha alcanzado el límite de gasto.',
      overloaded: 'El servicio está sobrecargado.',
      server: 'El servicio no ha podido responder.',
      network: 'No se ha podido contactar con el servicio. Comprueba la conexión a internet.',
      timeout: 'El servicio ha tardado demasiado en responder.',
      interrupted: 'La conexión se cortó en mitad de la respuesta.',
      cancelled: 'Detenido.',
      'local-model': 'El modelo local no está instalado o no ha podido iniciarse.',
      'insufficient-memory':
        'No hay suficiente memoria libre para cargar el modelo local. Cierra algunas aplicaciones o usa un modelo alojado.',
      protocol: 'No se ha podido leer la respuesta.',
      refusal: 'El modelo ha rechazado esta petición.',
      'max-tokens': 'La respuesta se ha cortado: alcanzó el límite de longitud.',
      transcription: 'El reconocimiento de voz ha fallado.',
      audio: 'No se ha podido usar el micrófono.',
      'cli-not-found':
        "No se ha encontrado el programa de línea de comandos en este ordenador.",
      'cli-not-logged-in':
        "El programa de línea de comandos no tiene la sesión iniciada: inicia sesión desde un terminal y vuelve a intentarlo.",
      'cli-too-old':
        "El programa de línea de comandos es demasiado antiguo: actualízalo.",
      'cli-untested':
        "Esta versión del programa de línea de comandos no se ha probado con Clone Studio: instale la versión probada.",
      'cli-unsafe':
        "Detenido por seguridad: el programa intentó hacer algo distinto de usar las herramientas de Clone Studio.",
    },
  },

  assistantVoice: {
    title: 'Voz del asistente',
    lead:
      'Una voz pertenece al modelo de síntesis que la creó, así que elegir un ' +
      'modelo limita las voces disponibles.',
    modelLegend: 'Modelo de voz',
    autoSub: 'El asistente elige una voz, preferiblemente una rápida.',
    voiceCount: (n) =>
      n === 0 ? 'Aún sin voces' : n === 1 ? '1 de tus voces' : `${n} de tus voces`,
    notInstalled: 'no instalado',
    fast: 'rápido para el asistente',
    slow: 'más lento con el modelo local',
    noVoiceHint: 'Crea una voz con este modelo en Voces para usarlo aquí.',
    notInstalledHint: 'Instálalo en Modelos para usarlo aquí.',
    voiceLegend: 'Voz',
    autoNow: (name, detail) =>
      `Por ahora el asistente habla con «${name}» (${detail}). Elige un modelo ` +
      'para escoger tú la voz.',
    inUse: 'en uso',
    pickedCurrent: (name) => `Se mantiene «${name}», la voz que ya usaba el asistente.`,
    pickedRecent: (name) =>
      `Cambiado a «${name}», la voz de este modelo con la que generaste por última vez.`,
    pickedNewest: (name) => `Cambiado a «${name}», la voz más reciente de este modelo.`,
  },

  // Projects screen (projects branch).
  projects: {
    title: 'Proyectos',
    lead: 'En lo que trabajaste con el asistente, el último usado primero. Retoma uno para volver a trabajar en él con su inteligencia.',
    errorTitle: 'Proyectos',
    emptyTitle: 'Aún no hay proyectos',
    empty: 'Empieza uno por voz: di «empieza un nuevo proyecto» y luego lo que quieres que se haga, o «quiero trabajar en Clone Studio». El asistente pregunta con qué LLM trabajar.',
    current: 'Actual',
    brain: (brain: string) => 'Con ' + brain + '',
    lastUsed: (when: string) => 'usado ' + when + '',
    noCode: 'Aún no hay ningún repositorio asociado. Elige un repositorio para ejecutar tareas de código en una sesión independiente.',
    resume: 'Retomar',
    remove: 'Quitar',
    removeTitle: (name: string) => '¿Quitar «' + name + '»?',
    removeBody: 'El proyecto sale de esta lista. Los archivos y el historial del programa del proveedor se conservan.',
    removeConfirm: 'Quitar',
    chooseRepo: "Elegir repositorio",
    repoAttached: (path: string) => 'Repositorio: ' + path,
    startTask: "Nueva tarea",
    taskGoalPlaceholder: "Describe lo que el agente debe desarrollar o corregir…",
    launchTask: "Iniciar",
    cancelTask: "Cancelar",
    tasksTitle: "Bandeja de desarrollo",
    tasksEmpty: "Todavía no hay tareas en segundo plano.",
    allowOnce: "Permitir una vez",
    deny: "Rechazar",
    replyPlaceholder: "Responder a esta tarea…",
    sendReply: "Enviar",
    merge: "Fusionar",
    keepBranch: "Conservar rama",
    discard: "Descartar",
    settleConfirmTitle: (title: string) => '¿Finalizar «' + title + '»?',
    settleMergeBody: "Fusiona esta rama en la rama actual y elimina su worktree.",
    settleDiscardBody: "Elimina este worktree y su rama local.",
    diffStats: (commits: number, files: number, ins: number, del: number) => commits + ' commits · ' + files + ' archivos · +' + ins + ' -' + del,
    voiceHint: 'Di: «empieza un proyecto» o «retoma el proyecto …» para iniciar o continuar un proyecto por voz.',
    providersUsed: (list: string) => 'Proveedores usados: ' + list,
    resumeReady: (program: string) => 'Sesión guardada (' + program + ')',
    quotaRemaining: (detail: string) => 'Cuota restante: ' + detail,
    quotaLowTitle: 'Poca cuota restante',
    quotaLowBody: (provider: string, pct: number) => 'A ' + provider + ' le queda un ' + pct + ' % de cuota. Considera cambiar a otro proveedor.',
    quotaLowGeneric: (provider: string) => 'La cuota restante de ' + provider + ' es baja. Considera cambiar a otro proveedor.',
    quotaWindowFiveHour: '5 h',
    quotaWindowWeekly: 'semana',
    composerPlaceholder: 'Describe o dicta lo que quieres hacer en este proyecto…',
    composerContinuePlaceholder: 'Continúa con el agente o dicta el siguiente paso…',
    composerHint: 'Intro para enviar · Mayús+Intro para nueva línea',
    repoRequiredTitle: 'Elige primero una carpeta Git',
    repoRequiredBody: 'Asocia el repositorio Git local de este proyecto para que su agente pueda leer y editar el código en una rama aparte.',
    changeRepo: 'Cambiar carpeta',
    dictate: 'Dictar',
    stopDictate: 'Detener',
    transcribing: 'Transcribiendo…',
    send: 'Enviar',
    policySupervised: 'Pedir confirmación',
    policyAuto: 'Auto en la rama',
    continuingSession: 'Continuando la sesión activa',
    newBranch: 'Nueva rama',
    openChat: 'Abrir conversación',
    activityTitle: 'Actividad del proyecto',
    otherProjectsActivity: 'Otros proyectos',
    statusQueued: 'En cola',
    statusRunning: 'En curso',
    statusNeedsInput: 'Requiere aprobación',
    statusDone: 'Completado',
    statusFailed: 'Error',
    statusSettled: 'Cerrado',
    newProject: 'Nuevo proyecto',
    allProjects: 'Todos los proyectos',
    openProject: 'Abrir',
    projectNameLabel: 'Nombre del proyecto',
    projectNamePlaceholder: 'Ej. Clone Studio, Rediseño web…',
    projectGoalLabel: 'Objetivo (opcional)',
    projectGoalPlaceholder: '¿De qué trata este proyecto?',
    projectProviderLabel: 'Proveedor',
    projectModelLabel: 'Modelo',
    create: 'Crear',
    noReadyProvider: 'Ningún proveedor está listo. Configura uno primero en los ajustes del asistente.',
  },

  artifacts: {
    title: 'Artefactos',
    lead:
      'Todo lo que Clone Studio guarda en este equipo: los modelos, los ' +
      'programas que los ejecutan, tus voces y tus audios. Nada se guarda ' +
      'en otro sitio.',
    dataDir: 'Carpeta de datos de la app',
    total: 'Total en disco',
    totalNote:
      'El entorno de Python y la caché de paquetes comparten archivos, así ' +
      'que el total puede superar el espacio realmente ocupado.',
    refresh: 'Actualizar',
    measuring: 'Calculando el espacio en disco…',
    loadErrorTitle: 'No se pudieron listar los archivos',
    kinds: {
      model: 'Modelos',
      runtime: 'Entornos de ejecución',
      'user-data': 'Tus datos',
      cache: 'Cachés',
    },
    names: {
      'omnivoice-model': 'OmniVoice (pesos del modelo)',
      'whisper-model': 'Whisper (reconocimiento de voz)',
      'parakeet-model': 'Parakeet (reconocimiento de voz)',
      'qwen3-asr-model': 'Qwen3-ASR (reconocimiento de voz)',
      'voxtral-model': 'Voxtral (reconocimiento de voz)',
      'nemotron-model': 'Nemotron (reconocimiento de voz)',
      'cohere-model': 'Cohere Transcribe (reconocimiento de voz)',
      'granite-model': 'IBM Granite Speech (reconocimiento de voz)',
      'canary-qwen-model': 'NVIDIA Canary-Qwen (reconocimiento de voz)',
      'vad-model': 'Silero VAD (detección de voz, manos libres)',
      'zonos3-mini-model': 'ZONOS3-Mini (pesos del modelo)',
      'chatterbox-model': 'Chatterbox (pesos del modelo)',
      'audiocpp-model': 'Voxtral TTS, Ming, Breeze (pesos del modelo)',
      'llm-model': 'Modelos de lenguaje del asistente',
      'cleaner-model': 'Modelos de limpieza del audio',
      'separator-model': 'Modelos de separación de voces',
      'diarize-model': 'Modelo de habla superpuesta',
      'owner-voice': "Su huella de voz y sus frases grabadas",
      'speaker-model': "Modelo de reconocimiento del hablante",
      'tts-models': 'Modelos de voz añadidos (Kokoro, Chatterbox, Qwen3-TTS…)',
      'tts-envs': 'Entornos Python de los modelos de voz añadidos',
      'python-env': 'Entorno de Python (OmniVoice)',
      uv: 'uv (instalador de Python)',
      python: 'Python',
      'zonos3-mini-runtime': 'Motor de ZONOS3-Mini',
      'chatterbox-runtime': 'Motor de Chatterbox',
      'audiocpp-runtime': 'Motor de audio.cpp',
      'llama-runtime': 'Motor llama.cpp (asistente)',
      'yt-dlp': 'yt-dlp (descarga de vídeos)',
      voices: 'Perfiles de voz',
      generated: 'Audios generados',
      settings: 'Ajustes',
      cache: 'Cachés de descargas y bibliotecas',
      recordings: 'Grabaciones en curso',
      downloads: 'Memoria de descargas (audio de vídeos, voces aisladas)',
      guides: 'Sus guías de tareas',
      languages: 'Sus correcciones de idioma',
      catalogue: 'Sus fichas del catálogo de modelos',
      stats: 'Tiempos de clonaciones y generaciones',
      'messaging-sites': 'Sus servicios de mensajería',
    },
    notInstalled: 'No instalado',
    incomplete: (size: string) => `Incompleto · ${size}`,
    empty: 'Vacío',
    reveal: 'Mostrar en la carpeta',
    copy: 'Copiar la ruta',
    copied: 'Ruta copiada',
    copyFailed: 'No se pudo copiar la ruta.',
    revealErrorTitle: 'No se pudo mostrar este elemento',
    /** The download memory's row: links remembered. */
    sources: (n: number) => `${n} ${n === 1 ? 'enlace guardado' : 'enlaces guardados'}`,
    build: (backend: string) => `Variante: ${backend}`,
    buildCpu: 'Variante: solo procesador',
    buildUntested: 'Aún no probada en este tipo de ordenador.',
    overCap: 'Un solo vídeo supera el espacio fijado: se conserva hasta que se sustituya.',
  },
  presence: {
    states: {
      idle: 'esperando',
      paused: 'escucha en pausa',
      sleeping: 'en reposo, solo escucha su nombre',
      armed: 'esperando tu voz',
      loading: 'iniciándose',
      listening: 'te está oyendo',
      working: 'procesando tu solicitud',
      speaking: 'hablando',
    },
    styleLabel: 'Estilo visual',
    styles: {
      ring: 'Anillo',
      bars: 'Barras',
      wave: 'Onda',
      orb: 'Esfera',
      prism: 'Prisma',
    },
  },
  /** The stage inside the Assistant's Conversation tab, and its settings. */
  stagePanel: {
    frameTitle: 'El asistente',
    presenceTitle: 'La animación de voz del asistente',
    starting: 'El asistente se está iniciando…',
    offTitle: 'El escenario está desactivado',
    offBody: 'El asistente se muestra en el escenario, una página que la aplicación sirve en este ordenador. Está desactivado en los ajustes.',
    failedTitle: 'El escenario no pudo iniciarse',
    /** `reason` comes from the app, in English. */
    failedBody: (reason: string) => `No se pudo servir la página del asistente: ${reason}`,
    retry: 'Reintentar',
    openSettings: 'Abrir los ajustes',
    section: 'Escenario',
    enabled: 'Mostrar el escenario del asistente',
    enabledHelp: 'La página del asistente, servida solo en este ordenador: la pestaña Conversación o una ventana del navegador.',
    surface: 'Mostrar el escenario',
    surfaceHelp: 'Adónde lleva «muéstrate» al asistente.',
    surfaces: {
      app: 'En esta ventana',
      browser: 'En una ventana del navegador',
    },
    port: 'Puerto del escenario',
    token: 'Token del escenario',
    tokenGenerated: 'Lo genera la aplicación y solo se da a la página del escenario.',
    captions: 'Mostrar la conversación como texto',
    captionsHelp: 'Subtítulos en directo en el escenario: lo que dice y lo que responde el asistente. Desactivado, no se muestra texto salvo que lo pida («muestra el texto»).',
    showIgnored: 'Mostrar por qué se ignora una frase',
    showIgnoredHelp: 'Cuando el asistente oye algo y no actúa (no es su voz, demasiado corto, su propia voz, en reposo…), una línea breve dice por qué durante unos segundos. Nunca lo que se dijo.',
    ignoredDetail: 'Añadir la puntuación y la regla (ajuste)',
    ignoredDetailHelp: 'Para ajustar el filtro de voz: la línea también da la puntuación de la voz y la regla aplicada.',
    /** The line shown when something heard is ignored (`onIgnored`), by reason. */
    ignoredReasons: {
      'not-recognised': 'Voz no reconocida: demasiado corta para estar seguro de que es usted',
      'other-voice': 'No era su voz',
      'own-voice': 'Era mi propia voz',
      'clip-echo': 'Era el sonido del fragmento',
      'no-words': 'No he entendido ninguna palabra',
      asleep: (n: string) => `En reposo: diga «${n}» para despertarme`,
      /** Without a name (the user has not given one yet). */
      hintUnnamed: 'diga una frase más larga',
      asleepUnnamed: 'En reposo: pulse «Despertar» para despertarme',
      blocked: 'Estoy bloqueado: vea la explicación',
      busy: 'Estaba ocupado: vuelva a pedirlo',
      'not-handled': 'Le oí pero no hice nada con ello: repítalo',
    },
  },

  /** A web page shown in place of the assistant view (`PageView` in api.ts). */
  pageView: {
    region: 'Página web',
    secure: 'Conexión segura',
    notSecure: 'No segura',
    /** Followed by the host's punycode (`xn--…`) form. */
    idn: 'Nombre internacional. Su forma en la red, que distingue los nombres que se parecen:',
    back: 'Atrás',
    forward: 'Adelante',
    reload: 'Recargar',
    openInBrowser: 'Abrir en mi navegador',
    close: 'Cerrar la página',
    closeTitle: 'Volver al asistente (Esc)',
    keepSession: 'Mantener la sesión',
    forgetSession: 'Olvidar la sesión de este sitio',
    keepSessionHelp: (host: string) => 'Clone Studio guardará la sesión de ' + host + ' en este ordenador (cookies y datos del sitio, solo para este sitio). Quien use esta sesión del Mac podrá abrirlo con la sesión iniciada.',
    sessionKept: 'Sesión guardada para este sitio. Haga clic para olvidarla.',
    sidePanel: 'Asistente',
    collapsePanel: 'Contraer el panel del asistente',
    expandPanel: 'Ampliar el panel del asistente',
    resizePanel: 'Ancho del panel del asistente (flechas para cambiarlo)',
    backToStep: 'Volver al paso',
    stepWaiting: 'Un paso del asistente espera su respuesta.',
    loading: 'Cargando…',
    hidden: 'La página está oculta mientras haya una ventana abierta encima.',
    unsupported: 'La página en sí solo se muestra en la aplicación Clone Studio.',
    blocked: {
      private: (host: string) => `Bloqueado: ${host} está en este ordenador o en la red local.`,
      scheme: 'Bloqueado: este tipo de enlace no se abre aquí.',
      credentials: 'Bloqueado: las direcciones con contraseña no se abren.',
      unresolved: (host: string) => `Bloqueado: no se pudo comprobar la dirección de ${host}.`,
      invalid: 'Bloqueado: no es una dirección web.',
    },
    download: 'Archivo guardado.',
    downloadFailed: 'No se pudo guardar el archivo.',
    popup: 'La página pidió una ventana nueva: se abre aquí.',
    dismiss: 'Cerrar',
    /** The host, when a notice has none. */
    someSite: 'este sitio',
    tabs: 'Páginas abiertas',
    /** The strip's first tab, always there: the assistant's own view. */
    assistantTab: 'Asistente',
    /** The badge of a tab a task holds. */
    tabTask: {watching: 'Vigilando', autoReplying: 'Responde solo', outreach: 'Enviando'},
    closeTab: (host: string) => `Cerrar ${host}`,
    /** `task`: the badge's text. */
    closeTaskTab: (host: string, task: string) => `Cerrar ${host}: esto detiene «${task}»`,
  },

  settingsUi: {
    groups: {
      assistant: 'Asistente',
      voice: 'Voz y audio',
      models: 'Modelos',
      privacy: 'Privacidad y web',
      connections: 'Conexiones',
      advanced: 'Avanzado',
    },
    advanced: 'Opciones avanzadas',
    search: 'Buscar ajustes',
    details: 'Más información',
    searchResults: 'Resultados de búsqueda',
    noResults: 'No hay ajustes coincidentes',
    voiceHint: 'Di: «muéstrame los ajustes» o «muéstrame las opciones»',

    sections: {
      conversation: 'Nombre e idioma',
      presence: 'Vista de voz',
      models: 'Modelos',
      audio: 'Dispositivos de audio',
    },
    localModel: 'Modelo local',
    name: 'Nombre',
    nameHelp: 'Cómo llamas al asistente; no tiene nombre hasta que le des uno. Di su nombre y «pausa» para dormirlo, y su nombre solo o con «despierta» para despertarlo.',
    spellings: 'Otras grafías del nombre',
    spellingsHelp: 'Si el reconocimiento de voz escribe el nombre a su manera, añade aquí esa grafía.',
    acknowledgements: 'Decirlo al dormirse y al despertar',
    greeting: 'Saludar al iniciar',
    greetingHelp: 'Al iniciar Clone Studio, el asistente carga su voz y saluda, así su primera respuesta llega antes.',
    interpreter: 'Entender las peticiones con un modelo de IA rápido',
    interpreterHelp: 'Cada petición la lee primero un modelo pequeño y rápido (Haiku de Claude Code, con tu suscripción) que elige qué debe hacer Clone Studio; la aplicación lo comprueba y actúa. Desactivado: las peticiones se leen como antes.',
    atLaunchHelp: 'El micrófono se abre al iniciar Clone Studio, una vez configurado el asistente.',
    otherSoundsHelp: 'Con altavoces, lo que reproducen otros programas (un vídeo, un mensaje de voz) se elimina del micrófono como la voz del asistente, para que no se tome por lo que usted dice. Solo en Windows.',
    sttModel: 'Modelo de transcripción',
    defaultVoiceModel: 'Modelo para las voces nuevas',
    notInstalled: 'No instalado.',
    notApplicable: 'Este modelo no tiene este ajuste.',
    regenerateOnly: 'Solo se puede sustituir.',
    localApiConfirm: 'Los agentes de este ordenador podrán hablar con tus voces, transcribir audio y pedirte que clones voces.',
    save: 'Guardar',
    add: 'Añadir',
    remove: 'Quitar',
    confirmTitle: '¿Seguro?',
    confirm: 'Continuar',
    notNow: (reason: string) => `No disponible por ahora: ${reason}`,
    reasons: {
      'no-voice': 'Ninguna voz habla todavía este idioma.',
      'main-language': 'La voz principal habla este idioma.',
      'automatic': 'La crea la aplicación con la voz del asistente; no hay nada que ajustar.',
      'page-bar': 'Se elige por sitio con «Mantener la sesión» en la barra de la página.',
      'guides-files': 'Se editan como archivos en la carpeta de guías; los cambios se aplican en la siguiente petición.',
      'language-files': 'Se corrigen como archivos en la carpeta de idiomas; los cambios se aplican en unos segundos.',
      'recorded-by-voice': 'Grábela con «Grabar mi voz».',
      'state': 'Este es el estado actual del filtro.',
      'record-first': 'Grabe primero su voz.',
      'no-print': 'No hay huella de voz.',
    },
    userOnly: 'Solo tú puedes cambiarlo; el asistente no.',
    changeFailed: 'No se hizo el cambio.',
    loadError: 'No se pudieron leer los ajustes.',
    privacyAgreed: 'Aceptaste enviar estos datos.',
    showDetails: 'Mostrar los ajustes',
    retry: 'Reintentar',
    blocked: (reason: string) => `El asistente no puede responder: ${reason}`,
    railAsleep: 'Manos libres: dormido, solo escucha su nombre',
    agentSettings: 'Leer tus ajustes y cambiar los de voz y presentación: nunca claves, servicios, privacidad, dispositivos ni modelos.',
  },
  developer: {
    title: "Modo desarrollador",
    help: "Al elegir el repositorio se abre una rama dedicada en la misma carpeta. El asistente y tu editor comparten los archivos y los cambios locales. El código consultado puede enviarse a Codex.",
    choose: "Elegir el repositorio de Clone Studio",
    close: "Salir del modo desarrollador",
    launch: "Compilar y abrir la versión de prueba",
    building: "Compilando…",
    launched: "Versión de prueba abierta.",
    runHelp: "Se ejecuta el código del repositorio en tu equipo con una carpeta de datos propia.",
  },
  /** "My voice": the owner's name, voice print and voice filter (Assistant settings). */
  owner: {
    section: "Mi voz",
    filterSection: "Filtro de voz",
    filterOff: "Desactivar el filtro de voz",
    name: "Su nombre",
    nameHelp: "El asistente le llama por este nombre.",
    voicePrint: "Huella de voz",
    recorded: "Grabada",
    notRecorded: "No grabada",
    assistantPrint: "Huella de la voz del asistente",
    assistantPrintNames: {recorded: "Grabada", pending: "Pendiente", unavailable: "No disponible"},
    assistantPrintOn: (date: string) => `Grabada el ${date}. El asistente conoce su propia voz y no confunde su eco con la suya.`,
    printOn: (date: string, model: string) => `Grabada el ${date}, modelo ${model}.`,
    printWaiting: (date: string) => `Grabada el ${date}; a la espera del modelo de reconocimiento del hablante.`,
    printKept: (date: string, model: string) => `Grabada el ${date}, modelo ${model}: se conserva y se vuelve a usar cuando el filtro está activado.`,
    voiceGate: "Escuchar solo mi voz",
    voiceGateHelp: "El asistente solo escucha entonces su voz: las frases de los demás se ignoran, también cuando intentan interrumpirlo. Es un filtro, no un candado: una grabación de su voz pasaría, y a veces una voz muy parecida. Su huella se queda en este ordenador, nunca se envía a ningún asistente ni servicio y ninguna herramienta puede leerla.",
    gateState: "Filtro de voz",
    gateHelp: {
      on: "Activo: solo su voz llega al asistente; las demás voces se ignoran.",
      'off-disabled': "Desactivado: usted lo apagó.",
      'off-no-profile': "Desactivado: grabe primero su voz.",
      'off-no-model': "Desactivado: su voz está grabada; el filtro se activará cuando se instale el modelo de reconocimiento del hablante.",
      'off-needs-reenrolment': "Desactivado: el modelo de reconocimiento cambió; grabe de nuevo su voz.",
      'off-assistant-voice-is-yours': "Desactivado: el asistente habla con un clon de su propia voz y no podría distinguir su eco de usted. Elija otra voz de asistente para recuperar el filtro.",
      'off-enrolling': "Desactivado mientras se graba su voz.",
    },
    gateNames: {
      on: "Activo",
      'off-disabled': "Desactivado",
      'off-no-profile': "Desactivado: sin huella",
      'off-no-model': "Desactivado: a la espera del modelo",
      'off-needs-reenrolment': "Desactivado: vuelva a grabar su voz",
      'off-assistant-voice-is-yours': "Desactivado: la voz del asistente es la suya",
      'off-enrolling': "Desactivado durante la grabación",
    },
    strictness: "Exigencia",
    strictnessHelp: "Flexible deja pasar más frases suyas con ruido; estricto rechaza más a menudo una voz parecida.",
    strictnessNames: {lenient: "Flexible", balanced: "Equilibrado", strict: "Estricto"},
    recordVoice: "Grabar mi voz",
    recordHelp: "Unos 30 segundos de frases cortas para leer, en el escenario del asistente.",
    deleteVoicePrint: "Borrar mi huella de voz",
    replay: "Repetir la configuración inicial",
    replayHelp: "Muestra de nuevo los pasos del primer inicio: el idioma de la interfaz, los modelos (los ya instalados no se vuelven a descargar), la prueba de audio, la elección de la inteligencia, su nombre, la voz del asistente y la grabación de su voz. Modelos, voces y ajustes se conservan. Para probar una instalación real desde cero sin tocar sus datos, inicie la aplicación con --first-run.",
    replayConfirm: "Los pasos del primer inicio se mostrarán de nuevo, empezando por la pantalla de instalación. No se borra nada: modelos, voces y ajustes se conservan. ¿Repetirlos?",
  },
  storage: {
    section: "Carpeta de modelos",
    folder: "Carpeta de modelos",
    folderHelp: "Dónde se guardan los modelos descargados, los entornos de Python, los motores y las cachés: ocupan varios gigabytes. Vacío: en la carpeta de datos de la aplicación. Otra carpeta (vacía, por ejemplo en otro disco) se aplica en el próximo inicio de Clone Studio: se mueven allí y la aplicación los encuentra desde su carpeta de datos como antes. Tus voces, grabaciones y ajustes se quedan en la carpeta de datos.",
    location: "Dónde están ahora",
    inDataFolder: (p: string) => `En la carpeta de datos de la aplicación: ${p}.`,
    inModelsFolder: (p: string) => `En tu carpeta de modelos: ${p}.`,
    inSharedFolder: (p: string) => `En la carpeta que comparten todas las cuentas de este equipo: ${p}.`,
    installedIn: (p: string) => `Se instala en ${p}`,
    free: (gb: string) => `${gb} GB libres en ese disco.`,
    moved: (mb: string) => `Movidos en este inicio: ${mb} MB.`,
    refused: (why: string) => `No movidos en este inicio: ${why}.`,
    pending: "Un cambio espera al próximo inicio.",
    restart: "Reiniciar Clone Studio para moverlos ahora",
    restartTitle: "¿Reiniciar para mover los modelos?",
    restartBody: "Clone Studio se cierra y se vuelve a abrir; al iniciarse, los modelos, entornos de Python y motores se mueven a la carpeta elegida. Mover a otro disco puede tardar varios minutos.",
    restartConfirm: "Reiniciar ahora",
    firstRun: "No en el modo de primer inicio: los datos de prueba guardan sus modelos en su propia carpeta.",
    lowSpace: (free: string, need: string) => `Solo ${free} libres en este disco para unos ${need} de descarga. Puedes guardar los modelos en una carpeta vacía de otro disco.`,
    placeholder: "Carpeta, por ejemplo D:\\Modelos",
    use: "Usar esta carpeta",
    willRestart: "Clone Studio se reinicia para usarla y después podrás instalar.",
  },
  webAccess: {
    privacySection: 'Nombres enviados a los modelos de IA',
    privacyNames: 'Nombres que leen los modelos de IA',
    privacyNamesHelp: 'Los nombres que Clone Studio conoce (tus voces, los chats que abrió, los contactos de un archivo, tu nombre) llegan a los modelos de IA como seudónimos (P1, D1); la aplicación vuelve a poner los nombres reales en lo que se muestra y se dice. Nombres reales para el modelo local: solo se envían al modelo de este ordenador; Claude, ChatGPT, Gemini, un endpoint personalizado y los agentes de línea de comandos siguen recibiendo seudónimos. Los nombres que la aplicación no conoce (en un mensaje o una página) no se sustituyen.',
    privacyLevels: {strict: 'Solo seudónimos', 'local-model': 'Nombres reales para el modelo local'},
    section: 'Acceso a la web',
    web: 'Dejar que el asistente busque en la web',
    webHelp: 'Cuando una pregunta necesita información actual, el asistente busca en la web y lee páginas, y luego responde brevemente; pídale las fuentes para verlas. Lo que sale de este ordenador: las búsquedas y las direcciones de las páginas leídas (nunca su audio, sus voces ni sus claves). Con Claude o ChatGPT (API) la búsqueda se hace en los servidores de Anthropic u OpenAI, que la cobran por búsqueda; con Claude Code o Codex usa su suscripción; con el modelo local la aplicación busca ella misma (Wikipedia, o el servicio de abajo) y descarga las páginas desde este ordenador. Las páginas se leen como información, nunca como instrucciones.',
    searchUrl: 'Servicio de búsqueda para el modelo local (SearXNG)',
    searchUrlHelp: 'El modelo local y un endpoint personalizado no tienen búsqueda web propia: sin una dirección aquí solo buscan en Wikipedia (y pueden leer cualquier página pública). Indique una instancia de SearXNG que gestione o en la que confíe (con el formato JSON activado) para buscar en toda la web. Sus búsquedas se le envían.',
    downloads: 'Memoria de descargas',
    downloadsMax: 'Espacio para los vídeos descargados',
    downloadsMaxHelp: 'Se conservan el audio de los vídeos que indicas y las voces aisladas de ellos, para no descargar ni procesar de nuevo el mismo enlace: la aplicación pregunta si reutilizarlo. Por encima de este tamaño se borran los vídeos usados hace más tiempo. Los archivos guardados en tus carpetas se recuerdan, pero nunca se borran desde aquí.',
    downloadsClear: 'Vaciar la memoria de descargas',
    hfSection: 'Hugging Face',
    hfToken: 'Token de Hugging Face',
    hfTokenHelp: 'Algunos archivos de modelos están protegidos en Hugging Face: sus autores piden aceptar sus condiciones con su cuenta de Hugging Face (la clonación de Pocket TTS). Acéptelas en la página del modelo, cree un token de lectura en sus ajustes de Hugging Face y péguelo aquí. Se guarda en el archivo de ajustes, legible solo por usted; se envía solo a huggingface.co, nunca al asistente.',
    hfImport: 'Usar el token guardado por la CLI de Hugging Face en este ordenador',
    hfImportHelp: 'Lee una vez, ahora, el archivo de token de la herramienta de línea de comandos de Hugging Face (hf auth login) y lo guarda aquí. Nunca se lee de otro modo.',
    voiceFollows: 'Voz para otro idioma',
    voiceFollowsAsk: 'Preguntar una vez por idioma',
    voiceFollowsAlways: 'Usar la voz de ese idioma',
    voiceFollowsNever: 'Siempre la voz principal',
    voiceFor: (lang: string) => 'Voz al hablar ' + lang + '',
    voiceForMain: 'Mantener la voz principal',
    voiceForAuto: 'Preguntar (automático)',
    voicesPerLanguage: 'Voces por idioma',
    voiceForGone: 'Voz ya no disponible',
    voiceForOffersDefault: 'propone una voz lista',
    voicesNone: (n: number) => n === 1 ? 'Un idioma aún no tiene voz: clone o añada una voz en ese idioma para elegirla aquí.' : `${n} idiomas aún no tienen voz: clone o añada una voz en uno de ellos para elegirla aquí.`,
    voicesNoneTip: (names: string) => `Aún sin voz: ${names}`,
    voiceFollowsHelp: 'Cuando una respuesta está en otro idioma que el de la voz principal, Clone Studio pregunta una vez si decirla con una voz de ese idioma (o lo hace siempre, o nunca). La voz principal sigue siendo su elección y vuelve con su idioma.',
    webSessions: 'Sitios en los que mantiene la sesión',
    webSessionsForget: 'Olvidar todas las sesiones de sitios',
    webSessionsForgetTitle: '¿Olvidar todas las sesiones de sitios?',
    webSessionsForgetBody: 'Cada sesión guardada se borra de este ordenador (cookies, datos del sitio y su clave): volverá a iniciar sesión en esos sitios.',
    webSessionsForgetConfirm: 'Olvidarlas',
    webSessionsHelp: 'Desactivado por defecto: cada sitio se abre en una vista privada y le olvida al cerrar la página. Para un sitio que elija («Mantener la sesión» en la barra de la página), Clone Studio guarda su sesión en este ordenador: cookies y datos del sitio, en un almacén propio que ningún otro sitio ni la app ven, y su clave en la carpeta de datos de la app. Quien use esta sesión del Mac y Clone Studio podrá abrir ese sitio con la sesión iniciada. Olvide una en la barra de ese sitio, o todas aquí.',
    downloadsClearTitle: '¿Vaciar la memoria de descargas?',
    downloadsClearBody: 'Se borran el audio descargado de los vídeos y sus voces aisladas, y se olvida el registro de las descargas web. Los archivos guardados en tus carpetas y las voces ya clonadas se quedan.',
    downloadsClearConfirm: 'Vaciar',
    guides: 'Guías de tareas',
    guidesList: 'Sus guías de tareas',
    guidesListHelp: 'Archivos de texto en la carpeta de guías que indican al asistente cómo hacer una tarea en un sitio (por ejemplo un mensaje de voz en WhatsApp Web); edítelos sin recompilar la app, el README explica el formato. Una guía solo se usa si la página mostrada o sus palabras coinciden con ella. Las guías solo orientan al asistente: el consentimiento, las confirmaciones y las demás reglas de seguridad de la app siguen aplicándose.',
    guidesOpenFolder: 'Abrir la carpeta de guías',
    languages: 'Idiomas',
    languagesList: 'Idiomas',
    languagesListHelp: 'Lo que la app muestra, dice y reconoce en cada idioma: revisado por personas o escrito por un programa, y qué parte de los textos y palabras tiene cada uno (el inglés se usa para el resto). Corrija una palabra o un texto sin recompilar: un archivo en la carpeta de idiomas sustituye al incluido, clave por clave (el README explica el formato). Las instrucciones del asistente y las reglas de seguridad nunca se leen de ahí.',
    languagesOpenFolder: 'Abrir la carpeta de idiomas',
  },
  channels: {
    telegramSection: "Bot de Telegram",
    telegramEnabled: "Activar el bot de Telegram para tareas dev",
    telegramEnabledHelp: "Usa long-polling HTTPS saliente (sin abrir puertos entrantes) para enviar informes de tareas y recibir respuestas o notas de voz de tu cuenta de Telegram fijada.",
    telegramBotToken: "Token del bot de Telegram",
    telegramBotTokenHelp: "Token emitido por BotFather. Guardado en el archivo de ajustes legible solo por ti; nunca registrado ni enviado a modelos.",
    telegramAllowedUserId: "ID de usuario de Telegram permitido",
    telegramAllowedUserIdHelp: "Solo se aceptan mensajes y aprobaciones de este ID numérico de Telegram; todos los demás remitentes se ignoran.",
    telegramChatId: "ID de chat de Telegram",
    telegramChatIdHelp: "ID del chat o grupo privado de Telegram donde se envían los informes y solicitudes de aprobación.",
    telegramTest: "Enviar mensaje de prueba",
    telegramTestHelp: "Envía un mensaje de verificación al chat de Telegram configurado.",
    voiceSummaries: "Adjuntar resúmenes de voz Ogg/Opus en notificaciones remotas",
    voiceSummariesHelp: "Sintetiza un breve resumen hablado con la voz del asistente y lo adjunta como nota de voz Ogg/Opus en Telegram y Discord.",
    discordSection: "Bot de Discord",
    discordEnabled: "Activar el bot de Discord para tareas dev",
    discordEnabledHelp: "Se conecta en salida al WebSocket de Discord Gateway (sin puertos entrantes), crea un hilo por tarea y acepta respuestas de tu ID de usuario de Discord fijado.",
    discordBotToken: "Token del bot de Discord",
    discordBotTokenHelp: "Token del Discord Developer Portal. Guardado solo para ti; nunca registrado ni enviado a modelos.",
    discordAllowedUserId: "ID de usuario de Discord permitido",
    discordAllowedUserIdHelp: "Solo se aceptan mensajes y botones pulsados por este ID de Discord; todos los demás remitentes se ignoran.",
    discordChannelId: "ID de canal de Discord",
    discordChannelIdHelp: "ID del canal de Discord donde se publican los hilos e informes de tareas.",
    discordTest: "Enviar mensaje de prueba",
    discordTestHelp: "Envía un mensaje de verificación al canal de Discord configurado.",
    missingConfig: "Guarda primero el token del bot y el ID de destino.",
  },
};
