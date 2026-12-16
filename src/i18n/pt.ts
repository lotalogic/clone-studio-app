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

// One "pt" for Portugal and Brazil. Wording avoids the words that differ
// (ecrã/tela, descarregar/baixar, altifalante/alto-falante) where it can;
// progress labels use the gerund, which reads naturally in Brazil and is
// understood in Portugal.
export const pt: Strings = {
  runtimes: {
    title: 'Comum',
    hint: 'Os motores em que os modelos funcionam, partilhados por vários modelos: qual executa cada modelo, a sua versão e compilação, e quando é transferido.',
    zonosTag: 'ZONOS nativo',
    tagTitle: (name) => `Funciona em ${name}`,
    processor: 'Processador',
    state: {
      'in-app': 'Parte da aplicação',
      bundled: 'Incluído na aplicação',
      installed: 'Instalado',
      installing: 'A transferir',
      'to-download': 'Por transferir',
      'with-model': 'Com o seu modelo',
      failed: 'Falhou',
      unavailable: 'Indisponível aqui',
    },
    delivery: {
      'in-app': 'Parte da aplicação: nada a transferir.',
      bundled: 'Incluído na aplicação, instalado com o seu modelo.',
      'at-launch': 'Transferido em segundo plano ao iniciar a aplicação, seja qual for o modelo de voz escolhido.',
      'with-model': 'Transferido com o primeiro modelo que precisa dele.',
    },
    runs: (models) => `Executa ${models}.`,
    speechToText: 'Executa o reconhecimento de voz, todos os modelos.',
    assistant: 'Executa o modelo local do assistente.',
    inSize: 'Incluído no tamanho de cada modelo',
    untested: 'Fixado, ainda não executado neste tipo de computador.',
    untestedShort: 'não testado aqui',
    forChoice: 'Usado pela sua escolha',
    buildLabel: 'Compilação',
    setting: 'Compilação do audio.cpp',
    auto: (build) => `Automático (recomendado: ${build})`,
    cpuOption: (build) => `Só processador (${build})`,
    unsuited: 'Este computador não cumpre os requisitos: provavelmente falhará e depois funcionará no processador.',
    unsuitedShort: 'falha provável',
    refused: (backend) => `${backend} falhou neste computador: a funcionar no processador.`,
    refusedBefore: (backend) => `${backend} já falhou neste computador: funcionaria no processador.`,
    choiceUnknown: 'A compilação escolhida antes não existe neste computador: é usada a automática.',
    changeError: 'Não foi possível mudar a compilação',
    failedRetry: 'Nova tentativa no próximo arranque e com o primeiro modelo que precisar dele.',
    progress: (done, total) => `${done} de ${total}`,
    dependencyTitle: (name) => `Instalado com este modelo, antes dele: ${name}`,
  },

  app: {
    name: 'Clone Studio',
    loading: 'Carregando…',
    loadErrorTitle: 'Não foi possível iniciar o Clone Studio',
    retry: 'Tentar novamente',
    firstRunBanner: "Modo de primeiro arranque (dados de teste)",
    firstRunHint: "A aplicação funciona como uma instalação nova, numa pasta de teste; os seus dados reais não são usados.",
  },

  uiLanguage: {
    section: 'Interface',
    label: 'Idioma da interface',
    help: 'O idioma dos menus, botões e mensagens desta janela. O idioma do assistente e o de cada voz são escolhidos à parte.',
    auto: (name) => `Seguir o sistema (${name})`,
    settingsTitle: 'Definições',
    overridden: (name) =>
      `${name} nesta sessão: o Clone Studio foi iniciado com um idioma imposto (--lang ou CLONE_STUDIO_LANG). A escolha abaixo aplica-se no próximo arranque sem ele.`,
    firstRun: 'Idioma',
    applying: 'A mudar o idioma…',
  },

  languageNames: {
    fr: 'Francês',
    en: 'Inglês',
    de: 'Alemão',
    es: 'Espanhol',
    it: 'Italiano',
    pt: 'Português',
    nl: 'Holandês',
  },

  steps: {
    label: 'Progresso da configuração',
    setup: 'Instalação',
    audio: 'Áudio',
    assistant: 'Assistente',
    stepOf: (n, total) => `Passo ${n} de ${total}`,
  },

  common: {
    back: 'Voltar',
    continue: 'Continuar',
    cancel: 'Cancelar',
    close: 'Fechar',
    retry: 'Tentar novamente',
    save: 'Salvar',
    ok: 'OK',
    errorTitle: 'Ocorreu um problema',
  },

  nav: {
    label: 'Navegação principal',
    voices: 'Vozes',
    generate: 'Gerar',
    models: 'Modelos',
    assistant: 'Assistente',
    projects: 'Projetos',
    pendingRequests: (n) =>
      n === 1 ? '1 pedido de clonagem aguardando' : `${n} pedidos de clonagem aguardando`,
    artifacts: 'Artefatos',
    /** The categories of Models, entries under it. */
    modelsTts: 'Síntese de voz',
    modelsStt: 'Reconhecimento de voz',
    modelsBrain: 'Inteligência',
    modelsCleaning: 'Limpeza de áudio',
    modelsVoiceDetection: 'Deteção de voz',
    audioSettings: 'Configurações de áudio',
    handsFreeOn: 'Mãos livres: o microfone está aberto',
    handsFreePaused: 'Mãos livres em pausa',
    busyTitle: 'Só um momento',
    busy: {
      recording: 'Há uma gravação em andamento. Pare-a antes de sair desta página.',
      importing:
        'O áudio está sendo importado do vídeo. Espere terminar ou cancele ' +
        'antes de sair desta página.',
      transcribing:
        'O reconhecimento de voz está em andamento. Vai terminar em instantes.',
      cloning:
        'Uma voz está sendo criada. Você poderá sair desta página quando ela ' +
        'estiver pronta.',
      generating:
        'Um áudio está sendo gerado. Você poderá sair desta página quando ele ' +
        'estiver pronto.',
      answering:
        'O assistente está respondendo. Espere ele terminar, ou clique em ' +
        'Parar antes de sair desta página.',
    },
  },

  setup: {
    title: 'Preparar o Clone Studio',
    sections: {
      hearing: {title: 'Reconhecimento de voz'},
      speaking: {title: 'Síntese de voz'},
      recognition: {title: 'Reconhecimento da sua voz'},
      tools: {title: 'Ferramentas de áudio'},
    },
    audio: 'Áudio',
    video: 'Vídeo',
    comingSoon: 'Em breve',
    optional: 'Opcional',
    stepNames: {
      'voice-model': 'Modelo de voz',
      'whisper-model': 'Modelo de reconhecimento de fala Whisper',
      'speaker-model': 'Modelo de reconhecimento do locutor',
      'diarizer-model': 'Modelo de separação de locutores',
    },
    totalTitle: 'Total a baixar',
    status: {
      pending: 'Em espera',
      running: 'Em curso',
      done: 'Pronto',
      error: 'Falhou',
    },
    alreadyInstalled: 'Já instalado',
    forceDownload: 'Baixar modelos novamente',
    forceDownloadTitle: 'Ignorar os modelos já baixados neste computador e baixá-los novamente da internet',
    start: 'Fazer download e instalar',
    cancel: 'Cancelar',
    cancelling: 'Cancelando…',
    cancelled:
      'A instalação foi cancelada. Os downloads continuam de onde pararam.',
    retry: 'Tentar novamente',
    retryHint: 'Os downloads continuam de onde pararam.',
    allDone: 'Está tudo instalado.',
    continue: 'Continuar',
    bytes: (done, total) => `${done} de ${total}`,
    licence: (spdx) => `Licença ${spdx}`,
    licenceTitle: 'Abrir a página da licença no navegador',
    codeLicence: (spdx) => `Código: ${spdx}`,
    speakerLater: 'Opcional: todo o resto funciona sem ele. Você pode instalá-lo depois em Modelos.',
    diarizerWhat: 'separa vozes que se sobrepõem',
    diarizerLater: 'Opcional: todo o resto funciona sem ele. O isolamento de vozes vai oferecê-lo de novo quando precisar.',
    installInstead: (name, size) => `Instalar ${name} no lugar (${size})`,
    fallbackHint: (model, other) =>
      `Não foi possível instalar ${model} neste computador. Você pode instalar ${other} no lugar: ele tem vozes prontas, e ${model} poderá ser adicionado depois em Modelos.`,
    /** The speech-to-text choice (a machine with none installed). */
    sttHint: 'Transcreve o que você diz. Os três modelos sugeridos são os indicados para o seu idioma; poderá escolher outro mais tarde em Modelos.',
    sttOthers: 'Outros',
    sttOthersLabel: 'Outro modelo de reconhecimento de voz',
    voiceOthersLabel: 'Outro modelo de síntese de voz',
    noCloning: 'sem clonagem de voz',
    noCloningTitle: 'Este modelo fala apenas com as suas vozes prontas: não pode clonar uma voz.',
    runsOnGpu: (backend) => `GPU (${backend})`,
    runsOnGpuTitle: 'Funciona na placa gráfica deste computador.',
    runsOnCpu: 'apenas processador',
    runsOnCpuTitle: 'Neste computador funciona no processador, sem a placa gráfica: mais lento.',
    noRuntime: 'indisponível neste computador',
    noRuntimeTitle: 'Ainda nada faz este modelo funcionar neste sistema.',
    runtimeUntested: 'A variante do seu motor para este computador ainda não foi testada.',
    gpuMemoryShort: (need) => `Precisa de cerca de ${need} de memória de vídeo, mais do que esta placa gráfica tem.`,
    memoryNeed: (size) => `memória: cerca de ${size}`,
    sttMadeFor: (lang) => `Feito para ${lang}`,
    sttGeneral: 'Geral e multilíngue',
    sttOther: (lang) => `Não para ${lang}`,
    sttLanguages: (n) => `${n} idiomas`,
    sttAnyLanguage: 'Cerca de cem idiomas',
    sttTooLarge: (need, available, total) => `Grande demais para este computador: precisa de cerca de ${need}, ${available} disponíveis (${total} no total).`,
    sttTooLargeTotal: (need, total) => `Grande demais para este computador: precisa de cerca de ${need}, ${total} no total.`,
    sttTooLargeShort: 'Grande demais para este computador',
    sttCaution: {'may-answer': 'Pode responder ao que foi dito em vez de o transcrever (uma pergunta ou um comando curtos): pouco adequado a comandos de voz.'},
  },

  /** The install page's choice of the default voice (Kokoro's ready-made voices). */
  voiceChoice: {
    label: 'Voz padrão',
    hint: 'O assistente fala com ela e Gerar a propõe. Pode alterá-la a qualquer momento.',
    listen: 'Ouvir',
    stop: 'Parar',
    preparing: 'A preparar…',
    listenLabel: (name: string) => `Ouvir ${name}`,
    current: 'Voz atual',
    otherLanguages: 'Outros idiomas',
    gender: {female: 'Voz feminina', male: 'Voz masculina'} as Record<string, string>,
    noVoiceForLanguage: (language: string) => `Ainda não há nenhuma voz pronta em ${language}: são oferecidas as inglesas. Mais tarde poderá clonar uma voz em ${language}.`,
    limited: 'Utilizável com limitações: algumas palavras são mal pronunciadas.',
    siwisCredit: 'Treinada com o corpus SIWIS (CC BY 4.0): cite-o quando publicar áudio feito com esta voz.',
    playFailed: (error: string) => `Não foi possível reproduzir a amostra. ${error}`,
    loadError: 'Não foi possível listar as vozes.',
    saving: 'A guardar…',
    currentNamed: (name) => `Voz atual: ${name}`,
    languageLabel: 'Idioma da voz',
  },

  voiceCredits: {
    link: 'Créditos',
    title: 'Créditos das vozes padrão',
    lead: 'Cada voz padrão é calculada a partir de uma gravação pública; nenhuma gravação vem com o app. As licenças delas pedem estes créditos.',
    source: 'Fonte',
  },

  /** The wizard's last page: use the assistant, and if so its language model. */
  assistantStep: {
    title: 'Usar o assistente?',
    /** Said by the assistant's voice on the page, and written under its animation. */
    intro: 'Por agora não tenho inteligência. Se quiser, pode ligar-me a um modelo de IA para que me torne o seu assistente.',
    lead: 'O assistente é um assistente de voz: responde em voz alta e pode controlar a aplicação por si (vozes, geração, definições). Precisa de um modelo de linguagem: um agente de linha de comandos como Claude Code ou Codex com a sua própria subscrição, uma chave de API ou um modelo neste computador.',
    label: 'Usar o assistente',
    yes: 'Sim',
    yesHint: 'Escolha já o seu modelo de linguagem.',
    no: 'Não',
    noHint: 'Vozes, Gerar e Modelos funcionam sem ele. Abra Assistente quando o quiser configurar.',
    finish: 'Concluir',
    waiting: 'Escolha um modelo de linguagem acima, ou responda «Não».',
    nameLabel: 'Como quer chamar o assistente?',
    nameHint: 'Dirá este nome para falar com ele, pô-lo a dormir e acordá-lo.',
    /** The name offered for the assistant, by its voice's gender (a name typed by the user wins). */
    defaultName: {female: 'Emma', male: 'Ted'},
    introPreparing: 'A preparar a voz…',
    nameContinue: 'Continuar',
    nameInvalid: 'Um nome tem de 1 a 24 letras (espaços, hífens e apóstrofos no interior).',
  },

  audio: {
    systemVolume: 'Volume de saída do sistema',
    title: 'Verifique o microfone e a saída de áudio',
    lead:
      'Escolha os dispositivos e fale normalmente. A barra deve entrar bem ' +
      'na zona verde sem chegar ao vermelho.',
    input: 'Microfone',
    output: 'Saída de áudio',
    systemDefault: 'Padrão do sistema',
    systemDefaultNamed: (name) => `Padrão do sistema (${name})`,
    testSound: 'Reproduzir som de teste',
    testSoundPlaying: 'Reproduzindo…',
    meterLabel: 'Nível do microfone',
    clip: 'Clip',
    devicesError: 'Não foi possível listar os dispositivos de áudio.',
    monitorError: 'Não foi possível abrir o microfone.',
    continue: 'Continuar',
    settingsTitle: 'Configurações de áudio',
    fallbackInput: (chosen: string, using: string) => `${chosen} não está disponível: por agora ouve-se com ${using}.`,
    fallbackOutput: (chosen: string, using: string) => `${chosen} não está disponível: por agora reproduz-se em ${using}.`,
    fallbackHint: 'Indisponível: é usado o dispositivo predefinido',
    fallbackRetry: 'Tentar de novo',
    chosenInput: 'O microfone escolhido',
    chosenOutput: 'A saída escolhida',
  },

  stages: {
    'starting-engine': 'Iniciando o motor de voz',
    'loading-model': 'Carregando o modelo de voz',
    transcribing: 'Transcrevendo a gravação',
    cloning: 'Criando o perfil de voz',
    generating: 'Gerando a fala',
  },

  voices: {
    title: 'Vozes',
    voiceHint: 'Diga: «clona a minha voz» ou «clona a voz desta mensagem de voz».',
    lead:
      'Cada voz é clonada a partir de uma gravação curta. Crie quantas ' +
      'quiser e escolha uma na hora de gerar.',
    newVoice: 'Nova voz',
    listLabel: 'Suas vozes',
    meta: (language, date) => `${language} · criada em ${date}`,
    modelTitle: 'Modelo de voz',
    /** The tag of the assistant's voice, listed first. */
    assistantVoice: 'Voz do assistente',
    sectionCount: (n: number) => `${n} modelos`,
    renameSection: 'Renomear todas as vozes com este nome',
    renameSectionLead: (models: string) => `Todas as vozes com este nome são renomeadas: ${models}.`,
    conflictTitle: (name: string) => `“${name}” já existe`,
    conflictLead: (name: string) =>
      `Já existe uma voz chamada “${name}” com os modelos abaixo. A nova voz pode substituí-la, ou ambas podem ser mantidas com outro nome.`,
    conflictLine: (model: string, language: string) => `${model} · ${language}`,
    conflictAssistant: 'É a voz com que o assistente fala: ele falará com a nova.',
    conflictJoins: (models: string, name: string) => `Isto adiciona ${models} a “${name}”.`,
    conflictCheck:
      'Quero substituí-la: a gravação e o perfil são substituídos pelos novos; as definições e o áudio gerado ficam.',
    conflictOverwrite: 'Substituir',
    conflictKeepBoth: 'Manter ambas (escolher outro nome)',
    conflictAnotherName: 'Escolha outro nome para a nova voz.',
    makeAgainReplaces: (models: string) =>
      `Este nome já existe com ${models}: refazê-la substitui essa voz.`,
    rename: 'Renomear',
    renameTitle: 'Renomear a voz',
    delete: 'Apagar',
    deleteTitle: (name) => `Apagar “${name}”?`,
    deleteBody:
      'Uma voz apagada não pode ser recriada exatamente igual, nem mesmo com ' +
      'uma nova gravação da mesma pessoa. Os áudios já gerados com ela são ' +
      'mantidos.',
    deleteConfirm: 'Apagar a voz',
    makeAgain: 'Refazer com outros modelos',
    makeAgainTitle: (name) => `Refazer «${name}»`,
    makeAgainLead: 'A partir da gravação guardada com esta voz, é criada uma nova voz com cada modelo marcado. Esta voz fica como está.',
    makeAgainNone: 'Nenhum outro modelo instalado pode criar esta voz.',
    makeAgainTranscript: 'Texto da gravação (verifique-o)',
    makeAgainConsent: 'Tenho o consentimento da pessoa a quem pertence esta voz.',
    makeAgainGo: (n) => (n === 1 ? 'Criar a voz' : `Criar ${n} vozes`),
    madeIn: (name, model, secs) => `${name} · ${model} · criada em ${secs} s`,
    notMade: (model, error) => `${model}: não criada. ${error}`,
    deleteOriginal: 'Apagar a gravação original',
    deleteAssistantVoice: 'É a voz do assistente: escolha outra voz para ele antes de eliminar esta.',
    deleteOriginalTitle: (name) => `Apagar a gravação de «${name}»?`,
    deleteOriginalBody: 'A voz e o seu perfil ficam, mas já não poderá ser refeita com outros modelos.',
    deleteOriginalConfirm: 'Apagar a gravação',
    originalKept: (secs) => `Gravação original guardada (${secs})`,
    originalDropped: 'Gravação original não guardada: não pode ser refeita com outros modelos.',
    cloneTime: (secs) => `criada em ${secs} s`,
    emptyTitle: 'Nenhuma voz ainda',
    emptyBody:
      'Fale por uns dez segundos e o Clone Studio aprende a voz. Você pode ' +
      'criar várias, em idiomas diferentes, e escolher uma a cada vez que ' +
      'gerar.',
    emptyAction: 'Criar uma voz',
    sourceVideo: (video, start, end) => `De “${video}”, de ${start} a ${end}`,
    sourceFile: (file, start, end) => `De «${file}», de ${start} a ${end}`,
    sourceCleaned: 'limpa',
    sourceDesigned: (label) => `Voz pronta: ${label} · sintética`,
    sourceDefault: (licence) => `Voz padrão fornecida com o app · ${licence}`,
    creditsEntry: 'Créditos das vozes padrão',
    editFileMissingTitle: 'Não foi possível encontrar o ficheiro',
    editFileMissing: (file, path) =>
      `«${file}» já não está em ${path}: pode ter sido movido, renomeado ou ` +
      'apagado, ou estar num disco não ligado. Escolha de novo o ficheiro para ' +
      'editar o excerto; os tempos são mantidos.',
    editFileChoose: 'Escolher de novo o ficheiro',
    tuningTitle: 'Definições da voz',
    tuningReset: 'Repor',
    tuningNatural: 'ritmo natural',
    editExcerpt: 'Editar o trecho',
    editExcerptUnavailableTitle: 'Não é possível editar o trecho',
    editExcerptUnavailable: (model) =>
      `Esta voz fala com ${model}, que não está instalado. Instale-o em ` +
      '“Nova voz” e depois edite o trecho.',
    loadError: 'Não foi possível carregar as vozes.',
  },

  voiceName: {
    label: 'Nome',
    hint: 'Até 80 caracteres.',
    required: 'Dê um nome à voz.',
    defaultName: (n) => `Voz ${n}`,
  },

  newVoice: {
    cancel: 'Cancelar',
    discardTitle: 'Descartar esta nova voz?',
    discardBody: 'A gravação que você fez será perdida.',
    discardBodyVideo: 'A seleção que você importou será perdida.',
    discardConfirm: 'Descartar',
    keepGoing: 'Continuar',
    stepOf: (n, total) => `Nova voz · passo ${n} de ${total}`,

    detailsTitle: 'Dê um nome à voz e escolha o idioma e o modelo',
    detailsLead:
      'O nome é só para você encontrar a voz depois. Você pode mudá-lo a ' +
      'qualquer momento.',
    languageLabel: 'Que idioma esta voz fala?',
    languageHint:
      'Define o texto a ler e o idioma usado no reconhecimento de voz.',
    languageChangeWarning:
      'Mudar o idioma descarta a gravação que você fez.',

    modelCurrent: 'Modelo atual',
    modelNoClone: 'Não clona: oferece apenas vozes prontas',
    modelNeedsToken: 'Clonar precisa de um token Hugging Face',
    modelNeedsTerms: 'O Hugging Face recusou o token para os ficheiros de clonagem: aceite as condições na página do modelo',
    modelEnterToken: 'Introduzir o token',
    modelInstallCloning: (s: string) => `Instalar a clonagem (${s})`,
    modelLabel: 'Qual modelo deve criar a voz?',
    modelHint:
      'Cada modelo marcado cria sua própria voz a partir da mesma gravação. Uma voz fica ligada ao seu modelo: não será possível passá-la para outro depois.',
    modelPickOne: 'Marque pelo menos um modelo.',
    modelDescriptions: {
      omnivoice: 'Precisa do texto da gravação, lido ou verificado por você.',
      'zonos3-mini': 'Não precisa de transcrição: a gravação basta.',
    },
    modelNonCommercial: 'Apenas para uso não comercial',
    modelNotInstalled: 'Não instalado',
    modelDownload: (size) => `Fazer download (${size})`,
    modelDownloading: (model) => `Fazendo o download do ${model}`,
    modelPreparing: 'Preparando o download…',
    modelCancelling: 'Cancelando…',
    modelDownloadError: 'O download falhou.',
    modelLanguageUnsupported: (language) =>
      `Não fala ${language.toLocaleLowerCase('pt')}.`,
    modelNoneUsable:
      'Nenhum modelo instalado fala este idioma. Faça o download de um acima ' +
      'para continuar.',

    recordTitle: 'Grave a voz',
    modeLabel: 'Como você quer gravar?',
    modeScript: 'Ler o texto sugerido',
    modeScriptHint: 'Um texto curto escrito para revelar o seu sotaque.',
    modeFree: 'Falar livremente',
    modeFreeHint: 'Diga o que quiser; o reconhecimento de voz transcreve.',
    modeFreeHintNoText: 'Diga o que quiser, como costuma falar.',
    modeVideo: 'De um link de vídeo ou áudio',
    modeVideoHint: 'Escolha um momento em que a pessoa fala. Não precisa de microfone.',
    modeFile: 'A partir de um ficheiro de áudio',
    modeFileHint: 'Uma gravação, uma mensagem de voz ou um vídeo neste computador.',
    modeDesigned: 'Escolher uma voz pronta',
    modeDesignedHint: 'Uma voz sintética, sem gravação: não imita ninguém.',
    modeDesignedOff: 'Requer o OmniVoice, que não está instalado.',
    linkWayTitle: 'O que fazer com este link?',
    linkWayIsolate: 'Isolar as vozes e escolher uma',
    linkWayIsolateHint: 'O assistente separa as vozes (música, várias pessoas) e depois você escolhe a que quer clonar.',
    linkWayRange: 'Escolher um trecho (início e fim)',
    linkWayRangeHint: 'Você indica o momento em que a pessoa fala sozinha, de 3 a 20 segundos.',
    isolateError: 'Não foi possível iniciar o isolamento de uma voz.',
    galleryTitle: 'Escolha uma voz pronta',
    galleryLead:
      'Vozes descritas ao OmniVoice em vez de gravadas. Ouça algumas e depois adicione a que preferir.',
    gallerySynthetic:
      'Estas vozes são sintéticas: não imitam ninguém, por isso não há consentimento a dar.',
    galleryLicence: 'Os pesos do OmniVoice têm licença CC-BY-NC: apenas uso não comercial.',
    galleryUnchecked: (language) =>
      `O OmniVoice aprendeu a descrever vozes em inglês e em chinês. Em ${language.toLowerCase()}, estas vozes não foram verificadas e podem soar instáveis: ouça antes de adicionar uma.`,
    galleryOmnivoiceOnly: (model) =>
      `As vozes prontas são vozes do OmniVoice: ${model}, escolhido antes, não é usado para esta.`,
    galleryNeedsOmnivoice:
      'As vozes prontas precisam do OmniVoice, que não está instalado. Instale-o em Modelos.',
    galleryListen: 'Ouvir',
    galleryPreparing: 'A preparar…',
    galleryFirstTime: 'A primeira audição de cada voz demora cerca de dez segundos.',
    gallerySynthTag: 'Sintética',
    galleryPickFirst: 'Ouça uma voz para a escolher.',
    galleryAdd: 'Adicionar às minhas vozes',
    galleryAdding: 'A adicionar a voz…',
    designLabel: (s) =>
      [
        s.gender === 'female' ? 'Mulher' : 'Homem',
        s.age &&
          {
            child: 'criança',
            teenager: 'adolescente',
            'young-adult': s.gender === 'female' ? 'jovem adulta' : 'jovem adulto',
            'middle-aged': 'de meia-idade',
            elderly: s.gender === 'female' ? 'idosa' : 'idoso',
          }[s.age],
        s.pitch &&
          {'very-low': 'voz muito grave', low: 'voz grave', moderate: 'voz média', high: 'voz aguda', 'very-high': 'voz muito aguda'}[s.pitch],
      ]
        .filter(Boolean)
        .join(' · '),
    modeChangeTitle: 'Mudar o modo de gravação?',
    modeChangeBody: 'A gravação que você fez será descartada.',
    modeChangeConfirm: 'Descartar e mudar',
    scriptLead:
      'Procure um lugar silencioso e leia no seu ritmo habitual, como fala ' +
      'normalmente. Diga os números do seu jeito. Leia o texto inteiro: a ' +
      'voz é feita com mais ou menos os primeiros 10 segundos.',
    scriptLabel: 'Texto a ler',
    freeLead: (language) =>
      `Fale naturalmente em ${language.toLocaleLowerCase('pt')} por 10 a 15 ` +
      'segundos, num lugar silencioso, como se estivesse conversando com ' +
      'alguém conhecido.',
    freeIdeasTitle: 'Não sabe o que dizer? Por exemplo:',
    freeIdeas: [
      'descreva o cômodo onde você está ou a vista da sua janela;',
      'conte como foi o seu último fim de semana.',
    ],
    consent:
      'Esta é a minha própria voz, ou tenho autorização da pessoa que fala ' +
      'para clonar esta voz.',
    consentNeeded: 'Marque a caixa acima para começar a gravar.',
    record: 'Começar a gravar',
    stop: 'Parar',
    starting: 'Iniciando…',
    recordAgain: 'Gravar de novo',
    listen: 'Ouvir',
    stopListening: 'Parar',
    elapsed: (elapsed, max) => `${elapsed} / ${max}`,
    recordingStatus: 'Gravando',
    takeLength: (d) => `Gravação: ${d}`,
    trimmed: 'Os silêncios do início e do fim foram removidos.',
    cutNote: (kept) =>
      `Só os primeiros ${kept} são usados para a voz: é o suficiente, e a ` +
      'geração continua rápida.',
    takeGood: 'Parece utilizável. Ouça a gravação e depois continue.',
    warnShort: (duration) =>
      `Esta gravação dura apenas ${duration}. Com 8 segundos de fala ou ` +
      'mais, a voz fica muito mais parecida.',
    tooShort:
      'Curta demais para clonar: são necessários pelo menos 3 segundos de fala. Grave de novo.',
    warnCapped:
      'A gravação parou no limite de 30 segundos, por isso o final pode ter ' +
      'ficado cortado. Tente ser um pouco mais breve.',
    warnQuiet:
      'O nível estava muito baixo. Aproxime-se do microfone ou aumente o ' +
      'volume de entrada e grave de novo.',
    warnClipped:
      'O nível chegou ao máximo e o som distorceu. Afaste-se um pouco ou ' +
      'baixe o volume de entrada e grave de novo.',
    createVoice: 'Criar a voz',

    videoTitle: 'Pegue a voz de um vídeo',
    videoLead: 'Cole o link de uma página de vídeo ou áudio (YouTube ou outro site), encontre um momento em que a pessoa fala sozinha e selecione-o.',
    linkLabel: 'Link de vídeo ou áudio',
    linkPaste: 'Colar',
    linkPlaceholder: 'https://…',
    linkHint: 'Um link do YouTube ou o de uma página pública com vídeo ou áudio. Um tempo de início no link (t=) torna-se o início da seleção.',
    linkErrors: {
      empty: 'Cole o link de um vídeo ou áudio.',
      'not-https': 'O link deve começar com https://.',
      malformed: 'Isto não é um link válido.',
      local: 'Este link leva a este computador ou à rede local.',
      'no-video':
        'Este link não leva a um único vídeo. Abra o vídeo e copie o link ' +
        'dele.',
      'bad-id': 'O identificador do vídeo neste link não é válido. Copie o link de novo.',
    },
    noPlayerForLink: 'Sem pré-visualização para este site: assista ou ouça no navegador para encontrar o momento e digite abaixo o início e o fim.',
    playerTitle: 'Player de vídeo do YouTube',
    playerLoading: 'Carregando o player…',
    previewUnavailable: 'A prévia não está disponível para este vídeo',
    previewReasons: {
      offline:
        'Parece que você está sem conexão. Conecte-se à internet para ' +
        'assistir e importar o vídeo.',
      embed:
        'O YouTube não reproduz este vídeo dentro do Clone Studio: talvez o ' +
        'dono não permita, ou ele seja privado ou tenha sido removido. ' +
        'Assista no navegador para encontrar o momento e depois digite o ' +
        'início e o fim abaixo.',
      'not-found':
        'O YouTube diz que este vídeo não está disponível: ele pode ser ' +
        'privado, ter sido removido ou ter restrições. Verifique o link.',
      timeout:
        'O player do YouTube não carregou. Assista ao vídeo no navegador ' +
        'para encontrar o momento e depois digite o início e o fim abaixo.',
      failed:
        'Não foi possível carregar o player do YouTube. Assista ao vídeo ' +
        'no navegador para encontrar o momento e depois digite o início e ' +
        'o fim abaixo.',
    },
    playerErrorCode: (code) => `Erro do YouTube ${code}`,
    openInBrowser: 'Abrir no navegador',
    openFailed: 'Não foi possível abrir o navegador. Copie este link:',
    reloadPlayer: 'Recarregar o player',
    rangeTitle: 'Seleção',
    rangeWhy:
      'Uns dez segundos de uma só pessoa falando com clareza, sem música ' +
      'nem outras vozes, bastam para o clone; o que passar disso é cortado.',
    rangeStart: 'Início',
    rangeEnd: 'Fim',
    setStartHere: 'Marcar o início aqui',
    setEndHere: 'Marcar o fim aqui',
    nudgeBack: (field, amount) => `${field}: ${amount} antes`,
    nudgeForward: (field, amount) => `${field}: ${amount} depois`,
    timeInvalid: 'Digite um tempo como 1:05,3.',
    playerAt: (time) => `Player em ${time}`,
    selectionLength: (length) => `Seleção: ${length}`,
    preview: 'Reproduzir a seleção',
    stopPreview: 'Parar',
    rangeErrors: {
      endBeforeStart: 'O fim deve vir depois do início.',
      tooShort: (min) => `Curta demais: selecione pelo menos ${min}.`,
      tooLong: (max) => `Longa demais: selecione no máximo ${max}.`,
      pastEnd: (length) => `O fim fica depois do fim do vídeo (${length}).`,
    },
    consentVideo:
      'Esta é a minha própria voz, ou a pessoa que fala neste vídeo me deu ' +
      'permissão para clonar a voz dela.',
    consentVideoRule: 'Não é permitido clonar a voz de alguém sem a permissão da pessoa.',
    consentNeededVideo: 'Marque a caixa acima para usar a seleção.',
    useSelection: 'Usar esta seleção',
    backToTake: 'Manter a seleção atual',
    importStages: {
      preparing: 'Preparando',
      downloading: 'Baixando o áudio',
      extracting: 'Extraindo a seleção',
    },
    importBytes: (done, total) => `${done} de ${total}`,
    importCancel: 'Cancelar',
    importCancelling: 'Cancelando…',
    importError: 'Não foi possível importar o áudio.',
    videoTakeFrom: (start, end) => `Do vídeo, de ${start} a ${end}`,
    videoTakeWarning:
      'Música, ruído ou várias vozes na seleção resultam num clone ruim, e ' +
      'o Clone Studio não consegue detectá-los. Ouça: se escutar algo além ' +
      'de uma só pessoa falando, escolha outro momento.',
    videoTooShort:
      'Curta demais para clonar: são necessários pelo menos 3 segundos de ' +
      'fala. Escolha um momento mais longo.',
    chooseAnotherMoment: 'Escolher outro momento',
    fileTitle: 'Tirar a voz de um ficheiro',
    fileLead:
      'Escolha uma gravação em que a pessoa fale sozinha: uma mensagem de voz, ' +
      'uma entrevista, um vídeo. Depois selecione de 3 a 20 segundos. O ' +
      'ficheiro fica onde está; o Clone Studio apenas o lê.',
    pickFile: 'Escolher um ficheiro…',
    pickAnotherFile: 'Escolher outro ficheiro',
    dropHint: 'ou largue-o aqui',
    dropActive: 'Largue o ficheiro para o usar',
    dropOne: 'Largue um ficheiro de cada vez.',
    fileDialogTitle: 'Escolher um ficheiro de áudio ou vídeo',
    fileFilter: 'Ficheiros de áudio e vídeo',
    fileFormats:
      'MP3, M4A, WAV, FLAC, OGG, Opus (WhatsApp, Telegram), AIFF, CAF e o som ' +
      'de vídeos MP4, MOV, MKV e WebM.',
    fileReading: 'A ler o ficheiro…',
    fileError: 'Este ficheiro não pode ser usado.',
    fileFacts: (duration, rate, channels, codec) => `${duration} · ${codec} · ${rate} · ${channels}`,
    fileRate: (khz) => `${khz} kHz`,
    fileChannels: (n) => (n === 1 ? 'mono' : n === 2 ? 'estéreo' : `${n} canais`),
    fileIsVideo: 'Um vídeo: só o som é usado.',
    fileTooShort:
      'Este ficheiro é demasiado curto para clonar: são precisos pelo menos ' +
      '3 segundos de fala. Escolha uma gravação mais longa.',
    fileChangedSince:
      'Este ficheiro mudou desde que a voz foi criada: os tempos abaixo podem ' +
      'já não corresponder às mesmas palavras. Ouça antes de os usar.',
    fileTakeFrom: (name, start, end) => `De «${name}», de ${start} a ${end}`,
    listenSelection: 'Ouvir a seleção',
    stopListenSelection: 'Parar',
    rangeWhyFile:
      'Dez segundos de uma só pessoa a falar com clareza bastam ao clone; o ' +
      'que for além disso é cortado.',
    pastEndFile: (length) => `O fim fica depois do fim do ficheiro (${length}).`,
    consentFile:
      'Esta é a minha voz, ou a pessoa que fala nesta gravação deu-me ' +
      'autorização para clonar a sua voz.',
    chooseAnotherRange: 'Escolher outra seleção',
    fileTakeWarning:
      'Música, ruído ou várias vozes na seleção dão um mau clone. Ouça-a: se ' +
      'ouvir algo além de uma só pessoa a falar, escolha outra seleção ou ' +
      'limpe o áudio.',

    cleanLabel: 'Limpar o áudio: retirar a música de fundo e o ruído',
    cleanHint:
      'Vai ouvir as duas versões e escolher. A limpeza pode tornar uma voz ' +
      'fina ou metálica.',
    cleanUnavailable: 'Ainda não há nenhum modelo de limpeza instalado.',
    cleanLabelNoise: 'Limpar o áudio: reduzir o ruído de fundo',
    cleanHintNoise:
      'Reduz os ruídos contínuos (sopro, zumbido, sala, trânsito) e a música ' +
      'que fica baixa debaixo da voz; não retira uma música forte nem uma ' +
      'segunda voz. Vai ouvir as duas versões e escolher. A limpeza pode ' +
      'tornar uma voz fina ou metálica.',
    cleanNeedsDownload: (name: string, size: string) =>
      `Ao marcar esta opção, ${name} é transferido uma vez (${size}). Reduz o ` +
      'ruído de fundo, não uma música forte nem uma segunda voz.',
    cleaning: 'A limpar o áudio…',
    cleanError: 'Não foi possível limpar o áudio.',
    cleanKeptOriginal: 'O áudio original é mantido.',
    cleanTake: 'Limpar esta gravação',
    choiceTitle: 'Que versão deve ser clonada?',
    choiceLead:
      'Ouça as duas. Fique com a limpa se a voz ainda soar como a pessoa; com ' +
      'a original se a limpeza a estragou.',
    versionCleaned: 'Limpa',
    versionCleanedDetail: (by, secs) => `· ${by}, em ${secs}`,
    versionOriginal: 'Original',
    versionOriginalDetail: '· tal como importada',

    transcriptTitle: 'Confira o que você disse',
    transcribing: 'Reconhecendo o que você disse…',
    transcribingFirst:
      'Na primeira vez, carregar o modelo de reconhecimento de voz leva ' +
      'cerca de dez segundos.',
    transcribeError: 'O reconhecimento de voz falhou.',
    transcriptLabel: 'O que você disse',
    transcriptHint:
      'O clone fica melhor quando este texto corresponde palavra por palavra ' +
      'ao que você disse. Corrija se for preciso.',
    nothingRecognised: 'Nada foi reconhecido nesta gravação.',
    nothingRecognisedHint:
      'Grave de novo um pouco mais perto do microfone, ou digite você mesmo ' +
      'o que disse.',
    typeItMyself: 'Digitar eu mesmo',
    transcriptRequired: 'Digite o que você disse para continuar.',

    transcriptTitleVideo: 'Confira o que é dito',
    transcribingVideo: 'Reconhecendo o que é dito…',
    transcriptLabelVideo: 'O que é dito na seleção',
    transcriptHintVideo:
      'O clone fica melhor quando este texto corresponde palavra por ' +
      'palavra à seleção, incluindo palavras cortadas no início ou no fim. ' +
      'Corrija se precisar.',
    transcriptCutHint:
      'Só a parte usada para a voz foi transcrita: não acrescente o que vem ' +
      'depois.',
    nothingRecognisedHintVideo:
      'Escolha outro momento em que a pessoa fale com clareza, ou digite ' +
      'você mesmo o que é dito.',
    transcriptRequiredVideo: 'Digite o que é dito para continuar.',
    listenReference: 'Ouvir',
    stopReference: 'Parar',
    listenShortcutMac: '⌥P',
    listenShortcutOther: 'Alt+P',
    listenReferenceHint: (shortcut) =>
      `Reproduz o áudio transcrito, o que será clonado (${shortcut}, também enquanto escreve).`,
    referenceLength: (d) => `Áudio: ${d}`,

    cloningTitle: 'Criando a voz',
    keepOriginal: 'Guardar a gravação original',
    keepOriginalOn: 'Guardada com a voz, só neste computador: poderá ser refeita mais tarde com outros modelos. Se a desmarcar, a gravação é apagada depois de criadas as vozes.',
    keepOriginalOff: 'A gravação é apagada depois de criadas as vozes: não poderão ser refeitas com outros modelos.',
    madeTitle: 'Vozes criadas',
    madeContinue: 'Continuar',
    cloningLead: (model) =>
      `O ${model} está aprendendo a voz neste computador. Na primeira vez, ` +
      'carregar o modelo pode demorar um ou dois minutos.',
    cloningElapsed: (t) => `Tempo decorrido: ${t}`,
    doneTitle: (name) => `“${name}” está pronta`,
    doneLead:
      'Dite ou escreva o que quiser e o Clone Studio vai dizê-lo com esta voz.',
    generateNow: 'Gerar com esta voz',
    backToVoices: 'Voltar às vozes',
    optionsSummary: (model: string, language: string) => `${model} · ${language}`,
    optionsToggle: 'Modelo e opções',
    noisyDetected: (snr: string) => `Ruído de fundo detetado (SNR ${snr} dB). Recomenda-se limpar antes de clonar.`,
    noisyCleanNow: 'Remover ruído de fundo',
    testPlaying: 'A reproduzir frase de teste…',
    testAgain: 'Ouvir teste novamente',
    testStop: 'Parar teste',
    rangeTrackLabel: 'Linha temporal de seleção de áudio',
    editStepOf: (n, total) => `Editar o trecho · passo ${n} de ${total}`,
    editTitle: (name) => `Mudar o trecho de “${name}”`,
    editIntro: (name, model) =>
      `Mude o link ou os tempos e use a seleção. ${model} clona de novo ` +
      `“${name}” a partir do novo trecho; o nome, o idioma e o modelo não ` +
      'mudam e, até isso dar certo, a voz fica como está.',
    editIntroFile: (name, model) =>
      `Altere os tempos, ou escolha de novo o ficheiro, e use a seleção. ` +
      `O ${model} volta a clonar «${name}» a partir do novo excerto; o nome, a ` +
      'língua e o modelo não mudam, e até isso resultar a voz fica como está.',
    editModelMissing: (model) =>
      `${model} não está instalado, por isso esta voz não pode ser clonada ` +
      'de novo. Instale-o primeiro em “Nova voz”.',
    updateVoice: 'Atualizar a voz',
    recloningTitle: 'Atualizando a voz',
    recloningLead: (model) =>
      `${model} está aprendendo a voz de novo a partir do novo trecho. Até ` +
      'isso dar certo, a voz fica como estava.',
    editDoneTitle: (name) => `“${name}” foi atualizada`,
    editDoneLead:
      'A partir de agora ela fala como no novo trecho. Os áudios já gerados ' +
      'não mudam.',
    editDiscardTitle: 'Parar de editar o trecho?',
    editDiscardBody:
      'A voz fica como estava. A seleção importada será perdida.',
    retry: 'Tentar novamente',
  },

  generate: {
    generatedIn: (secs) => `gerado em ${secs} s`,
    title: 'Gerar',
    voiceLabel: 'Voz',
    voiceOption: (name, language, model) => `${name} · ${language} · ${model}`,
    noVoiceTitle: 'Primeiro crie uma voz',
    noVoiceBody:
      'Para gerar áudio, você precisa de uma voz clonada. Basta uma ' +
      'gravação de uns dez segundos.',
    noVoiceAction: 'Ir para Vozes',
    modelMissing: (model) =>
      `Esta voz precisa do ${model}, que não está instalado. Escolha outra ` +
      `voz, ou faça o download do ${model} ao criar uma nova voz.`,
    textLabel: 'O que a voz deve dizer?',
    textPlaceholder: 'Escreva aqui, ou clique no microfone e fale.',
    dictate: 'Ditar',
    dictateHint:
      'Clique para começar e de novo para parar. ' +
      'Ou mantenha pressionado enquanto fala.',
    dictateStop: 'Parar o ditado',
    clearText: 'Apagar o texto',
    undoClear: 'Recuperar o texto anterior',
    dictating: (t) => `Ouvindo… ${t}`,
    transcribing: 'Transcrevendo…',
    nothingHeard:
      'Não se ouviu nada. Verifique o microfone nas configurações de áudio.',
    generate: 'Gerar',
    generateShortcut: '⌘/Ctrl + Enter',
    generateShortcutOther: 'Ctrl + Enter',
    generating: 'Gerando…',
    emptyText: 'Primeiro escreva ou dite um texto.',
    play: 'Reproduzir',
    stop: 'Parar',
    export: 'Exportar WAV',
    exported: (path) => `Salvo em ${path}`,
    generatedTitle: 'Áudios gerados',
    generatedEmpty: 'Cada áudio gerado é adicionado aqui.',
    reuse: 'Reutilizar este texto',
    delete: 'Apagar',
    exportDialogTitle: 'Exportar áudio',
    exportFilter: 'Áudio WAV',
  },

  models: {
    title: 'Modelos',
    lead:
      'Escolha os modelos que o Clone Studio usa e experimente-os com a sua ' +
      'própria voz para encontrar o equilíbrio entre fidelidade e rapidez que ' +
      'lhe convém.',

    sttTitle: 'Reconhecimento de voz',
    sttLead:
      'Transcreve os seus ditados e as gravações em que fala livremente. Só um ' +
      'modelo está ativo de cada vez.',
    installedTitle: 'Instalados',
    variant: 'Variante',
    availableTitle: (n) => `Disponíveis para instalar (${n})`,
    inUse: 'Ativo',
    use: 'Usar',
    remove: 'Remover',
    removeTitle: (name) => `Remover ${name}?`,
    removeBody: (size) =>
      `O ficheiro (${size}) é apagado deste computador. Pode voltar a ` +
      'instalá-lo a qualquer momento.',
    removeActiveReason: 'Ativo: escolha outro modelo antes de remover este.',
    removeOnlyReason: 'Único modelo instalado: o reconhecimento de voz precisa de um.',
    sizeClass: (size) => `tamanho ${size}`,
    fullPrecision: 'precisão total',
    multilingual: 'multilíngue',
    languagesOnly: (languages) => `só ${languages.toLocaleLowerCase('pt')}`,
    license: (id) => `licença ${id}`,
    languagesCount: (n) => `${n} idiomas`,
    detectsLanguage:
      'detecta o idioma sozinho; um clipe muito curto pode sair em outro idioma',
    listError: 'Não foi possível carregar os modelos de reconhecimento de voz.',
    actionError: 'Não foi possível fazer a alteração.',
    timing: (secs, model, load) =>
      load === null
        ? `Transcrito em ${secs} por ${model}`
        : `Transcrito em ${secs} por ${model}, depois de o carregar em ${load}`,

    ttsTitle: 'Modelos de voz (síntese)',
    ttsLead:
      'Clonam uma voz e falam com ela. Uma voz mantém o modelo com que foi ' +
      'criada; o predefinido só decide o que “Nova voz” propõe.',
    defaultLabel: 'Predefinido para novas vozes',
    installed: 'Instalado',
    commercialUse: 'Uso comercial permitido',
    clonesTag: 'Clona uma voz',
    otherLanguages: (n: number) => 'Outras línguas (' + n + ')',
    licenceUnknown: 'licença não indicada',
    languagesInstalled: (list: string) => 'Línguas instaladas: ' + list,
    addLanguage: 'Adicionar uma língua…',
    addLanguageInstall: 'Instalar',
    installedWithoutCloning: 'Instalado sem a clonagem',
    installedWithoutCloningToken: 'Instalado sem a clonagem: clonar precisa de um token Hugging Face',
    installedWithoutCloningTerms: 'Instalado sem a clonagem: o Hugging Face recusou o token (aceite as condições na página do modelo)',
    gatePage: 'Página do modelo',
    candidatesTitle: 'Modelo de voz',
    candidatesHelp: 'O ZONOS3-Mini é a escolha predefinida. O Pocket TTS é mais leve; a clonagem de voz precisa de um token gratuito do Hugging Face (as vozes prontas não).',
    perLanguage: (size: string) => '' + size + ' para a sua língua',
    needsTokenToClone: 'clonagem: token do Hugging Face',
    presetsTag: (n: number) => `${n} vozes prontas`,
    noCloneTag: 'Não clona',
    designsTag: 'Cria vozes a partir de uma descrição',
    designStatedTag: 'Criação de voz: anunciada pelo desenvolvedor, não testada, não está na app',
    userEntryTag: 'Sua ficha',
    userEntriesInvalidTitle: 'Fichas do catálogo não usadas',
    userEntriesInvalidLead: 'Fichas da sua pasta de catálogo que o app não pôde aceitar, com o motivo. Corrija ou remova a pasta e reinicie o app.',
    userEntryInvalidTag: 'Não usada',
    installedIn: (path: string) => `Instalado em ${path}`,
    envIn: (path: string) => `Ambiente Python: ${path}`,
    reveal: 'Mostrar na pasta',
    removeModelTitle: (name: string) => `Remover ${name}?`,
    removeModelBody: (size: string, voices: number) =>
      `Os arquivos e o próprio ambiente Python (${size}) são apagados deste ` +
      'computador.' +
      (voices > 0
        ? ` ${voices} das suas vozes o usam: elas ficam, mas não poderão falar até que ele seja reinstalado.`
        : ''),
    removeAssistantReason: 'O assistente fala com uma das vozes dele: escolha antes outra voz para o assistente.',
    presetsTitle: 'Vozes prontas',
    listen: 'Ouvir',
    addVoice: 'Adicionar às minhas vozes',
    added: 'Adicionada',
    removalBanner: (name: string) => `O assistente pede para remover ${name}`,
    keepIt: 'Mantê-lo',
    entryBanner: (name: string) => `O assistente propõe uma ficha de catálogo: ${name}`,
    entryTitle: (name: string) => `Adicionar ${name} ao catálogo de modelos?`,
    entryUnverified: 'Criada pelo assistente, não verificada pelo Clone Studio.',
    entryFacts: (adapter: string, sources: string, licence: string, code: string, size: string, languages: string) =>
      `Um modelo de voz executado pelo adaptador ${adapter} do Clone Studio. Origem: ${sources}. Licença dos pesos (lida na ficha do modelo): ${licence}; código: ${code}. Download: ${size}. Idiomas: ${languages}.`,
    entryClaimed: (claimed: string) => `O assistente indicou a licença ${claimed}; a ficha do modelo diz outra coisa.`,
    entryNonCommercial: 'Esta licença não permite uso comercial.',
    entryAfter: 'Nada é transferido agora: depois de adicionada, a instalação é oferecida.',
    entryAdd: 'Adicionar ao catálogo',
    entryRefuse: 'Recusar',
    entryReadCard: 'Ler a ficha do modelo',
    defaultError: 'Não foi possível guardar o modelo predefinido.',

    cleanTitle: 'Limpeza do áudio',
    cleanLead:
      '«Limpar o áudio», em Nova voz, aplica estes modelos a uma referência ' +
      'antes de a clonar; ouve as duas versões e escolhe.',
    cleanNone: 'Não há nenhum modelo de limpeza disponível nesta versão.',
    cleanerDenoiser:
      'Redutor de ruído da fala: reduz os ruídos contínuos e a música baixa ' +
      'debaixo da voz; não uma música forte nem uma segunda voz',
    cleanerSeparator: 'Separador de voz: retira a música de fundo',
    cleanRemoveBody: (size: string) =>
      `O seu modelo (${size}) é apagado deste computador. «Limpar o áudio» ` +
      'vai propor transferi-lo de novo.',

    detectorTitle: 'Deteção de fala',

    detectorLead:

      'A escuta mãos-livres usa-o para saber quando alguém fala. É transferido na primeira vez que a escuta mãos-livres é ativada e funciona neste computador.',

    speakerTitle: 'Reconhecimento da voz',
    speakerLead:
      'O filtro «apenas a voz do proprietário» precisa deste modelo para ' +
      'reconhecer a sua voz, para que o assistente só ouça você. Funciona ' +
      'neste computador.',
    speakerPrintWaiting:
      'A sua impressão vocal será calculada assim que o modelo for instalado.',
    speakerRemoveBody: (size: string) =>
      `O modelo (${size}) é apagado deste computador. O filtro «apenas a voz ` +
      'do proprietário» não reconhecerá a sua voz até ser instalado de novo.',

    isolationTitle: 'Separação de vozes',
    isolationLead:
      'Isolar uma voz de um vídeo usa estes modelos, neste computador. O ' +
      'separador é necessário; o diarizador é opcional e só ajuda quando ' +
      'várias pessoas falam ao mesmo tempo.',
    isolationSeparator: 'Separador, necessário para isolar uma voz',
    isolationDiarizer: 'Diarizador, opcional: fala sobreposta',
    isolationWithEnv: (size: string) => `${size} com o seu ambiente Python`,
    isolationRemoveBody: (size: string) =>
      `Os seus ficheiros (${size}) são apagados deste computador. Isolar uma ` +
      'voz de um vídeo voltará a precisar dele.',

    llmTitle: 'Modelos de linguagem (assistente)',
    llmLead:
      'A inteligência do assistente quando ele roda neste computador. Eles são ' +
      'instalados e escolhidos nas configurações do assistente.',
    llmInstalled: (list) => `Instalados: ${list}.`,
    llmInUse: (name) => `${name} (em uso)`,
    llmNone: 'Nenhum instalado.',
    llmManage: 'Abrir as configurações do assistente',

    /** The tip at the top of the screen, and the brains of the Brain category. */
    askAssistant: 'Se o assistente estiver configurado, pode pedir-lhe que mostre os modelos.',
    brainsTitle: 'Modelos de inteligência do assistente',
    brainsLead: 'O modelo que responde. Só um é usado de cada vez.',
    brainsNone: 'Nenhum está configurado ainda.',
    brainState: {
      'in-use': 'Em uso',
      ready: 'Pronto',
    },
    /** The cards of the assistant's providers (the stage's list of brains, same texts). */
    brainCards: {
      groupReady: 'Prontos a usar',
      groupToSetUp: 'Por configurar',
      onThisComputer: 'Neste computador',
      withApiKey: 'Com uma chave de API',
      accessSubscription: (account: string) => `Com a assinatura ${account}`,
      accessThisComputer: 'Modelo local, nada é enviado',
      accessEndpoint: 'Um serviço compatível, no seu endereço',
      modelsCount: (n: number) => plural('pt', n, {one: `1 modelo`, other: `${n} modelos`}),
      modelsNotKnownYet: 'os seus modelos são listados depois de configurado',
      state: {
        needs_key: 'Chave por adicionar',
        needs_endpoint: 'Endereço por indicar',
        not_signed_in: 'Início de sessão necessário',
        cli_missing: 'Programa por instalar',
        runtime_missing: 'Motor por instalar',
        model_not_installed: 'Modelo por instalar',
      },
      showOlder: (count: number) => `Mostrar modelos mais antigos (${count})`,
      model: 'Modelo',
      variant: 'Variante',
      effort: 'Esforço de raciocínio',
      effortAt: (level: string) => `esforço: ${level}`,
      recommended: 'Recomendado para conversar',
      defaultModel: 'O modelo predefinido do programa',
    },
  },

  assistant: {
    title: 'Assistente',
    lead:
      'Programas deste computador, como um agente de IA, podem usar suas ' +
      'vozes: falar um texto, transcrever áudio, ver o que está instalado. ' +
      'Nada é acessível pela rede, e uma voz nunca é clonada sem a sua ' +
      'aprovação aqui.',

    connectionTitle: 'Acesso para agentes',
    connectionLead:
      'Um servidor local ao qual agentes de IA se conectam por MCP, o Model ' +
      'Context Protocol. Só os programas deste computador que têm o token de ' +
      'acesso podem usá-lo.',
    switchLabel: 'Permitir os agentes deste computador',
    statusOff: 'Desativado. Nenhum programa pode usar o Clone Studio.',
    statusRunning: 'Em execução em',
    statusErrorTitle: 'O servidor não conseguiu iniciar',
    statusErrorHint: 'Escolha outra porta abaixo e aplique.',
    statusLoadError: 'Não foi possível ler o estado do servidor local.',
    actionError: 'Não foi possível fazer a alteração.',
    portLabel: 'Porta',
    portHint:
      'Entre 1024 e 65535. Depois de uma alteração, os agentes precisam ser ' +
      'configurados de novo.',
    portInvalid: 'Digite um número inteiro entre 1024 e 65535.',
    portApply: 'Aplicar',
    tokenLabel: 'Token de acesso',
    tokenHint: 'Uma senha para os agentes. Não a compartilhe.',
    tokenShow: 'Mostrar o token',
    tokenHide: 'Ocultar o token',
    tokenCopy: 'Copiar o token',
    regenerate: 'Novo token',
    regenerateTitle: 'Substituir o token de acesso?',
    regenerateBody:
      'Os agentes configurados com o token atual param de funcionar na hora, ' +
      'até você dar a eles a nova configuração.',
    regenerateConfirm: 'Substituir o token',
    configLabel: 'Configuração para um cliente MCP',
    configHint:
      'Cole-a nas configurações MCP do cliente, por exemplo um arquivo ' +
      '.mcp.json. Ela contém o token.',
    configCopy: 'Copiar a configuração',
    commandLabel: 'Ou com a linha de comando do Claude Code',
    commandCopy: 'Copiar o comando',
    copied: 'Copiado',
    copyFailed: 'Não foi possível copiar para a área de transferência.',

    toolsTitle: 'O que um agente pode fazer',
    tools: {
      list_voices: 'Ver suas vozes: nome, idioma, modelo.',
      list_models: 'Ver quais modelos estão instalados.',
      speak:
        'Falar um texto com uma das suas vozes. O áudio é adicionado a Gerar ' +
        'e tocado nos seus alto-falantes.',
      stop_speaking: 'Parar de falar, sem nunca parar os seus próprios sons.',
      transcribe_file: 'Escrever o que é dito em um arquivo de áudio deste computador.',
      listen: 'Gravar seu microfone por alguns segundos e escrever o que você diz.',
      request_voice_clone:
        'Pedir para clonar uma voz a partir de um arquivo de áudio. Só a ' +
        'pedido: você aprova ou recusa aqui.',
      get_clone_request: 'Verificar o que você respondeu ao pedido dele.',
    },
    onRequest: 'Você aprova',

    requestsTitle: 'Pedidos de clonagem',
    requestsLead:
      'Um pedido espera sua resposta por 10 minutos e depois expira. Os ' +
      'pedidos são esquecidos quando o Clone Studio fecha.',
    requestsEmpty: 'Nenhum agente pediu para clonar uma voz.',
    requestsLoadError: 'Não foi possível carregar os pedidos de clonagem.',
    requestMeta: (language, model, when) => `${language} · ${model} · ${when}`,
    review: 'Analisar',
    states: {
      pending: 'Aguardando você',
      cloning: 'Sendo criada',
      approved: 'Aprovado',
      rejected: 'Recusado',
      failed: 'Falhou',
      expired: 'Expirado',
    },
    expiresIn: (time) => `Expira em ${time}`,
    approvedVoice: (name) => `Voz “${name}” criada`,
    approvedVoiceGone: (id) => `Voz criada (id ${id}), apagada depois`,

    bannerPending: (name) => `Um agente pede para clonar uma voz: “${name}”`,
    bannerMore: (n) => (n === 1 ? 'e mais 1 pedido' : `e mais ${n} pedidos`),
    bannerCloning: (name) => `Criando a voz “${name}” para um agente…`,
    bannerDone: (name) => `A voz “${name}” está pronta`,
    bannerFailed: (name) => `Não foi possível criar a voz “${name}”`,
    bannerRecording: 'Termine a gravação para analisar o pedido.',
    deletionBanner: (n: number) =>
      n === 1 ? 'O assistente pede para apagar 1 voz.' : `O assistente pede para apagar ${n} vozes.`,
    deletionTitle: (n: number) => (n === 1 ? 'Apagar 1 voz?' : `Apagar ${n} vozes?`),
    deletionConfirm: (n: number) => (n === 1 ? 'Apagar a voz' : `Apagar ${n} vozes`),
    deletionKeep: 'Mantê-las',
    deletionBody:
      'O assistente pediu para apagar estas vozes. A voz dele nunca é ' +
      'apagada. Os áudios já gerados são mantidos. Não é possível desfazer.',
    deletionDone: (n: number) => (n === 1 ? '1 voz apagada.' : `${n} vozes apagadas.`),
    deletionKept: (name: string) => `«${name}» foi mantida: é a voz do assistente.`,
    deletionFailed: (list: string) => `Não apagadas: ${list}.`,
    installKindVoice: 'modelo de voz (síntese de voz)',
    installLanguages: (list: string) => 'Línguas: ' + list + '.',
    installPresetsOnly: 'Sem token do Hugging Face só são instaladas as vozes prontas; adicione um token nas Definições e instale de novo para clonar.',
    installCloningToo: 'Instalar também a clonagem (token necessário)',
    installPresetsOnlyConfirm: (s: string) => `Instalar apenas as vozes prontas (${s})`,
    installWithCloning: 'O seu token do Hugging Face é usado para os ficheiros de clonagem protegidos.',
    installRuntime: (runtime: string, size: string) => `Precisa do motor ${runtime} (${size}), instalado logo antes.`,
    installGatePage: 'Os ficheiros de clonagem estão protegidos: aceite as condições do autor com a sua conta Hugging Face na página do modelo (link acima).',
    installGateTerms: 'Condições do autor (em inglês):',
    installKindStt: 'modelo de transcrição',
    installPhases: {
      preparing: 'Preparação',
      downloading: 'Download dos arquivos',
      installing: 'Instalação das dependências',
      finishing: 'Finalização',
      cancelled: 'Instalação cancelada',
    },
    installRunning: (name: string) => `A instalar ${name}…`,
    installBanner: (name: string, size: string) => `O assistente pede para instalar ${name} (${size}).`,
    useBanner: (name: string) => `O assistente pede para usar ${name}.`,
    installDoneUsed: (name: string) => `${name} está instalado e em uso.`,
    installDone: (name: string) => `${name} está instalado.`,
    installTitle: (name: string) => `Instalar ${name}?`,
    useTitle: (name: string) => `Usar ${name}?`,
    installHide: 'Ocultar',
    installRefuse: 'Agora não',
    offerAfterInstall: 'Depois da instalação, podes escolher se queres utilizá-lo.',
    acceptDownload: (licence: string, size: string) => `Aceitar a licença ${licence} e transferir (${size})`,
    installConfirm: (size: string) => `Transferir (${size})`,
    useConfirm: 'Usá-lo',
    installBody: (kind: string, licence: string) => `Um ${kind}, licença ${licence}, transferido para este computador.`,
    installUseVoice: 'Depois passa a ser o modelo predefinido das novas vozes.',
    installUseStt: 'Depois passa a ser o modelo de transcrição em uso.',
    installFailed: (name: string, error: string) =>
      `Não foi possível instalar ${name}: ${error} A transferência retoma a partir do ecrã Modelos.`,
    show: 'Mostrar',
    dismiss: 'Fechar',
    expiredNotice: (name) =>
      `O pedido para clonar “${name}” expirou antes da sua resposta. O ` +
      'agente pode pedir de novo.',

    dialogTitle: 'Um agente pede para clonar uma voz',
    dialogCount: (n, total) => `Pedido ${n} de ${total}`,
    dialogWho:
      'O assistente do Clone Studio, ou um agente de IA deste computador ' +
      'conectado pelo acesso local, pede para clonar a voz desta gravação.',
    dialogWarning:
      'Pode ser a voz de outra pessoa. Ouça. Aprove somente se for a sua ' +
      'própria voz, ou se essa pessoa deu a você permissão para clonar a voz dela.',
    fieldName: 'Nome proposto',
    fieldLanguage: 'Idioma',
    fieldModel: 'Modelo',
    fieldFile: 'Arquivo de áudio',
    fieldDuration: 'Duração',
    fieldTranscript: 'O que é dito, segundo o agente',
    transcriptNone:
      'Nenhum texto informado: o reconhecimento de voz vai escrevê-lo se você aprovar.',
    transcriptNotNeeded: 'Nenhum texto informado; este modelo não precisa de um.',
    cutNote: 'Só cerca dos 10 primeiros segundos de fala são mantidos para a voz.',
    timeLeft: (time) => `Expira em ${time}`,
    listen: 'Ouvir',
    stopListening: 'Parar',
    listenDuringRecording: 'Não durante uma gravação.',
    modelNotInstalled: (model) =>
      `${model} não está instalado. Instale-o em Modelos e volte antes que o ` +
      'pedido expire.',
    consent:
      'Esta é a minha própria voz, ou a pessoa que fala nesta gravação me deu ' +
      'permissão para clonar a voz dela.',
    consentNeeded: 'Marque a caixa acima para aprovar.',
    approve: 'Aprovar e clonar',
    reject: 'Recusar',
    later: 'Decidir depois',
    otherCloning: 'Outra voz está sendo criada. Espere terminar.',
    cloningTitle: (name) => `Criando “${name}”`,
    doneTitle: (name) => `“${name}” está pronta`,
    doneBody:
      'A voz está em Vozes. O agente já pode falar com ela; ele descobre o id ' +
      'dela ao consultar o pedido.',
    failedTitle: 'Não foi possível criar a voz',
    failedBody: 'O pedido está encerrado. O agente pode pedir de novo.',
    openVoices: 'Abrir Vozes',
    next: 'Próximo pedido',
  },

  brain: {
    lead:
      'Escolha onde o assistente pensa. Ouvir e falar ficam sempre neste ' +
      'computador; só o pensamento pode ser feito por um serviço online.',
    loadError: 'Não foi possível ler as configurações do assistente.',
    setupNeedsStt: 'Escolha um cartão ou instale um modelo de transcrição para responder por voz.',
    resumeSetup: 'Continuar a configuração',
    setupTitle: 'Configurar o assistente',
    setupLead:
      'O assistente precisa de um modelo de linguagem para entender você e ' +
      'responder. Ele pode rodar neste computador, ou em um serviço online ' +
      'em que você tem uma conta.',
    setupInChat: 'Conclua a configuração na aba Conversa.',
    readyTitle: 'O assistente está pronto',
    readyBody: 'Você pode mudar essas escolhas depois em Configurações.',
    start: 'Começar a conversa',
    providerSection: 'Fornecedor de inteligência',
    sideLocal: 'Neste computador',
    sideLocalHint:
      'Privado: nada sai deste computador. Um download de 6 a 7 GB, e ' +
      '8 a 9 GB de memória enquanto ele pensa.',
    sideHosted: 'Um modelo online',
    sideHostedHint:
      "Claude, ChatGPT ou outro serviço, com a sua própria chave de API, ou pelo Claude Code ou Codex com a sua assinatura. Suas mensagens são enviadas a ele; o áudio nunca.",
    providerLabel: 'Serviço',
    providerNames: {
      local: 'Modelo local',
      anthropic: 'Claude (Anthropic)',
      openai: 'ChatGPT (OpenAI)',
      google: 'Gemini (Google)',
      custom: 'Endpoint personalizado',
      'claude-cli': "Claude Code (sua conta)",
      'codex-cli': "Codex (sua conta)",
      'agy-cli': "Antigravity (sua conta)",
      'opencode-cli': "opencode (os seus fornecedores)",
    },
    onThisComputer: 'neste computador',
    use: (name) => `Usar ${name}`,
    isActive: (name) => `${name} é a inteligência do assistente.`,
    activeButMissing: (reason) => `Em uso, mas não está pronto: ${reason}`,
    missing: {
      cli: "o programa precisa estar instalado e conectado (veja acima).",
      'runtime-unsupported': 'modelos locais não podem rodar neste computador.',
      'local-model': 'instale um modelo abaixo.',
      'base-url': 'digite o endereço do endpoint.',
      'api-key': 'digite uma chave de API.',
      model: 'escolha um modelo.',
    },

    unsupportedTitle: 'Modelos locais não estão disponíveis neste computador',
    unsupportedBody:
      'O Clone Studio ainda não tem um motor local para este sistema. ' +
      'Escolha um modelo online.',
    localMemory:
      'Um modelo local precisa de 8 a 9 GB de memória enquanto pensa, então ' +
      'não pode ficar na memória junto com o modelo de voz OmniVoice: um é ' +
      'descarregado enquanto o outro trabalha. Para manter as respostas ' +
      'rápidas, deixe o assistente falar com uma voz ZONOS3-Mini, que cabe ' +
      'junto com ele.',
    localSpeed:
      'A velocidade depende deste computador: a primeira resposta espera ' +
      'alguns segundos o modelo carregar, e ele é descarregado após 5 ' +
      'minutos sem uso.',
    recommended: 'Recomendado',
    inMemory: 'Na memória',
    modelDownloadSize: (size) => `Download de ${size}`,
    modelMemory: (size) => `${size} de memória`,
    modelContext: (tokens) => `${tokens} tokens de contexto`,
    otherDownload: 'Outro modelo está sendo baixado; espere terminar.',
    removeDuringDownload: 'Não enquanto um modelo está sendo baixado.',
    downloadTitle: (name) => `Baixar ${name}?`,
    downloadBody: (size, memory, runtime) =>
      `Serão baixados ${size}, mais o motor llama.cpp (${runtime}) na ` +
      `primeira vez. Enquanto pensa, o modelo usa ${memory} de ` +
      'memória. O download pode ser cancelado e retomado depois.',
    removeSelectedBody: (size) =>
      `O arquivo (${size}) é apagado deste computador. É o modelo em uso: ` +
      'o assistente não pode responder localmente até que outro seja ' +
      'instalado e escolhido.',
    runtimeInstalled: (build, size) =>
      `Motor llama.cpp ${build} instalado (${size}).`,
    runtimeMissing: (runtime) => `O motor llama.cpp (${runtime}) é baixado com o primeiro modelo.`,
    unload: 'Liberar a memória agora',
    thinking: 'Raciocínio',
    thinkingOff: 'Raciocínio desligado',
    thinkingOn: 'Raciocínio ligado',
    thinkingOffHint: 'Desligado: responde mais cedo (recomendado)',
    thinkingOnHint: 'Ligado: pensa antes de responder, mais lento',

    baseUrl: 'Endereço do endpoint',
    vision: 'O modelo lê imagens',
    visionHint:
      'Ative apenas se o modelo deste serviço aceitar imagens: as imagens coladas na vista do assistente são então enviadas a ele.',
    baseUrlHint:
      'A base de uma API compatível com OpenAI, por exemplo ' +
      'https://host/v1. https é obrigatório, exceto neste computador (localhost).',
    apiKey: 'Chave de API',
    apiKeyOptional: 'Chave de API (se o endpoint exigir uma)',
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
      'Guardada nas configurações deste computador e enviada só a este ' +
      'serviço. Ela nunca mais é mostrada por inteiro.',
    cliTitle: "Programa",
    cliHint:
      "O Clone Studio executa este programa com a sua própria conta (sua assinatura): nenhuma chave de API aqui. Ele usa os limites de uso da sua assinatura, não créditos de API.",
    cliFound: (path, version) =>
      `Encontrado: ${path}, versão ${version}.`,
    cliAccount: (account) => `Conectado (${account}).`,
    cliAccountUnknown: "Não foi possível verificar a conexão; a primeira resposta dirá.",
    cliInstallGuide: (program) => `Guia de instalação de ${program}`,
    cliNotFound: (program) =>
      `O comando ${program} não foi encontrado. Instale-o ou informe abaixo o caminho completo.`,
    cliTooOld: (found, minimum, update) =>
      `A versão ${found} é antiga demais: o Clone Studio precisa da ${minimum} ou mais recente. Execute ${update} em um terminal.`,
    cliUntested: (found, tested, install) =>
      `A versão ${found} não foi testada com o Clone Studio: só a ${tested} é aceite. Execute ${install} num terminal.`,
    cliSignedOut: (command) =>
      `Não conectado. Abra um terminal, execute ${command} e entre na conta; depois teste de novo.`,
    cliPath: "Caminho do programa (opcional)",
    cliPathPlaceholder: "Encontrado automaticamente",
    cliPathHint: "Só se estiver instalado em um lugar incomum: o caminho completo.",
    modelListCliAliases:
      "Os modelos do Claude Code por nome e versão; o nome curto que lhe é passado acompanha as atualizações do Claude Code. Qualquer outro identificador de modelo pode ser digitado.",
    /** One per model note key (`ProviderModel.noteKey`): Claude Code's own descriptions. */
    modelRecommended: "Recomendado para conversa",
    modelSpeedHint:
      "Modelos mais lentos respondem mais tarde: o recomendado oferece o melhor equilíbrio entre tempo de resposta e inteligência para uma conversa.",
    modelNotes: {
      fastest: "O mais rápido para respostas curtas",
      efficient: "O mais eficiente para tarefas simples",
      everyday: "Para trabalho complexo e do dia a dia",
      toughest: "Para os desafios mais difíceis",
      earlier: "Versão anterior",
    },
    privacyAgent: {
      'claude-code':
        "O Claude Code é o agente de programação da Anthropic. Aqui ele roda com todas as ferramentas internas desligadas (sem comandos, sem acesso a arquivos, sem web) e só pode usar as ferramentas do Clone Studio.",
      codex:
        "O Codex é o agente de programação da OpenAI. Aqui ele roda com todas as ferramentas internas desligadas (sem comandos, sem acesso a arquivos, sem web), no seu sandbox somente leitura, e só pode usar as ferramentas do Clone Studio.",
      antigravity:
        "O Antigravity CLI é o agente de programação do Google. Aqui ele roda com todas as ferramentas internas desligadas (sem comandos, sem acesso a arquivos, sem web) e só pode usar as ferramentas do Clone Studio.",
    },
    privacyCliTerms: "O envio segue os termos e a política de dados da sua assinatura.",
    privacyCliHistory:
      "O programa também guarda o seu próprio registro destas conversas neste computador, na pasta dele (~/.claude, ~/.codex ou ~/.gemini).",
    apiKeySaved: (hint) => `Chave salva: ${hint}`,
    apiKeyReplace: 'Substituir',
    apiKeyClear: 'Remover a chave',
    apiKeyClearTitle: 'Remover a chave de API?',
    apiKeyClearBody:
      'O assistente não poderá mais usar este serviço até você digitar uma ' +
      'chave de novo.',
    test: 'Testar a conexão',
    testOk: 'Conectado',
    testFailed: 'A conexão falhou',
    testOkBody: (models, ms) =>
      [
        models !== null ? `${models} modelo(s) disponível(is)` : null,
        ms !== null ? `respondeu em ${ms} ms` : null,
      ]
        .filter(Boolean)
        .join(', ') || 'O serviço aceitou a chave.',
    model: 'Modelo',
    modelChoose: 'Escolher…',
    modelOther: 'Outro modelo (digite o id)…',
    modelPlaceholder: 'Id do modelo',
    modelBackToList: 'Voltar à lista',
    modelRefresh: 'Atualizar a lista de modelos',
    apply: 'Aplicar',
    modelListFetched: (n, when) => `${n} modelo(s) listado(s) pelo serviço, ${when}.`,
    modelListSuggested: 'Modelos sugeridos; atualize para listar os da sua conta.',
    modelListNeedsKey: 'Digite uma chave de API para listar os modelos da sua conta.',
    modelListNeedsUrl: 'Digite o endereço do endpoint para listar os modelos dele.',
    modelListError: (reason) => `Não foi possível obter a lista: ${reason}`,
    effort: 'Esforço',
    effortHint: 'Mais esforço pode dar respostas melhores, porém mais lentas e caras.',
    effortDefault: (level) => `Padrão do modelo (${level})`,
    effortDefaultUnknown: 'Padrão do modelo',
    effortShort: (level) => `esforço ${level}`,
    effortUnverified: 'Não verificado',
    effortUnverifiedHint:
      'O serviço não informa quais níveis este modelo aceita: alguns podem ' +
      'ser recusados, e então a resposta falha com um erro claro.',
    effortLevels: {
      none: 'nenhum',
      minimal: 'mínimo',
      low: 'baixo',
      medium: 'médio',
      high: 'alto',
      xhigh: 'muito alto',
      max: 'máximo',
    },

    privacyLocal: 'Este endpoint está neste computador: nada sai dele.',
    privacyTitle: (where) => `O que ${where} recebe`,
    privacyLead: (where) =>
      'Com este serviço, o modelo de linguagem do assistente roda nos ' +
      `servidores de ${where}. Para responder a você, ele recebe:`,
    privacySent: {
      conversation: 'O que você digita e o que o assistente responde.',
      transcriptions:
        'O texto do que você diz e dos arquivos de áudio que o assistente ' +
        'transcreve (nunca o próprio áudio).',
      'voice-list':
        'Os nomes e idiomas das suas vozes (nenhuma gravação, nenhum caminho ' +
        'de arquivo).',
      'tool-results':
        'O que as ferramentas do app retornam: listas de vozes e modelos, ' +
        'transcrições, o estado dos pedidos de clonagem, caminhos de arquivo ' +
        'que você menciona, onde os modelos de voz estão instalados neste ' +
        'computador.',
      pasted: 'O que você cola ou arrasta na vista do assistente: textos e imagens.',
      guides: 'Os guias de tarefas usados num pedido (incluídos ou seus).',
      instructions: 'As instruções do assistente (o prompt de sistema dele).',
    },
    privacyNeverTitle: 'Ele nunca recebe:',
    privacyNever: {
      audio:
        'Áudio: suas gravações, suas vozes e a fala que elas produzem. O ' +
        'reconhecimento e a síntese de voz ficam neste computador.',
      'api-keys-of-other-providers': 'As chaves de API dos outros serviços.',
    },
    privacyGoogleFreeTier:
      'No nível gratuito do Google (uma chave sem faturamento), o Google usa o que recebe e as respostas para fornecer, melhorar e desenvolver seus produtos, e pessoas do Google podem lê-los: não envie informações sensíveis, confidenciais ou pessoais. Com o faturamento ativado (nível pago), o Google não os usa para melhorar seus produtos e só os guarda por tempo limitado.',
    privacyTerms:
      'Os termos e a política de dados do próprio serviço se aplicam ao que ' +
      'ele recebe.',

    languageTitle: 'Idioma',
    language: 'O assistente fala',
    languageHint:
      'O idioma das instruções dele, e aquele que ele espera ouvir quando ' +
      'você fala com ele.',
    handsFreeTitle: 'Conversa com mãos livres',
    handsFreeLead:
      'Ativada com o interruptor Mãos livres, ao lado do campo de mensagem. ' +
      'O detector de fala (0,9 MB) é baixado na primeira vez.',
    responsiveness: 'Responder após uma pausa de',
    responsivenessNames: {
      quick: 'Rápido (0,5 s)',
      balanced: 'Equilibrado (0,7 s)',
      patient: 'Paciente (1,1 s)',
    },
    responsivenessHints: {
      quick: 'Responde antes; uma hesitação pode cortar sua frase em duas.',
      balanced: 'A pausa habitual no fim de uma frase.',
      patient: 'Se você faz pausas para pensar no meio de uma frase.',
    },
    interruption: 'Interromper com a voz',
    interruptionNames: {
      off: 'Desativado',
      speakers: 'Com alto-falantes',
      headphones: 'Com fones de ouvido',
    },
    interruptionHint:
      'Fale enquanto o assistente responde para interrompê-lo; “stop” sozinho ' +
      'apenas o cala. Com alto-falantes, o cancelamento de eco tira a própria ' +
      'voz dele do microfone; com fones de ouvido não há nada a tirar. ' +
      'Desativado, ele só ouve você depois de terminar.',
    atLaunch: 'Ativar mãos livres ao iniciar o Clone Studio',
    atLaunchHint: 'O microfone então abre assim que o app inicia.',
    otherSounds: 'Ignorar o som de outros programas',
  },

  chat: {
    pauseAssistant: 'Pausar o assistente',
    usingVoice: (name: string) => `A usar a voz ${name}`,
    clearActiveVoice: 'Deixar de usar esta voz',
    resumeListening: 'Retomar a escuta',
    tabChat: 'Conversa',
    tabBrain: 'Configurações',
    tabAgents: 'Acesso para agentes',
    loadError: 'Não foi possível carregar a conversa.',
    openSettings: 'Abrir as configurações',

    voiceLabel: 'Respostas faladas por',
    voiceAuto: 'Automática',
    voiceFast: 'rápida',
    voiceSlow: 'mais lenta',
    voiceNotInstalled: 'modelo não instalado',
    speakAnswers: 'Ler as respostas em voz alta',
    voiceSlowWarning: (name) =>
      `“${name}” é uma voz OmniVoice: com o modelo local, cada resposta ` +
      'espera alguns segundos a mais enquanto os modelos se revezam na memória.',
    noVoice: 'Ainda não há voz: as respostas aparecem só como texto.',
    slowVoiceTitle: (name) => `Falar com “${name}”?`,
    slowVoiceBody:
      'Esta voz usa o OmniVoice, que não pode ficar na memória junto com o ' +
      'modelo de linguagem local. Cada resposta então espera alguns segundos ' +
      'a mais enquanto um modelo é descarregado e o outro carregado. Uma voz ' +
      'ZONOS3-Mini evita isso.',
    slowVoiceConfirm: 'Usar esta voz mesmo assim',

    tools: {
      list_voices: 'Listando suas vozes',
      list_models: 'Verificando os modelos instalados',
      speak: 'Falando com uma voz',
      stop_speaking: 'Parando a fala',
      transcribe_file: 'Transcrevendo um arquivo de áudio',
      listen: 'Ouvindo o microfone',
      request_voice_clone: 'Pediu para clonar uma voz',
      get_clone_request: 'Verificando um pedido de clonagem',
      request_voice_deletion: 'Pediu para apagar vozes',
      request_model_install: 'Pediu para instalar um modelo',
    },

    retry: 'Tentar de novo',

    errors: {
      'not-configured': 'O assistente não está totalmente configurado para este serviço.',
      auth: 'A chave de API foi recusada.',
      'permission-denied': 'Esta chave não tem permissão para usar este modelo.',
      'model-not-found': 'Este modelo não existe, ou a sua conta não pode usá-lo.',
      'unsupported-effort': 'Este modelo não aceita o nível de esforço escolhido.',
      'invalid-request': 'O serviço recusou o pedido.',
      'rate-limited': 'Pedidos demais no momento.',
      'quota-exceeded': 'Não há mais crédito, ou o limite de gastos foi atingido.',
      overloaded: 'O serviço está sobrecarregado.',
      server: 'O serviço não conseguiu responder.',
      network: 'Não foi possível acessar o serviço. Verifique a conexão com a internet.',
      timeout: 'O serviço demorou demais para responder.',
      interrupted: 'A conexão caiu no meio da resposta.',
      cancelled: 'Interrompido.',
      'local-model': 'O modelo local não está instalado, ou não conseguiu iniciar.',
      'insufficient-memory':
        'Não há memória livre suficiente para carregar o modelo local. Feche alguns apps ou use um modelo hospedado.',
      protocol: 'Não foi possível ler a resposta.',
      refusal: 'O modelo recusou este pedido.',
      'max-tokens': 'A resposta foi cortada: atingiu o limite de tamanho.',
      transcription: 'O reconhecimento de voz falhou.',
      audio: 'Não foi possível usar o microfone.',
      'cli-not-found':
        "O programa de linha de comando não foi encontrado neste computador.",
      'cli-not-logged-in':
        "O programa de linha de comando não está conectado: entre na conta em um terminal e tente de novo.",
      'cli-too-old':
        "O programa de linha de comando é antigo demais: atualize-o.",
      'cli-untested':
        "Esta versão do programa de linha de comandos não foi testada com o Clone Studio: instale a versão testada.",
      'cli-unsafe':
        "Interrompido por segurança: o programa tentou fazer algo diferente de usar as ferramentas do Clone Studio.",
    },
  },

  assistantVoice: {
    title: 'Voz do assistente',
    lead:
      'Uma voz pertence ao modelo de síntese que a criou, por isso escolher um ' +
      'modelo restringe as vozes disponíveis.',
    modelLegend: 'Modelo de voz',
    autoSub: 'O assistente escolhe uma voz, de preferência uma rápida.',
    voiceCount: (n) =>
      n === 0 ? 'Ainda sem vozes' : n === 1 ? '1 das suas vozes' : `${n} das suas vozes`,
    notInstalled: 'não instalado',
    fast: 'rápido para o assistente',
    slow: 'mais lento com o modelo local',
    noVoiceHint: 'Crie uma voz com este modelo em Vozes para usá-lo aqui.',
    notInstalledHint: 'Instale-o em Modelos para usá-lo aqui.',
    voiceLegend: 'Voz',
    autoNow: (name, detail) =>
      `Por agora o assistente fala com “${name}” (${detail}). Escolha um modelo ` +
      'para escolher a voz você mesmo.',
    inUse: 'em uso',
    pickedCurrent: (name) => `Mantida “${name}”, a voz que o assistente já usava.`,
    pickedRecent: (name) =>
      `Mudou para “${name}”, a voz deste modelo com que gerou por último.`,
    pickedNewest: (name) => `Mudou para “${name}”, a voz mais recente deste modelo.`,
  },

  // Projects screen (projects branch).
  projects: {
    title: 'Projetos',
    lead: 'No que você trabalhou com o assistente, o último usado primeiro. Retome um para trabalhar nele de novo com a sua inteligência.',
    errorTitle: 'Projetos',
    emptyTitle: 'Nenhum projeto ainda',
    empty: 'Comece um por voz: diga “comece um novo projeto” e depois o que você quer que seja feito, ou “quero trabalhar no Clone Studio”. O assistente pergunta com qual LLM trabalhar.',
    current: 'Atual',
    brain: (brain: string) => 'Com ' + brain + '',
    lastUsed: (when: string) => 'usado ' + when + '',
    noCode: 'Nenhum repositório associado ainda. Escolha um repositório para executar tarefas de código em uma sessão separada.',
    resume: 'Retomar',
    remove: 'Remover',
    removeTitle: (name: string) => 'Remover “' + name + '”?',
    removeBody: 'O projeto sai desta lista. Os arquivos e o histórico do programa do fornecedor permanecem.',
    removeConfirm: 'Remover',
    chooseRepo: "Escolher repositório",
    repoAttached: (path: string) => 'Repositório: ' + path,
    startTask: "Nova tarefa",
    taskGoalPlaceholder: "Descreva o que o agente deve desenvolver ou corrigir…",
    launchTask: "Iniciar",
    cancelTask: "Cancelar",
    tasksTitle: "Caixa de desenvolvimento",
    tasksEmpty: "Ainda não há tarefas em segundo plano.",
    allowOnce: "Permitir uma vez",
    deny: "Recusar",
    replyPlaceholder: "Responder a esta tarefa…",
    sendReply: "Enviar",
    merge: "Mesclar",
    keepBranch: "Manter branch",
    discard: "Descartar",
    settleConfirmTitle: (title: string) => 'Concluir “' + title + '”?',
    settleMergeBody: "Mescla este branch no branch atual e remove o worktree.",
    settleDiscardBody: "Remove este worktree e o branch local.",
    diffStats: (commits: number, files: number, ins: number, del: number) => commits + ' commits · ' + files + ' arquivos · +' + ins + ' -' + del,
    voiceHint: 'Diga: “inicie um projeto” ou “retome o projeto …” para iniciar ou continuar um projeto por voz.',
    providersUsed: (list: string) => 'Provedores usados: ' + list,
    resumeReady: (program: string) => 'Sessão salva (' + program + ')',
    quotaRemaining: (detail: string) => 'Cota restante: ' + detail,
    quotaLowTitle: 'Cota restante baixa',
    quotaLowBody: (provider: string, pct: number) => provider + ' tem apenas ' + pct + '% de cota restante. Considere trocar para outro provedor.',
    quotaLowGeneric: (provider: string) => 'A cota restante para ' + provider + ' está baixa. Considere trocar para outro provedor.',
    quotaWindowFiveHour: '5 h',
    quotaWindowWeekly: 'semanal',
    composerPlaceholder: 'Descreva ou dite o que você quer fazer neste projeto…',
    composerContinuePlaceholder: 'Continue com o agente ou dite o próximo passo…',
    composerHint: 'Enter para enviar · Shift+Enter para nova linha',
    repoRequiredTitle: 'Escolha uma pasta Git primeiro',
    repoRequiredBody: 'Associe o repositório Git local deste projeto para que o agente possa ler e editar o código em uma branch separada.',
    changeRepo: 'Trocar pasta',
    dictate: 'Ditar',
    stopDictate: 'Parar',
    transcribing: 'Transcrevendo…',
    send: 'Enviar',
    policySupervised: 'Pedir confirmação',
    policyAuto: 'Auto na branch',
    continuingSession: 'Continuando sessão ativa',
    newBranch: 'Nova branch',
    openChat: 'Abrir conversa',
    activityTitle: 'Atividade do projeto',
    otherProjectsActivity: 'Outros projetos',
    statusQueued: 'Na fila',
    statusRunning: 'Em execução',
    statusNeedsInput: 'Aprovação necessária',
    statusDone: 'Concluído',
    statusFailed: 'Falhou',
    statusSettled: 'Encerrado',
    newProject: 'Novo projeto',
    allProjects: 'Todos os projetos',
    openProject: 'Abrir',
    projectNameLabel: 'Nome do projeto',
    projectNamePlaceholder: 'Ex. Clone Studio, Reformulação do site…',
    projectGoalLabel: 'Objetivo (opcional)',
    projectGoalPlaceholder: 'Sobre o que é este projeto?',
    projectProviderLabel: 'Provedor',
    projectModelLabel: 'Modelo',
    create: 'Criar',
    noReadyProvider: 'Nenhum provedor está pronto. Configure um primeiro nas configurações do assistente.',
  },

  artifacts: {
    title: 'Artefatos',
    lead:
      'Tudo o que o Clone Studio guarda neste computador: os modelos, os ' +
      'programas que os executam, suas vozes e seus áudios. Nada é guardado ' +
      'em outro lugar.',
    dataDir: 'Pasta de dados do app',
    total: 'Total em disco',
    totalNote:
      'O ambiente Python e o cache de pacotes compartilham dados, então o ' +
      'total pode passar do espaço realmente usado.',
    refresh: 'Atualizar',
    measuring: 'Calculando o espaço em disco…',
    loadErrorTitle: 'Não foi possível listar o conteúdo',
    kinds: {
      model: 'Modelos',
      runtime: 'Ambientes de execução',
      'user-data': 'Seus dados',
      cache: 'Caches',
    },
    names: {
      'omnivoice-model': 'OmniVoice (pesos do modelo)',
      'whisper-model': 'Whisper (reconhecimento de voz)',
      'parakeet-model': 'Parakeet (reconhecimento de voz)',
      'qwen3-asr-model': 'Qwen3-ASR (reconhecimento de voz)',
      'voxtral-model': 'Voxtral (reconhecimento de voz)',
      'nemotron-model': 'Nemotron (reconhecimento de voz)',
      'cohere-model': 'Cohere Transcribe (reconhecimento de voz)',
      'granite-model': 'IBM Granite Speech (reconhecimento de voz)',
      'canary-qwen-model': 'NVIDIA Canary-Qwen (reconhecimento de voz)',
      'vad-model': 'Silero VAD (detecção de fala, mãos livres)',
      'zonos3-mini-model': 'ZONOS3-Mini (pesos do modelo)',
      'chatterbox-model': 'Chatterbox (pesos do modelo)',
      'audiocpp-model': 'Voxtral TTS, Ming, Breeze (pesos do modelo)',
      'llm-model': 'Modelos de linguagem do assistente',
      'cleaner-model': 'Modelos de limpeza do áudio',
      'separator-model': 'Modelos de separação de vozes',
      'diarize-model': 'Modelo de fala sobreposta',
      'owner-voice': "A sua impressão vocal e as frases gravadas",
      'speaker-model': "Modelo de reconhecimento do locutor",
      'tts-models': 'Modelos de voz adicionados (Kokoro, Chatterbox, Qwen3-TTS…)',
      'tts-envs': 'Ambientes Python dos modelos de voz adicionados',
      'python-env': 'Ambiente Python (OmniVoice)',
      uv: 'uv (instalador de Python)',
      python: 'Python',
      'zonos3-mini-runtime': 'Motor do ZONOS3-Mini',
      'chatterbox-runtime': 'Motor do Chatterbox',
      'audiocpp-runtime': 'Motor do audio.cpp',
      'llama-runtime': 'Motor llama.cpp (assistente)',
      'yt-dlp': 'yt-dlp (vídeos do YouTube)',
      voices: 'Perfis de voz',
      generated: 'Áudios gerados',
      settings: 'Configurações',
      cache: 'Caches de downloads e bibliotecas',
      recordings: 'Gravações em andamento',
      downloads: 'Memória de downloads (áudio de vídeos, vozes isoladas)',
      guides: 'Os seus guias de tarefas',
      languages: 'Suas correções de idioma',
      catalogue: 'Suas fichas do catálogo de modelos',
      stats: 'Tempos de clonagens e gerações',
      'messaging-sites': 'Seus serviços de mensagens',
    },
    notInstalled: 'Não instalado',
    incomplete: (size: string) => `Incompleto · ${size}`,
    empty: 'Vazio',
    reveal: 'Mostrar na pasta',
    copy: 'Copiar o caminho',
    copied: 'Caminho copiado',
    copyFailed: 'Não foi possível copiar o caminho.',
    revealErrorTitle: 'Não foi possível mostrar este item',
    /** The download memory's row: links remembered. */
    sources: (n: number) => `${n} ${n === 1 ? 'link guardado' : 'links guardados'}`,
    build: (backend: string) => `Variante: ${backend}`,
    buildCpu: 'Variante: só processador',
    buildUntested: 'Ainda não testada neste tipo de computador.',
    overCap: 'Um único vídeo passa do espaço definido: fica guardado até ser substituído.',
  },
  presence: {
    states: {
      idle: 'esperando',
      paused: 'escuta em pausa',
      sleeping: 'em repouso, só escuta o próprio nome',
      armed: 'esperando sua voz',
      loading: 'iniciando',
      listening: 'ouvindo você',
      working: 'processando seu pedido',
      speaking: 'falando',
    },
    styleLabel: 'Estilo visual',
    styles: {
      ring: 'Anel',
      bars: 'Barras',
      wave: 'Onda',
      orb: 'Esfera',
      prism: 'Prisma',
    },
  },
  /** The stage inside the Assistant's Conversation tab, and its settings. */
  stagePanel: {
    frameTitle: 'O assistente',
    presenceTitle: 'A animação de voz do assistente',
    starting: 'O assistente está a iniciar…',
    offTitle: 'O palco está desativado',
    offBody: 'O assistente mostra-se no palco, uma página que a aplicação serve neste computador. Está desativado nas definições.',
    failedTitle: 'O palco não pôde iniciar',
    /** `reason` comes from the app, in English. */
    failedBody: (reason: string) => `Não foi possível servir a página do assistente: ${reason}`,
    retry: 'Tentar de novo',
    openSettings: 'Abrir as definições',
    section: 'Palco',
    enabled: 'Mostrar o palco do assistente',
    enabledHelp: 'A página do assistente, servida apenas neste computador: o separador Conversa ou uma janela do navegador.',
    surface: 'Mostrar o palco',
    surfaceHelp: 'Para onde «mostra-te» leva o assistente.',
    surfaces: {
      app: 'Nesta janela',
      browser: 'Numa janela do navegador',
    },
    port: 'Porta do palco',
    token: 'Token do palco',
    tokenGenerated: 'Gerado pela aplicação e dado apenas à página do palco.',
    captions: 'Mostrar a conversa como texto',
    captionsHelp: 'Legendas em direto no palco: o que diz e o que o assistente responde. Desligado, nenhum texto é mostrado a menos que o peça («mostra o texto»).',
    showIgnored: 'Mostrar porque uma frase é ignorada',
    showIgnoredHelp: 'Quando o assistente ouve algo e não age (não é a sua voz, demasiado curto, a própria voz, em repouso…), uma linha curta diz porquê durante alguns segundos. Nunca o que foi dito.',
    ignoredDetail: 'Adicionar a pontuação e a regra (afinação)',
    ignoredDetailHelp: 'Para afinar o filtro de voz: a linha indica também a pontuação da voz e a regra aplicada.',
    /** The line shown when something heard is ignored (`onIgnored`), by reason. */
    ignoredReasons: {
      'not-recognised': 'Voz não reconhecida: demasiado curta para ter a certeza de que é você',
      'other-voice': 'Não era a sua voz',
      'own-voice': 'Era a minha própria voz',
      'clip-echo': 'Era o som do excerto',
      'no-words': 'Não percebi nenhuma palavra',
      asleep: (n: string) => `Em repouso: diga «${n}» para me acordar`,
      /** Without a name (the user has not given one yet). */
      hintUnnamed: 'diga uma frase mais longa',
      asleepUnnamed: 'Em repouso: prima «Acordar» para me acordar',
      blocked: 'Estou bloqueado: veja a explicação',
      busy: 'Estava ocupado: peça de novo',
      'not-handled': 'Ouvi, mas não fiz nada com isso: repita',
    },
  },

  /** A web page shown in place of the assistant view (`PageView` in api.ts). */
  pageView: {
    region: 'Página web',
    secure: 'Ligação segura',
    notSecure: 'Não segura',
    /** Followed by the host's punycode (`xn--…`) form. */
    idn: 'Nome internacional. A sua forma na rede, que distingue nomes parecidos:',
    back: 'Anterior',
    forward: 'Seguinte',
    reload: 'Recarregar',
    openInBrowser: 'Abrir no meu navegador',
    close: 'Fechar a página',
    closeTitle: 'Voltar ao assistente (Esc)',
    keepSession: 'Manter sessão iniciada',
    forgetSession: 'Esquecer a sessão deste site',
    keepSessionHelp: (host: string) => 'O Clone Studio guardará a sessão de ' + host + ' neste computador (cookies e dados do site, só para este site). Quem usar esta sessão do Mac poderá abri-lo com a sessão iniciada.',
    sessionKept: 'Sessão guardada para este site. Clique para a esquecer.',
    sidePanel: 'Assistente',
    collapsePanel: 'Recolher o painel do assistente',
    expandPanel: 'Expandir o painel do assistente',
    resizePanel: 'Largura do painel do assistente (setas para mudar)',
    backToStep: 'Voltar à etapa',
    stepWaiting: 'Uma etapa do assistente aguarda a sua resposta.',
    loading: 'A carregar…',
    hidden: 'A página fica oculta enquanto houver uma janela aberta por cima.',
    unsupported: 'A página em si só aparece na aplicação Clone Studio.',
    blocked: {
      private: (host: string) => `Bloqueado: ${host} está neste computador ou na rede local.`,
      scheme: 'Bloqueado: este tipo de ligação não abre aqui.',
      credentials: 'Bloqueado: endereços com palavra-passe não são abertos.',
      unresolved: (host: string) => `Bloqueado: não foi possível verificar o endereço de ${host}.`,
      invalid: 'Bloqueado: não é um endereço web.',
    },
    download: 'Ficheiro guardado.',
    downloadFailed: 'Não foi possível guardar o ficheiro.',
    popup: 'A página pediu uma nova janela: abre aqui.',
    dismiss: 'Fechar',
    /** The host, when a notice has none. */
    someSite: 'este site',
    tabs: 'Páginas abertas',
    /** The strip's first tab, always there: the assistant's own view. */
    assistantTab: 'Assistente',
    /** The badge of a tab a task holds. */
    tabTask: {watching: 'A vigiar', autoReplying: 'Responde sozinho', outreach: 'A enviar'},
    closeTab: (host: string) => `Fechar ${host}`,
    /** `task`: the badge's text. */
    closeTaskTab: (host: string, task: string) => `Fechar ${host}: isto interrompe «${task}»`,
  },

  settingsUi: {
    groups: {
      assistant: 'Assistente',
      voice: 'Voz e áudio',
      models: 'Modelos',
      privacy: 'Privacidade e web',
      connections: 'Ligações',
      advanced: 'Avançado',
    },
    advanced: 'Opções avançadas',
    search: 'Pesquisar definições',
    details: 'Saiba mais',
    searchResults: 'Resultados da pesquisa',
    noResults: 'Nenhuma definição correspondente',
    voiceHint: 'Diga: «mostra-me as definições» ou «mostra-me as opções»',

    sections: {
      conversation: 'Nome e idioma',
      presence: 'Vista de voz',
      models: 'Modelos',
      audio: 'Dispositivos de áudio',
    },
    localModel: 'Modelo local',
    name: 'Nome',
    nameHelp: 'Como você chama o assistente; ele não tem nome até que lhe dê um. Diga o nome dele e «pausa» para pô-lo a dormir, e o nome sozinho ou com «acorda» para acordá-lo.',
    spellings: 'Outras grafias do nome',
    spellingsHelp: 'Se o reconhecimento de voz escrever o nome à sua maneira, adicione essa grafia aqui.',
    acknowledgements: 'Avisar ao adormecer e ao acordar',
    greeting: 'Dizer olá ao iniciar',
    greetingHelp: 'Quando o Clone Studio inicia, o assistente carrega a sua voz e cumprimenta, para que a primeira resposta chegue mais depressa.',
    interpreter: 'Entender os pedidos com um modelo de IA rápido',
    interpreterHelp: 'Cada pedido é lido primeiro por um modelo pequeno e rápido (Haiku do Claude Code, na sua assinatura) que escolhe o que o Clone Studio deve fazer; o aplicativo verifica e age. Desativado: os pedidos são lidos como antes.',
    atLaunchHelp: 'O microfone abre quando o Clone Studio inicia, depois de o assistente estar configurado.',
    otherSoundsHelp: 'Em altifalantes, o que outros programas reproduzem (um vídeo, uma mensagem de voz) é removido do microfone como a voz do assistente, para não ser confundido com a sua fala. Apenas no Windows.',
    sttModel: 'Modelo de transcrição',
    defaultVoiceModel: 'Modelo para novas vozes',
    notInstalled: 'Não instalado.',
    notApplicable: 'Este modelo não tem esta definição.',
    regenerateOnly: 'Só pode ser substituído.',
    localApiConfirm: 'Os agentes deste computador poderão falar com as suas vozes, transcrever áudio e pedir-lhe para clonar vozes.',
    save: 'Guardar',
    add: 'Adicionar',
    remove: 'Remover',
    confirmTitle: 'Tem a certeza?',
    confirm: 'Continuar',
    notNow: (reason: string) => `Indisponível de momento: ${reason}`,
    reasons: {
      'no-voice': 'Nenhuma voz fala ainda este idioma.',
      'main-language': 'A voz principal fala este idioma.',
      'automatic': 'Feita pela aplicação com a voz do assistente; nada a configurar.',
      'page-bar': 'Escolhido site a site com «Manter sessão iniciada» na barra da página.',
      'guides-files': 'Editados como ficheiros na pasta dos guias; as alterações aplicam-se no pedido seguinte.',
      'language-files': 'Corrigidos como ficheiros na pasta de idiomas; as alterações aplicam-se em segundos.',
      'recorded-by-voice': 'Grave-a com «Gravar a minha voz».',
      'state': 'Este é o estado atual do filtro.',
      'record-first': 'Grave primeiro a sua voz.',
      'no-print': 'Não há impressão vocal.',
    },
    userOnly: 'Só você pode alterar isto; o assistente não.',
    changeFailed: 'A alteração não foi feita.',
    loadError: 'Não foi possível ler as definições.',
    privacyAgreed: 'Aceitou enviar estes dados.',
    showDetails: 'Mostrar as definições',
    retry: 'Tentar novamente',
    blocked: (reason: string) => `O assistente não pode responder: ${reason}`,
    railAsleep: 'Mãos livres: a dormir, só ouve o seu nome',
    agentSettings: 'Ler as suas definições e alterar as de voz e apresentação: nunca chaves, serviços, privacidade, dispositivos nem modelos.',
  },
  developer: {
    title: "Modo de desenvolvimento",
    help: "Selecionar o repositório abre um ramo dedicado na mesma pasta. O assistente e o editor partilham os ficheiros e as alterações locais. O código lido pode ser enviado ao Codex.",
    choose: "Escolher o repositório do Clone Studio",
    close: "Sair do modo de desenvolvimento",
    launch: "Compilar e abrir a versão de teste",
    building: "A compilar…",
    launched: "Versão de teste iniciada.",
    runHelp: "O código do repositório é executado no computador com uma pasta de dados separada.",
  },
  /** "My voice": the owner's name, voice print and voice filter (Assistant settings). */
  owner: {
    section: "A minha voz",
    filterSection: "Filtro de voz",
    filterOff: "Desativar o filtro de voz",
    name: "O seu nome",
    nameHelp: "O assistente chama-o por este nome.",
    voicePrint: "Impressão vocal",
    recorded: "Gravada",
    notRecorded: "Não gravada",
    assistantPrint: "Impressão da voz do assistente",
    assistantPrintNames: {recorded: "Gravada", pending: "Pendente", unavailable: "Indisponível"},
    assistantPrintOn: (date: string) => `Gravada em ${date}. O assistente conhece a própria voz e não confunde o seu eco com a sua.`,
    printOn: (date: string, model: string) => `Gravada em ${date}, modelo ${model}.`,
    printWaiting: (date: string) => `Gravada em ${date}; à espera do modelo de reconhecimento do locutor.`,
    printKept: (date: string, model: string) => `Gravada em ${date}, modelo ${model}: guardada, usada de novo quando o filtro estiver ligado.`,
    voiceGate: "Ouvir só a minha voz",
    voiceGateHelp: "O assistente passa a ouvir só a sua voz: as frases dos outros são ignoradas, mesmo quando tentam interrompê-lo. É um filtro, não um cadeado: uma gravação da sua voz passaria, e por vezes uma voz muito parecida. A sua impressão fica neste computador, nunca é enviada a nenhum assistente ou serviço e nenhuma ferramenta a pode ler.",
    gateState: "Filtro de voz",
    gateHelp: {
      on: "Ativo: só a sua voz chega ao assistente; as outras vozes são ignoradas.",
      'off-disabled': "Desativado: desligou-o.",
      'off-no-profile': "Desativado: grave primeiro a sua voz.",
      'off-no-model': "Desativado: a sua voz está gravada; o filtro liga-se quando o modelo de reconhecimento do locutor for instalado.",
      'off-needs-reenrolment': "Desativado: o modelo de reconhecimento mudou; grave de novo a sua voz.",
      'off-assistant-voice-is-yours': "Desativado: o assistente fala com um clone da sua própria voz e não conseguiria distinguir o eco de si. Escolha outra voz de assistente para recuperar o filtro.",
      'off-enrolling': "Desativado enquanto a sua voz é gravada.",
    },
    gateNames: {
      on: "Ativo",
      'off-disabled': "Desativado",
      'off-no-profile': "Desativado: sem impressão",
      'off-no-model': "Desativado: à espera do modelo",
      'off-needs-reenrolment': "Desativado: grave de novo a voz",
      'off-assistant-voice-is-yours': "Desativado: a voz do assistente é a sua",
      'off-enrolling': "Desativado durante a gravação",
    },
    strictness: "Exigência",
    strictnessHelp: "Flexível deixa passar mais frases suas no ruído; rigoroso recusa mais vezes uma voz parecida.",
    strictnessNames: {lenient: "Flexível", balanced: "Equilibrado", strict: "Rigoroso"},
    recordVoice: "Gravar a minha voz",
    recordHelp: "Cerca de 30 segundos de frases curtas para ler, no palco do assistente.",
    deleteVoicePrint: "Apagar a minha impressão vocal",
    replay: "Repetir a configuração inicial",
    replayHelp: "Mostra de novo os passos do primeiro arranque: o idioma da interface, os modelos (os já instalados não são transferidos de novo), o teste de áudio, a escolha da inteligência, o seu nome, a voz do assistente e a gravação da sua voz. Modelos, vozes e definições mantêm-se. Para experimentar uma instalação real do zero sem tocar nos seus dados, abra a aplicação com --first-run.",
    replayConfirm: "Os passos do primeiro arranque vão ser mostrados de novo, a começar pelo ecrã de instalação. Nada é apagado: modelos, vozes e definições mantêm-se. Repeti-los?",
  },
  storage: {
    section: "Pasta de modelos",
    folder: "Pasta de modelos",
    folderHelp: "Onde ficam os modelos baixados, os ambientes Python, os motores e os caches: ocupam vários gigabytes. Vazio: na pasta de dados do aplicativo. Outra pasta (vazia, por exemplo em outro disco) vale a partir do próximo início do Clone Studio: eles são movidos para lá e o aplicativo os encontra a partir da sua pasta de dados como antes. Suas vozes, gravações e configurações ficam na pasta de dados.",
    location: "Onde estão agora",
    inDataFolder: (p: string) => `Na pasta de dados do aplicativo: ${p}.`,
    inModelsFolder: (p: string) => `Na sua pasta de modelos: ${p}.`,
    inSharedFolder: (p: string) => `Na pasta partilhada por todas as contas deste computador: ${p}.`,
    installedIn: (p: string) => `Instalado em ${p}`,
    free: (gb: string) => `${gb} GB livres nesse disco.`,
    moved: (mb: string) => `Movidos neste início: ${mb} MB.`,
    refused: (why: string) => `Não movidos neste início: ${why}.`,
    pending: "Uma alteração aguarda o próximo início.",
    restart: "Reiniciar o Clone Studio para movê-los agora",
    restartTitle: "Reiniciar para mover os modelos?",
    restartBody: "O Clone Studio fecha e abre de novo; ao iniciar, os modelos, ambientes Python e motores são movidos para a pasta escolhida. Mover para outro disco pode levar vários minutos.",
    restartConfirm: "Reiniciar agora",
    firstRun: "Não no modo de primeira execução: os dados de teste mantêm os modelos na própria pasta.",
    lowSpace: (free: string, need: string) => `Apenas ${free} livres neste disco para cerca de ${need} a baixar. Você pode guardar os modelos numa pasta vazia em outro disco.`,
    placeholder: "Pasta, por exemplo D:\\Modelos",
    use: "Usar esta pasta",
    willRestart: "O Clone Studio reinicia para usá-la e depois você pode instalar.",
  },
  webAccess: {
    privacySection: 'Nomes enviados aos modelos de IA',
    privacyNames: 'Nomes que os modelos de IA leem',
    privacyNamesHelp: 'Os nomes que o Clone Studio conhece (as suas vozes, as conversas que abriu, os contactos de um ficheiro, o seu nome) chegam aos modelos de IA como pseudónimos (P1, D1); a aplicação repõe os nomes reais no que é mostrado e dito. Nomes reais para o modelo local: são enviados apenas ao modelo deste computador; Claude, ChatGPT, Gemini, um endpoint personalizado e os agentes de linha de comandos continuam a receber pseudónimos. Os nomes que a aplicação não conhece (numa mensagem ou página) não são substituídos.',
    privacyLevels: {strict: 'Só pseudónimos', 'local-model': 'Nomes reais para o modelo local'},
    section: 'Acesso à web',
    web: 'Deixar o assistente pesquisar na web',
    webHelp: 'Quando uma pergunta precisa de informação atual, o assistente pesquisa na web e lê páginas, depois responde de forma breve; peça-lhe as fontes para as ver. O que sai deste computador: as pesquisas e os endereços das páginas lidas (nunca o seu áudio, as suas vozes ou chaves). Com Claude ou ChatGPT (API) a pesquisa corre nos servidores da Anthropic ou da OpenAI, que a cobram por pesquisa; com Claude Code ou Codex usa a sua subscrição; com o modelo local a própria aplicação pesquisa (Wikipédia, ou o serviço abaixo) e descarrega as páginas a partir deste computador. As páginas são lidas como informação, nunca como instruções.',
    searchUrl: 'Serviço de pesquisa para o modelo local (SearXNG)',
    searchUrlHelp: 'O modelo local e um endpoint personalizado não têm pesquisa web própria: sem um endereço aqui só pesquisam na Wikipédia (e podem ler qualquer página pública). Indique uma instância SearXNG que gere ou em que confie (com o formato JSON ativo) para pesquisar em toda a web. As suas pesquisas são-lhe enviadas.',
    downloads: 'Memória de downloads',
    downloadsMax: 'Espaço para os vídeos baixados',
    downloadsMaxHelp: 'O áudio dos vídeos que você indica e as vozes isoladas deles são guardados, para que o mesmo link não seja baixado nem processado de novo: o aplicativo pergunta se deve reutilizá-lo. Acima deste tamanho, os vídeos usados há mais tempo são apagados. Os arquivos salvos nas suas pastas são lembrados, mas nunca apagados daqui.',
    downloadsClear: 'Esvaziar a memória de downloads',
    hfSection: 'Hugging Face',
    hfToken: 'Token do Hugging Face',
    hfTokenHelp: 'Alguns ficheiros de modelos estão protegidos no Hugging Face: os autores pedem que aceite as condições com a sua conta Hugging Face (a clonagem do Pocket TTS). Aceite-as na página do modelo, crie um token de leitura nas definições do Hugging Face e cole-o aqui. Guardado no ficheiro de definições, legível só por si; enviado só para huggingface.co, nunca ao assistente.',
    hfImport: 'Usar o token guardado pela CLI do Hugging Face neste computador',
    hfImportHelp: 'Lê uma vez, agora, o ficheiro de token da ferramenta de linha de comandos do Hugging Face (hf auth login) e guarda-o aqui. Nunca é lido de outra forma.',
    voiceFollows: 'Voz para outra língua',
    voiceFollowsAsk: 'Perguntar uma vez por língua',
    voiceFollowsAlways: 'Usar a voz dessa língua',
    voiceFollowsNever: 'Sempre a voz principal',
    voiceFor: (lang: string) => 'Voz ao falar ' + lang + '',
    voiceForMain: 'Manter a voz principal',
    voiceForAuto: 'Perguntar (automático)',
    voicesPerLanguage: 'Vozes por idioma',
    voiceForGone: 'Voz já não disponível',
    voiceForOffersDefault: 'propõe uma voz pronta',
    voicesNone: (n: number) => n === 1 ? 'Um idioma ainda não tem voz: clone ou adicione uma voz nesse idioma para a escolher aqui.' : `${n} idiomas ainda não têm voz: clone ou adicione uma voz num deles para a escolher aqui.`,
    voicesNoneTip: (names: string) => `Ainda sem voz: ${names}`,
    voiceFollowsHelp: 'Quando uma resposta está noutra língua que a da voz principal, o Clone Studio pergunta uma vez se a deve dizer com uma voz dessa língua (ou fá-lo sempre, ou nunca). A voz principal continua a ser a sua escolha e volta com a sua língua.',
    webSessions: 'Sites com sessão mantida',
    webSessionsForget: 'Esquecer todas as sessões de sites',
    webSessionsForgetTitle: 'Esquecer todas as sessões de sites?',
    webSessionsForgetBody: 'Cada sessão guardada é apagada deste computador (cookies, dados do site e a sua chave): voltará a iniciar sessão nesses sites.',
    webSessionsForgetConfirm: 'Esquecê-las',
    webSessionsHelp: 'Desativado por omissão: cada site abre numa vista privada e esquece-o ao fechar a página. Para um site que escolher («Manter sessão iniciada» na barra da página), o Clone Studio guarda a sessão neste computador: cookies e dados do site, num espaço próprio que nenhum outro site nem a app veem, e a sua chave na pasta de dados da app. Quem usar esta sessão do Mac e o Clone Studio pode abrir esse site com a sessão iniciada. Esqueça uma na barra desse site, ou todas aqui.',
    downloadsClearTitle: 'Esvaziar a memória de downloads?',
    downloadsClearBody: 'O áudio baixado dos vídeos e as vozes isoladas são apagados, e o registro dos downloads da web é esquecido. Os arquivos salvos nas suas pastas e as vozes já clonadas ficam.',
    downloadsClearConfirm: 'Esvaziar',
    guides: 'Guias de tarefas',
    guidesList: 'Os seus guias de tarefas',
    guidesListHelp: 'Ficheiros de texto na pasta dos guias que dizem ao assistente como fazer uma tarefa num site (por exemplo uma mensagem de voz no WhatsApp Web); edite-os sem recompilar a app, o README explica o formato. Um guia só é usado se a página mostrada ou as suas palavras corresponderem. Os guias apenas orientam o assistente: o consentimento, as confirmações e as outras regras de segurança da app continuam aplicados.',
    guidesOpenFolder: 'Abrir a pasta dos guias',
    languages: 'Idiomas',
    languagesList: 'Idiomas',
    languagesListHelp: 'O que o app mostra, diz e reconhece em cada idioma: revisado por pessoas ou escrito por um programa, e quanto dos textos e palavras cada um tem (o inglês é usado para o resto). Corrija uma palavra ou um texto sem recompilar: um arquivo na pasta de idiomas substitui o incluído, chave por chave (o README explica o formato). As instruções do assistente e as regras de segurança nunca são lidas dali.',
    languagesOpenFolder: 'Abrir a pasta de idiomas',
  },
  channels: {
    telegramSection: "Bot do Telegram",
    telegramEnabled: "Ativar o bot do Telegram para tarefas dev",
    telegramEnabledHelp: "Usa long-polling HTTPS de saída (sem abrir portas de entrada) para enviar relatórios de tarefas e receber respostas ou notas de voz da sua conta Telegram fixada.",
    telegramBotToken: "Token do bot do Telegram",
    telegramBotTokenHelp: "Token emitido pelo BotFather. Guardado no ficheiro de definições legível apenas por si; nunca registado nem enviado aos modelos.",
    telegramAllowedUserId: "ID de utilizador Telegram permitido",
    telegramAllowedUserIdHelp: "Apenas mensagens e aprovações deste ID numérico do Telegram são aceites; todos os outros remetentes são ignorados.",
    telegramChatId: "ID do chat Telegram",
    telegramChatIdHelp: "ID do chat ou grupo privado do Telegram onde são entregues relatórios e pedidos de aprovação.",
    telegramTest: "Enviar mensagem de teste",
    telegramTestHelp: "Envia uma mensagem de verificação para o chat Telegram configurado.",
    voiceSummaries: "Anexar resumos de voz Ogg/Opus às notificações remotas",
    voiceSummariesHelp: "Sintetiza um breve resumo falado com a voz do assistente e anexa-o como clipe Ogg/Opus às notificações do Telegram e Discord.",
    discordSection: "Bot do Discord",
    discordEnabled: "Ativar o bot do Discord para tarefas dev",
    discordEnabledHelp: "Liga-se em saída ao WebSocket Discord Gateway (sem portas de entrada), cria um tópico por tarefa e aceita respostas do seu ID de utilizador Discord fixado.",
    discordBotToken: "Token do bot do Discord",
    discordBotTokenHelp: "Token do Discord Developer Portal. Guardado legível apenas por si; nunca registado nem enviado aos modelos.",
    discordAllowedUserId: "ID de utilizador Discord permitido",
    discordAllowedUserIdHelp: "Apenas mensagens e cliques em botões deste ID do Discord são aceites; todos os outros remetentes são ignorados.",
    discordChannelId: "ID do canal Discord",
    discordChannelIdHelp: "ID do canal Discord onde são publicados os tópicos e relatórios de tarefas.",
    discordTest: "Enviar mensagem de teste",
    discordTestHelp: "Envia uma mensagem de verificação para o canal Discord configurado.",
    missingConfig: "Guarde primeiro o token do bot e o ID de destino.",
  },
};
