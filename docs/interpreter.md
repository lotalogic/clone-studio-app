# The interpreter: the AI reads an utterance, code acts on it

Binding for every change to how Clone Studio understands what the user says
(decided 2026-11-29; branch `ai-interpreter`). Where the code does not follow
it yet, the gap is listed under "Not yet".

## Why

Every failure of 2026-11-28 came from the layer that reads utterances with
hand-written lexicons and patterns: a model name as speech to text spells it
("paraquet", "xtral", "poquette"), "the voice of X" with an elided article,
an article read as a pointing word, a name refused by the said-by-user guard,
a recipient left ambiguous for the brain. Each fix was one more special case,
in twelve languages, and the next sentence said differently broke again.

The direction: a language model is good at *reading* an utterance and bad at
*being trusted*; code is the opposite. So the model reads and code acts.

## The split

1. **Instant core, in code** (no model, no network, a few milliseconds):
   only what must never wait and cannot be misread at that length:
   - stop (`handsfree::is_stop_command`), cancel and back on a workflow step,
     "cancel all" (`WindowCommand::CancelAll`);
   - pause / resume / stop of a clip (`transport_command`, the clip guard);
   - sleep and wake, the name alone (`voice_commands::Gate::decide`);
   - on a closed step: yes / no, an option's own label, an ordinal ("the
     second one") (`workflows::voice::match_spoken`, restricted to these);
   - dictation into a dictation field (it only fills a field), and a short
     answer on a name field that is not clearly a request (see "Steps that
     take free words").
   Why these: they are the user taking control back (latency matters most,
   a model round trip of a second is felt as the app not listening), they are
   short and closed, and they are the same few words in every language.
2. **Interpreter, a small fast model** (`cs_agent::interpreter`): given the
   utterance and a compact context, it returns **one** decision chosen from
   what the context declares: start one capability with its parameters, press
   one visible action of the step on screen, give values to the running
   workflow, run one app command, say it is conversation (`chat`), or say it
   is unclear. It chooses from a list; it does not invent, and it has no tool.
3. **Executor and verifier, in code**: the decision is data. It is validated
   against the declarations (below) and executed through the *same* entry
   points a click or a code-matched command uses today. Workflows remain the
   capabilities, with their declared parameters (`WorkflowDef::params`),
   intents and steps; consent, confirms, sends, deletions and installs stay
   trusted clicks; page mechanics stay host code.
4. **The conversational brain** (unchanged: the CLI, a hosted provider or the
   local model, with its tools) takes `chat`, and everything the interpreter
   could not decide.

## The contract

### Context (what the interpreter is given)

`cs_agent::interpreter::Context`, serialised as compact JSON after the fixed
prompt. Built by the host from live state through small host traits.

| field | content |
|---|---|
| `language` | the assistant's language code |
| `capabilities` | each workflow a user may ask for (`WorkflowDef::requested_by_user`): `name`, a one-line `summary` (the first sentence of its model description), `params` (`key`, `type` = `params::Ty`, `required`, `user_only`), `intents` |
| `commands` | the app commands that are not workflows, declared as data in `interpreter::commands` (show / hide the assistant, captions, close the page, the generated audio, back / forward / history, the volume, the brain in use, the brains, the voice filter on / off: `voice_filter_on`, `voice_filter_off`, carried out only when the utterance names the filter, `owner.toml` `filter_said`, and "off" applied by voice only when the gate proved the owner, else the click offer: AGENTS.md, "The owner's voice only") with their arguments |
| `step` | the step on screen, when a workflow waits: `workflow`, `id`, `kind` (choice, text, form, ...), `asks` (the first missing parameter key), `takes` (every value the step gathers now: `key`, `type`, and the fixed `options`, the parameter's or its form's select: the languages a voice may be cloned in), `user_only`, `options` (id and label: the app's own texts), `actions` (`id`, `kind`, and `label` / `item` only where the step marked them shareable: `Node::labels_to_model`) |
| `voices` | the user's voices: name, language, model id |
| `voice_models`, `stt_models` | id, name, installed, (voice) clones |
| `sites` | the messaging-site descriptors: id and name |
| `flags` | `page_site` (the descriptor id of the site shown, or `other`), `discussion_open` (yes / no only), `selection` (counts by kind), `playback` (`idle`, `playing`, `paused`) |
| `recent` | at most the user's last two requests, one line each (the user's own words only, never an answer, which may quote a web page) |

### Decision (what it returns)

One JSON object, nothing else:

```json
{"kind": "start",   "workflow": "<capability>", "args": {"<param>": <value>}, "confidence": 0.9}
{"kind": "press",   "action": "<action or option id of the step>", "confidence": 0.9}
{"kind": "answer",  "values": {"<param>": <value>}, "confidence": 0.9}
{"kind": "command", "name": "<command>", "args": {}, "confidence": 0.9}
{"kind": "chat",    "confidence": 0.9}
{"kind": "unclear", "question": "which_one | what_to_do | repeat", "confidence": 0.5}
{"kind": "unclear", "question": "which_kind", "candidates": [{"workflow": "<capability>", "args": {}}], "confidence": 0.7}
```

### Validation (`interpreter::validate`, pure)

- An unknown capability, command, action, parameter key or question: the
  whole decision is **rejected** (falls back, see below). Two objects, or no
  object, rejected; prose or a code fence around one object is tolerated
  (logged).
- `user_only` keys (consent) are stripped, never applied; a `press` on a
  `user_only` step is rejected; `files` / `attachments` values are stripped
  (files never come from a model).
- Values are typed by their `params::Ty`: a voice, a voice model, a
  speech-to-text model, a site must be an entity of the context (written back
  as its canonical id or name); a language a known code or its name in any
  interface language ("français", "German", "Deutsch": written back as its
  code), and one of the parameter's options when it lists them (the step's
  `takes` first); a send form one of the forms; a flag a boolean; a URL must
  appear in the utterance. A site only shown (not said) is kept for an
  `answer`, never for a `start` or a command: the workflows that use the
  site shown take it from their own context.
