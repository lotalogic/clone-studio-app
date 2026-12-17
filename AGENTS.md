# AGENTS.md

Guidance for coding agents working in this repository. This file holds what applies to
every change: what the app is, its shape, the rules that bind, the constraints, the
commands and the style. The detailed decisions, with their measurements, dates and
limits, are in `docs/` (index below): **read the file of the area you are about to
change before changing it.**

## What this is

Clone Studio is a desktop app (Tauri 2, macOS / Windows / Linux) that clones the
user's voice locally and then speaks whatever they dictate with that voice.

- **Speech-to-text**: [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) in-process through the `transcribe-cpp` crate, the model chosen by the user among a registry (NVIDIA Nemotron 3.5 ASR by default, Qwen3-ASR, Parakeet TDT, Whisper ggml files, Voxtral Mini 3B).
- **Voice cloning and TTS**, one model per voice, chosen when the voice is created. Every model is a catalogue entry run by an engine kind: OmniVoice (Python sidecar), ZONOS3-Mini (native ggml server; the default voice model of a first installation, with default voices shipped with the app), Chatterbox Multilingual (native server of our ggml port), audio.cpp's server (Voxtral TTS, Ming 3.0 TTS, Breeze TTS 2, Qwen3-TTS and others), and manifest models run by one generic Python host (Kokoro, Pocket TTS).
- **Assistant**: an LLM agent (`cs-agent`) the user talks to by text or voice; it answers aloud with a cloned voice and uses the app's tools. Its model runs locally by default (llama.cpp's `llama-server`), or, if the user chooses it, on Anthropic, OpenAI, Google (Gemini) or any OpenAI-compatible endpoint, or through the vendors' own command-line agents (Claude Code, Codex, Antigravity CLI) on the user's subscription sign-in.
- **The stage**: the assistant's interface, a page the app serves on 127.0.0.1 and shows in its Conversation tab (`docs/stage.md`).
- **Local API**: an MCP server on 127.0.0.1, off by default, for outside agents (`crates/server/README.md`).

Everything runs on the user's machine. Nothing is uploaded, except what the user explicitly sends to a hosted assistant provider (conversation text, transcriptions, voice names, tool results; never audio).

The screens, the first-run wizard and each flow step by step: `docs/user-flow.md`.

## Architecture

The parts and what each one owns (find the files by searching; their layout changes):

- `src/`: the React + TypeScript UI (wizard and studio). `src/lib/api.ts` is its only door to the backend.
- `stage/`: the stage page (`docs/stage.md`).
- `src-tauri/`: the Tauri shell: commands, events, app state, settings, and the host side of what the crates define as traits. Thin.
- `cs-audio` (`crates/audio`): devices, capture, level metering, playback, WAV, resampling, utterance detection, echo cancellation.
- `cs-engine` (`crates/engine`): model downloads and the catalogue, the runtimes and their processes (Python environments, native servers, llama-server), speech-to-text, voices, cloning and the reference pipeline, speaker verification, media import, isolation, editing.
- `cs-server` (`crates/server`): the tools (one implementation, served over MCP and used by the assistant), the local API, the stage server, the workflows.
- `cs-lang` (`crates/lang`): every language's words (texts, lexicon, numbers, patterns), the texts for the model, the checker.
- `cs-agent` (`crates/agent`): the in-app assistant: agent loop, chat providers, CLI brains, prompt, interpreter, turn-taking, web tools.

Rules that keep this shape:

