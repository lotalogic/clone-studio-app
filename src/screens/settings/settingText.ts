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
 * The words of the settings document in the UI language. The document
 * carries English labels and stable keys; the app's own words (in
 * `src/i18n/`, twelve languages) are looked up here by key, most of them the
 * same strings the hand-written settings used. A key without a translation
 * shows the document's English label, and its English help only in English.
 */
import type {ModelsLocation, SettingConfirm, SettingEntry, SettingOption, SettingReason, SettingsSection} from '../../lib/api';
import {LANGUAGE_AUTONYMS, locale, osLocale, strings} from '../../i18n';

export interface ConfirmText {
  title: string;
  body: string;
  label: string;
  danger: boolean;
}


export function settingTexts(strings: import('../../i18n').Strings, locale: import('../../i18n').Locale) {
const b = strings.brain;
const c = strings.chat;
const u = strings.settingsUi;
const p = strings.presence;
const a = strings.assistant;
const av = strings.assistantVoice;
const sp = strings.stagePanel;
const w = strings.webAccess;
const o = strings.owner;
const ui = strings.uiLanguage;
const ch = strings.channels;
const st = strings.storage;

type Hosted =
  | 'anthropic'
  | 'openai'
  | 'google'
  | 'custom'
  | 'claude-cli'
  | 'codex-cli'
  | 'agy-cli'
  | 'opencode-cli';

/** `assistant.anthropic.apiKey` → ['anthropic', 'apiKey']. */
const hostedField = (key: string): [Hosted, string] | null => {
  const m = /^assistant\.(anthropic|openai|google|custom|claude-cli|codex-cli|agy-cli|opencode-cli)\.(\w+)$/.exec(key);
  return m ? [m[1] as Hosted, m[2]] : null;
};

const capitalise = (s: string) => (s ? s[0].toUpperCase() + s.slice(1) : s);

const SECTIONS: Record<string, string> = {
  'assistant.brain': b.providerSection,
  'assistant.anthropic': b.providerNames.anthropic,
  'assistant.openai': b.providerNames.openai,
  'assistant.google': b.providerNames.google,
  'assistant.custom': b.providerNames.custom,
  'assistant.claude-cli': b.providerNames['claude-cli'],
  'assistant.codex-cli': b.providerNames['codex-cli'],
  'assistant.agy-cli': b.providerNames['agy-cli'],
  'assistant.opencode-cli': b.providerNames['opencode-cli'],
  'assistant.voice': av.title,
  'assistant.conversation': u.sections.conversation,
  'assistant.web': w.section,
  'assistant.privacy': w.privacySection,
  downloads: w.downloads,
  storage: st.section,
  huggingface: w.hfSection,
  guides: w.guides,
  languages: w.languages,
  handsFree: b.handsFreeTitle,
  presence: u.sections.presence,
  audio: u.sections.audio,
  models: u.sections.models,
  localApi: c.tabAgents,
  'channels.telegram': ch.telegramSection,
  'channels.discord': ch.discordSection,
  stage: sp.section,
  owner: o.section,
  'owner.filter': o.filterSection,
  interface: ui.section,
};

const LABELS: Record<string, string> = {
  'assistant.provider': b.providerLabel,
  'assistant.local.model': u.localModel,
  'assistant.local.thinking': b.thinking,
  'assistant.voice': av.voiceLegend,
  'assistant.speak': c.speakAnswers,
  'assistant.language': b.language,
  'assistant.name': u.name,
  'assistant.nameSpellings': u.spellings,
  'assistant.acknowledgements': u.acknowledgements,
  'assistant.greeting': u.greeting,
  'assistant.interpreter': u.interpreter,
  'assistant.web': w.web,
  'assistant.privacy': w.privacyNames,
  'assistant.webSearchUrl': w.searchUrl,
  'huggingface.token': w.hfToken,
  'huggingface.importCliToken': w.hfImport,
  'downloads.maxGb': w.downloadsMax,
  'downloads.clear': w.downloadsClear,
  'storage.modelsFolder': st.folder,
  'storage.modelsLocation': st.location,
  'storage.restartNow': st.restart,
  'assistant.webSessions': w.webSessions,
  'assistant.forgetWebSessions': w.webSessionsForget,
  'assistant.voiceFollowsLanguage': w.voiceFollows,
  'guides.list': w.guidesList,
  'guides.openFolder': w.guidesOpenFolder,
  'languages.list': w.languagesList,
  'languages.openFolder': w.languagesOpenFolder,
  'handsFree.responsiveness': b.responsiveness,
  'handsFree.interruption': b.interruption,
  'handsFree.atLaunch': b.atLaunch,
  'handsFree.otherSounds': b.otherSounds,
  'presence.style': p.styleLabel,
  'stage.enabled': sp.enabled,
  'stage.surface': sp.surface,
  'stage.port': sp.port,
  'stage.token': sp.token,
  'stage.captions': sp.captions,
  'stage.showIgnored': sp.showIgnored,
  'stage.ignoredDetail': sp.ignoredDetail,
  'audio.inputDevice': strings.audio.input,
  'audio.outputDevice': strings.audio.output,
  'speechToText.model': u.sttModel,
  'voices.defaultModel': u.defaultVoiceModel,
  'models.audiocppBuild': strings.runtimes.setting,
  'localApi.enabled': a.switchLabel,
  'localApi.port': a.portLabel,
  'localApi.token': a.tokenLabel,
  'localApi.regenerateToken': a.regenerate,
  'channels.telegram.enabled': ch.telegramEnabled,
  'channels.telegram.botToken': ch.telegramBotToken,
  'channels.telegram.allowedUserId': ch.telegramAllowedUserId,
  'channels.telegram.chatId': ch.telegramChatId,
  'channels.telegram.testConnection': ch.telegramTest,
  'channels.voiceSummaries': ch.voiceSummaries,
  'channels.discord.enabled': ch.discordEnabled,
  'channels.discord.botToken': ch.discordBotToken,
  'channels.discord.allowedUserId': ch.discordAllowedUserId,
  'channels.discord.channelId': ch.discordChannelId,
  'channels.discord.testConnection': ch.discordTest,
  'owner.name': o.name,
  'owner.voicePrint': o.voicePrint,
  'assistant.voicePrint': o.assistantPrint,
  'owner.voiceGate': o.voiceGate,
  'owner.gateState': o.gateState,
  'owner.strictness': o.strictness,
  'owner.recordVoice': o.recordVoice,
  'owner.deleteVoicePrint': o.deleteVoicePrint,
  'init.replay': o.replay,
  'ui.language': ui.label,
};

const HOSTED_LABELS: Record<string, (kind: Hosted) => string> = {
  baseUrl: () => b.baseUrl,
  cliPath: () => b.cliPath,
  apiKey: (k) => (k === 'custom' ? b.apiKeyOptional : b.apiKey),
  testConnection: () => b.test,
  refreshModels: () => b.modelRefresh,
  model: () => b.model,
  effort: () => b.effort,
  privacy: (k) => b.privacyTitle(b.providerNames[k]),
  vision: () => b.vision,
};

const HELPS: Record<string, string | null> = {
  'assistant.name': u.nameHelp,
  'assistant.nameSpellings': u.spellingsHelp,
  'assistant.greeting': u.greetingHelp,
  'assistant.interpreter': u.interpreterHelp,
  'assistant.language': b.languageHint,
  'handsFree.interruption': b.interruptionHint,
  'handsFree.atLaunch': u.atLaunchHelp,
  'handsFree.otherSounds': u.otherSoundsHelp,
  'handsFree.responsiveness': null,
  'assistant.local.thinking': null,
  'localApi.port': a.portHint,
  'localApi.enabled': a.connectionLead,
  'channels.telegram.enabled': ch.telegramEnabledHelp,
  'channels.telegram.botToken': ch.telegramBotTokenHelp,
  'channels.telegram.allowedUserId': ch.telegramAllowedUserIdHelp,
  'channels.telegram.chatId': ch.telegramChatIdHelp,
  'channels.telegram.testConnection': ch.telegramTestHelp,
  'channels.voiceSummaries': ch.voiceSummariesHelp,
  'channels.discord.enabled': ch.discordEnabledHelp,
  'channels.discord.botToken': ch.discordBotTokenHelp,
  'channels.discord.allowedUserId': ch.discordAllowedUserIdHelp,
  'channels.discord.channelId': ch.discordChannelIdHelp,
  'channels.discord.testConnection': ch.discordTestHelp,
  'stage.enabled': sp.enabledHelp,
  'stage.surface': sp.surfaceHelp,
  'stage.captions': sp.captionsHelp,
  'stage.showIgnored': sp.showIgnoredHelp,
  'stage.ignoredDetail': sp.ignoredDetailHelp,
  'assistant.web': w.webHelp,
  'assistant.privacy': w.privacyNamesHelp,
  'assistant.webSearchUrl': w.searchUrlHelp,
  'huggingface.token': w.hfTokenHelp,
  'huggingface.importCliToken': w.hfImportHelp,
  'downloads.maxGb': w.downloadsMaxHelp,
  'storage.modelsFolder': st.folderHelp,
  'storage.restartNow': null,
  'assistant.webSessions': w.webSessionsHelp,
  'assistant.voiceFollowsLanguage': w.voiceFollowsHelp,
  'guides.list': w.guidesListHelp,
  'languages.list': w.languagesListHelp,
  'owner.name': o.nameHelp,
  'owner.voiceGate': o.voiceGateHelp,
  'owner.strictness': o.strictnessHelp,
  'owner.recordVoice': o.recordHelp,
  'init.replay': o.replayHelp,
  'ui.language': ui.help,
};

const HOSTED_HELPS: Record<string, string | null> = {
  baseUrl: b.baseUrlHint,
  cliPath: b.cliPathHint,
  apiKey: b.apiKeyHint,
  effort: b.effortHint,
  model: b.modelSpeedHint,
  vision: b.visionHint,
  testConnection: null,
  // Drawn in full by the Assistant tab (`PrivacyBlock`).
  privacy: null,
};

const sectionLabel = (s: SettingsSection) => SECTIONS[s.id] ?? s.label;

function entryLabel(e: SettingEntry): string {
  const h = hostedField(e.key);
  if (h && HOSTED_LABELS[h[1]]) return HOSTED_LABELS[h[1]](h[0]);
  const lang = /^assistant\.voiceFor\.(\w+)$/.exec(e.key)?.[1];
  if (lang) return w.voiceFor((strings.languageNames as Record<string, string>)[lang] ?? lang);
  return LABELS[e.key] ?? e.label;
}

/** `storage.modelsLocation`'s text, from its value. */
function locationHelp(v: ModelsLocation): string {
  const parts = [
    v.inDataFolder ? st.inDataFolder(v.now) : v.shared ? st.inSharedFolder(v.now) : st.inModelsFolder(v.now),
  ];
  if (v.freeBytes !== null) parts.push(st.free(String(Math.floor(v.freeBytes / 1e9))));
  if (v.last?.kind === 'moved') parts.push(st.moved(String(Math.round(v.last.bytes / 1e6))));
  if (v.last?.kind === 'refused') parts.push(st.refused(v.last.reason));
  if (v.pending) parts.push(st.pending);
  return parts.join(' ');
}

function entryHelp(e: SettingEntry): string | null {
  // State-dependent helps, in the UI language.
  if (e.key === 'storage.modelsLocation' && e.value && typeof e.value === 'object') {
    return locationHelp(e.value as unknown as ModelsLocation);
  }
  if (e.key === 'owner.gateState' && typeof e.value === 'string') {
    return (o.gateHelp as Record<string, string>)[e.value] ?? e.help;
  }
  if (e.key === 'assistant.voicePrint') {
    const m = /(\d{4}-\d{2}-\d{2})/.exec(e.help ?? '');
    return m ? o.assistantPrintOn(m[1]) : null;
  }
  if (e.key === 'owner.voicePrint') {
    const help = e.help ?? '';
    const m = /(\d{4}-\d{2}-\d{2})(?:, model (.+?)\.(?: |$))?/.exec(help);
    if (!m) return null;
    if (m[2] && help.includes('Kept while the filter is off')) return o.printKept(m[1], m[2]);
    return m[2] ? o.printOn(m[1], m[2]) : o.printWaiting(m[1]);
  }
  const h = hostedField(e.key);
  // A custom endpoint's models are unknown: nothing is recommended there.
  if (h && h[0] === 'custom' && h[1] === 'model') return null;
  const mine = h ? HOSTED_HELPS[h[1]] : HELPS[e.key];
  if (mine !== undefined) return mine;
  return locale === 'en' ? e.help : null;
}

const effortWord = (kind: string, level: string) =>
  kind === 'local'
    ? level === 'on'
      ? b.thinkingOn
      : b.thinkingOff
    : ((b.effortLevels as Record<string, string>)[level] ?? level);

function optionLabel(e: SettingEntry, o: SettingOption): string {
  const v = o.value;
  if (e.key === 'assistant.provider' && v) return (b.providerNames as Record<string, string>)[v] ?? o.label;
  if (e.key === 'assistant.local.thinking') {
    if (v === 'on') return b.thinkingOnHint;
    if (v === 'off') return b.thinkingOffHint;
    return b.effortDefault(b.thinkingOff);
  }
  const h = hostedField(e.key);
  if (h && h[1] === 'effort') {
    if (v === null) {
      const d = /\((.+)\)$/.exec(o.label)?.[1];
      return d ? b.effortDefault(effortWord(h[0], d)) : b.effortDefaultUnknown;
    }
    return effortWord(h[0], v);
  }
  if (e.key === 'assistant.voice' && v === null) return c.voiceAuto;
  if (e.key === 'assistant.voiceFollowsLanguage' && v) {
    return ({ask: w.voiceFollowsAsk, always: w.voiceFollowsAlways, never: w.voiceFollowsNever} as Record<string, string>)[v] ?? o.label;
  }
  if (e.key.startsWith('assistant.voiceFor.')) {
    if (v === null) return w.voiceForAuto;
    if (v === 'main') return w.voiceForMain;
  }
  // Each language in its own name; "follow the system" says which it gives.
  if (e.key === 'ui.language' && v === null) return ui.auto(LANGUAGE_AUTONYMS[osLocale()]);
  if (e.key === 'assistant.language' && v) return (strings.languageNames as Record<string, string>)[v] ?? o.label;
  if (e.key === 'handsFree.responsiveness' && v) {
    return (b.responsivenessNames as Record<string, string>)[v] ?? o.label;
  }
  if (e.key === 'handsFree.interruption' && v) {
    return (b.interruptionNames as Record<string, string>)[v] ?? o.label;
  }
  if (e.key === 'assistant.privacy' && v) return (w.privacyLevels as Record<string, string>)[v] ?? o.label;
  if (e.key === 'presence.style' && v) return (p.styles as Record<string, string>)[v] ?? o.label;
  if (e.key === 'stage.surface' && v) return (sp.surfaces as Record<string, string>)[v] ?? o.label;
  if (e.key === 'owner.strictness' && v) return (strings.owner.strictnessNames as Record<string, string>)[v] ?? o.label;
  if (e.key === 'owner.gateState' && v) return (strings.owner.gateNames as Record<string, string>)[v] ?? o.label;
  if (e.key === 'assistant.voicePrint' && v) {
    return (strings.owner.assistantPrintNames as Record<string, string>)[v] ?? o.label;
  }
  if (e.key === 'owner.voicePrint' && v) return v === 'present' ? strings.owner.recorded : strings.owner.notRecorded;
  if ((e.key === 'audio.inputDevice' || e.key === 'audio.outputDevice') && v === null) {
    return strings.audio.systemDefault;
  }
  return o.label;
}

function optionHint(o: SettingOption): string | null {
  switch (o.hintKey) {
    case 'settings.assistant.voice.fast':
      return c.voiceFast;
    case 'settings.assistant.voice.slow':
      return c.voiceSlow;
    case 'settings.assistant.voice.autoHint':
      return av.autoSub;
    case 'settings.device.fallback':
      return strings.audio.fallbackHint;
    case 'settings.effort.unverified':
      return b.effortUnverified;
    case 'settings.assistant.voiceFor.offersDefault':
      return w.voiceForOffersDefault;
    default: {
      // The model recommended for conversation, then its note if it has one.
      const rec = /^settings\.model\.recommended(?:\.(\w+))?$/.exec(o.hintKey ?? '');
      if (rec) {
        const note = rec[1] && rec[1] in b.modelNotes ? b.modelNotes[rec[1] as keyof typeof b.modelNotes] : null;
        return note ? `${b.modelRecommended} · ${note}` : b.modelRecommended;
      }
      // A model's note ("Fastest for quick answers"), in the UI language.
      const note = /^settings\.model\.notes\.(\w+)$/.exec(o.hintKey ?? '')?.[1];
      if (note && note in b.modelNotes) return b.modelNotes[note as keyof typeof b.modelNotes];
      // The responsiveness durations are in the names already.
      if (o.labelKey?.startsWith('settings.handsFree.responsiveness.')) return null;
      return o.hint;
    }
  }
}

/**
 * The document's reasons in the UI language. Two codes are shared by
 * settings that say different things: `files` (the guides, the language
 * corrections) and `no-voice-print` (record it first, nothing to delete),
 * so the setting's key decides there.
 */
const REASONS: Record<string, string> = {
  'no-voice': u.reasons['no-voice'],
  'first-run': st.firstRun,
  'main-language': u.reasons['main-language'],
  automatic: u.reasons.automatic,
  'page-bar': u.reasons['page-bar'],
  'recorded-by-voice': u.reasons['recorded-by-voice'],
  state: u.reasons.state,
  'channel-config': ch.missingConfig,
};

const KEYED_REASONS: Record<string, string> = {
  'guides.list': u.reasons['guides-files'],
  'languages.list': u.reasons['language-files'],
  'owner.voiceGate': u.reasons['record-first'],
  'owner.deleteVoicePrint': u.reasons['no-print'],
};

function reasonText(r: SettingReason, key?: string): string {
  if (key && KEYED_REASONS[key] && (r.code === 'files' || r.code === 'no-voice-print')) return KEYED_REASONS[key];
  if (REASONS[r.code]) return REASONS[r.code];
  const missing = b.missing as Record<string, string>;
  if (missing[r.code]) return capitalise(missing[r.code]);
  const errors = c.errors as Record<string, string>;
  if (r.code.startsWith('cli-') && errors[r.code]) return errors[r.code];
  switch (r.code) {
    case 'not-installed':
      return u.notInstalled;
    case 'model-not-installed':
      return capitalise(c.voiceNotInstalled);
    case 'not-applicable':
      return u.notApplicable;
    case 'nothing-leaves':
      return b.privacyLocal;
    case 'regenerate-only':
      return u.regenerateOnly;
    case 'generated':
      return sp.tokenGenerated;
    default:
      return r.message;
  }
}

/** The question before a change; `subject` names the chosen option. */
function confirmText(cf: SettingConfirm, subject: string): ConfirmText {
  if (/^settings\.assistant\.\w+\.apiKey\.confirm$/.test(cf.key)) {
    return {title: b.apiKeyClearTitle, body: b.apiKeyClearBody, label: b.apiKeyClear, danger: true};
  }
  switch (cf.key) {
    case 'settings.assistant.voice.confirmSlow':
      return {title: c.slowVoiceTitle(subject), body: c.slowVoiceBody, label: c.slowVoiceConfirm, danger: false};
    case 'settings.localApi.enabled.confirm':
      return {title: u.confirmTitle, body: u.localApiConfirm, label: u.confirm, danger: false};
    case 'settings.init.replay.confirm':
      return {title: o.replay, body: o.replayConfirm, label: o.replay, danger: false};
    case 'settings.assistant.forgetWebSessions.confirm':
      return {title: w.webSessionsForgetTitle, body: w.webSessionsForgetBody, label: w.webSessionsForgetConfirm, danger: true};
    case 'settings.storage.restartNow.confirm':
      return {title: st.restartTitle, body: st.restartBody, label: st.restartConfirm, danger: false};
    case 'settings.downloads.clear.confirm':
      return {title: w.downloadsClearTitle, body: w.downloadsClearBody, label: w.downloadsClearConfirm, danger: true};
    case 'settings.localApi.regenerateToken.confirm':
      return {title: a.regenerateTitle, body: a.regenerateBody, label: a.regenerateConfirm, danger: true};
    default:
      return {title: u.confirmTitle, body: cf.message, label: u.confirm, danger: false};
  }
}

return {sectionLabel, entryLabel, entryHelp, optionLabel, optionHint, reasonText, confirmText};
}
const defaults = settingTexts(strings, locale);
export const sectionLabel = defaults.sectionLabel;
export const entryLabel = defaults.entryLabel;
export const entryHelp = defaults.entryHelp;
export const optionLabel = defaults.optionLabel;
export const optionHint = defaults.optionHint;
export const reasonText = defaults.reasonText;
export const confirmText = defaults.confirmText;
