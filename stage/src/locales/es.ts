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

// Stage page words in Spanish. Machine-produced: needs review by a native speaker.
import type {Strings} from '../i18n';

export const ES: Strings = {
  install: {preparing: 'Preparando', downloading: 'Descargando', installing: 'Instalando',
    finishing: 'Finalizando', installed: 'Instalado', cancelled: 'Instalación cancelada', failed: 'La instalación ha fallado'},
  ignored: {
    'not-recognised': "Voz no reconocida: demasiado corta para estar seguro de que es usted",
    'other-voice': "No era su voz",
    'own-voice': "Era mi propia voz",
    'clip-echo': "Era el sonido del fragmento",
    'no-words': "No he entendido ninguna palabra",
    asleep: (n: string) => `En reposo: diga «${n}» para despertarme`,
    // Without a name (the user has not given one yet).
    hintUnnamed: 'diga una frase más larga',
    asleepUnnamed: 'En reposo: pulse «Despertar» para despertarme',
    blocked: "Estoy bloqueado: vea la explicación",
    busy: "Estaba ocupado: vuelva a pedirlo",
    'not-handled': "Le oí pero no hice nada con ello: repítalo",
    filterOff: "Desactivar el filtro de voz",
  },
  reconnecting: 'Reconectando…',
  connecting: 'Conectando…',
  disconnected: 'Desconectado',
  noToken: 'Abre el escenario desde Clone Studio: este enlace no tiene token de acceso.',
  refused: 'El escenario ha rechazado esta página. Ábrela de nuevo desde Clone Studio.',
  listening: 'Escuchando',
  consentHelper: 'Marca la casilla para continuar.',
  volume: 'Volumen de salida del sistema',
  usingVoice: (name: string) => `Usando la voz ${name}`,
  clearActiveVoice: 'Dejar de usar esta voz',
  close: 'Cerrar',
  cancel: 'Cancelar',
  record: 'Grabar',
  stop: 'Detener',
  recordAgain: 'Volver a grabar',
  play: 'Reproducir',
  stopPlaying: 'Detener',
  pausePlaying: 'Pausa',
  resumePlaying: 'Reanudar',
  playerPosition: 'Posición de reproducción',
  navBack: 'Atrás',
  navForward: 'Adelante',
  rangeStart: 'Inicio',
  rangeEnd: 'Fin',
  rangeLength: 'Duración',
  listenSelection: 'Escuchar la selección',
  selected: 'Seleccionado',
  verified: 'Clone Studio',
  verifiedHint: 'Mostrado por Clone Studio, no por el asistente.',
  requestOf: (i: number, n: number) => `Solicitud ${i} de ${n}`,
  secretSet: 'Definido',
  secretUnset: 'Sin definir',
  run: 'Ejecutar',
  searchingWeb: 'Buscando en la web',
  openPage: 'Abrir',
  openPageLabel: (site: string) => `Abrir ${site} en el navegador`,
  you: 'Tú',
  assistant: 'Asistente',
  showMore: 'Mostrar todo',
  showLess: 'Mostrar menos',
  copy: 'Copiar',
  copied: 'Copiado',
  current: {inUse: 'En uso', assistant: 'Voz del asistente', default: 'Predeterminado'},
  zoomImage: 'Ampliar la imagen',
  pasteRefused: (why: string) => `No se ha pegado: ${why}`,
  pasteFailed: 'Lo pegado no se pudo enviar a la aplicación.',
  dropHere: 'Suelta aquí para dárselo al asistente',
  files: {
    places: 'Ubicaciones',
    up: 'Subir',
    upHint: 'Carpeta superior',
    name: 'Nombre',
    date: 'Fecha',
    size: 'Tamaño',
    length: 'Duración',
    sortBy: 'Ordenar por',
    showAll: 'Mostrar todos los archivos',
    hidden: (n: number) => (n === 1 ? '1 archivo más oculto' : `${n} archivos más ocultos`),
    empty: 'Aquí no hay nada utilizable.',
    page: (i: number, n: number) => `Página ${i} de ${n}`,
    prev: 'Anterior',
    next: 'Siguiente',
    folder: 'Carpeta',
    cannotRead: 'No se puede leer',
    link: 'Enlace',
    list: 'Archivos',
    back: 'Atrás',
    forward: 'Adelante',
    backHint: (apple: boolean) => `Carpeta anterior (${apple ? '⌘' : 'Alt'}+←)`,
    forwardHint: (apple: boolean) => `Carpeta siguiente (${apple ? '⌘' : 'Alt'}+→)`,
    navigation: 'Navegación',
    selection: 'Selección',
    remove: (name: string) => `Quitar ${name}`,
    clear: 'Deseleccionar todo',
    open: 'Abrir',
    openCount: (n: number) => `Abrir (${n})`,
    selected: (n: number) => (n === 1 ? '1 elemento seleccionado' : `${n} elementos seleccionados`),
    noneSelected: 'Nada seleccionado',
    selectRow: (name: string) => `Seleccionar ${name}`,
  },
  press: {
    stop: 'Detener la respuesta',
    retry: 'Reintentar',
    wake: 'Despertar',
    finish: 'Enviar ahora',
    pause: 'Pausar la escucha',
    resume: 'Reanudar la escucha',
  },
  state: {
    idle: 'En reposo',
    waiting: 'Esperando tu voz',
    hearing: 'Escuchando',
    transcribing: 'Transcribiendo',
    thinking: 'Pensando',
    tool: 'Trabajando',
    speaking: 'Hablando',
    sleeping: 'Dormido',
    paused: 'En pausa',
    blocked: 'Bloqueado',
    loading: 'Cargando',
    ignored: 'Se ha ignorado otra voz',
  },
  models: {
    group: 'Modelos activos',
    stt: 'Reconocimiento de voz',
    brain: 'Inteligencia',
    tts: 'Síntesis de voz',
    notInstalled: 'No instalado',
    notConfigured: 'Sin configurar',
  },
  actions: {
    sub: 'Accesos rápidos',
    title: 'Acciones',
    heading: '¿Qué quieres hacer?',
    voices: 'Crear / clonar una voz',
    voicesHint: 'Gestionar tus voces o clonar una nueva',
    generate: 'Generar un mensaje de voz',
    generateHint: 'Escribir o dictar texto hablado con una voz clonada',
    whatsapp: 'WhatsApp',
    whatsappHint: 'Abrir WhatsApp dentro del asistente',
    projects: 'Proyectos',
    projectsHint: 'Trabajar en tus proyectos y tareas de código',
  },
};
