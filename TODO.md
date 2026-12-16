# TODO

Reminders of work decided but not done. Details and the reasons are in
`AGENTS.md` and `docs/decisions/`; this file only lists what is left.

## Build on macOS and Linux

Everything added since the Windows port was compiled and run on Windows
only; the macOS and Linux paths were kept by reading.

- [ ] Build and run the app on macOS (`npm run tauri dev -- --features metal`)
      and on Linux (`--features vulkan` or `cuda`), then `cargo test --workspace`
      on each.
- [ ] Native runtimes, one build per platform:
  - [ ] ZONOS3-Mini: a macOS and a Linux build script like
        `scripts/build-zonos-runtime.ps1` (Windows is done), shipped in the
        bundle.
  - [ ] audio.cpp (`audiocpp_server`: Voxtral TTS, Ming 3.0 TTS, Breeze TTS 2):
        only the Windows release archive is pinned. Build it on macOS and
        Linux and name the folder in `CLONE_STUDIO_AUDIOCPP_BUILD` (backend in
        `CLONE_STUDIO_AUDIOCPP_BACKEND`), or pin upstream's macOS archives in
        `audiocpp::ASSETS` after checking their size and SHA-256.
- [ ] Try each voice model there (install, a ready-made voice, a clone) and
      record the measured memory and speed in its catalogue entry.

## Installer (Windows, macOS) with update check from GitHub

- [ ] An installer per platform that carries the app and the native runtimes
      (Windows: NSIS or MSI from `tauri build`; macOS: a signed and notarised
      `.dmg`).
- [ ] Update check based on files in the GitHub repository: a small manifest
      published with each release (version, date, notes, and per platform the
      installer's URL, size and SHA-256), read by the app at launch to know
      whether a newer release exists. Decide between Tauri's updater plugin
      (its `latest.json` format, signed updates) and a manifest of our own.
- [ ] The app only offers the update: the user confirms the download and the
      install; the download is verified (signature or SHA-256) before it runs.
- [ ] The check sends nothing about the user or the machine, and can be turned
      off in the settings.
- [ ] Code signing: Windows (the app, the installers, every bundled exe and
      DLL), macOS (Developer ID, hardened runtime, notarisation).
- [ ] A release script or CI job that builds the runtimes, then the
      installers, then writes and publishes the manifest.

## Access token for the audio.cpp server

`audiocpp_server` (Voxtral TTS, Ming 3.0 TTS, Breeze TTS 2) accepts any
request on its loopback port: unlike the ZONOS3-Mini, Chatterbox and
llama.cpp servers, it has no access token. A local program that finds the
port can make it speak, or read a WAV file as a reference voice.

- [ ] Add a token to audio.cpp's server (read from an environment variable,
      required on every route but `/health`, compared in constant time):
      propose it upstream, or carry it as a patch in a build of our own.
- [ ] Have the engine generate a random token at each start and send it
      (`crates/engine/src/audiocpp/server.rs`, as `chatterbox/server.rs`
      does), and refuse to start a runtime that does not support it once the
      pinned version does.
- [ ] Update the entries' notes and `docs/decisions/voice-models.md`, which say the server has no
      token.
