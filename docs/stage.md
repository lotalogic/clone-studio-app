# The stage: the assistant's interface in a browser

Design for the branch `stage`. It replaces, over time, the Tauri window: the
assistant shows what it needs, when it needs it, in a browser page that the
application drives.

## Changes

What changed since the first version of this document, for the page:

1. **Workflows replace flows.** `start_flow` is gone. Multi-step work is a
   *workflow* the server defines and runs (see "Workflows"); the model starts
   it and relays the user's spoken answers with `workflow_answer`. Clicks on a
   workflow step advance it on the server, without any model.
2. **Trusted nodes are marked on the wire**: a node the host built carries
   `"trusted": true` (absent otherwise). It is never read from a client or a
   model (a scene or patch containing it is refused). Workflow steps are
   trusted scenes; approval cards are trusted nodes of the new `cards`
   message.
3. **Framing rule**: only a node that is `trusted` *and* of type `confirm`,
   and every card of the `cards` message, gets the gold frame and seal.
   Other trusted nodes (a workflow step's text, choice, buttons) look like
   ordinary content.
4. **New message `cards`** `{cards: Node[]}`: the approval cards (clone,
   deletion, install requests), sent whole on every change and after
   `welcome`, drawn above the scene, never inside it. Outside `rev`.
5. **New message `focus`**: bring the window to the front
   (`window.focus()`).
6. **`bye` reasons**: `hidden` (the user asked to hide the stage: close the
   window, do not reconnect), `stopping` (the app is stopping or the stage was
   turned off: reconnect later).
7. **Close codes** of the WebSocket: `4401` wrong or missing token (do not
   reconnect), `4400` first message not a `hello` or wrong protocol, `4408`
   no `hello` within 5 s. A message over 64 KiB closes the socket (axum's
   own close code).
8. **`confirm` emits `change`** (`value: true|false`) when its checkbox is
   ticked or unticked, before `press`. For a trusted confirm the server
   requires the last `change` to be `true` before it accepts `press confirm`:
   the tick is checked in code, not only on the page.
9. **Host-bound blocks**: `recorder`, `player` and `range` act on the host
   without a model round trip. `player.props.clip` is one of `reference`,
   `reference-original`, `reference-cleaned`, `designed` (the sample of the
   ready-made voice being heard; anything else is refused);
   `range.props.source` is a `source_id` the host gave when it probed a file
   (`file-1`, …; anything else is refused). `record start|stop`, `play
   start|stop`, `range` moves and `play` on a range are handled by the host;
   the host patches `recorder.state` (`recording`, then `done` or `idle`);
   a finished take answers the pending ask or workflow step. The host owns
   a player's state (change 31): it patches `player.state` to `playing`
   when the sound started and back to `idle` only when that playback
   ended, was stopped or was cut.
10. **`stack.align`** also takes `between`. A step's actions are one row at
    the bottom: `stack#wf-nav {direction: row, align: between}` with a
    `stack#wf-nav-2nd {direction: row, gap: md}` of secondary buttons
    (Back, Cancel) first and the primary button last (when a `form` is
    followed by that row, the page puts the form's submit in the primary's
    place).
11. **Icons**: `button.icon` and an option's `icon` take one of `book`, `mic`,
    `video`, `file`, `voice`, `wave`, `model`, `settings`, `trash`,
    `download`, `play`, `stop`, `check`, `warning`, `info`, `close`, `globe`,
    `pencil`, `scissors`, `sparkle`, `bolt`, `clock`, `plus` (anything else
    is refused). No emoji in any text.
12. **No spoken prompt in the scene**: a workflow step's prompt is spoken,
    not shown; the step's title and its block's own question carry what is
    asked.
13. **Ids**: ids starting with `host-` are reserved to the host (cards);
    model scenes cannot use them. An event whose id starts with `host-` goes
    to the cards; any other event to the scene.
14. **Events and `rev`**: an event counts when its `rev` is between the
    `rev` of the `scene` message that showed the current scene and the
    current `rev` (patches since then are fine); older ones are dropped. A
    resync answer is a `scene` that repeats the current `rev`.
15. **Other precisions**: `toast.tone` adds `success`; `card` takes
    `dismissible`; `recorder` and `range` take `label`; `input.min/max/step`
    are numbers; `set` with a `null` prop removes it; a list action sends
    `press` with `{item, action}` (`{item}` alone for a press on the item);
    a progress Cancel sends `dismiss`; `range` events carry `{start, end}`
    within `[0, durationSecs]`.
16. **Wire facts the page relies on**: the token comes in the URL fragment
    `#token=…`; the socket is the page's own path + `ws` (`/stage/ws`); the
    `audio.level` byte maps dBFS −60…0 to 0…255 (the same envelope as the
    speech track); `/stage/` responses carry `Content-Security-Policy:
    frame-ancestors <the app's origins>` (see "Inside the app"; `'none'`
    plus `X-Frame-Options: DENY` when the host names none),
    `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` and
    `Cache-Control: no-store` (development) or `no-cache` (embedded): no
    policy that forbids inline scripts, so the sandboxed frames are not
    restricted by an inherited one.
17. **The server**: the stage has its own axum instance, port (default
    47616, setting `stage.port`) and token (setting `stage.token`,
    generated on first start), separate from the MCP local API (port 47615,
    off by default). Reasons: different lives (on by default vs off), callers
    (our page vs programs), Origin rules (required own origin vs any Origin
    refused), and a leak of one token grants nothing on the other.
18. **Fixtures**: `crates/server/tests/stage_fixtures/` holds one JSON file
    per message and the trusted scene of every `clone_voice` step, as the
    server produces them (a test keeps them exact).
19. **The presence is a control** (see "The presence as a control"):
    `presence` carries `press` (what a press does now: `stop`, `retry`,
    `wake`, `finish`, `pause`, `resume`); the page sends `event {id: "host-presence",
    name: "press", value: <the press shown>}` on a click, Enter or Space on
    the presence, and on Escape while `press` is `stop`.
20. **Voice interruption** (`handsFree.interruption`, from the branch
    `echo-cancel`): with `speakers` or `headphones` the microphone hears
    while the assistant speaks, and its frames (`audio` with `source:
    'mic'`) come from the echo-cancelled signal on loudspeakers, so the
    presence does not follow the assistant's own voice. Speech over a
    workflow step's spoken prompt cuts the prompt like any answer (the step
    stays; a workflow is never cancelled by it), then the utterance is
    matched to the step in code or goes to the model with the step in its
    context. Speech while a `ui_ask` waits, its question still being said,
    silences the question (the sentence playing and those already
    generated) without cancelling the turn, and is the ask's answer. The
    text the model wrote before `ui_ask` or `workflow_answer` is spoken as
    the call starts, not after it. An interrupted turn shows as `hearing`
    then `transcribing` (the next turn); a press shown as `stop` acts the
    same in every mode, and a user's pause (`paused`) closes the
    microphone whatever the mode.

21. **Inside the app** (see the section): the Assistant's Conversation tab
    is this page in a frame. `hello` takes `embedded: true` from a page in
    a frame (counted apart: it is not the browser window); such a page
    treats `bye {reason: "hidden"}` like `stopping` (it stays, reconnects).
    Setting `stage.surface` (`app` | `browser`) says where "affiche-toi",
    `stage_window open` and `show_view` show the stage.

22. **Captions only when asked** (the user's rule: no text on screen
    unless they ask): the setting `stage.captions` (boolean, off by
    default, an existing file gets off; the user and the assistant may
    change it) decides whether `caption` messages are sent at all
    (`Stage::set_captions`; off, `caption` sends nothing). Asked by voice:
    "affiche le texte", "montre ce que tu dis", "active les sous-titres",
    "show the text", "turn on captions" turn it on, "cache le texte",
    "désactive les sous-titres", "hide the text", "turn off captions" off,
    matched in code as whole short utterances (cs-agent
    `voice_commands::window_command`, like "affiche-toi"); otherwise the
    model changes it with `update_settings`. The written conversation on
    demand stays `show_view transcript` (a scene), apart from live
    captions. Scenes and workflow steps keep their own text.

23. **Workflows gather values, in any order** (see "Workflows", "Slots").
    A workflow's step is never stale for the user's words: values said at
    any step (the name and language while the mode is shown) are kept and
    shown, and the step shown is always the first one still missing a
    value. A step that stays on screen while a value fills in is updated by
    a `patch` of the props that changed (a field's `value`, the "understood"
    line), not a new `scene`: a value said aloud appears in its field at
    once; a field the user typed in keeps what was typed unless that very
    field is said afterwards (the latest wins), and a value never lands in
    the middle of a keystroke burst (600 ms). The step's `prompt` is said by
    the app (after a click: by the host when the turn slot is free, later if
    it was busy and the step is still the same; after a tool: by the turn
    itself, `say_now`); the model never says it or asks its own question.
24. **New block `files`** (host only: a model's scene containing it is
    refused): the file browser of a workflow step, see the catalogue. It
    emits `press` with `{action, …}` naming only ids the host put in the
    node.
23. **Sources** (the web, `assistant.web`): a `list` item takes `url`
    (http or https, no credentials, at most 2000 characters; anything else
    refuses the scene). The page gives such an item an Open button that
    sends `press {item, action: "open"}` on a real click (`isTrusted`); the
    page never opens a page itself. The host opens it in the user's default
    browser only if the URL is one of the pages a recent turn used
    (`Stage::remember_sources`, the last 20 turns, 30 pages each); any
    other URL, from a model's own list, is refused with a toast. macOS
    `open`, Linux `xdg-open`, Windows the URL protocol handler (not `cmd`,
    whose parser reads `&`). The tool `show_sources {back?}` shows the last
    (or an earlier) answer's pages as such a list (in-app only, like the
    other stage tools).
24. **`presence.activity`** (optional, `web`): what the `tool` state is
    doing, for the spoken status only: the page's hidden live label says
    "Searching the web" / "Recherche sur le web" instead of "Working".
    Nothing visible changes.

25. **The compact look** (a web page in place of the assistant view; see
    "Inside the app", "A web page"): the page draws only the presence,
    filling the page, still the press control (same `PresenceControl`,
    same session, same `presence` messages): no scene, captions, toasts,
    corner or approval cards (the app's banners show the requests
    meanwhile; the connection state shrinks to its dot). Asked for by the
    framing window with `postMessage({type: "clone-studio:stage-size",
    mini: true|false})`, accepted only inside a frame and only from
    `window.parent` (`stage/src/size.ts`), or by `?mini=1` (checks, shots).
    It changes the layout and nothing else. Checked headless at 104×52
    (the app's tile), 160×160 and 220×120: the ring alone, centred; a
    press on it stops a running answer.
26. **Takes end by themselves, in silence** (2026-11-24, the user's
    request: « demande sur quel micro… se taire et couper son
    text-to-speech tant qu'on enregistre… détecter une fois qu'il a fini
    d'enregistrer et se remettre en écoute »). `recorder.autoStop`
    (`script` | `free`, host scenes only; the page may ignore it): the
    server watches the take's own level frames (`reference::TakeEnd`: a
    frame 15 dB over the quietest heard and over -45 dBFS is speech) and
    stops the take after 2 s (script) or 1.5 s (free) of silence once 5 s
    or 3 s were said, after 4 s of silence whatever was said, and drops it
    with a notice when nothing is said in 8 s. The 30 s cap, Stop and a
    press on the presence (it stops a take first) stay. Before recording,
    the host silences the assistant in code (turn cancelled, queued
    sentences hushed, no turn and no speech until the take ends), stops
    what plays and waits for the room's echo (700 ms after the last
    sound; `reference::take_wait`); still playing after 3 s, the take is
    refused. The hands-free listener is suspended by the recording and
    resumes as it was (on, or paused by the user).
27. **The owner's voice** (2026-11-24, the user's request: « que
    l'assistant ne reconnaisse que ma voix dans les environnements
    bruyants »). A twelfth presence state, `ignored`: a voice that is not
    the owner's was ignored; sent for under a second (900 ms), then the
    state again; the page draws it like `paused` (the form dims), with no
    text (a screen reader hears "another voice was ignored"). Only after
    `waiting`, `hearing`, `idle` or `speaking`. A third `recorder.autoStop`,
    `phrase` (one short sentence: 1.5 s of speech, then 1.2 s of silence
    ends it). Two workflows, `owner_voice` and `forget_owner_voice` (see
    "`owner_voice`"); while `owner_voice` runs, an answer to its steps by
    voice is not filtered by the old print.

