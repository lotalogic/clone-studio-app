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
 * IPC contract between the React UI and the Rust backend.
 *
 * This file is the single source of truth: the Tauri command layer in
 * `src-tauri/src` must implement exactly these commands and events. Command
 * arguments are camelCase here and snake_case in Rust (Tauri converts them).
 * Every command rejects with a human-readable string on failure.
 */
import {invoke as tauriInvoke} from '@tauri-apps/api/core';
import {listen as tauriListen, type UnlistenFn} from '@tauri-apps/api/event';
import {isTauri} from './env';

// Outside Tauri (plain browser, `npm run dev`) every command and event goes to
// an in-memory mock so the UI can be built and checked without the backend.
// The mock is loaded lazily so it stays out of the code path in the app.
const loadMock = () => import('./mock');

const invoke = async <T>(cmd: string, args?: Record<string, unknown>) =>
  isTauri
    ? tauriInvoke<T>(cmd, args)
    : (await loadMock()).mockInvoke<T>(cmd, args ?? {});

const listen = async <T>(
  event: string,
  handler: (e: {payload: T}) => void,
): Promise<UnlistenFn> =>
  isTauri
    ? tauriListen<T>(event, handler)
    : (await loadMock()).mockListen<T>(event, (payload) => handler({payload}));

// ---------------------------------------------------------------- state

/** OmniVoice language id (ISO 639-1 when it exists), e.g. "fr". */
export type LanguageId = string;

export interface Settings {
  /** null = system default device. */
  inputDeviceId: string | null;
  outputDeviceId: string | null;
  /**
   * The voice used by the last `generateSpeech`, to preselect it next time.
   * It may no longer exist: check it against `listVoices`.
   */
  lastVoiceId: string | null;
  /**
   * The model to preselect in "New voice": the model of the last voice
   * created, or the one chosen with `setDefaultTtsModel`, whichever came
   * last. null until either happens; it may no longer be installed.
   */
  lastModelId: ModelId | null;
  /**
   * The voice the assistant speaks with (absent from older builds): its
   * model is the current voice model, listed first where models are offered.
   */
  assistantVoiceId?: string | null;
  /**
   * The speech-to-text model chosen with `selectSttModel`; null until then
   * (the default model). Informative only: the model really in use is the
   * one with `active: true` in `listSttModels`, which falls back to another
   * installed model when this one is gone.
   */
  sttModelId: SttModelId | null;
  /**
   * The local API (MCP server for agents) is switched on. false by default.
   * Whether it really runs: `getLocalApiStatus`.
   */
  localApiEnabled: boolean;
  /** Its port, 1024 to 65535; 47615 until changed with `setLocalApiPort`. */
  localApiPort: number;
  /**
   * "Rejouer l'initialisation" asked for the setup wizard again (interface
   * language, models, audio check) before the stage's first-run steps;
   * `finishSetupWizard` clears it.
   */
  initWizard: boolean;
  /**
   * The setup wizard's assistant page was answered "Non, pas maintenant":
   * no microphone at launch, no greeting, no first-run assistant steps by
   * themselves. Opening the Assistant lifts it (`setAssistantDeclined`).
   */
  assistantDeclined: boolean;
}

export interface SetupStatus {
  zonosModelReady: boolean;
  pythonEnvReady: boolean;
  omnivoiceModelReady: boolean;
  /**
   * The active speech-to-text model is installed. On a first run that is the
   * default model, which `runSetup` installs.
   */
  whisperModelReady: boolean;
  /** Some voice model is installed (ZONOS3-Mini, OmniVoice, Kokoro…). */
  voiceModelReady: boolean;
  /**
   * The model setup installs on a machine with none (the first-voice
   * policy when the language is not known: Qwen3-TTS where this machine
   * runs it on its graphics card, else ZONOS3-Mini with the default voices
   * shipped with the app), and its download in bytes.
   */
  voiceModelName: string;
  voiceModelBytes: number;
  /**
   * The same model with its licence line. Absent from a backend older than
   * the speaker-model step (the page then reads the licence itself).
   */
  voiceModel?: SetupModel;
  /**
   * The default model's id per interface language where it differs from
   * `voiceModel` (the rules of `tts-models/first-voice.json`: the language
   * and this machine's graphics). `runSetup` without a model installs the
   * same for the language it is given.
   */
  voiceModelByLanguage?: Record<string, string>;
  /** Offered instead when the voice model cannot be installed (Kokoro). */
  fallbackVoiceModel?: SetupModel;
  /**
   * Every model the wizard may install first: the policy's first, then
   * ZONOS3-Mini, then the catalogue's first-run entries (Kokoro, Pocket TTS).
   * `runSetup(language, id)` installs another than the first.
   */
  voiceModelCandidates?: SetupModel[];
  /**
   * The first-run candidate that is installed, when one is: the install
   * page names it and offers its voices, whatever it would have installed.
   */
  installedVoiceModel?: SetupModel | null;
  /** The speaker model (CAM++) is installed, or the build has none. */
  speakerModelReady?: boolean;
  /** The speaker model setup installs; null when the build has none. */
  speakerModel?: SetupModel | null;
  /**
   * NVIDIA Sortformer (voice isolation's diarizer: overlapping voices) is
   * installed. Absent from a backend older than the "Audio tools" step.
   */
  diarizerModelReady?: boolean;
  /** Sortformer as the install page lists it; absent from an older backend. */
  diarizerModel?: SetupModel;
}

/** A model the install page lists, with its licence. */
export interface SetupModel {
  id: string;
  name: string;
  bytes: number;
  /** A voice model: the program that runs it (`listRuntimes` has its row). */
  runtime?: RuntimeId;
  /**
   * The part of `bytes` that is that runtime, counted whether or not it is
   * in place: the wizard's total takes the runtime's row instead.
   */
  runtimeBytes?: number;
  /** SPDX id of the weights' licence. */
  licence: string;
  /** The code's licence, when it differs. */
  codeLicence: string | null;
  licenceUrl: string | null;
  /**
   * A model with one component per language (Pocket TTS): what one language
   * takes with its ready-made voices, instead of `bytes` (every language).
   */
  bytesPerLanguage?: number;
  /** It clones only with its gated files: a Hugging Face token is needed. */
  cloningNeedsToken?: boolean;
  /** It clones at all (absent for the non-voice models). */
  clones?: boolean;
  /** It does not fit this computer's memory: a warning, never a refusal. */
  tooLarge?: TooLarge;
  /**
   * Offered in the wizard's list of other voice models ("Others"), where it
   * speaks the wizard's language, instead of as a line of its own.
   */
  others?: boolean;
  /** The languages it speaks (ISO 639-1); absent: any language. */
  languages?: string[];
  /** The memory it needs once loaded, when its catalogue entry says. */
  memoryBytes?: number;
  /** How it would run on this computer (voice models). */
  support?: ModelSupport;
}

/**
 * How a voice model would run on this computer, from what its catalogue
 * entry declares, the runtime its engine has for the platform and the
 * graphics adapter found. A fact, never a refusal.
 */
export interface ModelSupport {
  /**
   * `gpu`: on the graphics adapter, with `backend`; `cpu`: on the processor
   * only here (slower); `no-runtime`: nothing runs it on this platform yet;
   * `unknown`: the entry does not say.
   */
  runs: 'gpu' | 'cpu' | 'no-runtime' | 'unknown';
  /** `metal`, `vulkan` or `cuda`, when `runs` is `gpu`. */
  backend?: string;
  /** The graphics backends the entry declares, whatever the machine. */
  gpuBackends: string[];
  /** The entry declares it runs on the processor alone. */
  cpu: boolean;
  /** Dedicated video memory it holds on an adapter, when the entry says. */
  gpuBytes?: number;
  /** The adapter found has less dedicated memory than that. */
  gpuMemoryShort?: boolean;
  /** Where the entry's hardware facts come from (English). */
  note?: string;
  /**
   * The runtime build the app uses on this computer is pinned but was never
   * run on such a machine (audio.cpp's CUDA, Metal and Linux builds).
   */
  runtimeUntested?: boolean;
}

/** A model does not fit this computer: what it needs and what the machine has. */
export interface TooLarge {
  needBytes: number;
  availableBytes: number | null;
  totalBytes: number | null;
}

export interface AppState {
  settings: Settings;
  setup: SetupStatus;
}

export const getAppState = () => invoke<AppState>('get_app_state');
/**
 * The assistant is in use and its brain can answer (not declined in the
 * wizard; a local model installed and selected, a hosted provider with its
 * key and model, or a vendor CLI not known to be unusable): the backend's
 * one predicate, also behind the microphone at launch and the greeting.
 * The window opens on the Assistant at launch when it holds.
 */
export const getAssistantReady = () => invoke<boolean>('get_assistant_ready');

// ---------------------------------------------------------------- models

/**
 * A voice model: the engine that clones a voice and speaks with it. A voice
 * belongs to the model that created it (the profiles are not compatible), so
 * the model is chosen when a voice is created and never at generation.
 */
export type BuiltInModelId = 'omnivoice' | 'zonos3-mini';
/**
 * The built-in ids, or the id of a model described by a manifest shipped
 * with the app ("kokoro", "chatterbox-mtl", "qwen3-tts-audiocpp"). The
 * backend refuses any id it does not know.
 */
export type ModelId = string;

export interface ModelInfo {
  id: ModelId;
  /** Product name, e.g. "OmniVoice". Not translated. */
  name: string;
  /** The program that runs it, from its engine kind (`listRuntimes`). */
  runtime?: RuntimeId;
  /** Ready to clone and generate. OmniVoice is installed by `runSetup`. */
  installed: boolean;
  /** Size of a full install in bytes (weights and runtime), for display. */
  installBytes: number;
  /**
   * The part of `installBytes` that is its runtime (an estimate, counted
   * whether or not it is in place): the window counts instead what the
   * runtime's row still downloads (`runtimeRemaining`).
   */
  runtimeBytes?: number;
  /**
   * False when the weights' licence forbids commercial use (OmniVoice is
   * CC-BY-NC). The UI says so next to the model.
   */
  commercialUse: boolean;
  /** SPDX id of the weights' licence, e.g. "CC-BY-NC-4.0", "Apache-2.0". */
  license: string;
  /**
   * Whether cloning uses the text of the reference take. When false the
   * transcript step is skipped and `createVoice` takes `reference: null`.
   */
  needsTranscript: boolean;
  /** Voice languages the model can speak, among those the app offers. */
  languages: LanguageId[];
  /** Builds voices from a recording; false: ready-made (preset) voices only. */
  clones: boolean;
  /** How many preset voices it offers (`getModelDetails` lists them). */
  presetCount: number;
  /** One English sentence from its catalogue entry (the UI has its own,
   * translated, for some models). */
  description: string | null;
  /** A manifest model: `removeModel` can delete it. */
  removable: boolean;
  /**
   * It can make a voice from a written description: where that is stated
   * (English), whether a trial checked it, whether the app offers it (the
   * New voice flow's designed voices).
   */
  voiceDesign?: VoiceDesign;
  /**
   * A model with one component per language (Pocket TTS): the languages
   * installed. Absent otherwise. `clones` then says whether its cloning
   * parts are installed.
   */
  languagesInstalled?: LanguageId[];
  /** Such a model: the languages the next `installModel` takes. */
  installLanguages?: LanguageId[];
  /** Such a model: the next install takes its (gated) cloning parts. */
  installCloning?: boolean;
  /**
   * Some of its files are gated on Hugging Face: upstream's terms (verbatim,
   * English) and the page where the user accepts them.
   */
  gate?: {terms: string; url: string};
  /** It clones, but its cloning parts need a Hugging Face token (not set). */
  cloningNeedsToken?: boolean;
  /** Offered by the first-run wizard as a first voice model. */
  firstRun?: boolean;
  /** An entry of the user's catalogue (`<data>/catalogue/<id>/entry.toml`),
   * not shipped with the app. */
  userEntry?: boolean;
  /**
   * Whether it can clone now, and if not what is missing: from what its
   * catalogue entry declares and what is installed (never from its id).
   */
  cloning?: CloneState;
  /** It does not fit this computer's memory now: a warning, never a refusal. */
  tooLarge?: TooLarge;
  /** How it would run on this computer: graphics backend, processor only, or no runtime. */
  support?: ModelSupport;
  /** Offered by the first-run wizard in its list of other models. */
  firstRunOthers?: boolean;
}

/** `ModelInfo.cloning`: a model's cloning, ready or what it needs. */
export type CloneState =
  | {state: 'ready'}
  /** `component` (the model, or its cloning parts) to install: `bytes`. */
  | {state: 'needs-install'; component: 'model' | 'cloning'; bytes: number}
  /** Gated cloning parts, no Hugging Face token: `page` to accept the terms. */
  | {state: 'needs-token'; page: string; bytes: number}
  /** The Hub refused the token for them (terms not accepted on `page`). */
  | {state: 'needs-terms'; page: string}
  | {state: 'not-supported'};

/** The model's entry declares cloning (ready now or once completed). */
export const clonesOnceComplete = (m: {clones: boolean; cloning?: CloneState}) =>
  m.clones || (m.cloning !== undefined && m.cloning.state !== 'not-supported');

/**
 * Shows the Assistant's settings at `section` (`huggingface`: the token),
 * on the user's click.
 */
export const showSettingsSection = (section: string) =>
  invoke<void>('show_settings_section', {section});

/** Every model the app knows, installed or not, in display order. */
export const listModels = () => invoke<ModelInfo[]>('list_models');

/**
 * One folder of the user's model catalogue (`<data>/catalogue/<id>/`), as
 * read when the app started: a valid entry is also in `listModels`
 * (`userEntry`); an invalid one is ignored, with why.
 */
export interface UserCatalogueEntry {
  /** The folder's name (the entry's id when valid). */
  id: string;
  /** The entry's folder, absolute. */
  path: string;
  valid: boolean;
  /** Why it is not used (English, technical: shown as is). */
  reason?: string;
  /** Its product name, when it could be read. */
  name?: string;
  /** The shipped model whose adapter it reuses, when it could be read. */
  adapter?: string;
}

/** The user's catalogue entries, valid and invalid. */
export const listUserCatalogue = () => invoke<UserCatalogueEntry[]>('list_user_catalogue');

// ---------------------------------------------------------------- runtimes

/**
 * The programs the models run in, shared by several models:
 * - `audiocpp`: audio.cpp's server, upstream's release build for this
 *   computer, installed in the background at each launch where it is
 *   missing or is not the build wanted (the build is a user setting,
 *   `models.audiocppBuild`);
 * - `zonos-server`: ZONOS3-Mini's native server, in the app's bundle, put
 *   in place by the model's install (a dependency);
 * - `chatterbox-cpp`: chatterbox.cpp's server, downloaded by its model's
 *   install (a dependency);
 * - `python`: uv, a managed Python and one environment per model, with
 *   each model (their size is in the model's);
 * - `transcribe-cpp`: speech-to-text, linked into the app;
 * - `llama-cpp`: the assistant's local model server, with the first local
 *   model.
 */
export type RuntimeId =
  | 'audiocpp'
  | 'zonos-server'
  | 'chatterbox-cpp'
  | 'python'
  | 'transcribe-cpp'
  | 'llama-cpp';

/**
 * - `in-app`: linked into the app; `bundled`: in its bundle, copied with
 *   the model;
 * - `installing`: downloading now (`downloadedBytes` of `totalBytes`);
 * - `to-download`: not in place, or not the build wanted;
 * - `with-model`: downloaded with the first model that needs it;
 * - `failed`: the last install failed (`error`), tried again at the next
 *   launch; `unavailable`: nothing is published for this platform.
 */
export type RuntimeState =
  | 'in-app'
  | 'bundled'
  | 'installed'
  | 'installing'
  | 'to-download'
  | 'with-model'
  | 'failed'
  | 'unavailable';

export interface RuntimeInfo {
  id: RuntimeId;
  /** Product name, not translated. */
  name: string;
  /** The pinned release (`v0.9.7`, `b12588`), `local` for a developer's build. */
  version: string | null;
  /** `cuda`, `vulkan`, `metal`, or `cpu` (the processor): what it runs on here, or will. */
  backend: string | null;
  /** Upstream's name for the build, when it has several. */
  variant: string | null;
  /** That build is pinned but was never run on this kind of computer. */
  untested?: boolean;
  /** On disk when installed, else what it downloads; null: in each model's size. */
  bytes: number | null;
  state: RuntimeState;
  /** When it arrives. */
  delivery: 'in-app' | 'bundled' | 'at-launch' | 'with-model';
  /** What it serves. */
  purpose: 'voices' | 'speech-to-text' | 'assistant';
  downloadedBytes?: number;
  totalBytes?: number;
  /** Why the last install failed (English). */
  error?: string;
  /** The voice models it runs. */
  models: ModelId[];
  /**
   * An install dependency of the models it runs (`zonos-server`,
   * `chatterbox-cpp`): installed by their install, shown on their lines
   * rather than in "Common".
   */
  dependency?: boolean;
  /** audio.cpp only: the builds to choose from. */
  builds?: AudiocppBuilds;
}

export interface AudiocppBuilds {
  /** The setting in effect: `auto`, a build id, or `cpu` (processor only). */
  choice: string;
  /** The stored value names no build of this platform: automatic is used. */
  choiceUnknown?: boolean;
  /** The build automatic picks here (builds that failed here passed over). */
  detected: string | null;
  detectedBackend: string | null;
  options: AudiocppBuildOption[];
  /**
   * The installed build's graphics backend (`refusedBackend`) found no
   * device on this computer: its voice models run on the processor.
   */
  refused?: boolean;
  refusedBackend?: string;
}

export interface AudiocppBuildOption {
  /** The setting's value: a build id, or `cpu`. */
  value: string;
  variant: string;
  backend: string;
  /** What choosing it downloads (nothing for `cpu` over the same build in place). */
  bytes: number;
  untested?: boolean;
  /** This computer does not meet its needs: expected to fail and run on the processor. */
  unsuited?: boolean;
  /** Its graphics backend already failed on this computer. */
  refused?: boolean;
}

/** Event `runtime://progress`: a runtime downloading outside a model's install. */
export interface RuntimeProgress {
  runtime: RuntimeId;
  downloadedBytes: number;
  totalBytes: number;
}

/** The runtimes: audio.cpp, the other voice runtimes, speech-to-text, the assistant's. */
export const listRuntimes = () => invoke<RuntimeInfo[]>('list_runtimes');

export const onRuntimeProgress = (cb: (p: RuntimeProgress) => void) =>
  listen<RuntimeProgress>('runtime://progress', (e) => cb(e.payload));

/** Event `runtimes://changed`: such an install started, ended or failed. */
export const onRuntimesChanged = (cb: (list: RuntimeInfo[]) => void) =>
  listen<RuntimeInfo[]>('runtimes://changed', (e) => cb(e.payload));

/**
 * Chooses the audio.cpp build (`auto`, a build id of `AudiocppBuilds.options`,
 * or `cpu`): the user's setting `models.audiocppBuild`, through the settings
 * document. The chosen build is installed at once in the background
 * (`runtime://progress`, then `runtimes://changed`), its voice model
 * stopped meanwhile; a build that fails to find its device here runs on the
 * processor and the row says so.
 */
export const setAudiocppBuild = (value: string) =>
  updateSettings({'models.audiocppBuild': value});

/** The authoritative voice model list after an install or removal, including approvals on the stage. */
export const onVoiceModelsChanged = (cb: (models: ModelInfo[]) => void) =>
  listen<ModelInfo[]>('voice-models://changed', (e) => cb(e.payload));

export type {InstallationStatus, InstallationPhase} from './installation';
import type {InstallationStatus} from './installation';

/** The shared model install slot. Includes installs approved on the assistant stage. */
export const getInstallationStatus = () => invoke<InstallationStatus | null>('get_installation_status');
export const onInstallationStatus = (cb: (s: InstallationStatus) => void) =>
  listen<InstallationStatus>('installation://status', (e) => cb(e.payload));

/** Event `model://progress` while `installModel` runs. */
export interface ModelProgress {
  model: ModelId;
  /** Byte counters over the whole install, when known; null otherwise. */
  downloadedBytes: number | null;
  totalBytes: number | null;
  /** Short log line; English. */
  message: string | null;
}

/**
 * Downloads and installs a model that `runSetup` did not install. Resolves
 * with the updated list. Safe to call again: downloads resume. After
 * `cancelModelInstall` it rejects with exactly the string `'cancelled'`.
 * Rejects at once if an install is already running.
 */
export const installModel = (id: ModelId, languages?: LanguageId[]) =>
  invoke<ModelInfo[]>('install_model', {id, languages: languages ?? null});
export const cancelModelInstall = () => invoke<void>('cancel_model_install');

export const onModelProgress = (cb: (p: ModelProgress) => void) =>
  listen<ModelProgress>('model://progress', (e) => cb(e.payload));

/**
 * Sets `settings.lastModelId`: the voice model "New voice" preselects. Any
 * model is accepted, installed or not. `createVoice` still overwrites it with
 * the model of each voice it creates.
 */
export const setDefaultTtsModel = (id: ModelId) =>
  invoke<void>('set_default_tts_model', {id});

/**
 * Removes a manifest model (`removable`): its files, its own Python
 * environment, its process. The voices made with it stay, silent until it
 * is installed again. Rejects for the built-in models, for the model of the
 * assistant's voice, and while an install runs. Resolves with the list.
 */
export const removeModel = (id: ModelId) => invoke<ModelInfo[]>('remove_model', {id});

/** A preset voice of a manifest model (from its manifest). */
export interface PresetVoice {
  id: string;
  name: string;
  /** ISO 639-1. */
  language: string;
  gender: string | null;
  /** Upstream's note (quality grade...). */
  note: string | null;
  /** The voice's own licence (SPDX, or "unknown"), when the model says. */
  licence?: string | null;
  /** Where it comes from, to credit it. */
  credit?: string | null;
  /** Upstream's default voice for its language. */
  language_default?: boolean;
}

/**
 * What a voice model can do, from its manifest (built-in models: from the
 * registry). Field names are snake_case: the same object `describe_models`
 * gives the assistant.
 */
/** What the catalogue says of a model's voice design. */
export interface VoiceDesign {
  source: string;
  verified: boolean;
  offered: boolean;
}

export interface VoiceModelFacts {
  description: string | null;
  clones: boolean;
  needs_transcript: boolean;
  reference_secs: [number, number] | null;
  languages: string[];
  streaming: boolean;
  speed_control: boolean;
  style_controls: string[];
  watermark: boolean;
  licence_code: string | null;
  licence_code_url: string | null;
  licence_weights_url: string | null;
  commercial_use: boolean;
  licence_notice: string | null;
  upstream: string[];
  presets: PresetVoice[];
  family: {name: string; offers: string; download_bytes: number | null; manifest: string | null; url: string}[];
  voice_design?: VoiceDesign;
  download_bytes: number | null;
  environment_bytes_estimate: number | null;
  residency: 'light' | 'like-omnivoice';
  sample_rate: number | null;
}

