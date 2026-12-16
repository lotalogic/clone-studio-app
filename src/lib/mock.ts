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
 * In-memory stand-in for the Rust backend, used when the UI runs in a plain
 * browser (`npm run dev`). It follows the contract in `api.ts` and simulates
 * realistic timings so every screen can be exercised.
 *
 * URL query parameters:
 * - `mock=fresh` (default) | `setup-done` | `ready` | `orphans`: initial
 *   backend state. `fresh` starts before setup with no voice, `setup-done`
 *   after the first launch wizard with no voice, `ready` with three voices in
 *   different languages (one taken from a video, whose excerpt can be edited)
 *   and a few generated audios. `orphans` is `ready` after every voice was
 *   deleted: no voice, but the generated audios remain.
 * - `fail=a,b,...`: make these operations fail on their first attempt (a retry
 *   then succeeds). Use `fail=all` for all of them. Names: setup, devices,
 *   monitor, test-sound, record, playback, list-voices, transcribe-reference,
 *   clone, reclone, rename-voice, delete-voice, transcribe, generate, export,
 *   list-generated, delete-generated, import, install-model (the model
 *   download breaks off part way), install-stt-model (same, for a
 *   speech-to-text model), remove-stt-model, select-stt-model,
 *   list-artifacts, reveal. `reference-empty` is different: the
 *   first `transcribeReference` resolves with an empty text (nothing
 *   recognised); it is not part of `all`.
 * - `speed=4`: run every simulated delay 4x faster.
 * - `audiocpp=downloading` (default) | `installed` | `failed` | `refused`:
 *   audio.cpp's runtime on a simulated Windows machine without NVIDIA:
 *   downloaded in the background about 2 s after load (55.5 MB), already in
 *   place, its download failing, or a forced CUDA build in place whose
 *   backend found no device (running on the processor).
 * - `zonos=installed` | `removed`: ZONOS3-Mini starts installed, or not
 *   installed (the default). With `mock=ready`, either value also adds a
 *   ZONOS3-Mini voice, taken from a video, and an audio made with it;
 *   `removed` then shows a voice whose model is no longer installed.
 * - `stt=several`: besides the default speech-to-text model (installed with
 *   setup), Whisper base, small q5_1 and medium q5_0 start installed, and
 *   large-v3-turbo has a partial download (it resumes). Without it only the
 *   default is installed once setup is done. The four French fine-tunes
 *   (`languages: ['fr']`) are never installed at start.
 *
 * Speech-to-text timings are simulated from the model's size (bigger and
 * full precision is slower) with some jitter, and smaller models get the text
 * slightly wrong, so a comparison shows distinct rows. The reported seconds
 * are the simulated ones; the mock waits about a third of that.
 *
 * Files (`From an audio file`): see "files" below for the made-up file
 * lengths and formats (`…short…`, `…long…`, `.amr`, `missing`, `gone`,
 * `edited`). With `mock=ready` two voices come from files, one of them
 * moved since.
 * - `stageOrigin=http://127.0.0.1:<port>`: the stage's development server
 *   (`npm run stage:dev`) when it is not on port 1430.
 * - `install=pending`: the assistant has asked to install ZONOS3-Mini and use
 *   it (as the default for new voices), so that request can be tried.
 * - `deletion=pending`: the assistant has asked to delete every voice but the
 *   first (taken as its own voice), so the banner and the confirmation can
 *   be tried. `fail=delete-voice` makes deleting fail.
 * - `cleaner=installed` | `none`: the simulated DeepFilterNet 3 is
 *   installed, or no cleaner exists (the option shown disabled). By default,
 *   as in the app, it is offered and not downloaded yet. `fail=clean` fails
 *   the first cleaning, `fail=install-cleaner` breaks its download off.
 *
 * Video import: every YouTube video is taken to be an hour long (the mock
 * cannot know the real length); the video id `aaaaaaaaaaa` fails as if it
 * were private. The first import of a video "downloads" about 9 MB; later
 * ranges of the same video skip the download, as the backend does.
 *
 * Simulated microphones: "Shure MV7" is too hot and clips, "AirPods Pro" is
 * very quiet, the default one is fine. Use them to see the take warnings.
 *
 * Local API (MCP server for agents):
 * - `api=on`: starts enabled and running, with a token. `api=busy`: enabled
 *   but not running, its port "in use by another program" (`error` set).
 *   Without it the API starts off with no token, as in a fresh install.
 * - `clone-request=N` (1 to 3): N simulated agent clone requests arrive, the
 *   first about 2 s after load, then one every 4 s (`clone-request://added`).
 *   They alternate OmniVoice with a transcript and ZONOS3-Mini without; one
 *   has a long, odd name to check the layout. Approving one clones in about
 *   3 s (`voice://progress`, then `voice://added`).
 * - `clone-ttl=S`: requests expire after S seconds instead of 10 minutes
 *   (`clone-request://resolved` with `expired`).
 * - `agent-speak=1`: about 3 s after load, an agent "speaks" with the last
 *   voice: `generated://added`, then a playback.
 * - `stage=off` | `failed`: the Conversation tab's explanation instead of
 *   the stage. Otherwise it frames the stage's demo page, served by
 *   `npm run stage:dev` on port 1430 (start it too).
 * - `fail=` also knows `local-api` (enabling reports the port in use once)
 *   and `approve-clone` (cloning an approved request fails once: the request
 *   ends `failed` and `approveCloneRequest` rejects).
 *
 * Assistant:
 * - `assistant=fresh` (default): local provider active, no local model and
 *   no llama.cpp runtime installed (turns fail with `local-model`).
 *   `assistant=ready`: runtime and Gemma 4 12B installed, local provider.
 *   `assistant=hosted`: also Anthropic active, with a key set and its model
 *   list fetched. A fast (ZONOS3-Mini) voice for the answers
 *   comes from the voice seed: combine with `mock=ready&zonos=installed`
 *   (e.g. `?mock=ready&zonos=installed&assistant=ready`).
 * - `assistant-voice=omnivoice`: the assistant voice is the first OmniVoice
 *   voice, so local turns show the model swap (`tts-unloaded`, then
 *   `llm-unloaded` with reason `omnivoice` when the answer is spoken, and a
 *   reload on the next turn).
 * - Turns are scripted by the text (case-insensitive): "voix"/"voices" →
 *   `list_voices` then the names; "dis …"/"say …" → `speak` with the named
 *   (or last used) voice, `generated://added`, a short confirmation not read
 *   aloud; "clone" → `request_voice_clone`, a pending clone request appears;
 *   "erreur"/"error" → two `retrying` notices then `rate-limited`;
 *   "boucle"/"loop" → 8 tool calls then `step-limit`; "refus"/"refuse" →
 *   `refused`; anything else → a two-sentence answer. Hosted providers check
 *   the key (`not-configured`) as the backend does. A key containing "bad"
 *   is refused (`auth`) by model listing and the connection test.
 * - A voice turn records until stopped (120 s at most, real time); a take
 *   under 1 s hears nothing (`ignored`), otherwise the canned question
 *   "Which voices do I have?" (or its French) in `AssistantSettings.language`.
 * - `fail=` also knows `assistant` (the next turn fails with `server`),
 *   `install-llm-model` (the model download breaks off part way),
 *   `provider-models` (the next hosted model listing is refused, `auth`) and
 *   `listen` (starting a voice turn reports the microphone denied).
 * - Hands-free (`setHandsFree(true)`): the first time, the detector
 *   "downloads" (about a second). Then a script loops: someone speaks
 *   ("hearing", 1.5 s) and the utterance runs a voice turn (with
 *   `endOfSpeechSecs`); a noise is heard and rejected (note `rejected`,
 *   "Sous-titrage Société Radio-Canada"); another turn. With interruption
 *   on (`speakers`, the default, or `headphones`), the user speaks during an
 *   answer: once a real request (note
 *   `interrupted`, then a new turn), once "Stop." (`interrupted` then
 *   `stopped`, no turn). A recording elsewhere pauses it until it ends.
 *   `hands-free=vad` starts with the detector installed; `fail=hands-free`
 *   makes the first start fail (microphone denied).
 */
import type {
  BrainCard,
  BrainCardModel,
  BrainCardProvider,
  Project,
  QuotaSnapshot,
  AssistantBlock,
  PageView,
  AssistantErrorKind,
  SettingDescriptor,
  SettingEntry,
  SettingOption,
  SettingReason,
  SettingValue,
  SettingWho,
  SettingsDocument,
  SettingsPatchResult,
  SettingKeyResult,
  SettingActionResult,
  HandsFreeNote,
  HandsFreeInterruption,
  HandsFreeState,
  HandsFreeStatus,
  PressAction,
  StageEmbed,
  AppState,
  AssistantError,
  AssistantEvent,
  AssistantPhase,
  AssistantProviders,
  AssistantSettings,
  AssistantStatus,
  AssistantToolCall,
  AssistantTurn,
  AssistantTurnOutcome,
  AssistantTurnSource,
  AssistantVoice,
  CliStatus,
  ConnectionTest,
  EffortOptions,
  EffortSource,
  LlmModelId,
  LlmModelInfo,
  LlmModelProgress,
  LlmProviderKind,
  LlmRuntimeInfo,
  LlmUnloadReason,
  MemoryEvent,
  PrivacyNotice,
  ProviderModel,
  ProviderModelList,
  ProviderSettings,
  CloneRequest,
  LocalApiStatus,
  Artifact,
  Artifacts,
  AudioDevices,
  AudioLevel,
  ClipInfo,
  ClipSlot,
  GeneratedClip,
  ImportProgress,
  ImportStage,
  ImportedReference,
  LanguageId,
  ModelId,
  ModelInfo,
  AudiocppBuildOption,
  RuntimeId,
  RuntimeInfo,
  SetupModel,
  ModelProgress,
  ReferenceText,
  SetupProgress,
  SetupStep,
  SttModelId,
  SttModelInfo,
  SttModelProgress,
  SttSizeClass,
  Transcription,
  Voice,
  VoiceProgress,
  VoiceStage,
  AudioFileInfo,
  CleaningCapability,
  VoiceDeletionOutcome,
  ModelInstallOutcome,
  InstallationStatus,
  ModelInstallRequest,
  VoiceDeletionRequest,
  CleaningRecord,
  CleanedReference,
  FileSource,
  FileStatus,
  ReferenceSource,
  ReferenceVersion,
  DesignedPreview,
  Gallery,
  GalleryCard,
  IsolationModelInfo,
  SpeakerModelInfo,
  PresetVoice,
  DefaultVoiceCredit,
  ReadyVoice,
  ReadyVoices,
  VoiceSource,
} from './api';
import {groupedCurrentFirst, ordered} from './current';
import {parseMediaUrl} from './youtube';
import {sameVoiceName} from './voiceGroups';

type Handler = (payload: unknown) => void;
type UnlistenFn = () => void;

const params = new URLSearchParams(window.location.search);
const speed = Math.max(0.1, Number(params.get('speed')) || 1);
const failOnce = new Set(
  (params.get('fail') ?? '').split(',').map((s) => s.trim()).filter(Boolean),
);
const startMode = params.get('mock') ?? 'fresh';
const zonosMode = params.get('zonos');
const sttMode = params.get('stt');

const alreadyFailed = new Set<string>();

/** True the first time a listed operation runs, so a retry succeeds. */
const shouldFail = (op: string) => {
  const listed = failOnce.has(op) || (failOnce.has('all') && op !== 'reference-empty');
  if (!listed || alreadyFailed.has(op)) return false;
  alreadyFailed.add(op);
  return true;
};

const sleep = (ms: number) =>
  new Promise<void>((resolve) => setTimeout(resolve, ms / speed));

// ---------------------------------------------------------------- events

const handlers = new Map<string, Set<Handler>>();

const emit = (event: string, payload: unknown) => {
  handlers.get(event)?.forEach((h) => h(payload));
};

export const mockListen = <T>(
  event: string,
  handler: (payload: T) => void,
): Promise<UnlistenFn> => {
  const set = handlers.get(event) ?? new Set<Handler>();
  handlers.set(event, set);
  const h = handler as Handler;
  set.add(h);
  return Promise.resolve(() => {
    set.delete(h);
  });
};


// ---------------------------------------------------------------- state

const DEFAULT_STT: SttModelId = 'nemotron-3.5-asr-streaming-0.6b-q8_0';
const seeded = startMode === 'ready' || startMode === 'orphans';
const ready = startMode === 'setup-done' || seeded;
const state = {
  settings: {
    inputDeviceId: null as string | null,
    outputDeviceId: null as string | null,
    lastVoiceId: null as string | null,
    lastModelId: null as ModelId | null,
    sttModelId: null as SttModelId | null,
    localApiEnabled: false,
    localApiPort: 47615,
    initWizard: false,
    assistantDeclined: false,
  },
  setup: {
    'python-env': ready,
    'omnivoice-model': ready,
    'voice-model': ready || zonosMode === 'installed',
    'whisper-model': ready,
    // `?speaker=installed`: CAM++ is there (an older installation has not).
    'speaker-model': params.get('speaker') === 'installed',
    // `?isolation=installed`: Sortformer is there (shared with voice isolation).
    'diarizer-model': params.get('isolation') === 'installed',
  },
  /** Newest first. */
  voices: [] as Voice[],
  clips: {} as Partial<Record<ClipSlot, ClipInfo>>,
  /** Every voice, newest first. */
  generated: [] as GeneratedClip[],
  /** Models installed by `install_model`. */
  installedExtra: new Set<ModelId>(ready || zonosMode === 'installed' ? ['zonos3-mini'] : []),
  /** Each model runs in its own engine, loaded on first use. */
  engineLoaded: new Set<ModelId>(),
  /** Speech-to-text files complete on disk; the default comes with setup. */
  sttInstalled: new Set<SttModelId>(),
  /** Used by every transcription. */
  sttActive: DEFAULT_STT,
  /** The one speech-to-text model in memory, if any. */
  sttLoaded: null as SttModelId | null,
};

/** The engine's `GALLERY` (crates/engine/src/design.rs). */
const MOCK_GALLERY: GalleryCard[] = [
  {id: 'woman-young', spec: {gender: 'female', age: 'young-adult'}, seed: 11},
  {id: 'woman-middle', spec: {gender: 'female', age: 'middle-aged'}, seed: 12},
  {id: 'woman-elderly', spec: {gender: 'female', age: 'elderly'}, seed: 14},
  {id: 'woman-high', spec: {gender: 'female', age: 'young-adult', pitch: 'high'}, seed: 15},
  {id: 'man-young', spec: {gender: 'male', age: 'young-adult'}, seed: 21},
  {id: 'man-middle', spec: {gender: 'male', age: 'middle-aged'}, seed: 22},
  {id: 'man-elderly', spec: {gender: 'male', age: 'elderly'}, seed: 24},
  {id: 'man-deep', spec: {gender: 'male', age: 'middle-aged', pitch: 'very-low'}, seed: 44},
];
/** Samples "generated" so far (ids). */
const designedSamples = new Set<string>();

let nextId = 1;
const newId = (prefix: string) => `${prefix}${nextId++}`;

const addVoice = (
  name: string,
  language: LanguageId,
  model: ModelId,
  createdAt: number,
  source: VoiceSource | null = null,
  cleaning: CleaningRecord | null = null,
) => {
  const voice: Voice = {id: newId('v'), name, language, model, createdAt, source, cleaning, tuning: mockTuning(1), original: null, originalDropped: false, cloneSecs: null};
  state.voices = [voice, ...state.voices].sort((a, b) => b.createdAt - a.createdAt);
  return voice;
};
const mockTuning = (speed: number) => [
  {
    key: 'speed',
    labels: {en: 'Speed', fr: 'Vitesse', de: 'Tempo', es: 'Velocidad', it: 'Velocità', pt: 'Velocidade', nl: 'Snelheid', zh: '语速', ja: '話す速さ', ko: '말하기 속도', ar: 'السرعة', he: 'מהירות'},
    min: 0.8,
    max: 1.25,
    step: 0.05,
    default: 1,
    value: speed,
  },
];
const findVoice = (id: unknown) => {
  const voice = state.voices.find((v) => v.id === id);
  if (!voice) throw 'This voice no longer exists.';
  return voice;
};

const addGenerated = (voice: Voice, text: string, durationSecs: number, createdAt: number) => {
  const clip: GeneratedClip = {
    id: newId('g'),
    text,
    durationSecs,
    createdAt,
    voiceId: voice.id,
    voiceName: voice.name,
    language: voice.language,
    model: voice.model,
  };
  state.generated = [clip, ...state.generated].sort((a, b) => b.createdAt - a.createdAt);
  return clip;
};
const findGenerated = (id: unknown) => {
  const clip = state.generated.find((c) => c.id === id);
  if (!clip) throw 'This audio no longer exists.';
  return clip;
};

if (seeded) {
  const now = Date.now();
  const day = 86_400_000;
  const claire = addVoice('Claire', 'fr', 'omnivoice', now - 12 * day);
  // The same name with another model: one section, two lines.
  addVoice('Claire', 'fr', 'zonos3-mini', now - 11 * day);
  const tom = addVoice('Tom (English)', 'en', 'omnivoice', now - 2 * day);
  addVoice('Jean (interview)', 'fr', 'omnivoice', now - 5 * day, {
    kind: 'video',
    url: 'https://www.youtube.com/watch?v=dQw4w9WgXcQ',
    videoId: 'dQw4w9WgXcQ',
    title: 'Entretien avec Jean, 2019',
    startSecs: 754.2,
    endSecs: 765.8,
  });
  if (zonosMode === 'installed' || zonosMode === 'removed') {
    // From a video too: its excerpt is edited without a transcript, or,
    // with `zonos=removed`, the edit says that the model is missing.
    const lea = addVoice('Léa', 'fr', 'zonos3-mini', now - 1 * day, {
      kind: 'video',
      url: 'https://www.youtube.com/watch?v=9bZkp7q19f0',
      videoId: '9bZkp7q19f0',
      title: null,
      startSecs: 62,
      endSecs: 71.5,
    });
    addGenerated(lea, 'On se retrouve devant la gare à neuf heures et demie.', 2.9, now - 20 * 60_000);
  }
  // From files: one still there and unchanged (its excerpt can be edited),
  // one moved since (the edit offers to pick it again), one cleaned.
  addVoice('Mamie (message vocal)', 'fr', 'omnivoice', now - 4 * day, {
    kind: 'file',
    path: '/Users/you/Downloads/Mamie.opus',
    fileName: 'Mamie.opus',
    sizeBytes: 48_213,
    modifiedMs: now - 9 * day,
    startSecs: 2.5,
    endSecs: 12.5,
  }, {stages: [{cleaner: 'deepfilternet3', name: 'DeepFilterNet 3', removes: ['noise'], secs: 0.9}]});
  addVoice('Paul (podcast)', 'en', 'omnivoice', now - 6 * day, {
    kind: 'file',
    path: '/Users/you/Podcasts/gone/episode-12.mp3',
    fileName: 'episode-12.mp3',
    sizeBytes: 58_000_000,
    modifiedMs: now - 30 * day,
    startSecs: 1312,
    endSecs: 1324.5,
  });
  addGenerated(claire, 'Bonjour, ceci est ma voix clonée.', 2.4, now - 3 * day);
  addGenerated(
    claire,
    'Merci à toutes et à tous d’être venus ce soir. Avant de commencer, je voudrais ' +
      'remercier l’équipe qui a préparé cette soirée pendant des semaines, et ' +
      'en particulier Claire, sans qui rien de tout cela n’aurait été possible.',
    11.8,
    now - 2 * 3_600_000,
  );
  addGenerated(tom, 'See you tomorrow at half past nine in front of the station.', 3.1, now - 5 * 60_000);
  state.settings.lastVoiceId = claire.id;
  if (startMode === 'orphans') {
    // As `delete_voice` does: the generated audios outlive their voices.
    state.voices = [];
    state.settings.lastVoiceId = null;
  }
}

const devices: AudioDevices = {
  inputs: [
    {id: 'in-builtin', name: 'MacBook Pro Microphone', isDefault: true},
    {id: 'in-shure', name: 'Shure MV7', isDefault: false},
    {id: 'in-airpods', name: 'AirPods Pro', isDefault: false},
  ],
  outputs: [
    {id: 'out-builtin', name: 'MacBook Pro Speakers', isDefault: true},
    {id: 'out-airpods', name: 'AirPods Pro', isDefault: false},
    {id: 'out-hdmi', name: 'LG UltraFine Display', isDefault: false},
  ],
};

// ---------------------------------------------------------------- levels

let monitorOn = false;
let recording: {
  slot: ClipSlot;
  startedAt: number;
  timer: ReturnType<typeof setTimeout>;
} | null = null;
let levelTimer: ReturnType<typeof setInterval> | null = null;
let syllable = 0;

const levelTick = () => {
  const input = state.settings.inputDeviceId;
  const gain = input === 'in-shure' ? 14 : input === 'in-airpods' ? -24 : 0;
  // Speech-like envelope: bursts of syllables separated by short pauses.
  syllable = Math.random() < 0.08 ? 0 : syllable + 1;
  const talking = Math.sin(Date.now() / 700) > -0.3;
  const env = talking ? Math.abs(Math.sin(syllable / 2.5)) : 0.05;
  const rms = -52 + env * 34 + (Math.random() - 0.5) * 6 + gain;
  const peak = rms + 6 + Math.random() * 6;
  const clamp = (v: number) => Math.max(-60, Math.min(0, v));
  const level: AudioLevel = {
    rmsDb: clamp(rms),
    peakDb: clamp(peak),
    clipped: peak >= 0,
  };
  emit('audio://level', level);
};

const updateLevels = () => {
  const on = monitorOn || recording !== null || listening !== null || hfMicOpen();
  if (on && !levelTimer) levelTimer = setInterval(levelTick, 33);
  if (!on && levelTimer) {
    clearInterval(levelTimer);
    levelTimer = null;
  }
};

/** As in the backend: a voice is cloned from at most this much speech. */
const MAX_REFERENCE_SECS = 10;

/** Past the cap, the backend cuts at a pause, so usually a little under it. */
const capReference = (trimmedSecs: number, speechSecs: number): ClipInfo => {
  if (speechSecs <= MAX_REFERENCE_SECS) return {durationSecs: speechSecs, trimmedSecs, cutSecs: 0};
  const kept = MAX_REFERENCE_SECS - Math.random() * 1.2;
  return {durationSecs: kept, trimmedSecs, cutSecs: speechSecs - kept};
};

/**
 * What the backend keeps of a take. The reference loses the silence before
 * the first word and after the last one: about a second here, as when someone
 * waits a moment before speaking and before pressing Stop. Then anything past
 * 10 s of speech is cut.
 */
const mockNoise = (): Pick<ClipInfo, 'noisy' | 'snrDb'> =>
  params.get('noise') === '1' ? {noisy: true, snrDb: 10.2} : {noisy: false, snrDb: 31.4};

const keepTake = (slot: ClipSlot, rawSecs: number): ClipInfo => {
  if (slot === 'dictation') return {durationSecs: rawSecs, trimmedSecs: 0, cutSecs: 0};
  const trimmedSecs = Math.min(rawSecs * 0.5, 0.6 + Math.random() * 0.8);
  return {...capReference(trimmedSecs, rawSecs - trimmedSecs), ...mockNoise()};
};

// ---------------------------------------------------------------- playback

let playback: ReturnType<typeof setTimeout> | null = null;
/** The generated audio being played, so deleting it can stop it. */
let playingId: string | null = null;
/** The playback sounding now, as the backend numbers them. */
let playbackNo = 0;
let nextPlaybackNo = 0;

const endPlayback = (end: 'finished' | 'stopped' | 'cut' = 'stopped') => {
  if (playback) clearTimeout(playback);
  playback = null;
  playingId = null;
  emit('audio://playback-ended', {id: playbackNo, end});
};

const startPlayback = async (duration: number, id: string | null = null): Promise<number> => {
  await sleep(80);
  if (shouldFail('playback')) throw 'Could not open the output device';
  if (playback) endPlayback('cut');
  playingId = id;
  nextPlaybackNo += 1;
  const no = nextPlaybackNo;
  playbackNo = no;
  playback = setTimeout(() => endPlayback('finished'), duration * 1000);
  return no;
};

// ---------------------------------------------------------------- setup

const STEPS: SetupStep[] = ['voice-model', 'whisper-model', 'speaker-model', 'diarizer-model'];
const SORTFORMER_ID = 'sortformer-4spk-v2.1';
const SORTFORMER_BYTES = 139_310_336;
/** ZONOS3-Mini: pinned weights plus the runtime's estimate, as `install_bytes`. */
const ZONOS_BYTES = 1_187_000_000;
const KOKORO_BYTES = 354_000_000;
const SIZES: Record<SetupStep, number> = {
  'voice-model': ZONOS_BYTES,
  'whisper-model': 751_094_240,
  'speaker-model': 29_596_979,
  'diarizer-model': SORTFORMER_BYTES,
};
const downloaded: Record<SetupStep, number> = {
  'voice-model': 0,
  'whisper-model': 0,
  'speaker-model': 0,
  'diarizer-model': 0,
};

let setupRunning = false;
let setupCancelled = false;

/**
 * The default voices shipped with the app (ZONOS3-Mini), as cs-engine
 * `default_voices`: a woman and a man per language (none for ar, he).
 */
const CML = (reader: string) =>
  `Voice derived from a recording in the CML-TTS dataset (Oliveira, Casanova, Candido Junior, Soares, Galvão Filho, "CML-TTS: A Multilingual Dataset for Speech Synthesis in Low-Resource Languages", TSD 2023), CC BY 4.0, itself from a public-domain LibriVox recording; reader id ${reader}. Changes: speaker embedding computed for ZONOS3-Mini.`;
const FLEURS = (lang: string, clip: string) =>
  `Voice derived from a ${lang} recording in the FLEURS dataset (Conneau, Ma, Khanuja, Zhang, Axelrod, Dalmia, Riesa, Rivera, Bapna, "FLEURS: Few-shot Learning Evaluation of Universal Representations of Speech", arXiv:2205.12446, 2022), Google, CC BY 4.0; clip ${clip}. Changes: speaker embedding computed for ZONOS3-Mini.`;
const MOCK_DEFAULT_VOICES: DefaultVoiceCredit[] = (
  [
    ['fr', 'female', 'Voix féminine (français)', 'CC BY 4.0', CML('12080') + ' Clip selected by Kyutai (kyutai/tts-voices).'],
    ['fr', 'male', 'Voix masculine (français)', 'CC0 1.0', 'Voice from the Unmute Voice Donation Project by Kyutai (CC0; attribution not required, given as courtesy).'],
    ['en', 'female', 'Female voice (English)', 'CC0 1.0', 'Voice from the Unmute Voice Donation Project by Kyutai (CC0; attribution not required, given as courtesy).'],
    ['en', 'male', 'Male voice (English)', 'CC0 1.0', 'Voice from a public-domain LibriVox recording by reader Stuart Bell, selected in Voice-Zero (github.com/OwenTyme/voice-zero) and kyutai/tts-voices (CC0).'],
    ['de', 'female', 'Weibliche Stimme (Deutsch)', 'CC BY 4.0', CML('8223')],
    ['de', 'male', 'Männliche Stimme (Deutsch)', 'CC BY 4.0', CML('1054')],
    ['es', 'female', 'Voz femenina (español)', 'CC BY 4.0', CML('4747')],
    ['es', 'male', 'Voz masculina (español)', 'CC BY 4.0', CML('3468')],
    ['it', 'female', 'Voce femminile (italiano)', 'CC BY 4.0', CML('7458')],
    ['it', 'male', 'Voce maschile (italiano)', 'CC BY 4.0', CML('8582')],
    ['pt', 'female', 'Voz feminina (português)', 'CC BY 4.0', CML('11247')],
    ['pt', 'male', 'Voz masculina (português)', 'CC BY 4.0', CML('12670')],
    ['nl', 'female', 'Vrouwelijke stem (Nederlands)', 'CC BY 4.0', FLEURS('Dutch', 'nl_nl/train/10001762917384736681.wav')],
    ['nl', 'male', 'Mannelijke stem (Nederlands)', 'CC BY 4.0', FLEURS('Dutch', 'nl_nl/train/10035466137726558965.wav')],
    ['zh', 'female', '女声（中文）', 'CC BY 4.0', FLEURS('Mandarin Chinese', 'cmn_hans_cn/train/10118314636464153280.wav')],
    ['zh', 'male', '男声（中文）', 'CC BY 4.0', FLEURS('Mandarin Chinese', 'cmn_hans_cn/train/10009480476880474721.wav')],
    ['ja', 'female', '女性の声（日本語）', 'CC BY 4.0', FLEURS('Japanese', 'ja_jp/train/10137455817059523569.wav')],
    ['ja', 'male', '男性の声（日本語）', 'CC BY 4.0', FLEURS('Japanese', 'ja_jp/train/10061082085012994791.wav')],
    ['ko', 'female', '여성 음성 (한국어)', 'CC BY 4.0', FLEURS('Korean', 'ko_kr/train/10030969438461356594.wav')],
    ['ko', 'male', '남성 음성 (한국어)', 'CC BY 4.0', FLEURS('Korean', 'ko_kr/train/10169671885861298393.wav')],
  ] as const
).map(([language, gender, name, licence, attribution]) => ({
  id: `default-${language}-${gender[0]}`,
  name,
  language,
  gender,
  licence,
  licenceUrl: licence.startsWith('CC0')
    ? 'https://creativecommons.org/publicdomain/zero/1.0/'
    : 'https://creativecommons.org/licenses/by/4.0/',
  attribution,
  url: 'https://huggingface.co/kyutai/tts-voices',
}));
const defaultSamples = new Set<string>();

/** As cs-engine `add_default_voice`: once per default voice. */
const adoptDefault = (id: string): Voice => {
  const d = MOCK_DEFAULT_VOICES.find((x) => x.id === id);
  if (!d) throw `Unknown default voice ${id}`;
  const existing = state.voices.find((v) => v.source?.kind === 'default' && v.source.id === id);
  if (existing) return existing;
  return addVoice(d.name, d.language as LanguageId, 'zonos3-mini', Date.now(), {
    kind: 'default',
    id: d.id,
    language: d.language,
    gender: d.gender,
    licence: d.licence,
    licenceUrl: d.licenceUrl,
    attribution: d.attribution,
    url: d.url,
  });
};

/** The first-voice policy in use, as cs-engine `first_voice::active`. */
const kokoroFallback = () => !isInstalled('zonos3-mini') && isInstalled('kokoro');

const readyVoices = (): ReadyVoices => {
  const kokoro = kokoroFallback();
  const voices: ReadyVoice[] = kokoro
    ? MOCK_KOKORO_PRESETS.map((p) => ({
        key: `kokoro:${p.id}`,
        label: p.name,
        language: p.language,
        gender: p.gender,
        credit: null,
      }))
    : MOCK_DEFAULT_VOICES.map((d) => ({
        key: d.id,
        label: d.name,
        language: d.language,
        gender: d.gender,
        credit: d.attribution,
        // As cs-engine: the Dutch voices are usable with limits.
        limits: d.language === 'nl' ? 'Some words are misread (WER 0.16 to 0.18).' : null,
      }));
  const current = state.voices.find((v) => v.id === assistantSettings.voiceId);
  const currentKey =
    current?.source?.kind === 'default'
      ? current.source.id
      : current?.source?.kind === 'preset'
        ? `kokoro:${current.source.preset}`
        : null;
  return {
    model: kokoro ? 'kokoro' : 'zonos3-mini',
    modelName: kokoro ? 'Kokoro' : 'ZONOS3-Mini',
    installed: kokoro || isInstalled('zonos3-mini'),
    voices,
    currentKey: voices.some((v) => v.key === currentKey) ? currentKey : null,
    chosen: current ?? null,
  };
};

