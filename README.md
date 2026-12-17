# Clone Studio

![Clone Studio: the assistant](docs/images/assistant.png)

Clone your own voice on your own machine, then make it say whatever you
dictate or type. Desktop app (Tauri 2, React + TypeScript, Rust) for macOS,
Windows and Linux.

- Speech to text: [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp), in process through `transcribe-cpp`: NVIDIA Nemotron 3.5 ASR Streaming 0.6B (default), Qwen3-ASR, NVIDIA Parakeet TDT and Whisper models.
- Voice cloning and speech: [ZONOS3-Mini](https://github.com/Zyphra/ZONOS3-Mini) by default, with default voices shipped with the app (a woman and a man per language; credits in `crates/engine/default-voices/ATTRIBUTION.md`). [OmniVoice](https://github.com/k2-fsa/OmniVoice), Kokoro and others are available from Models.
- Speaker recognition: CAM++ (3D-Speaker, 29.6 MB), installed at first launch, tells your voice from others and from the assistant's own.

Nothing is uploaded. The first launch is a wizard: pick a language, install
what is missing (ZONOS3-Mini runtime and model ~1.2 GB, Nemotron 3.5 ASR
Streaming 0.6B Q8_0 ~750 MB, CAM++ ~30 MB) and choose a default voice (female
or male), check the microphone and speakers, then set up the assistant. Later
launches open the studio directly.

Only clone a voice you are authorised to use.

## Requirements

- Node and npm, Rust (stable, 1.91 or later), CMake and a C++ toolchain (transcribe.cpp is compiled by `transcribe-cpp-sys`). Echo cancellation for hands-free on loudspeakers (WebRTC AEC3, through the `sonora` crate) is pure Rust: nothing more to install.
- About 2.1 GB for the default models. For a first install on a new machine in development, set `CLONE_STUDIO_ZONOS3_BUILD` to a ZONOS3-Mini runtime (the Windows build script's output, or the native ggml build directory); without it the install page offers Kokoro instead. The installer reuses an already installed runtime.
- ZONOS3-Mini's runtime ships in the installer, built by us: see "ZONOS3-Mini runtime (Windows)" below and `docs/decisions/voice-models.md` and `docs/decisions/windows.md` ("ZONOS3-Mini runtime").
- Python 3.10, 3.11, 3.12 or 3.13 for OmniVoice. It does not have to be
  installed: the app uses `uv` (found on the machine or downloaded) to build
  a private environment, reusing an installed Python in that range and
  downloading CPython 3.12 only when there is none. Python 3.9 (the one macOS
  ships) is too old for OmniVoice, and 3.14 has no PyTorch 2.8.0 build.
- PyTorch is installed by the app into that environment, never system-wide:
  `torch==2.8.0` and `torchaudio==2.8.0`, the versions OmniVoice pins, with
  `omnivoice==0.2.1`. The exact set is locked in
  `crates/engine/sidecar/uv.lock`.
- A GPU helps: Apple Silicon (MPS for OmniVoice, Metal for speech to text) or CUDA.
  The CPU works, slowly.

## Run

```sh
npm install
npm run tauri dev -- --features metal   # macOS; use cuda or vulkan elsewhere, or no feature for CPU speech to text
```

`npm run dev` alone runs the UI in a browser against an in-memory mock.

The interface is in English, French, German, Spanish, Italian, Portuguese,
Dutch, Simplified Chinese, Japanese, Korean, Arabic and Hebrew (the last five
machine-translated, awaiting a native review). It follows the system's
language unless one is chosen in Settings (rail, bottom) or on the first
screen. To start in a given language for one run, without changing that
choice:

```sh
npm run tauri dev -- --features metal -- -- --lang ja   # app arguments go after the second `--`
CLONE_STUDIO_LANG=he npm run tauri dev -- --features metal
open -a "Clone Studio" --args --lang ar                  # an installed app (macOS)
```

In the browser mock, `?lang=ar` does the same.

To try the installation as on a new machine without touching your data,
launch with `--first-run`: the app then uses its own test folder
(`~/Library/Application Support/com.clonestudio.app.first-run` on macOS),
emptied at each such launch, and says so on every screen. Downloads are real.

```sh
npm run tauri dev -- --features metal -- -- --first-run        # from scratch
npm run tauri dev -- --features metal -- -- --first-run=keep   # reset the wizard and keep downloads
npm run tauri dev -- --features metal -- -- --first-run=keep --session=keep  # also keep test web sessions
CLONE_STUDIO_FIRST_RUN=1 npm run tauri dev -- --features metal # the same through the environment
open -a "Clone Studio" --args --first-run                      # an installed app (macOS)
``` `npm run i18n:check` checks
every translation against English.

Tests and checks:

```sh
npm run build                         # type-check and build the UI
cargo test --workspace
cargo clippy --workspace --all-targets
```

On macOS, under `tauri dev` the microphone permission belongs to the terminal
that launched the app; a denied permission shows as a meter stuck at -60 dB.

## ZONOS3-Mini runtime (Windows)

The default voice model runs on Zyphra's native server, which we compile
ourselves and ship with the app (Zyphra publishes no Windows binaries).
`scripts/build-zonos-runtime.ps1` builds it from the pinned upstream commit
and collects it, with its licences and a `manifest.json` (names, sizes,
SHA-256, commit, flags), into `src-tauri/resources/zonos3-mini/x86_64-pc-windows-msvc/`
(ignored by git):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-zonos-runtime.ps1             # Vulkan + CPU fallback (the one to bundle)
powershell -ExecutionPolicy Bypass -File scripts\build-zonos-runtime.ps1 -Backend cpu # CPU only, into ...-cpu
```

It needs git, CMake, Visual Studio 2022 or later with the C++ workload,
Rust, and for Vulkan the LunarG Vulkan SDK (`-VulkanSdk`, else
`VULKAN_SDK`, else the newest `C:\VulkanSDK\*`), no administrator rights.
Sources and build trees go to `..\clone-studio-zonos-build` (`-WorkDir`).
Our patches to upstream are in `scripts/zonos-runtime-patches/`, each
explained in its header. The engine copies the bundled runtime into the data
directory on install and checks every file's hash. In development, point
`CLONE_STUDIO_ZONOS3_BUILD` at the output folder.

## Where data lives

Everything (Python environment, models, voice profiles, recordings, settings)
is under the app data directory, and nowhere else:

- macOS: `~/Library/Application Support/com.clonestudio.app`
- Windows: `%LOCALAPPDATA%\com.clonestudio.app` (an installation that kept it in `%APPDATA%` is moved there at its first start)
- Linux: `~/.local/share/com.clonestudio.app`

The heavy part (models, Python environments, runtimes, caches) may be kept in
a folder of your choice instead: Settings, Models folder. Delete the data
directory, and that folder if you chose one, to start over.

## Layout

```
src/              React UI; src/lib/api.ts is the IPC contract
src-tauri/        Tauri shell: commands, events, state, settings
crates/audio/     cs-audio: devices, capture, metering, playback, WAV, resampling
crates/engine/    cs-engine: model downloads and catalogue, runtimes, speech-to-text, voices, cloning
crates/server/    cs-server: the tools, the local API (MCP), the stage server, the workflows
crates/lang/      cs-lang: every language's words, the texts for the model
crates/agent/     cs-agent: the in-app assistant
stage/            the stage page (docs/stage.md)
```

See `AGENTS.md` for the architecture and the rules, `docs/user-flow.md` for the screens and `docs/decisions/` for the decisions and their reasons.

## Licences

Clone Studio's own code is dual-licensed: the **GNU Affero General Public
License version 3** (`LICENSE`), or a **commercial licence** for those who
cannot meet its conditions (a closed product or hosted service built on it):
see `COMMERCIAL.md`. Each source file says so in its header
(`SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial`).
Versions published before this change were under the MIT licence.

Neither licence covers what the app downloads or runs beside it, which keeps
its own licence:

OmniVoice's code is Apache-2.0 but its model weights, which the app
downloads, are **CC-BY-NC**: no commercial use of the app with them. Upstream
also forbids cloning a voice without its owner's authorisation, hence the
consent checkbox in the app. The Whisper weights are MIT. The optional
Parakeet weights are CC-BY-4.0 (NVIDIA; Parakeet Ultra by Moondream), credited
on the Models screen. transcribe.cpp and its vendored ggml are MIT.