export interface ModelDetails {
  id: ModelId;
  facts: VoiceModelFacts;
  /** A manifest model: where its files and environment are, and their size now. */
  paths: {modelDir: string; envDir: string; modelBytes: number; envBytes: number} | null;
}

export const getModelDetails = (id: ModelId) => invoke<ModelDetails>('get_model_details', {id});

/**
 * Adds one of a model's preset voices to the voices (`source.kind` =
 * `'preset'`). Nobody is cloned: no consent step. The model must be installed.
 */
export const addPresetVoice = (model: ModelId, preset: string, name: string | null) =>
  invoke<Voice>('add_preset_voice', {model, preset, name});

/** Plays a preset's sample (generated on first listen, then cached). */
export const previewPresetVoice = (model: ModelId, preset: string) =>
  invoke<void>('preview_preset_voice', {model, preset});

// ------------------------------------------------------- speech-to-text models

/**
 * A speech-to-text model: one file, transcribing dictation and reference
 * takes. Several can be installed; exactly one is active (used by every
 * transcription). Ids are stable strings defined by the backend's registry,
 * e.g. "whisper-large-v3-turbo-q5_0"; new models appear without a contract
 * change.
 */
export type SttModelId = string;

/**
 * The model architecture: OpenAI Whisper (a whisper.cpp `.bin` file), or a
 * GGUF file of NVIDIA Parakeet TDT, NVIDIA Nemotron 3.5 ASR, Qwen3-ASR,
 * Voxtral, Cohere Transcribe, Granite Speech or Canary-Qwen. All run
 * in the app process through transcribe.cpp.
 */
export type SttFamily = 'whisper' | 'parakeet' | 'qwen3-asr' | 'voxtral' | 'nemotron'
  | 'cohere' | 'granite' | 'canary-qwen';

/**
 * The Whisper size the model derives from, as in its name, smallest first.
 * large-v3-turbo is large-v3 with a pruned decoder: `large`.
 */
export type SttSizeClass = 'base' | 'small' | 'medium' | 'large';

/**
 * A behaviour measured on a speech-to-text model that the user should know
 * before choosing it (`SttCaution` in cs-engine), declared by its entry.
 * `may-answer`: it can reply to what was said instead of transcribing it.
 */
export type SttCaution = 'may-answer';

export interface SttModelInfo {
  id: SttModelId;
  /** Product name, e.g. "Whisper large-v3-turbo q5_0". Not translated. */
  name: string;
  family: SttFamily;
  /** Where the file comes from: Hugging Face repo, path in it, commit. */
  repo: string;
  file: string;
  revision: string;
  /** Size of the file in bytes: the download, and the space on disk. */
  bytes: number;
  /** SHA-256 the download is checked against, when known. */
  sha256: string | null;
  /** SPDX id of the weights' licence, e.g. "MIT", "CC-BY-4.0". */
  license: string;
  /**
   * The credit the licence requires (CC-BY): show it with the model. English,
   * not translated (names, links, licence). null when nothing is required.
   */
  attribution: string | null;
  /**
   * null: multilingual (Whisper's ~99 languages). Otherwise the only
   * languages the model was made for (a fine-tuned model, or Parakeet's 25
   * European languages). Descriptive: nothing is refused on that basis.
   */
  languages: LanguageId[] | null;
  /**
   * The languages the model was trained or fine-tuned specifically for, per
   * its upstream card (the French fine-tunes: ["fr"]). Empty: a general
   * model. A fact, never an accuracy claim.
   */
  optimisedFor: LanguageId[];
  /** Behaviours measured on it; absent when there are none. */
  cautions?: SttCaution[];
  /**
   * true: the transcription follows the language passed to it (Whisper).
   * false: the model detects the language itself and ignores the one passed
   * (Parakeet), so a very short clip may come out in another language, often
   * English. The UI says so; nothing else changes.
   */
  forcesLanguage: boolean;
  /** null: not a Whisper model. */
  sizeClass: SttSizeClass | null;
  /**
   * ggml quantisation of the file, e.g. "q5_0", "q5_1", "q8_0"; null for
   * full precision (f16). A quantised file is smaller; whether it is faster
   * or less accurate on this machine is not claimed here.
   */
  quantization: string | null;
  /** The file is on disk, complete. */
  installed: boolean;
  /** Used by every transcription. Exactly one model is active. */
  active: boolean;
  /** The model `runSetup` installs and that is active until another is chosen. */
  isDefault: boolean;
}

/**
 * Every speech-to-text model the app knows, installed or not, in display
 * order (by size, then precision). The UI shows no accuracy or speed claim:
 * the backend has none.
 */
export const listSttModels = () => invoke<SttModelInfo[]>('list_stt_models');

/**
 * Event `stt-model://progress` while `installSttModel` runs. A separate event
 * from `model://progress` because `model` is not a `ModelId`.
 */
export interface SttModelProgress {
  model: SttModelId;
  /** Bytes of the model's file. The first event counts what a resumed
   * download already has. */
  downloadedBytes: number | null;
  totalBytes: number | null;
  /** The file being fetched; English. */
  message: string | null;
}

/**
 * Downloads a speech-to-text model (resumable, checked against its SHA-256)
 * and resolves with the updated list. Installing does not select it. Resolves
 * at once if it is installed. Shares the install slot with `installModel`: it
 * rejects at once while any model install or `runSetup` runs, and
 * `cancelModelInstall` cancels it (then it rejects with exactly
 * `'cancelled'`; the partial download is kept and resumes next time).
 */
export const onSttModelsChanged = (cb: (list: SttModelInfo[]) => void) =>
  listen<SttModelInfo[]>('stt-models://changed', (e) => cb(e.payload));

export const installSttModel = (id: SttModelId) =>
  invoke<SttModelInfo[]>('install_stt_model', {id});

export const onSttModelProgress = (cb: (p: SttModelProgress) => void) =>
  listen<SttModelProgress>('stt-model://progress', (e) => cb(e.payload));

/**
 * Deletes a speech-to-text model's file (and any partial download) and
 * resolves with the updated list. Rejects for the active model ("…is the
 * speech-to-text model in use…"), for the only installed one, and while
 * `runSetup` or a model install runs. Removing a model that is not installed
 * succeeds.
 */
export const removeSttModel = (id: SttModelId) =>
  invoke<SttModelInfo[]>('remove_stt_model', {id});

/**
 * Makes `id` the model every transcription uses, saves it as
 * `settings.sttModelId`, and resolves with the updated list. Rejects if the
 * model is unknown or not installed. The previous model is freed from memory
 * at once (after a transcription in progress); the next transcription loads
 * the new one, so it reports a `loadSecs`.
 */
export const selectSttModel = (id: SttModelId) =>
  invoke<SttModelInfo[]>('select_stt_model', {id});

/** What a transcription heard, with which model, and how long it took. */
export interface Transcription {
  /** The active model at the time. */
  modelId: SttModelId;
  /**
   * Trimmed text; '' when nothing usable was recognised (silence, noise, or
   * only an annotation such as "[BLANK_AUDIO]").
   */
  text: string;
  /** Duration of the audio transcribed (the clip as sent to the model). */
  audioSecs: number;
  /**
   * Seconds spent loading the model when this call had to load it (first use,
   * or after `selectSttModel`); null when it was already in memory.
   */
  loadSecs: number | null;
  /** Inference time, model load excluded. */
  transcribeSecs: number;
}

// ---------------------------------------------------------------- setup

/**
 * `speaker-model` (CAM++, telling the owner's voice from others) and
 * `diarizer-model` (NVIDIA Sortformer, overlapping voices for voice
 * isolation) are optional: a failure is reported on its step and
 * `runSetup` still resolves.
 */
export type SetupStep = 'voice-model' | 'whisper-model' | 'speaker-model' | 'diarizer-model';
export type StepStatus = 'pending' | 'running' | 'done' | 'error';

/** Event `setup://progress`, emitted for each step while setup runs. */
export interface SetupProgress {
  step: SetupStep;
  status: StepStatus;
  /** Byte counters when known (model downloads); null otherwise. */
  downloadedBytes: number | null;
  totalBytes: number | null;
  /** Short log line or error message. */
  message: string | null;
}

/**
 * Installs whatever is missing (the first voice model, ZONOS3-Mini, on a
 * machine with none; the active speech-to-text model: the default one on a
 * first run; the speaker model CAM++; Sortformer), then on a machine with no voice
 * gives the assistant the first-voice policy's voice for `language` (the
 * interface language the wizard is shown in), English when that language
 * has none. `voiceModel`: the fallback's id (`SetupStatus.fallbackVoiceModel`,
 * Kokoro) to install it instead of ZONOS3-Mini.
 * Resolves when the essential steps are done (the speaker model's failure
 * shows on its step only); rejects on the first failing essential step.
 * Safe to call again: finished steps are skipped and downloads resume.
 * After `cancelSetup` it rejects with exactly the string `'cancelled'`.
 * Rejects at once if a setup is already running.
 */
export const runSetup = (
  language?: string,
  voiceModel?: string,
  sttModel?: SttModelId,
  forceDownload?: boolean,
) =>
  invoke<void>('run_setup', {
    language: language ?? null,
    voiceModel: voiceModel ?? null,
    sttModel: sttModel ?? null,
    forceDownload: forceDownload ?? null,
  });

/** A speech-to-text model the install page offers (`listSetupSttChoices`). */
export interface SetupSttChoice {
  id: SttModelId;
  name: string;
  /** The download. */
  bytes: number;
  /** SPDX id of the weights' licence. */
  licence: string;
  /** The model's page. */
  licenceUrl: string;
  attribution: string | null;
  /** Null: not limited to a list (a multilingual Whisper). */
  languages: string[] | null;
  /** The languages it was trained or fine-tuned for; empty: general. */
  optimisedFor: string[];
  forcesLanguage: boolean;
  /** Where it stands for the wizard's language. */
  fit: 'made-for' | 'general' | 'other';
  /**
   * It does not fit this computer (the Models list's rule): what it needs
   * and what the machine has. Shown as a warning; the choice stays open.
   */
  tooLarge: TooLarge | null;
  /** Behaviours measured on it, shown like the size warning. */
  cautions: SttCaution[];
}

export interface SetupSttChoices {
  /** False: a speech-to-text model is installed; setup installs none. */
  offered: boolean;
  /** The language they were chosen for (ISO 639-1). */
  language: string;
  /** Up to three, from the catalogue's recommendations: the first is preselected. */
  recommended: SetupSttChoice[];
  /** Every other model, made for the language first, then general, then the others. */
  others: SetupSttChoice[];
}

/**
 * The speech-to-text models the install page offers for `language` (the
 * interface language it is shown in); `runSetup(language, voice, id)`
 * installs the one chosen and makes it the active model.
 */
export const listSetupSttChoices = (language: string) =>
  invoke<SetupSttChoices>('list_setup_stt_choices', {language});

/** A model family's key (`cs_server::model_families`): the same ids as the stage's models list. */
export type ModelFamilyKey = 'voice' | 'speech_to_text' | 'language' | 'cleaner' | 'voice_detector';

/** One model of a family, from the facts the stage's models list shows too. */
export interface FamilyModel {
  id: string;
  name: string;
  licence: string;
  installed: boolean;
  diskBytes: number;
  /** In memory now (null: unknown). */
  loaded: boolean | null;
}

/** The models of one family, in the order every view shows them. */
export const getFamilyModels = (family: ModelFamilyKey) =>
  invoke<FamilyModel[]>('get_family_models', {family});

/** A ready-made voice the install page offers (`listReadyVoices`). */
export interface ReadyVoice {
  key: string;
  /** Its neutral name, in its own language ("Voix féminine (français)"). */
  label: string;
  language: string;
  gender: string | null;
  /** The credit its licence asks for. */
  credit: string | null;
  /**
   * Set when the voice is usable with limits (the Dutch default voices:
   * some words misread): why, in English. Absent from older backends.
   */
  limits?: string | null;
  /** The voice's own licence (SPDX, or "unknown"), when its model declares one. */
  licence?: string | null;
  /** The model's default voice for its language (preselected). */
  isDefault?: boolean;
}

export interface ReadyVoices {
  model: ModelId;
  modelName: string;
  /** The model is installed: the voices can be heard and adopted. */
  installed: boolean;
  voices: ReadyVoice[];
  /** The assistant's voice, when it is one of these. */
  currentKey: string | null;
  /**
   * The voice chosen as the assistant's (the `assistant.voice` setting,
   * `null` when it is unset), so that the install page needs no other read.
   */
  chosen: Voice | null;
}

/**
 * The ready-made voices of the first-voice policy in use: ZONOS3-Mini's
 * default voices (a woman and a man per language), or Kokoro's presets
 * after the install page fell back to it. Listed before the install.
 */
export const listReadyVoices = (model?: ModelId) =>
  invoke<ReadyVoices>('list_ready_voices', {model: model ?? null});

/** Plays a ready-made voice's sample (generated once, then cached). */
export const previewReadyVoice = (key: string) => invoke<PlaybackId>('preview_ready_voice', {key});
/**
 * The first run's assistant page says its fixed line with the assistant's
 * voice, or, with no voice yet, with the ready-made voice preselected on the
 * page (`readyVoice`); true when it was said.
 */
export const sayAssistantIntro = (text: string, readyVoice: string | null) =>
  invoke<boolean>('say_assistant_intro', {text, readyVoice});
/**
 * That line generated ahead with the ready-made voice the page will
 * preselect (nothing plays), so that the page says it at once; true when ready.
 */
export const prepareAssistantIntro = (text: string, readyVoice: string) =>
  invoke<boolean>('prepare_assistant_intro', {text, readyVoice});
/** That line goes quiet (answered or left). */
export const hushAssistantIntro = () => invoke<void>('hush_assistant_intro');

/**
 * Adds the ready-made voice as a voice (once; nobody is recorded, no
 * consent step) and makes it the assistant's. Resolves with its name.
 */
export const adoptReadyVoice = (key: string) =>
  invoke<string>('adopt_ready_voice_command', {key});

/** A default voice shipped with the app, with the credit its licence asks for. */
export interface DefaultVoiceCredit {
  id: string;
  name: string;
  language: string;
  gender: string;
  licence: string;
  licenceUrl: string;
  attribution: string;
  /** Where the recording it was computed from is published. */
  url: string;
}

export const defaultVoiceCredits = () => invoke<DefaultVoiceCredit[]>('default_voice_credits');

/**
 * The setup wizard ended (after the audio check, or "Assistant" from it).
 * After "Rejouer l'initialisation" it clears `Settings.initWizard`, so the
 * Assistant tab goes on with the brain choice; otherwise nothing.
 */
export const finishSetupWizard = () => invoke<void>('finish_setup_wizard');

/**
 * The wizard's voice page chose the assistant's voice (after `addPresetVoice`
 * and `updateSettings({'assistant.voice'})`): the stage's first-run voice
 * step is not asked again; the assistant's own voice print still follows.
 * "Rejouer l'initialisation" clears it.
 */
export const markWizardVoiceChosen = () => invoke<void>('mark_wizard_voice_chosen');

/**
 * The wizard's assistant page answered "not now" (`true`; it also closes
 * hands-free), or the user opened the Assistant to set it up (`false`).
 */
export const setAssistantDeclined = (declined: boolean) =>
  invoke<void>('set_assistant_declined', {declined});

/**
 * The first-run brain choice (the stage's `choose_brain` setup) ended with a
 * brain: the wizard's assistant page is done.
 */
export const onBrainChosen = (cb: () => void) => listen<null>('init://brain-chosen', () => cb());

/** "Rejouer l'initialisation" was confirmed: load again (the wizard comes first). */
export const onInitReplay = (cb: () => void) => listen<null>('init://replay', () => cb());

/**
 * `--first-run` (or `CLONE_STUDIO_FIRST_RUN`): the app runs as on a machine
 * where it never ran, on a test data folder of its own; the real one is not
 * touched. The window says so at all times.
 */
export interface LaunchMode {
  firstRun: boolean;
  /** The test data's folder, in first-run mode. */
  dataDir: string | null;
  /**
   * True in first-run mode when already-downloaded models exist on this
   * computer and will be reused by default unless the user asks to
   * re-download them.
   */
  hasLocalModels: boolean;
}

export const getLaunchMode = () => invoke<LaunchMode>('get_launch_mode');

/**
 * The window's title. Set from the UI because only the UI knows the
 * interface language (its setting, `--lang` or the window's locale).
 */
export const setWindowTitle = async (title: string): Promise<void> => {
  if (!isTauri) {
    document.title = title;
    return;
  }
  const {getCurrentWindow} = await import('@tauri-apps/api/window');
  await getCurrentWindow().setTitle(title);
};
export const cancelSetup = () => invoke<void>('cancel_setup');

export const onSetupProgress = (cb: (p: SetupProgress) => void) =>
  listen<SetupProgress>('setup://progress', (e) => cb(e.payload));

// ---------------------------------------------------------------- audio

export interface AudioDevice {
  id: string;
  name: string;
  isDefault: boolean;
}

export interface AudioDevices {
  inputs: AudioDevice[];
  outputs: AudioDevice[];
}

export const listAudioDevices = () =>
  invoke<AudioDevices>('list_audio_devices');

/**
 * A chosen device that stopped working (switched off, unplugged, gone
 * silent): the session uses the system default meanwhile and comes back to
 * the chosen one once it works again. The choice in the settings is kept.
 * `reason`: `gone` (not listed), `failed` (its stream failed), `no-audio`
 * (no audio for 3 s), `silent` (only digital silence for 20 s).
 */
export interface DeviceFallback {
  chosenId: string;
  /** Null when it was never listed this session. */
  chosenName: string | null;
  /** The system default used meanwhile; null when unknown. */
  usingName: string | null;
  reason: 'gone' | 'failed' | 'no-audio' | 'silent';
}

export interface DeviceFallbacks {
  input: DeviceFallback | null;
  output: DeviceFallback | null;
}

export const getDeviceFallbacks = () =>
  invoke<DeviceFallbacks>('get_device_fallbacks');

/**
 * Uses the chosen device of `kind` again at once (the fallback ends; it
 * comes back by the same rules if the device is still unusable). Resolves
 * to whether a fallback was active.
 */
export const retryChosenDevice = (kind: 'input' | 'output') =>
  invoke<boolean>('retry_chosen_device', {kind});

/** Event `audio://device-fallback`: the fallbacks changed. */
export const onDeviceFallbacks = (cb: (f: DeviceFallbacks) => void) =>
  listen<DeviceFallbacks>('audio://device-fallback', (e) => cb(e.payload));

/** Persists the choice; restarts the level monitor if it is running. */
export const setAudioDevices = (
  inputDeviceId: string | null,
  outputDeviceId: string | null,
) => invoke<void>('set_audio_devices', {inputDeviceId, outputDeviceId});

/** Event `audio://level`, ~30 Hz while the monitor or a recording runs. */
export interface AudioLevel {
  /** dBFS, clamped to [-60, 0]. */
  rmsDb: number;
  peakDb: number;
  clipped: boolean;
}

/** Opens the selected microphone and starts emitting `audio://level`. */
export const startMonitor = () => monitorCall('start_monitor');
export const stopMonitor = () => monitorCall('stop_monitor');

// The backend runs each command on its own thread, so a stop sent between
// two starts (an effect replayed, a quick remount) could be applied last and
// leave the monitor off. Each call therefore waits for the previous one.
let monitorQueue: Promise<void> = Promise.resolve();
function monitorCall(command: 'start_monitor' | 'stop_monitor') {
  const call = monitorQueue.then(() => invoke<void>(command));
  monitorQueue = call.catch(() => undefined);
  return call;
}

export const onAudioLevel = (cb: (l: AudioLevel) => void) =>
  listen<AudioLevel>('audio://level', (e) => cb(e.payload));

/** Plays a short test sound on the selected output device. */
export const playTestSound = () => invoke<PlaybackId>('play_test_sound');

/**
 * The backend keeps one recording per slot, in memory:
 * - `reference`: the user reading the script (voice to clone)
 * - `dictation`: the user saying what the clone should say
 *
 * Generated audios are a separate, persistent list (see `listGenerated`).
 */
export type ClipSlot = 'reference' | 'dictation' | 'message';

export interface ClipInfo {
  /** Duration of the clip as kept (after trimming, for `reference`). */
  durationSecs: number;
  /**
   * `reference` only: silence removed from the start and the end of the take,
   * in total. The backend trims it as soon as the recording ends, so playback,
   * transcription and cloning all use the trimmed clip. 0 for `dictation`.
   */
  trimmedSecs: number;
  /**
   * `reference` only: speech dropped after the kept part. A voice is cloned
   * from at most 10 s of speech (longer references make every generation
   * slower for no gain), so a longer take is cut at a pause, right after the
   * silence trim. `durationSecs` is what is left. 0 when nothing was cut and
   * for `dictation`.
   */
  cutSecs: number;
  /**
   * `reference` only: measured background noise verdict from
   * `cs_engine::note_quality::measure` (`snrDb < FAIR_SNR_DB`). When true,
   * cleaning is proposed automatically.
   */
  noisy?: boolean;
  /** Estimated speech-to-noise ratio in dB when measured. */
  snrDb?: number | null;
}

/** Starts recording into a slot. Stops by itself after `maxSecs`. */
export const startRecording = (slot: ClipSlot, maxSecs: number) =>
  invoke<void>('start_recording', {slot, maxSecs});

/** Stops the current recording and returns what was captured. */
export const stopRecording = () => invoke<ClipInfo>('stop_recording');

/** Event `audio://recording-ended`: recording hit `maxSecs` on its own. */
export const onRecordingEnded = (cb: (c: ClipInfo) => void) =>
  listen<ClipInfo>('audio://recording-ended', (e) => cb(e.payload));

/**
 * One playback, as the backend numbers them: every play command resolves
 * with it once the sound starts, and `audio://playback-ended` names it.
 */
export type PlaybackId = number;

/** How a playback ended: `cut` when another one replaced it. */
export type PlaybackEnd = 'finished' | 'stopped' | 'cut' | 'failed';

export interface PlaybackEnded {
  /** `null` from a backend that did not name its playbacks. */
  id: PlaybackId | null;
  end: PlaybackEnd;
}

/**
 * Whether an end is the end of `mine` (the id a play command returned).
 * Without ids on either side, any end is.
 */
export const endsPlayback = (e: PlaybackEnded, mine: PlaybackId | null | undefined) =>
  e.id === null || mine === null || mine === undefined || e.id === mine;

/** Plays a slot on the selected output. Resolves when playback starts. */
export const playClip = (slot: ClipSlot) => invoke<PlaybackId>('play_clip', {slot});
export const stopPlayback = () => invoke<void>('stop_playback');

/**
 * Event `audio://playback-ended`: playback `id` finished, was stopped or
 * was cut. A screen ends only the playback it started (compare the id).
 */
export const onPlaybackEnded = (cb: (e: PlaybackEnded) => void) =>
  listen<PlaybackEnded | null>('audio://playback-ended', (e) => cb(e.payload ?? {id: null, end: 'stopped'}));

/**
 * Starts a playback with `start` and resolves when that playback (and no
 * other) ends, or after `maxMs` with `null`.
 */