const adoptReady = (key: string): Voice =>
  key.startsWith('kokoro:') ? adoptPreset(key.slice('kokoro:'.length)) : adoptDefault(key);

/** A few of Kokoro's presets (its manifest has 54; French has one). */
const MOCK_KOKORO_PRESETS: PresetVoice[] = [
  {id: 'ff_siwis', name: 'Siwis', language: 'fr', gender: 'female', note: 'grade B-'},
  {id: 'af_heart', name: 'Heart', language: 'en', gender: 'female', note: 'American English, grade A'},
  {id: 'af_bella', name: 'Bella', language: 'en', gender: 'female', note: 'American English, grade A-'},
  {id: 'am_michael', name: 'Michael', language: 'en', gender: 'male', note: 'American English, grade C+'},
  {id: 'bf_emma', name: 'Emma', language: 'en', gender: 'female', note: 'British English, grade B-'},
  {id: 'bm_george', name: 'George', language: 'en', gender: 'male', note: 'British English, grade C'},
  {id: 'ef_dora', name: 'Dora', language: 'es', gender: 'female', note: null},
  {id: 'em_alex', name: 'Alex', language: 'es', gender: 'male', note: null},
  {id: 'if_sara', name: 'Sara', language: 'it', gender: 'female', note: 'grade C'},
  {id: 'pf_dora', name: 'Dora', language: 'pt', gender: 'female', note: null},
  {id: 'jf_alpha', name: 'Alpha', language: 'ja', gender: 'female', note: 'grade C+'},
  {id: 'zf_xiaobei', name: 'Xiaobei', language: 'zh', gender: 'female', note: 'grade D'},
  {id: 'zm_yunxi', name: 'Yunxi', language: 'zh', gender: 'male', note: 'grade D'},
  {id: 'hf_alpha', name: 'Alpha', language: 'hi', gender: 'female', note: 'grade C'},
];
/** Presets whose sample was "generated" (the first listen takes longer). */
const presetSamples = new Set<string>();

/** As cs-engine `add_preset_voice` through the first-voice policy: once per preset. */
const adoptPreset = (preset: string): Voice => {
  const p = MOCK_KOKORO_PRESETS.find((x) => x.id === preset);
  if (!p) throw `Unknown preset ${preset}`;
  const existing = state.voices.find(
    (v) => v.source?.kind === 'preset' && v.source.model === 'kokoro' && v.source.preset === preset,
  );
  if (existing) return existing;
  return addVoice(p.name, p.language, 'kokoro', Date.now(), {
    kind: 'preset',
    model: 'kokoro',
    preset,
    presetName: p.name,
  });
};

const progress = (p: Partial<SetupProgress> & {step: SetupStep}) =>
  emit('setup://progress', {
    status: 'running',
    downloadedBytes: null,
    totalBytes: null,
    message: null,
    ...p,
  } satisfies SetupProgress);

const checkCancel = () => {
  if (setupCancelled) throw 'cancelled';
};

const runStep = async (step: SetupStep, total: number) => {
  // `?fail=setup-zonos`: no ZONOS3-Mini runtime (the backend's real error).
  if (step === 'voice-model' && total === ZONOS_BYTES && shouldFail('setup-zonos')) {
    throw 'Could not install the ZONOS3-Mini runtime: no prebuilt runtime is available yet. For development, build servers/ggml of the ZONOS3-Mini repository and set CLONE_STUDIO_ZONOS3_BUILD to its build directory';
  }
  const failAt =
    (step === 'voice-model' && shouldFail('setup')) ||
    (step === 'speaker-model' && shouldFail('setup-speaker')) ||
    (step === 'diarizer-model' && shouldFail('setup-diarizer'))
      ? 0.42
      : 2;
  while (downloaded[step] < total) {
    checkCancel();
    if (downloaded[step] / total >= failAt) {
      throw `Download interrupted: connection reset by peer (${(
        downloaded[step] / 1e9
      ).toFixed(1)} GB kept, it will resume)`;
    }
    downloaded[step] = Math.min(
      total,
      downloaded[step] + total / 40 + Math.random() * (total / 80),
    );
    progress({step, downloadedBytes: downloaded[step], totalBytes: total});
    await sleep(110);
  }
};

/** As `stt-models/recommended.toml`: ids only, in order. */
const MOCK_RECOMMENDED: Record<string, string[]> = {
  fr: [
    DEFAULT_STT,
    'qwen3-asr-0.6b-q8_0',
    'parakeet-tdt-0.6b-v3-q8_0',
    'whisper-large-v3-french-q5_0',
  ],
  he: ['whisper-large-v3-turbo-q5_0', 'whisper-large-v3-q5_0', 'whisper-medium-q5_0'],
  ...Object.fromEntries(
    ['en', 'de', 'es', 'it', 'pt', 'nl'].map((l) => [
      l,
      [
        DEFAULT_STT,
        'qwen3-asr-0.6b-q8_0',
        'parakeet-tdt-0.6b-v3-q8_0',
        'whisper-large-v3-turbo-q5_0',
      ],
    ]),
  ),
  ...Object.fromEntries(
    ['zh', 'ja', 'ko', 'ar'].map((l) => [
      l,
      [DEFAULT_STT, 'qwen3-asr-0.6b-q8_0', 'whisper-large-v3-turbo-q5_0'],
    ]),
  ),
};

/** The mock machine has 3 GB free: the largest files show the warning. */
const MOCK_AVAILABLE = 3_000_000_000;

const listSetupSttChoices = async (args?: {language?: unknown}) => {
  const language = String(args?.language ?? 'en').split(/[-_]/)[0].toLowerCase();
  const offered = state.sttInstalled.size === 0;
  const choice = (m: SttEntry) => {
    const fit = m.optimisedFor.includes(language)
      ? 'made-for'
      : !m.languages || m.languages.includes(language)
        ? 'general'
        : 'other';
    const need = m.bytes + 250_000_000;
    return {
      id: m.id,
      name: m.name,
      bytes: m.bytes,
      licence: m.license,
      licenceUrl: `https://huggingface.co/${m.repo}`,
      attribution: m.attribution,
      languages: m.languages,
      optimisedFor: m.optimisedFor,
      forcesLanguage: m.forcesLanguage,
      fit,
      cautions: m.cautions ?? [],
      tooLarge:
        need > MOCK_AVAILABLE
          ? {needBytes: need, availableBytes: MOCK_AVAILABLE, totalBytes: 16_000_000_000}
          : null,
    } as const;
  };
  const ids = MOCK_RECOMMENDED[language] ?? [];
  const rank = {'made-for': 0, general: 1, other: 2} as const;
  return {
    offered,
    language,
    recommended: offered
      ? ids.map((id) => STT_MODELS.find((m) => m.id === id)!).map(choice)
      : [],
    others: offered
      ? STT_MODELS.filter((m) => !ids.includes(m.id))
          .map(choice)
          .sort((a, b) => rank[a.fit] - rank[b.fit])
      : [],
  };
};

const runSetup = async (args?: {language?: unknown; voiceModel?: unknown; sttModel?: unknown}) => {
  if (setupRunning) throw 'Setup is already running';
  const kokoro = args?.voiceModel === 'kokoro';
  // The wizard's speech-to-text pick, on a machine with none (as the backend).
  if (typeof args?.sttModel === 'string') {
    const pick = STT_MODELS.find((m) => m.id === args.sttModel);
    if (!pick) throw `Unknown speech-to-text model: ${args.sttModel}`;
    if (!state.sttInstalled.size) state.sttActive = pick.id;
  }
  const sttBytes = STT_MODELS.find((m) => m.id === state.sttActive)?.bytes ?? SIZES['whisper-model'];
  const sizes = {...SIZES, 'voice-model': kokoro ? KOKORO_BYTES : ZONOS_BYTES, 'whisper-model': sttBytes};
  setupRunning = true;
  setupCancelled = false;
  // As in the backend: the step is the active speech-to-text model.
  state.setup['whisper-model'] = state.sttInstalled.has(state.sttActive);
  state.setup['voice-model'] = isInstalled('zonos3-mini') || isInstalled('kokoro') || state.setup['omnivoice-model'];
  state.setup['speaker-model'] = speakerMode === 'none' || speakerInstalled;
  state.setup['diarizer-model'] = isolationInstalled.has(SORTFORMER_ID);
  try {
    for (const step of STEPS) {
      if (!state.setup[step]) progress({step, status: 'pending'});
    }
    for (const step of STEPS) {
      if (state.setup[step]) {
        progress({step, status: 'done'});
        continue;
      }
      if (step === 'voice-model' && downloaded[step] > sizes[step]) downloaded[step] = 0;
      try {
        await runStep(step, sizes[step]);
      } catch (e) {
        progress({
          step,
          status: 'error',
          message: String(e),
          downloadedBytes: downloaded[step] || null,
          totalBytes: downloaded[step] ? sizes[step] : null,
        });
        // The speaker model and Sortformer are optional: the step shows the
        // error, setup goes on.
        if ((step === 'speaker-model' || step === 'diarizer-model') && e !== 'cancelled') continue;
        throw e;
      }
      state.setup[step] = true;
      if (step === 'voice-model') state.installedExtra.add(kokoro ? 'kokoro' : 'zonos3-mini');
      if (step === 'whisper-model') state.sttInstalled.add(state.sttActive);
      if (step === 'speaker-model') speakerInstalled = true;
      // The same file voice isolation and Models use.
      if (step === 'diarizer-model') isolationInstalled.add(SORTFORMER_ID);
      progress({
        step,
        status: 'done',
        downloadedBytes: sizes[step],
        totalBytes: sizes[step],
      });
    }
    // As `first_voice` in src-tauri: a machine with no voice gets the
    // ready-made voice of the wizard's language (English if none), the
    // woman first, as the assistant's.
    if (state.voices.length === 0) {
      const lang = String(args?.language ?? 'en').split('-')[0];
      const r = readyVoices();
      const v = r.voices.find((x) => x.language === lang) ?? r.voices.find((x) => x.language === 'en')!;
      assistantSettings.voiceId = adoptReady(v.key).id;
    }
  } finally {
    setupRunning = false;
  }
};

// ---------------------------------------------------------------- voice

const voiceProgress = (stage: VoiceStage, message: string | null = null) =>
  emit('voice://progress', {stage, message} satisfies VoiceProgress);

const loadEngine = async (model: ModelInfo) => {
  if (state.engineLoaded.has(model.id)) return;
  voiceProgress('starting-engine', `Starting the ${model.name} sidecar`);
  await sleep(1500);
  voiceProgress('loading-model', `Loading ${model.name} on Apple GPU (MPS)`);
  await sleep(4000);
  state.engineLoaded.add(model.id);
};


/** What someone might say when asked to speak freely. */
const FREE_SPEECH: Record<string, string> = {
  fr:
    'Alors, ce week-end, on est allés marcher au bord du lac avec des amis. ' +
    'Il faisait un peu frais, mais le soleil est sorti vers midi et on a ' +
    'pique-niqué sur l’herbe.',
  en:
    'So this weekend we went for a walk by the lake with some friends. It was ' +
    'a bit chilly, but the sun came out around noon and we had a picnic on the grass.',
  de:
    'Also, am Wochenende waren wir mit Freunden am See spazieren. Es war ein ' +
    'bisschen kühl, aber gegen Mittag kam die Sonne raus, und wir haben auf ' +
    'der Wiese gepicknickt.',
  es:
    'Pues este fin de semana fuimos a caminar junto al lago con unos amigos. ' +
    'Hacía un poco de fresco, pero al mediodía salió el sol y comimos en la hierba.',
  it:
    'Allora, questo fine settimana siamo andati a camminare in riva al lago con ' +
    'degli amici. Faceva un po’ fresco, ma verso mezzogiorno è uscito il sole e ' +
    'abbiamo fatto un picnic sul prato.',
  pt:
    'Então, neste fim de semana fomos caminhar perto do lago com uns amigos. ' +
    'Estava um pouco frio, mas o sol apareceu por volta do meio-dia e fizemos ' +
    'um piquenique na grama.',
  nl:
    'Nou, dit weekend zijn we met vrienden bij het meer gaan wandelen. Het was ' +
    'een beetje fris, maar rond het middaguur kwam de zon tevoorschijn en ' +
    'hebben we op het gras gepicknickt.',
};

const DICTATIONS: Record<string, string> = {
  fr: 'Bonjour à tous, je vous remercie d’être venus si nombreux ce soir.',
  en: 'Hello everyone, and thank you all for coming tonight.',
  de: 'Hallo zusammen, danke, dass ihr heute Abend alle gekommen seid.',
  es: 'Hola a todos, gracias por venir esta noche.',
  it: 'Ciao a tutti, grazie di essere venuti stasera.',
  pt: 'Olá a todos, obrigado por terem vindo esta noite.',
  nl: 'Hallo allemaal, bedankt dat jullie vanavond gekomen zijn.',
};

const checkName = (name: unknown) => {
  const n = String(name ?? '').trim();
  if (n.length < 1 || n.length > 80) throw 'The name must be 1 to 80 characters long';
  return n;
};

/** The voices a voice named `name` made with one of `models` collides with. */
const nameConflicts = (name: string, models: ModelId[], except: string[] = []) =>
  state.voices.filter(
    (v) => !except.includes(v.id) && models.includes(v.model) && sameVoiceName(v.name, name),
  );

/**
 * A new voice of `name` and `model`, or the voice `replace` overwritten in
 * place (same id), as the engine's one-name-one-model rule.
 */
const placeVoice = (
  name: string,
  language: LanguageId,
  model: ModelId,
  replace: unknown,
  source: VoiceSource | null = null,
  cleaning: CleaningRecord | null = null,
) => {
  const taken = nameConflicts(name, [model])[0];
  if (taken && taken.id !== replace) {
    throw `A voice named "${taken.name}" already exists with ${findModel(model).name}: choose another name.`;
  }
  if (taken) {
    Object.assign(taken, {name, language, source, cleaning, cloneSecs: null});
    return taken;
  }
  if (replace) throw 'This voice cannot be overwritten by a voice of another name or model.';
  return addVoice(name, language, model, Date.now(), source, cleaning);
};

// ---------------------------------------------------------------- models

const ALL_LANGUAGES: LanguageId[] = ['fr', 'en', 'de', 'es', 'it', 'pt', 'nl'];

const builtIn = {clones: true, presetCount: 0, description: null, removable: false};

const MODELS: Omit<ModelInfo, 'installed'>[] = [
  {
    id: 'omnivoice',
    name: 'OmniVoice',
    installBytes: 3_300_000_000,
    commercialUse: false,
    license: 'CC-BY-NC-4.0',
    needsTranscript: true,
    languages: ALL_LANGUAGES,
    voiceDesign: {source: "upstream's README; the app's own trial", verified: true, offered: true},
    ...builtIn,
  },
  {
    id: 'zonos3-mini',
    name: 'ZONOS3-Mini',
    installBytes: 1_200_000_000,
    commercialUse: true,
    license: 'Apache-2.0',
    needsTranscript: false,
    languages: ALL_LANGUAGES,
    ...builtIn,
  },
  {
    id: 'kokoro',
    name: 'Kokoro',
    installBytes: 523_719_767,
    commercialUse: true,
    license: 'Apache-2.0',
    needsTranscript: false,
    languages: ['fr', 'en', 'es', 'it', 'pt'],
    clones: false,
    presetCount: 54,
    description:
      'A small (82M parameters) fast speech model with ready-made voices, one of them French (Siwis); it does not clone voices.',
    removable: true,
  },
  {
    id: 'chatterbox-mtl',
    name: 'Chatterbox Multilingual',
    installBytes: 1_193_765_280,
    commercialUse: true,
    license: 'MIT',
    needsTranscript: false,
    languages: ALL_LANGUAGES,
    clones: true,
    presetCount: 1,
    description:
      "Resemble AI's multilingual voice cloning model, run by a native server: it clones a voice from more than 5 seconds of audio without a transcript.",
    removable: false,
  },
  {
    id: 'voxtral-tts',
    name: 'Voxtral TTS',
    installBytes: 4_778_433_434,
    commercialUse: false,
    license: 'CC-BY-NC-4.0',
    needsTranscript: false,
    languages: ['ar', 'de', 'en', 'es', 'fr', 'it', 'nl', 'pt'],
    clones: false,
    presetCount: 20,
    description:
      "Mistral AI's speech model with 20 ready-made voices in nine languages, two of them French; the open checkpoint does not clone voices.",
    removable: false,
  },
  {
    id: 'ming-3.0-tts-0.5b',
    name: 'Ming 3.0 TTS 0.5B',
    installBytes: 1_797_796_122,
    commercialUse: true,
    license: 'MIT',
    needsTranscript: false,
    languages: ['de', 'en', 'es', 'fr', 'ja', 'ko', 'zh'],
    clones: true,
    presetCount: 0,
    description:
      "inclusionAI's 0.5B speech model: it clones a voice from a recording, without its text, and speaks seven languages.",
    removable: false,
  },
  {
    id: 'breeze-tts-2',
    name: 'Breeze TTS 2',
    installBytes: 3_850_315_418,
    commercialUse: false,
    license: 'LicenseRef-BreezeBlue-Research-NC-1.1',
    needsTranscript: true,
    languages: ['en', 'zh'],
    clones: true,
    presetCount: 4,
    voiceDesign: {source: "audio.cpp's model description lists a design task; not tried", verified: false, offered: false},
    description:
      "BreezeBlue's 3B speech model for English and Chinese: it clones a voice from a recording and its text. Research and non-commercial use only.",
    removable: false,
    // Shown in the mock so the size warning can be seen without a small machine.
    tooLarge: {needBytes: 4_000_000_000, availableBytes: 2_600_000_000, totalBytes: 8_000_000_000},
  },
  {
    id: 'qwen3-tts-audiocpp',
    name: 'Qwen3-TTS 0.6B (audio.cpp)',
    installBytes: 1_991_217_728,
    commercialUse: true,
    license: 'Apache-2.0',
    needsTranscript: true,
    languages: ['fr', 'en', 'de', 'es', 'it', 'pt'],
    clones: true,
    presetCount: 18,
    description:
      "Alibaba Qwen's speech model (0.6B parameters, 10 languages including French) run by audio.cpp on the graphics card: it clones a voice from a few seconds of audio and its transcript.",
    removable: false,
  },
];

const isInstalled = (id: ModelId) =>
  id === 'omnivoice'
    ? state.setup['python-env'] && state.setup['omnivoice-model']
    : state.installedExtra.has(id);

const RUNTIME_OF: Record<string, RuntimeId> = {
  omnivoice: 'python',
  kokoro: 'python',
  'zonos3-mini': 'zonos-server',
  'chatterbox-mtl': 'chatterbox-cpp',
};

/** Each runtime's estimate inside a model's `installBytes`, as `EngineKind::runtime_bytes`. */
const RUNTIME_BYTES: Record<RuntimeId, number> = {
  audiocpp: 55_515_226,
  'zonos-server': 69_300_000,
  'chatterbox-cpp': 24_786_296,
  python: 0,
  'transcribe-cpp': 0,
  'llama-cpp': 0,
};

const listModels = (): ModelInfo[] =>
  MODELS.map((m) => {
    const runtime = RUNTIME_OF[m.id] ?? 'audiocpp';
    return {
      ...structuredClone(m),
      runtime,
      runtimeBytes: RUNTIME_BYTES[runtime],
      installed: isInstalled(m.id),
    };
  });

// ---------------------------------------------------------------- runtimes

/** The Windows builds of audio.cpp v0.9.7, as `cs_engine::audiocpp::VARIANTS`. */
const AUDIOCPP_BUILDS: AudiocppBuildOption[] = [
  {
    value: 'windows-x64-cuda13.3',
    variant: 'windows-x64-cuda13.3',
    backend: 'cuda',
    bytes: 284_446_511 + 575_457_454,
    untested: true,
    unsuited: true,
  },
  {value: 'windows-x64-vulkan-portable', variant: 'windows-x64-vulkan-portable', backend: 'vulkan', bytes: 55_515_226},
  {value: 'cpu', variant: 'windows-x64-vulkan-portable', backend: 'cpu', bytes: 55_515_226},
];
const AUDIOCPP_AUTO = 'windows-x64-vulkan-portable';
const audiocppMode = params.get('audiocpp') ?? 'downloading';

const audiocpp = {
  /** The setting: `auto`, a build id, `cpu`. */
  choice: audiocppMode === 'refused' ? 'windows-x64-cuda13.3' : 'auto',
  /** What is in place: the option value installed. */
  installed: (audiocppMode === 'installed'
    ? AUDIOCPP_AUTO
    : audiocppMode === 'refused'
      ? 'windows-x64-cuda13.3'
      : null) as string | null,
  refused: audiocppMode === 'refused' ? ['windows-x64-cuda13.3'] : ([] as string[]),
  progress: null as {done: number; total: number} | null,
  error: null as string | null,
  /** Bumped by each install, so a superseded one stops. */
  run: 0,
};

const audiocppWanted = (): AudiocppBuildOption => {
  const value = audiocpp.choice === 'auto' ? AUDIOCPP_AUTO : audiocpp.choice;
  return AUDIOCPP_BUILDS.find((b) => b.value === value) ?? AUDIOCPP_BUILDS[1]!;
};

const mockRuntimes = (): RuntimeInfo[] => {
  const want = audiocppWanted();
  const current = audiocpp.installed === want.value;
  const refused = current && want.backend !== 'cpu' && audiocpp.refused.includes(want.variant);
  const voices = (id: RuntimeId) => listModels().filter((m) => m.runtime === id).map((m) => m.id);
  return [
    {
      id: 'audiocpp',
      name: 'audio.cpp',
      version: 'v0.9.7',
      backend: refused ? 'cpu' : want.backend,
      variant: want.variant,
      untested: want.untested,
      bytes: want.bytes,
      state: audiocpp.progress
        ? 'installing'
        : current
          ? 'installed'
          : audiocpp.error
            ? 'failed'
            : 'to-download',
      delivery: 'at-launch',
      purpose: 'voices',
      ...(audiocpp.progress
        ? {downloadedBytes: audiocpp.progress.done, totalBytes: audiocpp.progress.total}
        : {}),
      ...(audiocpp.error ? {error: audiocpp.error} : {}),
      models: voices('audiocpp'),
      builds: {
        choice: audiocpp.choice,
        detected: AUDIOCPP_AUTO,
        detectedBackend: 'vulkan',
        options: AUDIOCPP_BUILDS.map((b) => ({...b, refused: audiocpp.refused.includes(b.variant) && b.backend !== 'cpu'})),
        ...(refused ? {refused: true, refusedBackend: want.backend} : {}),
      },
    },
    {
      id: 'zonos-server',
      name: 'zonos3-server',
      version: null,
      backend: 'vulkan',
      variant: null,
      bytes: 69_300_000,
      state: isInstalled('zonos3-mini') ? 'installed' : 'bundled',
      delivery: 'bundled',
      purpose: 'voices',
      models: voices('zonos-server'),
      dependency: true,
    },
    {
      id: 'chatterbox-cpp',
      name: 'chatterbox.cpp',
      version: 'v0.1.0',
      backend: 'vulkan',
      variant: null,
      bytes: 24_786_296,
      state: isInstalled('chatterbox-mtl') ? 'installed' : 'with-model',
      delivery: 'with-model',
      purpose: 'voices',
      models: voices('chatterbox-cpp'),
      dependency: true,
    },
    {
      id: 'python',
      name: 'uv + Python',
      version: 'uv 0.11.28 · Python 3.12',
      backend: null,
      variant: null,
      bytes: null,
      state: isInstalled('kokoro') || isInstalled('omnivoice') ? 'installed' : 'with-model',
      delivery: 'with-model',
      purpose: 'voices',
      models: voices('python'),
    },
    {
      id: 'transcribe-cpp',
      name: 'transcribe.cpp',
      version: '0.4.2',
      backend: 'vulkan',
      variant: null,
      bytes: null,
      state: 'in-app',
      delivery: 'in-app',
      purpose: 'speech-to-text',
      models: [],
    },
    {
      id: 'llama-cpp',
      name: 'llama.cpp',
      version: 'b12588',
      backend: 'vulkan',
      variant: null,
      bytes: 38_844_463,
      state: 'with-model',
      delivery: 'with-model',
      purpose: 'assistant',
      models: [],
    },
  ];
};

/** As `hardware::install_audiocpp`: the build wanted, in the background. */
const installAudiocpp = async () => {
  const run = ++audiocpp.run;
  const want = audiocppWanted();
  if (audiocpp.installed === want.value) return;
  // The processor over the same files: a record, nothing downloaded.
  if (audiocpp.installed && AUDIOCPP_BUILDS.find((b) => b.value === audiocpp.installed)?.variant === want.variant) {
    audiocpp.installed = want.value;
    emit('runtimes://changed', mockRuntimes());
    return;
  }
  audiocpp.error = null;
  audiocpp.progress = {done: 0, total: want.bytes};
  emit('runtimes://changed', mockRuntimes());
  const steps = 40;
  for (let i = 1; i <= steps; i++) {
    await sleep(200);
    if (run !== audiocpp.run) return;
    if (audiocppMode === 'failed' && i === 12) {
      audiocpp.progress = null;
      audiocpp.error = 'Network error: the connection was reset (github.com)';
      emit('runtimes://changed', mockRuntimes());
      return;
    }
    audiocpp.progress = {done: Math.round((want.bytes * i) / steps), total: want.bytes};
    emit('runtime://progress', {runtime: 'audiocpp', downloadedBytes: audiocpp.progress.done, totalBytes: want.bytes});
  }
  audiocpp.progress = null;
  audiocpp.installed = want.value;
  emit('runtimes://changed', mockRuntimes());
};

if (audiocppMode === 'downloading' || audiocppMode === 'failed') {
  setTimeout(() => void installAudiocpp(), 2000);
}

const findModel = (id: unknown): ModelInfo => {
  const model = listModels().find((m) => m.id === id);
  if (!model) throw `Unknown model ${String(id)}`;
  return model;
};

/** Bytes already on disk per model: an interrupted install resumes. */
const modelDownloaded: Partial<Record<ModelId, number>> = {};
let modelInstallRunning = false;
let modelInstallCancelled = false;

let installationStatus: InstallationStatus | null = null;

const publishInstall = (status: Omit<InstallationStatus, 'revision'>) => {
  installationStatus = {...status, revision: (installationStatus?.revision ?? 0) + 1};
  emit('installation://status', installationStatus);
};

async function trackInstall<T>(model: {id: string; name: string}, run: () => Promise<T>): Promise<T> {
  const base = {model: model.id, name: model.name, downloadedBytes: null, totalBytes: null, detail: null};
  modelInstallRunning = true;
  modelInstallCancelled = false;
  publishInstall({...base, phase: 'preparing'});
  try {
    const value = await run();
    publishInstall({...base, phase: 'installed'});
    return value;
  } catch (e) {
    publishInstall({...base, phase: e === 'cancelled' ? 'cancelled' : 'failed', detail: String(e)});
    throw e;
  } finally {
    modelInstallRunning = false;
  }
}

function installProgress(event: string, p: {downloadedBytes: number | null; totalBytes: number | null;
  message?: string | null; model?: string; cleaner?: unknown}) {
  if (modelInstallRunning && installationStatus && installationStatus.model === (p.model ?? p.cleaner)) {
    const phase = p.totalBytes === null || p.downloadedBytes === null ? 'installing'
      : p.downloadedBytes >= p.totalBytes ? 'finishing' : 'downloading';
    publishInstall({...installationStatus, phase, downloadedBytes: p.downloadedBytes,
      totalBytes: p.totalBytes, detail: p.message ?? null});
  }
  emit(event, p);
}

const modelProgress = (p: ModelProgress) => installProgress('model://progress', p);

const publishVoiceModels = () => {
  const models = listModels();
  emit('voice-models://changed', models);
  return models;
};

const installModel = async (id: unknown): Promise<ModelInfo[]> => {
  const model = findModel(id);
  if (model.installed) return publishVoiceModels();
  if (modelInstallRunning) throw 'A model is already being installed';
  const total = model.installBytes;
  return trackInstall(model, async () => {
    const failAt = shouldFail('install-model') ? 0.35 : 2;
    let done = modelDownloaded[model.id] ?? 0;
    while (done < total) {
      if (modelInstallCancelled) throw 'cancelled';
      if (done / total >= failAt) {
        throw `Download interrupted: connection reset by peer (${(done / 1e9).toFixed(1)} GB kept, it will resume)`;
      }
      done = Math.min(total, done + total / 40 + Math.random() * (total / 80));
      modelDownloaded[model.id] = done;
      modelProgress({
        model: model.id,
        downloadedBytes: done,
        totalBytes: total,
        message: `Downloading ${model.name} weights`,
      });
      await sleep(110);
    }
    if (model.removable) {
      modelProgress({model: model.id, downloadedBytes: null, totalBytes: null, message: 'Resolving dependencies'});
      await sleep(600);
    }
    modelProgress({model: model.id, downloadedBytes: total, totalBytes: total, message: 'Checking the files'});
    await sleep(500);
    if (modelInstallCancelled) throw 'cancelled';
    if (model.id === 'omnivoice') {
      state.setup['python-env'] = true;
      state.setup['omnivoice-model'] = true;
    }
    state.installedExtra.add(model.id);
    return publishVoiceModels();
  });
};

// ---------------------------------------------------------------- speech-to-text

type SttEntry = Omit<SttModelInfo, 'installed' | 'active'>;



const ggml = (
  id: SttModelId,
  name: string,
  file: string,
  bytes: number,
  sizeClass: SttModelInfo['sizeClass'],
  quantization: string | null,
  /** A fine-tune from another repo: where it comes from, what it was made for. */
  origin: {repo: string; revision: string; languages: LanguageId[]} | null = null,
): SttEntry => ({
  id,
  name,
  family: 'whisper',
  repo: origin?.repo ?? 'ggerganov/whisper.cpp',
  file,
  revision: origin?.revision ?? '5359861c739e955e79d9a303bcbc70fb988958b1',
  bytes,
  sha256: '0'.repeat(64),
  license: 'MIT',
  attribution: null,
  languages: origin?.languages ?? null,
  optimisedFor: origin?.languages ?? [],
  forcesLanguage: true,
  sizeClass,
  quantization,
  isDefault: id === DEFAULT_STT,
});

const PARAKEET_LANGUAGES: LanguageId[] = [
  'bg', 'hr', 'cs', 'da', 'nl', 'en', 'et', 'fi', 'fr', 'de', 'el', 'hu', 'it',
  'lv', 'lt', 'mt', 'pl', 'pt', 'ro', 'ru', 'sk', 'sl', 'es', 'sv', 'uk',
];

const parakeet = (
  id: SttModelId,
  name: string,
  repo: string,
  revision: string,
  file: string,
  bytes: number,
  attribution: string,
): SttEntry => ({
  id,
  name,
  family: 'parakeet',
  repo,
  file,
  revision,
  bytes,
  sha256: '0'.repeat(64),
  license: 'CC-BY-4.0',
  attribution,
  languages: PARAKEET_LANGUAGES,
  optimisedFor: [],
  forcesLanguage: false,
  sizeClass: null,
  quantization: 'q8_0',
  isDefault: false,
});

