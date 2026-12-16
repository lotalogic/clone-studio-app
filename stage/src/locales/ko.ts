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

/**
 * Korean (ko) strings for the stage page.
 *
 * Machine-produced translation: needs review by a native speaker.
 *
 * Glossary (kept consistent with src/i18n/ko.ts):
 *   voice 음성 · clone 복제 · recording / take 녹음 · transcribe 전사 ·
 *   assistant 어시스턴트 · stage 스테이지 · install 설치 · download 다운로드 ·
 *   listening 듣기 · request 요청 · selection 선택 구간 · file 파일 · folder 폴더
 */
import type {Strings} from '../i18n';

export const KO: Strings = {
  install: {preparing: '준비 중', downloading: '다운로드 중', installing: '설치 중',
    finishing: '마무리 중', installed: '설치됨', cancelled: '설치가 취소됨', failed: '설치 실패'},
  ignored: {
    'not-recognised': "목소리 인식 안 됨: 너무 짧아 본인인지 확실하지 않습니다",
    'other-voice': "당신의 목소리가 아니었습니다",
    'own-voice': "제 목소리였습니다",
    'clip-echo': "발췌 구간의 소리였습니다",
    'no-words': "단어를 알아듣지 못했습니다",
    asleep: (n: string) => `대기 중: «${n}»라고 말하면 깨어납니다`,
    // Without a name (the user has not given one yet).
    hintUnnamed: '더 긴 문장으로 말하세요',
    asleepUnnamed: '대기 중: «깨우기»를 누르면 깨어납니다',
    blocked: "차단되었습니다: 설명을 확인하세요",
    busy: "바빴습니다: 다시 말씀해 주세요",
    'not-handled': "들었지만 아무것도 하지 않았습니다: 다시 말씀해 주세요",
    filterOff: "음성 필터 끄기",
  },
  reconnecting: '다시 연결하는 중…',
  connecting: '연결하는 중…',
  disconnected: '연결 끊김',
  noToken: 'Clone Studio에서 스테이지를 여세요. 이 링크에는 액세스 토큰이 없습니다.',
  refused: '스테이지가 이 페이지를 거부했습니다. Clone Studio에서 다시 여세요.',
  listening: '듣는 중',
  consentHelper: '계속하려면 확인란을 선택하세요.',
  volume: '시스템 출력 음량',
  usingVoice: (name: string) => `${name} 목소리 사용 중`,
  clearActiveVoice: '이 목소리 사용 중지',
  close: '닫기',
  cancel: '취소',
  record: '녹음',
  stop: '중지',
  recordAgain: '다시 녹음',
  play: '재생',
  stopPlaying: '중지',
  pausePlaying: '일시정지',
  resumePlaying: '재개',
  playerPosition: '재생 위치',
  navBack: '뒤로',
  navForward: '앞으로',
  rangeStart: '시작',
  rangeEnd: '끝',
  rangeLength: '길이',
  listenSelection: '선택 구간 듣기',
  selected: '선택됨',
  verified: 'Clone Studio',
  verifiedHint: '어시스턴트가 아니라 Clone Studio가 직접 표시한 내용입니다.',
  requestOf: (i: number, n: number) => `요청 ${i}/${n}`,
  secretSet: '설정됨',
  secretUnset: '설정 안 됨',
  run: '실행',
  searchingWeb: '웹 검색 중',
  openPage: '열기',
  openPageLabel: (site: string) => `브라우저에서 ${site} 열기`,
  you: '나',
  assistant: '어시스턴트',
  showMore: '모두 보기',
  showLess: '간단히 보기',
  copy: '복사',
  copied: '복사됨',
  current: {inUse: '사용 중', assistant: '어시스턴트 음성', default: '기본값'},
  zoomImage: '이미지 확대',
  pasteRefused: (why: string) => `붙여넣지 않음: ${why}`,
  pasteFailed: '붙여넣은 내용을 앱에 보낼 수 없습니다.',
  dropHere: '여기에 놓으면 어시스턴트에게 전달됩니다',
  files: {
    places: '위치',
    up: '위로',
    upHint: '상위 폴더',
    name: '이름',
    date: '날짜',
    size: '크기',
    length: '길이',
    sortBy: '정렬 기준',
    showAll: '모든 파일 보기',
    hidden: (n: number) => `다른 파일 ${n}개 숨겨짐`,
    empty: '여기에는 사용할 수 있는 항목이 없습니다.',
    page: (i: number, n: number) => `${i}/${n} 페이지`,
    prev: '이전',
    next: '다음',
    folder: '폴더',
    cannotRead: '읽을 수 없음',
    link: '링크',
    list: '파일',
    back: '뒤로',
    forward: '앞으로',
    backHint: (apple: boolean) => `이전 폴더 (${apple ? '⌘' : 'Alt'}+←)`,
    forwardHint: (apple: boolean) => `다음 폴더 (${apple ? '⌘' : 'Alt'}+→)`,
    navigation: '탐색',
    selection: '선택 항목',
    remove: (name: string) => `${name} 제거`,
    clear: '모두 선택 해제',
    open: '열기',
    openCount: (n: number) => `열기 (${n})`,
    selected: (n: number) => `${n}개 선택됨`,
    noneSelected: '선택된 항목 없음',
    selectRow: (name: string) => `${name} 선택`,
  },
  press: {
    stop: '답변 중지',
    retry: '다시 시도',
    wake: '깨우기',
    finish: '지금 보내기',
    pause: '듣기 일시 정지',
    resume: '듣기 다시 시작',
  },
  state: {
    idle: '대기',
    waiting: '음성을 기다리는 중',
    hearing: '듣는 중',
    transcribing: '전사하는 중',
    thinking: '생각하는 중',
    tool: '작업 중',
    speaking: '말하는 중',
    sleeping: '절전 중',
    paused: '일시 정지됨',
    blocked: '차단됨',
    loading: '불러오는 중',
    ignored: '다른 음성을 무시했습니다',
  },
  models: {
    group: '사용 중인 모델',
    stt: '음성 인식',
    brain: '인텔리전스',
    tts: '음성 합성',
    notInstalled: '설치되지 않음',
    notConfigured: '설정되지 않음',
  },
  actions: {
    sub: '바로가기',
    title: '작업',
    heading: '무엇을 하시겠어요?',
    voices: '목소리 만들기 / 복제',
    voicesHint: '목소리를 관리하거나 새 목소리를 복제합니다',
    generate: '음성 메시지 생성',
    generateHint: '복제된 목소리로 읽을 텍스트를 입력하거나 말씀하세요',
    whatsapp: 'WhatsApp',
    whatsappHint: '어시스턴트 안에서 WhatsApp 열기',
    projects: '프로젝트',
    projectsHint: '프로젝트와 코딩 작업을 진행합니다',
  },
};