export async function untilPlaybackEnds(
  start: () => Promise<PlaybackId>,
  maxMs: number,
): Promise<PlaybackEnd | null> {
  const early = new Map<PlaybackId, PlaybackEnd>();
  let want: PlaybackId | null = null;
  let done: ((e: PlaybackEnd | null) => void) | null = null;
  const unlisten = await onPlaybackEnded((e) => {
    if (want === null) {
      if (e.id !== null) early.set(e.id, e.end);
    } else if (endsPlayback(e, want)) done?.(e.end);
  });
  try {
    want = await start();
    const ended = early.get(want);
    if (ended) return ended;
    return await new Promise<PlaybackEnd | null>((resolve) => {
      done = resolve;
      setTimeout(() => resolve(null), maxMs);
    });
  } finally {
    unlisten();
  }
}

// ------------------------------------------------- reference from a video

export type ImportStage = 'preparing' | 'downloading' | 'extracting';

/** Event `import://progress` while `importReferenceFromVideo` runs. */
export interface ImportProgress {
  stage: ImportStage;
  /** Byte counters while downloading, when known; null otherwise. */
  downloadedBytes: number | null;
  totalBytes: number | null;
  /** Short log line; English. */
  message: string | null;
}

/**
 * Where a voice's reference take came from when it was a range of a video or
 * audio link (YouTube or any site yt-dlp reads). Stored with the voice so that the range can be edited later.
 * (Voices saved before file sources existed have no `kind` on disk; the
 * backend adds it, so `kind` is always there here.)
 */
export interface VideoSource {
  kind: 'video';
  /** YouTube's canonical watch link, else the link as normalised. */
  url: string;
  /** The item's id on its site. */
  videoId: string;
  /** yt-dlp's extractor; absent for YouTube. */
  extractor?: string;
  /** The video's title, when it was known at import. */
  title: string | null;
  /** The range the user chose; the reference is that range, whole. For a
   * voice isolated from the video: the range the voices were isolated from. */
  startSecs: number;
  endSecs: number;
  /** A voice isolated from the video: the pieces its reference joins. */
  ranges?: [number, number][];
  /** How it was isolated (separator, revision, diarisation method). */
  isolation?: {separator: string; separatorRevision: string; diarisation: string};
}

/**
 * Where a voice's reference came from when it was a range of one of the
 * user's files. Only the path and what identifies the file are kept: the
 * file is never copied (the reference WAV made from it is deleted once the
 * voice is cloned, as for every take).
 */
export interface FileSource {
  kind: 'file';
  /** Absolute, as picked or dropped. */
  path: string;
  /** Its last component, for display ("interview.mp3"). */
  fileName: string;
  /**
   * Size and modification time (Unix ms) at import: when either differs the
   * file is no longer the one the voice came from (`getFileSourceStatus`).
   */
  sizeBytes: number;
  modifiedMs: number;
  /** The range the user chose; the reference is that range, whole. For a
   * voice isolated from the video: the range the voices were isolated from. */
  startSecs: number;
  endSecs: number;
  /** A voice isolated from the video: the pieces its reference joins. */
  ranges?: [number, number][];
  /** How it was isolated (separator, revision, diarisation method). */
  isolation?: {separator: string; separatorRevision: string; diarisation: string};
}

/** A voice that is one of its model's preset voices: nobody was cloned. */
export interface PresetSource {
  kind: 'preset';
  model: ModelId;
  preset: string;
  presetName: string;
}

/**
 * A voice made from a ZONOS3-Mini default voice shipped with the app: its
 * embedding copied, nobody recorded by the app; the credit kept with it.
 */
export interface DefaultSource {
  kind: 'default';
  id: string;
  language: string;
  gender: string;
  licence: string;
  licenceUrl: string;
  attribution: string;
  url: string;
}

/** A video range or a file range: `ImportedReference.source`. */
export type ReferenceSource = VideoSource | FileSource;

/** What an import (video or file) stored, and where it came from. */
export interface ImportedReference extends ClipInfo {
  /** Pass it to `createVoice` or `recloneVoice` for the voice to keep it. */
  source: ReferenceSource;
}

/**
 * Downloads the audio of a video or audio link and puts the range
 * [startSecs, endSecs] into the `reference` slot, as if it had been recorded:
 * mono, kept whole as chosen (`trimmedSecs` and `cutSecs` are 0).
 * The range must be 3 to 20 s long and inside the video. `url` is a YouTube
 * link or any public https link yt-dlp reads (no playlist, no live, no
 * sign-in); anything else is rejected with the reason. After `cancelImport` it rejects with exactly the string
 * `'cancelled'`. A second range from the same video does not download it
 * again.
 */
export const importReferenceFromVideo = (
  url: string,
  startSecs: number,
  endSecs: number,
) =>
  invoke<ImportedReference>('import_reference_from_video', {url, startSecs, endSecs});

export const cancelImport = () => invoke<void>('cancel_import');

export const onImportProgress = (cb: (p: ImportProgress) => void) =>
  listen<ImportProgress>('import://progress', (e) => cb(e.payload));

// ------------------------------------------------- reference from a file

/**
 * Extensions offered by the file dialog of the "From an audio file" mode.
 * The codec inside decides in the end: MP3, AAC, ALAC, FLAC, Vorbis, Opus,
 * PCM; AMR (some phone voice notes) and WMA are refused with a clear error.
 */
export const AUDIO_FILE_EXTENSIONS = [
  'mp3', 'm4a', 'm4b', 'aac', 'wav', 'wave', 'flac', 'ogg', 'oga', 'opus',
  'aif', 'aiff', 'aifc', 'caf', '3gp', '3g2', 'mp4', 'm4v', 'mov', 'mkv',
  'mka', 'webm',
];

/** What `probeAudioFile` reads from a file's headers, without decoding it. */
export interface AudioFileInfo {
  /** Absolute, as given. */
  path: string;
  fileName: string;
  sizeBytes: number;
  /** Unix ms. */
  modifiedMs: number;
  durationSecs: number;
  sampleRate: number;
  /** Channels in the file; the reference is mixed down to mono. */
  channels: number;
  /** "MP3", "AAC", "Opus", "FLAC", "Vorbis", "PCM"... */
  codec: string;
  /** A video file: only its audio track is used. */
  hasVideo: boolean;
}

/**
 * Reads the duration and audio format of a file the user picked or dropped
 * (absolute path). Only headers are read (and, for a file whose headers do
 * not give the length, its packet timestamps): an hour-long file is not
 * decoded. Rejects a file that is missing, empty, over 4 GB or 4 h, or whose
 * format or codec cannot be decoded; that message names the file and lists
 * the formats that can.
 */
export const probeAudioFile = (path: string) =>
  invoke<AudioFileInfo>('probe_audio_file', {path});

/**
 * Decodes [startSecs, endSecs] of the file into the `reference` slot,
 * exactly like `importReferenceFromVideo` does for a video range: mono, at
 * the file's rate, kept whole (`trimmedSecs` and `cutSecs` are 0). The range
 * must be 3 to 20 s and inside the file. Only that range is decoded. The slot
 * is emptied when the import starts and filled only if it succeeds;
 * `cancelImport` cancels it (rejects with `'cancelled'`). One import (video
 * or file) at a time. `source` is a `FileSource` with the file's size and
 * modification time as read now.
 */
export const importReferenceFromFile = (path: string, startSecs: number, endSecs: number) =>
  invoke<ImportedReference>('import_reference_from_file', {path, startSecs, endSecs});

/**
 * Plays [startSecs, endSecs] (0.1 to 20 s) of a file on the selected
 * output, to listen to a selection before importing it. Resolves when
 * playback starts; `audio://playback-ended` follows; `stopPlayback` stops it.
 * The reference slot is not touched.
 */
export const playAudioFileRange = (path: string, startSecs: number, endSecs: number) =>
  invoke<PlaybackId>('play_audio_file_range', {path, startSecs, endSecs});

/**
 * Whether a voice's file is still there and still the one it was cloned
 * from: `unchanged` (same size and modification time), `changed` (it exists
 * but differs: the range may not point at the same words any more), or
 * `missing` (moved, renamed, deleted, on a disk not mounted).
 */
export type FileStatus = 'unchanged' | 'changed' | 'missing';

export const getFileSourceStatus = (source: FileSource) =>
  invoke<FileStatus>('get_file_source_status', {source});

/**
 * Files dropped on the window (absolute paths), while the callback is
 * registered. `over` is true while files are dragged over the window, false
 * when they leave it or are dropped. Only the step that accepts a file
 * listens; elsewhere a drop does nothing.
 */
export const onFileDrop = (cb: (e: {over: boolean; paths: string[]}) => void) =>
  isTauri
    ? import('@tauri-apps/api/webview').then(({getCurrentWebview}) =>
        getCurrentWebview().onDragDropEvent((e) => {
          const p = e.payload;
          if (p.type === 'enter' || p.type === 'over') cb({over: true, paths: []});
          else if (p.type === 'leave') cb({over: false, paths: []});
          else cb({over: false, paths: p.paths});
        }),
      )
    : loadMock().then((m) => m.mockFileDrop(cb));

// ------------------------------------------- voice recognition, separation

/**
 * The speaker model (voice prints) behind the assistant's "owner's voice
 * only" filter. It runs on this computer. Installs run in the shared install
 * slot: progress through `installation://status` (`onInstallationStatus`),
 * `cancelModelInstall` cancels it, another install running rejects at once.
 */
export interface SpeakerModelInfo {
  id: string;
  name: string;
  licence: string;
  attribution: string | null;
  downloadBytes: number;
  installed: boolean;
  diskBytes: number;
  /** Where the memory figure comes from, one sentence. */
  memoryNote: string | null;
  /** A voice print exists and waits for this model (it is computed when installed). */
  printWaiting: boolean;
}

/** null: no speaker model in this build. */
export const getSpeakerModel = () => invoke<SpeakerModelInfo | null>('get_speaker_model');

/** Downloads the speaker model in the shared install slot. */
export const installSpeakerModel = () =>
  invoke<SpeakerModelInfo | null>('install_speaker_model');

export const removeSpeakerModel = () => invoke<SpeakerModelInfo | null>('remove_speaker_model');

/**
 * Models that isolate the voices of a video before one is cloned: a
 * separator (removes music and effects) and a diarizer (who speaks when;
 * optional, for overlapping speech). Same install slot and progress event as
 * the speaker model.
 */
export interface IsolationModelInfo {
  id: string;
  kind: 'separator' | 'diarizer';
  name: string;
  description: string;
  licence: string;
  licenceUrl: string;
  attribution: string | null;
  downloadBytes: number;
  /** Download plus its Python environment, 0 when none. */
  installBytes: number;
  installed: boolean;
  diskBytes: number;
  memoryNote: string | null;
  /** Not required for isolation (Sortformer: overlapping speech only). */
  optional: boolean;
}

export const listIsolationModels = () => invoke<IsolationModelInfo[]>('list_isolation_models');

export const installIsolationModel = (id: string) =>
  invoke<IsolationModelInfo[]>('install_isolation_model', {id});

export const removeIsolationModel = (id: string) =>
  invoke<IsolationModelInfo[]>('remove_isolation_model', {id});

/**
 * Starts the stage workflow `isolate_voices` (isolate the voices of a
 * video or audio link, then clone one), with the link if one is known. The
 * workflow runs on the stage: the UI shows Assistant → Conversation next.
 */
export const startIsolateVoices = (url?: string, startSecs?: number, endSecs?: number) =>
  invoke<void>('start_isolate_voices', {
    ...(url === undefined ? {} : {url}),
    ...(startSecs === undefined ? {} : {startSecs}),
    ...(endSecs === undefined ? {} : {endSecs}),
  });

/** The clipboard's text read by the app (a link field's Paste button when
 *  the webview's own clipboard API is refused); `null` when there is none
 *  or it cannot be read on this platform. */
export const readClipboardText = () => invoke<string | null>('read_clipboard_text');

// ------------------------------------------------- cleaning the reference

/**
 * Cleaning a reference before cloning. The backend runs a chain of cleaners
 * (cs-engine `clean::registered_cleaners`), in order; today one, the speech
 * denoiser DeepFilterNet 3 (`removes: ['noise']`): it reduces steady and
 * non-speech background, and music only when it is quiet under the voice;
 * it does not remove loud music or a second speaker. A separator
 * (`removes: ['music']`) may be added later without changing this contract;
 * the UI words the option from what the installed cleaners remove.
 * `getCleaningCapability` reports `reason: 'not-installed'` until one is
 * downloaded with `installCleaner` (`no-cleaner` only in a build with none).
 *
 * Flow: import (or record) the reference; if the user asked for cleaning,
 * `cleanReference` keeps the original and makes a cleaned copy the
 * reference; the user listens to both (`playReferenceVersion`) and keeps one
 * (`chooseReferenceVersion`, default cleaned). Everything that uses the
 * `reference` slot (playClip, transcribeReference, createVoice,
 * recloneVoice) uses the chosen one; the voice records the cleaning
 * (`Voice.cleaning`) when the cleaned one was chosen. Both versions are kept
 * until the voice is cloned (the other one is then dropped) or the reference
 * is replaced (a new take or import forgets both).
 */
export type CleanTarget = 'music' | 'noise';

export interface CleanerInfo {
  /** Stable id ("demucs-vocals"...). */
  id: string;
  name: string;
  /** What it removes. */
  removes: CleanTarget[];
  /** What `installCleaner` downloads; 0 when nothing. */
  downloadBytes: number;
  /** The weights' licence. */
  licence: string;
  /** Credit to show with it, when its licence asks for one. */
  attribution: string | null;
  installed: boolean;
}

export interface CleaningCapability {
  /** At least one cleaner is installed: `cleanReference` can run. */
  available: boolean;
  /**
   * Why not, when not: `no-cleaner` (this build offers none yet),
   * `not-installed` (offered, not downloaded: see `cleaners`).
   */
  reason: 'no-cleaner' | 'not-installed' | null;
  /** In the order they run. */
  cleaners: CleanerInfo[];
}

export const getCleaningCapability = () =>
  invoke<CleaningCapability>('get_cleaning_capability');

/**
 * Downloads a cleaner's model (resumable, checksum verified), in the install
 * slot every model shares (`cancelModelInstall` cancels it; another install
 * running rejects at once). Resolves with the updated capability.
 */
export const installCleaner = (id: string) =>
  invoke<CleaningCapability>('install_cleaner', {id});

/**
 * Deletes a cleaner's files (partial downloads included). Rejects while
 * setup, a model install or a cleaning runs. Removing one that is not
 * installed succeeds. Resolves with the updated capability.
 */
export const removeCleaner = (id: string) =>
  invoke<CleaningCapability>('remove_cleaner', {id});

/** Event `cleaner://progress` while `installCleaner` downloads. */
export interface CleanerProgress {
  cleaner: string;
  downloadedBytes: number;
  totalBytes: number;
}

export const onCleanerProgress = (cb: (p: CleanerProgress) => void) =>
  listen<CleanerProgress>('cleaner://progress', (e) => cb(e.payload));

/** One cleaner's work on the reference. */
export interface CleaningStage {
  /** `CleanerInfo.id`. */
  cleaner: string;
  /** Its name when it ran. */
  name: string;
  removes: CleanTarget[];
  /** Wall time, seconds. */
  secs: number;
}

/** How a reference was cleaned: kept with the voice (`Voice.cleaning`). */
export interface CleaningRecord {
  stages: CleaningStage[];
}

/** What `cleanReference` stored: the cleaned clip, now the reference. */
export interface CleanedReference extends ClipInfo {
  cleaning: CleaningRecord;
}

/**
 * Cleans the `reference` clip with every installed cleaner (always from the
 * original, if it was cleaned before), keeps the original, and makes the
 * cleaned version the reference (same length and rate). Progress:
 * `clean://progress`. Rejects with `'cancelled'` after `cancelClean`, or if
 * the reference was replaced meanwhile; with "No cleaning model is installed
 * yet." when none is; if there is no reference. One at a time.
 */
export const cleanReference = () => invoke<CleanedReference>('clean_reference');

export const cancelClean = () => invoke<void>('cancel_clean');

/** Event `clean://progress` while `cleanReference` runs. */
export interface CleanProgress {
  /** 0 to 1 over every stage. */
  fraction: number;
  /** The cleaner running: `CleanerInfo.id` and name. */
  cleaner: string;
  cleanerName: string;
}

export const onCleanProgress = (cb: (p: CleanProgress) => void) =>
  listen<CleanProgress>('clean://progress', (e) => cb(e.payload));

/** The two versions of a cleaned reference. */
export type ReferenceVersion = 'original' | 'cleaned';

/**
 * Makes one version the reference (what playClip('reference'),
 * transcribeReference and cloning use). Rejects when the reference was not
 * cleaned. A changed choice needs a new transcription.
 */
export const chooseReferenceVersion = (version: ReferenceVersion) =>
  invoke<ClipInfo>('choose_reference_version', {version});

/**
 * Plays one version of a cleaned reference, whichever is chosen. Resolves
 * when playback starts; `audio://playback-ended` follows.
 */
export const playReferenceVersion = (version: ReferenceVersion) =>
  invoke<PlaybackId>('play_reference_version', {version});

/**
 * The settings document key holding the "Clean the audio" option's default
 * (boolean, user only): the answer preselected at each video or file import,
 * saved when the user imports. Read it from `getSettingsDocument`, write it
 * with `updateSettings`.
 */
export const CLEAN_REFERENCE_SETTING = 'voices.cleanReference';

// ---------------------------------------------------------------- voice

/** A cloned voice. The user can keep several and picks one to generate. */
export interface Voice {
  /** Opaque, unique. */
  id: string;
  /** Given by the user; not necessarily unique. 1 to 80 characters. */
  name: string;
  /** The language the voice speaks. */
  language: LanguageId;
  /** The model that created it and that speaks with it. */
  model: ModelId;
  /** Unix time in milliseconds. */
  createdAt: number;
  /**
   * The video or file range the reference came from, or the ready-made
   * voice it was made from (`designed`: synthetic, nobody's voice); null for
   * a recorded reference and for voices created before sources were kept. A
   * voice with a video or file source can be re-cloned from another range
   * with `recloneVoice`.
   */
  source: VoiceSource | null;
  /** How its reference was cleaned; null when the original audio was used. */
  cleaning: CleaningRecord | null;
  /**
   * What can be tuned for its model, with this voice's values (backend
   * descriptors, `cs_engine::tuning`): today `speed`, a factor on its own
   * pace. Change with `updateVoiceTuning`.
   */
  tuning: VoiceTuningValue[];
  /**
   * The recording it was cloned from, kept with it (never a path): it can
   * be made again with other models with `cloneVoiceFromOriginal`. Null
   * for voices made before recordings were kept and for voices nobody
   * recorded (ready-made, preset, default).
   */
  original: KeptOriginal | null;
  /**
   * The recording was not kept, by the user's choice (unticked when it was
   * cloned, or deleted later): it cannot be made again with other models.
   */
  originalDropped: boolean;
  /** Seconds its clone took; null for voices made before it was timed. */
  cloneSecs: number | null;
}

export interface KeptOriginal {
  secs: number;
  /** The cleaned version is the one that was cloned (both are kept). */
  cleaned: boolean;
  /** A transcript is kept with it (a model that needs one can use it). */
  hasTranscript: boolean;
  /** Unix time in milliseconds. */
  savedAt: number;
}

export interface VoiceTuningValue {
  key: string;
  /** By UI language: `en`, `fr`, `de`, `es`, `it`, `pt`, `nl`. */
  labels: Record<string, string>;
  min: number;
  max: number;
  step: number;
  default: number;
  value: number;
}

export type VoiceStage =
  | 'starting-engine'
  | 'loading-model'
  | 'transcribing'
  | 'cloning'
  | 'generating';

/**
 * Event `voice://progress` during `transcribeReference`, `createVoice` and
 * `generateSpeech`.
 */
export interface VoiceProgress {
  stage: VoiceStage;
  message: string | null;
}

export const onVoiceProgress = (cb: (p: VoiceProgress) => void) =>
  listen<VoiceProgress>('voice://progress', (e) => cb(e.payload));

/** Every cloned voice, newest first. */
export const listVoices = () => invoke<Voice[]>('list_voices');

/**
 * Where the text of the reference take comes from:
 * - `script`: the user read `text` aloud. The backend transcribes the take
 *   with the active speech-to-text model (the script shows numbers as digits,
 *   so it does not say which words were spoken) and falls back to `text` if
 *   that fails. That transcription's timings are only logged.
 * - `transcript`: the user spoke freely; `text` is the `Transcription.text`
 *   of `transcribeReference`, possibly corrected by the user. Used as is.
 */
export type ReferenceText =
  | {kind: 'script'; text: string}
  | {kind: 'transcript'; text: string};

/**
 * Transcribes the `reference` clip with the active speech-to-text model in
 * `language`, for the free speech mode. `text` may be empty when nothing was
 * recognised.
 */
export const transcribeReference = (language: LanguageId) =>
  invoke<Transcription>('transcribe_reference', {language});

/**
 * Clones a new voice with `model` from the `reference` clip. Rejects if the
 * clip is shorter than 3 s, if the model is not installed or does not speak
 * `language`, and if a `transcript` is blank. `reference` is the text of the
 * take for a model with `needsTranscript`, and null (ignored) otherwise.
 * Also records the model as `settings.lastModelId`. `source` is the
 * `ImportedReference.source` of a take imported from a video or a file,
 * null for a recording. Whether the reference was cleaned is known to the
 * backend (the version chosen) and recorded in `Voice.cleaning`.
 *
 * One name and one model is one voice: a `name` that already exists with
 * `model` rejects (“already exists with …”) unless `replace` is that voice's
 * id, given only after the user chose Overwrite (`voiceNameConflicts`): the
 * new recording and profile then replace it in place (same id, settings,
 * tuning and generated audio kept), and only once cloning succeeded.
 */
export const createVoice = (
  name: string,
  language: LanguageId,
  reference: ReferenceText | null,
  model: ModelId,
  source: ReferenceSource | null,
  replace: string | null = null,
) => invoke<Voice>('create_voice', {name, language, reference, model, source, replace});

/**
 * The user's voices a new voice named `name` would collide with, for each
 * of `models` (same name after case and accents, same model). Empty: the
 * name is free for those models; it may exist with other models, and the
 * new voices join it (the name's section, one line per model).
 */
export const voiceNameConflicts = (name: string, models: ModelId[]) =>
  invoke<Voice[]>('voice_name_conflicts', {name, models});

/**
 * Renames every voice of a name section at once (one per model), all or
 * nothing. Rejects when the new name already exists with one of their
 * models: a rename never overwrites.
 */
export const renameVoices = (ids: string[], name: string) =>
  invoke<Voice[]>('rename_voices', {ids, name});

/**
 * Makes a **new** voice named `name` with `model` from the recording kept
 * with voice `id` (`Voice.original`), in its language; the old voice stays.
 * `transcript`: the text the user checked, for a model that needs one (null:
 * the one kept, else the speech-to-text model's). `consent` must be the
 * user's ticked box, as for `createVoice`. The new voice shares the old
 * one's group.
 */