/** As the backend's registry: same ids, files, sizes and order. */
const STT_MODELS: SttEntry[] = [
  ggml('whisper-base', 'Whisper base', 'ggml-base.bin', 147_951_465, 'base', null),
  ggml('whisper-small-q5_1', 'Whisper small q5_1', 'ggml-small-q5_1.bin', 190_085_487, 'small', 'q5_1'),
  ggml('whisper-small', 'Whisper small', 'ggml-small.bin', 487_601_967, 'small', null),
  ggml('whisper-medium-q5_0', 'Whisper medium q5_0', 'ggml-medium-q5_0.bin', 539_212_467, 'medium', 'q5_0'),
  ggml('whisper-medium', 'Whisper medium', 'ggml-medium.bin', 1_533_763_059, 'medium', null),
  ggml('whisper-large-v3-turbo-q5_0', 'Whisper large-v3-turbo q5_0', 'ggml-large-v3-turbo-q5_0.bin', 574_041_195, 'large', 'q5_0'),
  ggml('whisper-large-v3-turbo-q8_0', 'Whisper large-v3-turbo q8_0', 'ggml-large-v3-turbo-q8_0.bin', 874_188_075, 'large', 'q8_0'),
  ggml('whisper-large-v3-turbo', 'Whisper large-v3-turbo', 'ggml-large-v3-turbo.bin', 1_624_555_275, 'large', null),
  ggml('whisper-large-v3-q5_0', 'Whisper large-v3 q5_0', 'ggml-large-v3-q5_0.bin', 1_081_140_203, 'large', 'q5_0'),
  ggml('whisper-large-v3', 'Whisper large-v3', 'ggml-large-v3.bin', 3_095_033_483, 'large', null),
  ...(
    [
      ['whisper-large-v3-french-distil-dec2-v0.2-q5_0', 'Whisper large-v3 French distil-dec2 v0.2 q5_0', 'whisper-large-v3-distil-fr-v0.2', 'a9e66d6b03c203f1c2730963bba9e96a80b26175', 537_819_875],
      ['whisper-large-v3-french-distil-dec4-q5_0', 'Whisper large-v3 French distil-dec4 q5_0', 'whisper-large-v3-french-distil-dec4', 'a0ce74c16e81b7f54c30ed7fcd6cec790c4fda23', 574_041_195],
      ['whisper-large-v3-french-distil-dec16-q5_0', 'Whisper large-v3 French distil-dec16 q5_0', 'whisper-large-v3-french-distil-dec16', '16bd02185bdaa6b00fb4b0deb46e47ac1b754b8e', 791_369_259],
      ['whisper-large-v3-french-q5_0', 'Whisper large-v3 French q5_0', 'whisper-large-v3-french', '90a7cd1fea9cd69f80f5a0fc49738418dba96083', 1_081_140_203],
    ] as const
  ).map(([id, name, repo, revision, bytes]) =>
    ggml(id, name, 'ggml-model-q5_0.bin', bytes, 'large', 'q5_0', {
      repo: `bofenghuang/${repo}`,
      revision,
      languages: ['fr'],
    }),
  ),
  {
    id: DEFAULT_STT, name: 'Nemotron 3.5 ASR Streaming 0.6B Q8_0', family: 'nemotron',
    repo: 'handy-computer/nemotron-3.5-asr-streaming-0.6b-gguf', revision: '53ce288f69326b415aeef030cfcb02a08a8096dd',
    file: 'nemotron-3.5-asr-streaming-0.6b-Q8_0.gguf', bytes: 751_094_240,
    sha256: 'b94545b313b3223fda7b2857a52681da813935c2127643d1e9ff0c23d988089c', license: 'OpenMDW-1.1', attribution: null,
    languages: ['en', 'es', 'fr', 'it', 'pt', 'nl', 'de', 'tr', 'ru', 'ar', 'hi', 'ja', 'ko', 'vi', 'uk', 'pl', 'sv', 'cs', 'nb', 'da', 'bg', 'fi', 'hr', 'sk', 'zh', 'hu', 'ro', 'et'],
    optimisedFor: [], forcesLanguage: true,
    sizeClass: null, quantization: 'q8_0', isDefault: true,
  },
  {
    id: 'qwen3-asr-0.6b-q8_0', name: 'Qwen3-ASR 0.6B Q8_0', family: 'qwen3-asr',
    repo: 'handy-computer/qwen3-asr-0.6b-gguf', revision: '7e7c69a577fa2725dfedbe34b5e999336e30a19b',
    file: 'Qwen3-ASR-0.6B-Q8_0.gguf', bytes: 850_423_456,
    sha256: 'f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8', license: 'Apache-2.0', attribution: null,
    languages: ["zh", "en", "yue", "ar", "de", "fr", "es", "pt", "id", "it", "ko", "ru", "th", "vi", "ja", "tr", "hi", "ms", "nl", "sv", "da", "fi", "pl", "cs", "fil", "fa", "el", "ro", "hu", "mk"], optimisedFor: [], forcesLanguage: true,
    sizeClass: null, quantization: 'q8_0', isDefault: false,
  },
  {
    id: 'qwen3-asr-1.7b-q8_0', name: 'Qwen3-ASR 1.7B Q8_0', family: 'qwen3-asr',
    repo: 'handy-computer/Qwen3-ASR-1.7B-gguf', revision: '0e0a596e3959c3f3f2ab7d443a5b6f0f4a4bba6f',
    file: 'Qwen3-ASR-1.7B-Q8_0.gguf', bytes: 2_185_030_624,
    sha256: '9a0d81792dfea2d5f278b8a63deb3ea6e02139ce42c2301f32ea19c4f77526b7', license: 'Apache-2.0', attribution: null,
    languages: ['zh', 'en', 'yue', 'ar', 'de', 'fr', 'es', 'pt', 'id', 'it', 'ko', 'ru', 'th', 'vi', 'ja', 'tr', 'hi', 'ms', 'nl', 'sv', 'da', 'fi', 'pl', 'cs', 'fil', 'fa', 'el', 'ro', 'hu', 'mk'], optimisedFor: [], forcesLanguage: true,
    sizeClass: null, quantization: 'q8_0', isDefault: false,
  },
  {
    id: 'cohere-transcribe-03-2026-q8_0', name: 'Cohere Transcribe 2B (03-2026) Q8_0', family: 'cohere',
    repo: 'handy-computer/cohere-transcribe-03-2026-gguf', revision: '7353b6040bdc1be9e5a3823d99d5fe12afe88264',
    file: 'cohere-transcribe-03-2026-Q8_0.gguf', bytes: 2_410_655_232,
    sha256: '931916663432fd895423a4291a8400221802b288967ca2d435fc5e3141c9e71e', license: 'Apache-2.0', attribution: null,
    languages: ['en', 'fr', 'de', 'es', 'it', 'pt', 'nl', 'pl', 'el', 'ar', 'ja', 'zh', 'vi', 'ko'], optimisedFor: [], forcesLanguage: true,
    sizeClass: null, quantization: 'q8_0', isDefault: false,
  },
  {
    id: 'granite-speech-4.1-2b-q8_0', name: 'IBM Granite Speech 4.1 2B Q8_0', family: 'granite',
    repo: 'handy-computer/granite-speech-4.1-2b-gguf', revision: '6c6a92dfc36d2b9eda767ef2fb2320237672c4b6',
    file: 'granite-speech-4.1-2b-Q8_0.gguf', bytes: 2_559_878_944,
    sha256: 'f6054d4ceb6c4e1984a8d72de8f947d360731a4672311f6ce7b9110cce691369', license: 'Apache-2.0', attribution: null,
    languages: ['en', 'fr', 'de', 'es', 'pt', 'ja'], optimisedFor: [], forcesLanguage: false,
    sizeClass: null, quantization: 'q8_0', isDefault: false,
  },
  {
    id: 'canary-qwen-2.5b-q8_0', name: 'NVIDIA Canary-Qwen 2.5B Q8_0', family: 'canary-qwen',
    repo: 'handy-computer/canary-qwen-2.5b-gguf', revision: 'a4480da236b7d99d7a12186868de021ef4ff5ced',
    file: 'canary-qwen-2.5b-Q8_0.gguf', bytes: 2_797_548_928,
    sha256: 'd89aad1285d5bd5aa441c464d3a4cf37bd5474f70705408e71558d8627415b34', license: 'CC-BY-4.0', attribution: 'Canary-Qwen 2.5B by NVIDIA (https://huggingface.co/nvidia/canary-qwen-2.5b), licensed under CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Converted to GGUF and quantised to Q8_0 by the transcribe.cpp project (https://huggingface.co/handy-computer/canary-qwen-2.5b-gguf).',
    languages: ['en'], optimisedFor: [], forcesLanguage: false,
    sizeClass: null, quantization: 'q8_0', isDefault: false,
  },
  {
    id: 'voxtral-mini-3b-2507-q4_k_m', name: 'Voxtral Mini 3B 2507 Q4_K_M', family: 'voxtral',
    repo: 'handy-computer/Voxtral-Mini-3B-2507-gguf', revision: '3d4e8e74a2ada47b400b2957575b2a9c058efe80',
    file: 'Voxtral-Mini-3B-2507-Q4_K_M.gguf', bytes: 2_984_721_056,
    sha256: '3a6717aa8f8989108d260cbd237584289eec43cc987e10133c33643515936205', license: 'Apache-2.0', attribution: null,
    languages: ['en', 'fr', 'de', 'es', 'it', 'pt', 'nl', 'hi'], optimisedFor: [], cautions: ['may-answer'], forcesLanguage: true,
    sizeClass: null, quantization: 'q4_k_m', isDefault: false,
  },
  parakeet(
    'parakeet-tdt-0.6b-v3-q8_0',
    'Parakeet TDT 0.6B v3 Q8_0',
    'handy-computer/parakeet-tdt-0.6b-v3-gguf',
    'd8d8c32cb2017c57e5307767343e97870f8a7f53',
    'parakeet-tdt-0.6b-v3-Q8_0.gguf',
    739_508_576,
    'Parakeet TDT 0.6B v3 by NVIDIA (https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3), ' +
      'licensed under CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Converted ' +
      'to GGUF and quantised to Q8_0 by the transcribe.cpp project ' +
      '(https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v3-gguf); the weights were ' +
      'not retrained.',
  ),
  parakeet(
    'parakeet-ultra-q8_0',
    'Parakeet Ultra Q8_0',
    'handy-computer/parakeet-ultra-gguf',
    'a1539be1b849ea7463b88343e5277b373d0c4ea9',
    'parakeet-ultra-Q8_0.gguf',
    740_363_168,
    'Parakeet Ultra by Moondream (https://huggingface.co/moondream/parakeet-ultra), a ' +
      "post-trained version of NVIDIA's Parakeet TDT 0.6B v3, licensed under CC BY 4.0 " +
      '(https://creativecommons.org/licenses/by/4.0/). Converted to GGUF and quantised to ' +
      'Q8_0 by the transcribe.cpp project ' +
      '(https://huggingface.co/handy-computer/parakeet-ultra-gguf); the weights were not ' +
      'retrained.',
  ),
];

if (ready) state.sttInstalled.add(state.sttActive);
/** Bytes on disk per speech-to-text model: an interrupted install resumes. */
const sttDownloaded: Record<SttModelId, number> = {};
if (sttMode === 'several') {
  if (ready) {
    for (const id of ['whisper-base', 'whisper-small-q5_1', 'whisper-medium-q5_0']) {
      state.sttInstalled.add(id);
    }
  }
  sttDownloaded['whisper-large-v3-turbo'] = 612_000_000;
}

const listSttModels = (): SttModelInfo[] =>
  STT_MODELS.map((m) => ({
    ...structuredClone(m),
    installed: state.sttInstalled.has(m.id),
    active: m.id === state.sttActive,
  }));

const findSttModel = (id: unknown): SttEntry => {
  const model = STT_MODELS.find((m) => m.id === id);
  if (!model) throw `Unknown speech-to-text model: "${String(id)}".`;
  return model;
};

const notInstalled = (m: SttEntry) =>
  `The ${m.name} speech-to-text model is not installed. Install it from the Models tab first.`;

const sttProgress = (p: SttModelProgress) => installProgress('stt-model://progress', p);

const installSttModel = async (id: unknown): Promise<SttModelInfo[]> => {
  const model = findSttModel(id);
  if (setupRunning) throw 'Setup is already running.';
  if (modelInstallRunning) throw 'A model is already being installed.';
  const total = model.bytes;
  if (state.sttInstalled.has(model.id)) {
    sttProgress({model: model.id, downloadedBytes: total, totalBytes: total, message: null});
    return listSttModels();
  }
  return trackInstall(model, async () => {
    // The first event counts what a resumed download already has.
    let done = sttDownloaded[model.id] ?? 0;
    sttProgress({model: model.id, downloadedBytes: done, totalBytes: total, message: null});
    const failAt = shouldFail('install-stt-model') ? 0.4 : 2;
    while (done < total) {
      if (modelInstallCancelled) throw 'cancelled';
      if (done / total >= failAt) {
        throw `Download of ${model.file} failed: connection reset by peer`;
      }
      done = Math.min(total, done + total / 30 + Math.random() * (total / 60));
      sttDownloaded[model.id] = done;
      sttProgress({model: model.id, downloadedBytes: done, totalBytes: total, message: model.file});
      await sleep(100);
    }
    // The SHA-256 check.
    await sleep(400);
    if (modelInstallCancelled) throw 'cancelled';
    state.sttInstalled.add(model.id);
    delete sttDownloaded[model.id];
    sttProgress({model: model.id, downloadedBytes: total, totalBytes: total, message: null});
    return listSttModels();
  });
};

const removeSttModel = async (id: unknown): Promise<SttModelInfo[]> => {
  const model = findSttModel(id);
  if (setupRunning) throw 'Setup is already running.';
  if (modelInstallRunning) throw 'A model is already being installed.';
  await sleep(150);
  if (model.id === state.sttActive) {
    throw `${model.name} is the speech-to-text model in use. Select another one before removing it.`;
  }
  if (state.sttInstalled.has(model.id) && state.sttInstalled.size === 1) {
    throw `${model.name} is the only speech-to-text model installed, so it cannot be removed.`;
  }
  if (shouldFail('remove-stt-model')) throw `Could not read or write ${model.file}: permission denied`;
  state.sttInstalled.delete(model.id);
  delete sttDownloaded[model.id];
  return listSttModels();
};

const selectSttModel = async (id: unknown): Promise<SttModelInfo[]> => {
  const model = findSttModel(id);
  if (!state.sttInstalled.has(model.id)) throw notInstalled(model);
  await sleep(100);
  if (shouldFail('select-stt-model')) throw 'Could not read or write settings.json: disk full';
  state.sttActive = model.id;
  state.settings.sttModelId = model.id;
  // The previous model is freed at once.
  if (state.sttLoaded !== model.id) state.sttLoaded = null;
  return listSttModels();
};

/** Inference seconds per second of audio, by size; turbo's 4-layer decoder
 * makes it much faster than large-v3. Made up for the mock only. */
const SIZE_RTF: Record<SttSizeClass, number> = {
  base: 0.04,
  small: 0.09,
  medium: 0.21,
  large: 0.34,
};
const jitter = () => 0.9 + Math.random() * 0.2;
const simulatedLoadSecs = (m: SttEntry) => (0.25 + (m.bytes / 1e9) * 1.4) * jitter();
const simulatedRunSecs = (m: SttEntry, audioSecs: number) => {
  // Turbo and the distilled French models have pruned decoders.
  // Parakeet: about 0.04 s plus 0.014 s per second of audio on an M2 Pro.
  if (m.family === 'parakeet') return (0.04 + audioSecs * 0.014) * jitter();
  const rtf =
    m.id.includes('turbo') || m.id.includes('distil') ? 0.13 : SIZE_RTF[m.sizeClass ?? 'large'];
  return (0.15 + audioSecs * rtf * (m.quantization ? 0.85 : 1)) * jitter();
};

/** Smaller models drop accents and punctuation, as a comparison might show. */
const heardBy = (m: SttEntry, text: string) => {
  if (m.sizeClass === 'base') {
    return text
      .normalize('NFD')
      .replace(/[̀-ͯ]/g, '')
      .replace(/[,.;:!?]/g, '')
      .toLowerCase();
  }
  if (m.sizeClass === 'small') return text.replace(/,/g, '');
  if (m.sizeClass === 'medium' && m.quantization) return text.replace(/\.$/, '');
  return text;
};

/** Loads `id` in place of the model in memory when needed, then
 * transcribes; frees it afterwards unless `keepLoaded`. */
const runStt = async (id: SttModelId, spoken: string, audioSecs: number, keepLoaded: boolean) => {
  const model = findSttModel(id);
  if (!state.sttInstalled.has(id)) throw notInstalled(model);
  let loadSecs: number | null = null;
  if (state.sttLoaded !== id) {
    state.sttLoaded = null;
    loadSecs = simulatedLoadSecs(model);
    await sleep((loadSecs * 1000) / 3);
    state.sttLoaded = id;
  }
  const transcribeSecs = simulatedRunSecs(model, audioSecs);
  await sleep((transcribeSecs * 1000) / 3);
  if (!keepLoaded) state.sttLoaded = null;
  return {text: heardBy(model, spoken), loadSecs, transcribeSecs};
};

const transcribeWithActive = async (spoken: string, audioSecs: number): Promise<Transcription> => {
  const modelId = state.sttActive;
  const r = await runStt(modelId, spoken, audioSecs, true);
  return {modelId, audioSecs, ...r};
};

// ---------------------------------------------------------------- artifacts

const MOCK_DATA_DIR = '/Users/demo/Library/Application Support/com.clonestudio.app';

/** What the backend would find on disk, derived from the mock's state. */
const mockArtifacts = (): Artifact[] => {
  const at = (rel: string) => `${MOCK_DATA_DIR}/${rel}`;
  const row = (
    id: Artifact['id'],
    kind: Artifact['kind'],
    rel: string,
    installed: boolean,
    bytes: number | null,
  ): Artifact => ({id, kind, path: at(rel), installed, bytes});
  const omni = state.setup['omnivoice-model'];
  const zonos = state.installedExtra.has('zonos3-mini');
  const pyEnv = state.setup['python-env'];
  return [
    row(
      'omnivoice-model',
      'model',
      'models/omnivoice',
      omni,
      omni
        ? 3_267_467_171
        : (modelDownloaded.omnivoice ?? 0) || null,
    ),
    ...(['whisper', 'parakeet', 'qwen3-asr', 'voxtral', 'nemotron', 'cohere', 'granite', 'canary-qwen'] as const).map((family) => {
      const models = STT_MODELS.filter((m) => m.family === family);
      const installed = models.some((m) => state.sttInstalled.has(m.id));
      return row(
        `${family}-model`,
        'model',
        `models/${family}`,
        installed,
        models.reduce(
          (sum, m) => sum + (state.sttInstalled.has(m.id) ? m.bytes : (sttDownloaded[m.id] ?? 0)),
          family === 'nemotron' && !state.sttInstalled.size ? downloaded['whisper-model'] : 0,
        ) || null,
      );
    }),
    row('vad-model', 'model', 'models/vad', hf.vadInstalled, hf.vadInstalled ? VAD_BYTES : null),
    row(
      'zonos3-mini-model',
      'model',
      'models/zonos3-mini',
      zonos,
      zonos ? 1_160_861_792 : modelDownloaded['zonos3-mini'] || null,
    ),
    row(
      'llm-model',
      'model',
      'models/llm',
      llm.installed.size > 0,
      LLM_MODELS.reduce(
        (sum, m) => sum + (llm.installed.has(m.id) ? m.bytes : (llm.downloaded[m.id] ?? 0)),
        0,
      ) || null,
    ),
    ...(cleanerMode === 'none'
      ? []
      : [
          row(
            'cleaner-model',
            'model',
            'models/cleaners',
            cleanerInstalled,
            cleanerInstalled ? MOCK_CLEANER.downloadBytes : cleanerDownloaded || null,
          ),
        ]),
    row('python-env', 'runtime', 'sidecar', pyEnv, pyEnv ? 1_283_605_504 : null),
    row(
      'zonos3-mini-runtime',
      'runtime',
      'runtimes/zonos3-mini',
      zonos,
      zonos ? 22_814_720 : null,
    ),
    // Installed at launch whatever the voice model: one build per computer.
    {
      ...row('audiocpp-runtime', 'runtime', 'runtimes/audiocpp', true, 112_400_000),
      build: {backend: 'vulkan', variant: 'windows-x64-vulkan-portable', untested: false},
    },
    row(
      'llama-runtime',
      'runtime',
      'runtimes/llama',
      llm.runtimeInstalled,
      llm.runtimeInstalled ? 24_904_112 : null,
    ),
    row(
      'voices',
      'user-data',
      'voices',
      true,
      state.voices.length ? state.voices.length * 23_000 : null,
    ),
    row(
      'generated',
      'user-data',
      'generated',
      true,
      state.generated.length
        ? state.generated.reduce((sum, c) => sum + Math.round(c.durationSecs * 48_000), 0)
        : null,
    ),
    row('settings', 'user-data', 'settings.json', true, 214),
    ...(pyEnv ? [row('cache', 'cache', 'cache', true, 1_602_221_056)] : []),
  ];
};

// ---------------------------------------------------------------- video import

const MOCK_VIDEO_SECS = 3600;
const downloadedVideos = new Set<string>();
let importRunning = false;
let importCancelled = false;

const importProgress = (stage: ImportStage, p: Partial<ImportProgress> = {}) =>
  emit('import://progress', {
    stage,
    downloadedBytes: null,
    totalBytes: null,
    message: null,
    ...p,
  } satisfies ImportProgress);

const checkImportCancel = () => {
  if (importCancelled) throw 'cancelled';
};

const importReference = async (
  url: unknown,
  start: unknown,
  end: unknown,
): Promise<ImportedReference> => {
  const parsed = parseMediaUrl(String(url ?? ''));
  if (!parsed.ok) throw 'This is not a video or audio link';
  const s = Number(start);
  const e = Number(end);
  if (!Number.isFinite(s) || !Number.isFinite(e) || s < 0) throw 'Invalid range';
  if (e - s < 3 || e - s > 20) throw 'The range must be 3 to 20 seconds long';
  if (importRunning) throw 'An import is already running';
  importRunning = true;
  importCancelled = false;
  const id = parsed.link.videoId ?? parsed.link.key;
  try {
    importProgress('preparing', {message: `Resolving ${id}`});
    await sleep(700);
    checkImportCancel();
    if (id === 'aaaaaaaaaaa') throw 'yt-dlp: ERROR: [youtube] aaaaaaaaaaa: Private video';
    if (e > MOCK_VIDEO_SECS) throw 'The range ends after the end of the video';
    if (!downloadedVideos.has(id)) {
      const total = 9_400_000;
      let done = 0;
      const failAt = shouldFail('import') ? 0.55 : 2;
      while (done < total) {
        checkImportCancel();
        if (done / total >= failAt) throw 'Download failed: HTTP Error 403: Forbidden';
        done = Math.min(total, done + total / 25 + Math.random() * (total / 50));
        importProgress('downloading', {
          downloadedBytes: done,
          totalBytes: total,
          message: 'Downloading audio (m4a)',
        });
        await sleep(120);
      }
      downloadedVideos.add(id);
    }
    checkImportCancel();
    importProgress('extracting', {message: 'Cutting and downmixing'});
    await sleep(900);
    checkImportCancel();
    // The ends are the user's choice: no silence is trimmed, only the cut.
    const info = capReference(0, e - s);
    state.clips.reference = info;
    resetVersions();
    return {
      ...info,
      source: {
        kind: 'video',
        url: parsed.link.canonicalUrl,
        videoId: id,
        ...(parsed.link.videoId === null ? {extractor: 'generic'} : {}),
        title: `Mock video ${id}`,
        startSecs: s,
        endSecs: e,
      },
    };
  } finally {
    importRunning = false;
  }
};

// ---------------------------------------------------------------- files

/*
 * Audio files (the "From an audio file" mode). In the browser there is no
 * file system: a file is known by its path, and the mock makes it up from
 * the name. `…short…` is 2.4 s long, `…long…` an hour and two minutes, any
 * other 95.3 s; `.amr`/`.wma` are refused as the backend refuses them; a path
 * containing `missing` does not exist; `.mp4`/`.mov`/`.mkv`/`.webm` are
 * videos. For saved voices, a path containing `gone` is missing and one
 * containing `edited` has changed. Drag a file from the desktop onto the
 * file step to "drop" it (the mock only sees its name).
 */
const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;
const extOf = (path: string) => (path.match(/\.([^.\\/]+)$/)?.[1] ?? '').toLowerCase();

const probeFile = async (path: string): Promise<AudioFileInfo> => {
  await sleep(250);
  const name = fileName(path);
  const ext = extOf(path);
  if (!path.startsWith('/')) throw `the path ${path} is not absolute`;
  if (/missing/i.test(path)) {
    throw `The file ${path} cannot be found: it may have been moved, renamed or deleted.`;
  }
  const formats =
    'MP3, AAC (M4A, MP4, MOV, 3GP), FLAC, Ogg Vorbis, Opus (OGG, OPUS, WebM: WhatsApp and ' +
    'Telegram voice notes), WAV, AIFF, CAF, ALAC, and the audio of MP4, MOV, MKV and WebM videos';
  if (ext === 'amr') {
    throw `${name} cannot be used: it is an AMR voice recording, which Clone Studio cannot decode. Clone Studio reads ${formats}.`;
  }
  if (ext === 'wma') {
    throw `${name} cannot be used: Windows Media files cannot be read. Clone Studio reads ${formats}.`;
  }
  const video = ['mp4', 'mov', 'mkv', 'webm', 'm4v'].includes(ext);
  const codec: Record<string, string> = {
    mp3: 'MP3', m4a: 'AAC', aac: 'AAC', flac: 'FLAC', ogg: 'Opus', opus: 'Opus', oga: 'Vorbis',
    wav: 'PCM', aif: 'PCM', aiff: 'PCM', caf: 'AAC', '3gp': 'AAC', mp4: 'AAC', mov: 'AAC',
    mkv: 'Opus', webm: 'Opus',
  };
  const durationSecs = /short/i.test(name) ? 2.4 : /long/i.test(name) ? 3725.4 : 95.3;
  return {
    path,
    fileName: name,
    sizeBytes: Math.round(durationSecs * (video ? 250_000 : 16_000)),
    modifiedMs: Date.now() - 86_400_000,
    durationSecs,
    sampleRate: ['ogg', 'opus', 'webm', 'mkv'].includes(ext) ? 48_000 : 44_100,
    channels: ext === 'ogg' || ext === 'opus' ? 1 : 2,
    codec: codec[ext] ?? 'AAC',
    hasVideo: video,
  };
};

const importFile = async (path: unknown, start: unknown, end: unknown): Promise<ImportedReference> => {
  const s = Number(start);
  const e = Number(end);
  if (!Number.isFinite(s) || !Number.isFinite(e) || s < 0) throw 'Invalid range';
  if (e - s < 3 || e - s > 20) throw `The selection is ${(e - s).toFixed(1)} s long; choose 3 to 20 seconds.`;
  if (importRunning) throw 'An import is already running.';
  importRunning = true;
  importCancelled = false;
  try {
    importProgress('extracting', {message: `Decoding ${fileName(String(path))}`});
    const info = await probeFile(String(path));
    if (e > info.durationSecs + 1) {
      throw `The selection ends at ${Math.round(e)} s but the file is ${Math.round(info.durationSecs)} s long.`;
    }
    await sleep(500);
    checkImportCancel();
    if (shouldFail('import')) throw 'Could not decode the audio: malformed frame';
    const noisyFile = /noisy|bruit/i.test(String(path)) || params.get('noise') === '1';
    const clip: ClipInfo = {
      durationSecs: e - s,
      trimmedSecs: 0,
      cutSecs: 0,
      noisy: noisyFile,
      snrDb: noisyFile ? 10.2 : 31.4,
    };
    state.clips.reference = clip;
    resetVersions();
    const source: FileSource = {
      kind: 'file',
      path: info.path,
      fileName: info.fileName,
      sizeBytes: info.sizeBytes,
      modifiedMs: info.modifiedMs,
      startSecs: s,
      endSecs: e,
    };
    return {...clip, source};
  } finally {
    importRunning = false;
  }
};

/** Files dragged from the desktop onto the page stand for dropped paths. */
export const mockFileDrop = (cb: (e: {over: boolean; paths: string[]}) => void) => {
  const over = (e: DragEvent) => {
    if (!e.dataTransfer?.types.includes('Files')) return;
    e.preventDefault();
    cb({over: true, paths: []});
  };
  const leave = (e: DragEvent) => {
    if (e.relatedTarget === null) cb({over: false, paths: []});
  };
  const drop = (e: DragEvent) => {
    e.preventDefault();
    const names = Array.from(e.dataTransfer?.files ?? []).map((f) => `/Users/you/Desktop/${f.name}`);
    cb({over: false, paths: names});
  };
  window.addEventListener('dragover', over);
  window.addEventListener('dragleave', leave);
  window.addEventListener('drop', drop);
  return Promise.resolve(() => {
    window.removeEventListener('dragover', over);
    window.removeEventListener('dragleave', leave);
    window.removeEventListener('drop', drop);
  });
};

// ---------------------------------------------------------------- cleaning

/*
 * The cleaner the app offers, simulated: DeepFilterNet 3, a speech denoiser
 * (`removes: ['noise']`), 8 MB to download. `cleaner=installed`: already
 * installed. `cleaner=none`: no cleaner in this build (the option is shown
 * disabled). Otherwise it is offered and not downloaded, as on a fresh
 * install. `fail=clean` makes the first cleaning fail,
 * `fail=install-cleaner` its first download.
 */
const cleanerMode = params.get('cleaner');
let cleanerInstalled = cleanerMode === 'installed';
let cleanerDownloaded = 0;
const MOCK_CLEANER = {
  id: 'deepfilternet3',
  name: 'DeepFilterNet 3',
  removes: ['noise'] as ('music' | 'noise')[],
  downloadBytes: 7_983_136,
  licence: 'MIT OR Apache-2.0',
  attribution: 'DeepFilterNet by Hendrik Schröter et al.',
};
const cleaningCapability = (): CleaningCapability => {
  if (cleanerMode === 'none') {
    return {available: false, reason: 'no-cleaner', cleaners: []};
  }
  return {
    available: cleanerInstalled,
    reason: cleanerInstalled ? null : 'not-installed',
    cleaners: [{...MOCK_CLEANER, installed: cleanerInstalled}],
  };
};
/** Both versions of the reference after a cleaning, and which is chosen. */
let versions: {original: ClipInfo; record: CleaningRecord; chosen: ReferenceVersion} | null = null;
let cleanRunning = false;
let cleanCancelled = false;
function resetVersions() {
  versions = null;
}

// --------------------------------------- voice recognition and separation

/**
 * The speaker model and the isolation models, simulated. `speaker=installed`
 * / `isolation=installed`: already installed; `speaker=none`: no speaker
 * model in this build. `fail=install-speaker` / `fail=install-isolation`
 * make the first download fail. Installs go through the shared slot
 * (`installation://status`), as in the app.
 */