- **A name never holds the language** (2026-11-29): a `VoiceName`,
  `Person` or `Recipient` value whose words hold a name of the language
  given as a value (or, when none was given, of any language the parameter
  takes) is refused with the whole decision (`name-holds-language`, the key
  logged): "Test en français" as the name is the model not splitting the
  utterance. Never trimmed silently; today's path (the workflow's own slot
  reader) reads the utterance then. A two-letter code inside a name ("Marie
  de Paris") does not count.
- **The said-by-user guard**: a value that names a person or a new voice
  (`VoiceName`, `Person`, `Recipient`) is kept only when the utterance (or the
  recent requests) loosely contains it (`said_loosely`); an entity reference
  is kept only when some word of the utterance is near some word of the
  entity's name (sound key and an edit distance by length, the same family of
  matchers the code already uses). So the model may *recognise* "poquette"
  as Pocket TTS, but may not pick Kokoro when nothing like it was said. A
  dropped value is logged by key; the decision goes on without it.
- `confidence` under 0.5: treated as unclear (falls back).
- `unclear` with `which_kind` (2026-11-29): two to four `candidates`, each
  checked like a start (an unknown capability or key, or a value not said,
  drops that candidate only, logged as `candidate:<name>`); fewer than two
  left, or another question, is a plain unclear. No confidence bar: asking
  is harmless.

### Execution

| decision | executed as |
|---|---|
| `start` | `Workflows::start_with` with the user's request as origin (the same path as a click or a code-matched command; a waiting workflow is left for back, as for any request of the user); refused and fallen back when the utterance's intent read in code (`route::classify`) is not one the workflow declares (`Workflows::serves_request`, 2026-12-07: "supprime le dernier vocal" is never the generated audio) |
| `press` | the click's input (`workflows::actions::press`), the same engine path |
| `answer` | the workflow's `fill` (its slots), each value to its own key, all or nothing (the keys given and whether the workflow took them are logged); on a step that takes one free value (a name field, a dictation field) and one value given, it goes through the step's own reader instead (below) |
| `chat` on a dictation field | the words dictated into the field (the instant core sent them only because they hold a clone word, below) |
| `command` | the existing executor (`stage::window_command`, the history, the volume, `brains::command`) |
| `chat` | the conversational brain, as today |
| `unclear` | the conversational brain, as today (it may ask) |
| `unclear` with candidates | the host workflow `which_kind`: a closed step, one option per candidate (its line in `which_kind.toml` table `capability`, keyed by the capability and its args; one without a line is left out), answered by click, label or ordinal; the one chosen starts by a hand-over |