export const cloneVoiceFromOriginal = (
  id: string,
  name: string,
  model: ModelId,
  transcript: string | null,
  consent: boolean,
  replace: string | null = null,
) =>
  invoke<Voice>('clone_voice_from_original', {id, name, model, transcript, consent, replace});

/** Transcribes the recording kept with voice `id`, to be checked. */
export const transcribeVoiceOriginal = (id: string) =>
  invoke<Transcription>('transcribe_voice_original', {id});

/**
 * Deletes the recording kept with voice `id` (the user's choice): the voice
 * and its profile stay; it can no longer be made again with other models.
 */
export const deleteVoiceOriginal = (id: string) =>
  invoke<Voice>('delete_voice_original', {id});

/**
 * Clones voice `id` again, in place, from the `reference` clip, with the
 * voice's own model and language: it keeps its id, name, language, model and
 * creation time, so settings and generated audios still point at it, and
 * the next generation speaks with the new profile. `reference` and the
 * checks are as for `createVoice`; `source` replaces the saved one (null
 * removes it). Rejects before any work if the voice is gone or its model is
 * not installed. On failure the voice is left exactly as it was.
 */
export const recloneVoice = (
  id: string,
  reference: ReferenceText | null,
  source: ReferenceSource | null,
) => invoke<Voice>('reclone_voice', {id, reference, source});

// ---------------------------------------------------------------- ready-made voices

/**
 * Ready-made voices: OmniVoice has no preset voices but voice design, a
 * voice described by attributes (`VoiceSpec`). Each card of the gallery is
 * a spec and a fixed seed, so it always gives the same voice. Its sample
 * (about 8 s of a fixed sentence in the chosen language) is generated the
 * first time it is asked for (about 10 s, `voice://progress` events) and
 * cached. Adding a card clones its sample like any reference, so the voice
 * stays the same; no consent is asked: the voice is synthetic and imitates
 * nobody. OmniVoice only (its weights are CC-BY-NC).
 */
export type DesignGender = 'female' | 'male';
export type DesignAge = 'child' | 'teenager' | 'young-adult' | 'middle-aged' | 'elderly';
export type DesignPitch = 'very-low' | 'low' | 'moderate' | 'high' | 'very-high';

export interface VoiceSpec {
  gender: DesignGender;
  age?: DesignAge;
  pitch?: DesignPitch;
}

export interface GalleryCard {
  /** Stable id ("woman-young"); the labels are built from `spec`. */
  id: string;
  spec: VoiceSpec;
  seed: number;
}

export interface Gallery {
  cards: GalleryCard[];
  /**
   * Voice languages in which the cards were measured to work. Elsewhere,
   * upstream says voice design "may be unstable": the UI warns.
   */
  checkedLanguages: LanguageId[];
}

/** A sample the engine generated; only these can become voices. */
export interface DesignedPreview {
  /** 32 hex digits, a hash of everything that decides the audio. */
  id: string;
  spec: VoiceSpec;
  seed: number;
  language: LanguageId;
  /** What it says (becomes the voice's transcript). */
  text: string;
  modelRevision: string;
  durationSecs: number;
  sampleRate: number;
  createdUnix: number;
}

/** `Voice.source` of a voice added from a ready-made card. */
export interface DesignedSource {
  kind: 'designed';
  spec: VoiceSpec;
  seed: number;
  /** The gallery card, when it came from one. */
  card?: string;
  previewId: string;
  modelRevision: string;
}

/** Where a voice came from: a video or file range, or a ready-made card. */
export type VoiceSource = ReferenceSource | DesignedSource | PresetSource | DefaultSource;

export const listDesignedVoices = () => invoke<Gallery>('list_designed_voices');

/**
 * The sample of card `card` in `language`: generated the first time (about
 * 10 s with OmniVoice loaded, `voice://progress` events), from the cache
 * after. Rejects when OmniVoice is not installed or the card is unknown.
 */
export const previewDesignedVoice = (card: string, language: LanguageId) =>
  invoke<DesignedPreview>('preview_designed_voice', {card, language});

/** Plays a sample on the output device; resolves once it started. */
export const playDesignedPreview = (previewId: string) =>
  invoke<PlaybackId>('play_designed_preview', {previewId});

/**
 * Adds the sample `previewId` as a voice named `name` (OmniVoice, the
 * sample's language; `source.kind` is `designed`). Takes only an id the
 * engine generated. Same name rules and `voice://progress` events as
 * `createVoice`, `replace` included.
 */
export const addDesignedVoice = (previewId: string, name: string, replace: string | null = null) =>
  invoke<Voice>('add_designed_voice', {previewId, name, replace});

export const renameVoice = (id: string, name: string) =>
  invoke<Voice>('rename_voice', {id, name});

/**
 * Changes how a voice speaks: `{speed: 1.1}`, `null` resets a parameter.
 * Checked against its model's parameters, all or nothing; the next sentence
 * said with it uses it (the assistant's own voice included). Never touches
 * its recording or profile. Rejects with the reason when out of range.
 */
export const updateVoiceTuning = (id: string, tuning: Record<string, number | null>) =>
  invoke<Voice>('update_voice_tuning', {id, tuning});

/**
 * Deletes a voice. Its generated audios are kept. Deleting one that is
 * already gone succeeds.
 */
export const deleteVoice = (id: string) => invoke<void>('delete_voice', {id});

/**
 * Transcribes the `dictation` clip with the active speech-to-text model in
 * `language`. `text` may be empty when nothing was recognised.
 */
export const transcribeDictation = (language: LanguageId) =>
  invoke<Transcription>('transcribe_dictation', {language});

// ---------------------------------------------------------------- generated

/**
 * One generated audio. All voices share one list, kept on disk; it survives
 * a restart, and deleting a voice does not delete its audios.
 */
export interface GeneratedClip {
  /** Opaque, unique. */
  id: string;
  /** The text that was spoken. */
  text: string;
  durationSecs: number;
  /** Unix time in milliseconds. */
  createdAt: number;
  /** The voice that spoke it, as it was then (it may be renamed or gone). */
  voiceId: string;
  voiceName: string;
  language: LanguageId;
  /** The model that generated it. */
  model: ModelId;
  /**
   * Seconds making it took (a model load included); absent for audio made
   * before it was timed.
   */
  generationSecs?: number;
}

/**
 * Speaks `text` with the voice `voiceId` and adds the result to the list.
 * Nothing is overwritten: the same text again is a new take (generation is
 * not deterministic). Also records the voice as `settings.lastVoiceId`.
 * Uses the voice's model; rejects if that model is no longer installed.
 */
/** The model's own parameters apply (Settings → Models), for every use. */
export const generateSpeech = (voiceId: string, text: string) =>
  invoke<GeneratedClip>('generate_speech', {voiceId, text});

/** Generated audios of every voice, newest first. */
export const listGenerated = () => invoke<GeneratedClip[]>('list_generated');

/**
 * Plays a generated audio on the selected output. Resolves when playback
 * starts; `audio://playback-ended` follows. Only one sound plays at a time.
 */
export const playGenerated = (id: string) =>
  invoke<PlaybackId>('play_generated', {id});

/**
 * Generates and plays a short test sentence with a newly cloned voice without
 * adding it to the persistent generated list. Resolves when playback starts;
 * `audio://playback-ended` follows.
 */
export const previewClonedVoice = (voiceId: string, text: string) =>
  invoke<PlaybackId>('preview_cloned_voice', {voiceId, text});

/** Writes a generated audio as a WAV file at `path` (absolute). */
export const exportGenerated = (id: string, path: string) =>
  invoke<void>('export_generated', {id, path});

/**
 * Deletes a generated audio, stopping it first if it is playing (then
 * `audio://playback-ended` fires as usual). Deleting one that is already
 * gone succeeds.
 */
export const deleteGenerated = (id: string) =>
  invoke<void>('delete_generated', {id});

// ---------------------------------------------------------------- artifacts

/**
 * What an item on disk is. `user-data` is what the user made (voices,
 * generated audio, settings); `cache` can be deleted without losing anything
 * but time.
 */
export type ArtifactKind = 'model' | 'runtime' | 'user-data' | 'cache';

/**
 * Every item the app may keep on disk. The UI names each one from its id.
 * - `whisper-model`, `parakeet-model`, `qwen3-asr-model`, `voxtral-model`, `nemotron-model`,
 *   `cohere-model`, `granite-model`, `canary-qwen-model`: the folder of every speech-to-text
 *   model file of that family, partial downloads included; `installed` when
 *   at least one model of the family is (per-model state and sizes:
 *   `listSttModels`).
 * - `vad-model`: the hands-free speech detector (Silero VAD, one file of
 *   0.9 MB in `models/vad`), downloaded the first time hands-free is on.
 * - `llm-model`: the folder of the assistant's local language models
 *   (`models/llm`), installed when at least one is (`listLlmModels`).
 * - `cleaner-model`: the reference cleaners' models (`models/cleaners`, one
 *   folder per cleaner), installed when at least one is
 *   (`getCleaningCapability`).
 * - `llama-runtime`: llama.cpp's `llama-server` and its libraries
 *   (`runtimes/llama`), which runs the local language model.
 * - `python-env`: the OmniVoice sidecar's project and virtual environment.
 * - `uv`, `python`, `yt-dlp`: tools downloaded only when the machine lacks
 *   them; listed only when present.
 * - `cache`: uv's package cache, the video audio and library caches.
 * - `recordings`: reference takes of voices being created; listed only
 *   while it holds files.
 * - `settings`: listed only once saved.
 */
export type ArtifactId =
  | 'omnivoice-model'
  | 'whisper-model'
  | 'parakeet-model'
  | 'qwen3-asr-model'
  | 'voxtral-model'
  | 'nemotron-model'
  | 'cohere-model'
  | 'granite-model'
  | 'canary-qwen-model'
  | 'vad-model'
  | 'zonos3-mini-model'
  | 'chatterbox-model'
  | 'audiocpp-model'
  | 'llm-model'
  | 'cleaner-model'
  /** The voice separators (`models/separators`) and Sortformer
   * (`models/diarize`). */
  | 'separator-model'
  | 'diarize-model'
  /** The manifest voice models' files (`models/tts/<id>`). */
  | 'tts-models'
  | 'python-env'
  /** Their Python environments, one per model (`python-envs/<id>`). */
  | 'tts-envs'
  | 'uv'
  | 'python'
  | 'zonos3-mini-runtime'
  | 'chatterbox-runtime'
  | 'audiocpp-runtime'
  | 'llama-runtime'
  | 'yt-dlp'
  | 'voices'
  | 'generated'
  | 'settings'
  | 'cache'
  /** The download memory (`downloads/`): videos' audio, isolated voices, its index. */
  | 'downloads'
  /** The user's task guides (`guides/`), once the folder exists. */
  | 'guides'
  | 'recordings'
  /** The owner's voice print and enrolment phrases (`owner/`), when present. */
  | 'owner-voice'
  /** The speaker recognition model (`models/speaker/`), when this build has one. */
  | 'speaker-model'
  /** The user's model catalogue entries (`catalogue/`), once the folder exists. */
  | 'catalogue'
  /** The user's messaging-site descriptors (`messaging-sites/`), once the folder exists. */
  | 'messaging-sites'
  | 'stats';

export interface Artifact {
  id: ArtifactId;
  kind: ArtifactKind;
  /** Absolute path of the file or folder, whether it exists or not. */
  path: string;
  /** Complete and usable. For user data and caches: present. */
  installed: boolean;
  /**
   * Sum of the file sizes under `path`, symlinks not followed; null when
   * nothing is there. An interrupted download has a size and
   * `installed: false`.
   */
  bytes: number | null;
  /** The download memory only: how many links it remembers. */
  sources?: number;
  /** The download memory only: one video alone is over the cap. */
  overCap?: boolean;
  /** A runtime chosen per computer (audio.cpp): the build installed. */
  build?: RuntimeBuild;
}

/** The build of a runtime in place. */
export interface RuntimeBuild {
  /** Its graphics backend: `cuda`, `vulkan`, `metal`, or `cpu` (processor only). */
  backend: string;
  /** Upstream's name for the build; empty for a local build. */
  variant: string;
  /** Pinned but never run on this kind of computer. */
  untested: boolean;
}

export interface Artifacts {
  /** The app data directory: every artifact lives under it. */
  dataDir: string;
  /**
   * Models and runtimes are always listed, installed or not. Display order
   * within each kind.
   */
  items: Artifact[];
  /**
   * Sum of `bytes`. Files that the uv cache and the Python environment
   * share (clones on macOS, hard links elsewhere) count twice, so this can
   * exceed the space really used.
   */
  totalBytes: number;
}

/**
 * Lists what the app keeps on disk with the space each item uses. Walks the
 * whole data directory: it takes a second or so.
 */
export const listArtifacts = () => invoke<Artifacts>('list_artifacts');

/**
 * Opens the system file manager with `path` selected. `path` must exist and
 * be under `Artifacts.dataDir`, otherwise it rejects.
 */
export const revealPath = (path: string) => invoke<void>('reveal_path', {path});

// ---------------------------------------------------------------- local API

/*
 * The local API lets programs on this machine (AI agents such as Claude
 * Code, or a custom assistant) use Clone Studio through MCP, the Model
 * Context Protocol: an HTTP server on 127.0.0.1 only, every request
 * authenticated with a bearer token. It is OFF by default.
 *
 * What agents can do (MCP tools): list voices and models; speak text with a
 * voice (the audio is added to the generated list, see `onGeneratedAdded`,
 * and played); stop that playback; transcribe an audio file; record the
 * microphone for a few seconds and transcribe it; and REQUEST a voice clone.
 *
 * Agents can never clone a voice themselves. A clone request waits for the
 * user, who must approve it in this UI with the same explicit consent
 * checkbox as the New voice flow (`approveCloneRequest(id, true)`), or
 * reject it. Approval exists only as this command; nothing on the HTTP side
 * can reach it. Requests expire after 10 minutes; at most 3 wait at once.
 *
 * Everything in a `CloneRequest` but its state comes from the agent:
 * untrusted text, to display as plain text only.
 */

/** `getLocalApiStatus` and event `local-api://status`. */
export interface LocalApiStatus {
  /** The user switched it on (`settings.localApiEnabled`). */
  enabled: boolean;
  /**
   * The server is listening. false while disabled, and when enabled but it
   * could not start (then `error` says why, e.g. the port is in use).
   */
  running: boolean;
  port: number;
  /** The MCP endpoint, e.g. "http://127.0.0.1:47615/mcp", running or not. */
  url: string;
  /**
   * The access token (64 hex characters); null until the API is first
   * enabled. Secret: show it masked, with a copy button.
   */
  token: string | null;
  /** Why an enabled server is not running; English. null otherwise. */
  error: string | null;
  /**
   * A ready-to-paste MCP client configuration (pretty-printed JSON, the
   * `mcpServers` shape of Claude Code's `.mcp.json`), with `url` and the
   * token in an Authorization header. null without a token. For Claude
   * Code's command line the UI can also show:
   * `claude mcp add --transport http clone-studio <url> --header "Authorization: Bearer <token>"`.
   */
  mcpConfig: string | null;
}

export const getLocalApiStatus = () =>
  invoke<LocalApiStatus>('get_local_api_status');

/**
 * Switches the local API on or off, saves it, and resolves with the new
 * status. The first time it is switched on a token is generated. A port in
 * use does not reject: the status comes back with `running: false` and
 * `error` (the setting stays on; the user can change the port).
 */
export const setLocalApiEnabled = (enabled: boolean) =>
  invoke<LocalApiStatus>('set_local_api_enabled', {enabled});

/**
 * Saves the port and, if the API is enabled, restarts it there. Rejects
 * outside 1024..65535. Clients must be reconfigured (`mcpConfig` changes).
 */
export const setLocalApiPort = (port: number) =>
  invoke<LocalApiStatus>('set_local_api_port', {port});

/**
 * Replaces the token, at once: clients still using the old one are refused
 * until reconfigured with the new `mcpConfig`.
 */
export const regenerateLocalApiToken = () =>
  invoke<LocalApiStatus>('regenerate_local_api_token');

/** Event `local-api://status`: after any change of the status. */
export const onLocalApiStatus = (cb: (s: LocalApiStatus) => void) =>
  listen<LocalApiStatus>('local-api://status', (e) => cb(e.payload));

/**
 * - `pending`: waiting for the user (the only state that can be answered).
 * - `cloning`: approved, the voice is being cloned (`approveCloneRequest`
 *   has not resolved yet).
 * - `approved`: cloned; `voiceId` is the new voice.
 * - `rejected`: the user refused it.
 * - `failed`: approved but cloning failed; `error` says why.
 * - `expired`: not answered within 10 minutes.
 */
export type CloneRequestState =
  | 'pending'
  | 'cloning'
  | 'approved'
  | 'rejected'
  | 'failed'
  | 'expired';

/** An agent's request to clone a voice. Kept in memory, lost at restart. */
export interface CloneRequest {
  /** Opaque, 16 hex characters. */
  id: string;
  /** The name the voice would get (already trimmed, 1 to 80 characters). */
  name: string;
  language: LanguageId;
  model: ModelId;
  /**
   * What the agent says is spoken in the recording; null if it gave none
   * (then a model that needs a transcript gets one from Whisper at
   * approval, and approval fails if nothing is recognised).
   */
  transcript: string | null;
  /** The file the agent named, as it named it (a copy is kept). */
  sourcePath: string;
  /**
   * Length of the recording as sent, 3 to 30 s. At approval it is trimmed
   * and cut to at most 10 s of speech, like a recorded take.
   */
  durationSecs: number;
  /** Unix time in milliseconds. */
  createdAt: number;
  /** When a pending request expires (Unix ms). */
  expiresAt: number;
  state: CloneRequestState;
  /** The new voice, when `approved`. */
  voiceId: string | null;
  /** Why it failed, when `failed`; English. */
  error: string | null;
}

/**
 * Every clone request still known, newest first: the pending ones and the
 * last 20 that ended (their audio is already deleted).
 */
export const listCloneRequests = () =>
  invoke<CloneRequest[]>('list_clone_requests');

/**
 * Plays a pending request's recording on the selected output, so the user
 * hears whose voice it is. Resolves when playback starts;
 * `audio://playback-ended` follows. Rejects if the request is not pending.
 */
export const playCloneRequest = (id: string) =>
  invoke<PlaybackId>('play_clone_request', {id});

/**
 * The user approves request `id`. `consent` must be true: it is the
 * explicit "I have the consent of the person whose voice this is" checkbox,
 * the same as in the New voice flow; false rejects without any change.
 * Then clones like `createVoice` (`voice://progress` events, same errors)
 * and resolves with the request `approved`, `voiceId` set; `voice://added`
 * and `clone-request://resolved` fire too. If cloning fails the request
 * ends `failed` and this rejects with the reason. Rejects at once if the
 * request is not `pending` ("…is expired and can no longer be answered.").
 * `settings.lastModelId` is not changed.
 *
 * When a voice of the request's name and model already exists this rejects
 * before anything (the request stays pending) unless `replace` is that
 * voice's id (the user chose Overwrite) or `name` gives another name.
 */
export const approveCloneRequest = (
  id: string,
  consent: boolean,
  name: string | null = null,
  replace: string | null = null,
) => invoke<CloneRequest>('approve_clone_request', {id, consent, name, replace});

/**
 * The user refuses request `id`; resolves with it `rejected`. Its audio is
 * deleted. Rejects if it is not `pending`.
 */
export const rejectCloneRequest = (id: string) =>
  invoke<CloneRequest>('reject_clone_request', {id});

/** Event `clone-request://added`: an agent made a request (state `pending`). */
export const onCloneRequestAdded = (cb: (r: CloneRequest) => void) =>
  listen<CloneRequest>('clone-request://added', (e) => cb(e.payload));

/**
 * Event `clone-request://resolved`: a request reached a final state
 * (`approved`, `rejected`, `failed` or `expired`), whoever ended it.
 */
export const onCloneRequestResolved = (cb: (r: CloneRequest) => void) =>
  listen<CloneRequest>('clone-request://resolved', (e) => cb(e.payload));

/**
 * Event `generated://added`: an agent generated an audio (MCP `speak`); it
 * is already in `listGenerated` and may be playing (then
 * `audio://playback-ended` follows). Not emitted for `generateSpeech`.
 * `settings.lastVoiceId` was updated as for `generateSpeech`.
 */
export const onGeneratedAdded = (cb: (c: GeneratedClip) => void) =>
  listen<GeneratedClip>('generated://added', (e) => cb(e.payload));

/**
 * Event `voice://added`: a voice was created other than by `createVoice`
 * (an approved clone request); it is already in `listVoices`.
 */
export const onVoiceAdded = (cb: (v: Voice) => void) =>
  listen<Voice>('voice://added', (e) => cb(e.payload));

// ------------------------------------------------- voice deletion requests

/**
 * Deleting voices at the in-app assistant's request ("supprime toutes les
 * voix sauf la tienne"). The assistant's tool (`request_voice_deletion`)
 * only files a request; nothing is deleted until the user confirms it here
 * with `answerVoiceDeletionRequest(id, true)`. The assistant's own voice is
 * never in a request, and is skipped again at confirmation if it became the
 * assistant's voice meanwhile. One request waits at a time and expires after
 * 10 minutes. Outside agents (the local API) do not have the tool. Generated
 * audios are kept, as with any voice deletion.
 */
export interface NamedVoice {
  id: string;
  name: string;
}

export interface VoiceDeletionRequest {
  id: string;
  voices: NamedVoice[];
  /** Unix ms. */
  createdAt: number;
  expiresAt: number;
}

export interface VoiceDeletionOutcome {
  deleted: NamedVoice[];
  /** Left out because it is the assistant's voice. */
  kept: NamedVoice[];
  /** Could not be deleted, with the reason. */
  failed: [NamedVoice, string][];
}

/** The request waiting for the user, or null. */
export const getVoiceDeletionRequest = () =>
  invoke<VoiceDeletionRequest | null>('get_voice_deletion_request');

/**
 * The user's answer. `confirm: true` deletes. Rejects when the request is
 * no longer waiting (answered, expired).
 */
export const answerVoiceDeletionRequest = (id: string, confirm: boolean) =>
  invoke<VoiceDeletionOutcome>('answer_voice_deletion_request', {id, confirm});

/** Event `voice-deletion://changed`: the waiting request, or null. */
export const onVoiceDeletionRequest = (cb: (r: VoiceDeletionRequest | null) => void) =>
  listen<VoiceDeletionRequest | null>('voice-deletion://changed', (e) => cb(e.payload));

/** Event `voices://changed`: voices were deleted or tuned; reload `listVoices`. */
export const onVoicesChanged = (cb: () => void) => listen<null>('voices://changed', () => cb());

// ------------------------------------------------- model install requests

