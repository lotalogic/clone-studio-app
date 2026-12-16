# Interpreter evaluation cases

`contexts.json`: `base` (a context as the app builds it: capabilities from
the workflow declarations, voices, models, sites) and named `contexts`, each
the base with its top-level keys replaced (a step on screen, the flags).

`*.toml`: one `[[case]]` per utterance, written as a speech-to-text model
writes it (misspellings included). Generic names only (John, Alice, Bob,
Carol). `expect.kind` is one kind or several joined by `|`; `pick` means the
step's option `value` pressed, or given as a value. For `start`: `workflow`
(alternatives with `|`), `args` (expected values, compared case- and
accent-folded), `present` and `absent` keys. `press`: `action`. `answer`:
`values`, `present`. `command`: `name`, `args`.

A decision the validator rejects falls back to today's path: it counts as
right only when the case accepts `chat` or `unclear`.

Run: `cargo run -p cs-agent --example interpreter_eval -- --backend fake`
(see the example's header for the other backends).
