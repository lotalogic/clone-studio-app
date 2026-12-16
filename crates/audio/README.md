# cs-audio

Audio I/O for Clone Studio, built on `cpal` (0.18) with no Tauri dependency:
device listing, microphone monitoring and recording with level metering,
playback, WAV encode/decode and resampling (`rubato`, FFT), voice activity
detection and acoustic echo cancellation (WebRTC AEC3 through `sonora`, pure
Rust) for hands-free listening.

```sh
cargo test -p cs-audio                       # no hardware needed
cargo test -p cs-audio -- --ignored          # needs a mic and speakers
cargo run -p cs-audio --example audio_check  # VU meter, record 3 s, play back, test tone
```

## API

```rust
// Devices. `None` as a device id always means the system default.
pub fn list_input_devices() -> Result<Vec<DeviceInfo>>;
pub fn list_output_devices() -> Result<Vec<DeviceInfo>>;
pub struct DeviceInfo { pub id: String, pub name: String, pub is_default: bool } // serde camelCase

// Clips: mono f32.
pub struct Clip { pub samples: Vec<f32>, pub sample_rate: u32 }
impl Clip {
    pub fn new(samples: Vec<f32>, sample_rate: u32) -> Clip;
    pub fn duration_secs(&self) -> f32;
    pub fn is_empty(&self) -> bool;
    pub fn resample(&self, target_rate: u32) -> Result<Clip>;  // e.g. 16_000 for Whisper
    pub fn to_wav_bytes(&self) -> Result<Vec<u8>>;             // mono PCM16
    pub fn save_wav(&self, path: impl AsRef<Path>) -> Result<()>;
    pub fn from_wav_bytes(bytes: &[u8]) -> Result<Clip>;       // any int/float WAV, down-mixed
    pub fn load_wav(path: impl AsRef<Path>) -> Result<Clip>;
}
pub fn test_tone() -> Clip;                                    // 1 s chime, 48 kHz, peak ~-9 dBFS
pub fn downmix(interleaved: &[f32], channels: usize) -> Vec<f32>;

// Trimming the dead time around a reference take.
impl Clip {
    pub fn trim_silence(&self, opts: &TrimOptions) -> Trimmed;
}
pub struct TrimOptions {                                       // Default: 0.2, 0.25, 0.1, 0.005
    pub margin_start_secs: f32, pub margin_end_secs: f32,
    pub min_speech_secs: f32, pub fade_secs: f32,
}
pub struct Trimmed { pub clip: Clip, pub removed_start_secs: f32,
    pub removed_end_secs: f32, pub speech_found: bool }

// Levels.
pub struct Level { pub rms_db: f32, pub peak_db: f32, pub clipped: bool } // serde camelCase, dBFS in [-60, 0]

// Streams.
impl AudioEngine {                                             // Send + Sync, put it in an Arc
    pub fn new() -> Result<AudioEngine>;
    pub fn start_monitor(&self, input_id: Option<&str>, on_level: impl Fn(Level) + Send + 'static) -> Result<()>;
    pub fn stop_monitor(&self) -> Result<()>;
    pub fn start_recording(&self, input_id: Option<&str>, max_secs: f32,
        on_level: impl Fn(Level) + Send + 'static,
        on_auto_stop: impl FnOnce(Clip) + Send + 'static) -> Result<()>;
    pub fn stop_recording(&self) -> Result<Clip>;               // Err(NotRecording) if idle
    pub fn is_recording(&self) -> bool;
    pub fn play(&self, output_id: Option<&str>, clip: Clip, on_done: impl FnOnce() + Send + 'static) -> Result<()>;
    pub fn stop_playback(&self) -> Result<()>;
    pub fn start_listening(&self, input_id: Option<&str>, on_level: impl Fn(Level) + Send + 'static,
        events: Sender<ListenEvent>) -> Result<()>;            // Started / Samples { samples, captured } / Suspended / Ended / Failed
    pub fn stop_listening(&self) -> Result<()>;
    pub fn render_tap(&self) -> Arc<RenderTap>;                // a copy of what plays, for echo cancellation
}

// Echo cancellation (hands-free on loudspeakers).
pub struct RenderTap;                                          // set_enabled(bool), drain(&mut Vec<RenderBlock>)
pub struct RenderBlock { pub samples: Vec<f32>, pub sample_rate: u32, pub at: Instant }
pub trait EchoCanceller { fn render(&mut self, frame: &[f32]); fn capture(&mut self, frame: &mut [f32]); ... }
pub struct Aec3;                                               // WebRTC AEC3, new() / with_tuning(Aec3Tuning)
pub struct EchoPath;                                           // aligns render and capture by their stamps (16 kHz)
pub struct EchoCleaner;                                        // aec3(origin), start(rate), push_render(&[RenderBlock]),
                                                               // capture(&[f32], Instant) -> 16 kHz echo-free

// Hands-free: utterances in a live 16 kHz stream.
pub struct StreamResampler;                                    // new(from, to), push(&[f32]) -> Vec<f32>
pub trait SpeechScorer { fn score(&mut self, frame: &[f32]) -> f32; fn reset(&mut self); }
pub struct EnergyScorer;                                       // adaptive noise floor (tests, comparison)
pub struct VoiceDetector;                                      // new(VadOptions), feed(&[f32], &mut dyn SpeechScorer) -> Vec<VadEvent>
pub enum VadEvent { SpeechStarted, Utterance(Utterance), Discarded { voiced_secs: f32 } }
```