/**
 * Installing a model at the in-app assistant's request ("installe Parakeet
 * et utilise-le"). Its tool (`request_model_install`) only files a request,
 * for a model of the app's registries (never a URL), its kind found from the
 * id. Nothing is downloaded until the user confirms here with
 * `answerModelInstallRequest(id, true)`, which installs it in the shared
 * install slot (progress: `model://progress` or `stt-model://progress`,
 * cancel: `cancelModelInstall`) and then, when `useIt`, uses it: the
 * speech-to-text model in use, or the default model for new voices. One
 * request waits at a time and expires after 10 minutes. Outside agents do
 * not have the tool.
 */
export type ModelKind = 'voice' | 'speech-to-text';

export interface ModelInstallRequest {
  id: string;
  kind: ModelKind;
  modelId: string;
  name: string;
  /** 0 when already installed: the request is then only to use it. */
  downloadBytes: number;
  licence: string;
  /** Pinned source page for a Whisper file proposed online, or the page of a gated model. */
  sourceUrl?: string | null;
  useIt: boolean;
  /** Upstream's terms for gated files, verbatim (English). */
  gateTerms?: string | null;
  /** Where those terms are accepted with a Hugging Face account. */
  gateUrl?: string | null;
  /** A model split by language: the languages this install takes. */
  languages?: LanguageId[];
  /** Gated cloning parts: taken (true) or not, without a token (false). */
  cloning?: boolean | null;
  /** A runtime installed just before the model: its name and size in bytes. */
  runtime?: [string, number] | null;
  createdAt: number;
  expiresAt: number;
}

export interface ModelInstallOutcome {
  installed: boolean;
  used: boolean;
}

export const getModelInstallRequest = () =>
  invoke<ModelInstallRequest | null>('get_model_install_request');

/**
 * The user's answer. `confirm: true` resolves once the model is installed
 * (and used); rejects with `'cancelled'` after `cancelModelInstall`, or when
 * another install holds the slot.
 */
export const answerModelInstallRequest = (id: string, confirm: boolean) =>
  invoke<ModelInstallOutcome>('answer_model_install_request', {id, confirm});

/**
 * "Install cloning too (token needed)" on a request without its gated
 * cloning parts: the request is set aside and the settings open at the
 * Hugging Face token; once one is saved the install is offered again, with
 * cloning. Nothing downloads.
 */
export const installCloningToo = (id: string) => invoke<void>('install_cloning_too', {id});

/** Event `model-install-request://changed`: the waiting request, or null. */
export const onModelInstallRequest = (cb: (r: ModelInstallRequest | null) => void) =>
  listen<ModelInstallRequest | null>('model-install-request://changed', (e) => cb(e.payload));

/**
 * Removing a voice model at the in-app assistant's request ("supprime
 * Qwen"). Its tool (`request_model_removal`) only files a request, for a
 * manifest model that is installed and is not the model of the assistant's
 * own voice; `answerModelRemovalRequest(id, true)` removes it (`removeModel`).
 * The voices made with it are listed: they stay, silent until reinstalled.
 * One request at a time, 10 minutes.
 */
export interface ModelRemovalRequest {
  id: string;
  modelId: string;
  name: string;
  /** On disk now (files and environment). */
  bytes: number;
  /** Names of the user's voices made with it. */
  voices: string[];
  createdAt: number;
  expiresAt: number;
}

export const getModelRemovalRequest = () =>
  invoke<ModelRemovalRequest | null>('get_model_removal_request');

/** The user's answer; resolves with whether the model was removed. */
export const answerModelRemovalRequest = (id: string, confirm: boolean) =>
  invoke<boolean>('answer_model_removal_request', {id, confirm});

/** Event `model-removal-request://changed`: the waiting request, or null. */
export const onModelRemovalRequest = (cb: (r: ModelRemovalRequest | null) => void) =>
  listen<ModelRemovalRequest | null>('model-removal-request://changed', (e) => cb(e.payload));

/**
 * A catalogue entry the in-app assistant proposed for a model the app does
 * not know (`propose_model_entry`): a shipped adapter running another
 * checkpoint, language or voice pack. The engine resolved it against the
 * Hub (pinned commits, sizes, SHA-256, the licence from the model card);
 * nothing is saved before `answerModelEntryRequest(id, true)`, which saves
 * it under the user catalogue, adds it without a restart and offers its
 * install (the normal install request). One at a time, 10 minutes.
 */
export interface ProposedEntrySource {
  /** "owner/name" on Hugging Face. */
  repo: string;
  /** The pinned commit. */
  commit: string;
  /** The model card at that commit. */
  page: string;
  /** The licence its card declares. */
  licence: string;
}

export interface ProposedEntry {
  id: string;
  name: string;
  description: string;
  /** The shipped entry whose adapter runs it, and its name. */
  adapter: string;
  adapterName: string;
  sources: ProposedEntrySource[];
  codeLicence: string;
  /** From the model card(s). */
  weightsLicence: string;
  /** What the assistant claimed, when the card says otherwise. */
  claimedLicence: string | null;
  commercialUse: boolean;
  downloadBytes: number;
  environmentBytes: number;
  languages: string[];
  clones: boolean;
  presetCount: number;
  fileCount: number;
}

export interface ModelEntryRequest {
  id: string;
  entry: ProposedEntry;
  createdAt: number;
  expiresAt: number;
}

export const getModelEntryRequest = () =>
  invoke<ModelEntryRequest | null>('get_model_entry_request');

/** The user's answer; resolves with the new model's id, or null when refused. */
export const answerModelEntryRequest = (id: string, accept: boolean) =>
  invoke<string | null>('answer_model_entry_request', {id, accept});

/** Event `model-entry-request://changed`: the waiting proposal, or null. */
export const onModelEntryRequest = (cb: (r: ModelEntryRequest | null) => void) =>
  listen<ModelEntryRequest | null>('model-entry-request://changed', (e) => cb(e.payload));

// ---------------------------------------------------------------- assistant

/*
 * The assistant (named by the `assistant.name` setting, empty until the
 * user gives a name: there is no default one): the user talks to it by text or by voice; it answers aloud with
 * one of their cloned voices and can use Clone Studio's tools (the same
 * tools as the local API: list voices and models, speak, stop speaking,
 * transcribe a file, listen, request a voice clone, get a clone request,
 * get and update settings, plus `show_view`, which only the in-app
 * assistant has: it opens a view, see `onShowView`). It is an LLM agent
 * running in the app.
 *
 * - The LLM is chosen per provider: `local` (default: a model run on this
 *   machine by the managed llama.cpp server, nothing leaves the machine),
 *   `anthropic` (Claude), `openai` (ChatGPT/OpenAI), or `custom` (any
 *   OpenAI-compatible endpoint). See "Providers" below.
 * - Speech in and out stays local in every case: the microphone is
 *   transcribed by the active speech-to-text model, and answers are spoken
 *   by the app's own voice models. The LLM only ever gets text.
 * - Consent: the assistant can only REQUEST a voice clone. The request
 *   appears in the same approval flow as agents' requests
 *   (`onCloneRequestAdded`, `approveCloneRequest(id, true)`); nothing the
 *   assistant does can approve it.
 * - Conversations live in memory for the session only (not saved to disk);
 *   `newAssistantConversation` starts over. Restarting the app forgets them.
 */

// ------------------------------------------------ assistant: local models

/**
 * A local language model: one GGUF file, pinned to a commit and a hash, run
 * by llama.cpp's `llama-server`. Ids are stable strings from the backend's
 * registry, e.g. "gemma-4-12b-it-q4_k_m"; new ones appear without a contract
 * change.
 */
export type LlmModelId = string;

export interface LlmModelInfo {
  id: LlmModelId;
  /** Product name, e.g. "Gemma 4 12B it (Q4_K_M)". Not translated. */
  name: string;
  /** Hugging Face repo, file in it and commit. */
  repo: string;
  file: string;
  revision: string;
  /** Size of the file: the download and the space on disk. */
  bytes: number;
  sha256: string;
  /** SPDX id of the weights' licence, e.g. "Apache-2.0". */
  license: string;
  /** Context window the app runs it with, in tokens (16384). */
  contextSize: number;
  /**
   * Approximate memory it takes while loaded (weights, cache, buffers), in
   * bytes, measured on the trial machine: ~9.5 GB for Gemma 4 12B. Show it
   * next to the model: on 16 GB machines it cannot stay loaded next to
   * OmniVoice (see "Memory").
   */
  approxMemoryBytes: number;
  /** The file is on disk, complete. */
  installed: boolean;
  /** The model the local provider uses. Exactly one is selected. */
  selected: boolean;
  /** It is in memory right now. */
  loaded: boolean;
  /** The recommended model (Gemma 4 12B: 93 % success in the trial). */
  isDefault: boolean;
}

/** `llama-server`, the runtime of local models (`runtimes/llama/`). */
export interface LlmRuntimeInfo {
  /** Installed and complete. `installLlmModel` installs it when missing. */
  installed: boolean;
  /** llama.cpp release, e.g. "b12588"; null when not installed. */
  build: string | null;
  bytes: number | null;
  /**
   * A prebuilt runtime exists for this platform (macOS arm64 today), or a
   * development folder is set. When false, the local provider cannot work:
   * the UI should say so and offer a hosted provider.
   */
  supported: boolean;
  /** The server process runs (a model is loaded). */
  running: boolean;
  loadedModelId: LlmModelId | null;
}

/** Event `llm-model://progress` while `installLlmModel` runs. */
export interface LlmModelProgress {
  model: LlmModelId;
  /**
   * Bytes over the whole install: the runtime archive (~17 MB, first time
   * only) then the model file. The first event counts what a resumed
   * download already has.
   */
  downloadedBytes: number | null;
  totalBytes: number | null;
  /** The file being fetched or copied; English. */
  message: string | null;
}

/** Every local model the app knows, installed or not, recommended first. */
export const listLlmModels = () => invoke<LlmModelInfo[]>('list_llm_models');

export const getLlmRuntime = () => invoke<LlmRuntimeInfo>('get_llm_runtime');

/**
 * Downloads a local model (and the runtime first if it is missing), with
 * resumable byte progress, and resolves with the updated list. Installing
 * does not select it. Shares the install slot with `installModel` and
 * `installSttModel`: rejects at once while any install or `runSetup` runs;
 * `cancelModelInstall` cancels it (then it rejects with exactly
 * `'cancelled'`; partial downloads resume next time). The Gemma file is
 * 7.1 GB: confirm with the user before starting.
 */
export const installLlmModel = (id: LlmModelId) =>
  invoke<LlmModelInfo[]>('install_llm_model', {id});

export const onLlmModelProgress = (cb: (p: LlmModelProgress) => void) =>
  listen<LlmModelProgress>('llm-model://progress', (e) => cb(e.payload));

/**
 * Deletes a local model's file (unloading it first if it is loaded) and
 * resolves with the updated list. Removing the selected model is allowed;
 * the local provider then fails with `local-model` until another is
 * installed and selected. Rejects while a model install runs.
 */
export const removeLlmModel = (id: LlmModelId) =>
  invoke<LlmModelInfo[]>('remove_llm_model', {id});

/**
 * Makes `id` the local provider's model and saves the choice. Rejects if it
 * is not installed. A loaded model of another id is unloaded at once.
 */
export const selectLlmModel = (id: LlmModelId) =>
  invoke<LlmModelInfo[]>('select_llm_model', {id});

/** Frees the local model's memory now (it reloads on the next turn). */
export const unloadLlm = () => invoke<void>('unload_llm');

// ----------------------------------------------- assistant: memory rule

/*
 * Memory. Target machines have 16 GB. The local model (8 to 9.5 GB for
 * Gemma 4 12B) and OmniVoice (2 to 4 GB) are never in memory together; the
 * local model can stay loaded next to ZONOS3-Mini (1.6 GB) and the
 * speech-to-text model (<1 GB).
 * - When a turn needs the local model while OmniVoice is loaded, OmniVoice
 *   is unloaded first (`tts-unloaded`), then the model loads (a few seconds
 *   when the file is in the OS cache, longer otherwise).
 * - When OmniVoice is needed (the assistant speaks with an OmniVoice voice,
 *   the user generates or clones with OmniVoice), the local model is
 *   unloaded first (`llm-unloaded`, reason `omnivoice`) after the request in
 *   flight, and reloads on the next turn. This works but costs a model swap
 *   (seconds to tens of seconds) every time: ZONOS3-Mini voices are "fast"
 *   for the assistant (`AssistantVoice.fast`), recommend one.
 * - The local model is unloaded after 5 minutes without use (`idle`).
 * - With a hosted provider no language model is loaded locally, so every
 *   voice is fast.
 */

/** Why the local model left memory. */
export type LlmUnloadReason =
  | 'idle'
  | 'omnivoice'
  | 'requested'
  | 'shutdown'
  | 'model-changed'
  | 'removed';

/** Event `assistant://memory`: a model entered or left memory. */
export type MemoryEvent =
  | {kind: 'llm-loading'; model: LlmModelId}
  | {kind: 'llm-ready'; model: LlmModelId; loadSecs: number}
  | {kind: 'llm-unloaded'; model: LlmModelId; reason: LlmUnloadReason}
  | {kind: 'llm-load-failed'; model: LlmModelId; error: string}
  /** OmniVoice was unloaded to make room for the local model. */
  | {kind: 'tts-unloaded'; model: ModelId; reason: 'llm'};

export const onAssistantMemory = (cb: (e: MemoryEvent) => void) =>
  listen<MemoryEvent>('assistant://memory', (e) => cb(e.payload));

// ------------------------------------------------- assistant: providers

/**
 * Where the assistant's language model runs. `claude-cli`, `codex-cli` and
 * `agy-cli` are the vendors' own command-line agents (Claude Code, OpenAI
 * Codex, Google's Antigravity CLI) run
 * on the user's existing sign-in (their subscription, no API key here),
 * restricted to Clone Studio's tools, which they call over a private MCP
 * instance; see `CliStatus`. `opencode-cli` is opencode, run the same way on
 * the providers the user connected in it.
 */
export type LlmProviderKind =
  | 'local'
  | 'anthropic'
  | 'openai'
  | 'google'
  | 'custom'
  | 'claude-cli'
  | 'codex-cli'
  | 'agy-cli'
  | 'opencode-cli';

/**
 * What leaves the machine with a provider, ids for the UI to word:
 * - `conversation`: what the user types and the assistant answers.
 * - `transcriptions`: the text of what the user says, and of audio files
 *   the assistant transcribes (never the audio).
 * - `voice-list`: names, ids and languages of the user's voices (no audio,
 *   no file paths).
 * - `tool-results`: what the tools return (voice and model lists,
 *   transcripts, clone request states, file paths the user mentioned).
 * - `instructions`: the assistant's system prompt.
 * - `pasted`: text and images the user pastes or drops on the assistant's
 *   view.
 * - `guides`: the task guides a request uses (built-in or the user's).
 */
export type PrivacyItem =
  | 'conversation'
  | 'transcriptions'
  | 'voice-list'
  | 'tool-results'
  | 'instructions'
  | 'pasted'
  | 'guides';

export interface PrivacyNotice {
  /** False for `local`, and for `custom` on this machine (localhost). */
  leavesMachine: boolean;
  /** Host it goes to, e.g. "api.anthropic.com"; null when nothing leaves. */
  destination: string | null;
  /** Empty when nothing leaves. */
  sent: PrivacyItem[];
  /**
   * Never sent: `audio` (recordings, voices and generated speech: speech
   * recognition and synthesis run locally) and
   * `api-keys-of-other-providers`.
   */
  neverSent: string[];
  /**
   * CLI providers: the vendor's coding agent that receives it
   * (`claude-code`, `codex`, `antigravity`), run with the user's own
   * subscription and restricted here to Clone Studio's tools; `destination`
   * is then the vendor ("Anthropic", "OpenAI", "Google"). null for an API
   * provider.
   */
  delegatedAgent: 'claude-code' | 'codex' | 'antigravity' | null;
  /** A note on the vendor's terms: on Gemini's free tier Google may use the content to improve its products. */
  termsNote: 'google-free-tier' | null;
}

/**
 * A CLI provider's program, checked without sending anything to the vendor
 * (its `--version` and its own sign-in status command; credentials are
 * never read). Refreshed at most once a minute, or by
 * `testProviderConnection`.
 */
export interface CliStatus {
  installed: boolean;
  /** Where it was found (the configured path, a usual place, or the login shell's PATH). */
  path: string | null;
  version: string | null;
  /** Older versions are refused: the restricting flags were verified with this one. */
  minimumVersion: string;
  /** null when it could not be told. */
  loggedIn: boolean | null;
  /** How it is signed in, without identity: "claude.ai (max)", "ChatGPT", "API key". */
  account: string | null;
  /** Everything a turn needs is there. */
  usable: boolean;
  /** Why not: `cli-not-found`, `cli-too-old` or `cli-not-logged-in`. */
  problem: AssistantErrorKind | null;
  /** The problem in English, with the command to run. */
  message: string | null;
  /** What the user runs in a terminal to sign in, e.g. "claude auth login". */
  loginCommand: string;
  /** Unix ms. */
  checkedAt: number;
}

/** How sure a list of effort levels is. */
export type EffortSource =
  /** From the provider's models endpoint, for this exact model. */
  | 'models-api'
  /** From the provider's documentation (checked 2026-11-20). */
  | 'documented'
  /**
   * The API's whole vocabulary; this model may reject some levels, and a
   * turn then fails with `unsupported-effort`. Label them as unverified.
   */
  | 'unverified'
  /** The provider or model has no effort setting: hide the control. */
  | 'not-applicable';

/**
 * The effort levels to offer for one provider and model, lowest first.
 * - `local`: `off` / `on`, the model's thinking mode (off is what the trial
 *   validated: faster answers; on thinks before answering, slower). Label
 *   it "Thinking" or "Réflexion", not "effort".
 * - `anthropic`: `low`, `medium`, `high`, `xhigh`, `max` as the model
 *   supports (sent as `output_config.effort`).
 * - `openai`: `none`, `minimal`, `low`, `medium`, `high`, `xhigh`, `max` as
 *   the model supports (sent as `reasoning.effort`).
 * - `custom`: not applicable.
 * - `claude-cli`: `low` … `max` (`--effort`); `codex-cli`: the model's own
 *   levels from Codex's catalog (`model_reasoning_effort`). For both, no
 *   choice means `low` (the default shown), for quick spoken answers.
 * Choosing no level (null) always works: nothing is sent and the model's
 * default (`default`) applies.
 */
export interface EffortOptions {
  levels: string[];
  default: string | null;
  source: EffortSource;
  /** The request field, for a tooltip; null when not applicable. */
  parameter: string | null;
}

/** One provider's settings, as the UI may see them. */
export interface ProviderSettings {
  kind: LlmProviderKind;
  /**
   * Model id. `local`: the selected local model (change it with
   * `selectLlmModel`). Hosted: the chosen id, or the first suggestion until
   * one is chosen. `custom`: what the user typed ('' until then).
   */
  model: string;
  /** The chosen effort level; null = provider default (not sent). */
  effort: string | null;
  /** Levels valid for `model` (see `EffortOptions`). */
  effortOptions: EffortOptions;
  /** `custom` only: the base URL (e.g. "https://host/v1"); null otherwise. */
  baseUrl: string | null;
  /** An API key is saved. Hosted providers need one; `custom` may not. */
  apiKeySet: boolean;
  /**
   * The saved key, masked: first 7 and last 4 characters, e.g.
   * "sk-ant-…a1b2" ("••••" for a short key); null without a key. The full
   * key is never sent back to the UI.
   */
  apiKeyHint: string | null;
  /** `model`'s name and version ("Claude Haiku 5.5"), when known. */
  modelName: string | null;
  /**
   * What leaves the machine with this provider: shown as information, there
   * is nothing to accept (a provider is ready on its key or sign-in and model).
   */
  privacy: PrivacyNotice;
  /**
   * Models to propose before a list is fetched (never the only option), with
   * their names: for `claude-cli` Claude Code's models (it cannot list them).
   */
  suggestedModels: ProviderModel[];
  /**
   * CLI providers: the program's state; null for the others (no API key
   * there: `apiKeySet` stays false). `model` may be '' for `codex-cli`
   * (Codex's first listed model is used).
   */
  cli: CliStatus | null;
  /** CLI providers: the program path the user entered; null = looked for. */
  cliPath: string | null;
}

export interface AssistantProviders {
  /** The provider turns use. `local` by default. */
  active: LlmProviderKind;
  /** One entry per kind, in the order local, anthropic, openai, google, custom, claude-cli, codex-cli, agy-cli, opencode-cli. */
  providers: ProviderSettings[];
}

/** How a provider is reached (`cs_server::brains::Access`). */
export type BrainAccess = 'subscription' | 'api_key' | 'this_computer' | 'endpoint';

/** One of the variants a model is offered in; its `id` is a model id of the provider. */
export interface BrainCardVariant {
  id: string;
  label: string;
  /** The variant in use. */
  current: boolean;
}

/** A model a provider offers, as a row of its card. */
export interface BrainCardModel {
  /** The id requests use; null: the program's own default model. */
  id: string | null;
  /** Its name as shown; '' for the program's default model. */
  name: string;
  /** The model answering now (its provider is the one in use). */
  current: boolean;
  /** The provider's model recommended for conversation. */
  recommended: boolean;
  /** An earlier version: folded behind "show older models" unless in use. */
  earlier: boolean;
  /** A local model's download size. */
  diskBytes: number | null;
  /** Why it cannot be chosen now, as the backend says it; null: it can. */
  unavailable: string | null;
  /** The effort levels it takes (level ids, in the provider's order); empty: none. */
  efforts: string[];
  /** Its variants, when it has several. */
  variants: BrainCardVariant[];
}

/** A provider of a {@link BrainCard}. */
export interface BrainCardProvider {
  /** `local`, `anthropic`, `claude-cli`, `codex-cli`, `agy-cli`... */
  provider: string;
  /** The provider's icon, chosen by the backend (the same on the stage). */
  icon: string;
  /** The provider's name, as written. */
  name: string;
  /** Its card's title when it is a name (a program's); null: said by its access. */
  title: string | null;
  access: BrainAccess;
  /** The account a program signs in to ("Claude", "ChatGPT", "Google"), for `subscription`. */
  account: string | null;
  /**
   * `ready`, or why not: `needs_key`, `needs_endpoint`, `needs_model`,
   * `not_signed_in`, `cli_missing`, `runtime_missing`,
   * `model_not_installed`...
   */
  state: string;
  /** The brain answering now. */
  current: boolean;
  /** The id of the model it uses ('' when a program uses its default). */
  modelId: string;
  /** The effort level it answers at, when its model takes one. */
  effort: string | null;
  /** False for a program whose models were never listed (they come with its setup). */
  modelsKnown: boolean;
  /** Its models in display order; empty for a provider to set up. */
  models: BrainCardModel[];
}

/**
 * One card of the assistant's providers. Several providers share a card
 * only while they are reached with a key and none has one.
 */
export interface BrainCard {
  id: string;
  /** Its group: ready to use, or to set up. */
  ready: boolean;
  /** The card of the brain in use (always first). */
  current: boolean;
  providers: BrainCardProvider[];
}

