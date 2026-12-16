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
 * Simplified Chinese (zh) strings for the stage page.
 *
 * Machine-produced translation: needs review by a native speaker.
 *
 * Glossary (kept consistent with src/i18n/zh.ts):
 *   voice 声音 · clone 克隆 · recording / take 录音 · transcribe 转写 ·
 *   assistant 助手 · stage 舞台 · install 安装 · download 下载 ·
 *   listening 聆听 · request 请求 · selection 选区 · file 文件 · folder 文件夹
 */
import type {Strings} from '../i18n';

export const ZH: Strings = {
  install: {preparing: '正在准备', downloading: '正在下载', installing: '正在安装',
    finishing: '即将完成', installed: '已安装', cancelled: '安装已取消', failed: '安装失败'},
  ignored: {
    'not-recognised': "未识别声音：太短，无法确定是您",
    'other-voice': "那不是您的声音",
    'own-voice': "那是我自己的声音",
    'clip-echo': "那是片段的声音",
    'no-words': "我没有听清任何词",
    asleep: (n: string) => `休眠中：说“${n}”唤醒我`,
    // Without a name (the user has not given one yet).
    hintUnnamed: '请说长一点的句子',
    asleepUnnamed: '休眠中：按“唤醒”唤醒我',
    blocked: "我被阻止了：见说明",
    busy: "我刚才很忙：请再说一次",
    'not-handled': "我听到了，但没有处理：请再说一次",
    filterOff: "关闭声音过滤器",
  },
  reconnecting: '正在重新连接…',
  connecting: '正在连接…',
  disconnected: '已断开连接',
  noToken: '请从 Clone Studio 打开舞台：此链接没有访问令牌。',
  refused: '舞台拒绝了此页面。请从 Clone Studio 重新打开。',
  listening: '正在聆听',
  consentHelper: '勾选此框以继续。',
  volume: '系统输出音量',
  usingVoice: (name: string) => `正在使用声音 ${name}`,
  clearActiveVoice: '停止使用此声音',
  close: '关闭',
  cancel: '取消',
  record: '录音',
  stop: '停止',
  recordAgain: '重新录音',
  play: '播放',
  stopPlaying: '停止',
  pausePlaying: '暂停',
  resumePlaying: '继续',
  playerPosition: '播放位置',
  navBack: '返回',
  navForward: '前进',
  rangeStart: '开始',
  rangeEnd: '结束',
  rangeLength: '时长',
  listenSelection: '试听选区',
  selected: '已选择',
  verified: 'Clone Studio',
  verifiedHint: '由 Clone Studio 本身显示，而非助手。',
  requestOf: (i, n) => `第 ${i} 个请求，共 ${n} 个`,
  secretSet: '已设置',
  secretUnset: '未设置',
  run: '运行',
  searchingWeb: '正在搜索网络',
  openPage: '打开',
  openPageLabel: (site) => `在浏览器中打开 ${site}`,
  you: '你',
  assistant: '助手',
  showMore: '全部显示',
  showLess: '收起',
  copy: '复制',
  copied: '已复制',
  current: {inUse: '使用中', assistant: '助手的声音', default: '默认'},
  zoomImage: '放大图片',
  pasteRefused: (why) => `未粘贴：${why}`,
  pasteFailed: '无法将粘贴的内容发送到应用。',
  dropHere: '拖放到此处交给助手',
  files: {
    places: '位置',
    up: '上一级',
    upHint: '上级文件夹',
    name: '名称',
    date: '日期',
    size: '大小',
    length: '时长',
    sortBy: '排序方式',
    showAll: '显示所有文件',
    hidden: (n) => `已隐藏 ${n} 个其他文件`,
    empty: '这里没有可用的内容。',
    page: (i, n) => `第 ${i} 页，共 ${n} 页`,
    prev: '上一页',
    next: '下一页',
    folder: '文件夹',
    cannotRead: '无法读取',
    link: '链接',
    list: '文件',
    back: '后退',
    forward: '前进',
    backHint: (apple: boolean) => `上一个文件夹 (${apple ? '⌘' : 'Alt'}+←)`,
    forwardHint: (apple: boolean) => `下一个文件夹 (${apple ? '⌘' : 'Alt'}+→)`,
    navigation: '导航',
    selection: '所选项',
    remove: (name: string) => `移除 ${name}`,
    clear: '取消全选',
    open: '打开',
    openCount: (n: number) => `打开（${n}）`,
    selected: (n: number) => `已选择 ${n} 项`,
    noneSelected: '未选择任何项',
    selectRow: (name: string) => `选择 ${name}`,
  },
  press: {
    stop: '停止回答',
    retry: '重试',
    wake: '唤醒',
    finish: '立即发送',
    pause: '暂停聆听',
    resume: '继续聆听',
  },
  state: {
    idle: '空闲',
    waiting: '等待你的声音',
    hearing: '正在聆听',
    transcribing: '正在转写',
    thinking: '正在思考',
    tool: '正在处理',
    speaking: '正在说话',
    sleeping: '休眠中',
    paused: '已暂停',
    blocked: '已阻止',
    loading: '正在加载',
    ignored: '已忽略另一个声音',
  },
  models: {
    group: '当前模型',
    stt: '语音识别',
    brain: '智能',
    tts: '语音合成',
    notInstalled: '未安装',
    notConfigured: '未配置',
  },
  actions: {
    sub: '快捷方式',
    title: '操作',
    heading: '你想做什么？',
    voices: '创建 / 克隆声音',
    voicesHint: '管理你的声音或克隆新声音',
    generate: '生成语音消息',
    generateHint: '输入或口述文字并用克隆声音朗读',
    whatsapp: 'WhatsApp',
    whatsappHint: '在助手内打开 WhatsApp',
    projects: '项目',
    projectsHint: '处理你的项目和编码任务',
  },
};