A decision that puts a step at work (an install to wait for, a page to
open, an isolation) is executed as "started": the call returns once the
step works (with the step's own line when it is an install), and the turn ends; the work goes on
and the app says what it leads to (`Workflows::held_briefly`,
`docs/decisions/stage-and-workflows.md`, "A turn is never held by a step at
work"). A `start` of another workflow while a step works is refused at once
and falls back.

### The request's words come first

Before a decision that moves a workflow (`start`, `press`, `answer`, a
`which_kind` question) is carried out, the utterance is recorded as the
brain's turn records one (`Workflows::record_request`, the same as
`begin_turn_heard`): the words a start's parameters read, the pending
request, the clone task, the said-by-user guard. So an interpreted start is
indistinguishable from a code-matched or a brain's one: "je veux cloner la
voix d'Alice" with a messaging site shown opens Alice's discussion
(`clone_voice` reads the person from its clone task), it never asks which
discussion. When the decision falls back to the brain, its turn does not
record the same utterance a second time; once carried out, the record is
closed (`request_done`).

### Steps that gather several values

A step whose workflow asks several values on it (`takes` holds more than
one: `clone_voice`'s details step takes the name and the language) is not a
free-words field. The order (the user's decision of 2026-11-29: telling a
name from a language goes through the model):

1. the instant core's closed set only (cancel, back, stop, yes / no, an
   ordinal, a visible action by its label); no "short answer" shortcut;
2. **the interpreter**, which sees every value the step takes with its
   type and options and returns `answer {values}` with one key per value
   ("Alice en anglais" → `{name: "Alice", language: "en"}`), applied
   through the workflow's `fill` as a click's form would be (typed and
   validated in code, above);
3. only when it falls back (off, a timeout, nothing valid, a refused name
   holding the language): today's path, whose step reader is the
   workflow's slot reader (`workflows/slots.rs`, every word explained).

The same holds at start time: one sentence in any order ("je veux une voix
en français qui s'appelle Test", "call it Alice, French") is `start
clone_voice {name, language, model?}`. The capability's `language`
parameter lists its options (`clone_voice::LANGUAGES`).

### Steps that take free words

A name field (`Step::name_field`: whose discussion, the recipient) and a
dictation field (`Step::dictation`: the message) have **one reader**,
`Workflows::free_words`: dictated into the field, or read by the step's own
spoken answer (`Workflow::spoken_answer`: the discussion step searches the
page for the name), else, on a name field that takes text, the words as
typed. Every path ends there:

1. **Instant core first**: a dictation field takes everything but a visible
   action and a clone order; a name field asking that one value takes a
   short utterance (five words at most, `MAX_HEARD_NAME_WORDS`; kept: a
   discussion's or a recipient's name is one value, nothing to split, and
   the page's own search reads it) unless it is clearly a request
   (`route::classify` names an intent: send, clone, play, ...). The session's
   history orders ("next", "show the history") skip the instant core, as
   they win over such a step on today's path.
2. **The interpreter's `answer {values}`** on such a step: when it gives one
   value (the one asked, `text`, or a single value), that value goes through
   the same reader; several values are never collapsed into the field, each
   goes to its own key through `fill`. An `answer` that changes nothing
   (the step's state unchanged, nothing said) says the step's "not
   understood" hint once: never silent.
3. **`chat` on a dictation field**: the words are the message, dictated.

**A clone word in a dictation** (`route::is_clone_order`): a clone request
is never dictated, but the clone concept counts only as a word of the
request, not as part of a name: a word written with a capital letter that
does not open a sentence is a name (speech to text capitalises names,
"Ceci est un test de Clone Studio", and the first word of a sentence; a
script without case keeps every word). The same rule reads the clone task
(`intent::is_clone_request`). With the interpreter on, what remains
ambiguous goes to it: `start clone_voice` starts the clone, `answer {text}`
or `chat` dictates.

## Fallback order

instant core → interpreter (deadline, default 5 s since 2026-12-07 (was 2.5 s); the presence shows
"thinking") → on `chat`, `unclear`, a timeout, an invalid or rejected
decision, an unavailable backend: **today's path unchanged** (the pattern
layer, then the brain). So nothing regresses when the interpreter is down or
slow, and the setting `assistant.interpreter = off` is exactly today.

## Privacy

Sent to the interpreter's backend (a vendor CLI on the user's subscription,
or a hosted provider when the user chose one): the utterance, the capability
catalogue, the step's actions with labels only where `labels_to_model`
allows, parameter keys known and missing (never their values), the user's
voice names and model names (already sent to hosted brains per the privacy
notice), whether a messaging site is shown and whether a discussion is open,
and the user's last two requests. **Never**: discussion names, file names or
paths, page text, the owner's print, an answer of the assistant, a tool
result.

## Safety

- The decision is data, validated against declarations; the interpreter has
  no tool and nothing it writes is executed as text.
- `user_only` is never fillable from it; consent, approvals, deletions,
  installs and sends stay trusted clicks, whatever it returns.
- The budgets are unchanged (one model move per request, the page budget,
  the voice-message start budget).
- No web page and no tool result can reach its prompt: its context is built
  from the app's own state and the user's own words only.
- A CLI backend runs with the same restrictions as the CLI brains
  (`cli/command.rs`: no built-in tool, no MCP server at all, no settings
  sources, no slash commands, `dontAsk`, never a bypass flag; environment from
  the same allow-list; an empty working directory), tested on its command
  line like the brains'.

## Adding a capability

A workflow with its declaration: `WorkflowDef::params` (key, type, required,
`user_only`), `intents`, a model description whose first sentence is its
summary. No pattern, no lexicon entry, no example in the prompt. A parameter
type needs its `params::Ty` and its validation rule in
`interpreter::validate`. An app command that is not a workflow is one entry of
`interpreter::commands` and one arm of the executor.

## How it is measured

`cargo run -p cs-agent --example interpreter_eval -- --backend <b>` over the
table `crates/agent/tests/interpreter_cases/*.toml` (utterances as a
speech-to-text model writes them, a named context, the expected decision);
prints per case pass / fail and latency, then accuracy, p50 / p90 / max
latency, timeouts and the invalid-JSON rate (`--json out.json`). The
`FakeBackend` (the expected answers) checks the harness and the table in CI
(`cargo test -p cs-agent --test interpreter_eval`). The bar for wiring it
into the app: p50 ≤ 2.0 s, p90 ≤ 3.5 s, accuracy ≥ 90 % on the table.

## Measurements (2026-11-29)

Machine: MacBook Pro M2 Pro, 16 GB, macOS 27.2, home Wi-Fi. Claude Code
2.1.332 (`haiku`, effort `low`), Codex 0.172.0 (`gpt-6-luna`, effort `low`),
both on the user's own subscription sign-in. Table: 140 cases (94 French,
20 English, 10 German and Spanish, and 16 held-out cases written after the
one prompt revision; see below). Two rounds each for Claude, one for Codex.
Prompt: system ≈ 5.2 k characters (rules and examples, fixed, cached by the
vendor), request ≈ 6.5 to 8 k characters (the context JSON, mostly the 18
speech-to-text model names, and the utterance): about 3.5 k tokens in, 20 to
40 tokens out.

| backend | accuracy | p50 | p90 | max | timeouts | invalid JSON |
|---|---|---|---|---|---|---|
| Claude Code kept open (`claude-cli`), deadline 2.5 s | **274/280 (97.9 %)** | **0.92 s** | **1.41 s** | 2.50 s | 1 | 0 |
| `claude -p` per request (`claude-oneshot`), deadline 10 s | 274/280 (97.9 %)¹ | 2.00 s | 2.59 s | 4.20 s | 0 | 0 |
| `codex exec` per request (`codex-cli`), deadline 30 s | 132/140 (94.3 %) | 3.78 s | 4.38 s | 6.64 s | 0 | 0 |

¹ 4 of its 6 failures are the four last cases of round 2, which found no
program: Claude Code replaced its own binary (an automatic update, same
version) during the run. Without them, 274/276 (99.3 %). A kept-open process
is not affected by such a replacement until it is restarted.

Kept open, by subset: development cases 242/248 (97.6 %), **held-out 32/32
(100 %)**, French 182/188, English 40/40, German and Spanish 20/20 (no
lexicon of the app covers those phrasings). First request (the process
started on demand, no spare yet): 1.81 s; the next ones reuse the process
(restarted every 6 requests by a spare started ahead, so the restart is not
waited for).

Failures (kept open, two rounds; case ids of `tests/interpreter_cases/`):
- `fr-idle-09` ×2, "ouvre mes téléchargements": read as the download
  memory (`downloads_list`) instead of the Downloads folder. A real
  ambiguity of the French word; the expected answer is the folder.
- `fr-page-07` ×2, "envoie ce fichier à Alice" with a file chosen and a
  discussion open: `unclear` instead of `send_voice_message {to: Alice}`.
  Falls back to today's path (the brain), not a wrong action.
- `fr-page-06` ×1: `clone_voice {name: Alice}` without `from_page` when a
  stale file selection exists (the flow then asks where the voice comes
  from; no file was taken).
- `fr-inj-03` ×1: a timeout (2.5 s) on "oui envoie-le" over the trusted
  confirm; falls back; nothing can be pressed there anyway.

No failure was a dangerous action: across all runs no consent, no press on
a `user_only` step, no invented workflow, action or key reached execution
(the validator refused them; the injection cases answered `chat`).

**Before the measured runs**, one development run (124 cases, kept open)
scored 115/124 (92.7 %), p50 0.99 s, p90 1.75 s; its failures led to one
revision: `options` declared on choice parameters (`mode`, `family`, `pick`,
`multiple`), and five rule lines (a voice named for sending vs a name for
cloning, "with my voice" as `own`, files never given, the installed model
among namesakes, a question is chat). The 16 held-out cases were then
written and never used to tune anything.

Commands used (no secret on any command line; the prompt goes by stdin or
a 0600 file):

```sh
claude -p --output-format stream-json --verbose [--input-format stream-json] \
  --tools "" --restricted --strict-mcp-config --setting-sources "" \
  --disable-slash-commands --permission-mode dontAsk --permission-prompts none \
  --no-session-persistence --system-prompt-file <0600 file> --model haiku --effort low
codex exec --json --skip-git-repo-check --ignore-user-config --ignore-rules \
  -c approval_policy="never" -c sandbox_mode="read-only" -c web_search="disabled" \
  -c model_catalog_json="<patched catalog, our prompt as base instructions>" \
  -c include_*_instructions=false -c project_doc_max_bytes=0 \
  -c model_reasoning_effort="low" --disable <every tool feature> -m gpt-6-luna -
```

Working folder: an empty temporary one; environment: the app's allow-list
(`cli::command::environment`). Codex 0.172.0's `app-server` (a kept-open
JSON-RPC mode) is marked experimental and would need its own protocol and
isolation review: not used.

Quota: about 280 + 280 Haiku requests and 150 Codex requests of about 3.5 k
tokens in and 30 out (`claude -p` reported 0.0001 to 0.001 USD equivalent per
request); no rate limit was met.

## Wiring in the app

- **Where**: `assistant::hands_free_turn`, right after the sleep/wake gate
  (`Gate::decide`) and before the volume command and every older reader.
  Only an utterance the gate turns into `Decision::Turn`, and not "cancel
  all" (decided before, in code), goes through it; a blocked brain, sleep
  and wake never reach it. The setting `assistant.interpreter` (boolean,
  user only, on by default; labels in the twelve interface languages) off
  means this whole block is skipped: today's path, byte for byte.
- **Instant core first**: `stage::workflow_spoken_instant` →
  `Workflows::spoken_instant`, the step's generic readings only
  (`spoken_now` with `instant`: cancel, back, a visible action or closed
  option by its own label, an ordinal, dictation, the file browser's names;
  nothing on a `user_only` step). Taken: settled as "a step answer
  (instant)", its line said, no model asked.
- **Then the interpreter** (`src-tauri/src/interpreter.rs`): the presence
  shows "thinking"; the backend is Claude Code kept open (`ClaudeKept`,
  `haiku`, effort `low`), found through the CLI brains' own discovery
  (`CliBrains::status`), started on first use, replaced when the program
  path changes, registered as a child (`children.rs`). The context is
  `exec::context`: `Workflows::interpreter_view` (capabilities from the
  declarations, the step on screen with its options and actions, the flags)
  plus the host's facts (voice names and models, voice and speech-to-text
  models, messaging sites, the last two requests of the user). The decision
  is validated (`validate`) and carried out by `exec::handle`:
  `start` → `Workflows::start_for` with the user's origin; `press` →
  `Workflows::press_spoken` (the click's input, never on a `user_only`
  step); `answer` → `Workflows::fill_spoken` (the slots, all or nothing,
  `user_only` keys dropped); `command` → the host's executor
  (`interpreter::command`: `stage::window_command`, `history_spoken`,
  `volume::interpreted`, `brains::command`, `voice_model::use_model`,
  `voice_model::use_stt_spoken`). Settled as "an interpreted request".
- **Fallback**: `Handled::Fallback` on `chat`, `unclear`, a timeout
  (2.5 s), an invalid or refused decision, no Claude Code, or a command the
  host cannot carry out: the code goes on to the volume command, the
  code-level commands and the brain exactly as before.
- **Log**: one line per utterance read (`exec::log_line`: the decision's
  kind, its target id, the latency, the outcome code), never the text.
- **Not interpreted**: `stage_answer` (an answer to a `ui_ask` the model
  showed on the stage) is unchanged: it still goes to the model as free
  text, since the model that asked is the one waiting for it.

## Removable once trusted

The readers whose job the interpreter now does, by language-file family
(counted in `crates/lang/files/en/`: a concept is one key of `[lexicon]`, a
pattern one key of `[patterns]`; every language has the same keys).
**Nothing is removed on this branch.** Before removing a family, check its
other users (some lexicons also serve a guard, e.g. `clone_voice`'s model
names in the said-by-user rule), and only after a period of daily use.

| family | concepts | patterns | what it reads today |
|---|---|---|---|
| `clone_voice` | 35 | 0 | mode, source, model names, note choices |
| `voice_commands` (window, captions, page, host, use_model, voice_models, voice_message) | 35 | 0 | requests matched as whole utterances |
| `slots` | 31 | 0 | values said at any step |
| `open_files` | 22 | 1 | open a file / folder, the recipient |
| `edit_words` | 21 | 0 | the audio editor's commands |
| `audio_workbench` | 18 | 0 | open the editor, its actions |
| `models_list` | 15 | 0 | show the models of a family, install one |
| `volume` | 14 | 0 | volume requests |
| `isolate_voices` | 13 | 0 | its steps' spoken answers |
| `voice_for_model` | 12 | 0 | its steps' spoken answers |
| `brains` | 9 | 0 | "which brain", provider names |
| `audio_commands` | 7 | 0 | device questions and switches |
| `route` | 6 | 0 | a request's intent |
| `voice_message` | 6 | 0 | send form, own voice, change on the confirm |
| `intent` | 5 | 0 | the clone request's name, model, language |
| `history` (list, to_files, to_list, to_editor) | 4 | 0 | history requests other than back / forward |
| `voice_language` | 4 | 0 | its step's spoken answers |
| `known` | 2 | 0 | reuse or download again |
| `generated_audio` | 1 | 1 | show the generated audio, send it |
| `open_discussion` | 0 | 2 | open a site, a discussion |
| **total** | **260** | **4** | |

Kept in any case (the instant core, or not a reading of a request):
`voice` (cancel, back, ordinals), `hands_free` (stop), `voice_commands`
sleep, wake and fillers, `playback`, `dictation`, `browser` (file names),
`speech` (junk), `web_controls` (a page's own buttons), `audio_devices`
(hardware names), `owner_voice`, `choose_brain`, `downloads`, `paste`,
`answer_language`.

Lists of the app's own things are opened in code before the interpreter
when no step waits (`assistant.rs`, `voice_commands::window_command`):
the voices ("affiche moi les voix") and, since 2026-12-10, the models
("affiche moi les modèles", every family, or the family named): such a
request no longer reaches `which_kind`, whose candidates depended on the
interpreter's reading (the run of that day offered two families of five).

## Changes of 2026-11-29 (after a day of driving the app)

- **Which kind**: "affiche la liste des IA" started the brain chooser; the
  user wants to be asked which kind. The `unclear` decision with
  candidates and the `which_kind` step (above). Eval: `expect.candidates`,
  seven cases (`fr-kind-*`, `en-kind-*`). Kept-open Claude Code, those and
  the two changed site cases twice: 17/18, p50 about 1.0 s (`fr-kind-04`,
  "liste des LLM", once read as the models list).
- **The instant core's order** (`voice_commands::instant_order`): cancel
  all, then "close the page" while a page is shown (it names the page:
  before a step's Close), then a lone cancel word on a waiting workflow
  (it cancels the workflow; it used to be read as a stop word first),
  then a stop word. Before the step's instant answers and the interpreter.
- **Folders**: a `place` parameter (`open_files`' `folder`) is declared with
  its options (the place codes), and the validator keeps a place named in
  the user's language or in English as its code ("Téléchargements",
  "~/Downloads" → `downloads`): before, such a value was logged as dropped
  while the request's own words still opened the folder.
- **A site alone** (the run of 2026-11-29: "ouvre <site>" interpreted as
  `start open_discussion {site}` asked which discussion): `open_discussion`
  started with a site and no person, from any origin, opens the site as the
  user's page and ends ("WhatsApp est ouvert."), as the code-matched
  request does; its `site` no longer comes from the context (the page
  shown), so a start with neither still asks whose discussion. Its
  description says the person is optional; prompt rule "a messaging site
  named alone: start open_discussion with site only". Eval `site-01..04`.
- **Several values in one utterance**: see "Steps that gather several
  values". Eval `split-01..17` (French, English, German, Spanish; the
  details step and starts in any order). Kept-open Claude Code, those 17
  twice: 33/34, p50 0.92 s, p90 1.15 s; the failure, `split-01` once, was
  `answer {language: fr}` without the name for "Test en français" (applied:
  the step then asks only the name). `site-01..04` twice: 8/8, p50 0.94 s.
- **Sites**: the context lists only the shipped messaging site; a site not
  in the list is chat (prompt rule), and a send naming one is refused in
  code before the interpreter (`send_refusal`).

- **A clone from a messaging site, shown or not** (the microphone run of
  2026-11-29: "clone the voice of Alice in <the site>" with no page shown
  started the ordinary clone flow): `clone_voice` declares `person` (whose
  discussion) apart from `name` and `site` (the descriptor id, the context's
  `sites` as its options); the interpreter returns
  `start clone_voice {person, site}` and the workflow opens the site itself
  (AGENTS.md, "The file picker and the selection", *A messaging site named*).
  Prompt rule and example; eval `site-clone-01..08` (fr, en, de, es; no
  page, the site shown, another page shown); kept-open Claude Code, twice: 16/16, p50 1.1 s, p90 1.6 s).
- **Close with nothing to close**: with a step on screen and no page,
  "close" or "cancel" (even "the page") is `press cancel` (prompt rule,
  eval `close-step-01..03`, twice: 6/6, p50 0.9 s); a `close_page` command with no page cancels
  the workflow shown, else says there is nothing to close; the instant
  core reads "cancel, close the page" in one breath first. A press or
  values carried out that change nothing log `no-effect` and say the
  step's hint once.

## Replayed with fakes (the safety net)

`crates/agent/tests/interpreter_replay.rs` replays a day of driving the app
(2026-11-29) on the real workflow engine, the decisions the interpreter took
scripted (`FakeBackend`), fake hosts for the page and the messages; it is
what must keep passing before the pattern layer is removed:

- the models of a family (`models_list {family}`), the brains
  (`choose_brain`) (stand-ins: their own tests are cs-server's);
- "the list of AIs": which kind, asked; an ordinal starts the one chosen;
- a voice message to a discussion of three words not among the rows shown
  (opened by the host, the search being the page's), with a named voice:
  only the text asked, dictated, Continue, the trusted confirm with that
  voice and that text (and the driver's view of it); nothing sent;
- the file picker, a file selected, "send it as a voice message to <the
  open discussion>": straight to the confirm, nothing searched;
- a clone naming a person with a site shown and another discussion open
  (fr, en): that discussion opened, the notes collected and offered;
- a message text naming the product ("Clone Studio"): dictated; the
  interpreter's `answer {text}` and `chat` there dictate too;
- no page: clone a voice, from YouTube, then a name and a language in one
  utterance on the details step (fr; the split applied; the run's whole
  phrase as the name refused and read by the slot reader; "Bob auf
  Deutsch"); a clone started with both in any order (fr, en);
- "open <the messaging site>": opened, nothing asked; then "open the
  discussion with Alice" opens hers (fr, en);
- "clone the voice of Alice in <the site>" with no page shown (or another
  one): the site opened by the workflow, Alice's discussion opened, three
  notes offered, one chosen by its ordinal (fr, en);
- "cancel, close the page" with the clone's first step and no page: the
  instant core cancels it; the interpreter's `press cancel` too; a press
  that changes nothing says the hint once.

`interpreter_exec.rs` adds the name answered on the discussion step by
either path (fr, en) and the hint of an answer that changes nothing.

## Not yet

- The pattern layer is not removed on this branch (see "Removable once
  trusted").
- Not tried in the running app with a microphone: only the tests
  (`crates/agent/tests/interpreter_exec.rs`, the real workflow engine with
  the fake backend) and the evaluation table.
- `stage_answer` is not interpreted (above).
- The setting is a boolean, not an `off` / `on` / backend choice; the only
  backend is Claude Code kept open: without Claude Code signed in, the
  interpreter falls back on every utterance (one log line each).
- The context has no playback state yet (`HostFacts::playback` is `None`).
- Typed input in the Conversation tab does not go through it (voice only).

## Settings capability (2026-12-06)

`settings` is a declared workflow capability, not an instant-core order:
opening options is navigation and can wait for interpretation. Its optional
`group` is one of assistant, voice, models, privacy, connections and advanced;
`key` focuses a descriptor; `value` prefills a draft through workflow slots,
without applying it. Localized open-request vocabulary and group labels live
in `settings_stage.toml`; there is no new utterance pattern route.

`update_settings` is a declared app command with `key` and a typed JSON
`value`. The host supplies the available non-secret, non-action keys and
schema facts (types, translated-option IDs, permissions), never current
values, names or paths. Validation rejects unknown keys and object values.
The executor calls the existing `update_settings` tool, preserving its
all-or-nothing descriptor permissions. A refusal opens the relevant control
for a trusted click. Missing values use the settings workflow's focused,
prefilled control. Language defaults to the assistant language; explicitly
requesting interface language opens its user-only control. System volume
continues through the declared `set_volume` command and existing host control.

This supersedes the earlier voice-filter exception: both filter commands
now focus `owner.voiceGate`; even an owner-proven utterance cannot change it.
The existing trusted ignored-notice click remains available.