/**
 * The assistant's providers as the cards the stage's list of brains shows,
 * in display order (the one in use first, then those ready to use, then
 * those to set up: `cs_server::current`, never sorted again here).
 */
export const listBrainCards = () => invoke<BrainCard[]>('list_brain_cards');

/**
 * Makes `provider` (with `model`, a model's or a variant's id, and
 * `effort`, both kept when left out) the assistant's brain: the stage
 * list's own switch (`BrainsHost::switch`), applied at once or at the end
 * of a turn that is running. Rejects with the reason when it cannot be.
 */
export const chooseBrain = (choice: {provider: string; model?: string | null; effort?: string | null}) =>
  invoke<void>('choose_brain', {choice});

export const getAssistantProviders = (includeInactive = true) =>
  invoke<AssistantProviders>('get_assistant_providers', {includeInactive});

/**
 * Makes `kind` the provider of the next turns and saves it. Switching away
 * from `local` unloads the local model. A wrapper of the settings document's
 * `assistant.provider`: rejects while `kind` is not ready (no key, no model,
 * a CLI not signed in; the option's `reason` says which).
 */
export const setActiveProvider = (kind: LlmProviderKind) =>
  invoke<AssistantProviders>('set_active_provider', {kind});

/**
 * Changes a provider's model, effort or (custom only) base URL; fields left
 * out are kept. Rejects an effort outside the provider's vocabulary, a
 * custom URL that is not https (http only for localhost / 127.0.0.1 / ::1),
 * or one with credentials, query or fragment. `custom` has no effort: any
 * non-null effort rejects. For `local`, `model` is ignored
 * (use `selectLlmModel`) and `effort` is `'off'`, `'on'` or null. CLI
 * providers only: `cliPath`, the program's full path (null or '' = look
 * for it).
 */
export const updateProvider = (
  kind: LlmProviderKind,
  patch: {model?: string; effort?: string | null; baseUrl?: string | null; cliPath?: string | null},
) => invoke<AssistantProviders>('update_provider', {kind, patch});

/**
 * Saves the API key of `kind` (not `local`) in the settings file (readable
 * by the user only), trimmed; an empty key rejects. Never logged, never
 * returned (see `apiKeyHint`). Keys are sent only to their provider's
 * official API host (api.anthropic.com, api.openai.com) or, for `custom`,
 * to its base URL. Clears the cached model list.
 */
export const setProviderApiKey = (kind: LlmProviderKind, apiKey: string) =>
  invoke<AssistantProviders>('set_provider_api_key', {kind, apiKey});

export const clearProviderApiKey = (kind: LlmProviderKind) =>
  invoke<AssistantProviders>('clear_provider_api_key', {kind});

/** One model a provider offers. */
export interface ProviderModel {
  /** What requests use (for `claude-cli`, an alias such as `haiku`, or a full id). */
  id: string;
  /** Its name and version ("Claude Haiku 5.5"), when the provider or the app knows it. */
  displayName: string | null;
  /** One line about it, English (Claude Code's or Codex's description). */
  note: string | null;
  /** The key the UI translates `note` by (`strings.brain.modelNotes`), when the app's. */
  noteKey: 'fastest' | 'efficient' | 'everyday' | 'toughest' | 'earlier' | null;
  /** Context window in tokens, when the provider says. */
  contextTokens: number | null;
  /**
   * Effort levels the provider says this model accepts (Anthropic does);
   * null when unknown, [] when it takes none. A program whose own list has
   * one entry per model and level (Antigravity CLI) is listed here as one
   * model per base model, with its levels.
   */
  efforts: string[] | null;
  /**
   * The level that applies when none is chosen, when the provider's list
   * tells it (for a list of one entry per level: the level of the entry
   * listed first for the model). Absent or null: not told.
   */
  defaultEffort?: string | null;
  /**
   * An earlier version the provider still offers beside its current models
   * (its own declaration, never read from a name). Absent: a current one.
   */
  earlier?: boolean;
  /**
   * The variants the model is offered in, when the provider's list names
   * one entry per variant: each with the id requests use for it; `id` is
   * then the first listed. Absent: the model is offered as it is.
   */
  variants?: ModelVariant[];
}

/** One variant of a model: its id for requests, and what names it among the others. */
export interface ModelVariant {
  id: string;
  label: string;
}

export interface ProviderModelList {
  /** As fetched from the provider's models endpoint; [] when not fetched. */
  models: ProviderModel[];
  /** Models to propose (e.g. the current Claude family, named); any id can be typed. */
  suggested: ProviderModel[];
  /** When `models` was fetched (Unix ms); null if never. */
  fetchedAt: number | null;
  /** True when `models` comes from the cache (no request was made). */
  fromCache: boolean;
  /** Why the fetch failed (no key, auth...); null on success. */
  error: AssistantError | null;
}

/**
 * The models of `kind`, fetched live from the provider's models endpoint
 * with the saved key and cached for the session; `refresh` forces a new
 * fetch. `local` lists nothing (use `listLlmModels`). `custom` fetches
 * `{baseUrl}/models` (with the key if one is set). `codex-cli` lists
 * Codex's own catalog (`codex debug models`); `claude-cli` lists the app's
 * table of Claude Code's models (it cannot list them itself): each current
 * model once by name, its alias as the id, then earlier versions by full id. Never rejects for a
 * provider error: see `error`.
 */
export const listProviderModels = (kind: LlmProviderKind, refresh: boolean) =>
  invoke<ProviderModelList>('list_provider_models', {kind, refresh});

/**
 * Effort levels for `model` of `kind` (e.g. a model id the user is typing),
 * from the cached model list when it says, else the documented table.
 */
export const getEffortOptions = (kind: LlmProviderKind, model: string) =>
  invoke<EffortOptions>('get_effort_options', {kind, model});

export interface ConnectionTest {
  ok: boolean;
  /** One line, English: "Connected: 12 model(s) available." or the error. */
  message: string;
  errorKind: AssistantErrorKind | null;
  latencyMs: number | null;
  modelCount: number | null;
}

/**
 * Checks the saved key with the cheapest authenticated call (listing the
 * models; no tokens are spent). No conversation data is sent. For `local`: checks that the runtime and the
 * selected model are installed (nothing is loaded). For a CLI provider:
 * checks the program again (found, version, signed in; see `CliStatus`),
 * sending nothing to the vendor.
 */
export const testProviderConnection = (kind: LlmProviderKind) =>
  invoke<ConnectionTest>('test_provider_connection', {kind});

// -------------------------------------------------- assistant: settings

export interface AssistantSettings {
  /**
   * The voice answers are spoken with. null: automatic, which is the last
   * used ZONOS3-Mini voice, else the newest ZONOS3-Mini voice, else the last
   * used voice, else none (answers are text only).
   */
  voiceId: string | null;
  /** Speak answers aloud (true by default). false: text only. */
  speak: boolean;
  /**
   * Language the assistant answers in, of its spoken phrases and of speech
   * recognition for voice turns: a code of the backend's assistant
   * languages ('fr', 'en', 'de', 'es', 'it', 'pt', 'nl', 'zh', 'ja', 'ko',
   * 'ar', 'he'; the settings document lists them). null until set: the UI
   * should set it to its own language at first use (the backend then falls
   * back to 'en').
   */
  language: string | null;
  /**
   * Turn hands-free on when the app starts, once a brain is ready (true by
   * default since settings version 2: the user asked the assistant to
   * listen all the time; older files are migrated once). Whether it was on
   * when the app quit is not kept: a click that paused it lasts until the
   * next launch.
   */
  handsFreeAtLaunch: boolean;
  /** How long a pause ends an utterance (`balanced` by default). */
  handsFreeResponsiveness: HandsFreeResponsiveness;
  /**
   * Whether speaking interrupts the assistant (`speakers` by default; see
   * `HandsFreeInterruption`). Replaces the boolean `handsFreeBargeIn` of
   * settings before version 3: true became `headphones`, false `speakers`.
   */
  handsFreeInterruption: HandsFreeInterruption;
}

/**
 * Voice interruption in hands-free:
 * - `off`: half-duplex; the microphone is not heard while a turn runs or a
 *   sound plays (plus 0.3 s).
 * - `speakers`: the microphone goes through echo cancellation (WebRTC
 *   AEC3), with what the app plays as reference, so the assistant's own
 *   voice is removed; speech over it needs a stricter confirmation (about
 *   0.3 s of clear voice) before it interrupts.
 * - `headphones`: no echo to remove; always heard, normal confirmation.
 */
export type HandsFreeInterruption = 'off' | 'speakers' | 'headphones';

export const getAssistantSettings = () =>
  invoke<AssistantSettings>('get_assistant_settings');

/** Changes and saves the given fields; resolves with all of them. */
export const setAssistantSettings = (patch: Partial<AssistantSettings>) =>
  invoke<AssistantSettings>('set_assistant_settings', {patch});

/** On first use, adopt the interface language before any spoken setup step. */
export async function loadAssistantSettings(uiLanguage: string): Promise<AssistantSettings> {
  const settings = await getAssistantSettings();
  return settings.language === null ? setAssistantSettings({language: uiLanguage}) : settings;
}

/** A voice as the assistant sees it. */
export interface AssistantVoice {
  id: string;
  name: string;
  language: LanguageId;
  model: ModelId;
  /** Its model is installed: it can speak. */
  installed: boolean;
  /**
   * Quick to speak with during a conversation: ZONOS3-Mini voices always;
   * OmniVoice voices only with a hosted provider (with the local model,
   * each answer swaps models, see "Memory"). Recommend a fast voice.
   */
  fast: boolean;
  /** The voice answers are spoken with now (resolved from settings). */
  isAssistantVoice: boolean;
}

/** The user's voices, newest first, for the assistant voice picker. */
export const listAssistantVoices = () =>
  invoke<AssistantVoice[]>('list_assistant_voices');

/** The cloned voice currently selected as active for voice messages. */
export interface ActiveVoice {
  id: string;
  name: string;
}

export const getActiveVoice = () =>
  invoke<ActiveVoice | null>('get_active_voice');

export const clearActiveVoice = () =>
  invoke<void>('clear_active_voice');

export const onActiveVoiceChanged = (cb: (voice: ActiveVoice | null) => void) =>
  listen<ActiveVoice | null>('assistant://active-voice', (e) => cb(e.payload));

// ---------------------------------------------------- assistant: status

/**
 * - `idle`: ready for a turn.
 * - `loading-model`: the local model is loading (no progress fraction; can
 *   take from ~2 s to a minute; `MemoryEvent`s say more).
 * - `listening`: recording the microphone (`startAssistantListening`).
 * - `transcribing`: speech-to-text of the recording.
 * - `thinking`: the language model is working (text may be streaming).
 * - `calling-tool`: a tool runs (`tool` names it).
 * - `speaking`: the answer is being spoken.
 */
export type AssistantPhase =
  | 'idle'
  | 'loading-model'
  | 'listening'
  | 'transcribing'
  | 'thinking'
  | 'calling-tool'
  | 'speaking';

export interface AssistantStatus {
  phase: AssistantPhase;
  /** The tool running, during `calling-tool`. */
  tool: string | null;
  /** The turn in progress; null when idle. */
  turnId: string | null;
  /** Unix ms when this phase began. */
  since: number;
  /** Turns are refused for now, see `AssistantBlock`; null otherwise. */
  blocked: AssistantBlock | null;
}

/**
 * A turn failed with an error that would fail every turn the same way
 * (decided in code, never by the model): `quota-exceeded`, `auth`,
 * `permission-denied`, `model-not-found`, `unsupported-effort`,
 * `insufficient-memory`, `not-configured`, `local-model`. The cause was said aloud once (for a voice turn, with the
 * assistant voice, no model involved). While blocked, hands-free utterances
 * start no turn: a spoken reminder at most every 5 minutes, otherwise
 * silence (`HandsFreeNote` `blocked`); sleep and wake commands still work.
 * Cleared by a settings change of the brain (provider, its key, URL, model,
 * effort, the local model), a successful `testProviderConnection` or the
 * `testConnection` action, a successful turn, or `clearAssistantBlock` (the
 * user's "try again", a click on the stage). Transient errors (`rate-limited`,
 * `overloaded`, `server`, `network`, `timeout`, `interrupted`) are said once
 * (not again within a minute) and never block. The UI keeps a danger state
 * while blocked.
 */
export interface AssistantBlock {
  kind: AssistantErrorKind;
  /** The provider's message, English. */
  message: string;
  /** Unix ms. */
  since: number;
}

export const getAssistantStatus = () =>
  invoke<AssistantStatus>('get_assistant_status');

/** The user asks to try again: clears `AssistantStatus.blocked`. */
export const clearAssistantBlock = () => invoke<AssistantStatus>('clear_assistant_block');

/** Event `assistant://status`: after every phase change. */
export const onAssistantStatus = (cb: (s: AssistantStatus) => void) =>
  listen<AssistantStatus>('assistant://status', (e) => cb(e.payload));

// ----------------------------------------------------- assistant: turns

/**
 * - `not-configured`: settings incomplete (no key, no model, bad URL).
 * - `auth`, `permission-denied`: the key was refused.
 * - `model-not-found`: unknown model or not available to the account.
 * - `unsupported-effort`: the model rejects the chosen effort level.
 * - `invalid-request`: the provider refused the request.
 * - `rate-limited`: too many requests (after a few automatic retries).
 * - `quota-exceeded`: no credit or spending limit reached.
 * - `overloaded`, `server`: the provider failed (after retries).
 * - `network`, `timeout`, `interrupted`: the connection failed, timed out,
 *   or broke in the middle of an answer (the partial text is kept).
 * - `local-model`: the local model is not installed, or failed to start.
 * - `insufficient-memory`: the local model was not loaded because it would
 *   not fit in memory now (`AssistantError.memory` has the figures).
 *   Nothing was unloaded for it. Closing apps and trying again, or a hosted
 *   provider, fixes it.
 * - `protocol`: an answer the app could not read.
 * - `refusal`: the model declined (`message`: its category or reason).
 * - `max-tokens`: the answer was cut by the output limit.
 * - `transcription`: speech-to-text of a voice turn failed.
 * - `cli-not-found`: a CLI provider's program is not on this computer.
 * - `cli-not-logged-in`: it is not signed in; the message names the command
 *   to run in a terminal (the app never signs in for the user).
 * - `cli-too-old`: older than `CliStatus.minimumVersion`.
 * - `cli-untested`: a later series than the one tested (opencode: only
 *   the series of `CliStatus.minimumVersion` is accepted).
 * - `cli-unsafe`: the CLI tried to use something other than Clone Studio's
 *   tools (a shell, a file edit...); the run was stopped at once.
 * - `audio`: the microphone could not be used.
 */
export type AssistantErrorKind =
  | 'not-configured'
  | 'auth'
  | 'permission-denied'
  | 'model-not-found'
  | 'unsupported-effort'
  | 'invalid-request'
  | 'rate-limited'
  | 'quota-exceeded'
  | 'overloaded'
  | 'server'
  | 'network'
  | 'timeout'
  | 'interrupted'
  | 'cancelled'
  | 'local-model'
  | 'insufficient-memory'
  | 'protocol'
  | 'refusal'
  | 'max-tokens'
  | 'transcription'
  | 'audio'
  | 'cli-not-found'
  | 'cli-not-logged-in'
  | 'cli-too-old'
  | 'cli-untested'
  | 'cli-unsafe';

export interface AssistantError {
  kind: AssistantErrorKind;
  /** English, for display. */
  message: string;
  /** `insufficient-memory` only; absent otherwise. */
  memory?: MemoryShortfall;
}

/**
 * Memory before loading the local model. The backend compares the model's
 * footprint (`LlmModelInfo.approxMemoryBytes`) with the memory the system
 * has available (macOS: free + inactive + purgeable pages; Linux:
 * `MemAvailable`), plus what loading it frees (OmniVoice, or another local
 * model). Below 75 % of the footprint it refuses (`insufficient-memory`);
 * below the footprint + 1.5 GB it loads and warns (`memory-tight` notice).
 * Where memory cannot be read, it never refuses.
 */
export interface MemoryShortfall {
  /** The local model's id (`LlmModelId`). */
  model: string;
  neededBytes: number;
  availableBytes: number;
}

/**
 * - `complete`: answered (possibly after tools).
 * - `cancelled`: `cancelAssistantTurn` or `newAssistantConversation`.
 * - `error`: see `error`; `answer` holds any text received before it.
 * - `step-limit`: 8 model requests without a final answer; a fixed answer.
 * - `malformed`: the model twice called a tool that does not exist or with
 *   unreadable arguments; a fixed answer.
 * - `refused`: the model declined.
 * - `ignored`: a voice turn heard nothing usable (silence, noise, a word of
 *   one or two letters): nothing was sent to the language model.
 */
export type AssistantTurnOutcome =
  | 'complete'
  | 'cancelled'
  | 'error'
  | 'step-limit'
  | 'malformed'
  | 'refused'
  | 'ignored';

export type AssistantTurnSource = 'text' | 'voice';

/** One tool call of a turn. */
export interface AssistantToolCall {
  callId: string;
  /** The tool's name, e.g. "speak" (not translated). */
  name: string;
  /**
   * One line for people, from the arguments, e.g. `speak « Bonjour »
   * (voice b7d24e10)`. Untrusted model output: show as plain text.
   */
  summary: string;
  /** null while running. */
  ok: boolean | null;
  /** The tool's one-line result or error; null while running. */
  result: string | null;
}

/** Tokens a turn used, when the provider reports them. */
export interface UsageInfo {
  inputTokens: number;
  outputTokens: number;
  /** Input tokens read from the provider's prompt cache, when reported. */
  cachedInputTokens: number | null;
}

export interface SpeechTimings {
  /** Sentences spoken. */
  sentences: number;
  /** Speech generation time, summed. */
  generateSecs: number;
  /** Audio played, summed. */
  audioSecs: number;
  /** From the first sentence ready to be spoken to its playback start. */
  firstAudioSecs: number | null;
  /** Sentences that could not be generated (they were skipped). */
  errors: string[];
  /**
   * The first sentence that was generated but could not be played (English,
   * e.g. the audio output failed to start): the answer was not heard. Show
   * it as such ("Could not play the answer"), apart from `errors`. null
   * when everything generated was played.
   */
  playbackError: string | null;
}

export interface AssistantTimings {
  /** Speech-to-text of a voice turn (load included); null for text turns. */
  transcribeSecs: number | null;
  /**
   * Hands-free turns: the silence waited for after the last word before
   * the utterance counted as finished (the responsiveness setting, to the
   * 32 ms frame). Not part of `totalSecs`, which starts after it. null
   * otherwise.
   */
  endOfSpeechSecs: number | null;
  /** From the start of the language model work to the first visible word. */
  firstTokenSecs: number | null;
  /** To the end of the text. */
  textSecs: number;
  /** Whole turn, transcription and speech included. */
  totalSecs: number;
  /** Time spent loading the local model during the turn (swaps included). */
  modelLoadSecs: number;
  /** Language model requests made (1 to 8). */
  steps: number;
  /** null when the answer was not spoken. */
  speech: SpeechTimings | null;
  /**
   * Where the turn's seconds went, from the end of the user's speech (voice
   * turns) or the start of the turn. Absent for turns that never reached
   * the brain. Also logged as one `turn timing` line.
   */
  timeline?: AssistantTimeline;
}

/** A tool call in `AssistantTimeline`. */
export interface AssistantToolTiming {
  name: string;
  /** When it started, from the timeline's origin. */
  atSecs: number;
  /** How long it ran; null when it never finished (the turn was cut). */
  secs: number | null;
}

/**
 * Seconds from the timeline's origin; null when the mark was not reached.
 * Names, durations and counts only.
 */
export interface AssistantTimeline {
  /** "provider/model effort x". */
  brain: string | null;
  /** The voice's speech model, when the answer was to be spoken. */
  voiceModel: string | null;
  /** A command-line agent: `requestSecs` is its process spawn. */
  cli: boolean;
  sttSecs: number | null;
  /** Handed to the brain (after the hands-free hold for more speech). */
  sentSecs: number | null;
  /** First model request sent, or CLI process spawned. */
  requestSecs: number | null;
  firstTokenSecs: number | null;
  tools: AssistantToolTiming[];
  /** First sentence given to speech synthesis. */
  firstSentenceSecs: number | null;
  /** Its first sample at the output device. */
  firstAudioSecs: number | null;
  /** That sentence's generation time. */
  firstTtsSecs: number | null;
  /** End of the turn, speech included. */
  endSecs: number | null;
  /** Model requests (CLI: processes run). */
  requests: number;
}

/** One exchange: what the user said and what the assistant did. */
export interface AssistantTurn {
  /** Opaque, unique in the session. */
  turnId: string;
  source: AssistantTurnSource;
  /** What the user typed, or the transcription of what they said. */
  userText: string;
  /** The final answer shown (and spoken unless `spokeWithTool`). */
  answer: string;
  outcome: AssistantTurnOutcome;
  error: AssistantError | null;
  toolCalls: AssistantToolCall[];
  /**
   * The model used the `speak` tool: the text after that call was shown
   * but not read aloud (it would repeat what was said).
   */
  spokeWithTool: boolean;
  /** The voice the answer was spoken with; null when not spoken. */
  spokenWith: string | null;
  provider: LlmProviderKind;
  /** The model that answered (provider's id). */
  model: string;
  usage: UsageInfo | null;
  timings: AssistantTimings;
  /** Older turns left out of the request to fit the model's context. */
  droppedTurns: number;
  /** For a voice turn: the transcription (text, model, timings). */
  transcription: Transcription | null;
  /** Unix ms. */
  startedAt: number;
  /**
   * The user cut the answer by speaking (hands-free, `outcome`
   * `cancelled`). `answer` is still everything shown; the conversation the
   * model sees next keeps only what had been said aloud, marked as
   * interrupted.
   */
  interrupted: boolean;
  /**
   * The web pages the turn used (cited by the answer, else read, else the
   * top search results); `show_sources` shows them on the stage.
   */
  sources: WebSource[];
}

/** A web page an answer used. */
export interface WebSource {
  url: string;
  /** The page's title, '' when unknown. */
  title: string;
  /** Host name without `www.`. */
  site: string;
}

/** The same guided provider choice that the assistant starts by voice. */
export async function startAssistantSetup(uiLanguage: string) {
  // The workflow captures the assistant language when it creates its first scene.
  await loadAssistantSettings(uiLanguage);
  return invoke<void>('start_assistant_setup');
}
export const pendingAssistantSetup = () => invoke<LlmProviderKind | null>('pending_assistant_setup');
export const resumeAssistantSetup = () => invoke<void>('resume_assistant_setup');
/**
 * The Assistant tab with a ready brain: the first-run steps left for the
 * owner (first name, assistant voice, voice print) are shown on the stage;
 * nothing when they are done.
 */
export const continueInitialisation = () => invoke<void>('continue_initialisation');

/**
 * Sends a typed message and resolves when the turn has ended (text done
 * and speech finished), with the turn. Rejects at once (without starting a
 * turn) if the text is empty (or over 8000 characters), or another assistant
 * turn (including a voice turn being recorded) is running.
 * Provider and tool failures do not reject: the turn ends with `outcome`
 * `error` and `error` set. Events stream meanwhile (`onAssistantEvent`).
 */
