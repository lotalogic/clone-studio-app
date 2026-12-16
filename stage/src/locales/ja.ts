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

/*
 * Japanese strings of the stage page (ja). This translation was
 * machine-produced from the EN object in ../i18n.ts and needs review by a
 * native Japanese speaker before release.
 *
 * Glossary (shared with src/i18n/ja.ts):
 *   stage ステージ · assistant アシスタント · access token アクセストークン
 *   install インストール · download ダウンロード · record 録音
 *   transcribe 文字起こし · request リクエスト · selection 選択範囲
 */
import type {Strings} from '../i18n';

export const JA: Strings = {
  install: {
    preparing: '準備中',
    downloading: 'ダウンロード中',
    installing: 'インストール中',
    finishing: '完了処理中',
    installed: 'インストール済み',
    cancelled: 'インストールはキャンセルされました',
    failed: 'インストールに失敗しました',
  },
  ignored: {
    'not-recognised': "声を認識できません：短すぎてあなたか確かではありません",
    'other-voice': "あなたの声ではありませんでした",
    'own-voice': "私自身の声でした",
    'clip-echo': "抜粋の音でした",
    'no-words': "言葉を聞き取れませんでした",
    asleep: (n: string) => `スリープ中：「${n}」と言うと起きます`,
    // Without a name (the user has not given one yet).
    hintUnnamed: 'もっと長い文で話してください',
    asleepUnnamed: 'スリープ中：「起こす」を押すと起きます',
    blocked: "ブロックされています：説明をご覧ください",
    busy: "取り込み中でした：もう一度どうぞ",
    'not-handled': "聞こえましたが何もしませんでした：もう一度どうぞ",
    filterOff: "声フィルターをオフにする",
  },
  reconnecting: '再接続しています…',
  connecting: '接続しています…',
  disconnected: '切断されました',
  noToken: 'Clone Studio からステージを開いてください。このリンクにはアクセストークンがありません。',
  refused: 'ステージがこのページを拒否しました。Clone Studio からもう一度開いてください。',
  listening: '聞き取り中',
  consentHelper: '続けるにはボックスにチェックを入れてください。',
  volume: 'システムの出力音量',
  usingVoice: (name: string) => `${name} の声を使用中`,
  clearActiveVoice: 'この声の使用を終了',
  close: '閉じる',
  cancel: 'キャンセル',
  record: '録音',
  stop: '停止',
  recordAgain: '録音し直す',
  play: '再生',
  stopPlaying: '停止',
  pausePlaying: '一時停止',
  resumePlaying: '再開',
  playerPosition: '再生位置',
  navBack: '戻る',
  navForward: '進む',
  rangeStart: '開始',
  rangeEnd: '終了',
  rangeLength: '長さ',
  listenSelection: '選択範囲を再生',
  selected: '選択済み',
  verified: 'Clone Studio',
  verifiedHint: 'アシスタントではなく、Clone Studio 自身が表示しています。',
  requestOf: (i, n) => `リクエスト ${i}/${n}`,
  secretSet: '設定済み',
  secretUnset: '未設定',
  run: '実行',
  searchingWeb: 'Web を検索しています',
  openPage: '開く',
  openPageLabel: (site) => `${site} をブラウザで開く`,
  you: 'あなた',
  assistant: 'アシスタント',
  showMore: 'すべて表示',
  showLess: '折りたたむ',
  copy: 'コピー',
  copied: 'コピーしました',
  current: {inUse: '使用中', assistant: 'アシスタントの声', default: '既定'},
  zoomImage: '画像を拡大',
  pasteRefused: (why) => `貼り付けられませんでした：${why}`,
  pasteFailed: '貼り付けた内容をアプリに送信できませんでした。',
  dropHere: 'ドロップしてアシスタントに渡す',
  files: {
    places: '場所',
    up: '上へ',
    upHint: '親フォルダ',
    name: '名前',
    date: '日付',
    size: 'サイズ',
    length: '長さ',
    sortBy: '並べ替え',
    showAll: 'すべてのファイルを表示',
    hidden: (n) => `ほか ${n} 個のファイルを非表示`,
    empty: '使用できるものはここにありません。',
    page: (i, n) => `ページ ${i}/${n}`,
    prev: '前へ',
    next: '次へ',
    folder: 'フォルダ',
    cannotRead: '読み取れません',
    link: 'リンク',
    list: 'ファイル',
    back: '戻る',
    forward: '進む',
    backHint: (apple: boolean) => `前のフォルダ (${apple ? '⌘' : 'Alt'}+←)`,
    forwardHint: (apple: boolean) => `次のフォルダ (${apple ? '⌘' : 'Alt'}+→)`,
    navigation: 'ナビゲーション',
    selection: '選択',
    remove: (name: string) => `${name} を外す`,
    clear: 'すべて選択解除',
    open: '開く',
    openCount: (n: number) => `開く（${n}）`,
    selected: (n: number) => `${n} 件を選択`,
    noneSelected: '何も選択されていません',
    selectRow: (name: string) => `${name} を選択`,
  },
  press: {
    stop: '応答を停止',
    retry: '再試行',
    wake: '起こす',
    finish: '今すぐ送信',
    pause: '聞き取りを一時停止',
    resume: '聞き取りを再開',
  },
  state: {
    idle: '待機中',
    waiting: 'あなたの声を待っています',
    hearing: '聞き取り中',
    transcribing: '文字起こし中',
    thinking: '考え中',
    tool: '処理中',
    speaking: '話しています',
    sleeping: 'スリープ中',
    paused: '一時停止中',
    blocked: 'ブロック中',
    loading: '読み込み中',
    ignored: '別の声を無視しました',
  },
  models: {
    group: '使用中のモデル',
    stt: '音声認識',
    brain: 'インテリジェンス',
    tts: '音声合成',
    notInstalled: '未インストール',
    notConfigured: '未設定',
  },
  actions: {
    sub: 'ショートカット',
    title: 'アクション',
    heading: '何をしますか？',
    voices: '声を作成 / クローン',
    voicesHint: '声を管理するか、新しい声をクローンします',
    generate: '音声メッセージを作成',
    generateHint: '入力または口述した文をクローン音声で読み上げます',
    whatsapp: 'WhatsApp',
    whatsappHint: 'アシスタント内で WhatsApp を開きます',
    projects: 'プロジェクト',
    projectsHint: 'プロジェクトやコーディング作業を進めます',
  },
};