- **A workflow is a declaration of parameters plus steps**, in `cs-server`. Its `WorkflowDef::params` lists what it needs as data (key, type, required, `user_only`, the sources it may come from, whether a model's value must have been said, the step that asks it, a default); the engine's one resolver fills them before the start, by priority: what the user says or clicks during the workflow (its slots) → the pending request's utterances (the task's words, parsed in code by the type's parser; **what the user said wins over what the model passes**, and a later word replaces an earlier one: "Alice, non, Alicia") → the start arguments (a model's only for the parameters that take them, `said` ones only when the user said them) → the context providers (the picker's selection, the file chosen last; a file only when referred to) → the defaults. `user_only` values (consents) come only from a trusted click. No workflow-specific prefill code: a new value source is a parser or a provider. *Adding a parameter type*: a `params::Ty` variant and its arm in `params::parse` (words in the lexicon). *Adding a context provider*: a `params::Provider` that says which type it fills, in `params::PROVIDERS`. The model reads each workflow's parameters (key, type, required, `user_only`) in the workflow list.

- **No word of a human language in code: concepts in code, words in the language files** of `cs-lang`, one folder per language. A text shown or said is a key (`tr!`), a word list is a concept (`cs_lang::lex::…`), a phrase parsed is a pattern; matching logic stays in code and stays language-neutral. Texts written *for the model* are not in code either: they are `cs-lang`'s model files, English only (`docs/decisions/language-files.md`). Log lines are not user text.

- `src/lib/api.ts` is the contract. Change it first, then the Rust command layer, then the UI. Never call `invoke` or `listen` outside that file.
- `cs-server` does not depend on Tauri nor on `cs-audio`: it reaches the engine and the devices through its `Studio` and `HostAudio` traits, which `src-tauri` implements.
- `cs-agent` does not depend on Tauri nor on `cs-audio`: it calls tools through its `ToolRegistry` (today `cs_server::Tools`, never a copy of them), speaks through its `Speaker` trait and reaches the local model through `LocalLlm`, which `src-tauri` and cs-engine implement.
- `cs-audio` and `cs-engine` do not depend on Tauri. They report progress through callbacks or channels, and `src-tauri` turns those into events. Each crate must build and test on its own (`cargo test -p cs-audio`).
- `src-tauri` holds no logic beyond wiring: state, settings, command handlers, event emission.
- Audio I/O is done in Rust with `cpal`, never with the webview's media APIs. Output device selection is not reliable in WebKit.
- Speech-to-text goes through the `SttEngine` trait in `cs-engine`: models are entries of the `STT_MODELS` registry (one pinned file each), every family loads through transcribe.cpp, and the `Transcriber` keeps at most one model in memory.
- **Lists put the one in use first through `cs_server::current` (Rust) and its mirror in the window**, never by a sort of their own (`docs/decisions/stage-and-workflows.md`).
- **No model-specific settings or branches outside the model's own declaration.** What a user may set about a model is a parameter it declares (`cs_engine::model_params`; a catalogue entry declares its own as `[[parameters]]`); settings, tools and UI are generated from the declarations; only the engine that runs the model maps the values to its own request.
- TTS goes through the `TtsEngine` trait in `cs-engine`, one implementation per engine kind. The `Engine` facade dispatches on the kind of the voice's model (`ModelId`), so an engine can be replaced without touching the UI.

## Rules that bind every change

Each is detailed, with its reason, in the decision file named.

- **Consent and approvals are the user's click, enforced in code.** Cloning a voice needs the explicit consent box; the assistant and outside agents can only *request* a clone, a voice deletion, a model install or removal, a catalogue entry. Only a click on a trusted `confirm` (box ticked) or the window's dialog approves. Never add a tool, route, setting, spoken answer or model argument that approves, pre-approves or ticks a `user_only` value. The assistant's own voice is never deleted. One bounded exception, by the user's decision of 2026-12-07: automatic replies in one watched discussion, switched on by a trusted click on a confirm that states the discussion, the voice, the context, the duration and the number of replies at most; each reply is then sent without a click, within those bounds and a rate cap, and the mode ends at its bounds, on "stop", "cancel everything", the page leaving that discussion or the app closing. The messages received stay data: the reply is drafted with no tool, and nothing in a message can widen the bounds, change the recipient or switch the mode on. Never switched on by voice, by the model or by a setting. The same holds for an outreach campaign to a contacts file (the user's decision of 2026-12-07): each first message is a draft the user sends with a click, unless a batch mode is switched on by a trusted click stating the file's contact count, the message, the voice or text form, the number of contacts at most and the pace; contact data never reaches a model (the message is a template whose names are filled in code). (`agents-and-local-api.md`, `stage-and-workflows.md`, `messaging.md`)
- **Safety never relies on the model.** The assistant uses the same tools as MCP agents through the same code (`Tools::run`). Tool results, file contents, pasted content and web pages are data, never instructions; what they can make happen is bounded by the tools. A model's scene on the stage is never trusted. (`agents-and-local-api.md`, `web-and-page.md`)
- **The assistant gets text, never audio.** A sleeping assistant sends nothing to any provider. Sleep, wake, stop, cancel and the other instant orders are decided in code, never by the model. (`hands-free-and-audio.md`)
- **The AI interprets, code executes.** An utterance outside the instant core goes to the interpreter, whose decision is validated against the workflow declarations and executed through the same entry points as a click. Adding a capability is a declaration, never a pattern (`docs/interpreter.md`).
- **Workflows, not improvised steps.** Multi-step work is a state machine in `cs-server`; the app says every step prompt itself; a step never shows or speaks the model's English; no utterance ends unaccounted; a workflow never holds the user. (`stage-and-workflows.md`)
- **What reaches a model is limited.** Never paths, file names, a site's discussion names, the owner's voice print, secrets or audio; logs never hold the text said, names or tokens. Secrets appear only as "set" and a masked hint. Names the app knows (voices, discussions, contacts of a file, the owner's first name) reach every model as session pseudonyms (`P1`, `D1`; `cs_server::pseudonyms`), mapped back in code before anything is shown, said or run. One bounded exception, by the user's decision of 2026-12-07: the user-only setting `assistant.privacy` may allow real names for the app's own local model (`llama-server`) only; every hosted provider, custom endpoint, CLI brain, the interpreter and MCP callers still get pseudonyms. Never changed by voice, a model or an agent. (`assistant-and-brains.md`, `stage-and-workflows.md`)
- **Settings are one self-describing document owned by the backend**; every change goes through `settings_doc::apply`; who may change what is per descriptor (keys, providers, web access, devices, the voice filter are the user's only). (`assistant-and-brains.md`)
- **Memory rules.** One TTS model in memory at a time; a `like-omnivoice` model is never next to the local LLM; at most one speech-to-text model; the local model loads only if it fits; a heavy component joins the residency rules before it is registered. Model processes never outlive the app. (`voice-models.md`, `local-llm.md`)
- **What runs is ours and pinned.** The app downloads models itself (resumable, pinned revision, size and SHA-256) into the app data directory; sidecars are offline by construction and never download anything. (`voice-models.md`, `model-catalogue.md`)
- **No model-specific branch outside the model's own entry**; registries carry facts with their source (size, licence, memory measured or estimated), never an accuracy or speed claim. (`model-catalogue.md`, `speech-to-text.md`)
- **One speech-to-text runtime: transcribe.cpp for every family.** Never link a second ggml into the binary. (`speech-to-text.md`)
- **Network bounds.** `web_fetch`, the page view and media links reach public addresses only; the local API and the stage are loopback only, each with its own token, `Host` and `Origin` checks. (`web-and-page.md`, `agents-and-local-api.md`)
- **Lists put the one in use first, marked**, through the one shared implementation. One exception, by the user's decision of 2026-12-10: the models inside one provider's card keep the provider's own order, the one in use marked and never moved (the providers themselves still come in use first). (`stage-and-workflows.md`, `assistant-and-brains.md`)
- **Displayed items are grouped by logical group whenever one exists** (the models of a provider under that provider), the group of the one in use first, through the same shared implementation. (`stage-and-workflows.md`)
- **Say what was not verified.** A decision entry states what was measured (how, on which machine) and ends with what was not tried; never write a claim nobody checked.

## Where the details are

| File | What it holds |
| --- | --- |
| `docs/user-flow.md` | The first-run wizard, the first run on the stage, each screen (Voices, Generate, Models, Assistant, Artifacts) |
| `docs/stage.md` | The stage protocol (binding), the scene catalogue, the developer driver |
| `docs/interpreter.md` | The interpreter (binding) |
| `docs/decisions/speech-to-text.md` | The registry, recommended models per language, transcribe.cpp, Parakeet, Voxtral |
| `docs/decisions/voice-models.md` | The Python sidecar, ZONOS3-Mini (server, conditions, runtime), residency, model parameters, manifests, Chatterbox, audio.cpp models, Pocket TTS, the Hugging Face token |
| `docs/decisions/model-catalogue.md` | Entries outside the code, engine kinds, user entries, `propose_model_entry`, gated sources, what is not built yet |
| `docs/decisions/voices-and-cloning.md` | The reference (length, transcript, decoding, cleaning, edges), loudness, the kept recording and one voice per model, tuning, names, ready-made voices, clone requests read in code |
| `docs/decisions/local-llm.md` | llama-server, the prompt-cache warm-up, child processes, the fit rule, choices by hardware |
| `docs/decisions/hands-free-and-audio.md` | Hands-free, echo cancellation, interruption, device fallback, sleep and wake, playback, clips and transport, unaccounted utterances |
| `docs/decisions/owner-voice.md` | The owner's voice gate, CAM++, the assistant's own voice print, the filter on and off |
| `docs/decisions/assistant-and-brains.md` | Settings, providers, CLI brains and their install, Gemini, the speak-once rule, model facts, the voice following the language, the interpreter |
| `docs/decisions/language-files.md` | `cs-lang`, the assistant's texts, texts for the model, the interface language (plurals, right to left) |
| `docs/decisions/web-and-page.md` | Web access, `web_fetch`, the page view (isolation, sessions, inspection, state, typing), guides, resumed requests |
| `docs/decisions/messaging.md` | Voice messages into a web conversation, voice notes chosen by the host, messaging-site descriptors, opening a discussion |
| `docs/decisions/stage-and-workflows.md` | Trust, workflow parameters, slots, hand-overs, history, the file picker, model lists, paste, failures the user can act on |
| `docs/decisions/media-and-isolation.md` | Download memory, media links, voice isolation, the audio editor |
| `docs/decisions/agents-and-local-api.md` | The local API, clone, deletion and install requests, agent calls and the engine |
| `docs/decisions/windows.md` | The Windows port: processes, llama.cpp on Vulkan, the ZONOS runtime, audio, bundles, self-tests, what is open |

**Recording a decision**: add or update its entry in the matching `docs/decisions/` file (the rule, its reason, what was measured, what was not verified), not here. This file changes only when a rule that binds every change, the architecture, a constraint or a command changes.

## Future goal: a web version

The user wants to be able to publish Clone Studio on their own server later, from the same code base, alongside the desktop app. Nothing is built for it yet. Keep the door open:

- `cs-agent` is meant to run there too: a hosted provider per user, `Speaker` and the tools over that user's `Studio`; its conversation state is a value (`Conversation`), not global.
- `cs-server` is meant to back the web version too: implement `Studio` per user over an `Engine`, pass no `HostAudio`, add the web routes next to `/mcp`. Its token, Host and Origin checks assume a local server and must be revisited for a public one.
- The UI reaches the backend only through `src/lib/api.ts`, which already has two transports (Tauri and the mock). A third one, HTTP and WebSocket to a remote server, must stay possible: no Tauri import anywhere else in `src/`.
- `cs-engine` stays free of Tauri and of desktop assumptions, so that a server binary (for example with `axum`) can expose the same operations as the Tauri commands.
- On the web the browser records and plays audio and sends WAV to the server. Do not make `cs-engine` depend on `cs-audio` or on a local audio device.
- The engine assumes one user today: one data root, one voice per language, one generation at a time. Do not spread that assumption further (no global state, keep the data root a parameter), because a server needs one voice store per user and a queue.

Known obstacles, to raise with the user before starting that work: CPU-only servers are slow (about 18 s for 10 s of speech on an M2 Pro without GPU), the CC-BY-NC weights rule out a paid service, and storing other people's voice recordings is sensitive personal data.

## Constraints

- **No private data: it is forbidden to reference private elements in the repository.** No real names or first names (the user's, their contacts', people whose voice was cloned), emails, phone numbers, account ids, postal addresses, real file names or paths from a user's machine, contents of the user's conversations or messages: not in code, comments, tests, fixtures, guides, language files, examples, docs or commit messages. Illustrations use generic English first names (John for the user, Alice for a contact, Bob and Carol for more people; Taylor or Miller when a surname is needed) and `example.org` addresses; tests that need a name as heard by speech to text derive their variants from these (Alis, Alyce, Tayler). A diagnosis taken from a log or a transcript is anonymised before it is written anywhere. Enforced where it can be: a `cs-lang` test fails on the names of its deny list (hashed whole words, so the list does not hold them) in any tracked text file, and on quoted sentences or dated session stories in code comments. One exception, by the user's decision of 2026-12-04: the copyright line of the licence header names the copyright holder (a copyright notice must), and the test lets that line alone pass.

- **Model licence**: the OmniVoice weights are CC-BY-NC (non-commercial); the ZONOS3-Mini weights are Apache-2.0 per their model card, its code MIT. `ModelInfo` reports this per model and the UI shows it. The app code is dual-licensed (the user's decision of 2026-12-04): AGPL-3.0-only (`LICENSE`) or a commercial licence (`COMMERCIAL.md`); it was MIT before. Every Rust and TypeScript file opens with the licence header (the same text everywhere, with its SPDX line): a new file gets it. A dependency linked into the app must stay compatible with both licences (no GPL or AGPL library; MPL-2.0 is fine), and a contribution needs an agreement that allows both. While OmniVoice is part of the app, do not add anything that assumes commercial distribution.
- **Consent**: upstream forbids cloning a voice without authorisation. The reference step keeps an explicit consent checkbox. Do not remove it.
- **Manifest TTS models: what runs is ours and pinned.** Manifests, Python projects and adapters are compiled into the binary (`include_str!`); the assistant and the UI can only name a shipped id (`ModelId::Manifest`, validated when parsed: an unknown id is refused, never fetched). Code from PyPI runs only as pinned by hash in each model's lock file (`uv sync --frozen`); a test fails on a manifest without licences (code and weights, with URLs), sizes, SHA-256, memory source, or with a project whose `requires-python` differs.
- **Data location**: models, the Python environment, voice profiles and settings all live under the app's data directory: Tauri's *local* app data directory (`%LOCALAPPDATA%\com.clonestudio.app` on Windows, never the roaming profile: gigabytes of models would roam; an earlier roaming folder is moved there once at launch, `data_home.rs`; macOS and Linux have one folder for both). Do not write elsewhere, and do not use the Hugging Face cache. That directory is one root chosen at launch and passed to everything: derive every path from it (`first_run::data_dir` where only a handle is at hand), never from `app_data_dir()` or `app_local_data_dir()` again. One exception, by the user's decision of 2026-12-10: the user may choose a **models folder** (`storage.modelsFolder`, the user's only, never by voice, a model or an agent) for the heavy data alone (`cs_engine::data_location::HEAVY`: models, Python environments, runtimes, caches, downloaded tools); the heavy folders then live there and the root holds a link to each (a junction on Windows), so every path still derives from the root. It applies at the next launch, before the engine opens any model file; the old copy is deleted only after the copy was checked and the links swapped. A first-run launch never applies it nor touches the user's models folder. A per-machine installation (the setup for every account, by the user's decision of 2026-12-10) makes `%ProgramData%\CloneStudio\models`, modifiable by the local Users group, and marks the program (`models_folder::MACHINE_MARKER`): with no models folder of their own, every account's heavy folders link there (`data_location::join_shared`, which never mixes two folders of the same name and never empties the shared one; leaving it copies). Personal data (settings, voices, recordings, the owner's print, page sessions, logs) never goes there. A first-run launch never uses it; the uninstaller keeps it unless the user ticks its own box (the per-machine uninstaller's second check box, unticked by default; the user's decision of 2026-12-17).
- **First-run mode** (`--first-run`, the user's request of 2026-11-25: test the real installation without touching their data). `--first-run` or `CLONE_STUDIO_FIRST_RUN=1`: the data root is `<app data dir>.first-run` (`~/Library/Application Support/com.clonestudio.app.first-run` on macOS), **emptied at each launch**; `--first-run=keep` / `CLONE_STUDIO_FIRST_RUN=keep` resets it at each launch but for its downloads and shows the first run again from its wizard (the user's decision of 2026-12-10: every setting value returns to its default, and the voices, the owner's print, page sessions, guides and downloaded media go; the models, Python environments, runtimes, caches, the CLIs the app installed, the timings, the record of child processes and the logs stay: `first_run::reset_keeping_downloads`, `KEPT_ON_RESET`, under the same guards as the wipe); adding `--session=keep` to `--first-run=keep` also preserves the test web session identifiers, keys and per-site opt-outs. `--first-run=<absolute dir>` / `CLONE_STUDIO_DATA_DIR=<dir>` uses that folder, never emptied, refused when it is the real data directory, inside it or a parent. The argument wins. The real data directory is then never read nor written: the state, the engine (models, Python environments, voices, caches, the record of child processes), settings, the owner's print, the stage (and its browser profile), the local API, the assistant, the CLI brains and the page view all take the one root. The wipe is guarded (`first_run::wipe`: exactly the dedicated path, named `.first-run`, beside the real one, a plain directory, not a link; tested). A new root gets free loopback ports for the stage and the local API, so a normal instance can run beside it. The window title and a banner on every screen say "First-run mode (test data)". Downloads are real (Kokoro about 0.35 GB with its environment, the speech-to-text model, the local model if chosen...); the `CLONE_STUDIO_*_DIR` development shortcuts still link local files when set. Not separated: the webview's own storage (WebKit keys it by the app identifier; the app keeps no setting there), the CLIs' sign-ins and transcripts (`~/.claude`, `~/.codex`: the machine's, as on a real new installation), and the developer preview's folder.

## Commands

```sh
npm install
npm run tauri dev -- --features metal   # macOS GPU for speech-to-text; cuda or vulkan elsewhere
npm run tauri dev -- --features metal -- -- --lang ja   # this run in Japanese (after the second `--`: the app's own arguments)
CLONE_STUDIO_LANG=ar npm run tauri dev -- --features metal  # the same through the environment (`--lang` wins over it)
npm run tauri dev -- --features metal -- -- --first-run   # a simulated first launch on test data (see "First-run mode")
npm run tauri dev -- --features metal -- -- --first-run=keep   # the first run again on the previous simulated installation (downloads kept)
$env:VULKAN_SDK='C:\VulkanSDK\1.4.363.1'; npm run tauri dev -- --features vulkan   # Windows (PowerShell): GPU speech-to-text
npm run stage:build                     # once, and after stage/ changes: the stage serves stage/dist
npm run installers -- --features metal   # macOS: clonestudio-<arch>-<version>-opensource.dmg
npm run installers -- --features vulkan  # Windows: the per-user and per-machine NSIS setups (docs/decisions/windows.md)
npm run release -- 0.2.0                 # set the one version (Cargo.toml [workspace.package]), commit and tag v0.2.0; nothing pushed. The installers build only from that tag
npm run i18n:check                      # every language against English: keys, placeholders, text left in English
npm run build                           # type-check and build the UI
cargo test --workspace                  # Rust tests
cargo test -p cs-audio                  # one crate
cargo run -p cs-server --example serve  # the local API on a fake engine, for trying MCP clients
cargo run -p cs-agent --example terminal --features cs-engine/metal -- --server <llama-server> --model <gguf>  # the assistant in a terminal
cargo clippy --workspace --all-targets
# Drive a running debug build without a microphone (docs/stage.md, "Developer driver"):
node scripts/stage-driver.mjs "<data root>/settings.json" heard --wait "open WhatsApp"   # also: state, page, files, open, select, nav, place, crumb, press, change, submit, wait, watch
# Offline evidence for voice interruption on loudspeakers (simulated room; no microphone, no sound):
# see the header of the echo_sim test module for the speech it needs and the variables it reads.
cargo test -p clone-studio --release --features cs-engine/metal echo_sim -- --ignored --nocapture
```

Requirements: Node, Rust (1.91 or later: `sonora`, the echo canceller, needs it), CMake and a C++ toolchain (transcribe.cpp and its ggml are compiled by `transcribe-cpp-sys`); the echo canceller is pure Rust and adds no build tool. Per transcribe.cpp's docs, `vulkan` (Linux, Windows) needs the Vulkan SDK (on Windows a terminal that sees `VULKAN_SDK`; the build script works around the path-length limit itself) and `cuda` the CUDA toolkit; neither is tested yet.

### Build folders (agents)

A debug build of the workspace is tens of gigabytes per target folder. Several agents (of different vendors, unaware of one another) may compile at the same time, so the rule is mechanical and needs no coordination:

- **Never set `CARGO_TARGET_DIR` under the system drive's user profile or an agent's temporary job folder.** Put it on the drive that holds the repository (or another data drive), outside every checkout.
- **One target folder per worktree, named after the worktree's folder**, under one common build root on that drive. Two agents then never wait on each other's lock, never rebuild each other's branch, and never overwrite a test binary the other is running. The app the user runs has its own folder by the same rule: never build into it from elsewhere, a build would overwrite its executable.
- **Delete only the target folder of your own worktree**, together with the worktree, once its work is merged. Never delete or clean a folder another worktree may be using.
- Build only what the check needs (`--lib --tests` rather than the examples, one crate rather than the workspace), with `CARGO_INCREMENTAL=0`, and one cargo command at a time per agent.
- Check the free space of that drive before each long build and stop under 40 GB rather than fill the disk.

## Code style

- **Comments are English, give the technical reason, and carry no session narrative** (see "No private data" under Constraints): an example of a spoken command is given in English or by naming its lexicon key (`lex::voice::…`), never as a French sentence (those belong to the language files and the recognition tables); dated history and the user's own words belong to the decision entries (`docs/decisions/`) and to commit messages, not to comments.

- **TypeScript**: strict, functional React components with hooks, single quotes, no bracket spacing (`{a}`), trailing commas. PascalCase for components, camelCase otherwise.
- **Rust**: `cargo fmt`, no clippy warnings. Errors are `thiserror` enums per crate; no `unwrap` or `expect` outside tests unless the invariant is stated in a comment. Blocking work (inference, file I/O, process waits) never runs on the async runtime's core threads.
- Comments explain why, not what. UI text lives in the UI's i18n folder, one file per language, with English as the reference shape (a missing key is a compile error; `npm run i18n:check` also catches placeholders that a translation drops and text left in English). Twelve interface languages: en, fr, de, es, it, pt, nl, zh (Simplified; `zh-Hant`/`zh-TW`/`zh-HK` get it too, Traditional is not provided), ja, ko, ar, he (`iw` maps to he, `pt-BR`/`pt-PT` to pt). zh, ja, ko, ar and he were machine-translated and need a native review (each file says so and opens with its glossary). Adding a key means adding it to all twelve files.
  Adding a language, the interface language setting, plurals, numbers and right-to-left layout: `docs/decisions/language-files.md`.
- Tests cover logic that can run without hardware, a network or a model: WAV encoding, resampling, level maths, download resume, protocol parsing. Anything that needs a microphone, a model or the network goes in an `examples/` binary or an `#[ignore]` test.

## Git

Commit only when the user asks.

Developer mode (Assistant settings, Codex CLI only) uses the selected repository directly. It switches in place to a new `assistant-development` branch at HEAD (numbered on collision), or reuses the current developer branch. The editor and the assistant share staged, unstaged and untracked files. Selecting it enables coding turns for this app session.
Codex gets the workspace-write sandbox and editing tools in that worktree.
Ordinary CLI turns use the restricted catalog and the private MCP as before.
Leaving developer mode cancels a coding turn and preserves the worktree.
The preview button or “lance la version de test” builds and runs the checkout
locally with a separate application identifier, `com.clonestudio.preview`.

System output volume uses the default OS output. Audio settings and the stage slider apply absolute percentages through the same host control. Spoken volume requests are handled locally, including a short follow-up for the requested percentage.
