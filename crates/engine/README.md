# cs-engine

Model downloads, the uv-managed Python environment, the two TTS models
(OmniVoice through a Python sidecar, ZONOS3-Mini through its native server),
speech-to-text (a registry of Whisper and Parakeet models on transcribe.cpp,
one in memory at a time), and
reference audio from YouTube videos for Clone Studio. No Tauri dependency:
progress goes through callbacks whose payload types serialise exactly like `src/lib/api.ts`.

```sh
cargo test -p cs-engine                       # unit tests, no network or model
cargo test -p cs-engine -- --ignored          # network tests (uv download, env install, HF resume, YouTube)
cargo run -p cs-engine --release --features metal --example e2e   # the real thing (see below)
CLONE_STUDIO_ZONOS3_BUILD=<ZONOS3-Mini>/servers/ggml/build cargo run -p cs-engine --release \
    --features metal --example zonos_e2e -- --root <scratch dir> --weights-from <..>/gguf --ref ref.wav
cargo run -p cs-engine --release --features metal --example stt_bench -- --audio <dir of 16 kHz WAV + JSON> \
    --model whisper-large-v3-turbo-q5_0=<file> --model parakeet-tdt-0.6b-v3-q8_0=<file>   # load, timings, WER
cargo run -p cs-engine --release --features metal --example zonos_conditions -- \
    [--stt whisper-large-v3-turbo-q5_0=<file>] a.wav …   # ZONOS conditions of WAVs (bandwidth, LUFS, rate)
CS_WHISPER_MODEL=<.bin> CS_PARAKEET_MODEL=<.gguf> CS_STT_CLIP=<16 kHz WAV> \
    cargo test -p cs-engine --features metal -- --ignored --test-threads 1 stt::native   # real-model STT tests
```

Features `metal`, `cuda`, `vulkan` forward to `transcribe-cpp` (the
speech-to-text GPU backend; without one it runs on the CPU). The crate builds
transcribe.cpp and its ggml from source with CMake and a C++ toolchain. Per
its docs, `vulkan` needs the Vulkan SDK (on Windows, `VULKAN_SDK` set) and
`cuda` the CUDA toolkit; only `metal` has been built and run here.
OmniVoice picks its device at run time and needs no feature.

## Public API

Everything the Tauri layer needs is on `Engine` (in `src/engine.rs`).

```rust
pub struct EngineOptions {
    pub uv_path: Option<PathBuf>,       // force a uv binary
    pub device: DevicePreference,       // Auto (default) | Cuda | Mps | Cpu
    pub log: Option<LogSink>,           // Arc<dyn Fn(&str) + Send + Sync>; default: `log` crate
    pub yt_dlp_path: Option<PathBuf>,   // force a yt-dlp binary
    pub zonos3_build_dir: Option<PathBuf>, // stopgap: ZONOS3-Mini build dir; None = $CLONE_STUDIO_ZONOS3_BUILD
    pub llama_dir: Option<PathBuf>,     // dev: llama.cpp archive or extracted release; None = $CLONE_STUDIO_LLAMA_DIR
    pub llm_model_dir: Option<PathBuf>, // dev: folder with GGUF files; None = $CLONE_STUDIO_LLM_MODEL_DIR
}

impl Engine {
    pub fn new(root: impl Into<PathBuf>, options: EngineOptions) -> Self;   // cheap, starts nothing
    pub async fn setup_status(&self) -> SetupStatus;
    pub async fn run_setup(&self, progress: &(dyn Fn(SetupProgress) + Send + Sync),
                           cancel: &CancellationToken) -> Result<()>;

    // models (see "Models")
    pub async fn list_models(&self) -> Vec<ModelInfo>;                    // display order
    pub async fn model_installed(&self, model: ModelId) -> bool;
    pub async fn install_model(&self, model: ModelId, progress: &(dyn Fn(ModelProgress) + Send + Sync),
                               cancel: &CancellationToken) -> Result<()>;
    pub async fn active_model(&self) -> Option<ModelId>;                  // the one allowed in memory

    // voices, keyed by id (see "Voice store"); a voice belongs to its model
    pub async fn list_voices(&self) -> Vec<VoiceMeta>;                    // newest first
    pub async fn voice(&self, id: &str) -> Option<VoiceMeta>;
    pub async fn clone_voice_from_recording(&self, name: &str, language: &str, model: ModelId,
        ref_wav: &Path, samples_16k: Vec<f32>, script_text: &str,
        progress: ProgressFn<'_>) -> Result<VoiceMeta>;  // no Whisper for a model without transcript
    pub async fn clone_voice(&self, name: &str, language: &str, model: ModelId, ref_wav: &Path,
        ref_text: Option<&str>, progress: ProgressFn<'_>) -> Result<VoiceMeta>;
    pub async fn rename_voice(&self, id: &str, name: &str) -> Result<VoiceMeta>;  // VoiceNotFound if missing
    pub async fn remove_voice(&self, id: &str) -> Result<()>;                    // Ok if missing
    pub async fn generate_speech(&self, voice_id: &str, text: &str, output_wav: &Path,
        options: GenerateOptions, progress: ProgressFn<'_>) -> Result<GenerateInfo>;

    // reference from a video (see "Reference from a video")
    pub async fn import_video_audio(&self, url: &str, start_secs: f64, end_secs: f64,
        progress: ImportProgressFn<'_>, cancel: &CancellationToken) -> Result<ImportedAudio>;
    pub fn start_download_memory(&self, max_bytes: u64);  // blocking; at app start
    pub fn media(&self) -> &MediaImporter;

    pub async fn preload_tts(&self, model: ModelId, progress: ProgressFn<'_>) -> Result<()>;
    pub async fn preload_voice(&self, voice_id: &str, progress: ProgressFn<'_>) -> Result<ModelId>;
    // speech-to-text (see "Speech-to-text models")
    pub async fn transcribe(&self, samples_16k: Vec<f32>, language: Option<String>) -> Result<Transcription>;
    pub async fn list_stt_models(&self) -> Vec<SttModelInfo>;
    pub async fn install_stt_model(&self, id: &str, progress: &(dyn Fn(SttModelProgress) + Send + Sync),
        cancel: &CancellationToken) -> Result<()>;
    pub async fn remove_stt_model(&self, id: &str) -> Result<()>;   // not the active one, not the last installed
    pub async fn select_stt_model(&self, id: &str) -> Result<&'static SttModel>;
    pub fn restore_stt_model(&self, saved: Option<&str>) -> &'static SttModel;  // blocking; at app start
    pub fn active_stt_model(&self) -> &'static SttModel;
    pub async fn unload_stt(&self);
    pub async fn shutdown(&self);                          // stops both TTS engines AND frees the STT model
    pub fn load_info(&self) -> Option<LoadInfo>;          // OmniVoice: device actually used, timings
    pub fn root(&self) -> &Path;  pub fn voices_dir(&self) -> PathBuf;  pub fn voices(&self) -> &VoiceStore;
    pub fn models(&self) -> &ModelStore;  pub fn python_env(&self) -> &PythonEnv;
    pub fn tts(&self) -> &Arc<Sidecar>;   pub fn transcriber(&self) -> &Arc<Transcriber>;
    pub fn zonos(&self) -> &Arc<ZonosServer>;  pub fn zonos_runtime(&self) -> &Runtime;

    // LEGACY, language-keyed (voices/<language>/, id = language). Kept compiling
    // and working until src-tauri has switched; then removed.
    pub async fn status(&self, language: Option<&str>) -> SetupStatus;     // -> setup_status()
    pub async fn create_voice_from_recording(&self, language: &str, ref_wav: &Path,
        samples_16k: Vec<f32>, script_text: &str, progress: ProgressFn<'_>) -> Result<VoiceInfo>;
                                                                          // -> clone_voice_from_recording
    pub async fn create_voice(&self, language: &str, ref_wav: &Path, ref_text: &str,
        progress: ProgressFn<'_>) -> Result<VoiceInfo>;                   // -> clone_voice
    pub async fn delete_voice(&self, language: &str) -> Result<()>;      // -> remove_voice
    pub async fn voice_meta(&self, language: &str) -> Option<VoiceMeta>; // -> voice
    pub async fn generate(&self, language: &str, text: &str, output_wav: &Path,
        options: GenerateOptions, progress: ProgressFn<'_>) -> Result<GenerateInfo>; // -> generate_speech
    pub fn voice_profile_path(&self, language: &str) -> Result<PathBuf>;
}

pub type ProgressFn<'a> = &'a (dyn Fn(VoiceProgress) + Send + Sync);
pub type ImportProgressFn<'a> = &'a (dyn Fn(ImportProgress) + Send + Sync);
```