28. **Paste** (2026-11-25, the user's request: « quand je fais coller sur
    l'assistant, que ce soit du texte ou une image, il doit l'analyser et
    l'afficher et demander quoi faire »). A paste (Cmd/Ctrl+V, Edit →
    Paste) or a drop on the page, when no text field has the focus, is
    uploaded first: `POST /stage/paste` (same origin, `Authorization:
    Bearer <stage token>`, `Origin` required and the stage's own, Host
    checked; `text/plain` UTF-8 up to 200,000 characters kept, or
    `image/png|jpeg|webp|gif` up to 12 MB whose magic number and size say
    the same, 16384 px a side at most; answers `{id}`, or 401, 403, 413,
    415, 400 with why). Then the page sends `{type: "paste", id}` on the
    socket. The page reads `clipboardData.files`, then `items` (WebKit and
    Chromium differ), then `text/plain`, then `text/html` reduced to text.
    Inside the app, a paste while the app's shell has the focus on the
    Conversation tab is forwarded to the frame (`postMessage({type:
    "clone-studio:paste", text | blob + mime})`, accepted only from
    `window.parent` inside a frame) and uploaded by the page like its own.
    The host shows the paste as a trusted scene, root id `paste`
    (`stage/paste.rs`): `card#paste-card` with `text#paste-meta` (kind,
    size), `text#paste-body` (`mono` for code, JSON, links; `clamp: 40`;
    3800 characters shown, the brain has all) or `image#paste-image`,
    `text#paste-sent` ("Envoyé à …" when it leaves the machine), then
    `text#paste-analysis`, `choice#paste-actions` (code's actions first,
    the brain's `m1`…`m4` after) and `button#paste-close`. Events on it go
    to the host's `PasteHost` (never to an ask or a workflow); a choice id
    must be one of the scene's options (`check_event`). A secret is shown
    masked with `notice#paste-secret` and the options `send` /
    `dont-send` when the brain leaves the machine. A model may replace the
    scene (it is not a workflow); `show_paste_analysis {summary, actions}`
    (in-app tool) writes on it while it is shown. While a workflow runs, a
    pasted link or audio path fills the step's `url` / `path` field (a
    `set` patch of the form's `fields`), anything else is a toast.
29. **New block `image`**: `paste` (an id of the host's paste store),
    `alt`, `width?`, `height?`. A model's scene may name only a paste on
    screen (bindings); never an address. The page fetches `GET
    /stage/paste/<id>` with the token and shows a `blob:` URL; it fits the
    stage, a click (or Enter) zooms it, Escape or a click unzooms. **`text`**
    takes `mono` (fixed-width) and `clamp` (lines before a "Show all"
    button the page draws).
30. **Isolated voices**: the `player` block also takes the clips
    `isolation-original`, `isolation-vocals` and `isolation-voice-N`
    (workflow `isolate_voices`). A workflow's working step may be
    `cancellable` (its `progress` shows Cancel and emits `dismiss` on
    `answer`) and carry a `fraction`; the host re-sends the scene as it
    advances.
31. **Players follow the real playback** (2026-11-26, the user's report:
    « l'icône repasse en Play avant même la fin »). The host owns each
    `player`'s state: one playback at a time, tracked by its id; `state:
    playing` (with `elapsed`, the seconds already played by the host's
    clock, and `durationSecs`, the playback's real length) is sent once
    the sound started, and `idle` only when that playback ended, was
    stopped or was cut by another one (the other player goes idle exactly
    then). A scene shown again while a clip plays carries `playing` and
    the current `elapsed` on its player, never `idle`. A second press
    while the start is asked of the host starts nothing. The page's bar
    runs from `elapsed` to `durationSecs` and never ends the state by
    itself; its optimistic press waits up to 8 s for the host's patch.
    The spoken "écoute la voix 1" goes through the same player.
32. **Download memory** (2026-11-26, AGENTS.md "Download memory"): new
    host steps, built from existing blocks. `iso-known` (`isolate_voices`)
    and `video-known` (`clone_voice`): choice `reuse` / `again`,
    `text#known-title` (the site's cleaned title, `clamp: 2`) and
    `text#known-facts` (range, dates, what was computed, size). The working
    step of `isolate_voices` and the review of `clone_voice` may carry one
    muted line (`text#iso-detail`, `text#import-note`): the audio reused,
    gone, or an older version redone. Workflows `web_download` (step
    `web-known`: choice `open` / `again`, `text#known-file`,
    `text#known-facts`; then `web-again`, a progress) and `downloads_list`
    (step `downloads-list`: a `list#downloads` of titles, what was kept,
    date and size; choice `close`). Bodies are shown, never sent to the
    model; only the short prompt is said.
33. **The audio editor** (2026-11-26, the user's request: « enlève les x
    dernières secondes » on an isolated voice, and audio work on any file
    picked in a file browser). No new block: built from `player`, `range`
    (no `source`: its selection is read by the host, nothing plays a
    selection yet), `button` (`act-*`), `text` and `notice`. New `player`
    clips: `isolation-reference-N` (voice N's cloning reference as it is
    now, edited or not) and `edit-<session>-<version>` (a version of a file
    open in the editor: a 16-hex session id and a number, never a path; a
    new version is a new clip name). A re-shown player is shown playing
    only when its clip and length are those it started with (an edit while
    it plays shows the new version idle; the edit also stops the sound).
    `isolate_voices`'s result gains the per-voice editor (below) and the
    new workflow `audio_workbench`. A workflow's result may carry a
    `private` part, given to the host only and removed from what the model
    and the page receive (the workbench's hand-over names a file).
36. **Pause and resume** (2026-11-27, the user's request: « quand je dis
    stop il ne stoppe pas, et il faudra aussi gérer pause »). A `player`
    has three states: `idle`, `playing`, `paused` (`elapsed` the place
    kept, the bar frozen there). The page shows one primary control,
    play ↔ pause (`play start`, `pause`, `resume`; a press on Play of a
    paused player resumes it), and a small stop while playing or paused
    (`play stop`: back to the start). The host owns the state: it sends
    `paused` and `playing` (with `elapsed`) as the playback pauses and
    resumes, whoever asked (a click, or "pause", "reprends", "stop" said
    over the clip, AGENTS.md "A clip the user plays is not the user
    speaking"). One clip at a time: starting another player stops a
    paused one, it goes idle. A spoken command applies to the clip
    playing, else to the one paused.
37. **The session's history** (2026-11-27, the user's request: « quand on
    déclenche une action tu dois garder un historique des actions et
    pouvoir y revenir »; AGENTS.md "Session navigation history"). New
    server message `nav {back, forward}` (whether each can move; sent on
    every change and on connection); the page shows a small pair of icons
    (`back`, `forward`) at the top start of the stage, in the tab and in
    the side panel alike (hidden when neither can move, and in the
    compact look), and sends `event` `host-nav` `press` `back|forward`;
    Cmd/Alt + Left/Right do the same while no field is being edited
    (mirrored right to left). New workflow `history`: one choice step
    (`h-<n>` per recent action, newest first: its title, then « à
    l’instant · fait »; disabled with why when it is no place to return
    to; `close`).

38. **Context, not traps** (2026-11-28, AGENTS.md "The user's own request
    leaves the workflow waiting on screen", "Go to WhatsApp and open the
    discussion with Alice", "Workflow parameters", "Name fields"). Back
    from a workflow opened past its first steps returns where the user
    came from; the chosen items transcribe in place (`text#of-transcript-N`,
    `text#of-transcript-by-N`). New workflow `open_discussion`: `od-page`
    (progress, cancellable, `uses_page`, `text#od-site`), `od-who` (text,
    a name field; `button`s `act-row-N`, the page's discussions). Name
    fields (`of-to`, `vm-who`, `discussion`, `od-who`) take what is heard
    without the punctuation speech to text adds. No protocol change.
39. **Never held, sites as data** (2026-11-28, AGENTS.md "Messaging sites
    are descriptors, not code", "Never held by a workflow", "A page's layer
    is not a dialog unless it is in the way"). The editor's and the
    isolated voices' steps keep their Cancel (it leaves; undo is said
    "undo"). `vm-who` may show `button`s `act-who-page`, `act-who-retry`,
    `act-who-opened` after a page problem. The sites offered by `vm-site`
    and `gen-to` come from the messaging-site descriptors. No protocol
    change.
40. **The send form is a parameter** (2026-11-28, AGENTS.md "The send form
    is a declared parameter"). `of-picked` offers `send_document`
    (« Envoyer comme document… ») beside `send` for sounds, alone for any
    other file; each button states the form, carried to the send. New step
    `vm-form` (choice `voice_message` / `document`, the descriptor's
    order), asked once for an audio file when no form was said; the
    confirm then has one button, `confirmLabel` « Envoyer comme document »
    for a document. On the confirm of speech made here, `button`s
    `act-again` (« Recommencer ») and `act-change-voice` (« Changer de
    voix »); a confirm also takes, said, its own buttons and one value
    changed (another voice, another recipient, another form), never the
    consent. No protocol change.
41. **The user's own voice; no page needed** (2026-11-28, AGENTS.md "A
    voice message in the user's own voice", "A voice message without a
    page shown"). New step `vm-record` (a `recorder`, `autoStop`
    `"message"`, `maxSecs` up to 300: only a host scene may ask more than
    30 s, and only with that `autoStop`); its take starts when the step is
    shown and records into a slot of its own. `vm-voice` ends with the
    option `own` (« Ma propre voix (l’enregistrer) »). Without a page,
    `vm-page` opens the site first and `vm-who` asks « À qui l’envoyer ? ».
    The page's recorder accepts `autoStop` `"message"` like `"free"`.
42. **One question per parameter** (2026-11-28, AGENTS.md "One question
    per parameter, from its declaration"). `vm-site`, `vm-who`, `vm-form`,
    `vm-voice`, `vm-text` are the generic step of their parameter's type
    (same ids, same blocks; the prompts come from `params.toml`). No
    protocol change.
43. **Turn off the voice filter from the "ignored" line** (2026-11-29,
    AGENTS.md "The owner's voice only"). After two drops for who spoke
    (`other-voice`, `not-recognised`) within 60 s, at most once a minute,
    the host's `ignored` message carries `offer` `{action:
    "voice-filter-off", nonce}` (a fresh random nonce per offer, valid
    60 s, `IGNORED_OFFER_TTL`). The page adds a button to the line (« Turn
    off the voice filter », its own words, twelve languages) and keeps the
    line 10 s; a click sends `event` `host-ignored` `press` with the nonce.
    The host acts only on a `press` carrying the nonce of the offer
    standing, once: it sets `owner.voiceGate` to false through the
    settings' apply path (a user-only setting) and says so in one toast.
    Trust: `host-ignored` is under the reserved `host-` prefix (no model
    scene can name it), the nonce reaches only the page, and neither a
    spoken answer, a `custom` message nor any tool reaches it (tested in
    `crates/server/tests/stage.rs`).
44. **Several models, the recording kept** (2026-12-02, AGENTS.md "The
    recording a voice was cloned from"). A `choice` with `multi: true`
    carries `value` (the ids ticked) and sends `select` with an array; the
    host answers with the step again (a tick never goes on by itself).
    `clone_voice`'s model step uses it with a `act-models-go` button; its
    consent step has a trusted `input` `kind: toggle`, `act-keep-original`,
    whose `change` (true/false) the host reads as `keep-original-on/off`
    (any trusted `act-<name>` toggle maps the same way). The result step
    lists each voice made with its clone time and a warning `notice` per
    model that failed.
45. **A Paste button on link fields** (2026-12-02, AGENTS.md "A failure the
    user can act on"). An `input` (or a `form` field) may carry
    `pasteLabel`: the page draws a button with that label beside the text
    field. Host steps only: a model's scene or patch with `pasteLabel` is
    refused, so no model can make the page read the clipboard. A click
    tries `navigator.clipboard.readText()` (the click is the gesture it
    needs); the first non-empty line, trimmed, 2000 characters at most,
    fills the field as if typed (never submitted). When the page cannot
    read it (no API, refused, empty), the `form` sends `press` with value
    `{paste: <field id>}`, accepted only for a field that has the button;
    the host reads the clipboard natively and fills the field by a patch.
    Nothing of the clipboard is logged or sent to a model. The app's frame
    carries `allow="clipboard-read; clipboard-write"`.
46. **Players seek** (2026-12-02, the user's request: move a player's
    slider with the mouse, the time played above it on the left and the
    time left as a negative on the right, like a music player). Every
    `player` draws, over its bar, the time played (`0:07`) and the time
    left (`-0:23`), whole seconds of one total so they always add up
    (`m:ss`, `h:mm:ss` from an hour; left to right in every language); idle
    it shows `0:00` and `-<length>`. The bar is a slider (`role=slider`,
    `aria-valuenow`/`max`, `aria-valuetext` "0:07 / 0:30", the label
    "Playback position" in the page's language), moved by a pointer drag
    (captured; a click on the track jumps there) or the keys (arrows ±1 s,
    Shift ±5 s, Page keys ±10 s, Home, End). While the gesture runs the
    labels follow it and nothing is sent; when it ends (pointer up, key
    up, blur) the page sends one new event, `seek` with the seconds as
    its value, and shows that place until the host's patch confirms it
    (8 s at most). A player without `durationSecs` cannot seek. The server
    checks the value (a finite number, 0 to 36000), the node (a player of
    the current scene, its `rev`), then the host clamps it to the clip:
    the player playing is moved and goes on from there; a paused one
    stays paused at the new place; an idle one starts playing from there
    (the clip its Play plays, one playback). The host patches `state` and
    `elapsed` (the new place on its clock) after a move; the page runs the
    position between patches, never per frame over the socket. Only a
    playback whose end the host reports can move. A model scene's player
    may seek too: it moves only the clip that player already plays, no
    new capability. The sound moves sample-exactly with an 8 ms fade out
    and in (cs-audio), its end judged again from the new place.
47. **Section panels** (2026-12-04, the user's request: the available
    models shown "by section", with a modern animated look, and "only the
    speech recognition models" or "only the LLMs" said to narrow them).
    `card` takes three optional props: `look: 'plain' | 'hud'`, `icon`
    (one of the icons, drawn before the title, decoration only) and `meta`
    (a short text at the end of the header, read after the title). A
    `hud` card is a section panel: a thin outline glowing in the accent
    colour, bracketed corners, the icon in a ring, the count in a pill; it
    rises in with one light sweep across it, panels that follow start a
    little later each, and its `list` rows appear one after the other
    (capped). CSS only, colours from the theme's tokens (light and dark);
    no motion under `prefers-reduced-motion`. Its title, focus order and
    roles are a plain card's. New icons: `mouth` (speech synthesis), `ear`
    (speech recognition), `brain` (the assistant's brain). A model's scene
    may use them too: the props are display only.

48. **Current brain badge** (2026-12-04). The host sends `brain` with
    `brain: {provider, name, model} | null` on connection, resync, and a
    change of display identity. It comes from `BrainsReport::current()`
    and `model_label`, never the pending choice. Unconfigured brains have
    no badge; unnamed models use their id (or the existing alias label),
    and an empty model leaves just the provider. The presence centres an
    original line glyph, provider name and model on a theme-coloured
    surface; at less than 240 px it shows only the glyph, below 120 px and
    in the corner it hides the badge. One non-live accessible label stays
    part of the presence control. No client command, scene property or
    model context is added. Glyphs `chip`, `endpoint`, `gemini`, `dialogue`
    extend the icon set; `sparkle` and `bolt` are reused. Existing vendor
    artwork is deliberately not reused for this badge.

49. **Projects** (2026-12-04, the user's request: "start a new project, I
    want you to optimise your code", then the LLM to work with; and "I want
    to work on Clone Studio"). New workflow `new_project` (see
    "`new_project`"); no new node, message or event for the page.

50. **Asking another AI, answer as a chat page** (2026-12-04, the user's
    request: "ask ChatGPT to make me a summary of this book", the result
    shown as on the vendor's site). `transcript` gains optional props:
    `format` (`plain`, the default, or `markdown`), `name`, `icon` (one of
    `ICONS`) and `model`; a turn's text may now hold 32 000 characters
    (`scene::MAX_TURN_CHARS`). With `markdown`, the assistant turns are
    drawn by the page's own renderer (`stage/src/blocks/markdown.ts`):
    headings, paragraphs, bold, italic, strikethrough, inline code, fenced
    code blocks with the page's Copy button, nested lists, quotes, rules
    and tables (scrolling sideways). It builds DOM nodes and text only,
    never `innerHTML`: an HTML tag shows as text; a link is never an `<a>`
    (its words, and an `http`/`https` address shown beside them and in the
    tooltip; any other scheme is dropped); an image is never loaded (its
    description shows). The user's turns stay plain text. A header (icon,
    name, model) stays on top, a page-own Copy copies an answer's
    Markdown, and a new answer scrolls to its question. New workflow
    `ask_brain` (below). Checked by `stage:check` (an `<img onerror>`, a
    `<script>`, `javascript:` and `data:` links come out inert; the
    blocks; deep nesting bounded). Not checked: the look in a real
    webview, light or dark.

51. **Read-only terminal screen** (2026-12-04, the user's request: the
    sign-in step shows what the program's terminal shows). New `terminal`
    node: `lines` (at most 40 strings of 160 characters), optional `label`
    (accessible name, at most 200 characters) and `cursor` (`row` 0..39,
    `col` 0..159, whole numbers). Cursor bounds are the screen grid, including
    blank cells beyond the trimmed rows. No children or events. The page
    uses literal DOM text in a `pre` inside a region with `aria-live="off"`,
    no input controls, monospace, no wrapping, horizontal scrolling, a thin
    theme-coloured outline and at least eight rows of height. Patches retain
    the block and existing rows; the cursor is a decorative block caret.
    Fixture: `stage_fixtures/terminal.json`. Checked in the Windows workspace:
    `npx tsc -p stage --noEmit` passed; `npm run stage:check` passed 168 checks
    with 116 fixture items, including literal output and in-place row updates.
    Not verified: the look in a real webview, light or dark; the Rust tests
    could not run in this sandbox.

52. **A step that follows what it mirrors** (2026-12-04, the user's request:
    the sign-in step shows the program's own terminal and lets them act on
    it). No new node, message or prop: the `sign-in-terminal` step of
    `choose_brain` is a `terminal` block, a compact `list` whose items are
    the screen's numbered choices (one action each, labelled with the
    program's words), `act-key-up`, `act-key-down`, `act-key-enter` and
    `act-open-link` buttons, a `form` with one field and its Paste button,
    and `act-check`. Engine: a workflow may give a wait for the next change
    of what its step mirrors (`Workflow::watch`) and read it again
    (`refresh`); the engine then shows the step again through `show_host`,
    so a change of the screen is one `patch` (same ids and order: what is
    typed stays) and nothing is sent while nothing changed. A step marked
    `mirror` takes no answer, value or press from a model and none of its
    controls from an utterance; the model's view of it lists Back and
    Cancel only. See `docs/decisions/assistant-and-brains.md`, "The sign-in
    step shows the program's own screen". Checked: the tests of
    `crates/server/tests/cli_sign_in_terminal.rs`. Not verified: the look
    in a real webview.

53. **One icon per provider, chosen by the host; the brain's mark drawn by
    the presence** (2026-12-04, the user's reports: the badge of the
    Antigravity CLI showed a sign that is no vendor's, and "the logo must
    blend into the middle; today we see a logo with a background").
    Additive, `protocol` stays 1:
    - `brain.brain` gains `icon` (one of the icons): the host's choice,
      from the one mapping `cs_server::brains::icon`. The page no longer
      maps a provider id to an icon; without `icon` (an older host) or
      with a name it does not draw, it shows the neutral `brain`.
    - A `list` item takes an optional `icon` (one of the icons, drawn
      before the title, decoration only; refused when it is not one of
      them). The brains of `models_list` carry theirs.
    - New icons `antigravity`, `copilot`, `opencode`; `gemini` no longer
      draws the sign it drew before. The seven provider icons (`claude`,
      `chatgpt`, `gemini`, `antigravity`, `opencode`, `grok`, `copilot`)
      are the vendors' own marks in their own colours (the user's decision
      of 2026-12-04: "use the real icons, with colours"), no longer one
      path in `currentColor`: each is a fixed SVG fragment of
      `stage/src/blocks/marks.ts` with its own fills (several shapes,
      gradients, for Antigravity a mask and blurs), ids made unique per
      drawing. They are constants compiled into the page; a scene still
      only names an icon id. The marks that are one colour by nature
      (`chatgpt`, `grok`, `copilot`, `opencode`) are drawn in the theme's
      text colour so they read on both themes. Sources, versions, licences
      and colours: `stage/src/blocks/ATTRIBUTION.md`. `chip`, `endpoint`
      and `brain` stay line icons in `currentColor`. The mapping:
      `local` → `chip`, `custom` → `endpoint`, `anthropic` and
      `claude-cli` → `claude`, `openai` and `codex-cli` → `chatgpt`,
      `google` → `gemini`, `agy-cli` → `antigravity`, `opencode-cli` →
      `opencode`, `grok-cli` → `grok`, `copilot-cli` → `copilot`, anything
      else → `brain`. `dialogue`, `sparkle` and `bolt` no longer stand for
      a provider anywhere.
    - The badge of change 48 is no longer a box: no surface, border or
      shadow. The icon is drawn by the presence in its own canvas: a
      provider's mark in its own colours, not tinted by the state (an
      image made from the same fragment, its one-colour parts in the
      theme's text colour, made again when the theme changes); a neutral
      icon (`chip`, `endpoint`, `brain`) in the form's colour of the
      moment. Ring: at the centre, 0.13 of the smaller side, in place of the
      ring's core; it leaves the centre to the pause sign. Orb: at the
      centre, cut out of the disc in one colour (the page shows through):
      the disc's own colour would hide the blue marks. Bars and wave,
      which draw across the centre: smaller (0.075), above the form. The
      provider and the model are one line of small muted text, inside
      the figure right under the mark for ring and orb (0.085 of the side
      below the centre, at most 0.46 of the side wide), under the figure
      (0.42) for bars and wave, without a box, hidden
      under 240 px; under 120 px and in the corner nothing is drawn. The
      accessible label is unchanged (the visually hidden text that is part
      of the presence control's name); nothing takes pointer events; the
      mark fades in with the marks' own easing and appears at once under
      `prefers-reduced-motion`.
    - Development only: the demo page takes `?brain=<icon>&brainName=…&
      brainModel=…` and has a `still` demo (`?demo=still&state=<state>`),
      the presence alone held in one state.
    Checked: `npm run stage:check` (the badge's message with and without
    `icon`, the neutral fallback, a list item's icon, every provider icon
    drawn, the one-colour marks free of a fixed colour, the brand colours
    present, ids unique per drawing and every reference resolved, no
    script, link or foreign content in a mark, the window reading the same
    file); cs-server's tests (every provider id has an icon of
    `scene::ICONS`, two vendors never share one) and the regenerated
    fixtures of `choose_brain`, `ask_brain` and `models_list`. Looked at,
    in headless Edge on Windows through the demo page (`?demo=icons`,
    `?demo=still`): every provider icon as cards and as list rows, dark and
    light; the presence with a badge at 300 px (ring with each of the
    seven marks and `chip`, idle, speaking, thinking, hearing, blocked,
    paused; orb idle and speaking; bars and wave speaking; dark and
    light), 200 px and 110 px; the desktop Models screen's brain list on
    the window's mock data (three brains, light theme). Not verified: the running app's webview
    (WebView2, WebKit; in particular a mark with blurs drawn as an image
    on a canvas there), the `fill` presence of a real conversation, the
    sleeping and loading states with a badge, a right-to-left interface,
    the `models_list` rows of a real session and the desktop Models screen
    in the app's own window or in its dark theme.

54. **Colours in the terminal; a choice among a step's actions**
    (2026-12-04, the user's requests: the mirrored sign-in screen should
    keep the program's colours, and its numbered choices should be one
    left-aligned button each, number and words together). Additive,
    `protocol` stays 1:
    - `terminal` gains `styles`: one list of runs per row of `lines`, in
      order. A run is `{len, fg?, bg?, bold?, dim?, italic?, underline?,
      inverse?}`: `len` characters (1 to 160) drawn one way; the
      characters of a row that no run covers are plain. A colour is data,
      in one of two forms: a whole number from 0 to 15 (the eight named
      colours, then their bright forms) or the string `#rrggbb`. The
      validator refuses anything else: more than 40 rows, more than 160
      runs or more than 160 characters of runs in a row, an unknown field,
      a `len` out of range, a number outside 0..15, a string that is not
      `#` and six hexadecimal digits, a flag that is not a boolean. No
      class, style or CSS text is ever carried: the program's escape
      sequences are read by the host (`cs_agent::cli::screen`) and only
      these values leave it. Without `styles` (an older host) the block is
      the plain text of change 51.
    - The page draws each run as a `span` whose text is a text node and
      whose colours it computes itself and sets as two properties
      (`color`, `background-color`), each a `#rrggbb` it built: the
      sixteen numbers come from the page's own palette
      (`stage/src/blocks/terminal.ts`), a `#rrggbb` is parsed to three
      numbers and written back; a value of any other form is no colour.
      It checks again what the validator checks (a run that is not one
      ends the row's runs: the rest is plain). `inverse` exchanges the
      two colours, `dim` moves the text towards its background, and a text
      colour that would not be read on its background (contrast under
      4.5) is moved towards white or black until it is. Full blocks
      (U+2588) are drawn as cells filled with the foreground colour, so a
      logo made of them has no hairline between its cells.
    - **The terminal block has its own dark background and light text in
      both themes** (`#14161b` and `#d7dae0`, replacing the theme's
      surface of change 51): programs draw for a dark terminal and their
      24-bit colours are used as given, so what they are read on must not
      change with the theme. The sixteen named colours are the page's
      choice for that background (contrast from 5.6 to 18.1, computed;
      "black" is a grey, which a real terminal would draw invisible). Rows
      take the font's own line height, so block and box-drawing characters
      of consecutive rows join; the cursor is positioned in rows (`lh`,
      with the same in `em` before it).
    - Engine: in a workflow step, a `select` on a `choice` whose id is
      `act-<name>` and whose value is one option id is the action
      `<name>-<option>` (next to the list of `act-` items of change 52
      and the multi-select list, whose value is an array). The
      `sign-in-terminal` step uses it: the program's numbered choices are
      a trusted `choice` `act-choose`, `layout: 'list'` (one full-width,
      start-aligned button per choice, labelled "1. Google OAuth": the
      number and the program's words together), its `value` the choice
      the screen marks as selected. This replaces the compact `list` of
      change 52 for that step; the keys, the link button, the field and
      `act-check` are unchanged.
    - The `sign-in` step no longer comes before `sign-in-terminal` (see
      `choose_brain` below).
    - Development only: a `terminal` demo (`?demo=terminal`), the
      backend's own step with a screen that uses every colour form.
    Fixtures: `stage_fixtures/terminal.json` (with `styles`),
    `server/choose_brain/en/4t_sign_in_terminal.json` (the step as the
    server sends it). Checked: cs-server's
    `terminal_styles_are_bounded_data` (what the validator refuses) and
    the tests of `crates/server/tests/cli_sign_in_terminal.rs`;
    `npm run stage:check` (runs drawn as spans, the text literal,
    characters counted as the host counts them, hostile values of `fg`,
    `bg`, `style` and `class` reaching no style, a row losing its runs).
    Looked at, in headless Edge on Windows through the demo page, dark and
    light, at 1100 px and 400 px: the sixteen colours as text and as
    backgrounds, the attributes, 24-bit colours too dark to be read as
    given, a logo of block characters with one colour per cell, a row of
    160 columns (it scrolls sideways inside the block, the card keeps its
    width), the two numbered choices and the buttons under them. Not
    verified: the running app's webview (WebView2, WebKit: the font
    found there and whether its block characters join, the `lh` unit),
    a real program's screen, a right-to-left interface.

55. **A button drawn as its icon; the keys of the mirrored screen**
    (2026-12-04, the user's requests: arrows instead of the words Up and
    Down, no Enter button, a Back that sends Escape to the program).
    Additive, `protocol` stays 1:
    - `button` gains `iconOnly` (boolean): with an `icon` the page draws,
      the button shows the icon alone and `label` is its accessible name
      (`aria-label`) and its tooltip. Without `iconOnly` a button's `icon`
      changes nothing, as before (the page shows the label); with an icon
      it does not draw, the label shows.
    - New icons `arrow-up` and `arrow-down`.
    - The `sign-in-terminal` step: `act-key-up` and `act-key-down` are
      icon-only buttons named by the language files; `act-key-enter` is
      gone; `act-key-escape` (labelled "Back") sends Escape to the
      program, next to the arrows under the screen, apart from the
      engine's `back` at the end of the card, which leaves the step and
      stops the sign-in. A tap on a row of `act-choose` chooses it in the
      program, confirmation included (`Mirror::choose`). Enter is a row
      of `act-choose` (option `enter`, action `choose-enter`) only when
      the screen shows no numbered choice, or after a tap the program did
      not confirm: no screen is left without something to press. The
      step's nodes keep their ids and order in every case.
    Fixture: `server/choose_brain/en/4t_sign_in_terminal.json`. Checked:
    `npm run stage:check` (the icon alone with its name, a button with an
    icon and no `iconOnly` unchanged, an unknown icon showing the label, a
    patch of the icon); the tests of
    `crates/server/tests/cli_sign_in_terminal.rs` and of
    `crates/agent/tests/pty_session.rs`. Looked at in headless Edge, dark
    and light, 1100 px and 400 px. Not verified: the running app's
    webview, a right-to-left interface, a screen reader.

56. **An interactive terminal, drawn as a window** (2026-12-04, the
    user's requests: "rather than buttons underneath, can't it work like
    a terminal?", no horizontal scrollbar, a window around it). Additive,
    `protocol` stays 1. It replaces, on the `sign-in-terminal` step, the
    keys and the `act-choose` rows of changes 54 and 55, the code field
    and the link button of change 52 (the `iconOnly` button prop of change 55 is removed with them: no
    scene used it any more; the arrow icons stay in the catalogue).
    - `terminal` gains `interactive` (boolean), `link` (at most 8 pieces
      `{row, col, len}` inside the grid: the cells of the one link the
      host may open) and `linkLabel` (its accessible name, 120
      characters).
    - New event `input`, emitted only by a `terminal` with `interactive`.
      Its value is one object with exactly one of: `key` (one of `Enter`,
      `Backspace`, `Delete`, `Tab`, `BackTab`, `Escape`, `Up`, `Down`,
      `Left`, `Right`, `Home`, `End`, `PageUp`, `PageDown`), `ctrl` (one
      letter `a` to `z`), `text` (typed characters, 1 to 64), `paste` (1
      to 4096 characters), `link` (`true`, only when the node shows a
      link) and `size` (`{cols, rows}`, 20..160 by 5..40). The page names
      what the user did; **the host builds the bytes** (it knows the
      modes the program set: application cursor keys, bracketed paste),
      so the page never sends an escape sequence.
    - **Who may send it** (enforced by the host, `scene::check_event` and
      the stage session): the node must be trusted (a scene of a model
      holds no trusted node, whatever it declares) and `interactive`; the
      scene must be the host's; the value must have one of the shapes
      above within its bounds (a refusal never quotes the value); at most
      120 `input` events are taken per second, the rest dropped; the
      workflow takes it only on a step marked `mirror`. No tool, model
      argument, workflow value or utterance builds one. The value is not
      logged (`Input::Terminal` and `CliTerminalInput` print no content)
      and is kept in no state.
    - The page: a field of one cell kept at the cursor holds the focus,
      so characters arrive as the browser composed them (`input`,
      `compositionend`: dead keys, AltGr, an input method) and a paste as
      a `paste` event (Ctrl+V, Shift+Insert, the menu: its plain text,
      cut into messages of 4096 characters, four at most). `keydown`
      gives the named keys and Control with a letter, each with
      `preventDefault` (the page never scrolls on them); Ctrl+C with a
      selection, or Ctrl+Shift+C, copies the selection instead. The
      block takes the focus when it appears unless the user is in a field
      of their own, and on a click that selected nothing; it shows a
      focus ring around the window and a blinking cursor (static under
      `prefers-reduced-motion`). Tab goes to the program: the keyboard
      leaves the terminal with the pointer. A `keydown` listener on the
      document, in the capture phase, gives the terminal the keys pressed
      while the focus is elsewhere than a field (the scene's scrolling
      root takes the focus when a scene is swapped, and scrolled on the
      arrows: the defect this listener and the unconditional focus fix).
    - The size: the page measures a cell and takes the columns that fit
      the screen's width (160 at most); under 80 it shrinks the font
      (to 0.7) before giving columns up; rows are what the window's
      height leaves once 380 px are kept for the step's other parts
      (the stage's margins, the card's, the window's bar, the answer),
      10 to 40,
      so the step needs no vertical scrollbar. The card's head is not
      drawn (its title stays the card's accessible name) and a step
      marked `mirror` has no Back button of its own (the stage's arrow
      and the spoken word take the same path). It tells the host (`size`) at first layout and when the
      width changes (150 ms after the last change); the host resizes the
      pseudo-terminal and the program draws again. An interactive
      terminal never scrolls sideways; a step that holds one may be
      1400 px wide.
    - The window: every `terminal` is drawn as a window that stays dark
      in both themes, with a bar a tone lighter holding three discs
      (decoration: `aria-hidden`, no pointer events, not focusable) and
      a centred title. The title is `label`, the host's text; a title
      the program sets (OSC 0, OSC 2) is dropped by the host's screen
      model. The block is `dir="ltr"` whatever the interface: a grid is
      not mirrored, and the discs stay on the left.
    - Development only: the `terminal` demo draws its screen again at the
      size the page says fits.
    Fixture: `server/choose_brain/en/4t_sign_in_terminal.json`. Checked:
    `npm run stage:check` (each key to its input with `preventDefault`,
    the keys left to the browser, typed text, a composition sent once, a
    two-line paste, the link, the window's title and discs, the grid
    that fits; a terminal without `interactive` sends nothing); the
    host's tests (`a_terminal_of_a_models_scene_takes_no_input`, and
    `crates/server/tests/cli_sign_in_terminal.rs`: shapes and sizes
    refused, the rate, input after the step is left). Looked at in
    headless Edge, dark and light, at 1920 by 1080 and 1100 by 700: no
    horizontal scrollbar (the screen's scroll width equals its width), a
    ruler row reaching the last column, the window. Not verified: the
    running app's webviews (WebView2, WebKit: their key, composition and
    paste events, the focus entering the frame, the `lh` unit), the focus
    ring and the blinking cursor (a headless window has no focus), a
    keyboard on glass, a screen reader, a right-to-left interface.

57. **The terminal's screen area scrolls; the rows that left the top are
    kept** (2026-12-04, the user's report: the program showed its sign-in
    address, and the line where the code is pasted was not visible).
    Additive, `protocol` stays 1.
    - `terminal` gains `history` (strings, at most 500 rows of at most 160
      characters, oldest first) and `historyStyles` (per row of `history`,
      as `styles`): the rows that scrolled off the top of the program's
      screen. `lines`, `cursor` and `link` are unchanged and still count
      from the first row of `lines`. A terminal without them is drawn as
      before. The host keeps them in memory only, for the time of the
      step, and they are the program's data as the rows are (trusted
      scenes; never logged, never given to a model).
    - The page, for a terminal with `interactive`: the screen area (the
      `pre` under the window's bar) is the one thing that scrolls
      vertically, with its own thin scrollbar whose place is always kept
      (`scrollbar-gutter: stable`, so the columns that fit do not change
      when the first row leaves) and `overscroll-behavior: contain` (the
      wheel never moves the page). Its height is set by the block to
      exactly the rows it shows. The history is drawn above the screen in
      that area. **The view follows the cursor's row**: after every change
      of what the program shows (rows, cursor, history) and on every key,
      text or paste sent, it goes to the bottom of the screen, or higher
      when the cursor's row is above what the bottom shows
      (`followTop`); a patch that changes nothing of the program's screen
      leaves the user where they scrolled.
    - **The rows told to the program are the rows shown.** The rows
      counted from the page's height (change 56) were an estimate of what
      is around the terminal (a constant); they are now corrected by
      measure: with the area set that tall, what the step's scrolling
      element would have to scroll by is taken off, row by row. Under ten
      rows the program still gets ten (the host's minimum) and the area
      shows the cursor's part of them (four rows at least). The count runs
      again when the page's height changes (`resize` of the window: the
      element's own observer only saw its width change).
    - Development only: `?demo=terminal-code`, a program that writes forty
      lines, an address of 406 characters wrapped at the grid's columns,
      then a prompt; what is typed is written on the prompt's row.
    Fixture: none new (`history` is absent from a screen that never
    scrolled). Checked: `npm run stage:check` (the history drawn inert
    above the screen, patched in place, cropped to its newest 500 rows;
    `followTop`); the host's `terminal_rows_and_cursor_are_bounded` (500
    rows, 160 characters, the runs' shape). Measured in headless Edge with
    the `terminal-code` demo, at 1200 by 690, 1300 by 900 and 900 by 420:
    rows told = rows shown (20, 34, and 10 told for 6 shown), the prompt's
    row and the cursor inside the area, no horizontal overflow (scroll
    width = width), the page itself not scrolling, the first history row
    reached by setting the area's scroll to its top, a key bringing the
    view back to the cursor. Not verified: the running app's webviews
    (WebView2, WebKit: the wheel, `scrollbar-gutter`, `overscroll-behavior`,
    the `lh` unit), a touch screen, a screen reader, the look of the
    scrollbar on macOS and Linux, a real vendor program.

58. **A terminal whose program is starting** (2026-12-04, the user's
    report: for several seconds after choosing a signed-out program the
    step showed a greyed button and no reason). Additive, `protocol`
    stays 1.
    - `terminal` gains `busy` (a string, 200 characters at most): the
      host's text for "the program is starting". The page draws the
      window as for an interactive terminal (its bar and title, the size
      the terminal will have: the same count of rows, the card's head not
      drawn) with a spinner and that text in the middle of its screen
      area (`role="status"`); the spinner is still under
      `prefers-reduced-motion`. Such a terminal sends nothing (no `input`:
      it is not `interactive`); when the same node becomes `interactive`
      the page tells its size and takes the keyboard then.
    - The `sign-in-terminal` step of `choose_brain` is shown in that
      state, as a progress step (`cancellable`), from the moment the
      sign-in is known to be needed until the program's first readable
      screen: the same node id, so the window stays in place. In a card
      holding a busy terminal the progress block's own label and bar are
      not drawn (the window says it); its Cancel stays, where "Done,
      check" will be.
    Checked: `npm run stage:check` (the text, the status role, nothing
    sent, the same element once interactive); the host's tests of the
    step. Not verified: the running app; how long the real programs take
    to show their first screen (no vendor program was run).

59. **The program's rows no longer follow the window's; arrows with
    modifiers** (2026-12-04, the user's test with the real Antigravity CLI
    on the build of change 56's follow-up: in the wizard's frame the
    program had been told about 16 rows, so it paged its own output,
    "(1-16 of 25 lines)", "shift+up/down Navigate"; the prompt for the
    code was never drawn, and no scrolling of ours can show what a
    program did not draw). Additive, `protocol` stays 1. It replaces the
    row rule of changes 56 and 57 ("the rows told to the program are the
    rows shown").
    - **The size told is the columns that fit and always 40 rows** (the
      block's rows; the host starts the program at 40 rows too). The
      `size` input still carries `rows`; the page sends 40.
    - **The window takes the height the step has.** The screen area's
      height is a whole number of rows, between 4 and 60: a first count
      from the page's height, corrected by measure (what the step's
      scrolling element would scroll by is taken off; the room its own
      height leaves around its content is added), again whenever the
      width or the page's height changes. So the terminal grows with its
      frame instead of being a small box in an empty card.
    - **It scrolls inside the window when the program's screen is
      taller.** The screen is as tall as what the program wrote: the rows
      of `lines` (trailing blank rows are already removed by the host) and
      the cursor's row; forty rows of which twelve are used show no
      scrollbar and no empty band to scroll into. The scrollbar is the
      system's, always given its place, in colours that show on the dark
      screen. The view follows the cursor's row as in change 57.
    - **Keys.** `input`'s `key` also takes an arrow with modifiers held,
      named `Ctrl+`, `Alt+`, `Shift+` (in that order, each at most once,
      one at least) before `Up`, `Down`, `Left` or `Right`: `Shift+Up`,
      `Ctrl+Alt+Left`. The host sends xterm's form, `CSI 1 ; m A..D` with
      m = 1 + Shift (1) + Alt (2) + Control (4), in both cursor-key modes.
      The page takes these presses from the browser (Shift with an arrow
      would select text in the field). The Command key's combinations stay
      the browser's.
    Checked: `npm run stage:check` (the names of the modified arrows, the
    first count's bounds); the host's key bytes
    (`cs-agent` `cli/pty.rs` tests) and, with Node, the ignored
    `a_program_that_pages_a_short_terminal_writes_everything_in_the_mirror`
    (a stand-in that pages under 25 rows: in the mirror's 100 by 40 it
    writes everything, the prompt and the cursor are on the screen, a
    paste is written there, Shift+Up and Shift+Down reach it; in 16 rows
    the same program pages). Measured in headless Edge with the
    `terminal-code` demo: 1200 by 690, 22 rows shown of a 40-row screen
    with 8 rows of history, the step's card ending 28 px above the page's
    bottom and the page not scrolling; 1300 by 900, 41 rows shown; 900 by
    420, 6 rows shown; at each, the prompt's row and the cursor in view,
    the top reached by scrolling the area, a key bringing the view back.
    Not verified: a real vendor program at 40 rows (whether the
    Antigravity CLI then writes its whole sign-in screen is the point of
    the change and was not run here); the running app's webviews; whether
    a program that draws a full-screen interface is comfortable in a
    window that shows part of its 40 rows (the view follows its cursor).

60. **The presence outside the stage's frame** (2026-12-04, the user's
    request, twice: in the wizard's Assistant page the voice animation
    must be out of the frame, above it, on the line of the "Yes" / "No"
    buttons; the band of about 130 px that the corner presence kept above
    a scene was wasted). Additive, `protocol` stays 1; no new message.
    It relaxes "the stage is one page" below to: one page, which the app
    may frame twice at the same time, once whole and once in its compact
    look.
    - **`?presence=out`** on the page's address (the app's main frame in
      the wizard): the page draws no presence of its own, in the corner or
      filling a page without a scene, keeps no room for it above the
      scene (12 px, 56 px when the back and forward buttons show: their
      slim row), and takes the frame's width (side padding 12 to 24 px).
      Everything else is unchanged: scenes, the trusted layer, captions,
      toasts, Escape. A compact look asked of that same page still draws
      the presence (the flag does not apply to it).
    - **The presence itself is the compact look of change 25's page**
      (`?mini=1`: the presence only, filling its frame, the same
      `PresenceControl`), in a second frame of 48 by 48 at the end of the
      title's line (`StagePresence` in `StagePanel.tsx`). One drawing
      code: nothing of the animation is redrawn by the app. It shows no
      scene, no caption, no toast and no approval card (they are not
      drawn in that look), and takes no input but the press the presence
      takes everywhere (stop, pause, resume, with its keyboard keys when
      it has the focus).
    - **Bounds.** The second frame is the same page from the same
      address with the same token in its fragment: the same `Host`,
      `Origin` and token checks, the same `frame-ancestors`. It is a
      second connected page, as a browser tab beside the app already is
      ("several pages may show the session"): it is **counted** like any
      page and as embedded (`hello.embedded`), so the count of browser
      pages (`pages - embedded`) does not change, and nothing in the host
      asks for exactly one page: "a page is connected" stays a count
      above zero, scenes and presence states are broadcast to every page
      in one order, and the host, not a page, speaks the prompts (a
      second page says nothing twice). An event comes from whichever page
      the user acted on, as with a browser tab.
    - **Left out, on purpose**: the brain's mark and
      the attention marker are whatever the compact look draws at that
      size (it was made for a 104 by 52 tile); nothing was added for 48
      by 48. The status text for assistive technology exists in both
      frames (each page has its own).
    Checked: `npm run stage:check`, `npx tsc` for the UI and the stage,
    `npm run i18n:check` (one new label, twelve languages). Looked at in
    headless Edge, the wizard's real page (`AssistantStepScreen` with the
    app's styles, on the mock backend, the stage's development page
    framed with the `4t_sign_in_terminal` and `1_providers` fixtures) at
    1920 by 1080 and 1300 by 900, light and dark, and in Arabic: the
    title, the two buttons and the presence on one line (the presence at
    the line's end: right, left in Arabic), the frame directly under it
    down to the footer (1198 by 851 and 1198 by 671), the terminal window
    filling it with "Done, check" under it, no scrollbar on the wizard's
    page nor in the frame for the terminal step. Not verified: the
    running app (WebView2, WebKit), where the two frames connect to the
    real stage server (two embedded pages at once were not run against
    it; only the code was read); a press on the presence in its new
    place; the presence's look while it speaks at 48 px; a screen
    reader's reading of two status texts.
61. **Under the presence: the model and its effort, not the provider**
    (2026-12-04 and 2026-12-05, the user's requests: the caption under the
    figure, "<provider> (CLI)", repeats what the mark at its centre already
    says; what belongs there is the user's choice, the model and the
    effort level, "Gemini 4 Neon · high"). Additive, `protocol` stays 1.
    It replaces the line of muted text of change 53.
    - **`brain.effort?`**: the effort level chosen (`low`, `medium`,
      `high`…), sent when the brain in use has one
      (`BrainBadge::from_report`, the report's `effort`); left out
      otherwise. Like the rest of the badge it is the host's display data,
      never a scene's: a model cannot set it. A change of model or effort
      sends a new `brain` message at once (`Stage::set_brain`).
    - The line (`.presence-brain`): the model's name, then "· <effort>"
      when there is one; never the provider's name. Small, muted, no box,
      no pointer events; inside the circle right under the mark where
      the mark is at the centre (ring, orb: the user's request of
      2026-12-05), under the figure (0.42 of the side below the centre)
      for bars and wave. Nothing when the brain has neither (a program on its own
      default model). Not drawn where the figure is small: under 240 px,
      in the corner form and in the compact look (`?mini=1`, the 48 px
      presence of change 60).
    - Everywhere, drawn or not: the visually hidden label that is part of
      the presence control's accessible name, "<provider> · <model> ·
      <effort>", and the control's tooltip, whose second line it is after
      the press action (`PresenceControl::setAbout`).
    - Development only: the demo page also takes `&brainEffort=…`.
    Checked: `npm run stage:check` (the line's two parts, no provider in
    it, the label, the message with and without `effort`), `npx tsc -p
    stage`, cs-server `brain_badge_snapshots_changes_and_clearing`. Looked
    at in headless Edge, the development page's `still` demo with a brain
    named in the address, the four forms, dark and light, and the compact
    look. Not verified: the tooltip as WebView2 and WebKit show it (two
    lines), a screen reader's reading of the control's name, the running
    app after a real change of effort.
62. **A `choice` by group: one section per provider, its models under it**
    (2026-12-04 and 2026-12-05, the user's requests: the list of the
    assistant's models was one flat set of "Provider · Model" cards; it is
    one section per provider, with the provider's mark, name and state as
    the heading and its models as the cards under it, as the provider's own
    program lists them). Additive, `protocol` stays 1.
    - **`choice.groups?`**: `[{id, title, icon?, meta?, current?}]`, at
      most 20, in display order. `icon` is one of the stage's icons (a
      provider's mark), `meta` one short line beside the title (the
      group's state), `current: true` the group of the one in use (the
      page shows the localised "in use" mark of lists).
    - **`option.group?`**: the id of the group the option is shown under;
      **`option.badge?`** (a short mark, 40 characters) and
      **`option.current?`** (`true`, `"assistant"` or `"default"`, as a
      `list` item has it). An option naming no known group is shown after
      the groups. Without `groups` the block is the flat set it was.
    - The page draws each group as a heading across the options' grid
      (`.b-choice-group`, `role="heading"`), then its options; a heading is
      not a control and emits nothing: the events are the options'
      (`select`), unchanged, so a spoken ordinal, a click and a model's
      answer keep choosing by option id.
    - The order is the host's, never the page's: the group of the one in
      use first, then the others in their declared order, and in each group
      the one in use first (`cs_server::current::grouped_current_first`,
      mirrored by `groupedCurrentFirst` in the window's `src/lib/current.ts`).
    - Display only: like `icon` and `description`, a model's scene may set
      these props (validated: lengths, ids, the icon's name); they give no
      capability.
    - Used by `choose_brain`'s list (`Step::groups`, `Opt::group`,
      `Opt::badge`, `Opt::current`): a card is titled by its model alone;
      its description holds only what is the model's own (a local model's
      size, why it cannot be chosen); "recommended for conversation" is the
      badge; a provider without a listed model keeps its section with one
      card, its action.
    Checked: `stage/scripts/check.mjs` (sections in the groups' order, an
    empty group, an unknown group last, the marks, a click on an option, the
    flat set without `groups`), cs-server `current` and `choose_brain`
    tests, `npx tsc -p stage`. Looked at in headless Edge: the development
    page's `brains` demo with invented data (five providers, one in use),
    dark and light, 1100 px wide. Not verified: the running app's list with
    the real providers; a list longer than one page (24 cards: a section
    may then continue on the next page under no heading of its own);
    right-to-left layout; a screen reader's reading of the headings.
63. **Inputs `radio` and `steps`, and a form field that follows another**
    (2026-12-05, the user's request: a provider's models one per line and,
    under them, one Effort line with a stop per level, as the vendor's own
    picker shows them, instead of one entry per model and level).
    Additive, `protocol` stays 1.
    - **`input.kind: 'radio'`**: `options` (the choice's option shape:
      `id`, `label`, `badge?`, `current?`, `disabled?`) one per line, one
      chosen; native radio buttons in a `role="radiogroup"` named by the
      field's label (one tab stop, the arrow keys move the choice). The
      value is the option's id.
    - **`input.kind: 'steps'`**: `options` are a small ordered set of
      levels, lowest first; an option's `description` is the one line
      shown under the control while it is the level chosen. Drawn as a
      track with one stop per level, the level's word under each stop,
      the chosen one larger, the track filled up to it in the theme's
      accent, an arrow at both ends. The value is the option's id.
      *Why a slider and not a radio group*: the levels are positions on an
      ordered scale, which `role="slider"` says (`aria-valuemin` 0,
      `aria-valuemax`, `aria-valuenow` the index, `aria-valuetext` the
      level's word, `aria-describedby` the line under it) and a radio
      group does not; one tab stop either way. Keys: Left and Right
      (mirrored in right-to-left), Up and Down, Home, End. Pointer: a
      click on a stop or on a level's word, a drag along the track (each
      level passed is shown; the change is settled on release, so a host
      acting on it acts once), the two arrows (pointer only: not in the
      tab order, hidden from the accessibility tree, since the keys do
      the same).
    - **`input.follows?`** and **`input.by?`**, for a field of a `form`:
      `follows` is the id of another field of the same form, `by` an
      object `{<that field's value>: {options: [ids], value?}}` (at most
      100 values, 50 ids each, `value` one of them): the options offered
      for each value of the followed field, among the field's `options`
      and in their order, and the one shown chosen when the followed
      field takes that value. The page applies it at once, without a
      round trip, when the followed field changes (a click, or a value
      the server sets). A value without an entry offers nothing; a
      `steps` field with fewer than two levels offered is not shown, and
      a field not shown is left out of the form's `submit` value. Both
      props go together (validated).
    - Events: a `radio` or `steps` input outside a form sends `change`
      with the option's id, checked against its options as `select` is. A
      host step's own control named `act-<name>` gives its workflow the
      action `<name>-<option id>`.
    - Like `select`, these are display and choice only: a model's scene
      may use them (validated: kinds, options, ids, lengths); they give
      no capability.
    - Used by `choose_brain`: the setup's `setup-model` step is one form,
      the `model` field (`radio`: one line per model, the one in use first
      and marked, "recommended for conversation" as the badge) and the
      `effort` field (`steps`, following `model`: each model's own levels,
      absent for a model with fewer than two); the separate
      `setup-effort` step is gone. The list by provider shows, above its
      sections, the effort of the model in use (`act-effort`, a `steps`
      input labelled with the model's name) when that model has several
      levels, and the card of the model in use carries its level as a
      badge.
    - Development only: the demo page's `brain-model` demo (`&model=`,
      `&level=`, `&ui=ar`), and the control in its `brains` demo.
    Checked: `stage/scripts/check.mjs` (the slider's role and values, the
    keys, one `change` per move and none past the first level, the form's
    `submit` value as the model changes, a model without levels), cs-server
    `the_setup_has_one_step_for_the_model_and_its_effort`,
    `the_list_shows_base_models_and_changes_the_effort_of_the_one_in_use`
    (both scenes pass the catalogue's checks), the setup's stage fixtures
    (`5_model`), `npx tsc -p stage`. Looked at in headless Edge, the
    development page with invented data, 1100 px wide: the setup step dark,
    light and in Arabic (right to left: the track starts on the right, the
    Left key raises the level), the control on its first level with
    keyboard focus and on its last after End, a model without levels (no
    control, nothing submitted for it), the list with the control. Not
    verified: the running app (WebView2, WebKit); a drag with a real
    pointer or a finger (the checks press keys and click); a screen
    reader's reading of the slider; the control where the stage is narrow
    (the side panel) or with six levels; a model list longer than the
    radio group's height (it then scrolls inside the step, not looked at);
    the control inside the section of the provider in use (it is above the
    sections, see the decision entry).
64. **A `choice` as cards that fold (`layout: 'accordion'`): one card per
    provider, the one in use unfolded on its models and its effort**
    (2026-12-05, the user's request and approved mock-up: the list of the
    assistant's models showed every provider's models at once, with the
    effort control above everything, and a vendor seemed to be there
    twice; it is one card per provider, the one in use first and unfolded,
    the others one line each with a chevron). Additive, `protocol` stays 1.
    - **`choice.layout: 'accordion'`**: each of the block's `groups` is a
      card whose header is a button; one card is unfolded at a time.
    - **`groups[]`** gains, all optional and display only: `subtitle` (one
      muted line under the title, 200 characters), `tone: 'ok'|'warn'` (a
      dot before `meta`, the card's short state at the end of the header),
      `open` (the card unfolded; at most one, validated), `section` (80
      characters: a small label above the first card of each run of cards
      that name it), `more` (80 characters: the label of the row that
      reveals the card's `extra` options), `actions` (its options are
      actions, a row each with its icon and description, not a set to
      choose one from). `current: true` shows the localised "in use" mark
      in the header instead of `meta` and gives the card the accent
      border.
    - **`option.extra?`**: shown once its card's `more` row was pressed;
      the option that is the block's `value` is always shown.
    - **`choice.value`** is the option chosen (its radio checked);
      **`choice.question`** is the label above the rows of a card ("Model").
    - **Children**: a `choice` takes children only with this layout
      (validated); they are drawn in the open card under its rows: the
      controls of what is chosen (an `input` of kind `steps`, a `choice`
      of chips).
    - **Events**: `select` with an option's id, as before (a row or an
      action). New: `press` with `{group: <id>, open: <bool>}` when a
      header is pressed and `{more: <id>}` for the row that reveals the
      rest (validated: the layout, a known group, a group that has
      `more`). The page folds and unfolds at once, without waiting, and
      keeps its state until the host's `open` changes: a model's scene
      works without answering each press.
    - **Options limit**: a `choice` takes 100 options (it was 50).
    - **Keyboard and accessibility**: a header is a `button` with
      `aria-expanded` and `aria-controls`; Up, Down, Home and End move
      between the headers, Enter and Space press one. The rows of a card
      are a `role="radiogroup"` named by the card's title (and the
      block's `question`), each row a `role="radio"` with `aria-checked`,
      one tab stop on the row chosen. *The arrows move the focus among
      the rows without choosing*, unlike a native radio group: a choice
      here acts at once (it switches what is in use), so only Enter,
      Space or a click makes it. When a header unfolds its card the focus
      goes to the row chosen in it, else to its first row. Logical
      properties throughout, so right to left mirrors the card; the
      unfold animation (180 ms) is off under `prefers-reduced-motion`.
      Under 640 px of block width the rows are one column.
    - New icon `key`.
    - **Used by `choose_brain`'s list** (`Step::accordion`, `Step::chosen`,
      `Step::question`, `Step::inside`, `OptGroup`'s new fields,
      `Opt::extra`); a header's press is the workflow action
      `open-<card>` or `fold-<card>`, the `more` row `more-<card>`. Only
      the open card's rows are in the scene (a card unfolded by the page
      is filled by the host's answer). See "Choosing the assistant's
      brain" below for the cards, and the decision entry for the order.
    - Removed with it: the list no longer uses the sections of change 62
      (`choice.groups` with `layout: 'cards'` stays in the catalogue and
      in the page, for model scenes; no host step uses it now), the
      effort control above the list, the list's pages (`prev`, `next`).
    - Development only: the demo page's `brains` demo is this list with
      invented data (`&open=<card>`, `&older=1`, `&model=orchestrator`,
      `&ui=ar`).
    Checked: `stage/scripts/check.mjs` ("an accordion choice": the
    headers' state and what they control, the sections, the radio group
    and its one tab stop, the arrows moving without choosing, a click
    choosing, Up, Down and End between headers, a header unfolding its
    card and folding the other with its `press`, the focus going to the
    open card, the `more` row, the host's `open` winning, the action rows,
    the same node drawn again as a flat set), cs-server's `choose_brain`
    tests (each scene passes the catalogue's checks), `npx tsc -p stage`.
    Looked at in headless Edge, the development page with invented data:
    see the decision entry for the list of views. Not verified: the
    running app (WebView2, WebKit); a screen reader's reading of the
    cards; the unfold animation as it plays (screenshots are still); a
    model's own scene using the layout.
65. **Three model cards above the presence; no provider mark in the animation**
    (2026-12-06). Additive, `protocol` stays 1. Replaces the provider mark
    and model caption drawn inside or over the presence animation (changes
    48, 53, 61) with three interactive rounded cards in a row above the
    presence when no scene is shown.
    - **New server message `models`**: `{type: "models", stt: ModelCard | null,
      tts: ModelCard | null}` where `ModelCard` is `{id, name, installed}`
      (the card message stays host-only and never enters a scene; its data is
      shared with the model-facing `AppStateSnapshot` built by the same host
      function so the cards and the model cannot diverge, see
      `docs/decisions/assistant-and-brains.md`). Sent
      on connection and resync (before `brain`) and whenever the active
      speech-to-text model or the active speech-synthesis model (the
      assistant voice's model, else the default voice model) changes
      (`Stage::set_models`). `brain` (`BrainBadge | null`) continues to carry
      the language model card's provider, icon, model and effort.
    - **New host event `host-models`**: pressing one of the three cards sends
      `{type: "event", rev, id: "host-models", name: "press", value: "stt" |
      "brain" | "tts"}` on real clicks (`isTrusted`; keyboard Enter/Space on
      the native `<button>`). Reserved under the `host-` prefix (outside any
      scene and `rev`; unreachable from model scenes or `custom` frames).
      Handled by `Workflows::tap_models` through the normal click path
      (`Origin::Click`): `stt` starts `models_list {family: "speech_to_text"}`,
      `brain` starts `choose_brain {}`, and `tts` starts
      `models_list {family: "voice"}`. Switching models and installing
      uninstalled models keep their existing approval and settings paths;
      nothing new approves or installs.
    - **The three cards (`stage/src/models.ts`)**: speech recognition (`ear`
      icon), intelligence (`brain` icon, with the provider's mark from
      `marks.ts` / `icons.ts` beside the provider name when configured), and
      speech synthesis (`mouth` icon). Uninstalled or unconfigured cards show
      their localised status (`t().models`, all twelve interface languages)
      with a warning indicator. Hidden while a scene is shown, in the compact
      look (`?mini=1`) and with `?presence=out`. Laid out in normal flex
      flow above a shrinking presence slot so the cards never cover the
      animation at small heights, and compacted to stay in one row at narrow
      widths (`380 px`).
    - **Presence animation**: `Marks::drawBrain`, `.presence-brain` and
      `hollow` driving are removed from `PresenceView`, so prism, ring, orb,
      bars and wave draw without any logo or caption in the centre. The
      presence button keeps the plain-text brain summary (`brainAbout`) in
      its tooltip for compact mode.
    - **Development only**: `DemoTransport` accepts `?stt=<name>&sttInstalled=0|1`,
      `?tts=<name>&ttsInstalled=0|1` and `?brain=none` alongside the existing
      `?brain=` parameters.
    Fixtures: `stage_fixtures/server/models.json` and
    `stage_fixtures/client/event_models_press.json`. Checked: `npm run
    stage:build`, `npm run stage:check` (181 passed, 119 fixture items),
    `npm run i18n:check` (12 languages), `npm run build`, `cargo test -p
    cs-server --lib --tests` (protocol, snapshot, `host-models` trust and
    dispatch into `models_list` and `choose_brain`, `stage` WebSocket
    handshake and fixtures), `cargo test -p clone-studio --lib --tests`
    (196 passed). Looked at in headless Microsoft Edge on Windows across
    eight views: 1200×900 dark and light, 380×820 dark and light, 900×440
    small height, not-installed/unconfigured states, Arabic RTL, and Ring
    style (zero horizontal overflow, zero overlap with the presence, cards
    always in one row). Not verified: the running Tauri desktop app
    (WebView2, WebKit) with live model switches or installs; hover/focus
    states in a live window; a screen reader; native speaker review of the
    non-French/non-English interface translations.
66. **Work going on in the background** (2026-12-07). Additive, `protocol`
    stays 1. A progress step may offer "Continue in the background": the
    `progress` block's optional `background` prop is the button's label, and
    its click sends `press` with value `"background"` (accepted only where
    the prop is set). The workflow then ends while its work goes on; a new
    server message `{type: "work", label: string | null, fraction: number |
    null}` shows that work's line and progress in a strip like the install
    strip, above the scene; `label: null` hides it. It is resent on
    reconnection.

67. **Inline `select` on `list` items** (2026-12-07). Additive, `protocol` stays
    1. A `list` item takes an optional `select` object `{label, value, options}`
    (`label` up to 120 chars, `value` up to 80 chars matching one of `options`,
    `options` validated with the same rule as `input` kind `select`). The page
    renders a `<select class="b-select b-list-select">` inside the item's text
    column with `aria-label` set to `label` and emits a `change` event with
    `{item, value}` on the `list` node when changed (`scene::check_event`
    verifies that `item` has `select` and `value` is a non-disabled option of
    that item). Workflows receive it on `act-*` lists as
    `Input::Action("pick-<item>:<value>")`. Used by `models_list` to group
    speech-to-text models into one row per registry family with a variant
    dropdown.
68. **A form's text field reports what is typed** (2026-12-07; the user's
    report: a text corrected by typing, then "continue" said, was generated
    from the text before the correction). Additive, `protocol` stays 1. A
    `form` emits `change` `{key, value}` for a `text` field 400 ms after
    typing pauses (and when the field is left); the host keeps it as the
    step's value without sending the scene again. A step continued by voice
    then takes what was typed.
69. **The waiting list** (2026-12-10; the user's report: "stay signed in?"
    vanished once they had signed in, unanswered). Additive, `protocol`
    stays 1. New message `pending` `{badge, heading, items: Node[]}`, sent
    whole on every change and in every snapshot, outside `rev`: the
    questions set aside unanswered (an approval card whose moment passed,
    with its own `host-card-…` ids and buttons, events routed as for
    `cards`) and the messages a watch could not show (`host-pending-N`
    cards with `-show` and `-dismiss` buttons, presses only). Every item is
    trusted; the page draws the others nowhere. The page shows `badge` as a
    red button in the corner when `items` is not empty; it opens the list
    in a trusted frame (the seal) above the scene, closed by its × or
    Escape, a state of the page's own (nothing is sent). A set-aside card
    is no longer something the stage waits on (`needs_user`).
70. **A terminal's close control** (2026-12-11; the user's request: when
    opencode is chosen, show its own setup in a terminal with its window's
    decoration and tell the user to close the terminal once it is
    configured). Additive, `protocol` stays 1. The `terminal` block gains
    `close?: string` (80 characters), the label of a close control drawn at
    the end of the window's bar (an × icon, its label as accessible name
    and tooltip), shown only when the terminal is `interactive`. A press
    sends `input` with `{close: true}`; the host accepts that value only
    from its own interactive terminal that offers the control
    (`scene::check_event`), and it never reaches the program: the host
    stops the program and checks what it left, as when the program ends by
    itself. The three discs stay decoration. Used by `choose_brain` on
    every mirrored sign-in screen, and on a program's own setup (opencode),
    whose step asks the user to close the window when done.
    Checked: `stage/scripts/check.mjs` (the control hidden when not offered
    or not interactive, its label, its icon, one `{close: true}` per press
    and nothing else), cs-server `a_terminal_of_a_models_scene_takes_no_input`
    (the value refused where the control is not offered),
    `the_windows_close_control_ends_the_program_and_checks`,
    `a_setup_says_to_close_the_window_and_a_close_with_nothing_set_up_goes_back`.
    Not verified: the running app (WebView2, WebKit), the control's look
    in the light theme and right to left (the grid and its window stay left
    to right), a screen reader.

## Why

The user wants everything to go through the voice assistant. An interface is
shown only when one is needed ("affiche-toi", "clone une voix", "montre mes
voix"), built on the spot from ready-made blocks: the voice animation, a
list, a choice, a button to accept. The fixed screens of Clone Studio
(Voices, Generate, Models, Assistant, Artifacts) stop being the product; the
abilities behind them stay.

## The shape

```
            ┌──────────────────────── host process ────────────────────────┐
 microphone │ cs-audio ─ hands-free ─ speech-to-text ─┐                    │
 speakers  ◄┤ cs-audio ◄─ TTS ◄──────── cs-agent ◄────┘  (LLM or CLI brain)│
            │                              │ tools                         │
            │              cs-server: tools, workflows, STAGE              │
            │                 ├── MCP (/mcp)            (exists)           │
            │                 └── stage (/stage, /stage/ws)   (new)        │
            └──────────────────────────────┬───────────────────────────────┘
                                           │ HTTP + WebSocket, 127.0.0.1
                                  ┌────────┴────────┐
                                  │ browser window  │  the stage page:
                                  │ (app-mode tab)  │  renders scenes, sends events
                                  └─────────────────┘
```

- **The host keeps the sound.** Microphone, speakers, models and the agent
  stay in the host process (Rust, cpal). The browser is a display and a
  pointer: it needs no microphone permission and plays no audio. (A remote
  web version, where the browser records and plays, is a later step and uses
  the same protocol plus audio transport.)
- **The stage is one page** (the app may frame it twice at once, whole and in its compact look: change 60) served by the host on loopback. The host pushes
  *scenes* to it over a WebSocket and receives *events* (a press, a choice, a
  submitted form). The page holds no application logic and no state of its
  own: on reconnect it gets the current scene again.
- **Scenes are data, not code.** A scene is a tree of nodes taken from a fixed
  catalogue of blocks. A language model writes a small JSON tree far more
  reliably than a page of JavaScript, the result always looks like the rest,
  and it cannot do anything a block does not do.
- **Generated code is the exception**, for what no block covers ("fais-moi
  une animation de…"): a `custom` node holds HTML/CSS/JS written by the
  model, run in a sandboxed iframe with no network and no access to the page,
  fed only by a small message API (audio frames in, plain events out).
- **Workflows carry the multi-step work.** Cloning a voice is a guided
  sequence (mode, name, language, model, take or excerpt, cleaning,
  transcript check, consent, cloning). It runs on the host as a state machine
  that shows one trusted scene per step and advances on clicks by itself; the
  model starts it and relays what the user says, step by step. It does not
  improvise the steps, and it cannot skip or give the consent.

## Trust

The rule that already holds for MCP agents and the in-app assistant holds
here: **what needs the user's decision is decided by a real gesture of the
user, checked in code.**

- A node is *trusted* when the host's own code created it (a workflow
  step, an approval card for a clone / deletion / install request). A node
  the model sent through `ui_show` / `ui_ask` / `ui_patch` / `ui_custom` is
  *untrusted*, always: the server builds model nodes itself from the checked
  JSON and never marks them; a scene or patch that contains `trusted`, an
  unknown key or prop, or an id starting with `host-` is refused.
- On the wire a trusted node carries `"trusted": true`. The page draws the
  gold frame and seal only around a node that is `trusted` **and** of type
  `confirm`, and around every card of the `cards` message; other trusted
  nodes look like ordinary content. So the consent of a workflow is a
  trusted `confirm`, and a model's `confirm` (never trusted) cannot look
  like it.
- While a workflow runs, its trusted scene owns the stage: `ui_show`,
  `ui_ask`, `ui_patch`, `ui_clear` and `ui_custom` are refused with an
  explanation (relay answers with `workflow_answer`), so no model scene can
  replace or sit beside a step. Approval cards are drawn above any scene.
- Events from untrusted nodes only go back to the model as a tool result
  (the pending `ui_ask`). They can never approve a clone, give consent,
  delete, install or change a user-only setting: approvals listen only to
  `host-card-…` nodes, and a workflow only to its own trusted scene.
- Consent (a workflow's `user_only` step, a clone approval card) needs, on
  the trusted `confirm`, a `change true` then a `press confirm`. Only that
  click path makes the `Consent` value (a Rust type no other code can
  build) that cloning or approving takes. `workflow_answer`, a spoken
  answer, a `custom` message and an untrusted look-alike cannot (tests:
  `crates/server/tests/stage.rs`).
- Consent and approvals are always rendered by trusted nodes, in the page's
  own frame, never inside a `custom` iframe, and visually distinct (a frame
  the model's scenes cannot draw). A `custom` node cannot cover them.
- The WebSocket needs the stage token; the upgrade is refused unless `Origin`
  is the stage's own origin; the server binds 127.0.0.1 only. The token
  travels in the URL fragment (never sent in an HTTP request line, not
  logged), then in the first WebSocket message.

## Transport

- `GET /stage/` and assets: the built page (no secret in it). Served from a
  directory in development (`stage/dist`, overridable) and embedded in the
  binary for release.
- `GET /stage/ws`: WebSocket. Text frames carry JSON messages; one message
  per frame. First client message must be `hello` with the token, within 5 s.
- One *session* (the conversation and its scene) for now; several pages may
  connect and mirror it. The data model keeps a session id so that a server
  can hold several later.

### Messages, server to page

`brain` carries `{brain: {provider: string, icon?: string, name: string, model: string} | null}`:
display identity for the presence (changes 48 and 53; `icon` is one of the icons, the host's
choice for the provider). `null` clears it. It is included
in every connection/resync snapshot and broadcast only when changed, without
changing the scene revision. It never crosses into a custom iframe.

| type | fields | meaning |
|---|---|---|
| `welcome` | `protocol: 1`, `sessionId`, `locale` (`fr`, `en`, …: the assistant's language, that of the texts the host builds), `theme` (`auto`), optional `uiLocale` (the interface language when the user chose one: `ui.language` or a launch override; the page's own words and direction follow it, else its `?ui=` parameter, else the browser's language) | answer to `hello` |
| `scene` | `rev`, `root: Node \| null`, `title?` | replace the whole scene; `null` = nothing shown, the page shows the presence alone; a resync repeats the current `rev` |
| `cards` | `cards: Node[]` | the approval cards (trusted), above the scene; `[]` when none waits |
| `patch` | `rev`, `ops: Op[]` | incremental change (progress, a list item's state) |
| `presence` | `state`, `style`, `press?`, `activity?` | the assistant's state for the animation: `idle`, `waiting`, `hearing`, `transcribing`, `thinking`, `tool`, `speaking`, `sleeping`, `paused`, `blocked`, `loading`, `ignored` (a brief cue, change 27); style `ring` \| `bars` \| `wave` \| `orb`; `press`: what a press on the presence does now (`stop` \| `retry` \| `wake` \| `finish` \| `pause` \| `resume`) |
| `audio` | `source: 'mic' \| 'speech'`, `bands` (base64, 24 bytes), `level` (0..255) | spectrum frames, about 30 per second while there is sound |
| `caption` | `role: 'user' \| 'assistant'`, `text`, `final` | what was heard / is being said. Sent only when the setting `stage.captions` is on (off by default: no text on screen unless the user asks); off, the host sends none at all |
| `toast` | `tone` (`neutral` \| `info` \| `success` \| `warning` \| `danger`), `text`, `ttlMs?` | passing notice |
| `ignored` | `reason` (`not-recognised`, `other-voice`, `own-voice`, `clip-echo`, `no-words`, `asleep`, `blocked`, `busy`), `count`, `name?`, `detail?` | something heard was not acted on: the page words the reason in its language as one toast-like line for 3.5 s, a repeat of the same reason within 4 s updates it with a count; never the words heard; `name` for the lines that suggest saying it; `detail` (score and rule) only in the setting `stage.ignoredDetail`; `offer?` (`{action: "voice-filter-off", nonce}`: the line's button, pressed as `event` `host-ignored` `press` with the nonce, change 43); nothing at all with `stage.showIgnored` off |
| `focus` | | bring the window to the front |
| `bye` | `reason` (`hidden`: close the window, do not reconnect; `stopping`: reconnect later) | the host is closing the session |

`Op`: `{op: 'set', id, props}` (shallow merge of props; a `null` value removes the prop) · `{op: 'replace', id, node}` · `{op: 'remove', id}` · `{op: 'append', parent, node, before?}`.

`rev` increases by one with every `scene` or `patch`. A page that misses one
asks for a resync.

### Messages, page to server

| type | fields | meaning |
|---|---|---|
| `hello` | `protocol: 1`, `token`, `viewport: {w, h}`, `locale` | first message |
| `event` | `rev`, `id`, `name`, `value?` | the user acted on node `id` |
| `custom` | `id`, `name`, `value?` | message from a `custom` node's iframe (never trusted) |
| `resync` | | send the current scene again |
| `paste` | `id` | the user pasted or dropped what the page uploaded (`POST /stage/paste`, change 28) |

On the reserved id `host-presence`, `press` (value: the `press` the page
showed) is the press on the presence; the server ignores `rev` for it.

Event names: `press` (button, list action), `select` (choice, list; value =
option id or ids), `change` (input; value), `submit` (form; value = object of
field values), `dismiss` (close / cancel a card), `range` (range picker;
`{start, end}`), `record` (`start` \| `stop`), `play` (`start` \| `stop`
\| `pause` \| `resume` on a player), `seek` (player; value = seconds into
its clip, change 46).

## The catalogue (version 1)

Every node: `{id, type, props?, children?}`. `id` is unique in the scene,
`[a-z0-9_-]{1,40}`. Unknown types or props are refused when the scene is
validated (the model gets the list of errors), never rendered.

Layout and text
- `stack` : `direction: 'column' | 'row'`, `gap: 'sm'|'md'|'lg'`, `align: 'start'|'center'|'end'|'stretch'|'between'`. Children.
- `card` : `title?`, `tone?: 'neutral'|'info'|'warning'|'danger'`, `dismissible?`, `look?: 'plain'|'hud'` (`hud`: a section panel, change 47), `icon?` (one of the icons, before the title), `meta?` (short text at the end of the header, 80 characters). Children.
- `heading` : `text`, `level: 1|2|3`.
- `text` : `text`, `tone?: 'normal'|'muted'`, `size?: 'sm'|'md'|'lg'`, `mono?` (fixed-width), `clamp?` (lines shown before "Show all"), `copy?` (the page's own "Copy" button, copying exactly the text: a command to paste in a terminal). Plain text only, no markup.
- `divider`.
- `terminal` : `lines: string[]` (at most 40 rows, 160 characters per row; trailing blank rows already removed), `styles?` (per row of `lines`, its runs in order: `{len, fg?, bg?, bold?, dim?, italic?, underline?, inverse?}`, `len` 1..160 and at most 160 characters a row, a colour a whole number 0..15 or `#rrggbb`, nothing else; change 54), `label?` (accessible name, 200 characters), `cursor?: {row, col}` (whole numbers, 0..39 and 0..159, including blank cells), `history?` and `historyStyles?` (the rows that scrolled off the top, at most 500, as `lines` and `styles`; change 57), `interactive?`, `link?`, `linkLabel?` and the `input` event (change 56; the size told is the columns that fit and 40 rows, modified arrows are keys: change 59). Otherwise display only, no events or children; literal text, no wrapping, horizontal scroll and an eight-row minimum height; its own dark background in both themes, the colours set by the page from the validated values. Changes 51 and 54.

The assistant
- `presence` : `size: 'sm'|'md'|'lg'|'fill'`. The voice animation. A scene
  without one gets a small presence in a corner, so the assistant is always
  visible when it speaks or listens.

Choosing and acting
- `list` : `items: [{id, title, icon?, subtitle?, meta?, badge?, current?, actions?: [{id, label, tone?, icon?}], url?}]`
  (an item's `icon`: one of the icons, before the title, change 53),
  `select: 'none'|'single'|'multi'`, `empty?` (text when there are no items),
  `density?: 'normal'|'compact'`. **Compact** (2026-11-27, the user's « une liste avec par ligne le
  nom de la voix, la licence et une icône pour écouter, le tout sur une seule ligne »): one line per
  item, about 38 px, no wrap: an action with icon `play` or `stop` first, the title (ellipsis, full
  text as its tooltip), `meta` and `badge` small and muted, the `current` mark, the other actions
  as icons at the end; no subtitle; the list scrolls inside the step. An action with `icon` is an
  icon-only button whose `label` is its accessible name and tooltip. In a workflow step, a list
  whose id starts with `act-` sends its item actions to the workflow as `<action>-<item>`. Used by
  every homogeneous list of ready-made voices: `choose_voice_for_model` (`act-voices`, the other
  languages folded as `lang-<code>` options, `act-more` for the open one; per line ▶/■, the
  name, the licence short and the gender letter, "par défaut", the assistant's mark, add and use),
  the first run's voice choice (`act-voices`, `act-more-<code>`, `listen` and `pick`), and
  `list_preset_voices`' ready scene. Fixture: `server/voice_for_model/after_install.json`.
  `current` marks the item in use: `true`, or its role when a list has
  several kinds, `"assistant"` (the assistant's voice) or `"default"` (a
  default: the system's device, the model for new voices, `speak`'s voice);
  anything else is refused. The page shows it as a small localised badge
  ("En cours d’utilisation", "Voix de l’assistant", "Par défaut"), part of
  the item's accessible name. Cosmetic: a model's scene may set it. The page
  keeps the order it is given; the ready scenes of the tools come with the
  one in use first (`cs_server::current`, AGENTS.md "Lists: the one in use
  first, marked").
- `choice` : `question?`, `options: [{id, label, description?, icon?, disabled?, reason?, group?, badge?, current?, extra?}]` (at most 100),
  `groups?: [{id, title, icon?, meta?, current?, subtitle?, tone?, open?, section?, more?, actions?}]` (change 62: one section per group; change 64: one card per group),
  `multi?: boolean`, `layout: 'cards'|'chips'|'list'|'accordion'`, `value?`. With `accordion` (change 64): children (the open card's controls), and `press` with `{group, open}` or `{more}` beside `select`.
- `terminal` (change 56, more) : `interactive?` (the host's own scenes only: the block takes the keyboard and emits `input`, see change 56 for the value's shapes), `link?` (at most 8 `{row, col, len}`: the cells of the link the host may open), `linkLabel?`. `close?` (change 70: the window's close control, interactive only; a press sends `{close: true}`). Drawn as a dark window whose title is `label`; `dir="ltr"`.
- `button` : `label`, `tone: 'primary'|'secondary'|'danger'`, `disabled?`, `reason?`, `icon?` (`iconOnly` of change 55 was removed by change 56).
- `confirm` : `title`, `body?`, `confirmLabel`, `cancelLabel`, `danger?`,
  `check?: {label}` (a checkbox that must be ticked before confirming:
  consent). Emits `change` (`true`/`false`) when the box changes, and
  `press` with value `confirm` or `cancel`.
- `input` : `kind: 'text'|'number'|'select'|'toggle'|'slider'|'radio'|'steps'` (`follows?`, `by?` in a form: change 63), `label`, `value?`,
  `placeholder?`, `options?`, `min?`, `max?`, `step?`, `help?`, `pasteLabel?` (host steps
  only: a Paste button beside a text field, change 45).
- `form` : `fields: Input[]` (same props as `input`, each with an `id`), `submitLabel`,
  `focus?` (a number: whenever it changes, the first field takes the keyboard focus, its text selected).
  Emits `submit` with the field values, and `press` `{paste: <field id>}` for a field's Paste
  button when the page could not read the clipboard itself.
- `progress` : `label?`, `fraction?` (absent = indeterminate; the percentage shown is rounded down,
  never 100 % before the end), `cancellable?`, `detail?` (a line under the bar), `install?` (the model
  whose install in the host's shared slot this block shows: its `label`, `fraction` and `detail`
  follow the slot's status by patches, as the window's banner shows them: the phase, the bytes while
  files download, the last log line, a fraction only while bytes are counted; the window's banner
  and the page's own install strip step aside for it while it is on screen: one display per install;
  its Cancel cancels the install).
- `notice` : `tone`, `text`.

Sound and media (the sound itself is recorded and played by the host)
- `recorder` : `maxSecs` (1 to 30), `state: 'idle'|'recording'|'done'`, `elapsed?`, `label?`. Shows the level from `audio` frames. Host-bound: `record start|stop` records the reference on the host.
- `player` : `clip` (`reference`, `reference-original`, `reference-cleaned`, `designed`, `isolation-original`, `isolation-vocals` or `isolation-voice-N`), `label?`, `durationSecs?`, `state: 'idle'|'playing'|'paused'`, `elapsed?`. Host-bound: `play start|stop|pause|resume` plays on the host's speakers (change 36); a slider with the time played on its left and the time left (negative) on its right sends `seek` (change 46).
- `range` : `durationSecs`, `start`, `end`, `minSecs`, `maxSecs`, `source?` (a `source_id` the host gave), `label?`. A time-range picker; with a `source`, `play` plays the current range on the host.
- `transcript` : `turns: [{role, text}]`. The conversation as text, when asked for. Optional
  `format` (`plain` | `markdown`: the assistant turns are Markdown, drawn as inert text, links
  never followed, images never loaded), `name`, `icon`, `model` (a chat header). Change 50.
- `image` : `paste` (an id of the host's paste store; a model may name only the paste on screen), `alt`, `width?`, `height?`. A pasted image, fetched by the page with the token; click to zoom.
- `settings` : `document` (a section of the backend settings document). Rendered generically.

Files (host only; a model's scene with it is refused)
- `files` : `crumbs: [{id, label}]` (the folder, from a place or the root),
  `places?: [{id, label, kind: home|desktop|documents|downloads|music|movies|volume}]`,
  `entries: [{id, name, kind: 'dir'|'file', size?, modified? (Unix s),
  duration? (s, probed lazily), disabled? (a file the decoder cannot read,
  shown when `showAll`), link?, highlight? (a candidate of an ambiguous
  spoken name)}]`, `showAll?`, `sort?: 'name'|'date'`, `page?`, `pages?`,
  `total?`, `hidden?` (files the filter leaves out), `canUp?`, `error?` (why
  the folder shows nothing: macOS privacy, permissions), `label?`. Folders
  first, then files; pages of 150. Emits `press` with `{action: 'open',
  entry}`, `{action: 'up'}`, `{action: 'crumb', crumb}`, `{action: 'place',
  place}`, `{action: 'sort', by}`, `{action: 'filter', all}`, `{action:
  'page', page}`. Every id is an opaque token of the current listing
  (`e<listing>-<n>`, `c<listing>-<n>`, `p-<kind>`): the page never sends a
  path, and an id of an older listing, or one not in the node, is refused.
  Keyboard: one tab stop; Up/Down/Home/End/PageUp/PageDown move, Enter or
  Space opens, Backspace or Alt+Up goes up.

Escape hatch
- `custom` : `html` (a full document as a string, at most 200 kB), `height?`.
  Rendered in `<iframe sandbox="allow-scripts" srcdoc=…>` with a CSP that
  forbids every network access. Inside, a `stage` object gives:
  `stage.onAudio(cb)` (frames of the `audio` messages), `stage.onPresence(cb)`,
  `stage.emit(name, value)` (becomes a `custom` message), `stage.theme` (the
  page's colours). Nothing else crosses the frame.

## The presence as a control

The brain in use is part of the figure (changes 48 and 53): its icon is
drawn by the presence's own canvas in the form's colour, at the centre of
the ring (cut out of the orb's disc; above the bars and the wave). Under
the figure, one line of muted text gives the user's choice: the model and
its effort level, never the provider's name, which the mark says (change
61). The provider, the model and the effort are part of the control's
accessible name and the second line of its tooltip, after the press action.
No box, surface or border. It does not intercept gestures or change the
control's action. The small corner form and the compact look do not draw
the line; the accessible identity is non-live, so animation frames do not
announce it.

As in the app's Conversation tab, a press on the voice animation is the one
manual control. The rule is the host's alone (`src-tauri/src/press.rs`),
used by the app's click (`press_assistant_presence`) and by the stage
(`host-presence`), in priority order:

| state of the host | presence shown | press does | label (fr / en) |
|---|---|---|---|
| an answer in progress: any phase but idle (recording a voice turn, transcribing, thinking, a tool (a `ui_ask` waiting included), speaking (a workflow's spoken prompt included), loading the model), except a hands-free turn still gathering what the user says | `hearing`, `transcribing`, `thinking`, `tool`, `waiting`, `speaking`, `loading` | **stop**: cancel the turn (its token: the model request or the CLI process group), drop the queued sentences, stop the sound playing; a pending `ui_ask` is dropped. With interruption `speakers` or `headphones` the user may be heard over an answer: stop still comes first | Arrêter la réponse / Stop the answer |
| blocked | `blocked` | **retry**: clear the block | Réessayer / Try again |
| asleep | `sleeping` | **wake** (with the spoken acknowledgement when on) | Réveiller / Wake up |
| the user is speaking (hands-free `hearing`), or a request is held for more (pieces transcribed or in the grace, cs-agent `continuation.rs`; its turn shows `transcribing`) | `hearing`, `transcribing`, `waiting` | **finish** ("I have finished: answer now"): the utterance in progress ends at once (`VoiceDetector::flush`: no trailing silence, pre-roll kept) and becomes a piece; the request goes as soon as its pieces are transcribed, without the grace nor waiting for more voice (`Requests::send_now`); listening goes on after the answer (not a pause). If nothing usable was heard (voice under the 250 ms minimum, and nothing held), it pauses instead, as below, and the next `presence` shows `paused` | Envoyer maintenant / Send now |
| hands-free on, nobody speaking, nothing held | `waiting`, `loading` (starting), `paused` (a recording has the microphone) | **pause**: hands-free off, remembered as the user's pause (shown `paused`; nothing reopens it by itself) | Mettre l’écoute en pause / Pause listening |
| idle, hands-free off | `idle`, or `paused` after a press | **resume**: hands-free on | Reprendre l’écoute / Resume listening |

- **Workflows and scenes are separate**: a press never cancels a workflow
  nor clears a scene. While a step is shown, a press during its spoken
  prompt only silences it; the step stays and still takes clicks and
  answers. The corner (or the scene's own) presence keeps working.
- **The press carries what the page showed** (`value`); the host acts only
  if it still holds, so a "stop" sent as the answer ends does not pause
  listening. The result comes back as the next `presence` message; a
  `toast` only if the action failed.
- **The page**: the presence (full page, corner or a `presence` node) is
  `role="button"`, focusable, pressed by click, Enter or Space; pointer
  cursor, focus ring, a `title` and a visually hidden label naming what a
  press does now; nothing visible is added to the idle stage. It reacts at
  once (a short pulse and the expected state: `idle` after stop,
  `transcribing` after finish, `paused` after pause, `waiting` after wake
  or resume), then follows the host's
  next `presence` (or goes back after 1.5 s). A double click is one press
  (0.6 s). Only `isTrusted` gestures count; a `custom` frame cannot send it
  (its messages are `custom`, and its keys stay in its document).
- **Escape** anywhere stops a running answer (`press` is `stop`) and does
  nothing else (never pauses listening), unless a focused block handles it
  (a confirm, a dismissible card) or approval cards are open.
- **Trust**: `host-presence` is under the reserved `host-` prefix, so no
  model scene can use it (tested); it reaches only the host's
  `PresenceHost`, never an ask, a workflow or a card.

## Tools given to the assistant

In the shared tool layer (`crates/server/src/tools.rs`, `stage_tools.rs`),
offered to the in-app assistant (local model, API providers, CLI brains
through the private MCP instance), **not** to external MCP agents (they are
neither listed nor dispatched there; tested).

- `ui_show {scene, title?}` : show or replace the scene. Returns `{rev}` or
  the list of what is wrong.
- `ui_ask {scene, title?, timeout_secs?}` : show the scene and wait (default
  120 s, at most 600). Resolves with `{answer: "event", event: {id, name,
  value}}` (the first event on an actionable node that is not host-bound),
  `{answer: "spoken", spoken}` (what the user said instead: while an ask is
  pending, the next hands-free utterance is its answer, not a new turn; a
  stop command dismisses it; sleep and wake keep their meaning),
  `{answer: "take", take}` (a recorder of the scene finished),
  `{answer: "custom", custom}`, `{answer: "dismissed"}`,
  `{answer: "timeout"}` or `{answer: "replaced"}`; plus `state` (the
  scene's range values and checkboxes). One ask at a time; a cancelled turn
  drops it.
- `ui_patch {ops}` : update the scene in place; all ops or none.
- `ui_clear {}` : back to the presence alone.
- `ui_custom {html, title?, height?}` : generated code in the sandbox.
- `show_sources {back?}` : the web pages an answer used, as a `list` of
  title and site with an Open button each (see change 23).
- `show_paste_analysis {summary, actions}` : the brain's description of a
  paste and up to four suggested actions, written on the paste's scene
  (change 28); refused when no paste given to the brain is shown.
- `open_page {url | query}` / `close_page {}` : a web page in place of the
  assistant view (in-app only, and only while `assistant.web` is on); see
  "A web page" below. Not stage tools strictly (the page is not drawn by
  the stage), listed here because they change what the Conversation tab
  shows.
  `open_page` returns once the page settled (its facts unchanged for
  0.5 s, 4 s at most) with `state` (`sign_in`, `blocked_by_dialog` with the
  dialog's kind and buttons, or `ready`, decided in code: cs-server
  `page_sense.rs`) and `first_look`, a compact inspection; `control_page`
  adds `find` / `open_item {text}` (a name as heard, ranked in code),
  `type {target, text}`, and gives the settled page after a click. See
  AGENTS.md, "The page's state, names as heard, typing".
- `stage_window {action: open|close}` : show the stage where `stage.surface`
  says (the app's Conversation tab by default, or the browser window), or
  hide it. "Affiche-toi" / "cache-toi" (and "show yourself", "hide") are
  also recognised in code, without a model.
- Workflow tools: `list_workflows`, `workflow_start {name, args?}`,
  `workflow_status`, `workflow_answer {values?, answer?, action?, step_id?,
  workflow_id?}`, `workflow_back {workflow_id}`, `workflow_cancel
  {workflow_id?}` (see "Workflows").
- The block catalogue is given to the model compactly in the system prompt
  (fr/en), with two examples, and the rules: show something only when it
  helps or is asked, prefer blocks to `ui_custom`, start a workflow for what
  one covers, consent is given on screen only.

## Workflows

A workflow is a state machine written in Rust (`crates/server/src/
workflows/`) over the host's traits. The model never decides its steps,
their order or their validity.

- Each step has an id, a title, a prompt **to speak** (fr/en; not shown), a
  trusted scene built by the engine from the catalogue, what it **expects**
  (`choice` with a closed set of option ids, `text`, `form`, `take` from the
  recorder, `range`, `confirm` (user only), or `none` for a working step),
  the validation of the answer, the action (record, import, clean,
  transcribe, clone…) and the next step.
- **Clicks** advance it on the server: the engine validates, acts, shows the
  next step and says its prompt with the assistant's voice (the canned
  phrase path: it takes the turn slot when free, so hands-free does not hear
  it; silent when answers are not read aloud). A workflow can be completed by
  clicks alone.
- **The model** starts it (`workflow_start`, `args` with every value
  already said) and relays what the user **says** with `workflow_answer`:
  `values` (any of the workflow's values, in any order, whatever step is
  shown; no step id needed) and/or `answer` to the step shown (an option id
  for a choice, a label is accepted too; a string for text; an object of
  field values for a form; `{start, end}` for a range; `"record"` to start
  the recorder), or `action`: the id of one of the step's `actions`, pressed
  as the click on it would (see "The step's actions for the model"). It gets
  back the `step` now shown (`{id, title, prompt, expects: {kind, options?,
  fields?, …}, user_only, can_go_back, actions?, actions_more?, result?}`)
  with `values` (known and `missing`), `{done, result}`, or `{invalid,
  step}` with the step shown now; nothing is applied from an invalid call
  (all or nothing). An `answer` with a stale `step_id` is applied as the
  value it is when that step gathers one (`mode`, `details`, `model`), else
  it is `invalid` with the step shown. A refusal of the model's `values`
  (`invalid`) is never given as `say_now`: its reason is written for the
  model (`workflows.toml` `takes_no_values`) and is not said by the app; the
  tool result's summary tells the model never to quote it. `say_now` carries the prompt, which
  the turn says itself (cs-agent: right after the call, the rest of the
  turn shown, not read, as after `speak`); the model adds nothing.
- **Start is idempotent**: `workflow_start` of the workflow already running
  returns it (`already_running`) with its `args` applied; it never cancels
  and restarts. Only an explicit cancel (the Cancel button, "annule",
  `workflow_cancel`) ends it.
- **Detached**: every start, answer, back, cancel and spoken answer runs on
  a task of its own, so a turn cancelled halfway (the user speaking over it,
  a CLI killed) cannot leave a workflow half-applied: the state, the stage
  and what the user sees stay the same.
- **`user_only` steps** (consent) take no answer from the model, voice, a
  model scene or a `custom` message: only the click on the trusted
  `confirm`, its box ticked.
- **Voice**, while a workflow waits, in code: sleep, wake and stop commands
  keep precedence; then, in order: the whole utterance a cancel or back
  phrase (`workflows/voice.rs`); on a step with a file browser, its names
  (`workflows/browser.rs`); the workflow's values (`workflows/slots.rs`, see
  "Slots"); an unambiguous answer to a closed step (an option's label or
  alias as whole words, one option only, no negation; an ordinal in five
  words or fewer; "vas-y" / "record" starts the recorder). Anything else is
  a normal turn with the step, the values known and missing, and the rule
  "the app speaks; relay values" added to the system prompt.
- **Prompts**: a step's `prompt` asks only for what is missing ("Comment
  voulez-vous enregistrer la voix de « John » ?"). After a click the
  engine says it with the assistant's voice when the turn slot is free; if
  a turn holds it, or the user's speech is on its way, the prompt waits
  and is said when the slot frees, only if the step it asks is still the
  one shown (dropped otherwise, never lost while its step waits).

### Parameters

A workflow declares its parameters (`WorkflowDef::params`, `params.rs`);
the engine fills them before the first step from the start arguments, the
pending request's words (they win over a model's value; parsed per type: "la voix d'Alice", "en
anglais", "avec OmniVoice", "à John", "sur WhatsApp", "dans
Téléchargements") and the context (the picker's selection, then the file
chosen last, only when a file is referred to: "ce fichier", `file:
"last"`, `selection: true`). What is said or clicked during the workflow
(the slots below) wins over all of these. `user_only` parameters are only
ever a trusted click. The model sees the parameters in the workflow list
(`params`: key, type, required, `user_only`); a file path it gives is
dropped. Hand-overs started from the picker come back to the chosen
items when they end, are cancelled, or fail to start (with why).

### Slots

`clone_voice` gathers `mode`, `name`, `language` and `model` (asked only
when more than one installed model speaks the language; the only one is
taken without asking), then runs its mode's steps. The shown step is the
first one missing a value (`mode`, then `details`, then `model`, then the
take); values already known are shown on each step as one muted line
("Compris : Lire le texte proposé · « John » · Français"), and in the
`details` fields. `details` is done when both name and language are known:
a name said alone fills the field and the step waits (its prompt asks the
language; the OS language is preselected and "oui" / "continue" or a click
keep it), so a single spoken name never skips the user's chance to see it.
Before a take, every value may change at any step (a new mode takes its own
take step, a new language drops a model that does not speak it, then that
model is asked); with a take, only the name changes (the rest: "go back");
from the consent on, nothing does. Values are applied whole or not at all.

Read in code (`slots.rs`), every word of the utterance must be explained
or it goes to the model: a mode's words ("en lisant le texte", "depuis une
vidéo"), a language (fr/en names: "en français", "in English",
"allemand"…), a model's name, fillers ("euh", "je voudrais", "la voix",
"non"), a name after a marker ("elle s'appelle Marie", "call it Bob", "la
voix de Paul"), or a bare name of one to three words where it cannot be
anything else: while the name is asked, or right before a language
("John en français"). A phrase after a negation ("pas en anglais") and
two readings of one value ("en français ou en anglais") go to the model; a
common word is never a name.

With a ready-made voice (mode `designed`, said now or before: "une voix
toute prête", "les voix par défaut", "a ready-made voice"), a description
of a voice is a value too (`voice`: "une voix de femme", "l'homme âgé", "a
deep male voice", "voix aiguë"); one that fits one card names it (`card`),
several narrow the gallery. On the `gallery` and `audition` steps an
ordinal, alone or with "écoute" ("la deuxième", "écoute la troisième"),
names that card of the gallery. So "une voix de femme toute prête,
appelle-la Clara" gives the mode, narrows the gallery to the women and
names the voice in one utterance.

### The file browser

For “show me Documents”, call `workflow_start` with `name: "browse_directory"`
and `args: {"folder": "documents"}`. Omit `folder` for Home, or pass an
absolute path. The trusted stage shows folders and all visible file types
by default. Only folders open: no media probing, file import or file changes.
The tool returns the workflow status, not the directory listing.

The `file` step of `clone_voice` shows a `files` node over the user's
folders, a "Parcourir avec le Finder" button (the system dialog, through
the host) and the path field.

- **The host lists** (`WorkflowHost::list_dir`, `places`, `start_dir`,
  `remember_dir`; the default reads the disk with std, cs-server keeps no
  Tauri). It starts in the last folder a file was picked in (setting
  `lastBrowseDir`, internal), else Downloads, else Home. Hidden entries (a
  leading dot, the macOS hidden flag), the root's system folders and
  `~/Library` are not listed; links are followed (shown as what they point
  to, opening one goes to its target; broken ones are not listed). By
  default only folders and the decoder's types are listed; "show all" adds
  the rest greyed and not selectable. Durations are probed in the
  background (headers only, 40 files of the page at most, 2 s each) and
  patched in.
- **Opaque ids**: the page sends only ids of the current listing; a forged,
  stale or disabled id is refused by the stage (`check_event`) and again by
  the browser. A model cannot show a `files` node, and a click can reach
  only what was listed.
- **Unreadable folders** (macOS asks the user the first time the app reads
  Desktop, Documents or Downloads; a refusal, or a folder without
  permission) show a plain explanation instead of entries.
- **Voice, in code, against what is on screen**: "ouvre Téléchargements",
  "remonte", "le dossier Musique", "le fichier interview", "le troisième",
  "le plus récent", "affiche tout", "par date", accent- and case-insensitive,
  a word may be a prefix or one or two letters off. Several candidates are
  highlighted and asked about ("J'en vois 2 : … ou … Lequel ?"); an ordinal
  then picks among them. Picking a file continues the step (probe, then the
  3 to 20 s range).
- **Privacy**: file and folder names are never given to the model (not in
  the step it sees, not in its context). An utterance code cannot match
  goes to the model as the user's words only, and the model is told to say
  it did not understand and to say a name as shown or click it.
- One workflow at a time; cancellable at every step (it removes the
  reference it made); cancelled after 15 minutes without an answer.
- **Modes** (props `pick`, `multiple`): one block for every use.
  `audio` (one file the decoder reads: `clone_voice`, the voice message,
  the workbench), `files`, `folders` (the folder explorer,
  `browse_directory`: files greyed, nothing chosen), `any` (files and
  folders: the picker, `open_files`); `multiple` adds a checkbox column
  and the tray.
- **Toolbar**: back, forward and up as icon buttons (accessible names
  and tooltips from the page's language files, disabled when they lead
  nowhere: `canBack`, `canForward`, `canUp`), the folder as crumbs (the
  user's own screen: the path may be shown, it never goes to the model),
  the sort, and "open in the Finder"/Explorer as an icon when the host
  gives its label (`nativeLabel`). Keyboard: Alt/Cmd+Left and +Right,
  Cmd/Alt+Up or Backspace for the parent. The host keeps the history: a
  move (a folder opened, a place, a crumb, up) pushes the folder left and
  clears forward; back and forward move without pushing. A folder left
  keeps its page and its active row (`focus`: the folder it was left by),
  restored on return; the page keeps each folder's scroll by its opaque
  key (`folder`). Said: "précédent", "retour" (where the step has no Back
  of its own), "suivant", "remonte", "dossier parent". At 380 px the
  places become a menu in the toolbar and the columns reduce to the name
  and the size.
- **Several items** (`multiple`): a click selects the row alone in its
  folder (what other folders hold stays), Cmd/Ctrl-click and the checkbox
  toggle, Shift-click adds a range; a double-click or Enter opens a
  folder, or confirms a file alone. The tray under the list
  (`selection`: opaque ids and names) is the truth across folders: each
  item removable, "Tout désélectionner", and the primary "Ouvrir (N)".
  Press values `{action: select, entry, how: one|toggle|range}`,
  `{action: unselect, item}`, `{action: clear|all|confirm|back|forward|native}`,
  checked against the node like the others. Said: "sélectionne le premier
  et le troisième", "sélectionne X aussi", "désélectionne le premier",
  "tout sélectionner", "désélectionne tout", "ouvre-les".

### `open_files` (the file picker)

"Je veux ouvrir un fichier", "ouvre un fichier", "choisis des fichiers",
"montre mes fichiers", "affiche-moi un explorateur de fichiers", "open a
file" are matched in code (`open_files::is_open_phrase`: a phrase of
`open_files.open`, or a short request with a verb that opens, shows or
chooses and a file word, no folder word, no negation, nothing else asked);
"ouvre un fichier dans Téléchargements" opens there. "Ouvre un dossier",
"explorateur de dossiers" open the folder explorer (`browse_directory`).
The model may start it too (`pick`, `multiple`, `folder`: a known place
only).

| step | expects | then |
|---|---|---|
| `of-pick` | the picker (`any`, several); choice `close` | `of-picked` once confirmed |
| `of-picked` | the chosen items and the actions their kinds allow; said "envoie-le à John sur WhatsApp" | a hand-over, `of-to`, `of-pick`, done |
| `of-to` | text (dictated): who to send it to | `send_voice_message` |

The chosen items: one row each, the icon of its kind (`text` with
`icon`), then what fits: a player for a sound (the file registered as a
source, played whole, two minutes at most), a thumbnail for an image
(through the paste store: its type, size and side checks), the first 8
lines of a text (4 KB read, clamped), a folder's count; nothing is read
from a file before it is chosen. The question is said once ("Que
voulez-vous faire avec ce fichier ?", "…ces N éléments ?"). Actions: one
sound: Écouter, Envoyer comme message vocal…, Cloner cette voix,
Modifier, Transcrire; several sounds: Envoyer (three at most, else shown
disabled with why); one folder: Voir le contenu (the picker there);
always Changer la sélection, Fermer. Écouter and Transcrire need no other
screen: they act in place (the item's player plays; the transcript,
`text#of-transcript-N` and `text#of-transcript-by-N`, comes under the
item, by the active speech-to-text model in the default language, through
the editor's working copy removed at once). The others hand over
(`private.start`: the engine starts the next workflow once this one let
the stage go) with `selection: true`: `send_voice_message` with no file
step and, when said, no recipient step; `clone_voice` at its range;
`audio_workbench` opened on the file. One back from any of them (◀,
Cmd+←, the step's Back, "retour") shows the chosen items again: a
workflow opened past its first steps never goes back to a step the user
did not see (AGENTS.md "Session navigation history"). The selection is recorded for the session
(`Stage::selection`); later "envoie ce fichier à John", "clone cette
voix", "transcris-le" take it (matched in code when no workflow runs,
`open_files::selection_request`), "oublie la sélection" forgets it. The
model sees counts by kind only.

### `clone_voice`

The New voice flow of the app, same choices, rules and wording:

| step | expects | then |
|---|---|---|
| `source` | choice: `site`, `file`, `video` (change 34): « « foobar », c’est un site web ? », shown first when the value `source` names something code cannot place | `source-address`, or the first value still missing with that mode |
| `source-address` | text: the site's address (a bare domain is enough) | done: the app opens the site in place of the assistant view; the model finds the voice note there |
| `mode` | choice: `script`, `free`, `video`, `file` (a file already on this computer), `designed` (disabled without OmniVoice) | the first value still missing |
| `details` | form: `name`, `language` | the first value still missing |
| `model` | choice among the voice models (not installed, or not speaking the language: disabled); skipped when one only fits. With two usable or more the choice is `multi` (boxes, the one in use ticked) with a `act-models-go` button ("Make N voices"): a tick is `select` with the ids ticked, the button goes on; a pick by voice, ordinal or the model still takes one model and goes on | `record`, `video` or `file` |
| `mic` | choice among the microphones (the one in use marked, "Keep …" last; a name said is matched in code, "oui" keeps it); skipped with one input, or filled up front by the value `mic`. The choice becomes the app's input (the Audio settings path) and the presence reacts to it | `record` |
| `record` | take (recorder, 30 s at most; the script shown in script mode); `autoStop` `script` or `free`: it ends by itself (change 26) | `review` |
| `video` | form: `url`, `start`, `end` (3 to 20 s) | `review` |
| `file` | `files` browser, Finder button, form: `path` | `range` |
| `range` | range over the file (3 to 20 s; playable on the host) | `review` |
| `review` | choice: `continue`, `again` (a player of the reference) | `cleaning`, `transcribing` or `consent` |
| `cleaning` | none (when a cleaner is installed and the setting is on) | `version` |
| `version` | choice: `cleaned`, `original` (a player for each) | `transcribing` or `consent` |
| `transcribing` | none | `transcript` |
| `transcript` | text (models that need it, not in script mode) | `consent` |
| `consent` | confirm, **user only**, with the mode's consent wording; its summary lists every model ticked (one click covers them); a trusted switch `act-keep-original` (toggle input, on by default, never remembered: `change` true/false) says whether the recording stays with the voices | `cloning` |
| `cloning` | none: one voice per model ticked, one after the other; the first from the take, the others from the recording it kept (`VoiceOrder.from_voice`), so they share its group; switch off: each voice's recording deleted once all are made (`WorkflowHost::forget_original`) | `result` |
| `result` | choice: `listen`, `finish`; one line per voice made with its clone time (`made-N`), a `notice` per model that failed with why; a single voice shows its time alone. `result.voices`: `{voice_id, name, model, clone_secs}` or `{model, error}` | done |

Values: `from_voice` (one of the user's voices whose kept recording is the
reference: no take, no review; the transcript kept with it is checked) and
`models` (`voice-models`: several cloning models, or "all of them" said; the
voice's own model is left out with `from_voice`). `keep_original` is a
`user_only` flag: never from the model, the interpreter or a word.

The take is trimmed and cut at a pause by the host and refused under 3 s of
speech; a video or file range is kept whole; changing the language after a
scripted take drops it; the script is the transcript's fallback in script
mode. Cancel leaves no reference behind.

A ready-made voice (`designed`, AGENTS.md "Ready-made voices") has its own
steps, and no take and no consent (the voice is synthetic: nobody's voice
is cloned; the host adopts only a sample the engine generated, by id):

| step | expects | then |
|---|---|---|
| `gallery` | choice among the cards (`cs_engine::GALLERY`, narrowed by a description, plus `all`); notes: synthetic, the CC-BY-NC licence, a warning outside French and English | `designing` |
| `designing` | none: the card's sample in the voice language (`WorkflowHost::design_preview`; about 10 s the first time, cached) | `playing` |
| `playing` | none: plays it whole (`HostClip::Designed`), so the next prompt does not cut it | `audition` |
| `audition` | choice: `add`, `replay`, `other` (a `player` of the sample) | `details` if the name is unknown, else `cloning` |
| `details` | form: `name` (prefilled with the card's label), `language` (a new one is heard first: back to `designing`) | `cloning` |
| `cloning` | none (`WorkflowHost::adopt_designed`) | `result` |

Its values: `card` (an id: `woman-young`…) and `voice` (a description),
besides `name` and `language`; a file, a link or another model than
OmniVoice is refused. `workflow_start` with `{"card": "man-young", "name":
"Léo"}` goes straight to the audition.

### `owner_voice`

The owner's part of the first run (`init: true`, started by the app once
the brain is chosen, and by "Rejouer l'initialisation"), and the
recording of their voice print at any time (Assistant settings → My voice
→ Record my voice, or the assistant's `workflow_start`). Values: `name`.

| step | answer | next |
|---|---|---|
| `owner-name` | a `form` (field `text`), typed or said ("je m'appelle John", "John"; matched in code). A name said, or relayed by the model, stays on this page: the field is patched, its help asks "John, c'est bien ça ?" (said once per name), the submit becomes Oui, and `name-actions` offers `act-correct` ("Non, le corriger": the field is focused through the form's `focus`, the next name said or typed replaces it) and `act-skip` ("Annuler"; before a name, "Plus tard"). Typed + Enter, Oui or "oui" / "c'est ça" keep the name; "non", "non, c'est Marie", "corrige" correct it on the page; "annule", "passe", "plus tard" skip it (no name, the flow goes on; the generic Cancel is not shown and a spoken cancel means this skip). A replay with a known name shows it prefilled with the three actions | `owner-voice-choice` (first run, when ready-made voices are offered) or `owner-intro` |
| `owner-voice-choice` | every ready-made voice: the user's language first (English when it has none: `no-voice-for-language`), the other languages as folded groups (`act-group-<lang>`, "Anglais · 28 voix", one open at a time); per voice a row `voice-<i>` with Listen (`act-listen-<i>`, generated on demand) and "Choisir cette voix" (`act-pick-<i>`); the answer's one option "Continuer avec …" (`v<i>`) takes the preselected voice (the user's language's). Spoken: "écoute la deuxième", "écoute la suivante", "écoute l'autre", "la voix d'homme / de femme", "la deuxième", "celle-là" (the one heard last), "montre les voix anglaises" | `owner-assistant-print`, then `owner-intro` |
| `owner-intro` | start / later ("Plus tard": done, filter off, offered once later by the assistant). Says what is kept, where, that nothing is sent, how to delete it, and that it is a filter, not a lock | `owner-mic` (several microphones) or `owner-phrase` |
| `owner-assistant-print` | none (first run only, once, right after the voice choice): the assistant's own voice print is made ("Je mémorise ma propre voix pour ne pas me confondre avec vous"); skipped silently without the speaker model, made later by itself | `owner-intro` |
| `owner-mic` | a microphone, or keep | `owner-phrase` |
| `owner-phrase` ×6 | take (`autoStop: phrase`); checked (enough speech, level, clipping, noise floor) or refused with why; `act-redo` / "refais" goes back one sentence | the next sentence, then `owner-install` (a model to download) / `owner-compute` |
| `owner-install-offer` | install / later: the speaker model is missing; its name, size (30 MB) and licence shown; "later" keeps the phrases (the print is computed once the model is installed) | `owner-install` (a `progress` with `install`: it follows the shared install slot, phase and bytes, cancellable) or `owner-compute` |
| `owner-result` | test (when a model made the print) / redo / done; `weak-phrases` notice when some phrases sound unlike the others | `owner-test` / `owner-phrase` / end |
| `owner-test` | take (`autoStop: free`) | `owner-result`, with `test-result`: a `progress` bar (the score, the threshold about the middle) and "Recognised" / "Not recognised"; no number |

The ready-made voices come from the app's first-voice policy as a generic
listing (label, language, gender, credit line); the step knows no model.
Without a speaker model the phrases are kept and the result says the
filter turns on once the model is installed. `forget_owner_voice`: one
trusted `confirm` (box: "the assistant will listen to every voice
again"); only a click deletes the print.

### Spoken actions (every workflow)

Any action a step shows can be said: its label or a spoken form of it, the whole utterance, matched in
code before anything else (`workflows/voice.rs`, `match_action`): French infinitive labels as
imperatives ("Annuler": annule, annulez, annulé, on annule, j'annule, annule tout, annule ça;
"Retour": reviens, retourne, en arrière; "Continuer": continue, continuez, on continue; "Écouter":
écoute, écoutez, fais(-moi) écouter), English labels with "go back", "cancel it", "go on"; one
letter of tolerance on a single word of five letters or more; never with a negation; nothing when
two actions read alike. A cancel is lenient for the owner's voice gate and answered "Annulé.".

A text step's Continue is one of those actions once its field holds text (it submits that text).

*Dictation fields* (`Step::dictation`, `workflows/dictation.rs`; today `send_voice_message`'s
message text): an utterance that is not a visible action is written into the step's text field in
code, with no model turn, and the step is not submitted: the user reads it, then says or clicks
Continue. A further utterance is appended; "efface", "efface tout", "recommence" (`lex::dictation::clear`)
empty the field; "remplace par …" (`pat::dictation::replace`) replaces it; twelve languages. Such a
step counts as expecting speech for the owner's voice gate (the lenient rule: it only fills a field;
nothing leaves before the trusted confirm). Pieces said in several breaths still join under the
request hold (0.6 s) before they are written, so a sentence said in two breaths lands whole.

### The step's actions for the model (every workflow)

When code cannot read an utterance itself, the model is given what the step shows the user can
press (`workflows/actions.rs`, in the step's JSON and so in the workflow context of the prompt):
`actions: [{id, kind, label?, item?}]`, at most 40 (`actions_more` counts the rest; a list that
takes a query is narrowed with it), in the order shown: its `act-*` buttons (`kind: button`, id
without the prefix), each list item's actions (`kind: item`, id `<action>-<item>` as the click
reports it, `item` the item's title), the form's `submit`, a text step's `continue`, `back` and
`cancel`. A choice's options stay in `expects.options`. `workflow_answer {action: id}` finds the id
again on the step shown (`actions::press`) and applies the same input as the click, through the
same engine path, one move per request as any answer; an unknown id is `invalid` with the ids.
*Never on a `user_only` step*: there the list is only `{id: "confirm", kind: "confirm",
user_click_only: true}` and a press is refused. *Labels*: given only from nodes the host marks
`Node::labels_to_model()` (catalogue data: the models list's Install rows); elsewhere an action has
its id and kind only, since a label may be the user's data (a file name, a discussion on a site).
Disabled actions are left out.

### The install in progress (host scene)

Not a workflow: while the shared install slot runs (any kind: voice model, its languages, speech to
text, language model, CAM++, Sortformer, separator, cleaner) and a page is connected, the host shows
a trusted scene `host-install` in place of the idle view: a heading ("Installation de Pocket TTS"),
the `progress` block `host-install-progress` (phase, bytes and percentage while bytes are counted,
the current file; prop `install` = the model, so the page does not repeat it in its strip), and
`host-install-cancel`. Progress updates patch it. Then the outcome: installed (heading only; the
completion is said once and the scene gives way to the follow-up step or, after 8 s, the idle
view), failed (the reason in the block, in the user's language for the failures the engine types,
`host-install-retry`; `shown_install` keeps naming the model while this scene shows the failure, so
the window's banner does not repeat it), cancelled (removed). Priority:
it never replaces a workflow step, an approval card, a model scene or another trusted scene; the
page's compact install strip shows the install then (inside the app's window too). `shown_install`
names the install while a page is connected, so the window's banner steps aside on the Conversation
tab and takes it back elsewhere. Fixture: `server/install.json`.

*One display per install, the strip in the flow* (2026-11-30: the clone flow's `model-install` step
showed "Installation…" with an indeterminate bar while the strip, floating over the step's title,
showed 20 % and the file). The host knows which install a step shows (`Step::install`, sent as the
block's `install` prop, and `Stage::set_install_shown`): every progress step that waits on the shared
slot declares it (`owner-install`, `iso-installing`, `clone_voice`'s `model-install`), so its block
follows the slot (phase, percentage while bytes are counted, bytes, the current file; indeterminate
only when nothing is counted) and the page hides its strip for that install. The strip remains for an
install the scene does not show (another step, an approval card, a model's scene); it is in the
page's flow above the scene, which it pushes down (never over the scene, clear of the back/forward
pair and the corner presence), and in the compact tile a 3 px bar along its bottom edge. The slot's
progress reaches the page at most four times a second (`INSTALL_UPDATE_EVERY`; a new phase, another
model and an outcome at once; a status held back is delivered when its turn comes, even if no
report follows; a page connecting gets the latest status). Fixtures (played in order):
`server/install/step_no_strip.json`, `server/install/choice_with_strip.json`; `npm run stage:narrow`
checks the first shows no strip and the second a strip covering nothing, light and dark, also right to
left.

### `choose_voice_for_model`

Started by "use model X" (`use_voice_model`, or "utilise le modèle OmniVoice" matched in code) for
a voice model never used before (a model used before goes back to its last voice at once; one not
installed is offered for install first, and the operation goes on once it is). One step,
`voice-for-model`: the user's voices made with that model, then its ready-made voices of the user's
language (ZONOS3-Mini's default voices, OmniVoice's designed gallery, a manifest model's presets, each
with its licence when the model declares one, "unknown" said as "licence non précisée", and upstream's
default voice marked), each with Listen (`act-listen-<i>`) and "Ajouter X à mes voix" (`act-add-<i>`:
added without becoming the assistant's voice; the step stays); "Voix des autres langues (N)"
(`others`) shows the rest; "Cloner une nouvelle voix avec ce modèle" (`clone`), which starts
`clone_voice` at its first step with the model chosen; "Plus tard" (`later`) ends it. Spoken: "la
deuxième" (counted in the voices shown), "la voix féminine", a voice's name, "écoute la première",
"celle-là", "les autres langues", "plus tard", "annule". A choice adopts the voice if needed, makes it
the assistant's (remembered for that model) and is confirmed with it.

Also started by the app right after a voice model with ready-made voices was installed at the
assistant's request (arg `after_install`, title "Pocket TTS est installé", question "Voici ses voix
pour votre langue…"), even when the language has only one voice.

### `ask_brain`

One question sent once to another AI the user names ("ask ChatGPT to summarise Dune", "demande à
Gemini de …"), without switching the assistant's brain; the answer shown as a chat page. Started in
code from the utterance (`voice_commands::asks_a_brain`, lexicon `ask_brain.toml`: an asking verb then
the AI's name, or the name then the verb in languages that put it last), or by a model's
`workflow_start` (its `brain` must have been said). Parameters: `brain` (`Ty::Brain`: a provider id,
read from the words after the verb) and `question` (`Ty::Question`: the words after the name; what the
user said wins over a model's value).

| step | expects | then |
|---|---|---|
| `ab-brain` | choice among the brains, current first; not ready ones disabled with what to do, the vendors' programs (`*-cli`) disabled as "not available for a one-off question" | `ab-question`, or `ab-running` when the question is known |
| `ab-question` | text (dictation) | `ab-running` |
| `ab-running` | progress, cancellable; the question shows in `transcript#ab-thread` | `ab-answer`; a cancel or a failure goes back to the question (kept) with why |
| `ab-answer` | choice: `follow-up`, `close`; `transcript#ab-thread` (`format: markdown`, `name`, `icon`, `model`) | `ab-follow-up`; done |
| `ab-follow-up` | text (dictation), the thread above | `ab-running` |

The request goes through the host's `AskHost` (src-tauri `ask_brain.rs`, `cs_agent::ask`): a provider
built for this request from the settings, a neutral instruction (`model/workflows.toml`
`ask_brain.system`), the thread then the question, no tools, no web, no app context. The thread lives
only while the page is open (6 exchanges, 64 KiB, the oldest leaving first with a notice; an answer
cut at 30 000 bytes); another brain starts a new thread. The app says only "Here is ChatGPT's answer";
the answer is not read aloud and never reaches the assistant's model (the slots and the result carry
the provider and the number of exchanges only).

### `new_project`

Started by "start a new project, I want you to optimise your code" ("démarre un nouveau projet, je
veux que tu …") or "I want to work on Clone Studio" ("je souhaite travailler sur Clone Studio"),
through the interpreter's catalogue (its declaration, `crates/lang/files/model/workflows.toml`), or
by a model. Parameters: `name` (`project`: the words after `lex::projects::WORK_ON`, or before it in
the languages whose verb comes last; `said`), `goal` (`goal`: the words after
`lex::projects::NEW_PROJECT`, `GOAL_LEAD` off), both read from the request's utterances first;
`brain` (asked on its step, never a start argument). A `name` that is a project's title (case,
accents and one letter per long word aside) resumes that project: the assistant switches to its
brain (`BrainsHost::switch`, `Direct`), it becomes the current project, done. Otherwise:

| step | expects | then |
|---|---|---|
| `project-goal` | text (dictation): only when neither a goal nor a name was said | `project-brain` |
| `project-brain` | choice: every brain's models, the one in use first (`crate::current` through `BrainsReport::current_first`), "in use" or "ready"; a brain that is not ready disabled with what the user must do; on a project in the app's own code, a brain developer mode does not code with disabled ("only Codex…") | progress |
| `project-repository` | choice: `settings` (opens the Assistant settings), `close`: only when the project is on the app's code and no repository is chosen in developer mode | done |

Spoken on `project-brain`: a brain or model name (`brains::match_target`, the brain chooser's own
matching: "Codex", "GPT 6 Luna"), "le deuxième", a label. The progress switches to the brain (a
refusal comes back on the same step as a notice), creates the project (title from the name, else the
goal's first words), makes it current, and ends saying "Project … created with …" and what to do next:
dictate (developer mode on), choose the repository (the last step), or that only Clone Studio's own
repository can be edited for now. What the user says afterwards is an ordinary request of that brain.
The workflow never selects the repository (a folder dialog, the user's click) and changes no
developer-mode rule.

### `models_list`

"Montre-moi les modèles de reconnaissance vocale", "show me the voice models", "n'affiche que les
LLM", "show only the speech recognition models" (matched in code, `models_list.show`, its "only"
forms included, then a family's words), or the model's `workflow_start models_list {family?,
query?}`. One step, `models-list`: "Installés" (`list#act-installed`, normal density: the one in use
first with its `current` mark; every other installed voice or speech-to-text model has a Use action,
"Utiliser <modèle>", icon `check`, sent as `use-<n>`, `n` its index in that list), then "À installer · N modèles" (`list#act-available`, or one list per group,
`act-available-made-for` / `-general` / `-other`, each under its heading "Spécialisés en français",
"Généralistes et multilingues", "Langue français non prise en charge", when there is more than one
group): name, what a voice model does, licence, download
size, "trop lourd pour cet ordinateur" with the full warning as the item's subtitle; an Install
action, icon `download` ("Installer quand même…" when too large), on voice and speech-to-text
models only, sent as `install-<n>`), a muted line for the families installed elsewhere. Options: "Tout afficher" (`show_all`, while a query narrows the
list) and "Fermer" (`close`). Spoken: "installe Whisper base" (one fit: installed; several: the list
narrows to them), "installe le deuxième", "tout afficher", "ferme". Names as heard
(`intent::model_name_cost`): "installe paraquet ultra", "para kit ultra", "le modèle Parakeet
Ultra", "whisper large v trois turbo": every word said is read in the name or id (a word, two or three
said as one, one said in two), within one letter up to seven letters and two beyond (written or sound
forms; joined words by their written form), numbers exact, the words not said (a quantisation, a size)
not needed; the names fitting as written first, else the closest as heard. The verb (`install_verb`:
"installe", "télécharge", "install", "download") with a name no model has: the list answers "Aucun
modèle de la liste ne porte ce nom." itself; a weak verb ("je veux") then goes on as a request. The
model sees the Install rows in the step's `actions` with their labels and presses one
(`workflow_answer {action: "install-<n>"}`), or relays `values {model: "<as said>"}` (the same
resolution as spoken) or `values {query}` (narrows). Install files the normal request
and ends the workflow: the trusted install card takes the stage. *Use* (a click on `use-<n>`, or
said: "utilise Whisper base", "utilise le modèle xtral", "use the second one", lexicon
`models_list.use`, strong forms `use_verb`; names as heard against the installed rows, ordinals
counting them): a speech-to-text model becomes the active one through the Models screen's path
(`select_stt_model`), the list is shown again with it marked, and "<modèle> est maintenant le modèle
de reconnaissance vocale utilisé." is its notice and its new prompt (said once); a voice model goes
through "use model X" (`use_voice_model`'s branches: the voice last used with it, said with that
voice, the list's notice only; never used: the workflow ends and hands over to
`choose_voice_for_model`). Use of the one in use: "<modèle> est déjà utilisé."; Use with a name only
models to install fit: "<modèle> n'est pas encore installé…" and the list narrowed to it; Install of an
installed model: "<modèle> est déjà installé : appuyez sur Utiliser…" (or "déjà utilisé"). Names
heard clipped count too (`intent::model_name_cost`: a word of at least 4 letters that is a name word
with at most 3 letters and 40 % of it lost at its start or end, "xtral" for "voxtral", at a cost above
any misspelling). *The model's Use*: the step's `actions` list each installed row's `use-<n>` with its
label; the model's press of a speech-to-text Use (`Workflow::model_press`) files the "use it" request
of `request_model_install` (bytes 0, `use_it`) whose trusted card the user confirms, and ends the
list; it never switches the model itself.

*Sections* (change 47). The step's body is one `card` per family, `look: 'hud'`, id
`section-<family>` (`voice`, `speech_to_text`, `language`, `cleaner`, `voice_detector`), its title
"Synthèse vocale", "Reconnaissance vocale", "Intelligence", "Nettoyage audio", "Détection de la voix",
its `icon` `mouth`, `ear`, `brain`, `sparkle`, `wave`, its `meta` a short count ("1 installé · 12 à
installer"; the brain section starts with "3 intelligences"). Each holds what the step used to hold for
its family: "Installés" and its list, then "À installer" and its list or language groups, then the
"installed elsewhere" line for the families the list cannot install. One family asked (or chosen):
only its section, and the nodes inside keep the ids above (`act-installed`, `act-available`…). Every
family: the sections that have a row, in the order above, and every id inside takes the family's key
(`act-installed-voice`, `act-available-speech_to_text-general`, `installed-title-language`…). Item
ids stay the row's index (`use-<n>`, `install-<n>` unchanged); the rows are ordered by section first,
so spoken ordinals count in the order shown. The brain section, before the local models ("Modèles
locaux installés", empty: "Aucun modèle local n’est installé."), lists "Les modèles d’intelligence de
l’assistant" (`list#brains`, `brains-language` when every family is shown): each provider ready
(key or sign-in present) and each vendor program found on this computer, once
(`cs_server::brains::lines`), the one in use first with its `current` mark, each with its
provider's `icon` (`cs_server::brains::icon`, change 53); its meta the model
and a state word ("En cours", "Prêt", "Installé sur cet ordinateur", "Installé ; connexion à
faire"); no action (switching is `choose_brain`'s), and its labels are not given to the model.
Options: one chip per filter not shown, "Tous les modèles" (`family-all`, icon `model`), "Synthèse
vocale" (`family-voice`, `mouth`), "Reconnaissance vocale" (`family-speech_to_text`, `ear`),
"Intelligence" (`family-language`, `brain`), then "Tout afficher" and "Fermer". Said while the list is
open, after Use and Install: a family's words anywhere in the utterance show only its section
("n'affiche que les modèles de reconnaissance vocale", "seulement les LLM", "juste les cerveaux",
"show only the brains"; lexicon `models_list.voice` … `voice_detector`, `language` now with "les
LLM"/"LLMs", and `brain`, read only here so it never opens the list nor the brain chooser), the
longest phrase winning; "tous les modèles" / "all the models" (`show` then `every`, the whole
utterance) shows every family; a family already shown goes on as a request. The model relays a
family as `values {family}`. Fixtures: `server/models_list/models_list.json`,
`models_list_groups.json`, `models_list_too_large.json`, `models_list_installed.json`,
`models_list_sections.json` (every family, with brains), `models_list_voice.json` (one family
chosen).

### `isolate_voices`

"Isole les voix de cette vidéo", "enlève la musique et garde les voix",
then "clone la voix numéro 2" (see AGENTS.md for the pipeline). Values:
`url`, `start`, `end` (seconds or m:ss; default two minutes from the
link's `t`).

| step | answer | next |
|---|---|---|
| `iso-link` | form: `url` (a pasted link fills it), `start`, `end` | `iso-long`, `iso-offer` or `iso-working` |
| `iso-long` | choice: `continue`, `shorten` (over 3 minutes, the estimate shown) | next / `iso-link` |
| `iso-offer` | choice: `install`, `cancel-install` (required) or `install`, `skip` (Sortformer, optional); name, size, licence shown | `iso-installing` (a `progress` with its `fraction`), then the next offer or `iso-working` |
| `iso-working` | none: a `progress` with `fraction` and `cancellable` (its Cancel emits `dismiss` on `answer`; "annule" and `workflow_cancel` stop it too); the label says the stage and the time left | `iso-result`, `iso-none`, or `iso-link` with a notice (cancelled, failed) |
| `iso-result` | choice: `clone-N`, `again`, `done`; `notice#iso-honesty` (automatic, may confuse voices, check the transcript); `player`s `play-original` (`isolation-original`), `play-vocals` (`isolation-vocals`); per voice `card#voice-N` with `text#voice-N-facts`, `player#voice-N-play` (`isolation-voice-N`) and `button#act-edit-N` ("Modifier"); `text#iso-discarded` (`clamp: 1`) for the groups set aside. Spoken, in code: "écoute la voix 1" plays it, "clone la voix numéro 2", "la deuxième" pick it; edits of a voice's cloning reference (change 33, below) | done; `clone_voice` takes over (below; refused under 3 s) |
| `iso-none` | choice: `again`, `done` | `iso-link` / done |

Picking voice N ends the workflow with `handover: {isolation, voice}`; the
app then starts `clone_voice` with the values `isolation` and
`isolated_voice`: the reference is that voice's (kind video), the take,
review and cleaning steps are skipped, and the `consent` step is the
video excerpt's, user only, as always.

New `player` clips (change 30): `isolation-original`, `isolation-vocals`,
`isolation-voice-N` (N from 1 to 99), played by the host from the
isolation shown last.

**Editing a voice** (change 33). An edit targets the voice's *cloning
reference* (what is cloned, 10 to 20 s), not its listening excerpt. Said,
read in code (`workflows/edit_words.rs`, fr/en, exact numbers: "deux
secondes", "1,5 seconde", "une demi-seconde", "500 ms", "les 3 dernières
secondes"): "enlève les 2 dernières secondes (de la voix 2)", "enlève la
première seconde", "coupe la fin" / "coupe le début" (from the selection's
end or start, else « Combien de secondes ? »), "enlève tout à partir de 8
secondes", "garde de 3 à 9 secondes", "supprime entre 4 et 5 secondes",
"défais" / "annule" (the last edit; a bare "annule" cancels the workflow
only when nothing is edited), "rétablis l'original", "modifie la voix 2",
"écoute" (the voice being edited). The voice is the one named, else the
one opened or last heard, else the only one; otherwise « Quelle voix ? ».
Clicked: "Modifier" opens the voice's editor. Once opened or edited, the
card shows `text#voice-N-ref` (« À cloner : 10,0 s (9,8 s de parole) ·
original : 12,0 s »), its player plays `isolation-reference-N`, the title
says « · modifiée », and, opened: `range#voice-N-range-K` (K moves with
each edit: a selection dragged on an older version is never applied) and
`button`s `act-keep-N`, `act-remove-N`, `act-undo-N`, `act-restore-N`.
Under 3 s: `text#voice-N-short` (« Trop court pour cloner (1,5 s : il en
faut au moins 3). »), still editable and playable; "clone la voix N" then
answers « Cet extrait dure 1,5 s : il en faut au moins 3 pour cloner une
voix. Dites « annule » ou choisissez un passage plus long. » and keeps the
edit. Edited, the step has no Cancel button (Terminer ends it). After an
edit the app says a few words (« C’est fait : 10 secondes. »), shown
nowhere; the edit is kept with the result (Reprendre brings it back).

**Where the voice comes from** (change 34; the user's session of
2026-11-26: "je veux cloner depuis WhatsApp" became the file step and a
name the user never said). The value `source` is the user's own word for
it, placed in code (`clone_voice::classify_source`): the microphone or
"ma voix" (the mode is asked), a file (a path, a media extension, "un
fichier"), YouTube or a video, a ready-made voice, or a website (an
address, "site", or a messaging service known by name: WhatsApp,
Telegram, Messenger…). A website without a downloaded note refuses the
start with what to do (open the site, find and download the note with
`control_page`, then `download: "last"`); so does `mode: "page"`; a word
code cannot place starts the workflow on `source`. Every `name` or `model`
the model gives `clone_voice` (args or values) must be in what the user
said in a recent request (accent and case aside, `said_by_user`), else it
is dropped, the step asks, and the result says `dropped`.

### `send_voice_message`

A file to send (the picker's selection, `file: "last"`): the site as said,
else the messaging page open now, else the step `vm-site` asks it
(the shipped messaging sites, the one used last first and marked; since
2026-11-29 only the site a voice message was sent on ships, so with no
user descriptor it is never asked, and a service named that no
descriptor describes is refused in the user's language, never replaced). The
site opens in the `vm-page` step (cancellable, 20 s at most), never while
the workflow starts.


"Envoie-lui un message vocal avec sa voix : j'arrive dans dix minutes",
on a messaging site shown in place of the assistant view (change 35;
AGENTS.md, "A voice message sent into a web conversation"). Started by
the model with the ids of the page's record control and of the
conversation's header from its latest inspection; one per request when
the model starts it (the user's own starts and step answers are never
rationed); like
every step, its steps bring the stage in front of the page, and its
sending step (a progress step) gives the page back while it records.

| step | expects | then |
|---|---|---|
| `vm-file` | `file: true` only (with `to`, `site`; `file: "last"`: the file chosen last in this session, this step skipped when there is one; « envoie-le à … » in the audio editor starts it so with the file open there): an audio file of the user's disk, picked in the host's `files` browser (opaque ids) or typed as an absolute path; decoded whole (3 minutes at most), mono, as it is | `vm-page` (the site opened, the discussion found), then `vm-confirm` with `text#vm-facts` (the file's name) and `notice#vm-generated` saying the file goes as it is |
| `vm-form` | choice, the forms the site's descriptor gives for audio (`voice_message`, `document`), when the content is an audio file, the site takes both and none was said (« comme document », « as a voice message », read in code; the picker's buttons state it); any other file goes as a document, as it is (never decoded, 64 MB at most), with no question and no player | `vm-page` |
| `vm-record` | take (recorder, `autoStop` `message`, 300 s at most), started when the step is shown (never before), prompt shown not said: the user's own voice, kept whole into its own slot (never the reference's trim or cut), saved under `cache/voice-message/`, deleted with the message; with no page, after `vm-page` and `vm-who` | `vm-confirm` (`text#vm-facts` « Votre propre voix, telle qu’enregistrée », `notice#vm-generated` saying it is their own voice) |
| `vm-voice` | choice among the user's voices (skipped: the voice just cloned in this session, a voice the user named, or the only one) | `vm-text` or `vm-generate` |
| `vm-text` | text: the message (600 characters at most) | `vm-generate` |
| `vm-generate` | none: generated with that voice (90 s at most) | `vm-confirm` |
| `vm-confirm` | confirm (user only, its box ticked): « Envoyer ce message vocal dans la discussion « … » sur … ? », with `text#vm-message`, `text#vm-facts`, `text#vm-chat` (the site's text), `notice#vm-someone` for a voice cloned from a video or a file, `player#vm-play` (clip `voice-message`), `notice#vm-as-file` (as a file it shows as an attachment, not a voice note; WAV when the engine has no Opus encoder). With a recipient said (the picker's send, a generated audio), `button#act-change-site` (« Changer de messagerie », a click: the step is click-only) goes back to `vm-site`; the other site opens on the same person's discussion and the confirm comes back, a send there being no duplicate. Speech made here also shows `button#act-again` (« Recommencer »: the text asked again, the voice and the recipient kept) and `button#act-change-voice` (« Changer de voix »: `vm-voice`, the text kept, the speech made again). Said on the confirm, read in code (`Workflow::spoken_on_confirm`): its buttons by their words, « recommence », « change de voix », « avec la voix de Bob plutôt » (the speech made again with the same text), « envoie-le plutôt à Alice » (that discussion opened, the audio kept), « comme document »; anything else goes on as a request; the consent stays a click. Its buttons state the form: `confirmLabel` « Envoyer comme message vocal », `altLabel` « Envoyer comme fichier audio » (press value `alt`, the same box needed); no record control on the page: the file only, no `altLabel`; after a failed recording: the file first, the notice ending « L’enregistrement n’a pas fonctionné sur ce site. Envoyer le fichier audio à la place ? » | `vm-sending` |
| `vm-sending` | none, cancellable: « Enregistrement… N s / total » | done (« Message vocal envoyé. »), or `vm-confirm` with why |

The `confirm` block's `altLabel` (optional, 80 characters) is a second
button that agrees to another form of the same act: it needs the box like
`confirm` and answers the press value `alt` (refused on a confirm without
`altLabel`; approval cards have none and ignore it).

### `audio_workbench`

"Ouvre l'éditeur audio", "open the audio editor" are matched in code by
the app before any model (`audio_workbench::is_open_phrase`, in-app only;
the phrases about files and file browsers now open the picker,
`open_files`, checked first); the model may also start it, and the
picker hands over to it. `selection: true` opens the file chosen in the
picker at once (`then: transcribe` transcribes it).

| step | answer | next |
|---|---|---|
| `wb-files` | the host's file browser (`files`, as `clone_voice`'s: opaque ids, names matched in code, never sent to the model; audio and video selectable, others greyed); choice: `close` | `wb-editor` once a file is picked (a working scene while it is decoded: its first 15 minutes at most) |
| `wb-editor` | choice: `transcribe`, `clone`, `export`, `other`, `close`; `text#wb-file` (name · length · format), `notice#wb-opened` (only part opened), `text#wb-len` (length, level, « modifié (original : …) »), `text#wb-short` (under 3 s), `player#wb-play` (`edit-<session>-<version>`), `range#wb-range-K`, `button`s `act-keep`, `act-remove`, `act-normalise`, `act-denoise` (a cleaner installed), `act-undo` and `act-restore` (edited); `text#wb-transcript` and `text#wb-transcript-by` (« Transcrit par … (français) »), `text#wb-saved`. Spoken, in code: the edits above, "écoute", "arrête", "transcris (en anglais)", "normalise", "réduis le bruit", "annule" (the last edit), "enregistre sous", "clone cette voix", "isole les voix" (« pas encore » for a file), "un autre fichier", "ferme"; Back returns to the files | `wb-files`; done (`close`); `clone_voice` takes over (`clone`) |

"Clone cette voix": under 3 s, refused with the sentence above; 3 to 20 s,
the edited clip itself becomes the reference (kind file, its source the
file and the span it holds) and `clone_voice` starts with the value
`edited` (the session id): take, review and cleaning skipped, the file
excerpt's consent, user only; over 20 s, a single span of the file
(trims only) starts `clone_voice` at its `range` step on the file, that
span preselected (20 s of it at most); anything else over 20 s is asked to
be shortened. The hand-over travels in the result's `private` part. "Enregistre
sous" opens the system's save dialog (a WAV); the opened file's own path
is refused (« Je ne remplace jamais le fichier d’origine : choisissez un
autre nom. »). The model's context holds only whether a file is open, its
length and whether it was edited.

## Where the code goes

```
crates/server/src/stage/     protocol types, scene validation, session state, WebSocket, static files
crates/server/src/workflows/ workflow engine, voice matching, clone_voice, a fake host
crates/server/src/reference.rs  the reference pipeline's host trait
crates/server/src/stage_tools.rs ui_*, stage_window and the workflow tools
stage/                       the page: TypeScript, no framework needed, built by Vite into stage/dist
  src/protocol.ts            the message and node types (mirror of the Rust ones)
  src/blocks/                one renderer per block
  src/presence/              the presence: the drawing engine and its four styles (engine/, moved
                             from the React app, the stage being their only user), its feed and control
src-tauri/src/stage.rs       starts the stage with the app, implements what the workflows and cards need, the app's
                             origins (framing), the Conversation tab's embed, the surface rule, opens the browser
src/screens/assistant/StagePanel.tsx  the stage in the app's Conversation tab
```

Phase 1 hosts the stage inside the existing Tauri process, which already
owns the engine, the audio and the assistant; its window can stay closed.
Phase 2 extracts the host into a headless program (`clone-studio` without
Tauri: engine + audio + agent + server), and the Tauri shell and the React
screens are retired once every workflow exists on the stage.

## Choosing the assistant’s brain

“Montre les modèles” or “show the models” opens the trusted `choose_brain`
workflow. The list is cards that fold (change 64), one per provider:

- **The provider in use first, unfolded**: its mark, its name, one line
  (how it is reached · the model · its variant · the effort), the "in
  use" mark. Its body: the label "Model", its models as radio rows (the
  one in use chosen and first, "recommended for conversation" as a tag),
  then the controls of the model in use: the choice among its variants
  (`act-variant`, chips) when it has several, its effort (`act-effort`,
  the `steps` input of change 63) when it has several levels.
- **Every other provider folded, one line**: mark, name, how it is
  reached and how many models, its short state with a dot (Ready, Key to
  add, Sign-in needed, Program to install, Engine to install, Model to
  install, Address to give) and a chevron. Two groups: "Ready to use",
  then "To set up", each in the providers' declared order.
- **How each is reached** is declared by the provider (`Access`:
  subscription program, API key, this computer, compatible service), so
  that a vendor's program and the same vendor's API do not look like the
  same thing twice. The providers reached with a key that have none yet
  are **one card, "With an API key"**; unfolded it lists them, each with
  its own state and action. One that has its key is a card of its own.
  The local model's card is named "On this computer".
- **Unfolding** (a press on a header, or the provider's name said alone)
  shows that card's rows and folds the other: one open at a time.
  Choosing a row switches provider and model through the host's one entry
  point (`BrainsHost::switch`) and **the list stays**, drawn again from
  what is then in use (that provider's card first, unfolded, with its
  controls). A provider to set up unfolds to its one action, which the
  host answers with what is to do (the assistant settings open), the
  list staying.
- **Earlier versions** of a provider's models (the provider's own
  declaration, `BrainModel::earlier`) wait behind a "Show older models
  (N)" row; the model in use is always shown. A card holds 24 rows before
  a "Show N more models" row, and 100 at most.
- **A model offered in several variants** (`BrainModel::variants`, folded
  by the provider's own code) is one row; chosen, its variants are the
  chips under the models. A variant's id is a model id of the provider:
  choosing one is a switch to that id.
- A request that names a provider ("show me the models of <provider>",
  the provider read in code from the lexicon of provider names; the
  workflow's declared `provider` parameter) opens the list with that
  provider's card unfolded.
- **Spoken**: an ordinal ("le deuxième") counts the rows the open card
  shows, in their order (the rows behind "show older" are not counted);
  with every card folded it counts the cards and unfolds the one named.
  A provider's name said alone unfolds its card. A model's name ("Opus")
  still switches to it and ends the list, as before.

Every card, in the setup and in the list, carries its provider's icon
(`cs_server::brains::icon`, change 53).
“Passe sur Opus” and “utilise le modèle
local” also work without opening the chooser, including after a quota error.
The host checks the saved settings, announces the destination and switches
before the next request. An unavailable choice opens the assistant settings.

In its setup mode (first run), a vendor's program that is missing, or found
but unusable (too old, or it does not run: never shown as "installed"), leads
to `install-cli`: a trusted `confirm` asking whether Clone Studio should
download and install it, with the method, the official URL and the exact
command. It keeps the box (the rule for every `user_only` step: `change
true`, then `press confirm`): "Oui, installer" runs the guarded install.
Its cancel, "Non, je le ferai moi-même", is a decline (`Expect::Confirm`
`decline`: the press becomes `Input::Action("decline")`, not the end of the
workflow) leading to `install-manual`: every OS's commands from the install
table (this computer's first), each a `text` with `copy`, the sign-in
command, the old copy's removal line when one was found, and the choices
"J'ai fini, vérifier" (discovery, version and sign-in again: says what is
still missing, or goes on to sign-in or the model), "Ouvrir un terminal",
"Ouvrir la page d'installation" and, when the app can, "Laisser Clone Studio
l'installer" (back to the confirm). Back returns to the cards. No branch ends
the workflow without a step saying why and what to do next.

A program that is installed but signed out leads straight to
`sign-in-terminal` when the host can mirror it: the program's own sign-in
screen, run by the host in a pseudo-terminal and shown with its colours
(changes 52 and 54) in a terminal that takes the keyboard (change 56:
what the user types, presses or pastes there goes to the program; the
link the host may open is pressed in place), with "Done, check" (the
step's one answer) and nothing else under the terminal (a note only
when the screen shows a link the host does not open; back is the
stage's arrow or the spoken word), no step offers a choice of ways before it, and no
external terminal is offered there. While it is shown, the host asks the
vendor's status command every few seconds when it has one, and the step
ends as "Done, check" does as soon as the program is signed in. When the
screen
cannot be shown, `sign-in-method` lists the vendor's methods from the
host's table, then "Open a terminal" (the command shown, with Copy) and
"Done, check"; a vendor with one method gets `sign-in` instead ("Sign in
now" when the host runs it, a terminal, "Done, check"), and `sign-in-live`
is the host-run method with its link, one-time code and code field.
Neither `sign-in-terminal` nor `sign-in-live` takes anything from a model,
nor do `sign-in`, `sign-in-method` and `install-manual` (`Step::by_user`),
and in its setup mode the workflow takes no value from a model at all
(`Workflow::model_fills`): the provider whose sign-in starts is the card
the user clicked or the provider they named aloud.

“Quelle est ta latence vocale ?” reads the last measurement before the
assistant speaks its answer. The host times dispatch to the loaded TTS engine
and the first output frame reported by the selected audio device. It reports
synthesis time and the wait for playback separately. The in-app assistant
can also read these session timings through `get_speech_latency`. Replaying
an old clip does not replace its first measurement.


## Inside the app

The Assistant destination's Conversation tab is the stage: the same page,
loaded from the stage server into an `<iframe>` that fills the tab
(`src/screens/assistant/StagePanel.tsx`). One interface for the browser and
the app; the React transcript, the voice view, the style switcher and the
view toggle are gone.

- **Why a frame, not a second webview.** A child webview (Tauri 2's
  multi-webview, behind its `unstable` feature) is a native view laid over
  the window: it would have to follow the tab's size and visibility by
  hand, and it would cover the React dialogs (approvals, confirmations,
  audio settings) that must stay on top. An `<iframe>` is laid out, hidden
  and covered like any element, needs no new Tauri feature, and the page
  in it is the stage's own origin (`http://127.0.0.1:<port>`): it cannot
  reach the app's IPC (that origin is in no capability) nor the React
  page, and the React page cannot script it.
- **The address and the token**: `get_stage_embed` (user side only) gives
  `{state: "ready", url}` with the token in the fragment, `off`, `failed
  {reason}` or `starting`; the URL goes into the frame's `src` and nowhere
  else (not the app's own address, not its storage, not a log; the type is
  not `Debug` on the Rust side). `stage://changed` says the server started,
  stopped or moved; `retry_stage` starts it again. Off or failed, the tab
  explains, with Try again and Open the settings (the Settings tab now
  shows the stage section).
- **Framing rule**: the server's `Framing` names the only pages that may
  frame the stage. The app passes its own origins: `tauri://localhost`
  (macOS, Linux), `http://tauri.localhost` and `https://tauri.localhost`
  (Windows, without and with `useHttpsScheme`), and in a development build
  the dev server's (`build.devUrl`, `http://localhost:1420`). Every response
  then carries `Content-Security-Policy: frame-ancestors tauri://localhost
  http://tauri.localhost https://tauri.localhost[ http://localhost:1420]`
  and no `X-Frame-Options` (its `DENY` would contradict the list, and it has
  no allow-list form); with no origin named (tests, the demo example) it is
  `frame-ancestors 'none'` and `X-Frame-Options: DENY`. Origins are exact
  (`scheme://host[:port]`, no wildcard, no keyword, checked). The
  WebSocket's rule is unchanged: the framed page's own origin is the
  stage's, so its upgrade carries `Origin: http://127.0.0.1:<port>`; the
  app's origin is refused there (tested). Any other Tauri app also lives at
  `tauri://localhost` and could frame the page, but without the token it
  gets nothing from it.
- **The app's CSP** (`tauri.conf.json`): `frame-src http://127.0.0.1:*
  https://www.youtube-nocookie.com https://www.youtube.com; object-src
  'none'`, with `dangerousDisableAssetCspModification` so Tauri adds no
  nonce (a nonce would make it a script policy; this one restricts frames
  only, as before, when there was none). Loopback HTTP from a `tauri://`
  page: WebKit blocks mixed content only under an `https` parent, and
  App Transport Security exempts IP addresses, so neither applies (read in
  the sources and Apple's documentation; not yet seen running).
- **Pages count apart**: the frame says `embedded: true` in its `hello`;
  `Stage::browser_pages()` counts the others, so "affiche-toi" in browser
  mode opens a browser even while the app's frame is connected, and
  "cache-toi" closes our browser process without a `bye hidden` (the frame
  would ignore it anyway).
- **Keyboard**: keys go to the frame's document once it has the focus. A
  click on the Conversation tab, "affiche-toi" and `show_view` focus the
  frame (Escape stops an answer, Space and Enter press the animation); arrow
  keys on the tabs keep the focus on the tabs, Tab moves into the frame.
  The app's own key handlers never see keys typed in the frame.
- **Size**: the frame fills the tab (flex), the tab does not scroll: the
  page scrolls inside itself, so there is never a second scrollbar.
- **Listening**: while the tab is shown with a brain ready, hands-free turns
  itself on, unless the user paused it with a press (`userPaused`) or it
  failed.
- **Approvals shown once**: the React banners and dialogs stay (they answer
  requests from any other screen), but while the stage is on screen its
  trusted cards show the pending requests and the banners leave those out
  (progress and outcomes still show); the dialogs open only from a banner.
- **Presence style**: still the backend setting `presence.style` (Settings
  tab); a change, like a change of the assistant's language, re-sends the
  `presence` message at once.

### A web page

"Ouvre lemonde.fr", "montre-moi la page Wikipédia de Lyon": the assistant's
`open_page` shows a page over the Conversation tab (AGENTS.md, "A web page
in place of the assistant view", for the isolation and the navigation
rules). Here a second webview *is* used, against the rule above, because
most sites refuse to be framed; what that rule feared is handled by hand:
the UI reports the tab's rectangle below the app's bar (`set_page_frame`)
and hides the page (`null`) while the tab is not shown or any dialog is
open. **Side by side** (a window at least 900 px wide, `src/lib/pageLayout.ts`;
the user's decision of 2026-11-27): the page at the start of the tab, the
assistant's panel at the end (380 px by default, 320 to 480, never leaving
the page under 480; a drag on its edge or the arrow keys on it change it,
kept for the window's life; a button collapses it to a 76 px strip with the
voice animation alone). The panel holds the same stage frame, never
reloaded, at its own width: the stage page's narrow rules apply (every
step fixture fits at 380 px: `npm run stage:narrow`, Chrome headless),
its approval cards and steps show there, and a waiting step never hides
the page (`set_page_side`, `stage_first` false): the user and the host act
on the page while the step waits beside it. Only steps that act on the
page keep it beside them (`Step::uses_page`, `Workflow::uses_page`); a
workflow that does not use it takes the whole tab, the user's page hidden
behind (kept) until it ends, a task's page closed (AGENTS.md, "the page's
lifetime"). **Narrower than 900 px** (the
fallback): the stage frame shrinks into the bar's left slot
(`.stage-frame.is-mini`, 104×52) and is told to draw the compact look
(change 25); its approval cards go to the app's banners meanwhile
(`onShown(false)`), and the rule below applies. Closing ("ferme la page", "reviens", the bar's Close,
Escape in the bar, `close_page`) destroys the page's view and the stage
takes the whole tab again. **In the narrow fallback, while something on the stage waits for the
user** (a workflow step that is not a progress step, a `ui_ask`, a pending
approval card: `Stage::needs_user`, sent on change by `watch_attention`),
the stage comes in front of the page: `PageView.stageFirst`, the page's
view hidden, never closed nor reloaded; the strip of tabs above the stage
has the assistant's tab chosen and the page's tab brings the page back
(`show_page_tab`, `set_page_in_front`), and the page's bar then offers
"Revenir à l'étape" while it still waits (`stepWaiting`). A new wait brings
the stage in front again; when nothing waits (the workflow ended or
cancelled, or a step that only works) the page comes back. With
`stage.surface` = `browser` (or on Linux)
`open_page` opens the address in the default browser instead, and "ferme
la page" cannot close that tab (the tool says so).

### `stage.surface`

Where the stage is shown when it is asked for ("affiche-toi" / "show
yourself", `stage_window open`, `show_view voice|transcript`):

- `app` (default): the app's window is un-minimised, shown and focused, on
  Assistant → Conversation (`assistant://show-view`). Only if that window
  cannot be shown, the browser window below.
- `browser`: the browser window below.

"Cache-toi" / `stage_window close`: closes our browser window if one is
open; with `app`, the app's window is also minimised. The assistant may
change the setting (a user asking for the browser), like the style.

## The browser

The host opens the stage itself (with `stage.surface` = `browser`, or when
the app's window cannot be shown): a chromeless window of the installed
Chromium-family browser in app mode (`--app=http://127.0.0.1:<port>/stage/`),
falling back to the default browser. "Affiche-toi" opens or focuses it;
"cache-toi" closes it (our own browser process is ended; a page in the
default browser gets `bye hidden`). The page is driven only through the
WebSocket.

The window has a profile of its own under the app data directory
(`--user-data-dir`), so it is a separate browser process that is the app's
alone: focusing activates that process (macOS: AppKit through `osascript
-l JavaScript`, no Apple event) and sends `focus`; closing sends `bye
{reason: "hidden"}` then ends that process; it is ended at app exit. macOS
looks for Google Chrome, Chromium, Brave, Microsoft Edge, then Arc in
/Applications and ~/Applications; Windows for chrome.exe, msedge.exe,
brave.exe under Program Files and LocalAppData; Linux for google-chrome,
chromium, chromium-browser, brave-browser, microsoft-edge on the PATH
(Windows and Linux untested). Default browser: `open`, `cmd /c start`,
`xdg-open`.
Driving other websites (Playwright) is a separate, later tool.

## Developer driver

Drives a running **debug** build without a microphone, for end-to-end tests
by a developer tool (cs-server `stage::dev`, src-tauri `dev_driver.rs`,
`scripts/stage-driver.mjs`). Compiled out of release builds
(`#[cfg(debug_assertions)]`): there the paths answer 404 and a `dev` hello
is an ordinary page (`release_builds_have_no_developer_driver`, run by
`cargo test --release`).

- `POST /stage/dev/heard` `{text}` (2 000 characters at most): the text is
  delivered as the hands-free listener delivers an utterance, and the
  transcription step returns it as the owner's, admitted by the voice
  filter; from there it is the same chain (`hands_free_turn`: the stage's
  ask → `stage_answer`; the instant core, the interpreter when
  `assistant.interpreter` is on, then today's paths), with the `Fate`
  accounting and its logs. Logged as `dev: heard N chars`, never the text.
  Answers 202 at once with `{queued, seq}`: the utterance's sequence
  number, which every outcome noted while its turn runs carries (`seq`,
  a task-local of that turn), so a tool waits for *that* utterance's own
  outcome, never an earlier one's (2026-11-29: three utterances sent in a
  row joined into one request when the wait returned on a stale outcome).
- `GET /stage/dev/scene` (2026-11-29): the scene and the cards as the page
  draws them, flattened in drawing order: each node's depth, id, type,
  `trusted` and its visible texts (title, label, text, question, value,
  description, detail, hint, note, lines, items, facts, options; 160
  characters each). For the developer only (it holds the page's labels).
- `POST /stage/dev/mic` `{on}` (2026-11-29): the Conversation header's
  Pause assistant (`false`: listening closed, the turn and its sound
  cancelled, the user's pause) / Resume listening (`true`) button, the
  same functions (`assistant::pause_now`, `handsfree::start_listening`);
  answers the hands-free status.
- `GET /stage/dev/state`: `workflow` (`Workflows::dev_view`: workflow, step
  id, kind, the parameter asked, options, `actions` as the model gets
  them, and, for this route only, the step's `title`, `say` and `notice`;
  `{"busy": true}` while a step at work holds the engine), `page` (host and
  state of the page shown), `playback` (its kind, paused), `asleep`,
  `turn_running`, `outcomes` (the last 20: `{at_ms, kind, code}`, kinds
  `utterance` (how `Fate` settled), `ignored` (the reason code),
  `interpreter` (the decision's outcome code, and `detail`: backend, ms,
  decision kind, target, check, dropped keys), `dev`), and `stage` (rev,
  the pending cards with kind, request id and node id `host-card-N`, pages
  counted, whether a `ui_ask` waits). No secret. When the step shows the
  file browser, `workflow.files` (2026-11-29): its listing (each entry's
  opaque id, kind `dir` / `audio` / `file`, size, duration, selected,
  disabled, and **its name, for the developer only**: names never reach a
  model; this route is debug-only and token-guarded), the folder, page,
  places, crumbs and navigation state. The driver acts on it as the page
  does, by pressing `files` with `{action: open | select | up | back |
  forward | confirm | clear | all | place | crumb, entry | place | crumb}`.
- On a step with a confirm, `workflow.confirm` is its node id, and on a
  `user_only` step `workflow.trusted_texts` lists what the user sees of it
  (each trusted node's id, type and texts: the question, the facts lines,
  the notices), so a test checks what is about to be confirmed before it
  presses (2026-11-29).
- `GET /stage/dev/page` (2026-11-29): the page shown in place of the
  assistant view: host, state, and counts only, read by the page's own
  script (rows in view, the largest list's rendered and declared totals,
  whether a discussion is open, audio items); never its text. `{"page":
  null}` when none is shown.
- Guards: the stage's own (127.0.0.1, `Host`, an `Origin` when present must
  be the stage's) and the stage token as `Authorization: Bearer` on every
  request; 404 while the app set no host (the stage off has no server).
- The WebSocket: a driver says `"dev": true` in its `hello`; in a debug
  build it then receives the stream and may send events but **counts as no
  page**: the app's framed page, the browser window logic and
  `display_seen` are as without it.

```sh
S="$HOME/Library/Application Support/com.clonestudio.app.first-run/settings.json"
node scripts/stage-driver.mjs "$S" heard "je veux cloner la voix d'Alice"
node scripts/stage-driver.mjs "$S" wait mode           # a step id, or a number of ms
node scripts/stage-driver.mjs "$S" state
node scripts/stage-driver.mjs "$S" press host-card-1-confirm '"confirm"'
node scripts/stage-driver.mjs "$S" change host-card-1-confirm true
node scripts/stage-driver.mjs "$S" submit <form id> '{"name": "Alice"}'
node scripts/stage-driver.mjs "$S" watch                # one line per message, Ctrl-C to stop
node scripts/stage-driver.mjs "$S" heard --wait "annule" # until ITS outcome (seq) and the turn settle: code, interpreter fields, step
node scripts/stage-driver.mjs "$S" heard --wait --timeout 60 "…" # a longer bound (default 30 s)
node scripts/stage-driver.mjs "$S" scene                # the scene and the cards: ids, types, trusted, texts
node scripts/stage-driver.mjs "$S" pause                # the header's Pause assistant (resume: Resume listening)
node scripts/stage-driver.mjs "$S" files                # the file browser: id, kind, size, name
node scripts/stage-driver.mjs "$S" open e3-4             # open a folder / pick a file by its id
node scripts/stage-driver.mjs "$S" select e3-5 toggle    # select (one, the default; toggle; range)
node scripts/stage-driver.mjs "$S" nav up                # also back, forward, confirm, clear, all
node scripts/stage-driver.mjs "$S" page                 # host, state, counts (never the page's text)
```

The settings file gives the port and the token (never printed). A consent
still needs its box changed then its confirm pressed, exactly as a page
does: the driver is a page, with no other right.

## Order of work

1. Protocol, validation, session, WebSocket, static serving; the page with
   the presence, text, list, choice, button, confirm, form, progress, notice.
2. `ui_show`, `ui_ask`, `ui_clear` wired to the assistant; "affiche-toi".
3. The workflow engine and `clone_voice`, with recorder, player and range.
4. Approval cards (clone, deletion, install requests) on the stage.
5. `custom` sandbox.
6. Remaining workflows (voices, models, settings, generate), then phase 2.

On macOS, the in-app `desktop_list` workflow displays running GUI apps
(`kind: apps`) or their normal windows (`kind: windows`). A click or spoken
choice activates the owning application, not necessarily that particular
window. Window titles depend on macOS privacy settings; a window number is
shown when the title is unavailable. Choosing never launches an exited app.

Native directory opens create a new Finder window. `close_directory` targets
only an assistant-created window from this app session (latest, optionally
filtered by original folder path). A manually closed window is reported as
`already_closed`; repeating the request never falls through to another window.
Finder automation may require permission in System Settings.

## Settings on the stage

The `settings` workflow is a navigable place. Its six choices use the backend
section `group`; `advanced` sections and `advancedKeys` start folded within
each group. A `group` argument opens that destination; `key` reveals and
focuses its control, including Advanced. A `value` is only a draft in the
existing workflow `fill`/slots path. It never writes a setting. The page shows
the understood value with a confirmation button so it can be corrected first.
No new command-pattern dispatcher is involved.

The existing `settings` block gains optional `editable: boolean` and
`focus: string`. It still takes one document section. Only a host-created,
trusted node with `editable: true` accepts `change {key, value}` or
`press {key}`. The server checks the current scene revision, visible key and
writability before creating the dedicated settings input. Model scenes remain
read-only even if they request editable controls. Custom-frame messages never
become these events. A fresh backend document validates the change again.
Changes call `SettingsHost::update` with the user actor, wired to the same
`settings_doc::apply` path as the window. Actions call the existing action
handler. Declared confirmations and actions show a trusted confirmation step;
only its checked click can perform the pending operation. Secret drafts are
not included in review scenes or workflow history.

Labels, help, options, reasons and confirmation details reuse the window's
translation functions and twelve language dictionaries. The stage does not
repeat the red hint to open settings: the user is already there. The window
retains that hint. Volume remains the existing host system-volume control,
not a new persisted settings descriptor.