export const sendAssistantText = (text: string) =>
  invoke<AssistantTurn>('send_assistant_text', {text});

/**
 * Starts recording the microphone for a voice turn (status `listening`,
 * `audio://level` events). The user stops it with
 * `stopAssistantListening`; it stops by itself after 120 s and then runs
 * the turn the same way (its result arrives as `assistant://turn`).
 * Rejects if a turn or another recording runs.
 */
export const startAssistantListening = () =>
  invoke<void>('start_assistant_listening');

/**
 * Stops the recording, transcribes it with the active speech-to-text model
 * in `AssistantSettings.language`, and runs the turn with that text
 * (`user-text` event first). Resolves with the turn when it has ended. If
 * nothing usable was heard, nothing is sent to the model: outcome
 * `ignored`. Rejects if not listening.
 */
export const stopAssistantListening = () =>
  invoke<AssistantTurn>('stop_assistant_listening');

/**
 * Cancels the current turn at any point: recording (discarded), model
 * request, running tool (and what the assistant's `speak` plays), speech.
 * The turn resolves with outcome `cancelled`. Does nothing when idle.
 */
export const cancelAssistantTurn = () => invoke<void>('cancel_assistant_turn');

/** The session's turns, oldest first (in memory only, see above). */
export const getAssistantConversation = () =>
  invoke<AssistantTurn[]>('get_assistant_conversation');

/** Cancels any turn and forgets the conversation. */
export const newAssistantConversation = () =>
  invoke<void>('new_assistant_conversation');

// ------------------------------------------------- assistant: hands-free

/*
 * Hands-free conversation: the microphone stays open, speech is detected
 * by itself (Silero VAD, a 0.9 MB model downloaded the first time, with a
 * pinned hash), each utterance is transcribed as soon as the user stops
 * talking, and runs a voice turn exactly like `stopAssistantListening`
 * (`user-text` event, `assistant://turn`); then it listens again.
 *
 * - The assistant listens all the time: at launch, once a brain is ready,
 *   unless `handsFreeAtLaunch` (the settings document's
 *   `handsFree.atLaunch`, on by default) was turned off; the Conversation tab
 *   also turns it on whenever it is shown with a brain ready. A click on the
 *   stage turns it off until the next click or launch. The rail shows the
 *   microphone open whenever `micOpen`.
 * - Sleep and wake, by voice, decided in code (never by the model): awake,
 *   a short command addressed to the assistant ("Nova, mets-toi en
 *   pause", "Nova pause", "go to sleep Nova", "mets-toi en pause"…)
 *   makes it sleep: no turn, nothing sent. Asleep (`sleeping`), the
 *   microphone stays open and each utterance is transcribed locally and
 *   compared with the wake commands only ("Nova, réveille-toi", "wake up
 *   Nova", the name alone…, the name required); anything else is dropped
 *   at once: not shown, not kept, not sent, only counted in the log. The
 *   name is the settings document's `assistant.name` (no default: until the
 *   user gives one, nothing wakes it by voice, only `setAssistantAsleep`),
 *   matched loosely (speech-to-text spells "Nova" as "Novah", "Nowa"…)
 *   plus `assistant.nameSpellings` exactly. A short spoken
 *   acknowledgement on each transition (`assistant.acknowledgements`), with
 *   the assistant voice and no model; the half-duplex rule below keeps it
 *   from being heard as a new utterance. `setAssistantAsleep` is the click.
 *   Off and asleep differ: off closes the microphone; asleep keeps it open
 *   for the wake command only. Turning hands-free off wakes it; the app
 *   always starts awake.
 * - Privacy: nothing is written to disk. Audio outside an utterance is
 *   dropped as it arrives; an utterance's audio is dropped after its
 *   transcription. Nothing reaches the language model (or any provider)
 *   unless an utterance was detected AND its transcription was judged real
 *   speech: empty, hesitation-only and known speech-to-text inventions on
 *   noise ("Sous-titrage Société Radio-Canada"…) are rejected
 *   (`HandsFreeNote` `rejected`), and start no turn.
 * - Echo and interruption (`handsFreeInterruption`). `off`: half-duplex;
 *   while a turn runs (transcribing, thinking, tools, speaking) and while
 *   the app plays any sound, plus 0.3 s, the microphone is not heard
 *   (state `busy`): speech then is ignored, never queued. `speakers`
 *   (default) and `headphones`: it is heard all the time (on loudspeakers
 *   through echo cancellation), and speech during a turn stops it at once:
 *   the speech playing, the sentences queued, the model's request or the
 *   CLI process (note `interrupted`, the turn ends `cancelled` with
 *   `interrupted` true); the new utterance, from its first syllable, is
 *   the next turn, unless it is only a stop word ("stop", "arrête",
 *   "tais-toi", "annule"…: note `stopped`, no turn).
 * - The microphone: any recording (a voice's reference take, dictation in
 *   Generate, the Models comparison take, push to talk, an agent's
 *   `listen`) has precedence: hands-free pauses (`paused`) and resumes by
 *   itself when the recording ends. It stays on while the user looks at
 *   other destinations. Changing the input device moves it there. Closing
 *   the window turns it off.
 */

/** How long a pause ends an utterance: 0.5 s, 0.7 s, 1.1 s. */
export type HandsFreeResponsiveness = 'quick' | 'balanced' | 'patient';

/**
 * - `off`.
 * - `starting`: downloading the speech detector (first time, see
 *   `download`), loading it, opening the microphone.
 * - `waiting`: listening, nobody speaks.
 * - `hearing`: someone speaks; the utterance ends after the pause.
 * - `busy`: a turn runs or a sound plays (half-duplex): not heard. What the
 *   turn does is `AssistantStatus.phase` (`transcribing`, `thinking`,
 *   `speaking`…). With interruption on (`speakers`, `headphones`), a
 *   running turn shows `waiting`/`hearing`.
 * - `paused`: a recording elsewhere has the microphone; resumes after.
 * - `sleeping`: the assistant sleeps; the microphone is open and heard for
 *   the wake command only (no microphone spectrum frames). While asleep, a
 *   transcription in progress or an acknowledgement playing shows `busy`,
 *   and a recording elsewhere `paused`: `asleep` says it sleeps.
 */
export type HandsFreeState =
  | 'off'
  | 'starting'
  | 'waiting'
  | 'hearing'
  | 'busy'
  | 'paused'
  | 'sleeping';

export interface HandsFreeStatus {
  state: HandsFreeState;
  /**
   * Hands-free holds the microphone open (`waiting`, `hearing`, `busy`,
   * `sleeping`): the privacy indicator. False when off, starting, or paused
   * (then the recording that paused it has the microphone, with its own
   * indicator).
   */
  micOpen: boolean;
  /** The assistant sleeps (see `sleeping`). Never true while off. */
  asleep: boolean;
  /** `AssistantSettings.handsFreeInterruption`, as applied. */
  interruption: HandsFreeInterruption;
  /**
   * Off because the user paused it with a press on the voice animation (the
   * Conversation tab or the stage): nothing reopens the microphone by itself
   * until the next press or start.
   */
  userPaused: boolean;
  /**
   * Why it last turned itself off or failed to start (the microphone
   * stopped working, the detector could not be downloaded…), English;
   * null after a clean start or stop.
   */
  error: string | null;
  /** While `starting` the first time: the detector's download. */
  download: {downloadedBytes: number; totalBytes: number} | null;
}

export const getHandsFree = () => invoke<HandsFreeStatus>('get_hands_free');

/**
 * Turns hands-free on or off; resolves with the status. On: downloads the
 * detector if needed, opens the microphone (`audio://level` events flow
 * while it is open), resolves once listening (`waiting`, or `paused` if a
 * recording runs). Rejects if the microphone or the detector cannot be
 * had; the status is then `off` with `error`. Off: releases the
 * microphone at once (a turn in progress goes on). Idempotent.
 */
export const setHandsFree = (on: boolean, automatic = false) => invoke<HandsFreeStatus>('set_hands_free', {on, automatic});
/** Explicit local control: close the microphone and interrupt the current answer. */
export const pauseAssistant = () => invoke<HandsFreeStatus>('pause_assistant');

/**
 * Puts the assistant to sleep or wakes it, as the voice commands do (the
 * click on the stage): `slept`/`woke` notes with `by: 'click'`, and the
 * spoken acknowledgement when `assistant.acknowledgements`. Asleep needs
 * hands-free on (rejects when off). Resolves with the status.
 */
export const setAssistantAsleep = (asleep: boolean) =>
  invoke<HandsFreeStatus>('set_assistant_asleep', {asleep});

/**
 * What a press on the voice animation does (`presence.press` on the stage):
 * stop the answer in progress, retry after a block, wake, finish what the
 * user is saying and answer it now, pause listening, resume listening.
 */
export type PressAction = 'stop' | 'retry' | 'wake' | 'finish' | 'pause' | 'resume';

/**
 * A press on the voice animation, decided by the host with the same rule as
 * the stage's (`press.rs`): an answer in progress (any phase but idle,
 * except a turn still gathering what the user says) → stop it; else
 * blocked → retry; asleep → wake; the user speaking (`hearing`) or a
 * request held for more → finish (the utterance ends now and the request
 * goes at once; with too little voice heard and nothing held, it pauses
 * instead and resolves `pause`); hands-free on → pause (`userPaused`);
 * off → resume. `expected`: the action the screen showed; nothing is done
 * if it no longer holds. Resolves with the action done, or null.
 */
export const pressAssistantPresence = (expected?: PressAction) =>
  invoke<PressAction | null>('press_assistant_presence', {expected: expected ?? null});

/** Event `assistant://hands-free`: after every change of the status. */
export const onHandsFree = (cb: (s: HandsFreeStatus) => void) =>
  listen<HandsFreeStatus>('assistant://hands-free', (e) => cb(e.payload));

/**
 * Why an utterance started no turn:
 * - `empty`: nothing understood (no words, one letter, or two letters with
 *   too little voice to be "No" or "OK").
 * - `filler`: only "euh", "hmm"…
 * - `hallucination`: a phrase speech-to-text writes on noise (subtitle
 *   credits always; "Merci.", "Thank you." with too little voice).
 */
export type HandsFreeRejection = 'empty' | 'filler' | 'hallucination';

/**
 * Event `assistant://hands-free-note`: something heard that is not a turn
 * (they are not part of the conversation; show them briefly). `at`: Unix ms.
 * - `rejected`: an utterance judged not real speech; `text` is what
 *   speech-to-text wrote (untrusted, may be empty), `voicedSecs` how much
 *   voice the detector heard.
 * - `stopped`: a stop word; the speech (if any) was stopped, no turn.
 * - `interrupted`: the user's speech cut turn `turnId` (it ends
 *   `cancelled`, `interrupted`).
 * - `dropped`: an utterance came while a turn was starting (a race with a
 *   typed message): ignored, as speech during a turn is.
 * - `slept`, `woke`: the assistant went to sleep or woke up, by voice or by
 *   a click. Nothing is said about utterances ignored while asleep.
 * - `blocked`: an utterance while `AssistantStatus.blocked`: no turn;
 *   `reminded` when the cause was said aloud again.
 */
export type HandsFreeNote =
  | {kind: 'rejected'; reason: HandsFreeRejection; text: string; voicedSecs: number; at: number}
  | {kind: 'stopped'; text: string; at: number}
  | {kind: 'interrupted'; turnId: string; at: number}
  | {kind: 'dropped'; at: number}
  | {kind: 'slept'; by: 'voice' | 'click'; at: number}
  | {kind: 'woke'; by: 'voice' | 'click'; at: number}
  | {kind: 'blocked'; errorKind: AssistantErrorKind; reminded: boolean; at: number}
  /** A voice that is not the owner's was ignored (owner's voice filter). */
  | {kind: 'not-owner'; at: number};

export const onHandsFreeNote = (cb: (n: HandsFreeNote) => void) =>
  listen<HandsFreeNote>('assistant://hands-free-note', (e) => cb(e.payload));

/** A notice from the provider while a turn runs. */
export type ProviderNotice =
  /**
   * The local model had to be loaded for this request (loading itself shows
   * as the `loading-model` phase and `llm-loading` memory events).
   */
  | {kind: 'model-loaded'; model: string; loadSecs: number}
  /** A rate limit or an overload: retried after `waitSecs`. */
  | {kind: 'retrying'; attempt: number; waitSecs: number; reason: AssistantErrorKind}
  /**
   * The local model was loaded although memory is tight (see
   * `MemoryShortfall`): the computer may slow down. Sent before
   * `model-loaded`.
   */
  | {kind: 'memory-tight'; model: string; neededBytes: number; availableBytes: number};

/**
 * Event `assistant://event`, streamed during a turn, in order:
 * - `user-text`: the turn's user text (for a voice turn, once transcribed).
 * - `delta`: assistant text to append (all steps of the turn; untrusted
 *   model output, render as plain text).
 * - `tool-started` / `tool-finished`: a tool call and its outcome.
 * - `notice`: see `ProviderNotice`.
 * - `speaking`: speech of the answer started (`on: true`) or ended.
 * The turn ends with `assistant://turn`.
 */
export type AssistantEvent =
  | {type: 'user-text'; turnId: string; text: string; source: AssistantTurnSource}
  | {type: 'delta'; turnId: string; text: string}
  | {type: 'tool-started'; turnId: string; callId: string; name: string; summary: string}
  | {
      type: 'tool-finished';
      turnId: string;
      callId: string;
      name: string;
      ok: boolean;
      result: string;
    }
  | {type: 'notice'; turnId: string; notice: ProviderNotice}
  | {type: 'speaking'; turnId: string; on: boolean};

export const onAssistantEvent = (cb: (e: AssistantEvent) => void) =>
  listen<AssistantEvent>('assistant://event', (e) => cb(e.payload));

/** Event `assistant://turn`: a turn ended (also voice turns that auto-stopped). */
export const onAssistantTurn = (cb: (t: AssistantTurn) => void) =>
  listen<AssistantTurn>('assistant://turn', (e) => cb(e.payload));

// ------------------------------------------ assistant: presence spectra

// The assistant's "presence" (the animated face of the Conversation tab)
// follows the sound: the microphone while it listens, its own voice while it
// speaks. Audio runs in Rust, so the backend analyses it and sends spectra.
// Both streams use the same bands and the same value scale:
//
// - Mono. Hann window of about 40 ms (2048 samples at 44.1/48 kHz, 1024 at
//   22.05/24 kHz), power spectrum. Amplitude normalised so that a full-scale
//   sine reads 0 dB.
// - `SPECTRUM_BANDS` bands with log-spaced edges from `SPECTRUM_MIN_HZ` to
//   `SPECTRUM_MAX_HZ`: edge i = MIN * (MAX / MIN) ^ (i / BANDS). A band's value
//   is the mean power of the bins whose centre falls inside it; a band with
//   no bin (the lowest ones) takes the bin nearest its centre frequency.
//   Being a mean (a density), white noise reads flat across the bands, and
//   a pure tone reads below 0 dB in a wide band: about 10·log10(1.5·A² / bins)
//   for amplitude A (1.5: the Hann window's noise bandwidth in bins).
// - Band level in dBFS mapped linearly from [SPECTRUM_FLOOR_DB,
//   SPECTRUM_CEIL_DB] to 0..255, clamped, rounded to an integer.
// - No smoothing over time and no automatic gain: the UI smooths (fast
//   attack, slower release) and adapts the gain itself, and absolute levels
//   let a quiet voice look quiet.
// - Computed in Rust (cs-audio `spectrum.rs`, FFT by `realfft`), off the
//   audio callback: the microphone's samples reach the analysis through a
//   bounded queue that drops chunks rather than delay capture.

/** Bands in every spectrum frame. */
export const SPECTRUM_BANDS = 24;
export const SPECTRUM_MIN_HZ = 80;
export const SPECTRUM_MAX_HZ = 8000;
/** dBFS mapped to 0 and to 255. */
export const SPECTRUM_FLOOR_DB = -70;
export const SPECTRUM_CEIL_DB = -10;

/**
 * Event `assistant://mic-spectrum`: the microphone while the assistant
 * listens, about 30 per second (one every ~33 ms, the window overlapping the
 * previous one). Sent:
 * - Push to talk: from the start of the recording (the `listening` status
 *   comes with it) until it stops for any reason (stop, cancel, time limit).
 *   `turnId` is that voice turn.
 * - Hands-free: while `HandsFreeState` is `waiting` or `hearing` (the
 *   microphone open and heard), never while `busy`, `paused`, `starting` or
 *   `off`. `turnId` is null: no turn exists before an utterance is heard.
 *   With interruption on, frames also flow while a turn runs (the state is
 *   then `waiting`/`hearing` too); on loudspeakers they are of the
 *   echo-cancelled microphone, so the assistant's own voice does not show
 *   as the user's. Frames in `waiting` are mostly room noise:
 *   use `rmsDb` (or `hearing`) to tell the user speaking.
 * The UI treats 250 ms without a frame as the end. `audio://level` keeps
 * being emitted as before.
 */
export interface MicSpectrumFrame {
  /** The push-to-talk turn; null in hands-free. */
  turnId: string | null;
  /** `SPECTRUM_BANDS` integers 0..255, lowest band first. */
  bands: number[];
  /** dBFS of the same window, clamped to [-60, 0] (as `AudioLevel.rmsDb`). */
  rmsDb: number;
}

export const onAssistantMicSpectrum = (cb: (f: MicSpectrumFrame) => void) =>
  listen<MicSpectrumFrame>('assistant://mic-spectrum', (e) => cb(e.payload));

/**
 * Event `assistant://speech-track`: the spectrum of one utterance the
 * assistant is playing, computed from its samples before they are played
 * and sent when its playback starts. One per played audio: each sentence of
 * a spoken answer, and the audio played by the in-app assistant's `speak`
 * tool (not what outside agents play through the local API). No track is
 * sent for a sound that fails to start.
 *
 * A whole track rather than a live stream: the UI plays it against its own
 * clock and interpolates between frames, so the mouth moves smoothly at the
 * display's rate whatever the IPC jitter, with one event per sentence
 * instead of fifty a second. The backend has each sentence whole before
 * playing it (speech is generated a sentence at a time), so the analysis is
 * one pass over samples it already holds.
 *
 * Frame i covers the audio from `i * hopMs` to `i * hopMs + window`, its
 * centre at `i * hopMs + window / 2`; the UI reads frame i at time
 * `startedAt + i * hopMs`.
 */
export interface SpeechTrack {
  turnId: string;
  /** Unique in the session; `assistant://speech-track-ended` names it. */
  utteranceId: string;
  /**
   * Unix ms (system clock, as `Date.now()` in the webview) when the first
   * sample reached the output device, as near as the backend knows: the
   * time of the output stream's first callback plus the latency the audio
   * host reports for it (cpal's playback minus callback timestamps). The
   * event is sent from that first callback, so it usually arrives a few ms
   * after `startedAt`.
   */
  startedAt: number;
  /**
   * Time between frames, ms: 20. The hop is whole samples (20 ms exactly at
   * 22.05, 24, 44.1 and 48 kHz). The window is the ~40 ms analysis window
   * above (1024 samples for OmniVoice's 24 kHz, 2048 for ZONOS's 44.1 kHz);
   * the last frames are zero-padded past the end. `frameCount` is
   * ceil(samples / hop).
   */
  hopMs: number;
  /** Length of the audio. */
  durationSecs: number;
  frameCount: number;
  /**
   * Base64 of `frameCount * (1 + SPECTRUM_BANDS)` bytes: for each frame,
   * the envelope (RMS of the frame in dBFS mapped from [-60, 0] to 0..255),
   * then the `SPECTRUM_BANDS` band values (0..255, as above). About 13 KB of
   * base64 per 10 s of speech at a 20 ms hop.
   */
  frames: string;
}

export const onAssistantSpeechTrack = (cb: (t: SpeechTrack) => void) =>
  listen<SpeechTrack>('assistant://speech-track', (e) => cb(e.payload));

/**
 * Event `assistant://speech-track-ended`: playback of that utterance
 * finished (`finished`) or was cut short (`stopped`: cancel, new
 * conversation, another sound, the output device failing). Sent only for a
 * track that was sent. If it never comes, the UI ends the track 200 ms
 * after its duration.
 */
export interface SpeechTrackEnded {
  turnId: string;
  utteranceId: string;
  reason: 'finished' | 'stopped';
}

export const onAssistantSpeechTrackEnded = (cb: (e: SpeechTrackEnded) => void) =>
  listen<SpeechTrackEnded>('assistant://speech-track-ended', (e) => cb(e.payload));

// ------------------------------------------------------- settings document

/*
 * Every user-facing setting lives in the backend (the settings file under
 * the app data directory); the UI keeps none of its own. The backend
 * describes them as one self-describing document: sections of entries, each
 * with a stable dotted key, its value, a descriptor (type, options, range),
 * whether it can be changed now and why not, and who may change it. A
 * generic client can render it from the English `label`s alone; the app
 * looks its own words up by `labelKey` (falling back to `label`).
 *
 * Changes are patches `{key: value}`, applied all or nothing, through the
 * one validation and side-effect path every caller shares: this UI, the
 * dedicated commands above (thin wrappers now), the in-app assistant's and
 * MCP agents' `get_settings`/`update_settings` tools. Who may change what is
 * enforced in the backend by the descriptor (`who`): a model (the in-app
 * assistant or an MCP agent) may change presentation and voice preferences
 * only (voice, read aloud, language, name and spellings, acknowledgements,
 * responsiveness, voice interruption, visual style and view, and the provider back to
 * `local`); keys, tokens, hosted providers and endpoints, the local API, audio devices, model choices and launch
 * listening are the user's.
 *
 * Secrets (`secret`) never carry their value: only whether one is set and a
 * masked hint. A patch sets one with a string and clears it with null.
 */

/** Who may change a setting (or choose an option). */
export type SettingWho = 'user' | 'user-and-assistant' | 'user-and-brain-switch';

export type SettingValue = boolean | number | string | string[] | null;

/**
 * Why something cannot be done now. `code` is stable; `message` English,
 * never shown as is outside English (`settingText.reasonText` maps codes).
 * `assistant.voiceFor.<lang>`: `main-language` (the main voice speaks it:
 * nothing to choose), `no-voice` (no voice of that language, none to adopt).
 */
export interface SettingReason {
  code: string;
  message: string;
}

/**
 * Asked before the change: for a boolean, before turning it on; for a
 * secret, before clearing it; for an action, before running it; for an
 * option, before choosing it.
 */
export interface SettingConfirm {
  key: string;
  message: string;
}