const speakerMode = params.get('speaker');
let speakerInstalled = speakerMode === 'installed';
let speakerDownloaded = 0;
const MOCK_SPEAKER = {
  id: 'campplus-voxceleb',
  name: 'CAM++ (3D-Speaker, VoxCeleb)',
  licence: 'Apache-2.0',
  attribution: '3D-Speaker by Alibaba DAMO Academy',
  downloadBytes: 29_596_979,
  memoryNote: 'Estimated from the model file and the ONNX runtime, not measured.',
};
const speakerModel = (): SpeakerModelInfo | null =>
  speakerMode === 'none'
    ? null
    : {
        ...MOCK_SPEAKER,
        installed: speakerInstalled,
        diskBytes: speakerInstalled ? MOCK_SPEAKER.downloadBytes : 0,
        printWaiting: !speakerInstalled,
      };

const MOCK_ISOLATION: Omit<IsolationModelInfo, 'installed' | 'diskBytes'>[] = [
  {
    id: 'melband-roformer-vocals',
    kind: 'separator',
    name: 'Mel-Band RoFormer (vocals)',
    description: 'Removes music and effects from a soundtrack and keeps the voices.',
    licence: 'MIT',
    licenceUrl: 'https://opensource.org/license/mit',
    attribution: null,
    downloadBytes: 913_106_900,
    installBytes: 1_900_000_000,
    memoryNote: 'Estimated from the weights and the torch environment, not measured.',
    optional: false,
  },
  {
    id: 'sortformer-4spk-v2.1',
    kind: 'diarizer',
    name: 'NVIDIA Sortformer (4 speakers)',
    description: 'Finds who speaks when, including overlapping speech, for up to four speakers.',
    licence: 'NVIDIA Open Model License',
    licenceUrl: 'https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/',
    attribution: 'Licensed by NVIDIA Corporation under the NVIDIA Open Model License',
    downloadBytes: 139_310_336,
    installBytes: 139_310_336,
    memoryNote: null,
    optional: true,
  },
];
const isolationInstalled = new Set<string>(
  params.get('isolation') === 'installed' ? MOCK_ISOLATION.map((m) => m.id) : [],
);
const isolationDownloaded: Record<string, number> = {};
const isolationModels = (): IsolationModelInfo[] =>
  MOCK_ISOLATION.map((m) => ({
    ...m,
    installed: isolationInstalled.has(m.id),
    diskBytes: isolationInstalled.has(m.id) ? m.installBytes : 0,
  }));

/** One simulated download in the shared slot, resumable through `done`. */
async function slotDownload(
  model: {id: string; name: string},
  total: number,
  failOp: string,
  done: {get: () => number; set: (n: number) => void},
  environment: boolean,
) {
  const failAt = shouldFail(failOp) ? 0.4 : 2;
  await trackInstall(model, async () => {
    while (done.get() < total) {
      installProgress('isolation://mock', {model: model.id, downloadedBytes: done.get(), totalBytes: total});
      await sleep(150);
      if (modelInstallCancelled) throw 'cancelled';
      if (done.get() / total >= failAt) throw `Download of ${model.name} failed: connection reset by peer`;
      done.set(Math.min(total, done.get() + total / 20));
    }
    installProgress('isolation://mock', {model: model.id, downloadedBytes: total, totalBytes: total});
    if (environment) {
      installProgress('isolation://mock', {
        model: model.id,
        downloadedBytes: null,
        totalBytes: null,
        message: 'Installing its Python environment',
      });
      await sleep(1200);
    }
  });
}

const separationCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  get_family_models: async ({family}) => {
    await sleep(60);
    if (family !== 'voice_detector') return [];
    const speaker = speakerModel();
    return [
      {id: 'silero-vad-v6.2', name: 'Silero VAD v6.2', licence: 'MIT', installed: true, diskBytes: 928_000, loaded: false},
      ...(speaker
        ? [{id: speaker.id, name: speaker.name, licence: speaker.licence, installed: speaker.installed, diskBytes: speaker.diskBytes, loaded: false}]
        : []),
    ];
  },
  get_speaker_model: async () => {
    await sleep(60);
    return speakerModel();
  },
  install_speaker_model: async () => {
    if (speakerMode === 'none') throw 'This build has no speaker model.';
    if (speakerInstalled) return speakerModel();
    if (modelInstallRunning) throw 'A model is already being installed';
    await slotDownload(MOCK_SPEAKER, MOCK_SPEAKER.downloadBytes, 'install-speaker', {
      get: () => speakerDownloaded,
      set: (n) => (speakerDownloaded = n),
    }, false);
    speakerInstalled = true;
    return speakerModel();
  },
  remove_speaker_model: async () => {
    if (modelInstallRunning) throw 'A model is being installed; try again when it is done.';
    await sleep(120);
    speakerInstalled = false;
    speakerDownloaded = 0;
    return speakerModel();
  },
  list_isolation_models: async () => {
    await sleep(60);
    return isolationModels();
  },
  install_isolation_model: async ({id}) => {
    const model = MOCK_ISOLATION.find((m) => m.id === id);
    if (!model) throw `Unknown isolation model: "${String(id)}".`;
    if (isolationInstalled.has(model.id)) return isolationModels();
    if (modelInstallRunning) throw 'A model is already being installed';
    await slotDownload(model, model.downloadBytes, 'install-isolation', {
      get: () => isolationDownloaded[model.id] ?? 0,
      set: (n) => (isolationDownloaded[model.id] = n),
    }, model.installBytes > model.downloadBytes);
    isolationInstalled.add(model.id);
    return isolationModels();
  },
  remove_isolation_model: async ({id}) => {
    const model = MOCK_ISOLATION.find((m) => m.id === id);
    if (!model) throw `Unknown isolation model: "${String(id)}".`;
    if (modelInstallRunning) throw 'A model is being installed; try again when it is done.';
    await sleep(120);
    isolationInstalled.delete(model.id);
    delete isolationDownloaded[model.id];
    return isolationModels();
  },
  start_isolate_voices: async () => {
    await sleep(80);
  },
  read_clipboard_text: async () => null,
};

// ------------------------------------------------- voice deletion requests

let deletionRequest: VoiceDeletionRequest | null = null;
let deletionSeeded = params.get('deletion') !== 'pending';
const deletionCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  get_voice_deletion_request: async () => {
    await sleep(40);
    if (!deletionSeeded && state.voices.length > 1) {
      deletionSeeded = true;
      const now = Date.now();
      deletionRequest = {
        id: 'del-mock',
        voices: state.voices.slice(1).map((v) => ({id: v.id, name: v.name})),
        createdAt: now,
        expiresAt: now + 10 * 60 * 1000,
      };
    }
    if (deletionRequest && Date.now() >= deletionRequest.expiresAt) deletionRequest = null;
    return structuredClone(deletionRequest);
  },
  answer_voice_deletion_request: async ({id, confirm}): Promise<VoiceDeletionOutcome> => {
    const r = deletionRequest;
    if (!r || r.id !== id) throw 'Invalid argument: this deletion request is no longer waiting';
    deletionRequest = null;
    emit('voice-deletion://changed', null);
    const out: VoiceDeletionOutcome = {deleted: [], kept: [], failed: []};
    if (!confirm) return out;
    await sleep(300);
    for (const v of r.voices) {
      if (shouldFail('delete-voice')) {
        out.failed.push([v, 'permission denied']);
        continue;
      }
      state.voices = state.voices.filter((x) => x.id !== v.id);
      out.deleted.push(v);
    }
    emit('voices://changed', null);
    return out;
  },
};

// ------------------------------------------------- model install requests

let installRequest: ModelInstallRequest | null =
  params.get('install') === 'pending'
    ? {
        id: 'inst-mock',
        kind: 'voice',
        modelId: 'zonos3-mini',
        name: 'ZONOS3-Mini',
        downloadBytes: 1_160_861_792,
        licence: 'Apache-2.0',
        useIt: true,
        createdAt: Date.now(),
        expiresAt: Date.now() + 10 * 60 * 1000,
      }
    : null;
const installRequestCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  get_model_install_request: async () => {
    await sleep(40);
    return structuredClone(installRequest);
  },
  answer_model_install_request: async ({id, confirm}): Promise<ModelInstallOutcome> => {
    const r = installRequest;
    if (!r || r.id !== id) throw 'Invalid argument: this install request is no longer waiting';
    installRequest = null;
    emit('model-install-request://changed', null);
    if (!confirm) return {installed: false, used: false};
    let installed = false;
    if (r.downloadBytes > 0) {
      if (r.kind === 'voice') await installModel(r.modelId);
      else await installSttModel(r.modelId);
      installed = true;
    }
    if (installed && r.useIt) {
      installRequest = {...r, id: r.id + '-use', downloadBytes: 0};
      emit('model-install-request://changed', installRequest);
      return {installed, used: false};
    }
    if (r.useIt) {
      if (r.kind === 'voice') state.settings.lastModelId = r.modelId as ModelId;
      else await selectSttModel(r.modelId);
    }
    return {installed, used: r.useIt};
  },
};

const cleanCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  get_cleaning_capability: async () => {
    await sleep(60);
    return cleaningCapability();
  },
  install_cleaner: async ({id}) => {
    if (id !== MOCK_CLEANER.id || cleanerMode === 'none') throw `Unknown cleaning model: "${id}".`;
    if (cleanerInstalled) return cleaningCapability();
    if (modelInstallRunning) throw 'A model is already being installed';
    const total = MOCK_CLEANER.downloadBytes;
    const failAt = shouldFail('install-cleaner') ? 0.4 : 2;
    return trackInstall(MOCK_CLEANER, async () => {
      // Resumes where an interrupted download stopped.
      while (cleanerDownloaded < total) {
        installProgress('cleaner://progress', {cleaner: id, downloadedBytes: cleanerDownloaded, totalBytes: total});
        await sleep(150);
        if (modelInstallCancelled) throw 'cancelled';
        if (cleanerDownloaded / total >= failAt) {
          throw 'Download of DeepFilterNet3_onnx.tar.gz failed: connection reset by peer';
        }
        cleanerDownloaded = Math.min(total, cleanerDownloaded + total / 20);
      }
      installProgress('cleaner://progress', {cleaner: id, downloadedBytes: total, totalBytes: total});
      cleanerInstalled = true;
      return cleaningCapability();
    });
  },
  remove_cleaner: async ({id}) => {
    if (id !== MOCK_CLEANER.id || cleanerMode === 'none') throw `Unknown cleaning model: "${id}".`;
    if (modelInstallRunning) throw 'A model is being installed; try again when it is done.';
    if (cleanRunning) throw 'The audio is being cleaned; try again when it is done.';
    await sleep(120);
    cleanerInstalled = false;
    cleanerDownloaded = 0;
    return cleaningCapability();
  },
  clean_reference: async (): Promise<CleanedReference> => {
    const clip = versions?.original ?? state.clips.reference;
    if (clip === undefined) throw 'Nothing has been recorded for the reference yet.';
    if (!cleaningCapability().available) throw 'No cleaning model is installed yet.';
    if (cleanRunning) throw 'The audio is already being cleaned.';
    cleanRunning = true;
    cleanCancelled = false;
    try {
      const steps = 20;
      for (let i = 0; i <= steps; i++) {
        if (cleanCancelled) throw 'cancelled';
        emit('clean://progress', {fraction: i / steps, cleaner: MOCK_CLEANER.id, cleanerName: MOCK_CLEANER.name});
        await sleep(110);
      }
      if (shouldFail('clean')) throw 'Cleaning the audio failed: the model ran out of memory';
      const record: CleaningRecord = {
        stages: [{cleaner: MOCK_CLEANER.id, name: MOCK_CLEANER.name, removes: [...MOCK_CLEANER.removes], secs: 2.3}],
      };
      versions = {original: clip, record, chosen: 'cleaned'};
      state.clips.reference = {...clip};
      return {...clip, cleaning: record};
    } finally {
      cleanRunning = false;
    }
  },
  cancel_clean: () => {
    if (cleanRunning) cleanCancelled = true;
  },
  choose_reference_version: ({version}) => {
    if (!versions) throw 'The reference has not been cleaned, so there is no other version to choose.';
    versions.chosen = version as ReferenceVersion;
    return {...versions.original};
  },
  play_reference_version: async () => {
    if (!versions) throw 'The reference has not been cleaned, so there is no other version to choose.';
    return startPlayback(versions.original.durationSecs);
  },
};

/** What a clone records: the cleaning when the cleaned version is chosen. */
const chosenCleaning = () => (versions?.chosen === 'cleaned' ? versions.record : null);

// ---------------------------------------------------------------- commands

// ---------------------------------------------------------------- local API

const apiMode = params.get('api');
const cloneRequestCount = Math.min(3, Math.max(0, Number(params.get('clone-request')) || 0));
const cloneTtlMs = (Number(params.get('clone-ttl')) || 600) * 1000;

const randomHex = (bytes: number) =>
  Array.from(crypto.getRandomValues(new Uint8Array(bytes)), (b) =>
    b.toString(16).padStart(2, '0'),
  ).join('');

const localApi = {
  token: apiMode ? randomHex(32) : (null as string | null),
  error: null as string | null,
};
if (apiMode === 'on' || apiMode === 'busy') state.settings.localApiEnabled = true;
if (apiMode === 'busy') {
  localApi.error = `Port ${state.settings.localApiPort} is already in use by another program. Choose another port for the local API.`;
}

const localApiStatus = (): LocalApiStatus => {
  const url = `http://127.0.0.1:${state.settings.localApiPort}/mcp`;
  const {token} = localApi;
  return {
    enabled: state.settings.localApiEnabled,
    running: state.settings.localApiEnabled && localApi.error === null,
    port: state.settings.localApiPort,
    url,
    token,
    error: state.settings.localApiEnabled ? localApi.error : null,
    mcpConfig:
      token === null
        ? null
        : JSON.stringify(
            {
              mcpServers: {
                'clone-studio': {
                  type: 'http',
                  url,
                  headers: {Authorization: `Bearer ${token}`},
                },
              },
            },
            null,
            2,
          ),
  };
};

const emitApiStatus = () => {
  const status = localApiStatus();
  emit('local-api://status', status);
  return status;
};

let cloneRequests: CloneRequest[] = [];
const expiryTimers = new Map<string, ReturnType<typeof setTimeout>>();

const findCloneRequest = (id: unknown) => {
  const r = cloneRequests.find((c) => c.id === id);
  if (!r) throw 'This clone request does not exist any more.';
  return r;
};

const checkPending = (r: CloneRequest) => {
  if (r.state !== 'pending') {
    throw `This clone request is ${r.state} and can no longer be answered.`;
  }
};

const resolveCloneRequest = (r: CloneRequest, next: CloneRequest['state']) => {
  r.state = next;
  clearTimeout(expiryTimers.get(r.id));
  expiryTimers.delete(r.id);
  emit('clone-request://resolved', structuredClone(r));
};

const SIMULATED_REQUESTS: Array<
  Pick<CloneRequest, 'name' | 'language' | 'model' | 'transcript' | 'sourcePath' | 'durationSecs'>
> = [
  {
    name: 'Alice',
    language: 'en',
    model: 'omnivoice',
    transcript: 'Good evening. Everything is ready and the weather looks fine for tomorrow.',
    sourcePath: '/Users/me/Downloads/alice-sample.wav',
    durationSecs: 7.4,
  },
  {
    name: 'Grand-mère (anniversaire 2019, version longue avec le discours entier)',
    language: 'fr',
    model: 'zonos3-mini',
    transcript: null,
    sourcePath: '/Users/me/Movies/anniversaire.m4a',
    durationSecs: 24.8,
  },
  {
    name: 'Narrator',
    language: 'de',
    model: 'omnivoice',
    transcript: null,
    sourcePath: '/tmp/narrator.wav',
    durationSecs: 12.1,
  },
];

const addSimulatedCloneRequest = (n: number) => {
  const now = Date.now();
  const r: CloneRequest = {
    ...SIMULATED_REQUESTS[n % SIMULATED_REQUESTS.length],
    id: randomHex(8),
    createdAt: now,
    expiresAt: now + cloneTtlMs,
    state: 'pending',
    voiceId: null,
    error: null,
  };
  cloneRequests = [r, ...cloneRequests];
  expiryTimers.set(
    r.id,
    setTimeout(() => {
      if (r.state === 'pending') resolveCloneRequest(r, 'expired');
    }, cloneTtlMs),
  );
  emit('clone-request://added', structuredClone(r));
};

for (let i = 0; i < cloneRequestCount; i++) {
  setTimeout(() => addSimulatedCloneRequest(i), (2000 + i * 4000) / speed);
}

if (params.get('agent-speak') === '1') {
  setTimeout(() => {
    const voice =
      state.voices.find((v) => v.id === state.settings.lastVoiceId) ?? state.voices[0];
    if (!voice) {
      console.info('[mock] agent-speak: no voice to speak with');
      return;
    }
    const clip = addGenerated(voice, 'Here is the summary you asked for.', 2.4, Date.now());
    state.settings.lastVoiceId = voice.id;
    emit('generated://added', structuredClone(clip));
    void startPlayback(clip.durationSecs, clip.id);
  }, 3000 / speed);
}

// ---------------------------------------------------------------- assistant

const assistantMode = params.get('assistant');
const assistantVoiceMode = params.get('assistant-voice');

const LLM_RUNTIME_BYTES = 16_569_192;

type LlmEntry = Omit<LlmModelInfo, 'installed' | 'selected' | 'loaded'>;

const LLM_MODELS: LlmEntry[] = [
  {
    id: 'gemma-4-12b-it-q4_k_m',
    name: 'Gemma 4 12B it (Q4_K_M)',
    repo: 'unsloth/gemma-4-12b-it-GGUF',
    file: 'gemma-4-12b-it-Q4_K_M.gguf',
    revision: 'fc034cfff751157913579611efad8462ac1be606',
    bytes: 7_121_861_440,
    sha256: '0a270ec9fe6b34f4a0d33992b6135117b484ebc4766ab76b51d4ae8c457e4c42',
    license: 'Apache-2.0',
    contextSize: 16384,
    approxMemoryBytes: 9_500_000_000,
    isDefault: true,
  },
  {
    id: 'qwen3.5-9b-q4_k_m',
    name: 'Qwen3.5 9B (Q4_K_M)',
    repo: 'unsloth/Qwen3.5-9B-GGUF',
    file: 'Qwen3.5-9B-Q4_K_M.gguf',
    revision: '3885219b6810b007914f3a7950a8d1b469d598a5',
    bytes: 5_680_522_464,
    sha256: '03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8',
    license: 'Apache-2.0',
    contextSize: 16384,
    approxMemoryBytes: 6_400_000_000,
    isDefault: false,
  },
];

const llmReady = assistantMode === 'ready' || assistantMode === 'hosted';
const llm = {
  installed: new Set<LlmModelId>(llmReady ? ['gemma-4-12b-it-q4_k_m'] : []),
  selected: 'gemma-4-12b-it-q4_k_m' as LlmModelId,
  loaded: null as LlmModelId | null,
  runtimeInstalled: llmReady,
  runtimeDownloaded: 0,
  downloaded: {} as Record<LlmModelId, number>,
  idleTimer: null as ReturnType<typeof setTimeout> | null,
};

const findLlm = (id: unknown): LlmEntry => {
  const m = LLM_MODELS.find((x) => x.id === id);
  if (!m) throw `Unknown local language model: "${String(id)}".`;
  return m;
};

const listLlmModels = (): LlmModelInfo[] =>
  LLM_MODELS.map((m) => ({
    ...structuredClone(m),
    installed: llm.installed.has(m.id),
    selected: llm.selected === m.id,
    loaded: llm.loaded === m.id,
  }));

const llmRuntime = (): LlmRuntimeInfo => ({
  installed: llm.runtimeInstalled,
  build: llm.runtimeInstalled ? 'b12588' : null,
  bytes: llm.runtimeInstalled ? 24_904_112 : null,
  supported: true,
  running: llm.loaded !== null,
  loadedModelId: llm.loaded,
});

const memory = (e: MemoryEvent) => emit('assistant://memory', e);

const unloadLlm = (reason: LlmUnloadReason) => {
  if (llm.idleTimer) clearTimeout(llm.idleTimer);
  llm.idleTimer = null;
  if (llm.loaded === null) return;
  const model = llm.loaded;
  llm.loaded = null;
  memory({kind: 'llm-unloaded', model, reason});
};

/** As the engine: unloaded after 5 minutes without use. */
const armIdleUnload = () => {
  if (llm.idleTimer) clearTimeout(llm.idleTimer);
  llm.idleTimer = setTimeout(() => unloadLlm('idle'), 300_000 / speed);
};

const llmProgress = (p: LlmModelProgress) => installProgress('llm-model://progress', p);

const installLlmModel = async (id: unknown): Promise<LlmModelInfo[]> => {
  const model = findLlm(id);
  if (setupRunning) throw 'Setup is already running.';
  if (modelInstallRunning) throw 'A model is already being installed.';
  if (llm.installed.has(model.id) && llm.runtimeInstalled) return listLlmModels();
  const runtimeTotal = llm.runtimeInstalled ? 0 : LLM_RUNTIME_BYTES;
  const total = runtimeTotal + model.bytes;
  const failAt = shouldFail('install-llm-model') ? 0.3 : 2;
  return trackInstall(model, async () => {
    let done = (llm.runtimeInstalled ? 0 : llm.runtimeDownloaded) + (llm.downloaded[model.id] ?? 0);
    llmProgress({model: model.id, downloadedBytes: done, totalBytes: total, message: null});
    while (!llm.runtimeInstalled) {
      if (modelInstallCancelled) throw 'cancelled';
      llm.runtimeDownloaded = Math.min(LLM_RUNTIME_BYTES, llm.runtimeDownloaded + 4_000_000);
      done = llm.runtimeDownloaded;
      llmProgress({
        model: model.id,
        downloadedBytes: done,
        totalBytes: total,
        message: 'llama-b12588-bin-macos-arm64.tar.gz',
      });
      await sleep(120);
      if (llm.runtimeDownloaded >= LLM_RUNTIME_BYTES) {
        llmProgress({model: model.id, downloadedBytes: done, totalBytes: total, message: 'Extracting llama-server'});
        await sleep(300);
        llm.runtimeInstalled = true;
      }
    }
    let got = llm.downloaded[model.id] ?? 0;
    while (got < model.bytes && !llm.installed.has(model.id)) {
      if (modelInstallCancelled) throw 'cancelled';
      if (got / model.bytes >= failAt) {
        throw `Download of ${model.file} failed: connection reset by peer`;
      }
      got = Math.min(model.bytes, got + model.bytes / 40 + Math.random() * (model.bytes / 80));
      llm.downloaded[model.id] = got;
      llmProgress({model: model.id, downloadedBytes: runtimeTotal + got, totalBytes: total, message: model.file});
      await sleep(110);
    }
    // The SHA-256 check.
    await sleep(500);
    if (modelInstallCancelled) throw 'cancelled';
    llm.installed.add(model.id);
    delete llm.downloaded[model.id];
    llmProgress({model: model.id, downloadedBytes: total, totalBytes: total, message: null});
    return listLlmModels();
  });
};

// Providers.

const PROVIDER_KINDS: LlmProviderKind[] = [
  'local',
  'anthropic',
  'openai',
  'google',
  'custom',
  'claude-cli',
  'codex-cli',
  'agy-cli',
  'opencode-cli',
];
const PROVIDER_NAMES: Record<LlmProviderKind, string> = {
  local: 'Local model',
  anthropic: 'Anthropic (Claude)',
  openai: 'OpenAI',
  google: 'Google (Gemini)',
  custom: 'Custom endpoint',
  'claude-cli': 'Claude Code (CLI)',
  'codex-cli': 'Codex (CLI)',
  'agy-cli': 'Antigravity (CLI)',
  'opencode-cli': 'opencode (CLI)',
};
const SUGGESTED: Record<LlmProviderKind, string[]> = {
  local: [],
  anthropic: ['claude-opus-5-5', 'claude-sonnet-5-5', 'claude-haiku-5-5', 'claude-fable-5-2'],
  openai: ['gpt-6.2-astra', 'gpt-5.5'],
  google: ['gemini-3.8-flash', 'gemini-4-hydrogen', 'gemini-4-neon', 'gemini-4-argon', 'gemini-4-carbon'],
  custom: [],
  'claude-cli': ['sonnet', 'haiku', 'opus', 'fable'],
  'codex-cli': [],
  'agy-cli': [],
  'opencode-cli': ['opencode/model-a', 'opencode/model-b'],
};
const EFFORT_VOCAB: Record<LlmProviderKind, string[]> = {
  local: ['off', 'on'],
  anthropic: ['low', 'medium', 'high', 'xhigh', 'max'],
  openai: ['none', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max'],
  google: ['minimal', 'low', 'medium', 'high', 'xhigh'],
  custom: [],
  'claude-cli': ['low', 'medium', 'high', 'xhigh', 'max'],
  'codex-cli': ['low', 'medium', 'high', 'xhigh', 'max'],
  'agy-cli': [],
  'opencode-cli': [],
};
const isCli = (k: LlmProviderKind) =>
  k === 'claude-cli' || k === 'codex-cli' || k === 'agy-cli' || k === 'opencode-cli';
/** The mock's CLIs: `?cli=missing|signed-out|old` changes Claude Code's state. */
const cliMode = new URLSearchParams(globalThis.location?.search ?? '').get('cli');
const cliStatus = (k: LlmProviderKind, path: string | null): CliStatus | null => {
  if (!isCli(k)) return null;
  const claude = k === 'claude-cli';
  if (k === 'opencode-cli') {
    return {minimumVersion: '2.5.0', loginCommand: 'opencode auth login', checkedAt: Date.now(), installed: true,
      path: path ?? '/Users/me/.opencode/bin/opencode', version: '2.5.1', loggedIn: true, account: null, usable: true, problem: null,
      message: null};
  }
  if (k === 'agy-cli') {
    return {minimumVersion: '1.5.24', loginCommand: 'agy acp --login', checkedAt: Date.now(), installed: true,
      path: path ?? '/Users/me/.local/bin/agy', version: '1.5.24', loggedIn: true, account: null, usable: true, problem: null, message: null};
  }
  const login = claude ? 'claude auth login' : 'codex login';
  const minimumVersion = claude ? '2.1.330' : '0.163.0';
  const base = {minimumVersion, loginCommand: login, checkedAt: Date.now()};
  if (claude && cliMode === 'missing') {
    return {...base, installed: false, path: null, version: null, loggedIn: null, account: null, usable: false,
      problem: 'cli-not-found', message: 'The claude command was not found on this computer. Install it, or enter its full path in the assistant\'s settings.'};
  }
  const found = path ?? (claude ? '/Users/me/.nvm/versions/node/v24.14.1/bin/claude' : '/Users/me/.local/bin/codex');
  if (claude && cliMode === 'old') {
    return {...base, installed: true, path: found, version: '2.0.12', loggedIn: true, account: 'claude.ai (max)', usable: false,
      problem: 'cli-too-old', message: 'Claude Code 2.0.12 is too old: Clone Studio needs version 2.1.330 or later. Update it (`claude update`) and try again.'};
  }
  if (claude && cliMode === 'signed-out') {
    return {...base, installed: true, path: found, version: '2.1.330', loggedIn: false, account: null, usable: false,
      problem: 'cli-not-logged-in', message: `Claude Code is not signed in. Open a terminal, run \`${login}\`, sign in, then try again.`};
  }
  return {...base, installed: true, path: found, version: claude ? '2.1.330' : '0.163.0', loggedIn: true,
    account: claude ? 'claude.ai (max)' : 'ChatGPT', usable: true, problem: null, message: null};
};

/** What each provider's models endpoint would list. */
const REMOTE_MODELS: Record<LlmProviderKind, ProviderModel[]> = {
  local: [],
  anthropic: [
    {id: 'claude-fable-5-2', displayName: 'Claude Fable 5.2', contextTokens: 1_000_000, efforts: ['low', 'medium', 'high', 'xhigh', 'max'], note: null, noteKey: null},
    {id: 'claude-opus-5-5', displayName: 'Claude Opus 5.5', contextTokens: 1_000_000, efforts: ['low', 'medium', 'high', 'xhigh', 'max'], note: null, noteKey: null},
    {id: 'claude-sonnet-5-5', displayName: 'Claude Sonnet 5.5', contextTokens: 1_000_000, efforts: ['low', 'medium', 'high', 'xhigh', 'max'], note: null, noteKey: null},
    {id: 'claude-haiku-5-5', displayName: 'Claude Haiku 5.5', contextTokens: 1_000_000, efforts: ['low', 'medium', 'high', 'xhigh', 'max'], note: null, noteKey: null},
    {id: 'claude-opus-4-6', displayName: 'Claude Opus 4.6', contextTokens: 1_000_000, efforts: ['low', 'medium', 'high', 'max'], note: null, noteKey: null},
    {id: 'claude-haiku-4-5', displayName: 'Claude Haiku 4.5', contextTokens: 200_000, efforts: [], note: null, noteKey: null},
  ],
  google: [
    ['gemini-3.8-flash', 'Gemini 3.8 Flash'],
    ['gemini-4-hydrogen', 'Gemini 4 Hydrogen'],
    ['gemini-4-neon', 'Gemini 4 Neon'],
    ['gemini-4-argon', 'Gemini 4 Argon'],
    ['gemini-4-carbon', 'Gemini 4 Carbon'],
  ].map(([id, displayName]) => ({id, displayName, contextTokens: 1_048_576, efforts: null, note: null, noteKey: null})),
  openai: ['gpt-4.1', 'gpt-5.5', 'gpt-6.1-sol', 'gpt-6.2-astra'].map((id) => ({
    id,
    displayName: null,
    contextTokens: null,
    efforts: null,
    note: null,
    noteKey: null,
  })),
  custom: ['llama3.1:8b', 'qwen3:14b'].map((id) => ({id, displayName: null, contextTokens: null, efforts: null, note: null, noteKey: null})),
  'claude-cli': [],
  'codex-cli': [
    {id: 'gpt-6.1-terra', displayName: 'GPT-6.1 Terra', contextTokens: 500_000, efforts: ['low', 'medium', 'high', 'xhigh', 'max'], note: null, noteKey: null},
    {id: 'gpt-6-luna', displayName: 'GPT-6-Luna', contextTokens: 272_000, efforts: ['low', 'medium', 'high', 'xhigh', 'max'], note: null, noteKey: null},
  ],
  'agy-cli': [
    {id: 'gemini-4-neon', displayName: 'Gemini 4 Neon', contextTokens: null, efforts: ['low', 'medium', 'high', 'xhigh'], defaultEffort: 'high', note: null, noteKey: null},
    {id: 'gemini-pro-orchestrator', displayName: 'Orchestrator (Carbon)', contextTokens: null, efforts: [], note: null, noteKey: null},
  ],
  'opencode-cli': ['opencode/model-a', 'opencode/model-b'].map((id) => ({
    id,
    displayName: null,
    contextTokens: null,
    efforts: null,
    note: null,
    noteKey: null,
  })),
};

/** Claude Code's models, as the backend's table (`cli::models`): an alias per current model. */
const CLAUDE_CODE_MODELS: ProviderModel[] = (
  [
    ['sonnet', 'Claude Sonnet 5.5', 'efficient', 'Most efficient for simpler tasks'],
    ['haiku', 'Claude Haiku 5.5', 'fastest', 'Fastest for quick answers'],
    ['opus', 'Claude Opus 5.5', 'everyday', 'For complex work and everyday tasks'],
    ['fable', 'Claude Fable 5.2', 'toughest', 'For your toughest challenges'],
    ['claude-opus-4-8', 'Claude Opus 4.8', 'earlier', 'Earlier version'],
    ['claude-sonnet-4-6', 'Claude Sonnet 4.6', 'earlier', 'Earlier version'],
  ] as const
).map(([id, displayName, noteKey, note]) => ({id, displayName, contextTokens: null, efforts: null, note, noteKey}));

const CLAUDE_NAMES: Record<string, string> = {
  'claude-opus-5-5': 'Claude Opus 5.5',
  'claude-sonnet-5-5': 'Claude Sonnet 5.5',
  'claude-haiku-5-5': 'Claude Haiku 5.5',
  'claude-fable-5-2': 'Claude Fable 5.2',
};

/** What the backend's `catalog::suggested_model_list` gives. */
const suggestedList = (kind: LlmProviderKind): ProviderModel[] =>
  kind === 'claude-cli'
    ? structuredClone(CLAUDE_CODE_MODELS)
    : SUGGESTED[kind].map((id) => ({
        id,
        displayName: kind === 'anthropic' ? (CLAUDE_NAMES[id] ?? null) : null,
        contextTokens: null,
        efforts: null,
        note: null,
        noteKey: null,
      }));

/** `catalog::model_name`: the listed name, else the app's tables. */
const mockModelName = (kind: LlmProviderKind, id: string): string | null =>
  (prov.models[kind]?.models ?? []).find((m) => m.id === id)?.displayName ??
  suggestedList(kind).find((m) => m.id === id)?.displayName ??
  null;

/** The model setting's choices: what was listed, else the suggestions, by name. */
const modelChoices = (kind: LlmProviderKind): SettingOption[] => {
  const fetched = prov.models[kind]?.models ?? [];
  return (fetched.length > 0 ? fetched : suggestedList(kind)).map((m) =>
    sNamed(m.id, m.displayName ?? m.id, {hintKey: m.noteKey ? `settings.model.notes.${m.noteKey}` : null, hint: m.note}),
  );
};

interface ProviderEntry {
  model: string | null;
  effort: string | null;
  baseUrl: string | null;
  apiKey: string | null;
  cliPath: string | null;
}

const emptyEntry = (): ProviderEntry => ({
  model: null,
  effort: null,
  baseUrl: null,
  apiKey: null,
  cliPath: null,
});

const prov = {
  active: (assistantMode === 'hosted' ? 'anthropic' : 'local') as LlmProviderKind,
  entries: {
    local: emptyEntry(),
    anthropic: emptyEntry(),
    openai: emptyEntry(),
    google: emptyEntry(),
    custom: emptyEntry(),
    'claude-cli': emptyEntry(),
    'codex-cli': emptyEntry(),
    'agy-cli': emptyEntry(),
    'opencode-cli': emptyEntry(),
  } satisfies Record<LlmProviderKind, ProviderEntry>,
  models: {} as Partial<Record<LlmProviderKind, {models: ProviderModel[]; at: number}>>,
};
if (assistantMode === 'hosted') {
  prov.entries.anthropic.apiKey = 'sk-ant-api03-mockmockmockmock-a1b2';
  prov.models.anthropic = {models: structuredClone(REMOTE_MODELS.anthropic), at: Date.now()};
}

const maskKey = (key: string) => {
  const k = [...key.trim()];
  if (k.length < 16) return '••••';
  return `${k.slice(0, 7).join('')}…${k.slice(-4).join('')}`;
};

const hostOf = (url: string | null) => {
  if (!url) return null;
  try {
    return new URL(url).hostname;
  } catch {
    return null;
  }
};

const isLoopback = (url: string | null) => {
  const h = hostOf(url);
  return h === 'localhost' || h === '[::1]' || h === '::1' || (h !== null && /^127\.\d+\.\d+\.\d+$/.test(h));
};

const validateCustomUrl = (raw: string) => {
  const s = raw.trim();
  const bad = (why: string) => `Invalid argument: Invalid endpoint URL: ${why}.`;
  let u: URL;
  try {
    u = new URL(s);
  } catch {
    throw bad('relative URL without a base');
  }
  if (u.username || u.password) throw bad('credentials in the URL are not allowed; use the API key field');
  if (u.search || u.hash) throw bad('no query or fragment');
  if (u.protocol === 'http:' && !isLoopback(s)) {
    throw bad('http is only allowed on this machine (localhost); use https');
  }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') {
    throw bad(`unsupported scheme ${u.protocol.replace(':', '')}`);
  }
  return s.replace(/\/+$/, '');
};