Payload types, serialised for api.ts as is (camelCase): `SetupStatus`,
`SetupProgress` (`SetupStep`, `StepStatus`), `VoiceProgress` (`VoiceStage`),
`ImportProgress` (`ImportStage`), `VoiceMeta`, `ModelId`, `ModelInfo`,
`ModelProgress` (`{model, downloadedBytes, totalBytes, message}`).

```rust
pub struct SetupStatus {           // {zonosModelReady, pythonEnvReady, omnivoiceModelReady, whisperModelReady, voiceReady, voiceCount}
    pub zonos_model_ready: bool,
    pub python_env_ready: bool,
    pub omnivoice_model_ready: bool,
    pub whisper_model_ready: bool,
    pub voice_ready: bool,         // LEGACY: setup_status() sets it to voice_count > 0
    pub voice_count: usize,        // valid voices in the store
    pub voice_model_ready: bool,   // some voice model is installed
    pub speaker_model_ready: bool, // CAM++ installed (or no speaker model registered)
}
// run_setup / run_setup_with(first_voice): voice-model, whisper-model, speaker-model, diarizer-model;
// the speaker model is optional (its failure is reported on its step, setup succeeds).
pub struct VoiceMeta {             // {id, name, language, model, refText, refTextSource, createdUnix, engine}
    pub id: String,                // engine-generated, 20 lowercase hex chars, also the folder name
    pub name: String,              // trimmed, 1..=80 chars, no control chars, not unique
    pub language: String,          // app language id ("fr"), used by generate_speech
    pub model: ModelId,            // "omnivoice" | "zonos3-mini"; absent in old voice.json = omnivoice
    pub ref_text: String,          // "" for a model without transcript
    pub ref_text_source: RefTextSource, // stored as a string, see below
    pub created_unix: u64,
    pub engine: String,            // "omnivoice-0.2.1" | "zonos3-mini-2921b88"
    // also source, cleaning (see their docs) and:
    pub conditions: Option<ReferenceConditions>, // ZONOS3-Mini only: {speakingRate?, fmaxHz?, loudnessLufs?}
}                                  // measured at clone time; absent = every condition row unknown
pub const MAX_VOICE_NAME_CHARS: usize = 80;
```

`refTextSource` says where the transcript given to OmniVoice came from:

| stored | `RefTextSource` | set by | meaning |
|---|---|---|---|
| `"whisper"` | `Whisper` | `clone_voice_from_recording` | Whisper's transcript of the take, used without review (the user read the suggested script) |
| `"script"` | `Script` | `clone_voice_from_recording` | the script itself, because Whisper failed or heard nothing usable |
| `"confirmed"` | `Confirmed` | `clone_voice` (and legacy `create_voice`) | a transcript the caller gives as what was said; in the app, Whisper's text checked and possibly corrected by the user (free speech, video import) |
| `"none"` | `None` | `clone_voice*` with a model that needs no transcript | no transcript (ZONOS3-Mini) |
| `"designed"` | `Designed` | `adopt_designed_voice` | the sentence the engine had a ready-made voice say (`design.rs`) |

Any other string loads as `Other(value)` and is written back unchanged.
Voices created before `confirmed` existed say `script` for every
caller-given transcript; they are not rewritten, and nothing on disk tells
those apart from a real script fallback. The UI never sees this field
(`Voice` in api.ts has no such member).

Result types: `VoiceInfo { ref_text, ref_secs, elapsed_secs }`,
`GenerateInfo { duration_secs, sample_rate, elapsed_secs, rtf, peak_rss_mb, gpu_mb, model }`,
`LoadInfo { device, dtype, sample_rate, import_secs, load_secs, warmup_secs, fallbacks, torch, peak_rss_mb }`,
`GenerateOptions { num_step, speed, guidance_scale }` (all `Option`; default
num_step is 32, 16 is about twice as fast with no audible loss in our test;
OmniVoice only, ZONOS3-Mini ignores them).

Errors: one enum, `EngineError`; `to_string()` is a sentence for the user.
Notable variants: `Cancelled`, `PythonEnvMissing`, `ModelMissing(&str)`,
`ModelNotInstalled(ModelId)`, `LanguageUnsupported { model, language }`,
`TranscriptRequired(ModelId)`, `RuntimeInstall { model, reason }`, `InvalidReference(detail)`,
`VoiceNotFound(id)` ("This voice does not exist any more."),
`InvalidVoiceName(reason)`, `VoiceMissing(lang)` (legacy), `SidecarCrashed(stderr tail)`, `Sidecar { kind, message }`,
and for video imports `InvalidVideoUrl`, `InvalidRange(sentence)`, `VideoTooLong(secs)`, `LiveVideo`,
`VideoUnavailable(yt-dlp's reason)`, `MediaNetwork(detail)`, `YtDlp(detail)` (suggests updating yt-dlp),
`YtDlpUnavailable(detail)`, `UnsupportedMedia(detail)`, `MediaDecode(detail)`
(an error raised in Python; `kind` is one of `model_missing`, `load_failed`,
`not_loaded`, `bad_request`, `voice_missing`, `bad_output`, `out_of_memory`,
`internal`; from ZONOS3-Mini: `bad_request` (400 detail), `invalid_request`
(422), `access_denied`, `server_error`, `http_error`, `connection`, `timeout`,
`clone_failed`).

Lower layers, usable on their own: `models::ModelStore`, `pyenv::PythonEnv`,
`sidecar::Sidecar` and `zonos::ZonosServer` (both implement `tts::TtsEngine`),
`zonos::Runtime`, `stt::Transcriber` (blocking; `&[f32]` at 16 kHz mono) and
`stt::native::NativeModel` (one loaded model file of a family, an
`stt::SttEngine`).

### Speech-to-text models

`stt::registry::STT_MODELS` lists every model: a stable id, one file pinned
to a repo, commit, size and SHA-256 (from the Hugging Face tree listing), a
family from `SttFamily::ALL`, licence and the credit it requires
(`attribution`), languages (`None` = multilingual), whether the language can
be forced (`forces_language`), size class (Whisper only) and quantisation.
Adding a model is one entry; files live in the family's folder
(`models/whisper/`, `models/parakeet/`), in a subdirectory when a file name
could collide. Every family runs on transcribe.cpp (`stt::native`), which
checks after loading that the file's architecture is the family's; a family
transcribe.cpp supports is one `SttFamily` variant plus its run options in
`NativeModel::options`, and one on another runtime is one arm in
`stt::DefaultLoader` returning a `Box<dyn SttEngine>`.

