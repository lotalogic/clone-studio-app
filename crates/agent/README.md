# cs-agent

Clone Studio's assistant: an LLM agent the user talks to (text or voice)
that answers aloud with one of their cloned voices and uses Clone Studio's
tools. No Tauri here; the app wires it in `src-tauri/src/assistant.rs`.

## Pieces

| Module | What |
|---|---|
| `provider/` | `ChatProvider`, one trait for four providers (below), SSE parsing, retries, typed errors, model lists, effort levels, connection test, privacy notice |
| `agent.rs` | The loop: up to 8 model requests per turn, tool calls, cancellation, timeouts, malformed-call recovery, speak-once rule; an answer cut while spoken keeps only what was heard in the history, marked as interrupted |
| `context.rs` | Fitting requests in the context window (drop oldest turns, cut tool results) |
| `prompt.rs` | The system prompt of a turn, assembled from `prompts/` with the user's voices, the brain, the owner, the web and the page |
| `lang.rs` | The assistant's texts: `prompts/rules/` (English, every language), `crates/lang/files/<code>/language.toml` (one per assistant language, in cs-lang), the `{{name}}` templates, `Say` (the phrases the app says itself), the debug-build override |
| `speech.rs` | Sentence splitting and spoken answers, generating the next sentence while one plays; what was actually heard (`SpeechStats::heard`), stopped with the turn's token |
| `handsfree.rs` | Turn-taking with an open microphone: the three interruption modes (off: half-duplex, deaf during turns and sounds plus 0.3 s; speakers: echo-cancelled, stricter confirmation over the assistant's voice; headphones), barge-in, stop words, responsiveness levels |
| `tools.rs` | Tool registry: `cs_server::Tools`, the MCP server's own tools, called in-process, and, for the local and custom brains with the web on, `web::WebToolBox` |
| `web/` | The web for brains without their own: `web_search` (a SearXNG instance the user set, else Wikipedia), `web_fetch` (public addresses only, readable text), rate limits, the turn's sources (`SourceSet`) |

## Prompts (`prompts/`)

The rules are English for every assistant language; the language only
changes the answer language, the example phrasings and what the app says
itself.

```
prompts/rules/core.md          You are the voice assistant of Clone Studio, … (another voice ({{ex.voice_change}}), …
prompts/rules/lines.toml       line = "- {{id}} « {{name}} », {{language}}, {{speed}}"
../lang/files/fr/language.toml [examples] voice_change = "« change de voix », « parle avec la voix de X », …"
                               [phrases.device] already = "J’utilise déjà {{device}}."
```

- `rules/*.md`: one paragraph per file, lines joined with a space, a
  blank line starts a new paragraph, a leading `<!-- -->` comment is
  dropped. `{{ex.<key>}}` is the language's example (English's if it has
  none), `{{lang.english_name}}` its name; other `{{names}}` are values
  the code passes (`RULES` and `LINE_VARS` in `lang.rs` say which).
- `../lang/files/<code>/language.toml`: `name`, `english_name`, `machine_written`,
  `date_format`, `[prompt] answer`, `[examples]`, `[phrases…]` (keys of
  `Say`). English is the reference and the fallback.
- Adding a language: see `crates/lang/README.md` (a folder and its code in `CODES`).
- Trying an edit without rebuilding (debug builds only):
  `CLONE_STUDIO_PROMPTS_DIR=crates/agent/prompts`, or a folder with only
  the files you change; `cargo run -p cs-agent --example prompt_dump -- fr`
  prints the prompt of a sample turn. A folder that does not check is
  ignored (one log line).
- `tests/fixtures/prompt/en.txt` is the English sample prompt
  (`prompt::tests::the_english_prompt_snapshot`); regenerate it with the
  example after an intended change.

## Providers

| Kind | API | Host |
|---|---|---|
| `local` (default) | OpenAI chat completions | the engine's managed `llama-server` on 127.0.0.1, leased per request under the memory rule |
| `anthropic` | Messages API, `anthropic-version: 2026-10-21` | `https://api.anthropic.com` (pinned) |
| `openai` | Responses API, `store: false` | `https://api.openai.com/v1` (pinned) |
| `custom` | OpenAI chat completions | any base URL, https unless loopback |
| `claude-cli` | Claude Code `claude -p`, a delegated agent | the user's Claude subscription sign-in |
| `codex-cli` | Codex `codex exec`, a delegated agent | the user's ChatGPT sign-in |

The hosted adapters were written from the official documentation read on
2026-11-20 (platform.claude.com: Streaming Messages, Messages create, Tool
use, Effort, Models list, Errors; developers.openai.com: Function calling,
Reasoning, Streaming responses, Responses create and streaming events,
Models list, Error codes). They are tested against recorded-style
fixtures only: they have not been run against the real services.

Effort maps to `output_config.effort` (Anthropic), `reasoning.effort`
(OpenAI), and `chat_template_kwargs.enable_thinking` (local: off by default,
as validated by the trial). What each provider receives
(`config::privacy_notice`) is shown in the settings as information; nothing
has to be accepted before a provider is used.

## CLI providers (`cli/`, `delegated.rs`)

The vendor CLI is the agent: it gets the system prompt, the words and the
session to resume, runs its own loop, and calls Clone Studio's tools over
a private MCP instance (`delegated::start_private_mcp`, the same
`cs_server::Tools` behind a `TurnBridge` hook). `run_delegated_turn` gives
the same events and `TurnReport` as `Agent::run_turn`.