export interface SettingOption {
  /** null is a real choice ("automatic", "provider default"). */
  value: string | null;
  /** null for a proper name (a voice, a device, a model). */
  labelKey: string | null;
  label: string;
  /**
   * On a model list: `settings.model.notes.<noteKey>` for a model's note;
   * `settings.model.recommended` or `settings.model.recommended.<noteKey>`
   * on the provider's model recommended for conversation (best response
   * time for its intelligence; a provider chosen with no model of its own
   * starts on it, with a low effort).
   */
  hintKey: string | null;
  /** A short note: "0.5 s", "Fast", "Not verified for this model". */
  hint: string | null;
  /** Shown grouped by this (a voice name made with several models). */
  group: string | null;
  disabled: boolean;
  /** Why it is disabled. */
  reason: SettingReason | null;
  confirm: SettingConfirm | null;
  /** Narrower than the setting's for a few options (hosted providers). */
  who: SettingWho;
}

export type SettingDescriptor =
  | {type: 'boolean'}
  | {type: 'enum'; options: SettingOption[]; style: 'select' | 'segmented'}
  | {type: 'integer' | 'number'; min: number; max: number; step: number; unit: string | null}
  | {
      type: 'string';
      maxLength: number;
      /** A JavaScript regular expression (with the `u` flag) to check as the user types. */
      pattern: string | null;
      /**
       * Values to propose, with names and notes (a model list: drawn as a
       * list to choose from, plus "Other id…"); any value within the rules goes.
       */
      suggestions: SettingOption[];
      placeholder: string | null;
    }
  | {type: 'string-list'; maxItems: number; maxLength: number}
  /** Never carries its value. */
  | {type: 'secret'; set: boolean; hint: string | null}
  /** Run with `runSettingAction`, not patched. */
  | {type: 'action'}
  /** Information to read (a provider's privacy notice, in `help`); nothing to set. */
  | {type: 'info'};

export interface SettingEntry {
  /** Stable dotted key, e.g. `handsFree.responsiveness`. */
  key: string;
  /** `settings.<key>`. */
  labelKey: string;
  /** English fallback. */
  label: string;
  helpKey: string | null;
  /** English; for a privacy notice (`info`), the notice in short. */
  help: string | null;
  descriptor: SettingDescriptor;
  /** null for secrets and actions. */
  value: SettingValue;
  /** It can be changed (or run) now. */
  writable: boolean;
  /** Why not: a dependency (a key first, a provider, installed models). */
  reason: SettingReason | null;
  who: SettingWho;
  confirm: SettingConfirm | null;
}

export interface SettingsSection {
  /** Presentation only; section IDs and write permissions remain stable. */
  group?: string | null;
  advanced?: boolean;
  advancedKeys?: string[];
  /**
   * `assistant.brain`, `assistant.anthropic`, `assistant.openai`,
   * `assistant.custom`, `assistant.claude-cli`, `assistant.codex-cli`
   * (`cliPath`, `testConnection` = check the program, `refreshModels`
   * for Codex, `model`, `effort`, `privacy` (information); no key),
   * `assistant.voice`, `assistant.conversation`,
   * `handsFree`, `presence`, `audio`, `models`, `localApi`.
   */
  id: string;
  labelKey: string;
  label: string;
  /** An icon of the window's set drawn before the title (`brain`), when the section has one. */
  icon?: string;
  settings: SettingEntry[];
}

/**
 * The value of the `storage.modelsLocation` setting (information; section
 * `storage`, with `storage.modelsFolder`, the folder the user chose, and the
 * action `storage.restartNow`): where the heavy data (models, Python
 * environments, runtimes, caches, downloaded tools) is now. A change of
 * `storage.modelsFolder` applies at the next start, before any model is
 * opened; `last` says what this start did.
 */
export interface ModelsLocation {
  now: string;
  inDataFolder: boolean;
  /** The setting differs from where the data is: applied at the next start. */
  pending: boolean;
  /** Free bytes on the drive of `now`. */
  freeBytes: number | null;
  /** A first-run launch: the setting is not applied. */
  firstRun: boolean;
  /** `now` is the folder a per-machine installation shares between every account. */
  shared: boolean;
  last:
    | {kind: 'moved'; folders: number; bytes: number}
    | {kind: 'shared'; moved: number; kept: number}
    | {kind: 'refused'; reason: string}
    | null;
}

export interface SettingsDocument {
  /** The shape's version: 1. */
  version: number;
  /** Bumped by every saved change. */
  revision: number;
  sections: SettingsSection[];
}

/**
 * - `unknown-key`, `invalid` (type, range, option, rule), `not-writable`
 *   (with the entry's or option's reason), `forbidden` (not for this caller).
 * - `not-applied`: valid, but another key failed: nothing was applied.
 */
export type SettingKeyCode = 'ok' | 'unknown-key' | 'invalid' | 'not-writable' | 'forbidden' | 'not-applied';

export interface SettingKeyResult {
  ok: boolean;
  code: SettingKeyCode;
  /** English, for a failure. */
  message: string | null;
}

export interface SettingsPatchResult {
  /** Every key was applied, or none. */
  applied: boolean;
  results: Record<string, SettingKeyResult>;
  /** The document after it (unchanged when not applied). */
  document: SettingsDocument;
}

export interface SettingActionResult {
  ok: boolean;
  /** One line, English: "Connected: 12 model(s) available." or the error. */
  message: string;
  errorKind: AssistantErrorKind | null;
  document: SettingsDocument;
}

/** Event `settings://changed`: after every applied change, from any caller. */
export interface SettingsChanged {
  document: SettingsDocument;
  changed: string[];
  /** `assistant`: the in-app assistant or an MCP agent. */
  by: 'user' | 'assistant' | 'brain-switch';
}

/** The document now, dynamic options (voices, models, devices, efforts) resolved. */
export const getSettingsDocument = () => invoke<SettingsDocument>('get_settings_document');

/**
 * Applies `patch` (all or nothing) and saves it, running the same side
 * effects as the dedicated commands (switching to a hosted provider unloads
 * the local model; responsiveness and interruption reconfigure the listener; the
 * microphone moves the listener and the level monitor; the local API
 * restarts; a provider's key or URL clears its model list; a brain change
 * clears `AssistantStatus.blocked`). Keys are applied in a fixed order (a
 * provider after its key, model and agreement; a model before its effort);
 * an effort the new model does not take is reset to null. A refused patch
 * resolves with `applied: false` and the reasons; rejects only when the
 * settings file cannot be written.
 */
export const updateSettings = (patch: Record<string, SettingValue>) =>
  invoke<SettingsPatchResult>('update_settings_document', {patch});

/**
 * Runs an `action` setting: `assistant.<provider>.testConnection` (as
 * `testProviderConnection`; success clears a block), `.refreshModels` (the
 * model list, then the `model` suggestions and effort levels follow), or
 * `localApi.regenerateToken`. Rejects for a key that is not an action or
 * cannot run now.
 */
export const runSettingAction = (key: string) =>
  invoke<SettingActionResult>('run_setting_action', {key});

export const onSettingsChanged = (cb: (c: SettingsChanged) => void) =>
  listen<SettingsChanged>('settings://changed', (e) => cb(e.payload));

/**
 * The interface language as the backend knows it: the `ui.language` setting
 * (`null`: follow the OS, which only the webview knows) and this run's
 * launch override (`--lang <code>` or `CLONE_STUDIO_LANG`; `null` when absent
 * or unknown). The UI resolves the language from these (`src/i18n`).
 */
export interface UiLanguage {
  setting: string | null;
  override: string | null;
}

export const getUiLanguage = () => invoke<UiLanguage>('get_ui_language');

/** A view of the assistant the in-app assistant can open (`show_view` tool). */
export type AssistantView = 'settings' | 'transcript' | 'voice';

/**
 * Event `assistant://show-view`: the in-app assistant asked to show a view
 * ("Nova, affiche les réglages"). The UI goes to the Assistant's Settings
 * tab, or switches the Conversation tab's view; never while a recording
 * holds the screen. MCP agents cannot send it. `section`: a settings
 * section to bring into view (`huggingface`, from the stage's token step).
 */
export const onShowView = (cb: (v: {view: AssistantView; section?: string}) => void) =>
  listen<{view: AssistantView; section?: string}>('assistant://show-view', (e) => cb(e.payload));

// ---------------------------------------------------------------- the stage

/**
 * What the Assistant's Conversation tab shows: the stage page (served by
 * the app on 127.0.0.1, `docs/stage.md`), framed. `url` carries the stage
 * token in its fragment: give it to the frame only, never to the app's own
 * address, storage or logs.
 * - `off`: `stage.enabled` is off in the settings.
 * - `failed`: the server could not start (`reason`, English: the port is
 *   taken…).
 * - `starting`: at launch, not listening yet.
 */
export type StageEmbed =
  | {state: 'ready'; url: string}
  | {state: 'off'}
  | {state: 'failed'; reason: string}
  | {state: 'starting'};

export const getStageEmbed = () => invoke<StageEmbed>('get_stage_embed');

/** Starts the stage again if it is not running ("Try again"). */
export const retryStage = () => invoke<StageEmbed>('retry_stage');

/** Event `stage://changed`: the stage started, stopped or moved. */
export const onStageChanged = (cb: () => void) => listen<null>('stage://changed', () => cb());

/**
 * The model whose install a stage step shows now (its progress, as the
 * banner would), or null: while the stage is on screen the banner steps
 * aside for that install (one display per install).
 */
export const getStageInstallShown = () => invoke<string | null>('get_stage_install_shown');
/** Event `stage://install-shown`, on every change. */
export const onStageInstallShown = (cb: (model: string | null) => void) =>
  listen<string | null>('stage://install-shown', (e) => cb(e.payload));

/** Why something heard was not acted on (never what was heard). */
export type IgnoredReason =
  | 'not-recognised'
  | 'other-voice'
  | 'own-voice'
  | 'clip-echo'
  | 'no-words'
  | 'asleep'
  | 'blocked'
  | 'busy'
  | 'not-handled';

export interface Ignored {
  reason: IgnoredReason;
  /** The assistant's name, for the lines that suggest saying it; absent while it has none. */
  name?: string;
  /** Score and rule, in the settings' detail mode only. */
  detail?: string;
  /** Repeats of this reason within a few seconds. */
  count: number;
  /**
   * The action the line offers after repeated drops for who spoke: a
   * button calling `turnOffVoiceFilter` (a click only).
   */
  offer?: 'voice-filter-off';
}

/**
 * Turns the owner's voice filter off from the "ignored" line's button
 * (`owner.voiceGate`, through the settings' apply path; logged as from the
 * window's line).
 */
export const turnOffVoiceFilter = () => invoke<void>('turn_off_voice_filter');

/** Event `assistant://ignored` (setting `stage.showIgnored`). */
export const onIgnored = (cb: (i: Ignored) => void) =>
  listen<Ignored>('assistant://ignored', (e) => cb(e.payload));

// ---------------------------------------------------------------- web page

/**
 * A web page the assistant shows in place of its view (tool `open_page`,
 * "ouvre lemonde.fr"; only while `assistant.web` is on). The page runs in
 * a webview of its own laid over the Conversation tab, isolated from the
 * app: no IPC, its own non-persistent data store, no microphone, camera or
 * location, downloads saved through the native file picker or the assistant’s default download action, pop-ups opened in the same view, navigation to
 * public http(s) addresses only. For an assistant request, control_page can inspect visible text and
 * controls, activate a listed control, and verify media playback.
 *
 * - `closed`: the assistant view is shown.
 * - `open`: `url` and `address` (what the bar shows: the host in Unicode,
 *   its network form `ascii` too when it is an international name, and
 *   whether the connection is encrypted), `title` (cleaned, untrusted),
 *   `loading`, and the last `notice` (a navigation or download outcome).
 * - `unsupported`: this platform has no embedded view; pages open in the
 *   browser.
 *
 * Several pages are kept at once in `tabs` (6 at most), one shown: the
 * fields above are the shown tab's. A long-running task (a discussion
 * watch, automatic replies, an outreach batch) holds its tab for its life
 * and works in it whether it is shown or not; a page opened meanwhile goes
 * to another tab. One tab per site. The strip opens with the assistant's
 * own tab, always there and never closed: chosen, the stage takes the
 * page's place (`stageFirst`); a page's tab chosen brings that page back.
 */
export type PageView =
  | {state: 'closed'}
  | {state: 'unsupported'}
  | {
      state: 'open';
      url: string;
      address: PageAddress;
      title: string;
      loading: boolean;
      notice: PageNotice | null;
      /** The strip's assistant tab is the one shown: the stage takes the page's place (the user chose that tab, or a step, a question or an approval waits and the window is too narrow for both side by side, or a workflow that does not use the page runs); the page stays open. */
      stageFirst: boolean;
      /** Something on the stage waits for the user (shown in front unless the user came back to the page). */
      stepWaiting: boolean;
      /** This site's signed-in session: kept (the user chose), off (private, the default), unavailable (this system cannot). */
      session: 'kept' | 'off' | 'unavailable';
      /** Every tab, in the strip's order (the shown one among them). */
      tabs: PageTab[];
    };

/** What the task holding a tab is busy with: the tab's badge. */
export type PageTabTask = 'watching' | 'auto-replying' | 'outreach';

/** One tab of the page view. `title` is the site's (cleaned, untrusted). */
export interface PageTab {
  id: number;
  host: string;
  title: string;
  loading: boolean;
  /** The task holding it, or null: closing the tab stops that task. */
  task: PageTabTask | null;
  /** The tab shown. */
  shown: boolean;
}

export interface PageAddress {
  host: string;
  ascii: string;
  /** International name: show `ascii` next to `host`. */
  idn: boolean;
  /** https. */
  secure: boolean;
}

/**
 * An event from the embedded page: `blocked` (a navigation to a
 * forbidden address: `reason` is `private`, `scheme`, `credentials`,
 * `invalid` or `unresolved`, `host` the target's host when known),
 * `download` (file saved, or a failure reported in reason),
 * `popup` (a new window, opened in the same view or refused). `at`: ms
 * since the epoch, to tell two notices apart.
 */
export interface PageNotice {
  kind: 'blocked' | 'download' | 'popup';
  reason?: string;
  host?: string;
  at: number;
}

/**
 * Where the page sits, in CSS pixels of the app's window (the placeholder
 * of the Conversation tab, below the bar). `null` hides the page: the tab is
 * not shown, or a dialog is open (the page is a native view above the
 * window's content and would cover it).
 */
export interface PageFrame {
  x: number;
  y: number;
  width: number;
  height: number;
}

export const getPageView = () => invoke<PageView>('get_page_view');

/** Places (or hides, with `null`) the page over the Conversation tab. */
/**
 * Numbers each frame sent: the commands may be handled out of order, and the backend keeps the newest.
 * Starts from the clock so a reloaded window's frames still come after the ones sent before the reload.
 */
let pageFrameSeq = Date.now() * 1000;
export const setPageFrame = (frame: PageFrame | null) =>
  invoke<void>('set_page_frame', {frame, seq: ++pageFrameSeq});

/** The bar's back, forward and reload. */
export const pageGo = (action: 'back' | 'forward' | 'reload') => invoke<void>('page_go', {action});

/** "Stay signed in" on the site shown (`true`), or forget its session (`false`). The page reloads in its store. */
export const setSiteSession = (keep: boolean) => invoke<void>('set_site_session', {keep});

/** The strip's choice: the shown page's tab (`true`) or the assistant's tab (`false`, also the notice's "Back to the step"). Never reloads the page. */
export const setPageInFront = (page: boolean) => invoke<void>('set_page_in_front', {page});

/** The window shows the page and the assistant side by side (`true`), or the narrow fallback (the step in front of the page while it waits). */
export const setPageSide = (side: boolean) => invoke<void>('set_page_side', {side});

/** Closes the tab shown (the one before it is shown; the last one: the assistant view comes back). */
export const closePageView = () => invoke<void>('close_page_view');

/** Shows tab `id` as it is (never reloaded), in front of the stage; the one shown before keeps running off screen. */
export const showPageTab = (id: number) => invoke<void>('show_page_tab', {id});

/** Closes tab `id`; the task holding it, if any, stops with it. */
export const closePageTab = (id: number) => invoke<void>('close_page_tab', {id});

/** Opens the page's current address in the user's default browser. */
export const openPageInBrowser = () => invoke<void>('open_page_in_browser');

/** Opens a supported messaging site (e.g. WhatsApp) in the assistant's page view. */
export const openMessagingSite = (host: string) => invoke<void>('open_messaging_site', {host});

/** Event `page://changed`: a page opened, loaded, changed title or closed. */
export const onPageViewChanged = (cb: (v: PageView) => void) =>
  listen<PageView>('page://changed', (e) => cb(e.payload));

export type {UnlistenFn};

/** Local developer session, enabled only from the native settings screen. */
export const developerWorkspace = () => invoke<string | null>('developer_workspace');
export const chooseDeveloperRepository = () => invoke<string | null>('choose_developer_repository');
export const closeDeveloperWorkspace = () => invoke<void>('close_developer_workspace');
export const launchDeveloperPreview = () => invoke<void>('launch_developer_preview');

// ---------------------------------------------------------------- projects

/**
 * One vendor provider/program and model used on a project, with the resume
 * parameters needed to continue its conversation later.
 * `cs_server::projects::ProviderUsage`.
 */
export interface ProviderUsage {
  provider: string;
  program: string | null;
  model: string | null;
  sessionId: string | null;
  resumeArgs: string[];
  lastUsedAt: number;
}

/**
 * One quota window reported by a vendor CLI (e.g. 5-hour or weekly).
 * `cs_server::quota::QuotaWindow`.
 */
export interface QuotaWindow {
  family: string | null;
  window: string;
  remainingPct: number;
  resetsAt: string | null;
}

/**
 * Non-interactive remaining quota snapshot for a CLI provider.
 * `cs_server::quota::QuotaSnapshot`.
 */
export interface QuotaSnapshot {
  provider: string;
  windows: QuotaWindow[];
  minRemainingPct: number | null;
  low: boolean;
  checkedAt: number;
}

/**
 * Recorded discussion-watch setup on a messaging project: never stores the
 * discussion name or any automatic-reply consent.
 * `cs_server::projects::ProjectWatch`.
 */
export interface ProjectWatch {
  site: string;
  voiceId: string | null;
  preferAuto: boolean;
}

/**
 * A project: work the assistant does with one brain, started by voice
 * ("start a new project, …", "I want to work on …"; the stage's
 * `new_project` workflow). `cs_server::projects::Project`.
 */
export interface Project {
  id: string;
  title: string;
  /** What the user said they want done, when they said it. */
  goal: string | null;
  /** The brain's provider (`codex-cli`, `claude-cli`…). */
  provider: string;
  /** That provider's model; null: its own default. */
  model: string | null;
  /** Developer mode's repository for a project on the app's own code. */
  folder: string | null;
  /** Unix milliseconds. */
  createdAt: number;
  lastUsedAt: number;
  /** The vendor program's session, once a turn gave one. */
  session: string | null;
  /** Providers/programs and models used on this project, with resume parameters. */
  providers?: ProviderUsage[];
  /** Messaging watch setup recorded for this project (never the discussion name). */
  watch?: ProjectWatch | null;
}

export interface ProjectList {
  /** Most recently used first. */
  projects: Project[];
  /** The id of the current project. */
  current: string | null;
}

export interface CreateProjectInput {
  title: string;
  goal?: string;
  provider: string;
  model?: string;
}

export const listProjects = () => invoke<ProjectList>('list_projects');
/** Creates a project with its own provider/model without changing the assistant's brain. */
export const createProject = (input: CreateProjectInput) => invoke<Project>('create_project', {...input});
/** Non-interactive remaining quota snapshots for CLI providers that expose one. */
export const getProviderQuotas = () => invoke<Record<string, QuotaSnapshot>>('get_provider_quotas');
/**
 * Makes a project current and opens its separate session on the stage without
 * changing the assistant's provider or conversation (refused when the project's
 * brain is not ready). Returns `true` when a session workflow was opened.
 */
export const resumeProject = (id: string) => invoke<boolean>('resume_project', {id});
/** After the user confirmed. */
export const removeProject = (id: string) => invoke<void>('remove_project', {id});
/** Opens a native folder picker to attach a local Git repository to a project. */
export const chooseProjectRepository = (id: string) => invoke<string | null>('choose_project_repository', {id});
/** A project was created, resumed or removed. */
export const onProjectsChanged = (cb: () => void) => listen<null>('projects://changed', () => cb());
/** A workflow asked the window to open the Projects screen. */
export const onOpenProjects = (cb: () => void) => listen<null>('projects://open', () => cb());

// ---------------------------------------------------------------- dev tasks

export type WorktreePolicy = 'supervised' | 'worktree-auto';
export type PermissionDecision = 'allow-once' | 'deny';
export type SettleAction = 'merge' | 'discard' | 'keep-branch';

export type SettleOutcome =
  | {outcome: 'merged'; commit: string}
  | {outcome: 'discarded'}
  | {outcome: 'keptBranch'};

export interface CommitSummary {
  hash: string;
  subject: string;
}

export interface WorktreeReport {
  branch: string;
  baseRef: string;
  commits: CommitSummary[];
  filesChanged: string[];
  insertions: number;
  deletions: number;
  uncommittedFiles: string[];
}

export type InputKind =
  | {kind: 'permission'; tool: string; detail: string}
  | {kind: 'question'};

export interface PendingInput {
  requestId: string;
  kind: InputKind;
  summary: string;
  createdAt: number;
}

export type DevTaskStatus =
  | {state: 'queued'}
  | {state: 'running'; phase: string}
  | ({state: 'needsInput'} & PendingInput)
  | {state: 'done'; summary: string; report: WorktreeReport | null}
  | {state: 'failed'; reason: string}
  | {state: 'settled'; outcome: SettleOutcome};

export interface DevTaskSummary {
  id: string;
  projectId: string;
  title: string;
  provider: string;
  model: string | null;
  branch: string | null;
  status: DevTaskStatus;
  updatedAt: number;
}

export interface StartDevTaskInput {
  projectId: string;
  title: string;
  goal: string;
  provider?: string;
  model?: string;
  policy?: WorktreePolicy;
  notifyChannels?: string[];
}

export const listDevTasks = () => invoke<DevTaskSummary[]>('list_dev_tasks');
export const startDevTask = (input: StartDevTaskInput) => invoke<DevTaskSummary>('start_dev_task', {...input});
export const replyDevTask = (taskId: string, text: string) =>
  invoke<DevTaskSummary>('reply_dev_task', {taskId, text});
export const answerDevTaskPermission = (
  taskId: string,
  requestId: string,
  decision: PermissionDecision,
) => invoke<DevTaskSummary>('answer_dev_task_permission', {taskId, requestId, decision});
export const cancelDevTask = (taskId: string) => invoke<DevTaskSummary>('cancel_dev_task', {taskId});
export const settleDevTask = (taskId: string, action: SettleAction) =>
  invoke<DevTaskSummary>('settle_dev_task', {taskId, action});
export const testTelegramChannel = () => invoke<void>('test_telegram_channel');
export const testDiscordChannel = () => invoke<void>('test_discord_channel');
export const onDevTasksChanged = (cb: () => void) => listen<null>('dev-tasks://changed', () => cb());

/** Master volume of the operating system's default output, in percent. */
export const getOutputVolume = () => invoke<number>('get_output_volume');
export const setOutputVolume = (percent: number) => invoke<number>('set_output_volume', {percent});