How each family is driven:

- Whisper: the language asked for is forced (`None` detects it); greedy at
  temperature 0 with Whisper's own fallback to higher temperatures on a bad
  decode (seed fixed, so reruns agree); no timestamps. transcribe.cpp pads a
  short clip to the 30 s window itself (whisper.cpp needed a pad to 1.1 s).
  Its `.bin` loader reads any whisper.cpp file with the standard geometry (80
  or 128 mels, vocabulary 51864 to 51866, up to 64 layers, F32/F16 and the
  Q4/Q5/Q8/K quantisations), so the fine-tunes load like the official files.
  Silence still comes out as Whisper's usual hallucination ("Sous-titrage
  Société Radio-Canada" in French), as it did with whisper.cpp.
- Parakeet: no language is passed. These GGUFs have no language-prompt
  tensors, so transcribe.cpp would check the hint and ignore it; the model
  detects the language and a clip of a second or two can come out in English.
  Input under 0.1 s is padded with silence (it refuses fewer than about 200
  samples).
- Qwen3-ASR and Voxtral: the language is passed when the model lists it,
  else left to detection (transcribe.cpp refuses a language the GGUF does
  not list).
- Cohere Transcribe uses a supported language hint, falling back to English
  when none is available. The March 2026 model has no language detector.
- Granite Speech uses the native multilingual ASR prompt. Canary-Qwen uses
  its English ASR prompt. Neither receives a language override.
- Nemotron 3.5 ASR Streaming (`models/nemotron/`): runs on transcribe.cpp's
  `parakeet` architecture with its language-ID prompt MLP
  (`stt.parakeet.prompt.*`). Supported languages are mapped to their BCP-47
  locale in the GGUF's `general.languages` (`en` -> `en-US`, `fr` -> `fr-FR`,
  `zh` -> `zh-CN`, …); unsupported or adaptation-ready languages (such as
  Hebrew) fall back to the `auto` prompt slot. Input under 0.1 s is padded
  with silence like Parakeet.

`stt-models/recommended.toml` (its README beside it; `stt::recommended`):
for each interface language, up to four registry ids in order, each with
the upstream fact behind it (`why`) and its `source`. The first-run wizard
offers them and the Models list puts them first for that language. Facts
from the cards only, never an accuracy or speed claim; a model that does
not list a language is never recommended for it.

Voxtral Mini 3B 2507 Q4_K_M (`voxtral-mini-3b-2507-q4_k_m`,
`handy-computer/Voxtral-Mini-3B-2507-gguf @ 3d4e8e74`, 2,984,721,056 B,
Apache-2.0, en fr de es it pt nl hi, `models/voxtral/`): written from the
published metadata, then **tried on 2026-11-28** (M2 Pro, Metal,
`examples/models_smoke.rs` with `MODELS_SMOKE_STT_ONLY=1` on macOS `say`
clips, 16 kHz). The linked transcribe-cpp-sys 0.4.2 (upstream 275cd50) has
the `voxtral` architecture and descends from 483c122, the commit the
conversion's card says it was validated at.

- Sentences of 4 to 58 s in French and English: the exact text, numbers as
  digits ("7h30"); 58 s in 6.5 s, 7 to 9 s in about 1.8 s, and about 1.3 s
  at least even for one word. Load 0.3 s warm, 2.0 to 6.0 s cold.
- Short questions and commands can come back as a **chat reply instead of a
  transcript**: "Turn the volume down a little." (1.7 s, en) gave "I'm an AI
  and I don't have a physical presence or audio capabilities. How can I
  assist you?"; "What time is it?" (en) and its French form got an answer
  of several sentences. Qwen3-ASR 0.6B transcribed the same clips exactly.
  Other commands were transcribed ("Stop.", "Open the settings.", "Baisse le
  son."; "Ouvre le fichier." as "Ouvrez le fichier.").
- Not the request: transcribe.cpp builds Mistral's transcription prompt,
  `[BOS][INST][BEGIN_AUDIO][AUDIO]…[/INST]lang:<code>[TRANSCRIBE]`, the
  default task (`Task::Transcribe`, no prompt), exactly as mistral-common's
  `_encode_instruct_transcription` does (`lang:` + code, no space, then
  `[TRANSCRIBE]`); decoding is greedy. The chat mode is only used for
  `Task::Instruct` / `Translate`, which the engine never asks for. So the
  answering is the model's own (or its Q4_K_M quantisation's: the other
  quantisations were not tried).