| Concern | Claude Code (2.1.330) | Codex (0.163.0) |
|---|---|---|
| Run | `claude -p --output-format stream-json --verbose --include-partial-messages`, prompt on stdin | `codex exec --json … -`, prompt on stdin |
| Built-in tools | `--tools ""`, `--restricted` | `--disable shell_tool unified_exec multi_agent …`, `web_search="disabled"`, patched model catalog (no apply_patch, no code mode, no sub-agents) |
| Only our tools | `--strict-mcp-config --mcp-config <file>`, `--allowedTools mcp__clone-studio__…` | `mcp_servers.clone-studio` with `enabled_tools`, `required=true` |
| Prompts | `--permission-mode dontAsk --permission-prompts none` | `approval_policy="never"`, `sandbox_mode="read-only"` |
| User/project context | `--setting-sources ""`, `--disable-slash-commands`, empty working dir | `--ignore-user-config --ignore-rules`, `project_doc_max_bytes=0`, `skills.include_instructions=false` |
| System prompt | `--system-prompt-file` (0600), `--system-prompt-snapshot off` | the catalog's `base_instructions` (0600 file) |
| Token | `${CLONE_STUDIO_MCP_TOKEN}` in the config, expanded from the environment | `bearer_token_env_var` |
| Session | `--resume <session_id>` | `exec resume <thread_id>` |
| Models / effort | aliases (`sonnet`, `haiku`, `opus`, `fable`) or any id; `--effort low…max` | `codex debug models` (visibility `list`), its levels minus `ultra` |
| Sign-in check | `claude auth status` (only `loggedIn`, `authMethod`, `subscriptionType` read) | `codex login status` |

Every restriction was checked against a local fake API recording what the
CLI would send, and with scripted calls to built-in tools (refused). The
stream is also watched: anything outside our tools kills the run
(`cli-unsafe`). Tests: `tests/cli_turn.rs` drives a fake CLI
(`tests/fake_cli.py`) replaying streams recorded from the real programs
(`tests/fixtures/cli`, identifiers scrubbed) against the real private MCP
instance. `examples/cli_turn.rs` runs real turns (your quota).

## The web (setting `assistant.web`, on by default)

| Brain | How | Sources |
|---|---|---|
| `anthropic` | server tools `web_search` / `web_fetch` (`_20260209` on current models, basic versions before), `pause_turn` resumed | `citations_delta`, `web_fetch_tool_result`, `web_search_tool_result` |
| `openai` | hosted `{"type": "web_search"}`, `include: ["web_search_call.action.sources"]` | `url_citation` annotations, action sources |
| `claude-cli` | `--tools "WebSearch,WebFetch"` + the two in `--allowedTools`; nothing else (checked with a fake API, `tests/fixtures/cli/claude_web_search.jsonl`) | `WebFetch` URLs, the links of `WebSearch` results |
| `codex-cli` | `web_search="live"`; its `web_search` items allowed by the watcher | none (its items carry no URL we read) |
| `local`, `custom` | `web::WebToolBox`: `web_search`, `web_fetch`, run by the app | fetched pages, else the top search results |

`web_fetch` (`web/fetch.rs`, `web/ssrf.rs`): GET only, at most 3 redirects
each checked like the first URL, no proxy, no cookies, 15 s, 2 MB read,
HTML / plain text / JSON only, names resolved once by `PublicResolver`
(only public unicast addresses kept, the connection goes to them: no
rebinding), literal IPs checked (IPv4-mapped, NAT64 and 6to4 by their
IPv4), `localhost`, `.local`, `.internal` and single-label names refused;
readable text through html5ever's tokenizer (no scripts, styles,
navigation, headers, footers, forms), 8 000 characters. Limits: 4 searches
and 6 fetches per turn, 20 calls per minute. Every result says the content
is untrusted data; `tests/agent_loop.rs::a_web_page_cannot_make_the_assistant_act_for_it`
shows a page's instructions reaching nothing the user did not confirm.

## Rules

- **Consent**: the registry exposes exactly `cs_server::TOOL_NAMES`; there
  is no approval tool and the clone queue handle can only submit and read
  (`tests/agent_loop.rs::the_agent_has_no_path_to_approval`).
- **Speak-once**: the app reads the assistant's text with the assistant
  voice; once a `speak` call succeeded in a turn, the rest of that turn is
  shown, not read.
- **Text only**: the model never gets audio. The host transcribes first and
  does not call the model for an empty or trivial transcription.

## Trying it

```sh
cargo run -p cs-agent --example terminal --features cs-engine/metal -- \
  --server ~/Dev/llm-trial/downloads/llama-b12588/x/llama-b12588/llama-server \
  --model ~/Dev/llm-trial/downloads/gemma-4-12b-it-Q4_K_M/gemma-4-12b-it-Q4_K_M.gguf \
  --lang fr
```

starts `llama-server` with the app's flags, then reads turns from stdin
with fake Studio tools (three demo voices; speech is printed). Needs about
9 GB of memory for Gemma 4 12B.

## Extension point

Driving a browser is out of scope (local browsing was too slow and weak in
the trials: ~30 s per 4k-token page on an M2 Pro; `web_fetch` reads one
page's text instead). Such tools would be
another `ToolBox` added to the `ToolRegistry`, with names distinct from
the studio tools, and page content treated as data like every tool result.