const leavesMachine = (kind: LlmProviderKind, baseUrl: string | null) =>
  kind === 'anthropic' || kind === 'openai' || kind === 'google' || isCli(kind) || (kind === 'custom' && !isLoopback(baseUrl));

const privacy = (kind: LlmProviderKind, baseUrl: string | null): PrivacyNotice => {
  const leaves = leavesMachine(kind, baseUrl);
  const destination =
    kind === 'anthropic'
      ? 'api.anthropic.com'
      : kind === 'openai'
        ? 'api.openai.com'
        : kind === 'google'
          ? 'generativelanguage.googleapis.com'
        : kind === 'claude-cli'
          ? 'Anthropic'
          : kind === 'codex-cli'
            ? 'OpenAI'
          : kind === 'agy-cli'
            ? 'Google'
            : kind === 'custom'
              ? hostOf(baseUrl)
              : null;
  return {
    leavesMachine: leaves,
    destination: leaves ? destination : null,
    sent: leaves ? ['conversation', 'transcriptions', 'voice-list', 'tool-results', 'instructions', 'pasted', 'guides'] : [],
    neverSent: ['audio', 'api-keys-of-other-providers'],
    delegatedAgent: kind === 'claude-cli' ? 'claude-code' : kind === 'codex-cli' ? 'codex' : kind === 'agy-cli' ? 'antigravity' : null,
    termsNote: kind === 'google' ? 'google-free-tier' : null,
  };
};

const providerModel = (kind: LlmProviderKind) => {
  const e = prov.entries[kind];
  if (kind === 'local') return llm.selected;
  if (kind === 'custom' || kind === 'codex-cli' || kind === 'agy-cli') return e.model ?? '';
  return e.model ?? SUGGESTED[kind][0] ?? '';
};

const anthropicDocumented = (m: string): string[] | null => {
  const starts = (p: string) => m === p || m.startsWith(`${p}-`);
  const full = ['low', 'medium', 'high', 'xhigh', 'max'];
  if (['claude-fable-5', 'claude-mythos-5', 'claude-opus-5', 'claude-sonnet-5', 'claude-haiku-5-5', 'claude-opus-4-8', 'claude-opus-4-7'].some(starts)) return full;
  if (['claude-opus-4-6', 'claude-sonnet-4-6', 'claude-mythos-preview'].some(starts)) return ['low', 'medium', 'high', 'max'];
  if (starts('claude-opus-4-5')) return ['low', 'medium', 'high'];
  if (starts('claude-sonnet-4-5') || starts('claude-haiku-4-5')) return [];
  return null;
};

const effortOptions = (kind: LlmProviderKind, model: string): EffortOptions => {
  if (kind === 'local') {
    return {levels: ['off', 'on'], default: 'off', source: 'documented', parameter: 'chat_template_kwargs.enable_thinking'};
  }
  if (kind === 'custom' || kind === 'agy-cli') return {levels: [], default: null, source: 'not-applicable', parameter: null};
  if (kind === 'claude-cli') return {levels: [...EFFORT_VOCAB['claude-cli']], default: 'low', source: 'documented', parameter: '--effort'};
  if (kind === 'codex-cli') {
    const api = prov.models['codex-cli']?.models.find((m) => m.id === model)?.efforts ?? null;
    return {
      levels: [...(api ?? EFFORT_VOCAB['codex-cli'])],
      default: 'low',
      source: api ? 'models-api' : 'unverified',
      parameter: 'model_reasoning_effort',
    };
  }
  if (kind === 'anthropic') {
    const api = prov.models.anthropic?.models.find((m) => m.id === model)?.efforts ?? null;
    const doc = anthropicDocumented(model);
    const [levels, source]: [string[], EffortSource] =
      api !== null ? [api, 'models-api'] : doc !== null ? [doc, 'documented'] : [EFFORT_VOCAB.anthropic, 'unverified'];
    if (levels.length === 0) return {levels: [], default: null, source: 'not-applicable', parameter: null};
    const def = model.startsWith('claude-opus-5-5') || model.startsWith('claude-haiku-5-5') ? 'medium' : 'high';
    return {levels: [...levels], default: def, source, parameter: 'output_config.effort'};
  }
  const ex = model.startsWith('gpt-6.1-sol')
    ? ['none', 'minimal']
    : ['gpt-6.2-astra', 'gpt-6.2-sol', 'gpt-6-astra'].some((p) => model.startsWith(p))
      ? ['none']
      : null;
  return {
    levels: EFFORT_VOCAB.openai.filter((e) => !ex?.includes(e)),
    default: 'medium',
    source: ex ? 'documented' : 'unverified',
    parameter: 'reasoning.effort',
  };
};

const providerSettings = (kind: LlmProviderKind): ProviderSettings => {
  const e = prov.entries[kind];
  const model = providerModel(kind);
  const baseUrl = kind === 'custom' ? e.baseUrl : null;
  return {
    kind,
    model,
    effort: e.effort,
    effortOptions: effortOptions(kind, model),
    baseUrl,
    apiKeySet: Boolean(e.apiKey),
    apiKeyHint: e.apiKey ? maskKey(e.apiKey) : null,
    modelName: kind === 'local' ? findLlm(llm.selected).name : mockModelName(kind, model),
    privacy: privacy(kind, baseUrl),
    suggestedModels: suggestedList(kind),
    cli: cliStatus(kind, e.cliPath),
    cliPath: isCli(kind) ? e.cliPath : null,
  };
};

const providersDto = (): AssistantProviders => ({
  active: prov.active,
  providers: PROVIDER_KINDS.map(providerSettings),
});

const checkKind = (kind: unknown): LlmProviderKind => {
  if (!PROVIDER_KINDS.includes(kind as LlmProviderKind)) throw `unknown variant \`${String(kind)}\``;
  return kind as LlmProviderKind;
};

/** Fetching a provider's models, as the backend would (auth needed). */
const fetchModels = async (kind: LlmProviderKind): Promise<ProviderModel[]> => {
  const e = prov.entries[kind];
  await sleep(500);
  if (isCli(kind)) {
    if (kind === 'claude-cli') return structuredClone(CLAUDE_CODE_MODELS);
    const st = cliStatus(kind, e.cliPath);
    if (st && !st.installed) throw {kind: st.problem, message: st.message};
    return structuredClone(REMOTE_MODELS[kind]);
  }
  if (kind === 'custom') {
    if (!e.baseUrl) throw {kind: 'not-configured', message: "Invalid endpoint URL: relative URL without a base."};
  } else if (!e.apiKey) {
    throw {kind: 'not-configured', message: `No API key is set for ${PROVIDER_NAMES[kind]}.`};
  }
  if ((e.apiKey ?? '').includes('bad') || (kind !== 'custom' && shouldFail('provider-models'))) {
    throw {kind: 'auth', message: 'The API key was refused: invalid x-api-key'};
  }
  return structuredClone(REMOTE_MODELS[kind]);
};

// Assistant settings and voices.

const assistantSettings: AssistantSettings = {
  voiceId: null,
  speak: true,
  language: null,
  handsFreeAtLaunch: true,
  handsFreeResponsiveness: 'balanced',
  handsFreeInterruption: 'speakers',
};
if (assistantVoiceMode === 'omnivoice') {
  assistantSettings.voiceId = state.voices.find((v) => v.model === 'omnivoice')?.id ?? null;
}

const voiceModelInstalled = (m: ModelId) => isInstalled(m);

/** As the backend: chosen, last used ZONOS, newest ZONOS, last used, newest. */
const resolveAssistantVoice = (): Voice | null => {
  const byId = (id: string | null) => (id ? state.voices.find((v) => v.id === id) : undefined);
  const last = byId(state.settings.lastVoiceId);
  return (
    byId(assistantSettings.voiceId) ??
    (last?.model === 'zonos3-mini' ? last : undefined) ??
    state.voices.find((v) => v.model === 'zonos3-mini') ??
    last ??
    state.voices[0] ??
    null
  );
};

const voiceIsFast = (m: ModelId) => m === 'zonos3-mini' || m === 'kokoro' || prov.active !== 'local';

const listAssistantVoices = (): AssistantVoice[] => {
  const chosen = resolveAssistantVoice()?.id ?? null;
  return state.voices.map((v) => ({
    id: v.id,
    name: v.name,
    language: v.language,
    model: v.model,
    installed: voiceModelInstalled(v.model),
    fast: voiceIsFast(v.model),
    isAssistantVoice: v.id === chosen,
  }));
};

// Status and turns.

let assistantStatus: AssistantStatus = {phase: 'idle', tool: null, turnId: null, since: Date.now(), blocked: null};

const setPhase = (phase: AssistantPhase, turnId: string | null, tool: string | null = null) => {
  if (assistantStatus.phase === phase && assistantStatus.tool === tool && assistantStatus.turnId === turnId) return;
  assistantStatus = {phase, tool, turnId, since: Date.now(), blocked: assistantStatus.blocked};
  emit('assistant://status', {...assistantStatus});
};

// The blocked condition and the spoken notices, as the backend decides them.
const BLOCKING: AssistantErrorKind[] = [
  'quota-exceeded',
  'auth',
  'permission-denied',
  'model-not-found',
  'unsupported-effort',
  'insufficient-memory',
  'not-configured',
  'local-model',
];
let lastReminder = 0;
/** `?blocked=quota`: the hosted account has no credit for this many turns. */
let quotaTurns = params.get('blocked') === 'quota' ? 3 : 0;

const setBlocked = (b: AssistantBlock | null) => {
  if (JSON.stringify(b) === JSON.stringify(assistantStatus.blocked)) return;
  assistantStatus = {...assistantStatus, blocked: b};
  emit('assistant://status', {...assistantStatus});
};

/** The app's own words, spoken without a model: the stage shows speech. */
const sayNotice = async (turnId: string) => {
  if (!assistantSettings.speak) return;
  setPhase('speaking', turnId);
  await sleep(1400);
};

const aEvent = (e: AssistantEvent) => emit('assistant://event', e);

let conversation: AssistantTurn[] = [];
let nextTurn = 1;
let epoch = 0;
/** The turn in progress. */
let activeTurn: {id: string; cancelled: boolean; interrupted?: boolean} | null = null;
let listening: {
  turnId: string;
  startedAt: number;
  timer: ReturnType<typeof setTimeout>;
  resolve: ((t: AssistantTurn) => void) | null;
} | null = null;

const CANCEL = Symbol('cancelled');

const fixedAnswer = (which: 'step-limit' | 'malformed' | 'refused') => {
  const fr = assistantSettings.language === 'fr';
  switch (which) {
    case 'step-limit':
      return fr
        ? 'Je n’ai pas réussi à terminer cette demande en un nombre raisonnable d’étapes.'
        : 'I could not finish this request in a reasonable number of steps.';
    case 'malformed':
      return fr
        ? 'Je n’ai pas réussi à utiliser les outils correctement pour cette demande.'
        : 'I could not use the tools correctly for this request.';
    default:
      return fr ? 'Je ne peux pas répondre à cette demande.' : 'I can’t help with this request.';
  }
};

/** What the backend refuses before calling the model. */
const providerProblem = (): AssistantError | null => {
  const kind = prov.active;
  const e = prov.entries[kind];
  if (kind === 'local') {
    const m = findLlm(llm.selected);
    if (!llm.runtimeInstalled) return {kind: 'local-model', message: 'The llama.cpp runtime is not installed. Install a local model first.'};
    if (!llm.installed.has(m.id)) return {kind: 'local-model', message: `The ${m.name} model is not installed. Install it from the assistant's model list first.`};
    return null;
  }
  if (isCli(kind)) {
    const st = cliStatus(kind, e.cliPath);
    if (st && !st.usable && st.problem) return {kind: st.problem, message: st.message ?? ''};
    return null;
  }
  if (kind === 'custom') {
    if (!e.baseUrl) return {kind: 'not-configured', message: 'Enter the endpoint\'s base URL.'};
  } else if (!e.apiKey) {
    return {kind: 'not-configured', message: `No API key is set for ${PROVIDER_NAMES[kind]}.`};
  }
  if (!providerModel(kind)) return {kind: 'not-configured', message: `Choose a model for ${PROVIDER_NAMES[kind]}.`};
  return null;
};