Errors are `AudioError` (`thiserror`). The ones callers should branch on:
`DeviceNotFound(id)` (saved device unplugged: retry with `None`),
`NoDefaultDevice`, `PermissionDenied`, `Busy` (monitor requested while
recording, or a second recording), `NotRecording`.

## Device ids

The id is the host's native id when it has one (CoreAudio UID such as
`coreaudio:BuiltInMicrophoneDevice`, WASAPI endpoint id, ALSA PCM name). These
survive reboots and renames, so persist them in settings. When a host gives no
id, or two devices share one, the id is `name:<device name>`, with `#2`, `#3`
appended to duplicates in enumeration order.

## Threading model

- `AudioEngine::new` spawns two threads. `cs-audio-engine` owns every cpal
  stream (they are `!Send` on some hosts). Each method sends it a command and
  blocks until it replies, which takes milliseconds (device enumeration and
  stream setup; `play` also resamples the clip). Calling the methods from a
  Tauri command, sync or async, is fine.
- Every callback (`on_level`, `on_auto_stop`, `on_done`) runs on a second
  thread, `cs-audio-notify`, one at a time and in order. Never on the
  realtime audio thread, and never on the engine thread, so a callback may
  call engine methods (for example `play` from `on_done`). Keep callbacks
  short, because a slow one delays the ones queued behind it. Emitting a Tauri
  event is fine.
- A level that was already queued can still arrive just after
  `stop_monitor`/`stop_recording` returns.
- Dropping the engine stops all streams. A pending `on_done` fires once
  more, and the engine thread is joined.

## Behaviour

- **Monitor**: one input stream. Calling `start_monitor` again replaces the
  callback, and also the stream if the device changed.
- **Recording** stores mono (channels averaged) at the device's native rate.
  The buffer is allocated up front for `max_secs`.
  - A monitor running on the same device is reused: the same stream keeps
    running, levels go to the recording's `on_level`, and when the recording
    ends the monitor resumes with its own callback.
  - A monitor running on another device is stopped and does not resume.
  - With no monitor, the input is closed when the recording ends.
  - `stop_monitor` during a recording only cancels the monitor's resumption.
- **Auto stop**: at `max_secs` the engine ends the recording and calls
  `on_auto_stop(clip)`. If `stop_recording` wins the race, it returns the clip
  and `on_auto_stop` is dropped without being called. If it loses, it returns
  `NotRecording` and the clip arrives through `on_auto_stop`. If the input
  device disappears mid-recording, `on_auto_stop` receives the partial clip.
