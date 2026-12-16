# Voice-Driven Dev Orchestrator Architecture

This document defines the architecture for running, supervising, and reporting on asynchronous software development tasks from Clone Studio using the user's existing CLI coding agents (**Claude Code**, **Antigravity CLI**, and **Codex**) and bidirectional remote channels (**Telegram** / **Discord**).

It respects every binding rule in `AGENTS.md`:

- **No Tauri or audio I/O in `cs-server` or `cs-agent`** — keeps the future web/server version viable.
- **Consent and approvals are enforced in code** — repository access requires an explicit folder pick, merges/pushes require explicit user confirmation, and remote channels are pinned to an allow-listed user/chat ID.
- **Safety never relies on the model** — the conversational assistant remains restricted to Clone Studio's tools; coding workers run only inside an isolated Git worktree.
- **Limited model visibility** — local disk paths, tokens, and secrets never reach the assistant's prompt or logs.
- **Zero human-language UI copy in Rust code** — user-facing phrases belong in `cs-lang` when workflows and UI are wired.

---

## 1. Two Decoupled Planes

A long-running software task (minutes of editing, builds, and tests) must never block the voice assistant. Clone Studio separates two planes:

1. **Conversational plane (synchronous, voice-first)**:
   - The in-app assistant (`cs-agent`) stays fast and restricted to Clone Studio's tools.
   - Declarative workflows in `cs-server` (`start_dev_task`, `dev_inbox`) collect the project, goal, agent choice, and notification target, then hand execution off to the background manager and immediately return control to the user.
2. **Execution plane (asynchronous, isolated workers)**:
   - `DevTaskManager` (`cs-server`) creates a dedicated Git worktree per task, spawns a persistent `CodingWorker` (`cs-agent`), tracks its state machine, and broadcasts events to the stage, local voice announcements, and configured remote channels.

---

## 2. Crate Responsibilities

### `cs-server` (domain state, worktrees, orchestration, channel contract)

| Module | Responsibility |
| --- | --- |
| `cs_server::worktree` | Isolated Git worktree lifecycle (`create`, `inspect`, `merge_into`, `remove`). Always passes `-c core.hooksPath=/dev/null` so untrusted repo hooks never execute silently. Computes objective diff stats and commit summaries directly from Git rather than trusting model prose. |
| `cs_server::dev_tasks` | Persistent `DevTask` records (`<data root>/projects/<project_id>/tasks/<task_id>.json`, atomic `.tmp` + rename), the `CodingWorker` / `WorkerSession` / `WorkerEvent` (including `SessionId` and `Quota`) / `WorkerControl` abstractions, `WorktreePolicy`, `PermissionRequest`, and `DevTaskManager` (concurrency cap, state transitions, per-provider project session recording, live `QuotaStore`, broadcast events). |
| `cs_server::quota` | Shared non-interactive quota snapshots (`QuotaSnapshot`, `QuotaWindow`, `QuotaStore`, 10 % low-quota threshold) surfaced on projects (window and stage) when a CLI provides real non-interactive data (`agy usage`, `codex app-server` `account/rateLimits/updated`, Claude Code `stream-json` `rate_limit_event`). |
| `cs_server::channels` | Bidirectional `RemoteChannel` trait (`OutboundMessage`, `InboundEvent`, `ActionButton`, `AllowedSender`). Enforces sender allow-listing in code before any inbound text, voice note, or button click reaches `DevTaskManager`. |
| `cs_server::workflows` *(Phase 2)* | Declarative `start_dev_task` and `dev_inbox` workflows over `DevTaskManager`, keeping every prompt and label in `cs-lang`. |

### `cs-agent` (concrete CLI coding workers)

Because `cs-agent` depends on `cs-server` (and not vice versa), `cs-agent` implements `cs_server::dev_tasks::CodingWorker` in `crates/agent/src/worker/` using the existing process-group / Windows Job Object / `ChildRegistry` machinery:

| Adapter | CLI invocation (cwd = worktree) | Wire protocol | Interactive features |
| --- | --- | --- | --- |
| **Agy** (`worker::acp`) | `agy acp` (default coding agent) | ACP (JSON-RPC 2.0 over stdio) | `session/update` progress, `session/request_permission` -> `NeedsInput`, `session/prompt` follow-ups, `session/cancel` |
| **Codex** (`worker::codex`) | `codex app-server` (sandboxed to worktree) | JSON-RPC 2.0 over stdio | `thread/start`, `thread/resume`, `turn/start`, `turn/interrupt`, approval server requests -> `NeedsInput` |
| **Claude Code** (`worker::claude`) | `claude --input-format stream-json --output-format stream-json --verbose --permission-prompt-tool stdio` | Bidirectional NDJSON over stdio | Streaming assistant/tool progress, `control_request` / `control_response` for interactive permissions, `type: "user"` follow-ups |

All three workers expose the same `WorkerEvent` stream and `WorkerControl` handle, so a user can alternate between Claude, Agy, and Codex across tasks—or even launch a review task from another vendor on the same worktree branch.

### `src-tauri` *(Phase 2–3 wiring)*