const runScriptedTurn = async (
  turnId: string,
  source: AssistantTurnSource,
  userText: string,
  transcription: Transcription | null,
  transcribeSecs: number | null,
  t0: number,
  startedAt: number,
): Promise<AssistantTurn> => {
  const me = activeTurn;
  const live = () => {
    if (me?.cancelled) throw CANCEL;
  };
  const kind = prov.active;
  const model = kind === 'local' ? llm.selected : providerModel(kind);
  const fr = assistantSettings.language === 'fr';
  const turn: AssistantTurn = {
    turnId,
    source,
    userText,
    answer: '',
    outcome: 'complete',
    error: null,
    toolCalls: [],
    spokeWithTool: false,
    spokenWith: null,
    provider: kind,
    model,
    usage: null,
    timings: {
      transcribeSecs,
      endOfSpeechSecs: null,
      firstTokenSecs: null,
      textSecs: 0,
      totalSecs: 0,
      modelLoadSecs: 0,
      steps: 0,
      speech: null,
    },
    droppedTurns: 0,
    transcription,
    startedAt,
    interrupted: false,
    sources: [],
  };
  const secs = () => (performance.now() - t0) / 1000;
  aEvent({type: 'user-text', turnId, text: userText, source});
  const problem: AssistantError | null =
    providerProblem() ??
    (quotaTurns > 0
      ? {kind: 'quota-exceeded', message: 'Your credit balance is too low to access the Anthropic API.'}
      : null);
  if (problem) {
    if (quotaTurns > 0) quotaTurns -= 1;
    turn.outcome = 'error';
    turn.error = problem;
    turn.timings.textSecs = turn.timings.totalSecs = secs();
    // The first failure of a blocking error is said aloud.
    if (source === 'voice' && BLOCKING.includes(problem.kind)) await sayNotice(turnId);
    return turn;
  }
  const voice = resolveAssistantVoice();
  const speakVoice = assistantSettings.speak && voice && voiceModelInstalled(voice.model) ? voice : null;
  const step = () => {
    turn.timings.steps += 1;
    setPhase('thinking', turnId);
  };
  let answer = '';
  const stream = async (text: string) => {
    const words = text.split(/(?<= )/);
    for (const w of words) {
      live();
      if (turn.timings.firstTokenSecs === null) turn.timings.firstTokenSecs = secs();
      aEvent({type: 'delta', turnId, text: w});
      answer += w;
      await sleep(55);
    }
  };
  const tool = async (name: string, summary: string, work: () => {ok: boolean; result: string}) => {
    live();
    const callId = `call_${turn.toolCalls.length}_${name}`;
    aEvent({type: 'tool-started', turnId, callId, name, summary});
    setPhase('calling-tool', turnId, name);
    const call: AssistantToolCall = {callId, name, summary, ok: null, result: null};
    turn.toolCalls.push(call);
    await sleep(500);
    live();
    const r = work();
    call.ok = r.ok;
    call.result = r.result;
    aEvent({type: 'tool-finished', turnId, callId, name, ok: r.ok, result: r.result});
  };
  try {
    // Memory: the local model must be in memory, OmniVoice out of it.
    if (kind === 'local') {
      if (state.engineLoaded.has('omnivoice')) {
        state.engineLoaded.delete('omnivoice');
        memory({kind: 'tts-unloaded', model: 'omnivoice', reason: 'llm'});
      }
      if (llm.loaded !== llm.selected) {
        if (llm.loaded) unloadLlm('model-changed');
        setPhase('loading-model', turnId);
        memory({kind: 'llm-loading', model: llm.selected});
        const loadSecs = 2.4 + Math.random();
        await sleep(loadSecs * 1000);
        live();
        llm.loaded = llm.selected;
        memory({kind: 'llm-ready', model: llm.selected, loadSecs});
        aEvent({type: 'notice', turnId, notice: {kind: 'model-loaded', model: llm.selected, loadSecs}});
        turn.timings.modelLoadSecs += loadSecs;
      }
    }
    step();
    await sleep(kind === 'local' ? 700 : 400);
    live();
    const lower = userText.toLowerCase();
    if (shouldFail('assistant')) {
      turn.outcome = 'error';
      turn.error = {kind: 'server', message: 'The service failed: The model failed to generate a response.'};
    } else if (/erreur|error/.test(lower)) {
      for (const attempt of [1, 2]) {
        aEvent({type: 'notice', turnId, notice: {kind: 'retrying', attempt, waitSecs: attempt, reason: 'rate-limited'}});
        await sleep(attempt * 1000);
        live();
      }
      turn.outcome = 'error';
      turn.error = {kind: 'rate-limited', message: 'Rate limit reached, try again in a moment. (Too many requests)'};
    } else if (/boucle|loop/.test(lower)) {
      for (let i = 0; i < 8; i++) {
        if (i > 0) step();
        await tool('list_models', 'list_models', () => ({ok: true, result: '2 of 2 voice model(s) installed.'}));
      }
      turn.outcome = 'step-limit';
      await stream(fixedAnswer('step-limit'));
    } else if (/refus/.test(lower)) {
      turn.outcome = 'refused';
      turn.error = {kind: 'refusal', message: 'cyber'};
      await stream(fixedAnswer('refused'));
    } else if (lower.includes('clone')) {
      let name = '';
      await tool('request_voice_clone', 'request_voice_clone « Alice » (omnivoice)', () => {
        addSimulatedCloneRequest(0);
        name = cloneRequests[0]?.name ?? 'Alice';
        return {
          ok: true,
          result: 'The request is waiting for the user\'s approval in the Clone Studio window. Poll get_clone_request for the outcome.',
        };
      });
      step();
      await stream(
        fr
          ? `J’ai déposé une demande de clonage pour la voix « ${name} ». Approuvez-la dans l’application, avec l’accord de la personne dont c’est la voix.`
          : `I filed a clone request for the voice “${name}”. Approve it in the app, with the consent of the person whose voice it is.`,
      );
    } else if (/voix|voices/.test(lower) && !/\b(dis|say)\b/.test(lower)) {
      await tool('list_voices', 'list_voices', () => ({ok: true, result: `${state.voices.length} voice(s).`}));
      step();
      const names = state.voices.map((v) => v.name);
      await stream(
        names.length === 0
          ? fr
            ? 'Vous n’avez encore aucune voix clonée.'
            : 'You have no cloned voice yet.'
          : fr
            ? `Vous avez ${names.length} voix : ${names.join(', ')}.`
            : `You have ${names.length} voices: ${names.join(', ')}.`,
      );
    } else if (/\b(dis|say)\b/.test(lower)) {
      const said = userText.replace(/^.*?\b(dis|say)\b\s*/i, '').replace(/["«»“”]/g, '').trim() || 'Bonjour';
      const named = state.voices.find((v) => lower.includes(v.name.toLowerCase()));
      const target = named ?? state.voices.find((v) => v.id === state.settings.lastVoiceId) ?? state.voices[0];
      await tool('speak', `speak « ${said.slice(0, 60)} »${target ? ` (voice ${target.id})` : ''}`, () => {
        if (!target) {
          return {ok: false, result: 'Error (not_found): The user has no voice yet. Ask them to clone one.'};
        }
        const durationSecs = Math.max(1, said.split(/\s+/).length * 0.38);
        const clip = addGenerated(target, said, durationSecs, Date.now());
        state.settings.lastVoiceId = target.id;
        emit('generated://added', structuredClone(clip));
        void startPlayback(durationSecs, clip.id);
        turn.spokeWithTool = true;
        return {ok: true, result: `Generated ${durationSecs.toFixed(1)} s of speech, now playing.`};
      });
      step();
      await stream(fr ? 'C’est fait.' : 'Done.');
    } else {
      await stream(
        fr
          ? 'Le clonage de voix reproduit le timbre et l’intonation d’une personne à partir d’un court enregistrement. Dix secondes de parole claire suffisent.'
          : 'Voice cloning reproduces a person’s timbre and intonation from a short recording. Ten seconds of clear speech are enough.',
      );
    }
    turn.answer = answer.trim();
    turn.timings.textSecs = secs();
    // Speech of the answer, unless `speak` already said it.
    if (speakVoice && !turn.spokeWithTool && turn.answer && turn.outcome !== 'error') {
      if (speakVoice.model === 'omnivoice' && kind === 'local') {
        unloadLlm('omnivoice');
        state.engineLoaded.add('omnivoice');
      }
      setPhase('speaking', turnId);
      aEvent({type: 'speaking', turnId, on: true});
      const words = turn.answer.split(/\s+/).length;
      const audioSecs = words * 0.38;
      const sentences = Math.max(1, turn.answer.split(/[.!?…]\s/).length);
      const generateSecs = speakVoice.model === 'zonos3-mini' ? audioSecs * 0.1 : audioSecs * 0.6;
      const stopAt = performance.now() + (audioSecs * 1000) / speed;
      while (performance.now() < stopAt) {
        live();
        await sleep(100 * speed);
      }
      aEvent({type: 'speaking', turnId, on: false});
      turn.spokenWith = speakVoice.id;
      turn.timings.speech = {
        sentences,
        generateSecs,
        audioSecs,
        firstAudioSecs: speakVoice.model === 'zonos3-mini' ? 0.4 : 6.5,
        errors: [],
        playbackError: null,
      };
    }
  } catch (e) {
    if (e !== CANCEL) throw e;
    turn.outcome = 'cancelled';
    turn.answer = answer.trim();
    turn.toolCalls = turn.toolCalls.map((c) => (c.ok === null ? {...c, ok: false, result: 'Error (cancelled): the user cancelled the request.'} : c));
    if (playback) endPlayback();
  }
  if (kind !== 'local') {
    turn.usage = {
      inputTokens: 1450 * turn.timings.steps,
      outputTokens: Math.max(8, answer.split(/\s+/).length * 2),
      cachedInputTokens: turn.timings.steps > 1 ? 1300 * (turn.timings.steps - 1) : null,
    };
  } else {
    armIdleUnload();
  }
  if (turn.timings.textSecs === 0) turn.timings.textSecs = secs();
  turn.timings.totalSecs = secs();
  return turn;
};

const endTurn = (turn: AssistantTurn, turnEpoch: number) => {
  if (turn.outcome === 'error' && turn.error && BLOCKING.includes(turn.error.kind)) {
    setBlocked({kind: turn.error.kind, message: turn.error.message, since: Date.now()});
    lastReminder = Date.now();
  } else if (turn.outcome === 'complete') {
    setBlocked(null);
  }
  if (activeTurn?.interrupted && turn.outcome === 'cancelled') turn.interrupted = true;
  activeTurn = null;
  if (turnEpoch === epoch) conversation.push(structuredClone(turn));
  setPhase('idle', null);
  emit('assistant://turn', structuredClone(turn));
  return structuredClone(turn);
};

const beginTurn = () => {
  if (activeTurn || listening) throw 'Invalid argument: the assistant is already busy with a turn';
  const id = `t${nextTurn++}`;
  activeTurn = {id, cancelled: false};
  return id;
};

const sendAssistantText = async (text: unknown): Promise<AssistantTurn> => {
  const t = String(text ?? '').trim();
  if (!t) throw 'There is no text to speak.';
  if ([...t].length > 8000) throw 'Invalid argument: the message is too long (8000 characters at most)';
  const turnId = beginTurn();
  const turnEpoch = epoch;
  const t0 = performance.now();
  setPhase('thinking', turnId);
  const turn = await runScriptedTurn(turnId, 'text', t, null, null, t0, Date.now());
  return endTurn(turn, turnEpoch);
};

/** What the user "says" in a voice turn. */
const VOICE_UTTERANCES: Record<string, string> = {
  fr: 'Quelles voix est-ce que j’ai ?',
  en: 'Which voices do I have?',
};

const MAX_ASSISTANT_LISTEN_SECS = 120;

const finishListening = async (): Promise<AssistantTurn> => {
  if (!listening) throw 'Not recording.';
  const l = listening;
  clearTimeout(l.timer);
  listening = null;
  updateLevels();
  const turnId = l.turnId;
  activeTurn = {id: turnId, cancelled: false};
  const turnEpoch = epoch;
  const t0 = l.startedAt;
  const startedAt = Date.now() - (performance.now() - l.startedAt);
  const audioSecs = (performance.now() - l.startedAt) / 1000;
  const lang = assistantSettings.language ?? 'en';
  const base = (outcome: AssistantTurnOutcome, error: AssistantError | null, tr: Transcription | null, ts: number | null): AssistantTurn => ({
    turnId,
    source: 'voice',
    userText: tr?.text ?? '',
    answer: '',
    outcome,
    error,
    toolCalls: [],
    spokeWithTool: false,
    spokenWith: null,
    provider: prov.active,
    model: '',
    usage: null,
    timings: {
      transcribeSecs: ts,
      endOfSpeechSecs: null,
      firstTokenSecs: null,
      textSecs: (performance.now() - t0) / 1000,
      totalSecs: (performance.now() - t0) / 1000,
      modelLoadSecs: 0,
      steps: 0,
      speech: null,
    },
    droppedTurns: 0,
    transcription: tr,
    startedAt,
    interrupted: false,
    sources: [],
  });
  if (audioSecs < 0.3) return endTurn(base('ignored', null, null, null), turnEpoch);
  setPhase('transcribing', turnId);
  let tr: Transcription;
  const ts0 = performance.now();
  try {
    // Under a second: nothing usable heard (as silence or noise would be).
    tr = await transcribeWithActive(audioSecs < 1 ? '' : (VOICE_UTTERANCES[lang] ?? VOICE_UTTERANCES.en), audioSecs);
  } catch (e) {
    return endTurn(base('error', {kind: 'transcription', message: String(e)}, null, null), turnEpoch);
  }
  const transcribeSecs = (performance.now() - ts0) / 1000;
  if (activeTurn?.cancelled) return endTurn(base('cancelled', null, null, null), turnEpoch);
  if ([...tr.text].filter((c) => /[\p{L}\p{N}]/u.test(c)).length < 3) {
    return endTurn(base('ignored', null, {...tr, text: ''}, transcribeSecs), turnEpoch);
  }
  const turn = await runScriptedTurn(turnId, 'voice', tr.text, tr, transcribeSecs, t0, startedAt);
  return endTurn(turn, turnEpoch);
};

const startAssistantListening = async () => {
  if (recording) throw 'A recording is already running.';
  if (activeTurn || listening) throw 'Invalid argument: the assistant is already busy with a turn';
  await sleep(100);
  if (shouldFail('listen')) {
    throw 'Access to the microphone was denied. Allow Clone Studio in System Settings > Privacy & Security > Microphone.';
  }
  const turnId = `t${nextTurn++}`;
  // The limit runs in real time, not scaled by `speed`: the UI counts seconds.
  listening = {
    turnId,
    startedAt: performance.now(),
    resolve: null,
    timer: setTimeout(() => {
      void finishListening();
    }, MAX_ASSISTANT_LISTEN_SECS * 1000),
  };
  updateLevels();
  setPhase('listening', turnId);
};

const cancelAssistantTurn = () => {
  if (listening) {
    const l = listening;
    clearTimeout(l.timer);
    listening = null;
    updateLevels();
    const startedAt = Date.now() - (performance.now() - l.startedAt);
    endTurn(
      {
        turnId: l.turnId,
        source: 'voice',
        userText: '',
        answer: '',
        outcome: 'cancelled',
        error: null,
        toolCalls: [],
        spokeWithTool: false,
        spokenWith: null,
        provider: prov.active,
        model: '',
        usage: null,
        timings: {transcribeSecs: null, endOfSpeechSecs: null, firstTokenSecs: null, textSecs: 0, totalSecs: (performance.now() - l.startedAt) / 1000, modelLoadSecs: 0, steps: 0, speech: null},
        droppedTurns: 0,
        transcription: null,
        startedAt,
        interrupted: false,
    sources: [],
      },
      epoch,
    );
    return;
  }
  if (activeTurn) activeTurn.cancelled = true;
};

// ------------------------------------------------------- hands-free

const VAD_BYTES = 885_098;
const hf = {
  status: {
    state: 'off',
    micOpen: false,
    asleep: false,
    interruption: 'speakers',
    userPaused: false,
    error: null,
    download: null,
  } as HandsFreeStatus,
  vadInstalled: params.get('hands-free') === 'vad',
  /** Bumped by every start and stop: a script of an older session stops. */
  session: 0,
  paused: false,
  asleep: false,
};

function hfMicOpen() {
  return hf.status.micOpen;
}

const hfSet = (patch: Partial<HandsFreeStatus>) => {
  const next = {...hf.status, ...patch};
  next.asleep = hf.asleep && next.state !== 'off';
  if (next.asleep && (next.state === 'waiting' || next.state === 'hearing')) next.state = 'sleeping';
  else if (!next.asleep && next.state === 'sleeping') next.state = 'waiting';
  next.micOpen =
    next.state === 'waiting' || next.state === 'hearing' || next.state === 'busy' || next.state === 'sleeping';
  if (JSON.stringify(next) === JSON.stringify(hf.status)) return;
  hf.status = next;
  updateLevels();
  emit('assistant://hands-free', {...next});
};

const hfNote = (n: HandsFreeNote) => emit('assistant://hands-free-note', n);

/** A recording elsewhere has the microphone. */
function hfRecording(on: boolean) {
  if (hf.status.state === 'off' || hf.status.state === 'starting') return;
  hf.paused = on;
  hfSet({state: on ? 'paused' : 'waiting'});
}

/** What the user "says" hands-free, in turn. */
const HF_UTTERANCES: Record<string, string[]> = {
  fr: ['Quelles voix est-ce que j’ai ?', 'Explique-moi le clonage de voix.'],
  en: ['Which voices do I have?', 'Tell me about voice cloning.'],
};

const hfRunTurn = async (text: string, voicedSecs: number) => {
  if (assistantStatus.blocked) {
    // No doomed turn: a reminder every 5 minutes at most, silence otherwise.
    const reminded = Date.now() - lastReminder > 5 * 60_000;
    hfNote({kind: 'blocked', errorKind: assistantStatus.blocked.kind, reminded, at: Date.now()});
    if (reminded) {
      lastReminder = Date.now();
      await sayNotice(`t${nextTurn++}`);
      setPhase('idle', null);
    }
    return;
  }
  const turnId = `t${nextTurn++}`;
  activeTurn = {id: turnId, cancelled: false};
  const turnEpoch = epoch;
  const t0 = performance.now();
  const startedAt = Date.now();
  setPhase('transcribing', turnId);
  hfSet({state: assistantSettings.handsFreeInterruption !== 'off' ? 'waiting' : 'busy'});
  const ts0 = performance.now();
  const tr = await transcribeWithActive(text, voicedSecs + 0.5);
  const transcribeSecs = (performance.now() - ts0) / 1000;
  const turn = await runScriptedTurn(turnId, 'voice', tr.text, tr, transcribeSecs, t0, startedAt);
  turn.timings.endOfSpeechSecs = [0.5, 0.7, 1.1][['quick', 'balanced', 'patient'].indexOf(assistantSettings.handsFreeResponsiveness)];
  endTurn(turn, turnEpoch);
};

/** The scripted conversation, until the session changes. */
const hfScript = async (session: number) => {
  const alive = () => hf.session === session;
  const lang = assistantSettings.language ?? 'en';
  let round = 0;
  const waitIdle = async () => {
    while (alive() && (activeTurn || listening || hf.paused)) await sleep(200);
    if (alive() && !hf.paused) hfSet({state: 'busy'});
    await sleep(300);
    if (alive() && !hf.paused) hfSet({state: 'waiting'});
  };
  while (alive()) {
    await sleep(2500);
    await waitIdle();
    if (!alive()) return;
    // `?sleep`: every fourth round, "<name>, mets-toi en pause", two
    // utterances ignored while asleep, then the name wakes it.
    if (sleepMode && round % 4 === 1) {
      round += 1;
      hfSet({state: 'hearing'});
      await sleep(1200);
      if (!alive()) return;
      await mockSleepWake(true, 'voice');
      for (let i = 0; i < 2 && alive(); i++) {
        await sleep(2500);
        if (!alive() || !hf.asleep) break;
        hfSet({state: 'busy'});
        await sleep(300);
        // Ignored while asleep: no note, no turn, nothing shown.
        hfSet({state: 'waiting'});
      }
      await sleep(2500);
      if (!alive() || !hf.asleep) continue;
      await mockSleepWake(false, 'voice');
      continue;
    }
    // Every third round: a noise, rejected after transcription.
    if (round % 3 === 2) {
      hfSet({state: 'hearing'});
      await sleep(500);
      if (!alive()) return;
      hfSet({state: 'busy'});
      setPhase('transcribing', `t${nextTurn}`);
      await sleep(250);
      setPhase('idle', null);
      hfNote({kind: 'rejected', reason: 'hallucination', text: 'Sous-titrage Société Radio-Canada', voicedSecs: 0.29, at: Date.now()});
      round += 1;
      continue;
    }
    hfSet({state: 'hearing'});
    await sleep(1500);
    if (!alive()) return;
    const texts = HF_UTTERANCES[lang] ?? HF_UTTERANCES.en;
    const turn = hfRunTurn(texts[round % texts.length], 1.3);
    round += 1;
    // Voice interruption: speech during the answer (on loudspeakers, as
    // the echo canceller lets the user be heard over the assistant).
    if (assistantSettings.handsFreeInterruption !== 'off') {
      while (alive() && activeTurn && assistantStatus.phase !== 'speaking') await sleep(100);
      if (alive() && activeTurn) {
        await sleep(900);
        if (alive() && activeTurn) {
          hfSet({state: 'hearing'});
          const cut = activeTurn.id;
          activeTurn.cancelled = true;
          activeTurn.interrupted = true;
          hfNote({kind: 'interrupted', turnId: cut, at: Date.now()});
          await turn;
          await sleep(700);
          if (!alive()) return;
          if (round % 2 === 0) {
            hfSet({state: 'waiting'});
            hfNote({kind: 'stopped', text: lang === 'fr' ? 'Stop.' : 'Stop.', at: Date.now()});
          } else {
            void hfRunTurn(texts[round % texts.length], 1.1);
          }
          continue;
        }
      }
    }
    await turn;
  }
};

const hfStart = async (): Promise<HandsFreeStatus> => {
  if (hf.status.state !== 'off') return {...hf.status};
  const session = ++hf.session;
  hf.paused = false;
  hfSet({
    state: 'starting',
    error: null,
    download: null,
    userPaused: false,
    interruption: assistantSettings.handsFreeInterruption,
  });
  if (!hf.vadInstalled) {
    for (let b = 0; b <= VAD_BYTES; b += 177_020) {
      if (hf.session !== session) return {...hf.status};
      hfSet({download: {downloadedBytes: Math.min(b, VAD_BYTES), totalBytes: VAD_BYTES}});
      await sleep(200);
    }
    hf.vadInstalled = true;
  }
  await sleep(150);
  if (hf.session !== session) return {...hf.status};
  if (shouldFail('hands-free')) {
    const error =
      'Access to the microphone was denied. Allow Clone Studio in System Settings > Privacy & Security > Microphone.';
    hfSet({state: 'off', download: null, error});
    throw error;
  }
  hf.paused = recording !== null;
  hfSet({state: hf.paused ? 'paused' : 'waiting', download: null});
  void hfScript(session);
  return {...hf.status};
};

const sleepMode = params.get('sleep') !== null;

/** Asleep or awake, by voice or click, with the acknowledgement. */
const mockSleepWake = async (asleep: boolean, by: 'voice' | 'click') => {
  if (hf.asleep === asleep) return;
  hf.asleep = asleep;
  hfSet({state: hf.paused ? 'paused' : 'waiting'});
  hfNote({kind: asleep ? 'slept' : 'woke', by, at: Date.now()});
  if (mockExtra.acknowledgements && !activeTurn) {
    hfSet({state: 'busy'});
    await sayNotice(`t${nextTurn++}`);
    setPhase('idle', null);
    hfSet({state: hf.paused ? 'paused' : 'waiting'});
  }
};

const hfStop = async (): Promise<HandsFreeStatus> => {
  hf.session += 1;
  hf.paused = false;
  hf.asleep = false;
  hfSet({state: 'off' as HandsFreeState, download: null, error: null});
  return {...hf.status};
};

const mockModel = (
  id: string,
  name: string,
  more: Partial<BrainCardModel> = {},
): BrainCardModel => ({
  id,
  name,
  current: false,
  recommended: false,
  earlier: false,
  diskBytes: null,
  unavailable: null,
  efforts: [],
  variants: [],
  ...more,
});

const MOCK_EFFORTS = ['low', 'medium', 'high', 'xhigh'];

/** The assistant's providers, in the settings' order (`BrainsReport`). */
const mockBrains: BrainCardProvider[] = [
  {
    provider: 'local',
    icon: 'chip',
    name: 'Local model',
    title: null,
    access: 'this_computer',
    account: null,
    state: 'runtime_missing',
    current: false,
    modelId: 'qwen3.5-9b',
    effort: null,
    modelsKnown: true,
    models: [
      mockModel('qwen3.5-9b', 'Qwen3.5 9B', {diskBytes: 5_900_000_000, unavailable: 'Not installed.'}),
      mockModel('gemma-4-12b', 'Gemma 4 12B', {diskBytes: 7_800_000_000, unavailable: 'Not installed.'}),
    ],
  },
  ...(['anthropic', 'openai', 'google'] as const).map(
    (provider): BrainCardProvider => ({
      provider,
      icon: {anthropic: 'claude', openai: 'chatgpt', google: 'gemini'}[provider],
      name: {anthropic: 'Anthropic', openai: 'OpenAI', google: 'Google'}[provider],
      title: null,
      access: 'api_key',
      account: null,
      state: 'needs_key',
      current: false,
      modelId: '',
      effort: null,
      modelsKnown: true,
      models: [],
    }),
  ),
  {
    provider: 'custom',
    icon: 'endpoint',
    name: 'A compatible service',
    title: null,
    access: 'endpoint',
    account: null,
    state: 'needs_endpoint',
    current: false,
    modelId: '',
    effort: null,
    modelsKnown: true,
    models: [],
  },
  {
    provider: 'claude-cli',
    icon: 'claude',
    name: 'Claude Code',
    title: 'Claude Code',
    access: 'subscription',
    account: 'Claude',
    state: 'ready',
    current: false,
    modelId: 'sonnet',
    effort: 'medium',
    modelsKnown: true,
    models: [
      mockModel('opus', 'Claude Opus 5.5', {efforts: MOCK_EFFORTS}),
      mockModel('sonnet', 'Claude Sonnet 5.5', {efforts: MOCK_EFFORTS}),
      mockModel('haiku', 'Claude Haiku 5.5', {recommended: true}),
      mockModel('claude-opus-5-0', 'Claude Opus 5.0', {earlier: true, efforts: MOCK_EFFORTS}),
      mockModel('claude-sonnet-5-0', 'Claude Sonnet 5.0', {earlier: true, efforts: MOCK_EFFORTS}),
    ],
  },
  {
    provider: 'codex-cli',
    icon: 'chatgpt',
    name: 'Codex',
    title: 'Codex',
    access: 'subscription',
    account: 'ChatGPT',
    state: 'ready',
    current: false,
    modelId: '',
    effort: null,
    modelsKnown: false,
    models: [],
  },
  {
    provider: 'agy-cli',
    icon: 'antigravity',
    name: 'Antigravity',
    title: 'Antigravity CLI',
    access: 'subscription',
    account: 'Google',
    state: 'ready',
    current: true,
    modelId: 'gemini-4-neon',
    effort: 'high',
    modelsKnown: true,
    models: [
      mockModel('gemini-4-neon', 'Gemini 4 Neon', {
        efforts: MOCK_EFFORTS,
        variants: [
          {id: 'gemini-4-neon', label: 'Standard', current: true},
          {id: 'gemini-4-neon-fast', label: 'Fast', current: false},
        ],
      }),
      mockModel('gemini-4-carbon', 'Gemini 4 Carbon', {recommended: true, efforts: MOCK_EFFORTS}),
      mockModel('gemini-4-hydrogen', 'Gemini 4 Hydrogen'),
      mockModel('orchestrator', 'Orchestrator'),
    ],
  },
];

/**
 * The cards as cs-server arranges them (`choose_brain::arrange`, `card_views`): the
 * keyed providers without a key on one card, the two groups, the card in
 * use first through the shared rule.
 */
const brainCards = (): BrainCard[] => {
  const cards: {id: string; providers: BrainCardProvider[]}[] = [];
  for (const b of mockBrains) {
    const unset = b.state === 'needs_key' || b.state === 'needs_endpoint';
    const id = unset ? 'keys' : b.provider;
    const shown: BrainCardProvider = {
      ...b,
      // The model in use first (`BrainsReport::current_first`).
      models: ordered(
        b.models.map((m) => {
          const current = b.current && (m.id === b.modelId || m.variants.some((v) => v.id === b.modelId));
          return {...m, current, variants: m.variants.map((v) => ({...v, current: v.id === b.modelId}))};
        }),
        [['in-use', (m) => m.current]],
      ),
    };
    const card = cards.find((c) => c.id === id);
    if (card) card.providers.push(shown);
    else cards.push({id, providers: [shown]});
  }
  const ready = (c: {providers: BrainCardProvider[]}) => c.providers.every((p) => p.state === 'ready');
  const inUse = (c: {providers: BrainCardProvider[]}) => c.providers.some((p) => p.current);
  return groupedCurrentFirst(
    [
      [true, cards.filter(ready)],
      [false, cards.filter((c) => !ready(c))],
    ] as const,
    () => false,
    [['in-use', inUse]],
  ).flatMap((g) => g.items.map(({item}) => ({id: item.id, ready: g.group, current: inUse(item), providers: item.providers})));
};

const assistantCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  list_brain_cards: async () => {
    await sleep(60);
    return brainCards();
  },

  // As `BrainsHost::switch`: the provider and its model become the brain;
  // a provider to set up rejects with why.
  choose_brain: async ({choice}) => {
    const c = choice as {provider: string; model?: string | null; effort?: string | null};
    await sleep(120);
    const p = mockBrains.find((b) => b.provider === c.provider);
    if (!p) throw 'Unknown provider.';
    if (p.state !== 'ready') throw 'This provider is not set up yet.';
    for (const b of mockBrains) b.current = b === p;
    if (c.model) p.modelId = c.model;
    const model = p.models.find((m) => m.id === p.modelId || m.variants.some((v) => v.id === p.modelId));
    if (c.effort) p.effort = c.effort;
    if (!model || !p.effort || !model.efforts.includes(p.effort)) p.effort = model?.efforts[0] ?? null;
  },

  list_llm_models: async () => {
    await sleep(60);
    return listLlmModels();
  },

  get_llm_runtime: async () => llmRuntime(),

  install_llm_model: ({id}) => installLlmModel(id),

  remove_llm_model: async ({id}) => {
    const m = findLlm(id);
    if (modelInstallRunning) throw 'A model is already being installed.';
    await sleep(150);
    if (llm.loaded === m.id) unloadLlm('removed');
    llm.installed.delete(m.id);
    delete llm.downloaded[m.id];
    return listLlmModels();
  },

  select_llm_model: async ({id}) => {
    const m = findLlm(id);
    if (!llm.installed.has(m.id)) throw `The ${m.name} model is not installed. Install it from the assistant's model list first.`;
    if (llm.loaded && llm.loaded !== m.id) unloadLlm('model-changed');
    llm.selected = m.id;
    return listLlmModels();
  },

  unload_llm: async () => unloadLlm('requested'),

  get_assistant_providers: async () => providersDto(),

  set_active_provider: async ({kind}) => {
    const k = checkKind(kind);
    prov.active = k;
    if (k !== 'local') unloadLlm('requested');
    return providersDto();
  },

  update_provider: async ({kind, patch}) => {
    const k = checkKind(kind);
    const p = (patch ?? {}) as {model?: string; effort?: string | null; baseUrl?: string | null; cliPath?: string | null};
    const e = prov.entries[k];
    if (p.effort != null && !EFFORT_VOCAB[k].includes(p.effort)) {
      throw `Invalid argument: effort "${p.effort}" is not one of: ${EFFORT_VOCAB[k].join(', ')}`;
    }
    let url: string | null | undefined = undefined;
    if (k === 'custom' && p.baseUrl !== undefined) url = p.baseUrl === null ? null : validateCustomUrl(p.baseUrl);
    await sleep(80);
    if (p.cliPath !== undefined && isCli(k)) {
      const path = (p.cliPath ?? '').trim();
      if (path && !path.startsWith('/')) throw "Invalid argument: the program's path must be a full path";
      e.cliPath = path || null;
    }
    if (p.model !== undefined && k !== 'local') e.model = p.model.trim() || null;
    if (p.effort !== undefined) e.effort = p.effort;
    if (url !== undefined) e.baseUrl = url;
    return providersDto();
  },

  set_provider_api_key: async ({kind, apiKey}) => {
    const k = checkKind(kind);
    if (k === 'local' || isCli(k)) throw 'Invalid argument: this provider needs no key';
    const key = String(apiKey ?? '').trim();
    if (!key || /\s/.test(key)) throw 'Invalid argument: this does not look like an API key';
    await sleep(80);
    prov.entries[k].apiKey = key;
    delete prov.models[k];
    return providersDto();
  },

  clear_provider_api_key: async ({kind}) => {
    const k = checkKind(kind);
    prov.entries[k].apiKey = null;
    delete prov.models[k];
    return providersDto();
  },

  list_provider_models: async ({kind, refresh}): Promise<ProviderModelList> => {
    const k = checkKind(kind);
    const suggested = suggestedList(k);
    if (k === 'local') return {models: [], suggested, fetchedAt: null, fromCache: false, error: null};
    const cached = prov.models[k];
    if (cached && !refresh) {
      return {models: structuredClone(cached.models), suggested, fetchedAt: cached.at, fromCache: true, error: null};
    }
    try {
      const models = await fetchModels(k);
      const at = Date.now();
      prov.models[k] = {models, at};
      return {models: structuredClone(models), suggested, fetchedAt: at, fromCache: false, error: null};
    } catch (e) {
      return {models: [], suggested, fetchedAt: null, fromCache: false, error: e as AssistantError};
    }
  },

  get_effort_options: async ({kind, model}) => effortOptions(checkKind(kind), String(model ?? '')),

  test_provider_connection: async ({kind}): Promise<ConnectionTest> => {
    const k = checkKind(kind);
    if (k === 'local') {
      const m = findLlm(llm.selected);
      const ok = llm.runtimeInstalled && llm.installed.has(m.id);
      return {
        ok,
        message: !llm.runtimeInstalled
          ? 'The llama.cpp runtime is not installed.'
          : ok
            ? `${m.name} is installed.`
            : `${m.name} is not installed.`,
        errorKind: ok ? null : 'local-model',
        latencyMs: null,
        modelCount: llm.installed.size,
      };
    }
    if (isCli(k)) {
      await sleep(300);
      const st = cliStatus(k, prov.entries[k].cliPath);
      return st?.usable
        ? {ok: true, message: `${PROVIDER_NAMES[k]} ${st.version} is ready (${st.account}).`, errorKind: null, latencyMs: 380, modelCount: null}
        : {ok: false, message: st?.message ?? 'The program could not be checked.', errorKind: st?.problem ?? null, latencyMs: null, modelCount: null};
    }
    const started = performance.now();
    try {
      const models = await fetchModels(k);
      return {
        ok: true,
        message: `Connected: ${models.length} model(s) available.`,
        errorKind: null,
        latencyMs: Math.round(performance.now() - started),
        modelCount: models.length,
      };
    } catch (e) {
      const err = e as AssistantError;
      return {ok: false, message: err.message, errorKind: err.kind, latencyMs: null, modelCount: null};
    }
  },

  developer_workspace: async () => developerFolder,
  choose_developer_repository: async () => (developerFolder = '/demo/clone-studio'),
  close_developer_workspace: async () => { developerFolder = null; },
  launch_developer_preview: async () => { throw new Error('Open the desktop app to launch a native build.'); },
  get_assistant_settings: async () => ({...assistantSettings}),

  set_assistant_settings: async ({patch}) => {
    const p = (patch ?? {}) as Partial<AssistantSettings>;
    if (p.language != null && !MOCK_AUTONYMS.some(([c]) => c === p.language)) throw `Unknown language: "${String(p.language)}".`;
    if (p.voiceId !== undefined) assistantSettings.voiceId = p.voiceId;
    if (p.speak !== undefined) assistantSettings.speak = Boolean(p.speak);
    if (p.language !== undefined) assistantSettings.language = p.language;
    if (p.handsFreeAtLaunch !== undefined) assistantSettings.handsFreeAtLaunch = Boolean(p.handsFreeAtLaunch);
    if (p.handsFreeResponsiveness !== undefined) {
      if (!['quick', 'balanced', 'patient'].includes(p.handsFreeResponsiveness)) {
        throw `Invalid argument: unknown responsiveness ${String(p.handsFreeResponsiveness)}`;
      }
      assistantSettings.handsFreeResponsiveness = p.handsFreeResponsiveness;
    }
    if (p.handsFreeInterruption !== undefined) {
      const m = p.handsFreeInterruption as HandsFreeInterruption;
      if (!['off', 'speakers', 'headphones'].includes(m)) throw `Invalid argument: unknown interruption mode ${String(m)}`;
      assistantSettings.handsFreeInterruption = m;
      hfSet({interruption: m});
    }
    return {...assistantSettings};
  },

  list_assistant_voices: async () => {
    await sleep(80);
    return listAssistantVoices();
  },

  get_active_voice: async () => null,

  clear_active_voice: async () => undefined,

  get_assistant_status: async () => ({...assistantStatus}),

  // The stage's brain choice: the browser preview frames the backend's
  // fixtures of its setup (`crates/server/tests/choose_brain.rs`);
  // `?brainStep=1b_providers_old_codex|2_others|3_install|3b_manual|4_sign_in|5_model`
  // picks the step shown,
  // `?brainChosen=<ms>` ends it with a brain after that delay.
  start_assistant_setup: async () => {
    mockBrainSetup = true;
    emit('stage://changed', null);
    const after = Number(params.get('brainChosen'));
    if (after > 0) setTimeout(() => emit('init://brain-chosen', null), after);
  },
  set_assistant_declined: async ({declined}) => {
    state.settings.assistantDeclined = Boolean(declined);
  },
  continue_initialisation: async () => {},
  finish_setup_wizard: async () => {
    state.settings.initWizard = false;
  },
  // `?firstRun` shows the first-run mode's banner.
  get_launch_mode: () => ({
    firstRun: params.has('firstRun'),
    dataDir: params.has('firstRun') ? '/Users/me/Library/Application Support/com.clonestudio.app.first-run' : null,
    hasLocalModels: params.has('firstRun'),
  }),
  pending_assistant_setup: async () => null,
  resume_assistant_setup: async () => {},
  send_assistant_text: ({text}) => sendAssistantText(text),

  start_assistant_listening: () => startAssistantListening(),

  stop_assistant_listening: () => finishListening(),

  cancel_assistant_turn: async () => cancelAssistantTurn(),

  get_assistant_conversation: async () => structuredClone(conversation),

  get_hands_free: async () => ({...hf.status}),

  set_hands_free: async ({on, automatic}) =>
    on && automatic && hf.status.userPaused ? {...hf.status} : on ? hfStart() : hfStop(),
  pause_assistant: async () => {
    hfSet({userPaused: true});
    cancelAssistantTurn();
    return hfStop();
  },

  set_assistant_asleep: async ({asleep}) => {
    if (asleep && hf.status.state === 'off') throw 'Invalid argument: hands-free is off: there is nothing to put to sleep';
    void mockSleepWake(Boolean(asleep), 'click');
    return {...hf.status};
  },

  clear_assistant_block: async () => {
    setBlocked(null);
    return {...assistantStatus};
  },

  // The host's press rule (`press.rs`).
  press_assistant_presence: async ({expected}) => {
    const action: PressAction =
      assistantStatus.phase !== 'idle'
        ? 'stop'
        : assistantStatus.blocked && !hf.status.userPaused
          ? 'retry'
          : hf.status.asleep
            ? 'wake'
            : hf.status.state === 'hearing'
              ? 'finish'
              : hf.status.state !== 'off'
                ? 'pause'
                : 'resume';
    if (expected && expected !== action) return null;
    if (action === 'stop') cancelAssistantTurn();
    else if (action === 'retry') setBlocked(null);
    else if (action === 'wake') void mockSleepWake(false, 'click');
    // The mock has no request in pieces: what was heard is simply over.
    else if (action === 'finish') hfSet({state: 'waiting'});
    else if (action === 'pause') {
      hfSet({userPaused: true});
      await hfStop();
    } else await hfStart();
    return action;
  },

  // The stage needs the app; the browser preview frames its demo page.
  get_stage_embed: async () => mockStageEmbed(),
  get_stage_install_shown: async () => null,
  retry_stage: async () => mockStageEmbed(),

  // No embedded web view outside the app. `?page=demo` shows the bar over a
  // placeholder saying the page needs the app, to check the layout.
  get_page_view: async (): Promise<PageView> =>
    new URLSearchParams(window.location.search).get('page') === 'demo'
      ? {
          state: 'open',
          url: 'https://xn--80ak6aa92e.com/login',
          address: {host: 'аррӏе.com', ascii: 'xn--80ak6aa92e.com', idn: true, secure: false},
          title: 'Sign in',
          loading: false,
          notice: {kind: 'blocked', reason: 'private', host: '192.168.1.1', at: 1},
          stageFirst: false,
          stepWaiting: false,
          session: 'off',
          tabs: [
            {id: 1, host: 'web.whatsapp.example.org', title: 'Alice', loading: false, task: 'watching', shown: false},
            {id: 2, host: 'аррӏе.com', title: 'Sign in', loading: false, task: null, shown: true},
          ],
        }
      : {state: 'closed'},
  set_page_frame: async () => undefined,
  page_go: async () => undefined,
  close_page_view: async () => undefined,
  show_page_tab: async () => undefined,
  close_page_tab: async () => undefined,
  set_page_in_front: async () => undefined,
  set_page_side: async () => undefined,
  set_site_session: async () => undefined,
  open_page_in_browser: async () => undefined,
  open_messaging_site: async () => undefined,

  new_assistant_conversation: async () => {
    epoch += 1;
    cancelAssistantTurn();
    conversation = [];
  },
};

// ------------------------------------------------------- settings document

/** Settings the mock keeps only here (the backend keeps them in its file). */
/** `ui.language` survives the page reload a change causes (the mock lives in the page). */
const MOCK_UI_LANGUAGE = 'clone-studio.mock.uiLanguage';
const readMockUiLanguage = (): string | null => {
  try {
    return sessionStorage.getItem(MOCK_UI_LANGUAGE);
  } catch {
    return null;
  }
};
const MOCK_AUTONYMS: [string, string][] = [
  ['en', 'English'], ['fr', 'Français'], ['de', 'Deutsch'], ['es', 'Español'], ['it', 'Italiano'],
  ['pt', 'Português'], ['nl', 'Nederlands'], ['zh', '中文（简体）'], ['ja', '日本語'], ['ko', '한국어'],
  ['ar', 'العربية'], ['he', 'עברית'],
];

const mockExtra = {
  uiLanguage: readMockUiLanguage(),
  // No default name: the user gives one (the wizard asks it).
  name: '',
  spellings: [] as string[],
  acknowledgements: true,
  style: 'prism',
  stageEnabled: params.get('stage') !== 'off',
  stageSurface: 'app',
  cleanReference: true,
};
let settingsRevision = 1;

/**
 * `assistant.voiceFor.<lang>` as the backend describes it: the main
 * voice's language has nothing to choose, a language with a voice (or a
 * ready-made one to adopt) is a choice, the others have no voice yet. A
 * stored Japanese choice whose voice is gone shows the reset case.
 */
const ANSWER_LANGUAGES = ['fr', 'en', 'de', 'es', 'it', 'pt', 'nl', 'zh', 'ja', 'ko', 'ar', 'he'];
const DEFAULT_VOICE_LANGUAGES = ['de'];
const voiceByLanguage: Record<string, string> = {ja: 'voice-deleted'};
let voiceFollowsLanguage = 'ask';
const voiceForEntries = (): SettingEntry[] => {
  const main =
    state.voices.find((v) => v.id === assistantSettings.voiceId) ??
    state.voices.find((v) => v.model === 'zonos3-mini') ??
    state.voices[0];
  const zonos = voiceModelInstalled('zonos3-mini');
  return ANSWER_LANGUAGES.map((lang) => {
    const key = `assistant.voiceFor.${lang}`;
    const mine = state.voices.filter((v) => v.language === lang);
    const offersDefault = zonos && !mine.some((v) => voiceModelInstalled(v.model)) && DEFAULT_VOICE_LANGUAGES.includes(lang);
    const value = voiceByLanguage[lang] ?? null;
    const reason =
      value !== null
        ? null
        : main?.language === lang
          ? {code: 'main-language', message: 'The main voice speaks this language.'}
          : mine.length === 0 && !offersDefault
            ? {code: 'no-voice', message: 'No voice speaks this language yet.'}
            : null;
    const options = [
      sOpt('assistant.voiceFor', null, 'Ask (automatic)', offersDefault ? {hintKey: 'settings.assistant.voiceFor.offersDefault', hint: 'Offers a ready-made voice'} : {}),
      sOpt('assistant.voiceFor', 'main', 'Keep the main voice'),
      ...mine.map((v) => sNamed(v.id, v.name, {group: findModel(v.model).name})),
    ];
    return sEntry(key, `Voice when speaking ${lang}`, enumOf(options), value, 'user-and-assistant', {writable: reason === null, reason});
  });
};

const sOpt = (key: string, value: string | null, label: string, extra: Partial<SettingOption> = {}): SettingOption => ({
  value,
  labelKey: `settings.${key}.options.${value ?? 'default'}`,
  label,
  hintKey: null,
  hint: null,
  group: null,
  disabled: false,
  reason: null,
  confirm: null,
  who: 'user-and-assistant',
  ...extra,
});
const sNamed = (value: string | null, label: string, extra: Partial<SettingOption> = {}): SettingOption => ({
  ...sOpt('', value, label, extra),
  labelKey: null,
});
const sEntry = (
  key: string,
  label: string,
  descriptor: SettingDescriptor,
  value: SettingValue,
  who: SettingWho,
  extra: Partial<SettingEntry> = {},
): SettingEntry => ({
  key,
  labelKey: `settings.${key}`,
  label,
  helpKey: extra.help ? `settings.${key}.help` : null,
  help: null,
  descriptor,
  value,
  writable: true,
  reason: null,
  who,
  confirm: null,
  ...extra,
});
const enumOf = (options: SettingOption[], style: 'select' | 'segmented' = 'select'): SettingDescriptor => ({
  type: 'enum',
  options,
  style,
});

const providerMissing = (kind: LlmProviderKind): SettingReason | null => {
  const e = prov.entries[kind];
  if (kind === 'local') {
    return !llm.runtimeInstalled || !llm.installed.has(llm.selected)
      ? {code: 'local-model', message: 'Install a local model first.'}
      : null;
  }
  if (isCli(kind)) {
    const cli = cliStatus(kind, e.cliPath);
    if (cli && !cli.usable) return {code: cli.problem ?? 'cli-not-found', message: cli.message ?? 'The program is not ready.'};
  } else {
    if (kind === 'custom' && !e.baseUrl) return {code: 'base-url', message: "Enter the endpoint's base URL first."};
    if (kind !== 'custom' && !e.apiKey) return {code: 'api-key', message: 'Save an API key first.'};
    if (!providerModel(kind)) return {code: 'model', message: 'Choose a model first.'};
  }
  return null;
};

const effortEntry = (kind: LlmProviderKind, key: string): SettingEntry => {
  const eo = effortOptions(kind, providerModel(kind));
  const na = eo.source === 'not-applicable' || eo.levels.length === 0;
  return sEntry(
    key,
    kind === 'local' ? 'Thinking' : 'Effort',
    enumOf([
      sOpt(key, null, eo.default ? `Default (${eo.default})` : 'Default'),
      ...eo.levels.map((l) =>
        sOpt(key, l, l, eo.source === 'unverified' ? {hintKey: 'settings.effort.unverified', hint: 'Not verified for this model'} : {}),
      ),
    ]),
    prov.entries[kind].effort,
    'user-and-brain-switch',
    na ? {writable: false, reason: {code: 'not-applicable', message: 'This model has no effort setting.'}} : {},
  );
};

/** A CLI provider's settings: as the backend's `cli_defs`. */
const cliEntries = (kind: LlmProviderKind): SettingEntry[] => {
  const e = prov.entries[kind];
  const k = `assistant.${kind}`;
  return [
    sEntry(`${k}.cliPath`, 'Program path', {type: 'string', maxLength: 1024, pattern: '^(/.*)?$', suggestions: [], placeholder: 'Found automatically'}, e.cliPath, 'user'),
    sEntry(`${k}.testConnection`, 'Check the program', {type: 'action'}, null, 'user'),
    ...(kind !== 'claude-cli' ? [sEntry(`${k}.refreshModels`, 'Refresh the model list', {type: 'action'}, null, 'user')] : []),
    sEntry(
      `${k}.model`,
      'Model',
      {type: 'string', maxLength: 100, pattern: null, suggestions: modelChoices(kind), placeholder: kind === 'codex-cli' ? "Codex's first listed model" : kind === 'agy-cli' ? "Antigravity's own choice" : 'sonnet'},
      providerModel(kind),
      'user-and-brain-switch',
    ),
    effortEntry(kind, `${k}.effort`),
    sEntry(`${k}.privacy`, 'What is sent', {type: 'info'}, null, 'user', {
      help: 'Sent through the CLI, under your subscription: the conversation, transcriptions, voice names, tool results, instructions.',
    }),
  ];
};

const hostedEntries = (kind: LlmProviderKind): SettingEntry[] => {
  const e = prov.entries[kind];
  const k = `assistant.${kind}`;
  const cannotCall =
    kind === 'custom'
      ? e.baseUrl
        ? null
        : {code: 'base-url', message: "Enter the endpoint's base URL first."}
      : e.apiKey
        ? null
        : {code: 'api-key', message: 'Save an API key first.'};
  const out: SettingEntry[] = [];
  if (kind === 'custom') {
    out.push(
      sEntry(`${k}.baseUrl`, 'Base URL', {type: 'string', maxLength: 300, pattern: '^https?://', suggestions: [], placeholder: 'https://example.com/v1'}, e.baseUrl, 'user'),
    );
  }
  out.push(
    sEntry(`${k}.apiKey`, 'API key', {type: 'secret', set: Boolean(e.apiKey), hint: e.apiKey ? maskKey(e.apiKey) : null}, null, 'user', {
      confirm: {key: `settings.${k}.apiKey.confirm`, message: 'Remove the saved key?'},
    }),
    sEntry(`${k}.testConnection`, 'Test the connection', {type: 'action'}, null, 'user', cannotCall ? {writable: false, reason: cannotCall} : {}),
    sEntry(`${k}.refreshModels`, 'Refresh the model list', {type: 'action'}, null, 'user', cannotCall ? {writable: false, reason: cannotCall} : {}),
    sEntry(
      `${k}.model`,
      'Model',
      {type: 'string', maxLength: 200, pattern: null, suggestions: modelChoices(kind), placeholder: 'model-id'},
      providerModel(kind),
      'user-and-brain-switch',
    ),
    effortEntry(kind, `${k}.effort`),
    sEntry(`${k}.privacy`, 'What is sent', {type: 'info'}, null, 'user', {
      help: leavesMachine(kind, e.baseUrl)
        ? 'Sent: the conversation, transcriptions, voice names, tool results, instructions.'
        : 'Nothing leaves this computer.',
    }),
  );
  return out;
};

const mockSettingsDocument = (): SettingsDocument => {
  const local = prov.active === 'local';
  const voiceOptions: SettingOption[] = [
    sOpt('assistant.voice', null, 'Automatic', {hintKey: 'settings.assistant.voice.autoHint', hint: 'A fast voice when there is one'}),
    ...state.voices.map((v) => {
      const installed = voiceModelInstalled(v.model);
      const fast = voiceIsFast(v.model);
      return sNamed(v.id, v.name, {
        group: findModel(v.model).name,
        disabled: !installed,
        reason: installed ? null : {code: 'model-not-installed', message: 'Its voice model is not installed.'},
        hintKey: installed ? `settings.assistant.voice.${fast ? 'fast' : 'slow'}` : null,
        hint: installed ? (fast ? 'Fast' : 'Slower') : null,
        confirm:
          installed && !fast && local
            ? {key: 'settings.assistant.voice.confirmSlow', message: 'Every answer with this voice swaps models. Use it anyway?'}
            : null,
      });
    }),
  ];
  const device = (key: string, list: {id: string; name: string}[], current: string | null) =>
    sEntry(key, key === 'audio.inputDevice' ? 'Microphone' : 'Speakers', enumOf([sOpt(key, null, 'System default'), ...list.map((d) => sNamed(d.id, d.name))]), current, 'user');
  const sectionGroups: Record<string, string> = {
    'assistant.conversation': 'assistant',
    'assistant.brain': 'assistant',
    'interface': 'assistant',
    'audio': 'voice',
    'assistant.voice': 'voice',
    'handsFree': 'voice',
    'presence': 'voice',
    'models': 'models',
    'huggingface': 'models',
    'downloads': 'models',
    'owner.filter': 'privacy',
    'owner': 'privacy',
    'assistant.web': 'privacy',
    'assistant.privacy': 'privacy',
    'assistant.anthropic': 'connections',
    'assistant.openai': 'connections',
    'assistant.google': 'connections',
    'assistant.custom': 'connections',
    'assistant.claude-cli': 'connections',
    'assistant.codex-cli': 'connections',
    'assistant.agy-cli': 'connections',
    'channels.telegram': 'connections',
    'channels.discord': 'connections',
    'localApi': 'connections',
    'stage': 'advanced',
    'guides': 'advanced',
    'languages': 'advanced',
  };
  const section = (id: string, label: string, settings: SettingEntry[]) => ({
    group: sectionGroups[id] ?? 'advanced',
    advancedKeys: settings.filter((e) => e.key.startsWith('models.params.') || e.key.startsWith('assistant.voiceFor.') || [
      'assistant.local.model', 'assistant.local.thinking', 'assistant.nameSpellings',
      'assistant.acknowledgements', 'assistant.greeting', 'assistant.interpreter',
      'assistant.voiceFollowsLanguage', 'handsFree.responsiveness', 'handsFree.interruption',
      'assistant.webSearchUrl',
    ].includes(e.key)).map((e) => e.key),
    advanced: ['presence', 'downloads', 'owner', 'stage', 'guides', 'languages'].includes(id),
    id,
    labelKey: `settings.section.${id}`,
    label,
    ...(id === 'assistant.brain' ? {icon: 'brain'} : id === 'owner.filter' ? {icon: 'voicePrint'} : {}),
    settings,
  });
  return {
    version: 1,
    revision: settingsRevision,
    sections: [
      section('assistant.brain', 'Intelligence provider', [
        sEntry(
          'assistant.provider',
          'Provider',
          enumOf(
            PROVIDER_KINDS.map((kind) => {
              const r = providerMissing(kind);
              return sOpt('assistant.provider', kind, PROVIDER_NAMES[kind], {
                who: kind === 'local' ? 'user-and-assistant' : 'user-and-brain-switch',
                disabled: r !== null,
                reason: r,
              });
            }),
          ),
          prov.active,
          'user-and-assistant',
        ),
        sEntry(
          'assistant.local.model',
          'Local model',
          enumOf(
            LLM_MODELS.map((m) =>
              sNamed(m.id, m.name, llm.installed.has(m.id) ? {} : {disabled: true, reason: {code: 'not-installed', message: 'Install it first.'}}),
            ),
          ),
          llm.selected,
          'user-and-brain-switch',
        ),
        effortEntry('local', 'assistant.local.thinking'),
      ]),
      section('assistant.anthropic', 'Claude (Anthropic)', hostedEntries('anthropic')),
      section('assistant.openai', 'ChatGPT (OpenAI)', hostedEntries('openai')),
      section('assistant.google', 'Gemini (Google)', hostedEntries('google')),
      section('assistant.custom', 'Custom endpoint', hostedEntries('custom')),
      section('assistant.claude-cli', 'Claude Code (your sign-in)', cliEntries('claude-cli')),
      section('assistant.codex-cli', 'Codex (your sign-in)', cliEntries('codex-cli')),
      section('assistant.agy-cli', 'Antigravity (your sign-in)', cliEntries('agy-cli')),
      section('assistant.voice', 'Assistant voice', [
        sEntry('assistant.voice', 'Voice', enumOf(voiceOptions), assistantSettings.voiceId, 'user-and-assistant'),
        sEntry('assistant.speak', 'Read answers aloud', {type: 'boolean'}, assistantSettings.speak, 'user-and-assistant'),
        sEntry(
          'assistant.voiceFollowsLanguage',
          'Voice for another language',
          enumOf([
            sOpt('assistant.voiceFollowsLanguage', 'ask', 'Ask once per language'),
            sOpt('assistant.voiceFollowsLanguage', 'always', 'Use that language\'s voice'),
            sOpt('assistant.voiceFollowsLanguage', 'never', 'Always the main voice'),
          ]),
          voiceFollowsLanguage,
          'user-and-assistant',
        ),
        ...voiceForEntries(),
      ]),
      section('assistant.conversation', 'Conversation', [
        sEntry(
          'assistant.language',
          'Language',
          enumOf(MOCK_AUTONYMS.map(([c, n]) => sNamed(c, n))),
          assistantSettings.language,
          'user-and-assistant',
        ),
        sEntry('assistant.name', 'Name', {type: 'string', maxLength: 24, pattern: "^\\p{L}[\\p{L}\\p{M} '’-]*$", suggestions: [], placeholder: null}, mockExtra.name, 'user-and-assistant'),
        sEntry('assistant.nameSpellings', 'Other spellings of the name', {type: 'string-list', maxItems: 8, maxLength: 40}, [...mockExtra.spellings], 'user-and-assistant'),
        sEntry('assistant.acknowledgements', 'Say when going to sleep and waking up', {type: 'boolean'}, mockExtra.acknowledgements, 'user-and-assistant'),
      ]),
      section('assistant.web', 'Web access', [
        sEntry('assistant.web', 'Let the assistant search the web', {type: 'boolean'}, true, 'user'),
      ]),
      section('assistant.privacy', 'Names sent to AI models', [
        sEntry(
          'assistant.privacy',
          'Names the AI models read',
          enumOf(
            [
              sOpt('assistant.privacy', 'strict', 'Pseudonyms only'),
              sOpt('assistant.privacy', 'local-model', 'Real names for the local model'),
            ],
            'segmented',
          ),
          'strict',
          'user',
        ),
      ]),
      section('handsFree', 'Hands-free listening', [
        sEntry(
          'handsFree.responsiveness',
          'Responsiveness',
          enumOf(
            [
              sOpt('handsFree.responsiveness', 'quick', 'Quick', {hint: '0.5 s'}),
              sOpt('handsFree.responsiveness', 'balanced', 'Balanced', {hint: '0.7 s'}),
              sOpt('handsFree.responsiveness', 'patient', 'Patient', {hint: '1.1 s'}),
            ],
            'segmented',
          ),
          assistantSettings.handsFreeResponsiveness,
          'user-and-assistant',
        ),
        sEntry(
          'handsFree.interruption',
          'Interrupt by voice',
          enumOf(
            [
              sOpt('handsFree.interruption', 'off', 'Off'),
              sOpt('handsFree.interruption', 'speakers', 'On loudspeakers'),
              sOpt('handsFree.interruption', 'headphones', 'With headphones'),
            ],
            'segmented',
          ),
          assistantSettings.handsFreeInterruption,
          'user-and-assistant',
          {help: 'Speak while the assistant answers to cut it off.'},
        ),
        sEntry('handsFree.atLaunch', 'Listen from launch', {type: 'boolean'}, assistantSettings.handsFreeAtLaunch, 'user'),
      ]),
      section('presence', 'Voice view', [
        sEntry(
          'presence.style',
          'Visual style',
          enumOf(['prism', 'ring', 'bars', 'wave', 'orb'].map((v) => sOpt('presence.style', v, v[0].toUpperCase() + v.slice(1))), 'segmented'),
          mockExtra.style,
          'user-and-assistant',
        ),
      ]),
      section('audio', 'Audio devices', [
        device('audio.inputDevice', devices.inputs, state.settings.inputDeviceId),
        device('audio.outputDevice', devices.outputs, state.settings.outputDeviceId),
      ]),
      section('models', 'Models', [
        sEntry(
          'speechToText.model',
          'Speech-to-text model',
          enumOf(listSttModels().map((m) => sNamed(m.id, m.name, m.installed ? {} : {disabled: true, reason: {code: 'not-installed', message: 'Install it first.'}}))),
          state.sttActive,
          'user',
        ),
        sEntry('voices.cleanReference', 'Clean imported audio by default', {type: 'boolean'}, mockExtra.cleanReference, 'user'),
        sEntry('voices.defaultModel', 'Voice model for new voices', enumOf(MODELS.map((m) => sNamed(m.id, m.name))), state.settings.lastModelId, 'user'),
        sEntry(
          'models.audiocppBuild',
          'audio.cpp build',
          enumOf([
            sNamed('auto', `Automatic (recommended: ${AUDIOCPP_AUTO}, Vulkan)`),
            ...AUDIOCPP_BUILDS.map((b) => sNamed(b.value, b.value === 'cpu' ? `Processor only (${b.variant} on the CPU)` : `${b.variant} (${b.backend})`)),
          ]),
          audiocpp.choice,
          'user',
        ),
      ]),
      section('localApi', 'Access for agents', [
        sEntry('localApi.enabled', 'Local API for agents', {type: 'boolean'}, state.settings.localApiEnabled, 'user', {
          confirm: {key: 'settings.localApi.enabled.confirm', message: 'Turn on the local API?'},
        }),
        sEntry('localApi.port', 'Port', {type: 'integer', min: 1024, max: 65535, step: 1, unit: null}, state.settings.localApiPort, 'user'),
        sEntry('localApi.token', 'Access token', {type: 'secret', set: localApi.token !== null, hint: localApi.token ? maskKey(localApi.token) : null}, null, 'user', {
          writable: false,
          reason: {code: 'regenerate-only', message: 'It can only be regenerated.'},
        }),
        sEntry('localApi.regenerateToken', 'Regenerate the token', {type: 'action'}, null, 'user', {
          confirm: {key: 'settings.localApi.regenerateToken.confirm', message: 'Regenerate it?'},
        }),
      ]),
      section('stage', 'Stage window', [
        sEntry('stage.enabled', 'Stage window', {type: 'boolean'}, mockExtra.stageEnabled, 'user', {help: 'The assistant\'s page.'}),
        sEntry(
          'stage.surface',
          'Show the stage',
          enumOf([sOpt('stage.surface', 'app', 'In this window'), sOpt('stage.surface', 'browser', 'In a browser window')], 'segmented'),
          mockExtra.stageSurface,
          'user-and-assistant',
          {help: 'Where “show yourself” brings the assistant.'},
        ),
        sEntry('stage.port', 'Stage port', {type: 'integer', min: 1024, max: 65535, step: 1, unit: null}, 47616, 'user'),
        sEntry('stage.token', 'Stage token', {type: 'secret', set: true, hint: '••••mock'}, null, 'user', {
          writable: false,
          reason: {code: 'generated', message: 'It is generated by the app and given only to the stage page.'},
        }),
      ]),
      section('owner', 'My voice', [
        sEntry('owner.name', 'Your first name', {type: 'string', maxLength: 40, pattern: null, suggestions: [], placeholder: null}, '', 'user'),
        sEntry('owner.recordVoice', 'Record my voice', {type: 'action'}, null, 'user'),
        sEntry('owner.deleteVoicePrint', 'Delete my voice print', {type: 'action'}, null, 'user', {
          confirm: {key: 'settings.owner.deleteVoicePrint.confirm', message: 'Delete your voice print?'},
        }),
        sEntry('init.replay', 'Replay the first run', {type: 'action'}, null, 'user', {
          confirm: {key: 'settings.init.replay.confirm', message: 'Replay the first-run steps?'},
        }),
      ]),
      section('owner.filter', 'Voice filter', [
        sEntry('owner.voiceGate', 'Listen only to my voice', {type: 'boolean'}, true, 'user'),
      ]),
      section('interface', 'Interface', [
        sEntry(
          'ui.language',
          'Interface language',
          enumOf([sOpt('ui.language', null, 'Follow the system'), ...MOCK_AUTONYMS.map(([c, n]) => sNamed(c, n))]),
          mockExtra.uiLanguage,
          'user',
          {help: 'The language of the menus, buttons and messages of the window.'},
        ),
      ]),
    ],
  };
};

/**
 * The Conversation tab's stage in the browser preview: the demo page of
 * `npm run stage:dev` (port 1430), which plays scripted scenes without a
 * host; `?stage=off|failed` shows the tab's explanations instead.
 */
let mockBrainSetup = false;

/** Where the stage's development server is (`?stageOrigin=` when it is not on its usual port). */
const stageOrigin = params.get('stageOrigin') ?? 'http://localhost:1430';

const mockStageEmbed = (): StageEmbed => {
  if (!mockExtra.stageEnabled) return {state: 'off'};
  if (params.get('stage') === 'failed') {
    return {state: 'failed', reason: 'Port 47616 is already in use by another program. Choose another port for the stage.'};
  }
  if (mockBrainSetup) {
    const lang = (params.get('lang') ?? navigator.language).startsWith('fr') ? 'fr' : 'en';
    const step = params.get('brainStep') ?? '1_providers';
    return {state: 'ready', url: `${stageOrigin}/?demo=backend&f=choose_brain/${lang}/${step}#token=mock`};
  }
  return {state: 'ready', url: `${stageOrigin}/?demo=index#token=mock`};
};

const findEntry = (doc: SettingsDocument, key: string) => {
  for (const s of doc.sections) {
    const e = s.settings.find((x) => x.key === key);
    if (e) return e;
  }
  return null;
};

/** The backend's generic checks (the UI is the user: no permission refusal). */
const checkSetting = (e: SettingEntry, v: unknown): string | null => {
  const d = e.descriptor;
  if (d.type === 'action') return `${e.key}: this is an action, not a value`;
  if (d.type === 'info') return `${e.key}: this is information, not a value`;
  if (!e.writable) return `${e.key}: ${e.reason?.message ?? 'it cannot be changed now'}`;
  switch (d.type) {
    case 'boolean':
      return typeof v === 'boolean' ? null : `${e.key}: expected true or false`;
    case 'enum': {
      const o = d.options.find((x) => x.value === v);
      if (!o) return `${e.key}: ${JSON.stringify(v)} is not one of the options`;
      return o.disabled ? `${e.key}: ${o.reason?.message ?? 'not available now'}` : null;
    }
    case 'integer':
    case 'number':
      return typeof v === 'number' && v >= d.min && v <= d.max && (d.type === 'number' || Number.isInteger(v))
        ? null
        : `${e.key}: expected a number from ${d.min} to ${d.max}`;
    case 'string':
      return typeof v === 'string' && v.trim().length <= d.maxLength ? null : `${e.key}: at most ${d.maxLength} characters`;
    case 'string-list':
      return Array.isArray(v) && v.length <= d.maxItems && v.every((x) => typeof x === 'string' && x.length <= d.maxLength)
        ? null
        : `${e.key}: at most ${d.maxItems} texts`;
    case 'secret':
      return v === null || (typeof v === 'string' && v.trim().length > 0) ? null : `${e.key}: expected a key or null`;
  }
};

/** How each key is applied: through the same mock commands as the dedicated UI. */
const applySetting = async (key: string, v: SettingValue) => {
  const lang = /^assistant\.voiceFor\.(\w+)$/.exec(key)?.[1];
  if (lang) {
    if (v === null) delete voiceByLanguage[lang];
    else voiceByLanguage[lang] = String(v);
    return;
  }
  const hosted = /^assistant\.(anthropic|openai|custom|claude-cli|codex-cli|agy-cli)\.(\w+)$/.exec(key);
  if (hosted) {
    const kind = hosted[1] as LlmProviderKind;
    switch (hosted[2]) {
      case 'cliPath':
        return assistantCommands.update_provider({kind, patch: {cliPath: v === '' ? null : v}});
      case 'baseUrl':
        return assistantCommands.update_provider({kind, patch: {baseUrl: v === '' ? null : v}});
      case 'apiKey':
        return v === null
          ? assistantCommands.clear_provider_api_key({kind})
          : assistantCommands.set_provider_api_key({kind, apiKey: v});
      case 'model':
        return assistantCommands.update_provider({kind, patch: {model: v}});
      case 'effort':
        return assistantCommands.update_provider({kind, patch: {effort: v}});
    }
  }
  const a = (patch: Partial<AssistantSettings>) => assistantCommands.set_assistant_settings({patch});
  switch (key) {
    case 'assistant.provider':
      return assistantCommands.set_active_provider({kind: v});
    case 'assistant.local.model':
      return assistantCommands.select_llm_model({id: v});
    case 'assistant.local.thinking':
      return assistantCommands.update_provider({kind: 'local', patch: {effort: v}});
    case 'assistant.voice':
      return a({voiceId: v as string | null});
    case 'assistant.speak':
      return a({speak: v as boolean});
    case 'assistant.voiceFollowsLanguage':
      voiceFollowsLanguage = String(v);
      return;
    case 'assistant.language':
      return a({language: v as 'fr' | 'en'});
    case 'handsFree.responsiveness':
      return a({handsFreeResponsiveness: v as AssistantSettings['handsFreeResponsiveness']});
    case 'handsFree.interruption':
      return a({handsFreeInterruption: v as HandsFreeInterruption});
    case 'handsFree.atLaunch':
      return a({handsFreeAtLaunch: v as boolean});
    case 'assistant.name':
      mockExtra.name = String(v).trim();
      return;
    case 'assistant.nameSpellings':
      mockExtra.spellings = (v as string[]).map((x) => x.trim()).filter(Boolean);
      return;
    case 'assistant.acknowledgements':
      mockExtra.acknowledgements = Boolean(v);
      return;
    case 'presence.style':
      mockExtra.style = String(v);
      return;
    case 'stage.enabled':
      mockExtra.stageEnabled = Boolean(v);
      emit('stage://changed', null);
      return;
    case 'stage.surface':
      mockExtra.stageSurface = String(v);
      return;
    case 'ui.language':
      mockExtra.uiLanguage = v === null ? null : String(v);
      try {
        if (v === null) sessionStorage.removeItem(MOCK_UI_LANGUAGE);
        else sessionStorage.setItem(MOCK_UI_LANGUAGE, String(v));
      } catch {
        // The choice lasts until the reload only.
      }
      return;
    case 'audio.inputDevice':
      state.settings.inputDeviceId = v as string | null;
      return;
    case 'audio.outputDevice':
      state.settings.outputDeviceId = v as string | null;
      return;
    case 'speechToText.model':
      return selectSttModel(v);
    case 'voices.defaultModel':
      state.settings.lastModelId = v as ModelId;
      return;
    case 'models.audiocppBuild':
      audiocpp.choice = String(v);
      void installAudiocpp();
      return;
    case 'voices.cleanReference':
      mockExtra.cleanReference = Boolean(v);
      return;
    case 'localApi.enabled':
      return commands.set_local_api_enabled({enabled: v});
    case 'localApi.port':
      return commands.set_local_api_port({port: v});
  }
};

const emitSettingsChanged = (changed: string[], by: 'user' | 'assistant' = 'user') => {
  settingsRevision += 1;
  emit('settings://changed', {document: mockSettingsDocument(), changed, by});
};

const BRAIN_KEYS = /^assistant\.(provider|local|anthropic|openai|custom)/;

const settingsCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  // `?langOverride=ja` plays a launch override.
  get_ui_language: () => ({setting: mockExtra.uiLanguage, override: params.get('langOverride')}),
  get_settings_document: async () => {
    await sleep(60);
    return mockSettingsDocument();
  },

  update_settings_document: async ({patch}): Promise<SettingsPatchResult> => {
    const p = (patch ?? {}) as Record<string, SettingValue>;
    const doc = mockSettingsDocument();
    const results: Record<string, SettingKeyResult> = {};
    for (const [key, v] of Object.entries(p)) {
      const e = findEntry(doc, key);
      const why = e ? checkSetting(e, v) : `${key}: no such setting`;
      results[key] = why
        ? {ok: false, code: e ? (e.writable ? 'invalid' : 'not-writable') : 'unknown-key', message: why}
        : {ok: true, code: 'ok', message: null};
    }
    if (Object.values(results).some((r) => !r.ok)) {
      for (const r of Object.values(results)) {
        if (r.ok) Object.assign(r, {ok: false, code: 'not-applied', message: 'not applied: another change was refused'});
      }
      return {applied: false, results, document: doc};
    }
    for (const [key, v] of Object.entries(p)) {
      try {
        await applySetting(key, v);
      } catch (err) {
        results[key] = {ok: false, code: 'invalid', message: String(err)};
        return {applied: false, results, document: mockSettingsDocument()};
      }
    }
    if (Object.keys(p).some((k) => BRAIN_KEYS.test(k))) setBlocked(null);
    emitSettingsChanged(Object.keys(p));
    return {applied: true, results, document: mockSettingsDocument()};
  },

  run_setting_action: async ({key}): Promise<SettingActionResult> => {
    const k = String(key);
    const hosted = /^assistant\.(anthropic|openai|custom|claude-cli|codex-cli|agy-cli)\.(testConnection|refreshModels)$/.exec(k);
    let ok = true;
    let message = '';
    let errorKind: AssistantErrorKind | null = null;
    if (hosted && hosted[2] === 'testConnection') {
      const t = (await assistantCommands.test_provider_connection({kind: hosted[1]})) as ConnectionTest;
      ({ok, message, errorKind} = t);
      if (ok) setBlocked(null);
    } else if (hosted) {
      const list = (await assistantCommands.list_provider_models({kind: hosted[1], refresh: true})) as ProviderModelList;
      ok = list.error === null;
      message = list.error ? list.error.message : `${list.models.length} model(s).`;
      errorKind = list.error?.kind ?? null;
    } else if (k === 'localApi.regenerateToken') {
      await commands.regenerate_local_api_token({});
      message = 'A new token is in use.';
    } else if (k === 'init.replay') {
      // As the backend: the wizard is asked again and the window reloads.
      state.settings.initWizard = true;
      message = 'The first-run steps are shown again.';
      setTimeout(() => emit('init://replay', null), 0);
    } else {
      throw `Invalid argument: ${k} is not an action`;
    }
    if (ok) emitSettingsChanged([k]);
    return {ok, message, errorKind, document: mockSettingsDocument()};
  },
};

