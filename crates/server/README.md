# cs-server

Clone Studio's local API: an MCP server (Model Context Protocol, Streamable
HTTP transport) on `127.0.0.1`, through which AI agents on the same machine
use the app's voices and speech-to-text. Built on the official Rust SDK,
[`rmcp`](https://github.com/modelcontextprotocol/rust-sdk), and `axum`.

The crate knows neither Tauri nor the audio devices: it runs on the
`Studio` and `HostAudio` traits (`src/studio.rs`), which the desktop app
implements in `src-tauri/src/local_api.rs`.

## Turning it on

The API is off by default. In Clone Studio's settings, switch on the local
API: the app generates an access token and shows the endpoint
(`http://127.0.0.1:47615/mcp` unless the port was changed) and a ready-made
client configuration.

## Connecting an MCP client

Any MCP client that speaks Streamable HTTP and can send a header:

```json
{
  "mcpServers": {
    "clone-studio": {
      "type": "http",
      "url": "http://127.0.0.1:47615/mcp",
      "headers": {"Authorization": "Bearer <token>"}
    }
  }
}
```

Claude Code, from the command line:

```sh
claude mcp add --transport http clone-studio http://127.0.0.1:47615/mcp \
  --header "Authorization: Bearer <token>"
```

`GET /health` answers `{"app":"clone-studio","version":"…"}` without a token,
to check that the app is there.

## Tools

| Tool | What it does |
|------|--------------|
| `list_voices` | The user's cloned voices: id, name, language, model, whether the model is installed, the default one, and each voice's tuning (`speed`), with the tunable parameters (`tunable`: range, step, default, models). |
| `list_models` | Voice models and speech-to-text models, installed or not, and the active speech-to-text model. |
| `describe_models` | Exactly which models are used and what they need: the brain answering (provider, model id, effort, where it runs, a CLI's version), and per model its repo, revision, files, quantisation, parameters, licence, installed / in use / loaded, disk size, memory needed with its source (`measured` on the project's 16 GB test machine with a note, `estimated` from the file with the rule, `unknown`), resident memory now of the process holding it, the machine's total and available memory, and whether a model not loaded would fit (`fits`, `tight`, `does_not_fit`). Optional `family`, `model_id`, `include_available`. Returns a ready `list` scene for `ui_show`. Read-only, no secrets. |
| `update_voice` | `voice_id`, `tuning` (`{"speed": 1.1}`, `null` resets): changes how a voice speaks, checked against its model's parameters, all or nothing. Never touches the recording, profile or consent. |
| `speak` | `text` (up to 2000 characters), `voice_id` (default: the last used), `play` (default true). Generates, adds the audio to the app's generated list, plays it on the user's speakers. Returns the clip id, WAV path, duration and timing. |
| `stop_speaking` | Stops what `speak` is playing, never the user's own sounds. |
| `transcribe_file` | `path` (absolute; MP3, AAC/M4A, FLAC, Ogg Vorbis, Opus (Ogg, WebM), WAV, AIFF, CAF, ALAC, or the audio of an MP4/MOV/MKV/WebM video; not AMR nor WMA; at most 10 min and 200 MB), optional `language`. |
| `listen` | Records the microphone for `seconds` (1 to 30, default 5) and transcribes. Fixed length, no stop on silence. |
| `request_voice_clone` | `audio_path` (3 to 30 s, same formats as `transcribe_file`), `name`, `language`, `model`, optional `transcript`. Does **not** clone: queues a request for the user to approve in the app. |
| `get_clone_request` | `request_id`: `pending`, `cloning`, `approved` (with `voice_id`), `rejected`, `failed` (with `error`) or `expired`. |

The same tools, through the same code (`Tools::run`, transport-neutral),
are what Clone Studio's in-app assistant (`crates/agent`) calls: MCP is one
caller of the tool layer, the assistant another.

Tool errors start with their code: `Error (busy): …` means another agent
call is using a model or a device; retry a few seconds later. Other codes:
`invalid_argument`, `not_found`, `unavailable`, `failed`.

## Security

- Bound to `127.0.0.1` only.
- Every `/mcp` request needs `Authorization: Bearer <token>`; the token is 256
  random bits, compared in constant time, never logged. Regenerating it in the
  app takes effect at once.
- `Host` must be `127.0.0.1:<port>` or `localhost:<port>` (DNS rebinding), and
  any request carrying an `Origin` header is refused: web pages cannot call
  the server, and no CORS header is ever sent.
- Request bodies are capped at 256 KiB.
- Files are only read, only audio, only by absolute path, with size and
  duration caps.
- Agents can never clone a voice: they can only queue a request, which the
  user approves in the app with the explicit consent checkbox.

## Trying it without the app

```sh
cargo run -p cs-server --example serve -- 47616
```

starts the server on a fake engine (two demo voices, a tone instead of
speech, no audio devices), prints the endpoint, the token and the
`claude mcp add` command, and lets you approve or reject clone requests by
typing `approve <id>` or `reject <id>`.