- Registers user-approved project repositories (native folder picker only) and channel settings in `settings_doc.rs` (user-writable only, secrets stored in `settings.json` mode `0600`, masked in UI, never sent to models).
- Bridges `DevTaskEvent` to:
  - the stage (`stage/`) Inbox view,
  - concise local voice announcements when the user is present and idle,
  - configured `RemoteChannel` instances (including optional local TTS Ogg/Opus voice summaries via `cs-engine` and local STT transcription of inbound voice notes via `cs-engine::Transcriber`).

---

## 3. Task State Machine

```text
Queued ──► Running ◄──► NeedsInput (Permission | Question)
              │
              ├──► Done (summary + objective git diff stats & commits)
              │       └──► Settled (Merged | Discarded | KeptBranch)
              │
              └──► Failed (error reason; resumable or discardable)
```

Invariants enforced in code by `DevTaskManager`:

- A worker is always bound to one isolated worktree and branch (`cs/<slug>`), never the repository's checked-out main working tree.
- `NeedsInput` pauses until resolved by an explicit user decision (local stage click, local voice answer for non-`user_only` questions, or an allow-listed remote user action).
- Cancelling a task terminates its entire OS process tree (`Job` on Windows, process group on Unix).
- Merging a branch into the repository's target branch or deleting a worktree only runs through explicit `settle` actions, never automatically on task completion.

---

## 4. Bidirectional Remote Channels & Security

Remote channels run outbound connections only (no inbound port needs to be opened on the user's machine):

- **Telegram Bot** (HTTPS long-polling `getUpdates` + `sendMessage` / `sendVoice` + inline keyboards): native two-way Ogg/Opus voice notes backed by Clone Studio's local TTS and `transcribe-cpp` STT.
- **Discord Bot** (outbound Gateway WebSocket + REST): one thread per dev task, rich embeds with diff stats, interactive approval buttons.
- **Optional one-way notifiers**: Discord Webhook, SMTP email digest.

Security boundaries enforced in code:

1. **Pinned identity**: every `InboundEvent` is checked against the user's configured `AllowedSender` (`user_id` and `chat_id` / `channel_id`). Unknown senders are dropped before parsing.
2. **Scoped capabilities**: remote messages can inspect task status, answer `NeedsInput` prompts, send follow-up instructions to a task, or start a task on an *already-approved* project. They cannot modify settings, read secrets, approve voice clones, delete voices, or grant access to new folders.
3. **Filtered output**: outbound reports carry task title, status, concise summary, and Git diff stats—never environment variables, tokens, or raw system configuration.

---

## 5. Phased Implementation Plan

1. **Phase 1 — Core backend foundation** *(implemented)*:
   - `cs_server::worktree`: isolated Git worktrees, objective diff/commit reports, safe merge/cleanup.
   - `cs_server::dev_tasks`: persistent `DevTaskStore`, `CodingWorker` traits, `DevTaskManager` state machine.
   - `cs_server::channels`: `RemoteChannel` trait, `AllowedSender` guard, localized notification builder, bidirectional routing contracts.
   - `cs_agent::worker`: persistent stdio workers for **Agy (ACP)**, **Codex (`app-server`)**, and **Claude Code (`stream-json`)** with protocol tests.
2. **Phase 2 — Voice workflows & Projects Inbox** *(implemented)*:
   - Extended `projects` UI & host (`ProjectsScreen.tsx`, `choose_project_repository`) to attach any user-selected local Git repository.
   - Added `start_dev_task` and `dev_inbox` workflows in `cs-server` + `cs-lang` (12 languages).
   - Added concise local voice announcements via `assistant::say_alone` on `NeedsInput`, `Done`, and `Failed` when awake and idle.
3. **Phase 3 — Bidirectional Remote Channels (Telegram & Discord)** *(implemented)*:
   - Outbound-only Telegram Bot (`getUpdates` + inline keyboards + Ogg/Opus voice) and Discord Bot (Gateway WebSocket + per-task threads + buttons) in `cs_agent::channels`.
   - `RemoteBridge` router with `ChannelGuard`, localized `cs-lang` responses, local STT transcription of inbound voice notes, and optional local Ogg/Opus voice summaries.
   - `settings_doc.rs` entries (including `testConnection` actions) and 12-language UI labels in `settingText.ts` / `src/i18n/*.ts`.
4. **Phase 4 — Future enhancements** *(not built yet)*:
   - Dedicated Inbox scene in `stage/` (currently served through the `dev_inbox` stage workflow + desktop `ProjectsScreen.tsx`).
   - One-way notifiers (Discord Webhook, SMTP email digest) and multi-agent hand-off between Claude, Agy, and Codex on the same worktree.

---

## 6. Verification Status

- Verified in automated tests on Windows: `cs-lang` (including `no_words` and `private_data`), `cs-server` (`worktree`, `dev_tasks`, `channels`, workflows), `cs-agent` (`worker::{acp,codex,claude}`, `channels::{telegram,discord,router}`), `clone-studio` (`settings_doc` and crate tests), `cargo clippy --workspace --all-targets`, `npm run i18n:check`, and `npm run build`.
- **Not verified**: live end-to-end runs against real vendor CLIs (`claude`, `codex`, `agy`) inside a worktree, live Telegram Bot / Discord Bot API & Gateway connections, real Ogg/Opus voice note round-trips over Telegram/Discord, and local voice announcement playback during a real hands-free session.