/** The dedicated commands change settings too: every view follows. */
const SETTINGS_COMMANDS = new Set([
  'set_active_provider',
  'update_provider',
  'set_provider_api_key',
  'clear_provider_api_key',
  'select_llm_model',
  'set_assistant_settings',
  'set_audio_devices',
  'select_stt_model',
  'set_default_tts_model',
  'set_local_api_enabled',
  'set_local_api_port',
  'regenerate_local_api_token',
]);

let systemVolume = 50;
let developerFolder: string | null = null;

// Projects (`new_project`): seeded with realistic CLI providers, resume parameters, and a low-quota example.
const mockProjects: Project[] = seeded
  ? [
      {
        id: 'p1',
        title: 'Optimise your code',
        goal: 'optimise your code',
        provider: 'codex-cli',
        model: 'gpt-5.5-codex',
        folder: '/demo/clone-studio',
        createdAt: Date.now() - 3_600_000,
        lastUsedAt: Date.now() - 600_000,
        session: '0195c8a2-7b4d-4e3f-9a11-223344556677',
        providers: [
          {
            provider: 'codex-cli',
            program: 'codex',
            model: 'gpt-5.5-codex',
            sessionId: '0195c8a2-7b4d-4e3f-9a11-223344556677',
            resumeArgs: ['exec', 'resume', '0195c8a2-7b4d-4e3f-9a11-223344556677'],
            lastUsedAt: Date.now() - 600_000,
          },
        ],
      },
      {
        id: 'p2',
        title: 'Real-estate listings',
        goal: 'find me real-estate listings matching these criteria',
        provider: 'agy-cli',
        model: 'gemini-4-neon',
        folder: null,
        createdAt: Date.now() - 86_400_000,
        lastUsedAt: Date.now() - 7_200_000,
        session: 'abcd1234-5678-90ef-1234-567890abcdef',
        providers: [
          {
            provider: 'agy-cli',
            program: 'agy',
            model: 'gemini-4-neon',
            sessionId: 'abcd1234-5678-90ef-1234-567890abcdef',
            resumeArgs: ['--conversation', 'abcd1234-5678-90ef-1234-567890abcdef'],
            lastUsedAt: Date.now() - 7_200_000,
          },
          {
            provider: 'claude-cli',
            program: 'claude',
            model: 'sonnet',
            sessionId: '11112222-3333-4444-5555-666677778888',
            resumeArgs: ['--resume', '11112222-3333-4444-5555-666677778888'],
            lastUsedAt: Date.now() - 43_200_000,
          },
        ],
      },
    ]
  : [];
let currentProject: string | null = seeded ? 'p1' : null;
const mockQuotas: Record<string, QuotaSnapshot> = seeded
  ? {
      'agy-cli': {
        provider: 'agy-cli',
        windows: [
          {family: 'Gemini 4 Neon', window: 'five_hour', remainingPct: 7, resetsAt: null},
          {family: 'Gemini 4 Neon', window: 'weekly', remainingPct: 42, resetsAt: null},
        ],
        minRemainingPct: 7,
        low: true,
        checkedAt: Date.now(),
      },
    }
  : {};
const projectCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  list_projects: async () => {
    await sleep(80);
    const projects = [...mockProjects].sort((a, b) => b.lastUsedAt - a.lastUsedAt);
    return structuredClone({projects, current: currentProject});
  },
  create_project: async ({title, goal, provider, model}) => {
    await sleep(80);
    const now = Date.now();
    const prov = String(provider ?? 'claude-cli');
    const mod = model ? String(model) : null;
    const p: Project = {
      id: `proj-${now}`,
      title: String(title ?? '').trim() || 'Project',
      goal: goal ? String(goal).trim() || null : null,
      provider: prov,
      model: mod,
      folder: null,
      createdAt: now,
      lastUsedAt: now,
      session: null,
      providers: [],
      watch: null,
    };
    mockProjects.unshift(p);
    currentProject = p.id;
    emit('projects://changed', null);
    return structuredClone(p);
  },
  get_provider_quotas: async () => {
    await sleep(40);
    return structuredClone(mockQuotas);
  },
  resume_project: async ({id}) => {
    await sleep(200);
    const p = mockProjects.find((x) => x.id === id);
    if (!p) throw 'No such project.';
    p.lastUsedAt = Date.now();
    currentProject = p.id;
    emit('projects://changed', null);
    return Boolean(p.folder) || !p.provider.endsWith('-cli');
  },
  remove_project: async ({id}) => {
    await sleep(80);
    const i = mockProjects.findIndex((x) => x.id === id);
    if (i >= 0) mockProjects.splice(i, 1);
    if (currentProject === id) currentProject = null;
    emit('projects://changed', null);
  },
  choose_project_repository: async ({id}) => {
    await sleep(80);
    const p = mockProjects.find((x) => x.id === id);
    if (!p) return null;
    p.folder = '/mock/repo';
    emit('projects://changed', null);
    return p.folder;
  },
  list_dev_tasks: async () => [],
  start_dev_task: async ({projectId, title, provider, model}) => ({
    id: 'mock-task-1',
    projectId: String(projectId ?? ''),
    title: String(title ?? 'Task'),
    provider: String(provider ?? 'claude-cli'),
    model: model ? String(model) : null,
    branch: 'cs/mock-task',
    status: {state: 'queued'},
    updatedAt: Date.now(),
  }),
  reply_dev_task: async ({taskId}) => ({
    id: String(taskId ?? 'mock-task-1'),
    projectId: 'p1',
    title: 'Task',
    provider: 'claude-cli',
    model: null,
    branch: 'cs/mock-task',
    status: {state: 'running', phase: 'working'},
    updatedAt: Date.now(),
  }),
  answer_dev_task_permission: async ({taskId}) => ({
    id: String(taskId ?? 'mock-task-1'),
    projectId: 'p1',
    title: 'Task',
    provider: 'claude-cli',
    model: null,
    branch: 'cs/mock-task',
    status: {state: 'running', phase: 'working'},
    updatedAt: Date.now(),
  }),
  cancel_dev_task: async ({taskId}) => ({
    id: String(taskId ?? 'mock-task-1'),
    projectId: 'p1',
    title: 'Task',
    provider: 'claude-cli',
    model: null,
    branch: 'cs/mock-task',
    status: {state: 'failed', reason: 'cancelled'},
    updatedAt: Date.now(),
  }),
  settle_dev_task: async ({taskId}) => ({
    id: String(taskId ?? 'mock-task-1'),
    projectId: 'p1',
    title: 'Task',
    provider: 'claude-cli',
    model: null,
    branch: 'cs/mock-task',
    status: {state: 'settled', outcome: {outcome: 'discarded'}},
    updatedAt: Date.now(),
  }),
  test_telegram_channel: async () => {
    await sleep(100);
  },
  test_discord_channel: async () => {
    await sleep(100);
  },
};
const SETUP_ZONOS: SetupModel = {
  id: 'zonos3-mini',
  name: 'ZONOS3-Mini',
  bytes: ZONOS_BYTES,
  licence: 'Apache-2.0',
  codeLicence: 'MIT',
  licenceUrl: 'https://huggingface.co/Zyphra/ZONOS3-Mini',
  runtime: 'zonos-server',
  runtimeBytes: 69_300_000,
};
const SETUP_KOKORO: SetupModel = {
  id: 'kokoro',
  name: 'Kokoro',
  bytes: KOKORO_BYTES,
  licence: 'Apache-2.0',
  codeLicence: null,
  licenceUrl: 'https://huggingface.co/hexgrad/Kokoro-82M',
  runtime: 'python',
  runtimeBytes: 0,
};
const SETUP_QWEN3: SetupModel = {
  id: 'qwen3-tts-audiocpp',
  name: 'Qwen3-TTS 0.6B (audio.cpp)',
  bytes: 1_991_217_728,
  licence: 'Apache-2.0',
  codeLicence: null,
  licenceUrl: 'https://huggingface.co/Qwen',
  runtime: 'audiocpp',
  runtimeBytes: 55_515_226,
};
/** A model with an install dependency to download (chatterbox.cpp), among "Others". */
const SETUP_CHATTERBOX: SetupModel = {
  id: 'chatterbox-mtl',
  name: 'Chatterbox Multilingual',
  bytes: 1_193_765_280,
  licence: 'MIT',
  codeLicence: null,
  licenceUrl: 'https://huggingface.co/ResembleAI/chatterbox',
  runtime: 'chatterbox-cpp',
  runtimeBytes: 24_786_296,
  others: true,
};

const commands: Record<string, (args: Record<string, unknown>) => unknown> = {
  ...projectCommands,
  ...assistantCommands,
  ...settingsCommands,

  get_assistant_ready: (): boolean => !state.settings.assistantDeclined && providerMissing(prov.active) === null,
  get_app_state: (): AppState => ({
    settings: {...state.settings},
    setup: {
      zonosModelReady: isInstalled('zonos3-mini'),
      pythonEnvReady: state.setup['python-env'],
      omnivoiceModelReady: state.setup['omnivoice-model'],
      whisperModelReady: state.sttInstalled.has(state.sttActive),
      voiceModelReady:
        isInstalled('zonos3-mini') || isInstalled('kokoro') || (state.setup['python-env'] && state.setup['omnivoice-model']),
      voiceModelName: 'ZONOS3-Mini',
      voiceModelBytes: ZONOS_BYTES,
      voiceModel: SETUP_ZONOS,
      fallbackVoiceModel: SETUP_KOKORO,
      voiceModelCandidates: [SETUP_ZONOS, SETUP_KOKORO, SETUP_QWEN3, SETUP_CHATTERBOX],
      speakerModelReady: speakerMode === 'none' || speakerInstalled,
      speakerModel:
        speakerMode === 'none'
          ? null
          : {
              id: MOCK_SPEAKER.id,
              name: MOCK_SPEAKER.name,
              bytes: MOCK_SPEAKER.downloadBytes,
              licence: MOCK_SPEAKER.licence,
              codeLicence: null,
              licenceUrl: 'https://github.com/modelscope/3D-Speaker',
            },
      diarizerModelReady: isolationInstalled.has(SORTFORMER_ID),
      diarizerModel: {
        id: SORTFORMER_ID,
        name: 'Sortformer (NVIDIA)',
        bytes: SORTFORMER_BYTES,
        licence: 'NVIDIA Open Model License',
        codeLicence: null,
        licenceUrl: 'https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/',
      },
    },
  }),

  run_setup: runSetup,
  list_setup_stt_choices: listSetupSttChoices,

  cancel_setup: () => {
    if (setupRunning) setupCancelled = true;
  },

  get_installation_status: async () => structuredClone(installationStatus),
  list_user_catalogue: async () => [],
  list_models: async () => {
    await sleep(80);
    return listModels();
  },

  install_model: ({id}) => installModel(id),

  remove_model: async ({id}) => {
    const m = findModel(id);
    if (!m.removable) throw `${m.name} cannot be removed`;
    state.installedExtra.delete(m.id);
    delete modelDownloaded[m.id];
    await sleep(200);
    return publishVoiceModels();
  },

  get_model_details: async ({id}) => {
    const m = findModel(id);
    await sleep(40);
    return {
      id: m.id,
      facts: {
        description: m.description,
        clones: m.clones,
        needs_transcript: m.needsTranscript,
        reference_secs: m.clones ? [3, 10] : null,
        languages: m.languages,
        streaming: false,
        speed_control: m.id !== 'chatterbox-mtl',
        style_controls: [],
        watermark: false,
        licence_code: m.removable ? m.license : null,
        // Kokoro: as its manifest (crates/engine/tts-models/kokoro/manifest.toml).
        licence_code_url: m.id === 'kokoro' ? 'https://github.com/hexgrad/kokoro/blob/main/LICENSE' : null,
        licence_weights_url: m.id === 'kokoro' ? 'https://huggingface.co/hexgrad/Kokoro-82M' : null,
        commercial_use: m.commercialUse,
        licence_notice:
          m.id === 'kokoro'
            ? 'The French voice ff_siwis was trained on the SIWIS corpus (CC BY 4.0, https://datashare.ed.ac.uk/handle/10283/2353): credit it when you publish its audio. kokoro-onnx is MIT; its phonemiser stack (phonemizer, espeak-ng) is GPL-3.'
            : null,
        upstream: [],
        presets:
          m.id === 'kokoro'
            ? structuredClone(MOCK_KOKORO_PRESETS)
            : m.id === 'chatterbox-mtl'
              ? [{id: 'default', name: 'Default voice', language: 'en', gender: null, note: null}]
              : [],
        family: [],
        download_bytes: m.removable ? m.installBytes - 250_000_000 : null,
        environment_bytes_estimate: m.removable ? 250_000_000 : null,
        residency: m.id === 'kokoro' || m.id === 'zonos3-mini' ? 'light' : 'like-omnivoice',
        sample_rate: 24000,
      },
      paths:
        m.removable && m.installed
          ? {
              modelDir: `/mock/app-data/models/tts/${m.id}`,
              envDir: `/mock/app-data/python-envs/${m.id}`,
              modelBytes: m.installBytes - 250_000_000,
              envBytes: 250_000_000,
            }
          : null,
    };
  },

  add_preset_voice: async ({model, preset}) => {
    if (model !== 'kokoro') throw 'Only Kokoro\'s presets are simulated in the mock';
    await sleep(150);
    return adoptPreset(String(preset));
  },

  // The first listen "generates" the sample (`?fail=playback` fails it).
  preview_preset_voice: async ({preset}) => {
    const id = String(preset);
    if (!presetSamples.has(id)) {
      await sleep(1500);
      presetSamples.add(id);
    }
    await startPlayback(3);
  },

  mark_wizard_voice_chosen: async () => {},
  turn_off_voice_filter: async () => {},

  list_ready_voices: async () => {
    await sleep(60);
    return readyVoices();
  },

  // The first listen "generates" the sample (`?fail=playback` fails it).
  show_settings_section: async () => {},
  install_cloning_too: async () => {},
  say_assistant_intro: async () => false,
  prepare_assistant_intro: async () => false,
  hush_assistant_intro: async () => undefined,
  preview_ready_voice: async ({key}) => {
    const id = String(key);
    if (!readyVoices().installed) throw 'The voice model is not installed yet.';
    if (!defaultSamples.has(id)) {
      await sleep(1200);
      defaultSamples.add(id);
    }
    await startPlayback(2);
  },

  adopt_ready_voice_command: async ({key}) => {
    if (!readyVoices().installed) throw 'The voice model is not installed yet.';
    await sleep(150);
    const v = adoptReady(String(key));
    assistantSettings.voiceId = v.id;
    return v.name;
  },

  default_voice_credits: async () => structuredClone(MOCK_DEFAULT_VOICES),

  get_model_removal_request: async () => null,
  answer_model_removal_request: async () => false,
  get_model_entry_request: async () => null,
  answer_model_entry_request: async () => null,

  cancel_model_install: () => {
    if (modelInstallRunning) modelInstallCancelled = true;
  },

  set_default_tts_model: ({id}) => {
    findModel(id);
    state.settings.lastModelId = id as ModelId;
  },

  list_stt_models: async () => {
    await sleep(60);
    return listSttModels();
  },

  install_stt_model: ({id}) => installSttModel(id),

  remove_stt_model: ({id}) => removeSttModel(id),

  select_stt_model: ({id}) => selectSttModel(id),

  get_output_volume: async () => systemVolume,
  set_output_volume: async ({percent}) => {
    if (typeof percent !== 'number' || !Number.isInteger(percent) || percent < 0 || percent > 100) throw new Error('Invalid volume');
    return systemVolume = percent;
  },
  list_audio_devices: async () => {
    await sleep(200);
    if (shouldFail('devices')) throw 'Could not list audio devices: CoreAudio error -50';
    return structuredClone(devices);
  },

  // `?fail=device-fallback` shows the chosen microphone as unavailable.
  get_device_fallbacks: async () => ({
    input: shouldFail('device-fallback')
      ? {chosenId: 'usb', chosenName: 'USB headset', usingName: 'MacBook Pro Microphone', reason: 'gone'}
      : null,
    output: null,
  }),
  retry_chosen_device: async () => false,

  set_audio_devices: ({inputDeviceId, outputDeviceId}) => {
    state.settings.inputDeviceId = inputDeviceId as string | null;
    state.settings.outputDeviceId = outputDeviceId as string | null;
  },

  start_monitor: async () => {
    await sleep(150);
    if (shouldFail('monitor')) {
      throw 'Could not open the microphone: permission denied. Allow Clone Studio in System Settings > Privacy & Security > Microphone.';
    }
    monitorOn = true;
    updateLevels();
  },

  stop_monitor: () => {
    monitorOn = false;
    updateLevels();
  },

  play_test_sound: async () => {
    await sleep(150);
    if (shouldFail('test-sound')) throw 'Could not open the output device';
    return startPlayback(1);
  },

  start_recording: async ({slot, maxSecs}) => {
    if (slot === 'reference') resetVersions();
    if (recording) throw 'Already recording';
    await sleep(100);
    if (shouldFail('record')) throw 'Could not open the microphone: device is busy';
    const s = slot as ClipSlot;
    const max = maxSecs as number;
    // The cap runs in real time, not scaled by `speed`: the UI counts seconds.
    recording = {
      slot: s,
      startedAt: performance.now(),
      timer: setTimeout(() => {
        if (!recording) return;
        const info = keepTake(s, max);
        state.clips[s] = info;
        recording = null;
        hfRecording(false);
        updateLevels();
        emit('audio://recording-ended', info satisfies ClipInfo);
      }, max * 1000),
    };
    hfRecording(true);
    updateLevels();
  },

  stop_recording: (): ClipInfo => {
    if (!recording) throw 'Not recording';
    clearTimeout(recording.timer);
    const info = keepTake(recording.slot, (performance.now() - recording.startedAt) / 1000);
    state.clips[recording.slot] = info;
    recording = null;
    hfRecording(false);
    updateLevels();
    return info;
  },

  play_clip: async ({slot}) => {
    const clip = state.clips[slot as ClipSlot];
    if (clip === undefined) throw `Nothing in the ${slot} slot yet`;
    return startPlayback(clip.durationSecs);
  },

  stop_playback: () => {
    if (playback) endPlayback();
  },

  import_reference_from_video: ({url, startSecs, endSecs}) =>
    importReference(url, startSecs, endSecs),

  cancel_import: () => {
    if (importRunning) importCancelled = true;
  },

  probe_audio_file: ({path}) => probeFile(String(path)),

  import_reference_from_file: ({path, startSecs, endSecs}) => importFile(path, startSecs, endSecs),

  play_audio_file_range: async ({path, startSecs, endSecs}) => {
    const info = await probeFile(String(path));
    const s = Number(startSecs);
    const e = Math.min(Number(endSecs), info.durationSecs);
    if (!(e - s >= 0.1 && e - s <= 20)) throw 'Choose up to 20 seconds to listen to.';
    return startPlayback(e - s);
  },

  get_file_source_status: async ({source}): Promise<FileStatus> => {
    await sleep(40);
    const p = (source as FileSource).path;
    return /gone|missing/i.test(p) ? 'missing' : /edited/i.test(p) ? 'changed' : 'unchanged';
  },

  ...cleanCommands,
  ...separationCommands,
  ...deletionCommands,
  ...installRequestCommands,

  list_voices: async () => {
    await sleep(120);
    if (shouldFail('list-voices')) throw 'Could not read the voice store';
    return structuredClone(state.voices);
  },

  transcribe_reference: async ({language}): Promise<Transcription> => {
    const clip = state.clips.reference;
    if (clip === undefined) throw 'No reference recording';
    voiceProgress('transcribing', null);
    const spoken = FREE_SPEECH[language as string] ?? FREE_SPEECH.en;
    const t = await transcribeWithActive(spoken, clip.durationSecs);
    if (shouldFail('transcribe-reference')) throw 'Whisper failed: could not decode the audio';
    if (shouldFail('reference-empty')) return {...t, text: ''};
    return t;
  },

  voice_name_conflicts: async ({name, models}): Promise<Voice[]> =>
    structuredClone(nameConflicts(String(name), models as ModelId[])),

  rename_voices: async ({ids, name}): Promise<Voice[]> => {
    await sleep(150);
    const n = checkName(name);
    const vs = (ids as string[]).map(findVoice);
    const taken = nameConflicts(n, vs.map((v) => v.model), ids as string[])[0];
    if (taken) throw `A voice named "${taken.name}" already exists with ${findModel(taken.model).name}: choose another name.`;
    vs.forEach((v) => (v.name = n));
    return structuredClone(vs);
  },

  create_voice: async ({name, language, reference, model: modelId, source, replace}): Promise<Voice> => {
    const model = findModel(modelId);
    // Ignored when the model does not use the text, as in the backend.
    const ref = model.needsTranscript ? (reference as ReferenceText | null) : null;
    const n = checkName(name);
    const taken = nameConflicts(n, [model.id])[0];
    if (taken && taken.id !== replace) {
      throw `A voice named "${taken.name}" already exists with ${model.name}: choose another name.`;
    }
    const clip = state.clips.reference;
    if (clip === undefined) throw 'No reference recording';
    if (clip.durationSecs < 3) throw 'The recording is too short: at least 3 seconds of speech are needed';
    if (!model.installed) throw `${model.name} is not installed`;
    if (!model.languages.includes(language as string)) {
      throw `${model.name} does not speak ${String(language)}`;
    }
    if (model.needsTranscript && !ref) throw `${model.name} needs the text of the recording`;
    if (ref?.kind === 'transcript' && !ref.text.trim()) throw 'The transcript is empty';
    await loadEngine(model);
    if (ref?.kind === 'script') {
      voiceProgress('transcribing', 'Transcribing the reference with Whisper');
      await sleep(1500);
    }
    voiceProgress('cloning', null);
    await sleep(2500);
    if (shouldFail('clone')) {
      throw `${model.name} failed: RuntimeError: MPS backend out of memory (try closing other apps)`;
    }
    console.info('[mock] voice created with', model.id, 'from', ref?.kind ?? 'audio only', ref?.text);
    state.settings.lastModelId = model.id;
    const cleaning = chosenCleaning();
    resetVersions();
    const made = placeVoice(n, language as string, model.id, replace, (source as ReferenceSource | null) ?? null, cleaning);
    // A recorded take is kept with the voice (not a designed or default one).
    made.original = {secs: clip?.durationSecs ?? 8, cleaned: cleaning !== null, hasTranscript: ref !== null, savedAt: Date.now()};
    made.cloneSecs = 2.5;
    return structuredClone(made);
  },

  clone_voice_from_original: async ({id, name, model: modelId, consent, replace}): Promise<Voice> => {
    if (consent !== true) throw 'The user has not confirmed consent.';
    const old = findVoice(id);
    if (!old.original) throw 'No recording is kept with this voice.';
    const model = findModel(modelId);
    voiceProgress('cloning', null);
    await sleep(1500);
    if (shouldFail('clone-again')) throw `${model.name} failed: out of memory`;
    const made = placeVoice(checkName(name), old.language, model.id, replace, old.source, old.cleaning);
    made.original = structuredClone(old.original);
    made.cloneSecs = 1.5;
    return structuredClone(made);
  },

  transcribe_voice_original: async ({id}): Promise<Transcription> => {
    const v = findVoice(id);
    if (!v.original) throw 'No recording is kept with this voice.';
    return transcribeWithActive(FREE_SPEECH[v.language] ?? FREE_SPEECH.en, v.original.secs);
  },

  delete_voice_original: async ({id}): Promise<Voice> => {
    await sleep(150);
    const v = findVoice(id);
    v.original = null;
    v.originalDropped = true;
    return structuredClone(v);
  },

  list_designed_voices: async (): Promise<Gallery> => ({
    cards: structuredClone(MOCK_GALLERY),
    checkedLanguages: ['fr', 'en'],
  }),

  preview_designed_voice: async ({card, language}): Promise<DesignedPreview> => {
    const c = MOCK_GALLERY.find((x) => x.id === card);
    if (!c) throw `Unknown ready-made voice: ${String(card)}.`;
    const model = findModel('omnivoice');
    if (!model.installed) throw 'The OmniVoice model is not installed. Install it from the model list first.';
    const id = `${c.id}-${String(language)}`.padEnd(32, '0').slice(0, 32);
    if (!designedSamples.has(id)) {
      await loadEngine(model);
      voiceProgress('generating', null);
      await sleep(2500);
      if (shouldFail('design')) throw 'OmniVoice failed: RuntimeError: MPS backend out of memory';
      designedSamples.add(id);
    }
    return {
      id,
      spec: c.spec,
      seed: c.seed,
      language: language as string,
      text: 'Le samedi matin, je vais au marché du quartier.',
      modelRevision: 'mock',
      durationSecs: 8.4,
      sampleRate: 24000,
      createdUnix: Math.floor(Date.now() / 1000),
    };
  },

  play_designed_preview: async ({previewId}) => {
    if (!designedSamples.has(String(previewId))) {
      throw "This ready-made voice's sample is not available any more. Listen to the voice again, then add it.";
    }
    return startPlayback(8.4);
  },

  add_designed_voice: async ({previewId, name, replace}): Promise<Voice> => {
    const id = String(previewId);
    if (!designedSamples.has(id)) {
      throw "This ready-made voice's sample is not available any more. Listen to the voice again, then add it.";
    }
    const n = checkName(name);
    const card = MOCK_GALLERY.find((c) => id.startsWith(c.id))!;
    const language = id.slice(card.id.length + 1, card.id.length + 3);
    await loadEngine(findModel('omnivoice'));
    voiceProgress('cloning', null);
    await sleep(2000);
    if (shouldFail('adopt')) throw 'OmniVoice failed: RuntimeError: MPS backend out of memory';
    const v = placeVoice(n, language, 'omnivoice', replace);
    v.source = {kind: 'designed', spec: card.spec, seed: card.seed, card: card.id, previewId: id, modelRevision: 'mock'};
    return structuredClone(v);
  },

  reclone_voice: async ({id, reference, source}): Promise<Voice> => {
    const voice = findVoice(id);
    const model = findModel(voice.model);
    if (!model.installed) throw `${model.name} is not installed`;
    const ref = model.needsTranscript ? (reference as ReferenceText | null) : null;
    const clip = state.clips.reference;
    if (clip === undefined) throw 'No reference recording';
    if (clip.durationSecs < 3) throw 'The recording is too short: at least 3 seconds of speech are needed';
    if (model.needsTranscript && !ref) throw `${model.name} needs the text of the recording`;
    if (ref?.kind === 'transcript' && !ref.text.trim()) throw 'The transcript is empty';
    await loadEngine(model);
    voiceProgress('cloning', null);
    await sleep(2500);
    if (shouldFail('reclone')) {
      throw `${model.name} failed: RuntimeError: MPS backend out of memory (try closing other apps)`;
    }
    // In place: same id, name, language, model and date.
    voice.source = (source as ReferenceSource | null) ?? null;
    voice.cleaning = chosenCleaning();
    resetVersions();
    console.info('[mock] voice re-cloned with', model.id, 'from', ref?.kind ?? 'audio only', ref?.text);
    return structuredClone(voice);
  },

  rename_voice: async ({id, name}): Promise<Voice> => {
    await sleep(150);
    if (shouldFail('rename-voice')) throw 'Could not save the voice store: disk full';
    const voice = findVoice(id);
    const n = checkName(name);
    const taken = nameConflicts(n, [voice.model], [voice.id])[0];
    if (taken) throw `A voice named "${taken.name}" already exists with ${findModel(taken.model).name}: choose another name.`;
    voice.name = n;
    return structuredClone(voice);
  },

  update_voice_tuning: async ({id, tuning}): Promise<Voice> => {
    await sleep(120);
    const voice = findVoice(id);
    const t = tuning as Record<string, number | null>;
    const speed = t.speed === null ? 1 : Number(t.speed);
    if (!(speed >= 0.8 && speed <= 1.25)) throw 'Invalid voice setting: speed must be between 0.8 and 1.25.';
    voice.tuning = mockTuning(Math.round(speed * 100) / 100);
    return structuredClone(voice);
  },

  delete_voice: async ({id}) => {
    await sleep(200);
    if (shouldFail('delete-voice')) throw 'Could not delete the voice: permission denied';
    state.voices = state.voices.filter((v) => v.id !== id);
  },

  transcribe_dictation: async ({language}): Promise<Transcription> => {
    const clip = state.clips.dictation;
    if (clip === undefined) throw 'No dictation recorded';
    const spoken = DICTATIONS[language as string] ?? DICTATIONS.en;
    const t = await transcribeWithActive(spoken, clip.durationSecs);
    if (shouldFail('transcribe')) throw 'Whisper failed: the audio was empty';
    return t;
  },

  generate_speech: async ({voiceId, text}): Promise<GeneratedClip> => {
    const voice = findVoice(voiceId);
    const model = findModel(voice.model);
    if (!model.installed) throw `${model.name} is not installed`;
    await loadEngine(model);
    voiceProgress('generating', null);
    const words = String(text).trim().split(/\s+/).length;
    await sleep(1200 + words * 120);
    if (shouldFail('generate')) throw `${model.name} failed: generation timed out`;
    state.settings.lastVoiceId = voice.id;
    const durationSecs = Math.max(1, words * 0.38);
    const clip = addGenerated(voice, String(text).trim(), durationSecs, Date.now());
    clip.generationSecs = (1200 + words * 120) / 1000;
    return structuredClone(clip);
  },

  list_generated: async () => {
    await sleep(120);
    if (shouldFail('list-generated')) throw 'Could not read the generated audios';
    return structuredClone(state.generated);
  },

  play_generated: async ({id}) => {
    return startPlayback(findGenerated(id).durationSecs, id as string);
  },

  preview_cloned_voice: async ({voiceId, text}) => {
    const v = state.voices.find((x) => x.id === voiceId);
    if (!v) throw 'Voice not found';
    await sleep(320);
    const words = Math.max(3, String(text ?? '').trim().split(/\s+/).length);
    return startPlayback(Math.max(1.8, words * 0.36));
  },

  export_generated: async ({id, path}) => {
    findGenerated(id);
    await sleep(300);
    if (shouldFail('export')) throw `Could not write ${path}: permission denied`;
    console.info('[mock] exported to', path);
  },

  delete_generated: async ({id}) => {
    await sleep(150);
    if (shouldFail('delete-generated')) throw 'Could not delete the audio: permission denied';
    if (playingId === id) endPlayback();
    state.generated = state.generated.filter((c) => c.id !== id);
  },

  list_runtimes: async (): Promise<RuntimeInfo[]> => {
    await sleep(120);
    return mockRuntimes();
  },

  list_artifacts: async (): Promise<Artifacts> => {
    await sleep(900);
    if (shouldFail('list-artifacts')) throw 'Could not read the data directory';
    const items = mockArtifacts();
    return {
      dataDir: MOCK_DATA_DIR,
      items,
      totalBytes: items.reduce((sum, a) => sum + (a.bytes ?? 0), 0),
    };
  },

  get_local_api_status: async () => localApiStatus(),

  set_local_api_enabled: async ({enabled}) => {
    await sleep(200);
    state.settings.localApiEnabled = Boolean(enabled);
    if (enabled && localApi.token === null) localApi.token = randomHex(32);
    if (enabled && shouldFail('local-api')) {
      localApi.error = `Port ${state.settings.localApiPort} is already in use by another program. Choose another port for the local API.`;
    } else if (apiMode !== 'busy' || !enabled) {
      localApi.error = null;
    }
    return emitApiStatus();
  },

  set_local_api_port: async ({port}) => {
    const p = Number(port);
    if (!Number.isInteger(p) || p < 1024 || p > 65535) {
      throw `Invalid argument: the port must be between 1024 and 65535, not ${String(port)}`;
    }
    await sleep(200);
    state.settings.localApiPort = p;
    // A new port is free in the mock.
    localApi.error = null;
    return emitApiStatus();
  },

  regenerate_local_api_token: async () => {
    await sleep(100);
    localApi.token = randomHex(32);
    return emitApiStatus();
  },

  list_clone_requests: async () => structuredClone(cloneRequests),

  play_clone_request: async ({id}) => {
    const r = findCloneRequest(id);
    checkPending(r);
    return startPlayback(r.durationSecs);
  },

  reject_clone_request: async ({id}) => {
    const r = findCloneRequest(id);
    checkPending(r);
    await sleep(100);
    resolveCloneRequest(r, 'rejected');
    return structuredClone(r);
  },

  approve_clone_request: async ({id, consent, name, replace}): Promise<CloneRequest> => {
    if (consent !== true) {
      throw 'Cloning a voice requires the explicit consent of the person whose voice it is.';
    }
    const r = findCloneRequest(id);
    checkPending(r);
    if (name) r.name = checkName(name);
    const taken = nameConflicts(r.name, [r.model])[0];
    if (taken && taken.id !== replace) {
      throw `A voice named "${taken.name}" already exists with ${findModel(r.model).name}: choose another name.`;
    }
    const model = findModel(r.model);
    if (!model.installed) {
      r.error = `The ${model.name} model is not installed. Install it from the model list first.`;
      resolveCloneRequest(r, 'failed');
      throw r.error;
    }
    r.state = 'cloning';
    clearTimeout(expiryTimers.get(r.id));
    await loadEngine(model);
    if (model.needsTranscript && r.transcript === null) {
      voiceProgress('transcribing', 'Transcribing the reference with Whisper');
      await sleep(1500);
    }
    voiceProgress('cloning', null);
    await sleep(2500);
    if (shouldFail('approve-clone')) {
      r.error = `${model.name} failed: RuntimeError: MPS backend out of memory (try closing other apps)`;
      resolveCloneRequest(r, 'failed');
      throw r.error;
    }
    const voice = placeVoice(r.name, r.language, r.model, replace);
    r.voiceId = voice.id;
    emit('voice://added', structuredClone(voice));
    resolveCloneRequest(r, 'approved');
    return structuredClone(r);
  },

  reveal_path: async ({path}) => {
    await sleep(50);
    if (shouldFail('reveal')) throw `Could not show ${path} in the file manager: not found`;
    console.info('[mock] reveal', path);
  },
};

export const mockInvoke = async <T>(
  cmd: string,
  args: Record<string, unknown>,
): Promise<T> => {
  const fn = commands[cmd];
  if (!fn) throw `Unknown command ${cmd}`;
  const result = (await fn(args)) as T;
  if (SETTINGS_COMMANDS.has(cmd)) emitSettingsChanged([cmd]);
  return result;
};
