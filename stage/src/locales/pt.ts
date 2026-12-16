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

// Stage page words in Portuguese. Machine-produced: needs review by a native speaker.
import type {Strings} from '../i18n';

export const PT: Strings = {
  install: {preparing: 'Preparação', downloading: 'Download', installing: 'Instalação',
    finishing: 'Finalização', installed: 'Instalado', cancelled: 'Instalação cancelada', failed: 'A instalação falhou'},
  ignored: {
    'not-recognised': "Voz não reconhecida: demasiado curta para ter a certeza de que é você",
    'other-voice': "Não era a sua voz",
    'own-voice': "Era a minha própria voz",
    'clip-echo': "Era o som do excerto",
    'no-words': "Não percebi nenhuma palavra",
    asleep: (n: string) => `Em repouso: diga «${n}» para me acordar`,
    // Without a name (the user has not given one yet).
    hintUnnamed: 'diga uma frase mais longa',
    asleepUnnamed: 'Em repouso: prima «Acordar» para me acordar',
    blocked: "Estou bloqueado: veja a explicação",
    busy: "Estava ocupado: peça de novo",
    'not-handled': "Ouvi, mas não fiz nada com isso: repita",
    filterOff: "Desativar o filtro de voz",
  },
  reconnecting: 'Reconectando…',
  connecting: 'Conectando…',
  disconnected: 'Desconectado',
  noToken: 'Abra o palco a partir do Clone Studio: este link não tem token de acesso.',
  refused: 'O palco recusou esta página. Abra-a novamente a partir do Clone Studio.',
  listening: 'Ouvindo',
  consentHelper: 'Marque a caixa para continuar.',
  volume: 'Volume de saída do sistema',
  usingVoice: (name: string) => `A usar a voz ${name}`,
  clearActiveVoice: 'Deixar de usar esta voz',
  close: 'Fechar',
  cancel: 'Cancelar',
  record: 'Gravar',
  stop: 'Parar',
  recordAgain: 'Gravar de novo',
  play: 'Reproduzir',
  stopPlaying: 'Parar',
  pausePlaying: 'Pausar',
  resumePlaying: 'Retomar',
  playerPosition: 'Posição da reprodução',
  navBack: 'Voltar',
  navForward: 'Avançar',
  rangeStart: 'Início',
  rangeEnd: 'Fim',
  rangeLength: 'Duração',
  listenSelection: 'Ouvir a seleção',
  selected: 'Selecionado',
  verified: 'Clone Studio',
  verifiedHint: 'Mostrado pelo próprio Clone Studio, não pelo assistente.',
  requestOf: (i: number, n: number) => `Pedido ${i} de ${n}`,
  secretSet: 'Definido',
  secretUnset: 'Não definido',
  run: 'Executar',
  searchingWeb: 'Pesquisando na web',
  openPage: 'Abrir',
  openPageLabel: (site: string) => `Abrir ${site} no navegador`,
  you: 'Você',
  assistant: 'Assistente',
  showMore: 'Mostrar tudo',
  showLess: 'Mostrar menos',
  copy: 'Copiar',
  copied: 'Copiado',
  current: {inUse: 'Em uso', assistant: 'Voz do assistente', default: 'Padrão'},
  zoomImage: 'Ampliar a imagem',
  pasteRefused: (why: string) => `Não colado: ${why}`,
  pasteFailed: 'O conteúdo colado não pôde ser enviado para a aplicação.',
  dropHere: 'Solte para o dar ao assistente',
  files: {
    places: 'Locais',
    up: 'Subir',
    upHint: 'Pasta superior',
    name: 'Nome',
    date: 'Data',
    size: 'Tamanho',
    length: 'Duração',
    sortBy: 'Ordenar por',
    showAll: 'Mostrar todos os arquivos',
    hidden: (n: number) => (n === 1 ? '1 outro arquivo oculto' : `${n} outros arquivos ocultos`),
    empty: 'Nada utilizável aqui.',
    page: (i: number, n: number) => `Página ${i} de ${n}`,
    prev: 'Anterior',
    next: 'Seguinte',
    folder: 'Pasta',
    cannotRead: 'Ilegível',
    link: 'Link',
    list: 'Arquivos',
    back: 'Voltar',
    forward: 'Avançar',
    backHint: (apple: boolean) => `Pasta anterior (${apple ? '⌘' : 'Alt'}+←)`,
    forwardHint: (apple: boolean) => `Pasta seguinte (${apple ? '⌘' : 'Alt'}+→)`,
    navigation: 'Navegação',
    selection: 'Seleção',
    remove: (name: string) => `Remover ${name}`,
    clear: 'Desmarcar tudo',
    open: 'Abrir',
    openCount: (n: number) => `Abrir (${n})`,
    selected: (n: number) => (n === 1 ? '1 item selecionado' : `${n} itens selecionados`),
    noneSelected: 'Nada selecionado',
    selectRow: (name: string) => `Selecionar ${name}`,
  },
  press: {
    stop: 'Parar a resposta',
    retry: 'Tentar de novo',
    wake: 'Acordar',
    finish: 'Enviar agora',
    pause: 'Pausar a escuta',
    resume: 'Retomar a escuta',
  },
  state: {
    idle: 'Esperando',
    waiting: 'Esperando sua voz',
    hearing: 'Ouvindo',
    transcribing: 'Transcrição',
    thinking: 'Pensando',
    tool: 'Processando',
    speaking: 'Falando',
    sleeping: 'Em repouso',
    paused: 'Em pausa',
    blocked: 'Bloqueado',
    loading: 'Carregando',
    ignored: 'Outra voz foi ignorada',
  },
  models: {
    group: 'Modelos ativos',
    stt: 'Reconhecimento de voz',
    brain: 'Inteligência',
    tts: 'Síntese de voz',
    notInstalled: 'Não instalado',
    notConfigured: 'Não configurado',
  },
  actions: {
    sub: 'Atalhos',
    title: 'Ações',
    heading: 'O que você quer fazer?',
    voices: 'Criar / clonar uma voz',
    voicesHint: 'Gerencie suas vozes ou clone uma nova',
    generate: 'Gerar uma mensagem de voz',
    generateHint: 'Escreva ou dite um texto falado com uma voz clonada',
    whatsapp: 'WhatsApp',
    whatsappHint: 'Abrir o WhatsApp dentro do assistente',
    projects: 'Projetos',
    projectsHint: 'Trabalhar nos seus projetos e tarefas de código',
  },
};