- **Playback** resamples to the device's default rate and copies the mono
  signal to every channel. `play` returns once the stream is running.
  `on_done` fires exactly once, about 150 ms after the last sample (so the
  device buffer drains), or when the playback is stopped, replaced by
  another `play`, or its device fails. If `play` returns `Err`, `on_done` is
  never called.
- A monitor whose device disappears closes silently: levels stop arriving.
- **Listener** (hands-free): one subscriber gets mono samples at the device
  rate in ~20 ms messages on a channel, levels on its `on_level`. A
  recording, on any device, has precedence: the listener gets `Suspended`
  and nothing, then `Started` again when the recording ends (its device is
  reopened if the recording used another). A monitor on the same device
  shares the stream; a monitor started on another device, or a failing
  device, ends it with `Ended(reason)`. `stop_listening` releases the input
  unless a monitor or a recording uses it. Samples are never stored here.
  Each chunk carries `captured`, the host's capture time of its first
  sample (the callback's time minus the latency cpal reports).
- **Render tap**: while a consumer has enabled it, every output callback
  copies the mono samples it sends to the device into a lock-free
  single-producer ring (fixed atomics, no lock, no allocation, no wait in
  the callback; a block that does not fit is dropped and counted), with the
  time its first sample reaches the speaker. Disabled, it costs one atomic
  load per callback.

## Detecting utterances (hands-free)

`VoiceDetector` segments 32 ms frames (512 samples at 16 kHz) from their
speech probability, given by a `SpeechScorer` (the app: Silero VAD in
cs-engine; here, `EnergyScorer`). Defaults (`VadOptions`): start at p >= 0.5,
stay at p >= 0.35 (hysteresis), 250 ms of voiced frames before speech counts
(`SpeechStarted`; shorter is `Discarded`: clicks, coughs), 0.7 s of
trailing silence ends the utterance (shorter pauses stay inside it), 300 ms
of pre-roll before the first voiced frame, 200 ms kept after the last, cut
at 120 s (`truncated`). `end_wait_secs` is what the trailing silence cost.
`EnergyScorer`: high-passed frame power over a noise floor that falls fast,
rises slowly (0.6 dB/s), and jumps to a signal steady within 3 dB for 0.5 s
(a fan, a hum); SNR 4 to 12 dB maps to p 0 to 1, so it works at any input
level.

## A chosen device that stops working (`fallback.rs`)

Pure state machines, fed by the app (no device, no clock of their own):
`InputHealth` takes every listener chunk and says when the stream is dead
(no callback for `NO_AUDIO_SECS` = 3 s, or nothing but digital silence,
peak <= `DIGITAL_SILENCE_PEAK` = 2^-20, about -120 dBFS, for `SILENT_SECS`
= 20 s); `Fallback` (one per kind) takes a look at the devices every few
seconds and answers fall back, probe, return, follow the default, or
nothing (gone after `GONE_OBSERVATIONS` = 2 looks; a return after the
device is listed `RETURN_STABLE_SECS` = 5 s and, for an input, a
`probe_input` of `PROBE_SECS` = 1.5 s heard audio; probes of a device still
listed every `PROBE_EVERY_SECS` = 60 s; at most `MAX_SWITCHES` = 4
automatic switches a minute before returns wait). Digital silence falls back
only when the system default was the chosen device and moved away (a
muted microphone looks the same otherwise). Listeners get
`ListenEvent::Failed` when their device fails, `Ended` otherwise. The
reasons for each constant are in the module.

## Echo cancellation (hands-free on loudspeakers)

`EchoCleaner` is the listener's front end when voice interruption is set to
loudspeakers: microphone chunks and render blocks in, echo-free 16 kHz out
(what the detector and the transcription get).

- **Library**: WebRTC's AEC3 through [`sonora`](https://crates.io/crates/sonora)
  0.3 (BSD-3-Clause), a pure Rust port of WebRTC's audio processing module:
  nothing to build but Rust, no second C/C++ library next to transcribe.cpp's
  ggml. The C++ wrapper (`webrtc-audio-processing`, `bundled`) needs meson
  and an abseil download at build time; SpeexDSP, the fallback, was not
  needed. Only echo cancellation is on: no noise suppression, no
  gain control, no high-pass, so with nothing playing the microphone passes
  bit for bit (tested), only delayed by AEC3's 8 ms.
- **Alignment** (`EchoPath`): both streams are resampled to 16 kHz and placed
  on one clock by their stamps (contiguous while a stamp agrees within 8 ms,
  re-anchored otherwise: gaps, device restarts, drift). Before each 10 ms
  capture frame, the render up to that time plus `RENDER_LEAD_SECS` (20 ms) is
  fed, silence when nothing plays; AEC3's delay estimator finds the rest.
  While something plays and its render has not arrived yet, a capture frame
  waits for it, at most `MAX_HOLD_SECS` (60 ms).
- **Costs** (M2 Pro, release): about 0.5 % of one core (4.5 ms of CPU per
  second of audio, both resamplers included); latency 8 ms plus up to one
  10 ms frame; about 400 KB of binary.
- **Tuning**: `Aec3Tuning` (filter length, tail model) and the constants at
  the top of `src/aec.rs`. The confirmation needed over the echo lives in
  cs-agent (`handsfree::OVER_ECHO`).

## Trimming a reference take

`clip.trim_silence(&TrimOptions::default())` removes what comes before the
first and after the last stretch of speech, so the duration rules, the
transcript and the cloning see the speech only. Pauses inside the speech are
never touched. Call it on the clip returned by `stop_recording` /
`on_auto_stop`, before anything else uses it.

- **Method**: 10 ms frame levels of the high-passed (80 Hz) take; the noise
  floor (10th percentile) and the speech level (98th percentile) come from the
  take itself, since no mic is digitally silent. Speech is anchored where at
  least 80% of a 100 ms window is above the midpoint between the two (in dB),
  which a click, key press or breath does not reach; it is then extended over
  frames 6 dB above the noise (gaps up to 150 ms, at most 600 ms) to recover
  soft onsets and tails, and a margin of 200 ms before and 250 ms after is
  kept. Cut points get a 5 ms fade. Constants and their reasoning are in
  `src/trim.rs`.
- **No speech** (speech level under -50 dBFS, or less than 12 dB above the
  noise floor), a clip shorter than 100 ms or a zero sample rate: the clip
  comes back unchanged, `speech_found: false`, nothing removed. The result is
  never empty unless the input is.
- `clip` length plus `removed_start_secs` and `removed_end_secs` equals the
  input length. Any sample rate; a 30 s take at 48 kHz takes about 10 to 15 ms.
- **Limits**: tuned on synthetic signals and `say` speech in white noise, not
  on people in rooms. Background speech, music or TV is speech-like and gets
  kept; a loud fan narrows the gap to the speech; a very quiet speaker close
  to the noise floor may come back untrimmed or lose a soft first or last
  syllable to the margin.

```sh
# macOS: `say` sentences padded with noise, prints the error at each end.
cargo test -p cs-audio --release --test trim_say -- --ignored --nocapture
```

## macOS microphone permission

The permission is per app. Under `tauri dev` it belongs to the terminal or IDE
that launched the app; in a bundle it belongs to the app, which needs
`NSMicrophoneUsageDescription` in its `Info.plist`. A signed hardened-runtime
build also needs the `com.apple.security.device.audio-input` entitlement.

The first stream opened triggers the system prompt. While access is denied or
not yet granted, CoreAudio usually delivers silence instead of an error, so
the levels sit at exactly -60 dBFS. A real microphone almost never reads that
low, so the UI can treat several seconds of it as "check microphone
permission".