- 3 s of digital silence: an invented sentence ("The first thing to do is
  to get the right tools.", and a long French one with `fr`); 3 s of white
  noise and of hum: nothing. (Qwen3-ASR also invents on that silence: "I'm
  not sure.")
- Memory: the process's peak footprint was 0.65 GB (`/usr/bin/time -l`),
  which does not count the weights mapped for Metal; not established, so
  the registry keeps its estimate (file + 0.25 GB).

Hence its declared caution `may-answer` (`SttCaution`), shown under it in
the stage's models list and the first-run wizard. Not recommended for any
language.

Entries today, all `ggerganov/whisper.cpp @ 5359861c`, MIT, multilingual:
`whisper-base`, `whisper-small-q5_1`, `whisper-small`, `whisper-medium-q5_0`,
`whisper-medium`, `whisper-large-v3-turbo-q5_0` (the only model of
earlier versions, same path), `whisper-large-v3-turbo-q8_0`,
`whisper-large-v3-turbo`, `whisper-large-v3-q5_0`, `whisper-large-v3`.
Then bofenghuang's French fine-tunes of large-v3 (MIT, `languages: ["fr"]`,
q5_0 only), each in `models/whisper/bofenghuang-<repo>/ggml-model-q5_0.bin`
since every repo uses that file name, ordered by decoder depth:
`whisper-large-v3-french-distil-dec2-v0.2-q5_0` (repo
`whisper-large-v3-distil-fr-v0.2`), `whisper-large-v3-french-distil-dec4-q5_0`,
`whisper-large-v3-french-distil-dec16-q5_0`, `whisper-large-v3-french-q5_0`
(full 32-layer decoder).
Then, CC-BY-4.0, 25 European languages, `forces_language: false`, in
`models/parakeet/`: `parakeet-tdt-0.6b-v3-q8_0`
(`handy-computer/parakeet-tdt-0.6b-v3-gguf @ d8d8c32c`,
`parakeet-tdt-0.6b-v3-Q8_0.gguf`, 739 508 576 bytes) and `parakeet-ultra-q8_0`
(`handy-computer/parakeet-ultra-gguf @ a1539be1`, `parakeet-ultra-Q8_0.gguf`,
740 363 168 bytes; Moondream's post-trained v3, same architecture).

- Installed = the file is at its pinned size (no manifest: the files share a
  folder). The Artifacts listing has one row per family folder
  (`whisper-model`, `parakeet-model`). `install_stt_model` goes through `ModelStore::ensure_file`
  (resume, SHA-256 check, byte progress).
- One model is active; `Transcriber` keeps at most one model in memory and
  frees it before loading another. `select_stt_model` frees the old one at
  once; the app persists the choice and calls `restore_stt_model` at start,
  which falls back to an installed model when the saved one is gone.
- Every transcription returns and logs `Transcription { model_id, text,
  audio_secs, load_secs (when it loaded the model), transcribe_secs }`.
- `SttEngine::transcribe` takes an optional cancel token (no caller gives one
  today). It raises transcribe.cpp's abort flag (a
  watcher thread copies the app's token into the library's, polled every
  10 ms): Whisper stops between decode steps (a 60 s run cancelled 150 ms in
  returned after about 0.75 s in a debug build); Parakeet only looks before a
  run and between long-form segments, so a run already started completes (it
  takes about 0.4 s for 30 s of audio).

### TtsEngine

```rust
#[async_trait]
pub trait TtsEngine: Send + Sync {
    async fn create_voice(&self, req: &CreateVoiceRequest, progress: ProgressFn<'_>) -> Result<VoiceInfo>;
    async fn generate(&self, req: &GenerateRequest, progress: ProgressFn<'_>) -> Result<GenerateInfo>;
    async fn preload(&self, progress: ProgressFn<'_>) -> Result<()>;
    async fn unload(&self) -> Result<()>;
}
```

Requests carry file paths only (reference WAV in, profile file, WAV out), so a
future in-process engine can implement it without touching callers.

## Local language model (`src/llm/`)

The assistant's LLM runs in llama.cpp's `llama-server`, managed like the
ZONOS3-Mini server; the agent that talks to it is `cs-agent`.

- `llm::registry`: `LLM_MODELS` (Gemma 4 12B it Q4_K_M, the default, and
  Qwen3.5 9B Q4_K_M), one pinned GGUF each under `models/llm/`, with context
  size, approximate memory and sampling settings (from the trial of
  2026-11-20).
- `llm::runtime`: `runtimes/llama/` from the pinned official release archive
  (`LLAMA_ASSETS`, macOS arm64 only so far): downloaded with
  `ModelStore::ensure_url` (resumable, SHA-256 checked before reading), then
  only `llama-server`, `LICENSE` and the shared libraries are extracted, with
  path traversal, absolute paths, nested folders, hard links and escaping
  symlinks refused; library symlinks become copies.
- `llm::server`: free loopback port, random key (`LLAMA_API_KEY`), flags
  `--ctx-size <model> -np 1 --jinja -ngl 999 -fa on (off on Windows) --cache-ram 0
  --ctx-checkpoints 8 --no-webui --offline`, `/health` wait (503 while
  loading), kill on shutdown/drop, restart if dead, idle unload (5 min).

```rust
impl Engine {
    pub async fn list_llm_models(&self) -> Vec<LlmModelInfo>;
    pub async fn llm_runtime_status(&self) -> LlmRuntimeInfo;
    pub async fn install_llm_model(&self, id: &str, progress: &(dyn Fn(LlmModelProgress) + Send + Sync),
                                   cancel: &CancellationToken) -> Result<()>;  // runtime if missing, then the model
    pub async fn remove_llm_model(&self, id: &str) -> Result<()>;
    pub async fn select_llm_model(&self, id: &str) -> Result<&'static LlmModel>;
    pub fn restore_llm_model(&self, saved: Option<&str>) -> &'static LlmModel; // blocking
    pub fn active_llm_model(&self) -> &'static LlmModel;
    pub async fn llm_session(&self) -> Result<LlmSession>;  // hold for ONE request
    pub async fn unload_llm(&self, reason: UnloadReason);
    pub async fn llm_loaded(&self) -> bool;
    pub fn set_residency_listener(&self, f: ResidencyListener);
    pub fn set_llm_idle_timeout(&self, d: Duration);
}
```

**Memory rule.** At most one TTS model; the LLM never next to OmniVoice
(Gemma 8 to 9.5 GB + OmniVoice 2 to 4 GB do not fit 16 GB); the LLM may sit
next to ZONOS3-Mini and the speech-to-text model. `llm_session` stops
OmniVoice first (after its request in flight), a request with OmniVoice
stops the LLM first (after the session in flight). Every change is a
`ResidencyEvent` (`llm-loading`, `llm-ready`, `llm-unloaded` with a reason,
`llm-load-failed`, `tts-unloaded`).

**Development shortcuts** (no 7 GB download): `CLONE_STUDIO_LLAMA_DIR` names a
folder holding the pinned archive (hash-checked) or an extracted release (up
to two levels down, e.g. `~/Dev/llm-trial/downloads/llama-b12588`);
`CLONE_STUDIO_LLM_MODEL_DIR` a folder (or one level below it) holding the
model file with its pinned name and size, which is hard-linked into
`models/llm/` (copied across volumes). For the shortcut the size is checked,
not the hash.

## Models

`ModelId::ALL` = OmniVoice, ZONOS3-Mini. A voice belongs to the model that
created it: `voice.json` records `model`, and the profile file differs
(`voice.pt` for OmniVoice, `voice.npy` for ZONOS3-Mini, a float32 [192]
speaker embedding).

- **OmniVoice**: installed on demand by `install_model(Omnivoice)` (Python env + weights). Needs a transcript.
- **ZONOS3-Mini**: the setup wizard and `install_model(Zonos3Mini)` copy the native runtime
  (`zonos3-server`, `spk-encoder-cli`, ggml libraries) into
  `<root>/runtimes/zonos3-mini/`, then fetches `gguf/backbone-ptq.gguf`,
  `gguf/zac-keep2.gguf` and `gguf/spk-encoder.gguf` (1.16 GB, pinned commit,
  SHA-256 checked after download, resumable) into `<root>/models/zonos3-mini/`.
  **Stopgap**: no prebuilt runtime exists to download; the runtime comes
  from the build directory in `EngineOptions::zonos3_build_dir` or
  `CLONE_STUDIO_ZONOS3_BUILD`, else the install fails with `RuntimeInstall`.
  No transcript: cloning resamples the reference to 44.1 kHz, writes it as a
  `.npy` (so no ffmpeg) and runs `spk-encoder-cli` (about 2.5 s). Generation
  posts to `zonos3-server` on 127.0.0.1 (random port and access token) and
  writes a 44.1 kHz WAV.
- **Manifest models** (`tts_models/`, `tts-models/<id>/`): run by `host.py` and the model's
  `adapter.py` in its own uv environment. A manifest may split its files by language
  (`language = "fr"`) and by variant (`variant = "cloning"` / `"presets"`), and mark gated
  Hugging Face files (`gated = true`, with `[gate]`: upstream's terms and page). An install takes
  [`Engine::planned_selection`]: the languages already installed, the preferred ones
  (`set_install_preferences`: the assistant's and the interface's, the wizard's) and any asked
  (`install_model_languages`), and the cloning parts when they are not gated or a Hugging Face
  token is set; files outside the selection are removed; `.complete` records the selection (JSON)
  and the SHA-256 resolved at install for a gated file the Hub hides without a token
  (`ModelStore::resolve_sha256`: the tree listing at the pinned revision, size checked). The
  token goes, as `Authorization: Bearer`, only to the Hub's own address
  (`ModelStore::may_carry_token`) on the first request; the CDN redirect is followed without it;
  401/403 are `HfAccess` (token missing, refused, terms not accepted).
- **Pocket TTS** (`pocket-tts`, Kyutai, pocket-tts 4.0.1, CPU): one 6-layer model per language
  (en, fr, de, es, it, pt, nl), 219,029,196 bytes each, from `kyutai/pocket-tts-without-voice-cloning`
  (public, voice encoder zeroed: ready-made voices only) or `kyutai/pocket-tts` (gated, with the
  encoder: cloning too), its tokenizer, and 27 voice states per language (165 MB): about 384 MB per
  language plus a 764 MB environment (Python 3.14 measured; 3.12 managed). Smoke run of 2026-11-27
  (host.py and the adapter, offline, files linked from the Hugging Face cache): load 15.7 s cold;
  4.4 s of French in 1.44 s, then 1.84 s in 0.26 s; a clone from that output in 0.21 s (2.6 MB
  state) and 3.36 s with it in 0.44 s; physical footprint 0.35 GB loaded, 0.83 GB after a
  sentence, 1.08 GB after a clone. Not heard and not read back by a speech-to-text model yet:
  `examples/tts_smoke.rs pocket-tts` does it, with the app closed (`SMOKE_HF_TOKEN` for cloning,
  `CLONE_STUDIO_TTS_MODEL_DIR=~/.cache/huggingface/hub` to link the cached files).
- **One model in memory**: every clone, generation and preload first makes
  its model the active one; switching shuts the OmniVoice sidecar down or
  kills the ZONOS server, after waiting for requests in flight.

## Wiring into Tauri commands

| api.ts | engine |
|---|---|
| `getAppState().setup` | `engine.setup_status().await` |
| list of voices | `engine.list_voices().await` (return `Vec<VoiceMeta>` as is) |
| `runSetup` | `engine.run_setup(&\|p\| emit("setup://progress", p), &token).await` |
| `cancelSetup` | `token.cancel()` (keep a `CancellationToken` in state; make a new one per run) |
| `listModels()` | `engine.list_models().await` (return `Vec<ModelInfo>` as is) |
| `installModel(id)` | `engine.install_model(id, &\|p\| emit("model://progress", p), &token).await`, then `list_models()`; map `Cancelled` to `'cancelled'` |
| `cancelModelInstall` | `token.cancel()` (one token per install, like setup) |
| `createVoice(name, lang, {kind: 'script', text}, model)` | `engine.clone_voice_from_recording(name, lang, model, &reference_wav, samples_16k, script_text, &\|p\| emit("voice://progress", p))` -> `VoiceMeta` (`refTextSource` `whisper` or `script`) |
| `createVoice(name, lang, {kind: 'transcript', text}, model)` | `engine.clone_voice(name, lang, model, &reference_wav, Some(text), &cb)` -> `VoiceMeta` (`refTextSource` `confirmed`) |
| `createVoice(name, lang, null, model)` | `engine.clone_voice(name, lang, model, &reference_wav, None, &cb)` (model without transcript; `TranscriptRequired` otherwise) |
| rename a voice | `engine.rename_voice(id, name)` -> `VoiceMeta` |
| `deleteVoice(id)` | `engine.remove_voice(id)` |
| `transcribeDictation`, `transcribeReference` | `engine.transcribe(samples_16k, Some(lang))` -> `Transcription` |
| `listSttModels`, `installSttModel`, `removeSttModel`, `selectSttModel` | `engine.list_stt_models()`, `install_stt_model(id, &\|p\| emit("stt-model://progress", p), &token)`, `remove_stt_model(id)`, `select_stt_model(id)` (then save the id) |
| `generateSpeech(voiceId, text)` | `engine.generate_speech(voice_id, text, &generated_wav, GenerateOptions::default(), &cb)`; `GenerateInfo::model` is `GeneratedClip.model` |
| studio opens on a voice | `engine.preload_voice(voice_id, &\|_\| {})` (or `preload_tts(model, ..)`) |
| `importReferenceFromVideo(url, start, end)` | `engine.import_video_audio(url, start, end, &\|p\| emit("import://progress", p), &token)` -> mono samples; build a `Clip`, `trim_silence` as for a recording, store in `reference` |
| `cancelImport` | `token.cancel()` (one token per import, like setup) |
| app start | `engine.start_download_memory(cap)`, `engine.restore_stt_model(settings.stt_model_id)` |
| app exit | `engine.shutdown().await` (no separate `unload_stt` needed) |

Things to know:

- Root: the Tauri app data directory (`app.path().app_data_dir()`, on macOS
  `~/Library/Application Support/com.clonestudio.app`).
- The reference must be written to a WAV file first (cs-audio does it); pass
  the 16 kHz mono samples of the same recording for Whisper. Keep it under
  20 s: with an explicit transcript OmniVoice does not trim long references.
- The generated WAV is mono 16-bit at `GenerateInfo::sample_rate`: 24 kHz
  for OmniVoice, 44.1 kHz for ZONOS3-Mini. Load it with cs-audio.
- The first voice request starts Python (`starting-engine`) and loads the
  model (`loading-model`): about 15 s cold, 6 to 8 s warm on an M2 Pro.
  Call `preload_tts` when the studio opens to hide it.
- Requests are serialised; a second `generate` waits for the first.
- Dropping a request future does not cancel the Python work; its late result
  is discarded. There is no cancel for a running generation.
- Call `engine.shutdown().await` on app exit: it stops the sidecar and frees
  the speech-to-text model. ggml's Metal backend aborts the process at exit
  (`GGML_ASSERT([rsets->data count] == 0)`) if a model is still loaded
  (checked with transcribe.cpp for both families).
  Dropping the `Engine` kills the sidecar too; if the app is killed, the
  sidecar exits when its stdin closes.
- `generate_speech` takes the language from the voice; dictation
  (`transcribe`) still takes the language the user picked.
- After a sidecar crash the request fails with `SidecarCrashed` and the next
  request starts a fresh process (model reloaded automatically).
- `Transcriber` keeps the active model loaded; `unload_stt` frees it.
  transcribe.cpp maps the weights from the file (page cache the OS can
  reclaim) where the device can use host memory (CPU, Metal on Apple
  silicon). On this M2 Pro the default loaded in 3.8 s the first time
  (cold cache, heavy swapping), then 0.17 s; Parakeet v3 in 0.08 s, then
  0.02 s.
- Logs: pass `EngineOptions::log` to route sidecar stderr somewhere visible.
  transcribe.cpp and ggml logs go to the `log` crate (target
  `transcribe_cpp`).
- Diagnostics: `CS_SIDECAR_FAIL_DEVICES=mps` in the app's environment makes
  the sidecar treat MPS as broken, to exercise the CPU fallback.

## On-disk layout (under the root)

```
bin/uv                       only if uv had to be downloaded (pinned 0.11.28, sha256-checked)
bin/yt-dlp                   only if no yt-dlp >= 2025.11.12 was found (pinned 2026.08.19, sha256-checked)
cache/media/                 audio of the last 3 videos imported (<id>.m4a + <id>.json); wiped at app start
cache/yt-dlp/                yt-dlp's own cache (--cache-dir)
python/                      uv-managed CPython 3.12, only if no compatible Python was installed (UV_PYTHON_INSTALL_DIR)
cache/uv/                    uv download cache (UV_CACHE_DIR); can be deleted after setup
cache/{huggingface,torch,xdg,matplotlib,numba}/   cache dirs given to the sidecar (normally empty)
sidecar/pyproject.toml       embedded project (from crates/engine/sidecar/)
sidecar/uv.lock
sidecar/server.py            rewritten before every sidecar start
sidecar/.venv/               the environment (UV_PROJECT_ENVIRONMENT)
sidecar/.installed           lines: sha256(pyproject, lock, Python range, OS/arch), interpreter path, version, origin
models/omnivoice/            k2-fsa/OmniVoice @ c5fdb5cc (3.27 GB) + .manifest.json
models/whisper/ggml-*.bin    Whisper models, one pinned file each (optional); a .manifest.json left by earlier versions is ignored
models/nemotron/*.gguf       Nemotron 3.5 ASR Streaming 0.6B Q8_0 (default, 751 MB)
models/qwen3-asr/*.gguf      Qwen3-ASR 0.6B or 1.7B Q8_0 (850 MB or 2.19 GB)
models/cohere/*.gguf         Cohere Transcribe 2B March 2026 Q8_0 (2.41 GB)
models/granite/*.gguf        IBM Granite Speech 4.1 2B Q8_0 (2.56 GB)
models/canary-qwen/*.gguf    NVIDIA Canary-Qwen 2.5B Q8_0 (2.80 GB)
models/parakeet/*.gguf       Parakeet models (transcribe.cpp GGUF), one pinned file each
models/voxtral/*.gguf        Voxtral Mini 3B 2507 Q4_K_M (transcribe.cpp GGUF; optional)
models/cleaners/deepfilternet3/DeepFilterNet3_onnx.tar.gz   the reference denoiser's model (7,983,136 B)
voices/<id>/voice.pt         OmniVoice VoiceClonePrompt
voices/<id>/voice.json       VoiceMeta (camelCase JSON)
voices/.staging-*/           a voice being created (removed on failure; leftovers >1 h old cleaned)
```

### Voice store

`voices::VoiceStore` (also `engine.voices()`): one folder per voice, named by
its id. Creation runs OmniVoice into a hidden `voices/.staging-<id>-<nonce>/`
folder, writes `voice.json` there, then renames the folder to `voices/<id>/`;
a failure or crash before that leaves nothing `list_voices` returns. A folder
is a voice only if its name is a safe id, it holds `voice.pt`, and its
`voice.json` parses as `VoiceMeta` with the same `id`; anything else (for
example the pre-store `voices/<lang>/` layout, stray files, dot folders) is
ignored. `list_voices` sorts by `createdUnix` then id, newest first (ids
start with the creation time in milliseconds). Names are validated before any
work: `normalize_voice_name` trims and rejects empty, longer than 80
characters, or containing control characters; duplicates are allowed.

The legacy methods use the same store with id = language and name =
language, so a voice made through `create_voice_from_recording(language, ..)`
also appears in `list_voices`.

### Python environment

Supported interpreters: `PYTHON_RANGE = ">=3.10, <3.14"` (also the
`requires-python` of `sidecar/pyproject.toml`; a test keeps them equal). The
floor is omnivoice 0.2.1's `requires-python`; the ceiling is torch 2.8.0 and
torchaudio 2.8.0, whose last wheels are cp313. The lock forks for 3.10 (e.g.
transformers 5.20.2 there, 5.23.0 on 3.11+); installs and imports were checked
on 3.10, 3.11, 3.12 and 3.13 on macOS arm64.

Setup (`PythonEnv::ensure`, step `python-env`) picks the interpreter itself and
then runs `uv sync --frozen --compile-bytecode --python <path>` with downloads
disabled:

1. `uv python find --system --python-preference only-system "<range>"`: any
   installed Python in range (Homebrew, python.org, pyenv versions, distro;
   the Windows registry on Windows). The search PATH is the app's PATH plus
   `/opt/homebrew/bin`, `/usr/local/bin`, `~/.local/bin`, `~/.pyenv/versions/*/bin`
   and `/Library/Frameworks/Python.framework/Versions/*/bin`, because a macOS
   GUI app only gets `/usr/bin:/bin:/usr/sbin:/sbin`. `/usr/bin` is dropped on
   macOS: its python3 is Apple's 3.9 and, without the Command Line Tools, a
   stub that opens an install dialog. Pythons uv installed for the user in
   `~/.local/share/uv` are not seen.
2. A uv-managed Python already in `<root>/python` from an earlier setup.
3. Otherwise `uv python install --no-bin --no-registry 3.12` into
   `<root>/python`.

The log line `Using Python <version> at <path> (found on this system |
downloaded earlier by Clone Studio | downloaded by Clone Studio)` is emitted
as a `python-env` progress message. When the env is already ready, `ensure`
logs `Python environment ready (Python <version> at <path>, <origin>)`.

`is_ready()` is offline and cheap: the first line of `.installed` must equal
the embedded project hash, `.venv/bin/python` must resolve (it is a symlink to
the base interpreter on Unix, so it dangles once that Python is uninstalled),
and the `home` directory named in `.venv/pyvenv.cfg` must exist. A broken venv
therefore reports not ready, and `install_model(Omnivoice)` rebuilds it on whatever
interpreter is available, instead of the sidecar failing to start.
Note that an env built on Homebrew Python breaks when the user uninstalls
that formula; `getAppState` then shows `pythonEnvReady: false` until OmniVoice is installed again.

uv environment: `UV_PYTHON_INSTALL_DIR`, `UV_CACHE_DIR`,
`UV_PROJECT_ENVIRONMENT` as above, `UV_NO_CONFIG=1` (ignore the user's
uv.toml), `UV_LINK_MODE=clone` (macOS) or `hardlink`, and `VIRTUAL_ENV`,
`CONDA_PREFIX`, `PYTHONHOME`, `PYTHONPATH`, `UV_PYTHON`, `UV_SYSTEM_PYTHON`,
... removed. Nothing is written outside the root (checked: `~/.cache/uv`
and `~/.local/share/uv` untouched by a from-scratch install).

### Models

A model is ready when its manifest names the pinned revision and every
listed file exists with the listed size. Downloads use `<file>.part` and an
atomic rename. On macOS the venv files are APFS clones of the cache, so `du`
counts torch twice but the disk does not.

## Reference from a video

`media::MediaImporter` (also `engine.media()`), Tauri-free and independent of
cs-audio. `import_range(url, start, end, progress, cancel)` returns
`ImportedAudio { samples, sample_rate, video_id, title, video_duration_secs,
format, downloaded, file_bytes, download_secs, decode_secs }`: mono `f32` at
the file's rate (44.1 kHz for YouTube's AAC), not trimmed. Imports run one at
a time. Progress: `preparing` (finding yt-dlp, probing, cache lookup),
`downloading` (byte counters), `extracting` (decoding).

- **Links** (`media::parse_youtube_url`, pure): https only (a link without a
  scheme is read as https), hosts `youtube.com` and its subdomains,
  `youtu.be`, `youtube-nocookie.com`, `www.youtube-nocookie.com`; paths
  `/watch?v=`, `youtu.be/<id>`, `/shorts/<id>`, `/embed/<id>`; no user info,
  no port but 443, an 11-character `[A-Za-z0-9_-]` id. yt-dlp only ever gets
  `https://www.youtube.com/watch?v=<id>` rebuilt from the id, after `--`.
- **Ranges** (`media::validate_range`): 3 to 20 s (1 ms slack), start >= 0,
  end at most 1 s past YouTube's whole-second duration. Checked before
  anything runs and again once the duration is known. Errors are full
  sentences ("The selection ends at 3:20 but the video is 2:45 long.").
- **yt-dlp**: `EngineOptions::yt_dlp_path`, else the app's PATH plus
  `~/.local/bin`, `~/.deno/bin`, `/opt/homebrew/bin`, `/usr/local/bin`,
  `/usr/bin`, `/snap/bin` (WinGet links and scoop shims on Windows), else
  `<root>/bin/yt-dlp`, else the pinned standalone release from GitHub,
  checked against the release's `SHA2-256SUMS`. Versions older than
  2025.11.12 are skipped. Runs get an argument vector (no shell),
  `--ignore-config --no-playlist --cache-dir <root>/cache/yt-dlp --fixup never`,
  `PYTHONUTF8=1`, the extended PATH (so yt-dlp finds deno or node for
  YouTube's JavaScript challenges), their own process group (Unix), no
  console window (Windows).
- **Probe, then one format**: `--dump-single-json` gives the duration, live
  status and formats. Live, upcoming and just-ended streams and videos over
  4 hours are refused. The format is chosen in Rust: the last (yt-dlp's best)
  audio-only AAC in M4A/MP4 over plain HTTPS, not the `-drc` variant if
  another exists; else the lowest-resolution muxed MP4 with AAC (format 18);
  Opus/WebM only is refused with a clear message (written before the
  decoder read Opus: it now does, see below, so these formats could be
  accepted later). The download reuses the probe JSON (`--load-info-json`, no
  second extraction) with `-f <id>`, `--progress-template` lines
  `cs-progress <done> <total> <estimate>` on stdout, into `<id>.<ext>.part`,
  renamed when complete; then `<id>.json` is written, which marks it cached.
- **Kill**: on cancel, on a stall (60 s without new bytes; 90 s without
  output for the probe) and on drop, the whole process group is killed
  (SIGKILL), so nothing yt-dlp spawned survives.
- **Cache**: a second range of a cached video runs no yt-dlp at all. After
  each download only the 3 most recently used videos are kept and stray
  partial files removed; the app wipes the cache at start.
- **Decoding** (`media::decode_range`, blocking): symphonia 0.6 (every
  format listed under "Reference from a file"), seeking to 0.5 s before the start and dropping samples by packet
  timestamp, then averaging the channels. symphonia ignores MP4 edit lists,
  so the encoder delay is read from `elst` or, for Apple encoders, the
  `iTunSMPB` tag; YouTube's DASH M4A files (fragmented, `moof`) have neither,
  so no shift is applied (as ffmpeg does). Measured: a click in an
  `afconvert` M4A/MP4 lands within 0.9 ms; on a real YouTube file, seeking
  and decoding from the start agree at lag 0 (residual -56 to -67 dB, from
  AAC noise substitution) and a 15 s range decodes in about 15 to 25 ms
  instead of up to 330 ms.

```sh
cargo test -p cs-engine media                                      # no network
cargo test -p cs-engine --release media::tests::real_youtube_import -- --ignored --nocapture
CS_MEDIA_FILE=<cached .m4a> cargo test -p cs-engine --release seek_matches_linear -- --ignored --nocapture
```

`real_youtube_import` downloads the audio of Big Buck Bunny (Blender
Foundation, CC BY 3.0, `aqz-KE-bpKQ`, ~10 MB); `CS_MEDIA_OUT=<dir>` keeps the
cache and a WAV of the first range there.

## Reference from a file

`media::probe_audio_file(path)` and `media::import_file_range(path, start,
end, cancel)` (also `Engine::probe_audio_file`, `import_file_audio`,
`preview_file_audio`), blocking, the same decoder as the video import:

- **Probe** without decoding: duration from the track header (`duration` in
  its time base, else frame count), else from the packets' timestamps read
  without decoding (MP3 without a Xing header, some Ogg files); rate,
  channels, codec name, whether there is a video track. Refused: not
  absolute, missing (`AudioFileMissing`), empty, over 4 GB
  (`AudioFileTooLarge`, before anything is read), over 4 h
  (`AudioFileTooLong`), a format or codec that cannot be decoded
  (`UnsupportedAudioFile`, naming the file, AMR and WMA recognised by their
  magic or extension, and listing what can be read).
- **Range**: 3 to 20 s inside the file (`validate_range_in(.., "file")`),
  then only that range is decoded (seek to 0.5 s before it, or from the
  start for a file without an index, with cancellation checked every 256
  packets); mono at the file's rate. A one-hour 48 kHz WAV yields a range
  near its end in milliseconds (test `a_range_near_the_end_of_a_long_file`).
- **Formats** (pure Rust): symphonia 0.6 readers `isomp4` (MP4, M4A, MOV,
  3GP), `mkv` (MKV, WebM), `ogg`, `wav`, `aiff`, `caf`, plus raw MP3 and FLAC
  streams; codecs `aac` (AAC-LC), `mp3` (also MP1/MP2 off), `flac`,
  `vorbis`, `pcm`, `adpcm`, `alac`; Opus from `symphonia-opus` 0.1.3
  (MPL-2.0, `forbid(unsafe_code)`, passes the RFC 8251 conformance vectors),
  registered at the fallback tier. Not decoded: AMR-NB/WB (no pure-Rust
  decoder; iPhone and Android voice memos are AAC in M4A, which works, but
  some 3GP voice notes are AMR), HE-AAC's SBR (decoded as AAC-LC at half
  the bandwidth), AC-3/E-AC-3, DTS, WMA, Speex, WavPack, Monkey's Audio.
  Licences: symphonia and symphonia-opus are MPL-2.0 (file-level copyleft,
  fine in an Apache-2.0 app as long as their own files stay MPL). Patents:
  MP3's expired in 2017; FLAC, Vorbis, Opus and PCM are royalty-free; AAC
  (and ALAC's container) may still be covered by a patent pool (Via LA) for
  a distributed product in some countries. The AAC decoder was already
  shipped for the YouTube import, so this change does not add that
  question, but it must be checked before commercial distribution.
- Fixtures: `testdata/audio/` (see its README: one synthetic tone, made on
  the developer's machine); WAV, AIFF, CAF and AMR are built by the tests.

## Cleaning the reference

`clean/` holds the [`AudioCleaner`](src/clean/mod.rs) trait (mono `f32` in,
same length and rate out, aligned, progress, cancellation; `install` through
`ModelStore`, files under `AudioCleaner::dir`, `models/cleaners/<id>/`),
`registered_cleaners()`, and `run_chain`, which runs every installed cleaner
in order and returns the `CleaningRecord` (stages, seconds) kept in
`voice.json` (`cleaning`). The engine exposes `list_cleaners`,
`install_cleaner`, `remove_cleaner`, `clean_audio` (one at a time) and
`register_cleaner` (tests, development). `clean::test_double::TestCleaner`
(a zero-phase high-pass and a gate, behind `cfg(test)` or the
`test-cleaner` feature) exists only for tests.

### DeepFilterNet 3 (`clean/deepfilter.rs`)

The one registered cleaner: a speech denoiser, `removes: [noise]`. It
reduces steady and non-speech background, and music only when it is quiet
under the voice. It is not a source separator: loud music and a second
speaker stay.

- **In process**: upstream's libDF (`deep_filter`, git pin to the v0.5.6
  commit `978576aa`, default features off, feature `tract`) on the tract
  ONNX runtime (0.19, pure Rust, CPU). The crates.io release (0.2.5, 2022)
  has no inference; upstream has had no code commit since 2024-09 (one
  README commit in 2026-11), so the pin is the release. 69 crates added,
  all MIT/Apache-2.0 or more permissive (Zlib, CC0, Unlicense); no C code,
  so nothing shares symbols with transcribe.cpp's ggml. Build: about a
  minute of CPU added to a clean build.
- **Model**: `DeepFilterNet3_onnx.tar.gz` from
  `raw.githubusercontent.com/Rikorose/DeepFilterNet/978576aa…/models/`,
  7,983,136 B, SHA-256 `c94d91f7…cb63616`, MIT or Apache-2.0 (code and
  weights), downloaded with `ModelStore::ensure_url` (resumable, checked).
  `CLONE_STUDIO_DEEPFILTER_MODEL` names a local copy to install from
  instead (size and hash checked, then copied). Loaded for each clean (0.1
  s) and dropped after it.
- **Pipeline** (`denoise`): resample to 48 kHz (`zonos::audio::resample`),
  pad the end by the delay, lift hops quieter than libDF's skip threshold
  (mean square < 1e-7, about -70 dBFS: libDF returns before advancing its
  buffers on such a hop, which would shift the audio around it) with a
  -64 dBFS dither, filter in 480-sample hops, cut the delay off the front
  (960 - 480 + 2 × 480 = 1440 samples, upstream's own `-D` formula),
  resample back, cut to the input's length, then `match_level`: the
  speech level (frames within 30 dB of the cleaned clip's loud ones) set
  to the input's over the same frames, within ±6 dB, and the peak kept
  under the input's own peak or -1 dBFS, whichever is higher, never above
  -0.01 dBFS. Floats throughout.
- **Settings** (`DfSettings::CONSERVATIVE`): attenuation limit 24 dB, the
  `deep-filter` binary's thresholds (-15, 35, 35), no post-filter. Why: see
  `ATTEN_LIM_DB`; libDF's library thresholds (-10, 30, 20) measured worse
  on the voice.
- **Measured** (`examples/deepfilter_check.rs`, M2 Pro, the user's 15.7 s
  excerpt, the trial's definitions; its numbers for the trial's own files
  reproduce RESULTS.md): 0.95 s including the model load, length equal,
  lag 0; between words -41.4 → -57.6 dB (the trial's unlimited binary:
  -61.1); at most 0.30 dB taken from any band under speech; speech level
  within 0.01 dB of the original; peak -1.11 dBFS (input -1.10); the
  excerpt normalised to 0 dBFS comes out at -0.012 dBFS, nothing at full
  scale. Under the loud-music variant: -22.6 → -43.7 dB between words, 1.5
  dB taken from 1 to 3 kHz under speech.
- **Tests** without the model: a delay line of the network's figures
  stands in for it (length and rate for any length and rate, an impulse
  at its sample, a sine's phase, level matching, no clipping, quiet hops,
  cancel), install from a local server and from a dev copy, corrupt
  download. With it: `real_model_keeps_length_alignment_and_headroom`
  (`#[ignore]`, `CLONE_STUDIO_DEEPFILTER_MODEL` and `CS_DEEPFILTER_TEST_WAV`).

## Loudness (`loudness.rs`)

Every voice is brought to −18 LUFS (BS.1770-4 integrated, gated), peaks at
most −1 dBFS through a look-ahead limiter (2 ms ahead, 60 ms release, never
clipping). Two places, one target:

- **Reference**: `clone_checked` clones from a normalised copy of every
  reference (gain bounded to ±20 dB; a take that needs more is `weak`);
  `voice.json` `referenceLevel {measuredLufs, gainDb, weak}`.
- **Output**: `generate_speech` applies one gain per voice after the model
  wrote the file: `outputLevel {measuredLufs, gainDb, seconds, params,
  measuredUnix}` measured on the voice's own first sentences (provisional
  from 2 s, final from 8 s, applied from the next sentence), plus the
  voice's `volume` tuning. `params` holds the values of the model
  parameters marked `affects_output`; another value is measured again.

`cargo run -p cs-engine --example loudness_report -- <data dir>` prints the
loudness of the generated audio by voice (read-only). On 2026-11-26: 17
voices from −37.7 to −16.1 LUFS.

## Model parameters (`model_params.rs`)

A model declares what the user may set (`ModelParam`); built-ins in this
module, manifest models in `manifest.toml`:

```toml
[[parameters]]
key = "exaggeration"
labels = { en = "Expressiveness", fr = "Expressivité" }
help = "…"
type = "number"      # or "choice" (options = [{value, labels, help}]) or "bool"
min = 0.3
max = 0.8
step = 0.05
default = 0.5
affectsOutput = true # the output gain is measured again for another value
verified = false
# arg = "exaggeration"  (the adapter's keyword, default: key)
```

The host sets the values (`Engine::set_model_values`); `generate_speech`
maps them: OmniVoice's `profile` to its steps and guidance
(`omnivoice_request`), a manifest model's to `generate(**params)`. One
value per model, for every use; a caller's explicit `GenerateOptions` win.

## Sidecar protocol

The sidecar is `python -I <root>/sidecar/server.py`, environment
`HF_HUB_OFFLINE=1`, `TRANSFORMERS_OFFLINE=1`, `HF_DATASETS_OFFLINE=1`,
`PYTORCH_ENABLE_MPS_FALLBACK=1`, caches pointed under `<root>/cache/`.
JSON, one object per line, UTF-8. stdout carries only protocol lines: the
server duplicates the real stdout to a private fd at startup and points fd 1
at stderr, so prints from Python or native libraries cannot corrupt it.
stderr is free-form log text, forwarded line by line to the log sink (the last
lines are attached to crash errors). Non-JSON lines on stdout are logged and
ignored.

On start the server sends `{"type":"hello","protocol":1,"pid":..,"python":".."}`.
Then each request `{"id":N,"op":"...",...}` gets zero or more
`{"type":"progress","id":N,"stage":"loading-model|cloning|generating","message":..}`
and exactly one of `{"type":"result","id":N,"result":{..}}` or
`{"type":"error","id":N,"kind":"..","message":".."}`. The Rust side sends one
request at a time and ignores messages for other ids.

| op | params | result |
|---|---|---|
| `load` | `model_dir`, `device` (`auto`/`cuda`/`mps`/`cpu`) | `LoadInfo` |
| `create_voice` | `ref_audio`, `ref_text` (non-empty, never ASR), `output` | `{ref_text, ref_secs, elapsed_secs}` |
| `generate` | `text`, `language`, `voice`, `output`, `num_step?`, `speed?`, `guidance_scale?` | `GenerateInfo` |
| `design` | `text`, `language`, `instruct` (OmniVoice voice-design items), `seed` (0 to 2^32−1; seeds random, NumPy, torch first), `output`, `num_step?`, `guidance_scale?` | `GenerateInfo` |
| `unload` | | `{}` |
| `ping` | | `{}` |
| `shutdown` | | `{}`, then exit |

`load` with `auto` tries `cuda:0` (float16), then `mps` (float16), then `cpu`
(float32); a device is kept only if the weights load **and** a 4-step warm-up
generation returns finite audio. Failures are listed in `fallbacks`. The Rust
side sends `load` lazily before the first `create_voice` or `generate`.

The server exits as soon as stdin closes, even mid-generation (a reader thread
calls `os._exit`), so it never outlives its parent.

## End-to-end example

`examples/e2e.rs` runs setup in the given root, synthesises two French
references with `say -v Thomas` and `say -v Amélie`, clones them as two
voices (Whisper transcripts), generates a ~10 s sentence with each voice at
each `--steps` value, transcribes every output with Whisper to compute a word
error rate, and ends with `engine.shutdown()`. Options: `--root`, `--out`, `--device`,
`--lang`, `--ref`/`--ref-text`, `--text`, `--steps 32,16`, `--restart`
(measure a warm process restart).

## Reference edges (models that continue from the reference)

OmniVoice and Qwen3-TTS Base continue from their reference (audio and
transcript), so a reference cut mid-sound makes generated speech start
with the end of that sound. `reference_edges::prepare_for_continuation` runs
at clone time for those models. It ends the reference at its last pause in
the last 3 s (≥ 120 ms under -35 dB re. the loud frames), else at the latest
word gap (≥ 60 ms under -20 dB), never under 3 s; it fades the edges over
10 ms and appends 250 ms of silence. When it cut the end, the user's
transcript is cut to the words the speech-to-text model hears in what is
left. Measurements: `examples/reference_end.rs` (how a range ends: on the
user's note the 10.0 s cut fell at -15.7 dB, mid-word) and
`examples/onset_report.rs` (the start of generated clips: no click, about
100 ms of digital silence before the speech). `examples/omnivoice_onset.rs`
compares the fast and normal profiles; it is still to be run, with the app
closed.
