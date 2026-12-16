/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://https://lotalogic.com/#contact
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

//! The block catalogue (version 1) and the checks every scene from a model
//! goes through before it is shown: known types and props only, ids
//! well formed and unique, sizes, depth and text lengths bounded, host
//! resources named only from what the host offers. Errors come back as a
//! list a model can act on ("root.children[1] (button \"go\"): unknown prop
//! \"color\"; allowed: label, tone, disabled, reason").
//!
//! Also here: the check of a page event against the node it names
//! ([`check_event`]) and patch application ([`apply_ops`]).

use serde_json::{Map, Value};
use std::collections::HashSet;

use super::protocol::{EventName, Node, Op};

/// Most nodes in a scene.
pub const MAX_NODES: usize = 400;
/// Deepest nesting (the root is depth 1).
pub const MAX_DEPTH: usize = 12;
/// Longest scene, serialised, without a `custom` node's HTML.
pub const MAX_SCENE_BYTES: usize = 128 * 1024;
/// Longest `custom` HTML.
pub const MAX_CUSTOM_BYTES: usize = 200 * 1024;
/// Longest scene title.
pub const MAX_TITLE_CHARS: usize = 120;
/// Longest text of one `transcript` turn.
pub const MAX_TURN_CHARS: usize = 32_000;
/// Most errors reported for one scene.
const MAX_ERRORS: usize = 20;
/// Ids of the host's own nodes (approval cards) start with this; a model's
/// may not, so no model node can be mistaken for one.
pub const HOST_ID_PREFIX: &str = "host-";

/// The presence as a control: a `press` on this id is the stage's click on
/// the voice animation (stop, retry, wake, pause, resume). Reserved by the
/// prefix, so no model node can take it.
pub const PRESENCE_ID: &str = "host-presence";
/// The action a list item with a `url` gets from the page: open the page in
/// the user's browser (the host checks it is a page an answer used).
pub const OPEN_ACTION: &str = "open";
/// The reference clips a `player` may name (`props.clip`): the reference
/// being prepared, its two versions once cleaned, and the sample of the
/// ready-made voice being heard.
pub const PLAYABLE_CLIPS: [&str; 4] = [
    "reference",
    "reference-original",
    "reference-cleaned",
    "designed",
];
/// Whether `clip` names one of the host's own clips by name (the
/// reference, an isolation's, an edit's, the voice message): the one list
/// both the scene check and the stage's player use.
pub fn is_host_clip(clip: &str) -> bool {
    PLAYABLE_CLIPS.contains(&clip)
        || clip == crate::workflows::voice_message::CLIP
        || crate::workflows::generated_audio::id_of_clip(clip).is_some()
        || crate::isolation::IsolationClip::parse(clip).is_some()
        || crate::editing::EditClip::parse(clip).is_some()
}

/// Longest recording a `recorder` may ask for (the New voice cap).
pub const MAX_TAKE_SECS: f64 = 30.0;

/// What a scene may refer to besides itself: the files the host registered
/// (`Stage::register_source`), which a `range` block cuts (`props.source`)
/// and a `player` plays whole (`props.clip` = the source id: a voice note
/// to choose from).
#[derive(Debug, Default, Clone)]
pub struct Bindings {
    pub sources: HashSet<String>,
    /// The pasted images an `image` block may show (`props.paste`).
    pub pastes: HashSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum P {
    /// Plain text up to n characters.
    Str(usize),
    Enum(&'static [&'static str]),
    Bool,
    Num(f64, f64),
    Int(i64, i64),
    /// Any JSON value, serialised up to n bytes.
    Any(usize),
    Items,
    Options,
    /// The sections a `choice` shows its options under.
    Groups,
    Fields,
    /// `{<value>: {options: [ids], value?}}`: what a field offers for each
    /// value of the field it follows.
    Scopes,
    Check,
    Turns,
    /// The rows of a terminal, and how they are drawn: at most this many.
    TerminalLines(usize),
    TerminalStyles(usize),
    TerminalCursor,
    /// At most 8 pieces `{row, col, len}` inside the grid.
    TerminalLink,
    Doc,
    Clip,
    Source,
    /// An id of the host's paste store (an `image` block's picture).
    Paste,
    Html,
}

struct Spec {
    kind: &'static str,
    props: &'static [(&'static str, P, bool)],
    children: bool,
    events: &'static [EventName],
}

const TONES: &[&str] = &["neutral", "info", "warning", "danger"];
const NOTICE_TONES: &[&str] = &["neutral", "info", "success", "warning", "danger"];
const SIZES: &[&str] = &["sm", "md", "lg"];
/// The icons buttons and options may name (the page draws these only).
pub const ICONS: &[&str] = &[
    "chip",
    "endpoint",
    "gemini",
    "antigravity",
    "copilot",
    "opencode",
    "dialogue",
    "claude",
    "chatgpt",
    "grok",
    "book",
    "mic",
    "video",
    "file",
    "voice",
    "wave",
    "model",
    "settings",
    "trash",
    "download",
    "play",
    "stop",
    "check",
    "warning",
    "info",
    "close",
    "globe",
    "pencil",
    "scissors",
    "sparkle",
    "bolt",
    "clock",
    "plus",
    "folder",
    "image",
    "audio",
    "mouth",
    "ear",
    "brain",
    "arrow-up",
    "arrow-down",
    "key",
];

use EventName as E;

const CATALOGUE: &[Spec] = &[
    Spec {
        kind: "stack",
        props: &[
            ("direction", P::Enum(&["column", "row"]), false),
            ("gap", P::Enum(SIZES), false),
            (
                "align",
                P::Enum(&["start", "center", "end", "stretch", "between"]),
                false,
            ),
        ],
        children: true,
        events: &[],
    },
    Spec {
        kind: "card",
        props: &[
            ("title", P::Str(200), false),
            ("tone", P::Enum(TONES), false),
            ("dismissible", P::Bool, false),
            // `hud`: a panel of a list's section (an outline, an icon and
            // a count in its header, an entrance animation).
            ("look", P::Enum(&["plain", "hud"]), false),
            ("icon", P::Enum(ICONS), false),
            // Short text at the end of the header ("3 installed").
            ("meta", P::Str(80), false),
        ],
        children: true,
        events: &[E::Dismiss],
    },
    Spec {
        kind: "heading",
        props: &[("text", P::Str(200), true), ("level", P::Int(1, 3), false)],
        children: false,
        events: &[],
    },
    Spec {
        kind: "text",
        props: &[
            ("text", P::Str(4000), true),
            ("tone", P::Enum(&["normal", "muted"]), false),
            ("size", P::Enum(SIZES), false),
            // A fixed-width font (code, links), and how many lines show
            // before a "Show all" button.
            ("mono", P::Bool, false),
            ("clamp", P::Int(1, 400), false),
            // The page's own "Copy" button for the text (a command).
            ("copy", P::Bool, false),
            // A line icon before the text (a selected item's kind).
            ("icon", P::Enum(ICONS), false),
        ],
        children: false,
        events: &[],
    },
    Spec {
        kind: "divider",
        props: &[],
        children: false,
        events: &[],
    },
    Spec {
        kind: "terminal",
        props: &[
            ("lines", P::TerminalLines(40), true),
            // How the rows are drawn (change 54): data only, never a
            // style text.
            ("styles", P::TerminalStyles(40), false),
            // The rows that scrolled off the top (change 57): the same
            // data as `lines` and `styles`, above them.
            ("history", P::TerminalLines(500), false),
            ("historyStyles", P::TerminalStyles(500), false),
            // The program is starting (change 58): the host's text, shown
            // with a spinner in the window.
            ("busy", P::Str(200), false),
            ("label", P::Str(200), false),
            ("cursor", P::TerminalCursor, false),
            // The terminal takes the keyboard (change 56): the host's
            // own scenes only, see `check_event`.
            ("interactive", P::Bool, false),
            // The cells of the one link the host may open.
            ("link", P::TerminalLink, false),
            ("linkLabel", P::Str(120), false),
            // The window's close control and its label (change 70): an
            // interactive terminal of the host's then sends `{close: true}`.
            ("close", P::Str(80), false),
        ],
        children: false,
        events: &[E::Input],
    },
    Spec {
        kind: "presence",
        props: &[("size", P::Enum(&["sm", "md", "lg", "fill"]), false)],
        children: false,
        events: &[],
    },
    Spec {
        kind: "list",
        props: &[
            ("items", P::Items, true),
            ("select", P::Enum(&["none", "single", "multi"]), false),
            ("empty", P::Str(200), false),
            // One line per item (a long homogeneous list: ready-made voices).
            ("density", P::Enum(&["normal", "compact"]), false),
        ],
        children: false,
        events: &[E::Press, E::Select, E::Change],
    },
    Spec {
        kind: "choice",
        props: &[
            ("question", P::Str(300), false),
            ("options", P::Options, true),
            ("groups", P::Groups, false),
            ("multi", P::Bool, false),
            (
                "layout",
                P::Enum(&["cards", "chips", "list", "accordion"]),
                false,
            ),
            ("value", P::Any(2000), false),
        ],
        // The controls an accordion shows in its open card (change 64).
        children: true,
        events: &[E::Select, E::Press],
    },
    Spec {
        kind: "button",
        props: &[
            ("label", P::Str(80), true),
            ("tone", P::Enum(&["primary", "secondary", "danger"]), false),
            ("disabled", P::Bool, false),
            ("reason", P::Str(200), false),
            ("icon", P::Enum(ICONS), false),
        ],
        children: false,
        events: &[E::Press],
    },
    Spec {
        kind: "confirm",
        props: &[
            ("title", P::Str(200), true),
            ("body", P::Str(2000), false),
            ("confirmLabel", P::Str(80), true),
            ("cancelLabel", P::Str(80), true),
            ("altLabel", P::Str(80), false),
            ("danger", P::Bool, false),
            ("check", P::Check, false),
        ],
        children: false,
        events: &[E::Press, E::Change],
    },
    Spec {
        kind: "input",
        props: INPUT_PROPS,
        children: false,
        events: &[E::Change],
    },
    Spec {
        kind: "form",
        props: &[
            ("fields", P::Fields, true),
            ("submitLabel", P::Str(80), true),
            ("focus", P::Int(0, 1_000_000), false),
        ],
        children: false,
        // `press` `{paste: <field>}`: a field's Paste button whose
        // clipboard the page could not read (the host reads it). `change`
        // `{key, value}`: a text field's value as typed, so that a step
        // continued by voice keeps what was typed (change 68).
        events: &[E::Submit, E::Press, E::Change],
    },
    Spec {
        kind: "progress",
        props: &[
            ("label", P::Str(200), false),
            ("fraction", P::Num(0.0, 1.0), false),
            ("cancellable", P::Bool, false),
            // The label of "Continue in the background"; absent: no button.
            ("background", P::Str(80), false),
            ("detail", P::Str(300), false),
            ("install", P::Str(120), false),
        ],
        children: false,
        // `press` "background": the work goes on without the step.
        events: &[E::Dismiss, E::Press],
    },
    Spec {
        kind: "notice",
        props: &[
            ("tone", P::Enum(NOTICE_TONES), false),
            ("text", P::Str(2000), true),
            ("icon", P::Enum(ICONS), false),
        ],
        children: false,
        events: &[],
    },
    Spec {
        kind: "recorder",
        props: &[
            // A reference take is capped at MAX_TAKE_SECS when it records;
            // a voice message in the user's own voice may last longer.
            (
                "maxSecs",
                P::Num(1.0, crate::reference::MAX_MESSAGE_SECS as f64),
                false,
            ),
            ("state", P::Enum(&["idle", "recording", "done"]), false),
            ("elapsed", P::Num(0.0, 3600.0), false),
            ("label", P::Str(200), false),
            // Host workflows only use it: the take ends by itself.
            (
                "autoStop",
                P::Enum(&["script", "free", "phrase", "message"]),
                false,
            ),
            // With "phrase": how long the phrase takes to read, in seconds.
            ("expectSecs", P::Num(0.5, 60.0), false),
        ],
        children: false,
        events: &[E::Record],
    },
    Spec {
        kind: "player",
        props: &[
            ("clip", P::Clip, true),
            ("label", P::Str(200), false),
            ("durationSecs", P::Num(0.0, 36000.0), false),
            ("state", P::Enum(&["idle", "playing", "paused"]), false),
            // Seconds already played when `state` was sent (the host's
            // clock): the bar starts there.
            ("elapsed", P::Num(0.0, 36000.0), false),
        ],
        children: false,
        events: &[E::Play, E::Seek],
    },
    Spec {
        kind: "range",
        props: &[
            ("durationSecs", P::Num(0.0, 36000.0), true),
            ("start", P::Num(0.0, 36000.0), true),
            ("end", P::Num(0.0, 36000.0), true),
            ("minSecs", P::Num(0.0, 36000.0), false),
            ("maxSecs", P::Num(0.0, 36000.0), false),
            ("source", P::Source, false),
            ("label", P::Str(200), false),
        ],
        children: false,
        events: &[E::Range, E::Play],
    },
    // A picture the host serves: a pasted image, named by its id in the
    // host's paste store (never an address).
    Spec {
        kind: "image",
        props: &[
            ("paste", P::Paste, true),
            ("alt", P::Str(300), true),
            ("width", P::Int(1, 100_000), false),
            ("height", P::Int(1, 100_000), false),
        ],
        children: false,
        events: &[],
    },
    // `format: markdown`: the assistant turns are Markdown the page renders
    // itself as inert text (no HTML, links never navigated, images never
    // loaded); `name`, `icon`, `model`: the chat's header (who answers).
    Spec {
        kind: "transcript",
        props: &[
            ("turns", P::Turns, true),
            ("format", P::Enum(&["plain", "markdown"]), false),
            ("name", P::Str(120), false),
            ("icon", P::Enum(ICONS), false),
            ("model", P::Str(120), false),
        ],
        children: false,
        events: &[],
    },
    Spec {
        kind: "settings",
        props: &[
            ("document", P::Doc, true),
            ("editable", P::Bool, false),
            ("focus", P::Str(200), false),
        ],
        children: false,
        events: &[E::Change, E::Press],
    },
    Spec {
        kind: "custom",
        props: &[("html", P::Html, true), ("height", P::Int(40, 4000), false)],
        children: false,
        events: &[],
    },
    // The file browser: the host's own (a workflow step), never a model's.
    // Every id in it (entries, crumbs, places) is an opaque token of the
    // listing the host made; the page never names a path.
    Spec {
        kind: "files",
        props: &[
            ("crumbs", P::Any(8 * 1024), true),
            ("places", P::Any(8 * 1024), false),
            ("entries", P::Any(96 * 1024), true),
            ("showAll", P::Bool, false),
            ("sort", P::Enum(&["name", "date"]), false),
            ("page", P::Int(0, 100_000), false),
            ("pages", P::Int(1, 100_000), false),
            ("total", P::Int(0, 10_000_000), false),
            ("hidden", P::Int(0, 10_000_000), false),
            ("canUp", P::Bool, false),
            ("canBack", P::Bool, false),
            ("canForward", P::Bool, false),
            (
                "pick",
                P::Enum(&["audio", "files", "folders", "any"]),
                false,
            ),
            ("multiple", P::Bool, false),
            // An opaque key of the folder shown (the page keeps its scroll).
            ("folder", P::Str(40), false),
            // The entry shown active (the folder this one was left by).
            ("focus", P::Str(40), false),
            // The selection's chips (several mode): opaque ids and names.
            ("selection", P::Any(64 * 1024), false),
            // "Open in the Finder": its label, when the host offers it.
            ("nativeLabel", P::Str(80), false),
            ("error", P::Str(500), false),
            ("label", P::Str(200), false),
        ],
        children: false,
        events: &[E::Press],
    },
];

/// Blocks only the host's own code may build (a model's scene is refused).
pub const HOST_ONLY_BLOCKS: [&str; 1] = ["files"];

const INPUT_PROPS: &[(&str, P, bool)] = &[
    (
        "kind",
        P::Enum(&[
            "text", "number", "select", "toggle", "slider", "radio", "steps",
        ]),
        true,
    ),
    ("label", P::Str(200), true),
    ("value", P::Any(4000), false),
    ("placeholder", P::Str(200), false),
    ("options", P::Options, false),
    ("min", P::Num(-1e9, 1e9), false),
    ("max", P::Num(-1e9, 1e9), false),
    ("step", P::Num(0.0, 1e9), false),
    ("help", P::Str(500), false),
    // A field of a form whose options depend on another field's value:
    // that field's id, and for each of its values the options offered.
    ("follows", P::Str(40), false),
    ("by", P::Scopes, false),
    // A Paste button beside a text field (its label): the host's own
    // steps only, so a model's scene never makes the page read the
    // clipboard.
    ("pasteLabel", P::Str(40), false),
];

fn spec(kind: &str) -> Option<&'static Spec> {
    CATALOGUE.iter().find(|s| s.kind == kind)
}

/// The block names, for messages and the prompt.
pub fn block_names() -> Vec<&'static str> {
    CATALOGUE.iter().map(|s| s.kind).collect()
}

/// `[a-z0-9_-]{1,40}`.
/// A node id's part made from an outside id (a catalogue entry, a model,
/// a voice, a file: opaque, any characters): kept as it is when it is
/// already node-id safe and fits `room`, else escaped (`_` and every other
/// byte as `_hh`), else, too long, `h` and a stable hash. Never decoded:
/// a step finds which id a node names by computing this again for each
/// candidate ([`id_part_of`]). The run of 2026-11-27: `act-install-` and
/// a model id with a dot in it was refused.
pub fn id_part(external: &str, room: usize) -> String {
    if !external.is_empty()
        && external.len() <= room
        && valid_id(external)
        && !external.contains('_')
    {
        return external.to_string();
    }
    let mut out = String::new();
    for b in external.bytes() {
        if b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' {
            out.push(b as char);
        } else {
            out.push_str(&format!("_{b:02x}"));
        }
    }
    if !out.is_empty() && out.len() <= room {
        return out;
    }
    // FNV-1a, 64 bits: stable across runs and builds.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in external.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("h{h:016x}")
}

/// Which of `candidates` a node id's part names ([`id_part`]).
pub fn id_part_of<'a>(
    part: &str,
    room: usize,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    candidates.into_iter().find(|c| id_part(c, room) == part)
}

/// An option's id for an outside id: as it is when it is a valid option
/// id, else made safe the same way ([`id_part`]).
pub fn option_key(external: &str) -> String {
    let ok = (1..=80).contains(&external.len())
        && external
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.:/@".contains(&b));
    if ok {
        external.to_string()
    } else {
        format!("k-{}", id_part(external, 60))
    }
}

/// The outside id an [`option_key`] stands for (itself when it was kept;
/// `None` for a hashed one, which only a search among the candidates finds).
pub fn option_unkey(key: &str) -> Option<String> {
    let Some(esc) = key.strip_prefix("k-") else {
        return Some(key.to_string());
    };
    if esc.len() == 17 && esc.starts_with('h') && esc[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let b = esc.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'_' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub fn valid_id(id: &str) -> bool {
    (1..=40).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// One problem in a scene.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneError(pub String);

impl std::fmt::Display for SceneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The errors, one per line, for a tool result.
pub fn describe(errors: &[SceneError]) -> String {
    errors
        .iter()
        .map(|e| format!("- {e}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Where a scene comes from: what it may contain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Allow {
    /// `ui_show`, `ui_ask`, `ui_patch`: every block but `custom`.
    Blocks,
    /// `ui_custom`: the `custom` block too.
    Custom,
    /// A tree the host built (a workflow step): the host-only blocks too
    /// (`files`), never `custom`.
    Host,
}

struct Checker<'a> {
    errors: Vec<SceneError>,
    ids: HashSet<String>,
    nodes: usize,
    allow: Allow,
    bindings: &'a Bindings,
}

impl Checker<'_> {
    fn err(&mut self, msg: String) {
        if self.errors.len() < MAX_ERRORS {
            self.errors.push(SceneError(msg));
        }
    }

    fn node(&mut self, v: &Value, path: &str, depth: usize) -> Option<Node> {
        let Some(obj) = v.as_object() else {
            // What came instead, so the model can see its mistake (Gemma 4
            // sent something else as the root five times in a row).
            let got = match v {
                Value::Null => "null",
                Value::Bool(_) => "a boolean",
                Value::Number(_) => "a number",
                Value::String(_) => "a string",
                Value::Array(_) => "an array",
                Value::Object(_) => "an object",
            };
            self.err(format!(
                "{path}: a node must be an object {{id, type, props?, children?}}, not {got}"
            ));
            return None;
        };
        self.nodes += 1;
        if self.nodes == MAX_NODES + 1 {
            self.err(format!("the scene has more than {MAX_NODES} nodes"));
        }
        if depth > MAX_DEPTH {
            self.err(format!("{path}: nested deeper than {MAX_DEPTH} levels"));
            return None;
        }
        let id = obj.get("id").and_then(Value::as_str).unwrap_or("");
        let kind = obj.get("type").and_then(Value::as_str).unwrap_or("");
        let here = if id.is_empty() {
            format!("{path} ({kind})")
        } else {
            format!("{path} ({kind} {id:?})")
        };
        for k in obj.keys() {
            if !["id", "type", "props", "children"].contains(&k.as_str()) {
                self.err(format!(
                    "{here}: unknown key {k:?}; a node has only id, type, props, children"
                ));
            }
        }
        if !valid_id(id) {
            self.err(format!(
                "{here}: the id must be 1 to 40 characters from a-z, 0-9, '_' and '-'"
            ));
        } else if id.starts_with(HOST_ID_PREFIX) {
            self.err(format!(
                "{here}: ids starting with {HOST_ID_PREFIX:?} are reserved"
            ));
        } else if !self.ids.insert(id.to_string()) {
            self.err(format!("{here}: the id {id:?} is used twice"));
        }
        let Some(spec) = spec(kind) else {
            self.err(format!(
                "{here}: unknown type {kind:?}; the blocks are: {}",
                block_names().join(", ")
            ));
            return None;
        };
        if spec.kind == "custom" && self.allow != Allow::Custom {
            self.err(format!(
                "{here}: generated code goes through ui_custom, not a scene"
            ));
        }
        if HOST_ONLY_BLOCKS.contains(&spec.kind) && self.allow != Allow::Host {
            self.err(format!(
                "{here}: a {} is shown by the app itself, not by a scene",
                spec.kind
            ));
        }
        let props = match obj.get("props") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(m)) => m.clone(),
            Some(_) => {
                self.err(format!("{here}: props must be an object"));
                Map::new()
            }
        };
        self.props(spec, &props, &here);
        let mut children = Vec::new();
        // A choice takes children only as cards that fold: its open card
        // shows them.
        let takes = spec.children
            && (kind != "choice"
                || props.get("layout").and_then(Value::as_str) == Some("accordion"));
        match obj.get("children") {
            None | Some(Value::Null) => {}
            Some(Value::Array(a)) if takes => {
                for (i, c) in a.iter().enumerate() {
                    if let Some(n) = self.node(c, &format!("{path}.children[{i}]"), depth + 1) {
                        children.push(n);
                    }
                }
            }
            Some(Value::Array(a)) if a.is_empty() => {}
            Some(Value::Array(_)) => self.err(format!(
                "{here}: a {kind} has no children (only stack, card and an accordion choice do)"
            )),
            Some(_) => self.err(format!("{here}: children must be an array")),
        }
        Some(Node {
            id: id.to_string(),
            kind: spec.kind.to_string(),
            props,
            children,
            trusted: false,
            model_labels: false,
        })
    }

    fn props(&mut self, spec: &Spec, props: &Map<String, Value>, here: &str) {
        for (k, v) in props {
            match spec.props.iter().find(|(n, _, _)| n == k) {
                None => {
                    let allowed: Vec<&str> = spec.props.iter().map(|(n, _, _)| *n).collect();
                    self.err(format!(
                        "{here}: unknown prop {k:?}; allowed: {}",
                        if allowed.is_empty() {
                            "none".to_string()
                        } else {
                            allowed.join(", ")
                        }
                    ));
                }
                Some((_, p, _)) => {
                    if let Err(e) = self.value(*p, v) {
                        self.err(format!("{here}: {k}: {e}"));
                    }
                }
            }
        }
        for (name, _, required) in spec.props {
            if *required && props.get(*name).is_none_or(Value::is_null) {
                self.err(format!("{here}: the prop {name:?} is required"));
            }
        }
        // Cross-prop rules.
        if props.contains_key("pasteLabel") && self.allow != Allow::Host {
            self.err(format!(
                "{here}: \"pasteLabel\" is shown by the app itself, not by a scene"
            ));
        }
        // A take is a reference's, 30 s at most; only the host's voice
        // message in the user's own voice may last longer.
        if spec.kind == "recorder"
            && props
                .get("maxSecs")
                .and_then(Value::as_f64)
                .is_some_and(|m| m > MAX_TAKE_SECS)
            && !(matches!(self.allow, Allow::Host)
                && props.get("autoStop").and_then(Value::as_str) == Some("message"))
        {
            self.err(format!("{here}: \"maxSecs\" from 1 to {MAX_TAKE_SECS}"));
        }
        if spec.kind == "range" {
            let n = |k: &str| props.get(k).and_then(Value::as_f64);
            if let (Some(s), Some(e), Some(d)) = (n("start"), n("end"), n("durationSecs"))
                && !(s <= e && e <= d)
            {
                self.err(format!("{here}: start <= end <= durationSecs is required"));
            }
        }
        if spec.kind == "input"
            && matches!(
                props.get("kind").and_then(Value::as_str),
                Some("select" | "radio" | "steps")
            )
            && props.get("options").is_none()
        {
            self.err(format!(
                "{here}: a select, radio or steps input needs options"
            ));
        }
        if spec.kind == "input" && props.contains_key("follows") != props.contains_key("by") {
            self.err(format!("{here}: \"follows\" and \"by\" go together"));
        }
    }

    fn value(&mut self, p: P, v: &Value) -> Result<(), String> {
        match p {
            P::Str(n) => text(v, n),
            P::Enum(opts) => match v.as_str() {
                Some(s) if opts.contains(&s) => Ok(()),
                _ => Err(format!("expected one of {}", opts.join(", "))),
            },
            P::Bool => v.is_boolean().then_some(()).ok_or("expected true or false".into()),
            P::Num(lo, hi) => match v.as_f64() {
                Some(x) if x.is_finite() && (lo..=hi).contains(&x) => Ok(()),
                _ => Err(format!("expected a number from {lo} to {hi}")),
            },
            P::Int(lo, hi) => match v.as_i64() {
                Some(x) if (lo..=hi).contains(&x) => Ok(()),
                _ => Err(format!("expected a whole number from {lo} to {hi}")),
            },
            P::Any(n) => {
                if v.to_string().len() > n {
                    Err(format!("too large (at most {n} bytes of JSON)"))
                } else {
                    Ok(())
                }
            }
            P::Items => self.items(v),
            P::TerminalLines(max) => {
                let rows = v.as_array().ok_or("expected an array of strings")?;
                if rows.len() > max {
                    return Err(format!("at most {max} rows"));
                }
                for row in rows {
                    text(row, 160)?;
                }
                Ok(())
            }
            P::TerminalStyles(max) => {
                let rows = v.as_array().ok_or("expected an array of rows")?;
                if rows.len() > max {
                    return Err(format!("at most {max} rows"));
                }
                for (r, row) in rows.iter().enumerate() {
                    let mut chars = 0;
                    objects(row, 160, |run| {
                        fields(
                            run,
                            &[
                                ("len", true),
                                ("fg", false),
                                ("bg", false),
                                ("bold", false),
                                ("dim", false),
                                ("italic", false),
                                ("underline", false),
                                ("inverse", false),
                            ],
                        )?;
                        self.value(P::Int(1, 160), &run["len"])
                            .map_err(|e| format!("len: {e}"))?;
                        chars += run["len"].as_i64().unwrap_or(0);
                        if chars > 160 {
                            return Err("the runs of a row cover at most 160 characters".into());
                        }
                        for k in ["fg", "bg"] {
                            if let Some(c) = run.get(k) {
                                terminal_colour(c).map_err(|e| format!("{k}: {e}"))?;
                            }
                        }
                        ["bold", "dim", "italic", "underline", "inverse"]
                            .iter()
                            .try_for_each(|k| opt_bool(run, k))
                    })
                    .map_err(|e| format!("row {r}: {e}"))?;
                }
                Ok(())
            }
            P::TerminalLink => objects(v, 8, |o| {
                fields(o, &[("row", true), ("col", true), ("len", true)])?;
                self.value(P::Int(0, 39), &o["row"])?;
                self.value(P::Int(0, 159), &o["col"])?;
                self.value(P::Int(1, 160), &o["len"])
            }),
            P::TerminalCursor => {
                let o = v.as_object().ok_or("expected {row, col}")?;
                fields(o, &[("row", true), ("col", true)])?;
                // Blank cells remain addressable after trailing rows are trimmed.
                self.value(P::Int(0, 39), &o["row"])?;
                self.value(P::Int(0, 159), &o["col"])
            }
            P::Options => objects(v, 100, |o| {
                fields(
                    o,
                    &[
                        ("id", true),
                        ("label", true),
                        ("description", false),
                        ("icon", false),
                        ("disabled", false),
                        ("reason", false),
                        ("group", false),
                        ("badge", false),
                        ("current", false),
                        ("extra", false),
                    ],
                )?;
                option_id(o)?;
                // An accordion's option shown once its group's `more` row
                // was pressed.
                opt_bool(o, "extra")?;
                text(&o["label"], 120)?;
                opt_text(o, "description", 500)?;
                // Display only: the section it is shown under (one of the
                // block's `groups`; an unknown one is shown after them), a
                // short mark, and the one in use as a `list` item has it.
                opt_text(o, "group", 40)?;
                opt_text(o, "badge", 40)?;
                match o.get("current") {
                    None | Some(Value::Bool(_)) => {}
                    Some(Value::String(r)) if r == "assistant" || r == "default" => {}
                    Some(_) => {
                        return Err("current: true (in use), \"assistant\" or \"default\"".into());
                    }
                }
                match o.get("icon").map(Value::as_str) {
                    None => {}
                    Some(Some(i)) if ICONS.contains(&i) => {}
                    _ => return Err(format!("icon is one of {}", ICONS.join(", "))),
                }
                opt_text(o, "reason", 200)?;
                opt_bool(o, "disabled")
            })
            .and_then(|_| unique_ids(v)),
            P::Groups => objects(v, 20, |o| {
                fields(
                    o,
                    &[
                        ("id", true),
                        ("title", true),
                        ("icon", false),
                        ("meta", false),
                        ("current", false),
                        ("subtitle", false),
                        ("tone", false),
                        ("open", false),
                        ("section", false),
                        ("more", false),
                        ("actions", false),
                    ],
                )?;
                id_field(o)?;
                text(&o["title"], 120)?;
                // The cards of an accordion (change 64): display only.
                opt_text(o, "subtitle", 200)?;
                opt_text(o, "section", 80)?;
                opt_text(o, "more", 80)?;
                opt_bool(o, "open")?;
                opt_bool(o, "actions")?;
                match o.get("tone").map(Value::as_str) {
                    None | Some(Some("ok" | "warn")) => {}
                    _ => return Err("tone is ok or warn".into()),
                }
                match o.get("icon").map(Value::as_str) {
                    None => {}
                    Some(Some(i)) if ICONS.contains(&i) => {}
                    _ => return Err(format!("icon is one of {}", ICONS.join(", "))),
                }
                opt_text(o, "meta", 200)?;
                opt_bool(o, "current")
            })
            .and_then(|_| unique_ids(v))
            .and_then(|_| {
                let open = v
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|g| g.get("open") == Some(&Value::Bool(true)))
                    .count();
                if open > 1 {
                    return Err("at most one group is open".into());
                }
                Ok(())
            }),
            P::Fields => {
                objects(v, 30, |o| {
                    if !o.contains_key("id") {
                        return Err("every field needs an id".into());
                    }
                    id_field(o)?;
                    let mut rest = o.clone();
                    rest.remove("id");
                    let mut sub = Checker {
                        errors: Vec::new(),
                        ids: HashSet::new(),
                        nodes: 0,
                        allow: self.allow,
                        bindings: self.bindings,
                    };
                    let id = o["id"].as_str().unwrap_or("");
                    sub.props(spec("input").ok_or("no input spec")?, &rest, &format!("field {id:?}"));
                    match sub.errors.first() {
                        Some(e) => Err(e.0.clone()),
                        None => Ok(()),
                    }
                })?;
                unique_ids(v)
            }
            P::Scopes => {
                let by = v
                    .as_object()
                    .ok_or("expected {<value>: {options, value?}}")?;
                if by.len() > 100 {
                    return Err("at most 100 values".into());
                }
                for (when, scope) in by {
                    if when.is_empty() || when.len() > 80 {
                        return Err("a value of 1 to 80 characters".into());
                    }
                    let o = scope.as_object().ok_or("expected {options, value?}")?;
                    fields(o, &[("options", true), ("value", false)])?;
                    let ids = o["options"].as_array().ok_or("options: a list of ids")?;
                    if ids.len() > 50 || ids.iter().any(|i| text(i, 80).is_err()) {
                        return Err("options: at most 50 ids".into());
                    }
                    if let Some(x) = o.get("value")
                        && !ids.contains(x)
                    {
                        return Err("value: one of the options".into());
                    }
                }
                Ok(())
            }
            P::Check => {
                let o = v.as_object().ok_or("expected {label}")?;
                fields(o, &[("label", true)])?;
                text(&o["label"], 500)
            }
            P::Turns => objects(v, 200, |o| {
                fields(o, &[("role", true), ("text", true)])?;
                match o["role"].as_str() {
                    Some("user" | "assistant") => {}
                    _ => return Err("role is user or assistant".into()),
                }
                // An answer of another AI shown whole (`ask_brain`); the
                // scene's own size limit still bounds the conversation.
                text(&o["text"], MAX_TURN_CHARS)
            }),
            P::Doc => {
                if !v.is_object() {
                    return Err("expected a settings document section (an object)".into());
                }
                if v.to_string().len() > 64 * 1024 {
                    return Err("too large".into());
                }
                Ok(())
            }
            P::Clip => match v.as_str() {
                Some(c) if is_host_clip(c) || self.bindings.sources.contains(c) => Ok(()),
                _ => Err(format!(
                    "a player plays one of the host's clips: {}, or a file the host registered (its source_id)",
                    PLAYABLE_CLIPS.join(", ")
                )),
            },
            P::Source => match v.as_str() {
                Some(s) if self.bindings.sources.contains(s) => Ok(()),
                _ => Err(
                    "use the source_id that probe_audio_file returned (it binds the range to that file)"
                        .into(),
                ),
            },
            P::Paste => match v.as_str() {
                // The host's own scenes name the paste they show.
                Some(s) if self.allow == Allow::Host && valid_id(s) => Ok(()),
                Some(s) if self.bindings.pastes.contains(s) => Ok(()),
                _ => Err("an image shows only a pasted image, by the id the app gave it".into()),
            },
            P::Html => match v.as_str() {
                Some(h) if h.len() <= MAX_CUSTOM_BYTES => Ok(()),
                Some(_) => Err(format!("at most {} kB of HTML", MAX_CUSTOM_BYTES / 1024)),
                None => Err("expected a string of HTML".into()),
            },
        }
    }

    fn items(&mut self, v: &Value) -> Result<(), String> {
        objects(v, 200, |o| {
            fields(
                o,
                &[
                    ("id", true),
                    ("title", true),
                    ("icon", false),
                    ("subtitle", false),
                    ("meta", false),
                    ("badge", false),
                    ("select", false),
                    ("actions", false),
                    ("url", false),
                    ("current", false),
                ],
            )?;
            id_field(o)?;
            text(&o["title"], 200)?;
            // The one in use (`crate::current`): the page shows a small
            // localised mark. Cosmetic, so a model's scene may set it too.
            match o.get("current") {
                None | Some(Value::Bool(_)) => {}
                Some(Value::String(r)) if r == "assistant" || r == "default" => {}
                Some(_) => {
                    return Err("current: true (in use), \"assistant\" or \"default\"".into());
                }
            }
            if let Some(u) = o.get("url") {
                // A web page the host may open on a press (only one of the
                // pages the answers used: checked when it is pressed).
                match u.as_str() {
                    Some(u) if crate::web_source::checked_url(u).is_some() => {}
                    _ => return Err("url: an http or https address".into()),
                }
            }
            // A line icon before the title (a brain's provider). Display only.
            match o.get("icon").map(Value::as_str) {
                None => {}
                Some(Some(i)) if ICONS.contains(&i) => {}
                _ => return Err(format!("icon is one of {}", ICONS.join(", "))),
            }
            opt_text(o, "subtitle", 300)?;
            opt_text(o, "meta", 120)?;
            opt_text(o, "badge", 40)?;
            if let Some(sel) = o.get("select") {
                let s = sel
                    .as_object()
                    .ok_or("select: expected {label, value, options}")?;
                fields(s, &[("label", true), ("value", true), ("options", true)])?;
                text(&s["label"], 120).map_err(|e| format!("select.label: {e}"))?;
                text(&s["value"], 80).map_err(|e| format!("select.value: {e}"))?;
                self.value(P::Options, &s["options"])
                    .map_err(|e| format!("select.options: {e}"))?;
                let val = s["value"].as_str().unwrap_or("");
                let has = s["options"].as_array().is_some_and(|a| {
                    a.iter()
                        .any(|x| x.get("id").and_then(Value::as_str) == Some(val))
                });
                if !has {
                    return Err("select.value: one of select.options".into());
                }
            }
            if let Some(a) = o.get("actions") {
                objects(a, 5, |a| {
                    fields(
                        a,
                        &[
                            ("id", true),
                            ("label", true),
                            ("tone", false),
                            ("icon", false),
                        ],
                    )?;
                    id_field(a)?;
                    text(&a["label"], 60)?;
                    // An icon-only button; the label is its accessible name.
                    match a.get("icon").map(Value::as_str) {
                        None => {}
                        Some(Some(i)) if ICONS.contains(&i) => {}
                        _ => return Err(format!("icon is one of {}", ICONS.join(", "))),
                    }
                    match a.get("tone").map(Value::as_str) {
                        None | Some(Some("primary" | "secondary" | "danger")) => Ok(()),
                        _ => Err("tone is primary, secondary or danger".into()),
                    }
                })?;
                unique_ids(a)?;
            }
            Ok(())
        })?;
        unique_ids(v)
    }
}

fn text(v: &Value, n: usize) -> Result<(), String> {
    match v.as_str() {
        Some(s) if s.chars().count() <= n => Ok(()),
        Some(_) => Err(format!("at most {n} characters")),
        None => Err("expected plain text (a string)".into()),
    }
}

fn opt_text(o: &Map<String, Value>, k: &str, n: usize) -> Result<(), String> {
    o.get(k)
        .map_or(Ok(()), |v| text(v, n).map_err(|e| format!("{k}: {e}")))
}

fn opt_bool(o: &Map<String, Value>, k: &str) -> Result<(), String> {
    match o.get(k) {
        None => Ok(()),
        Some(v) if v.is_boolean() => Ok(()),
        Some(_) => Err(format!("{k}: expected true or false")),
    }
}

fn id_field(o: &Map<String, Value>) -> Result<(), String> {
    match o.get("id").and_then(Value::as_str) {
        Some(id) if valid_id(id) => Ok(()),
        _ => Err("each id is 1 to 40 characters from a-z, 0-9, '_' and '-'".into()),
    }
}

/// An option's id is the value it answers (a model id such as
/// `ming-3.0-tts-0.5b` or `gpt-5.1`), not a node id: letters, digits and
/// `_ - . : / @`, 1 to 80 characters.
/// A colour of a terminal run: one of the page's sixteen (0 to 15) or
/// `#rrggbb`. Nothing else: the page never gets a colour as CSS text.
fn terminal_colour(v: &Value) -> Result<(), String> {
    let ok = match v {
        Value::Number(n) => n.as_u64().is_some_and(|n| n < 16),
        Value::String(s) => {
            s.len() == 7 && s.starts_with('#') && s.bytes().skip(1).all(|b| b.is_ascii_hexdigit())
        }
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err("expected a whole number from 0 to 15 or \"#rrggbb\"".into())
    }
}

fn option_id(o: &Map<String, Value>) -> Result<(), String> {
    match o.get("id").and_then(Value::as_str) {
        Some(id)
            if (1..=80).contains(&id.len())
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.:/@".contains(&b)) =>
        {
            Ok(())
        }
        _ => {
            Err("each option id is 1 to 80 characters from letters, digits and _ - . : / @".into())
        }
    }
}

fn fields(o: &Map<String, Value>, allowed: &[(&str, bool)]) -> Result<(), String> {
    for k in o.keys() {
        if !allowed.iter().any(|(a, _)| a == k) {
            return Err(format!(
                "unknown key {k:?}; allowed: {}",
                allowed
                    .iter()
                    .map(|(a, _)| *a)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    for (k, req) in allowed {
        if *req && o.get(*k).is_none_or(Value::is_null) {
            return Err(format!("{k:?} is required"));
        }
    }
    Ok(())
}

fn objects(
    v: &Value,
    max: usize,
    mut each: impl FnMut(&Map<String, Value>) -> Result<(), String>,
) -> Result<(), String> {
    let a = v.as_array().ok_or("expected an array")?;
    if a.len() > max {
        return Err(format!("at most {max} entries"));
    }
    for (i, x) in a.iter().enumerate() {
        let o = x
            .as_object()
            .ok_or_else(|| format!("[{i}]: expected an object"))?;
        each(o).map_err(|e| format!("[{i}]: {e}"))?;
    }
    Ok(())
}

fn unique_ids(v: &Value) -> Result<(), String> {
    let mut seen = HashSet::new();
    for x in v.as_array().into_iter().flatten() {
        if let Some(id) = x.get("id").and_then(Value::as_str)
            && !seen.insert(id)
        {
            return Err(format!("the id {id:?} is used twice"));
        }
    }
    Ok(())
}

/// Checks a model's scene and builds it (untrusted). `Err`: every problem
/// found (up to 20).
pub fn parse_scene(v: &Value, allow: Allow, bindings: &Bindings) -> Result<Node, Vec<SceneError>> {
    let mut c = Checker {
        errors: Vec::new(),
        ids: HashSet::new(),
        nodes: 0,
        allow,
        bindings,
    };
    let node = c.node(v, "root", 1);
    check_size(node.as_ref(), &mut c.errors);
    match node {
        Some(n) if c.errors.is_empty() => Ok(n),
        _ => Err(c.errors),
    }
}

fn check_size(node: Option<&Node>, errors: &mut Vec<SceneError>) {
    let Some(n) = node else { return };
    let html: usize = n
        .walk()
        .iter()
        .filter(|n| n.kind == "custom")
        .filter_map(|n| n.props.get("html").and_then(Value::as_str))
        .map(str::len)
        .sum();
    let total = serde_json::to_string(n).map(|s| s.len()).unwrap_or(0);
    if total.saturating_sub(html) > MAX_SCENE_BYTES {
        errors.push(SceneError(format!(
            "the scene is too large ({} kB, at most {} kB)",
            total / 1024,
            MAX_SCENE_BYTES / 1024
        )));
    }
}

/// Checks a whole tree again (after a patch), ids and all.
pub fn check_tree(root: &Node, allow: Allow, bindings: &Bindings) -> Result<(), Vec<SceneError>> {
    let v = serde_json::to_value(root).map_err(|e| vec![SceneError(e.to_string())])?;
    parse_scene(&v, allow, bindings).map(|_| ())
}

/// Checks a host node tree the same way: the host must not draw what the
/// catalogue does not have. Reserved ids are the host's own, so they are
/// allowed here. `bindings`: what the session registered (the files its
/// players and ranges name).
pub fn check_host_tree(root: &Node, bindings: &Bindings) -> Result<(), Vec<SceneError>> {
    let mut copy = root.clone();
    rename_host_ids(&mut copy);
    check_tree(&copy, Allow::Host, bindings)
}

fn rename_host_ids(n: &mut Node) {
    n.trusted = false;
    if let Some(rest) = n.id.strip_prefix(HOST_ID_PREFIX) {
        n.id = format!("h_{rest}");
    }
    n.children.iter_mut().for_each(rename_host_ids);
}

/// Parses a model's patch: an array of ops whose nodes are checked as model
/// nodes. The tree is checked again once they are applied ([`apply_ops`]).
pub fn parse_ops(v: &Value, bindings: &Bindings) -> Result<Vec<Op>, Vec<SceneError>> {
    let Some(a) = v.as_array() else {
        return Err(vec![SceneError("ops must be an array".into())]);
    };
    if a.is_empty() || a.len() > 100 {
        return Err(vec![SceneError("give 1 to 100 ops".into())]);
    }
    let mut ops = Vec::new();
    let mut errors = Vec::new();
    for (i, o) in a.iter().enumerate() {
        let at = format!("ops[{i}]");
        let Some(obj) = o.as_object() else {
            errors.push(SceneError(format!("{at}: expected an object")));
            continue;
        };
        let s = |k: &str| obj.get(k).and_then(Value::as_str).map(String::from);
        let node = |k: &str, errors: &mut Vec<SceneError>| -> Option<Node> {
            match obj.get(k) {
                None => {
                    errors.push(SceneError(format!("{at}: {k:?} is required")));
                    None
                }
                Some(v) => match parse_scene(v, Allow::Blocks, bindings) {
                    Ok(n) => Some(n),
                    Err(es) => {
                        errors.extend(es.into_iter().map(|e| SceneError(format!("{at}.{k}: {e}"))));
                        None
                    }
                },
            }
        };
        let op = match obj.get("op").and_then(Value::as_str) {
            Some("set") => match (s("id"), obj.get("props").and_then(Value::as_object)) {
                (Some(id), Some(p)) => Some(Op::Set {
                    id,
                    props: p.clone(),
                }),
                _ => {
                    errors.push(SceneError(format!("{at}: set needs id and props")));
                    None
                }
            },
            Some("replace") => match s("id") {
                Some(id) => node("node", &mut errors).map(|node| Op::Replace { id, node }),
                None => {
                    errors.push(SceneError(format!("{at}: replace needs id and node")));
                    None
                }
            },
            Some("remove") => match s("id") {
                Some(id) => Some(Op::Remove { id }),
                None => {
                    errors.push(SceneError(format!("{at}: remove needs id")));
                    None
                }
            },
            Some("append") => match s("parent") {
                Some(parent) => node("node", &mut errors).map(|node| Op::Append {
                    parent,
                    node,
                    before: s("before"),
                }),
                None => {
                    errors.push(SceneError(format!("{at}: append needs parent and node")));
                    None
                }
            },
            _ => {
                errors.push(SceneError(format!(
                    "{at}: op is one of set, replace, remove, append"
                )));
                None
            }
        };
        ops.extend(op);
    }
    if errors.is_empty() {
        Ok(ops)
    } else {
        Err(errors)
    }
}

/// Applies `ops` to a copy of `root` and checks the result; the copy is
/// returned only if every op applies and the tree is still valid.
pub fn apply_ops(
    root: &Node,
    ops: &[Op],
    allow: Allow,
    bindings: &Bindings,
) -> Result<Node, Vec<SceneError>> {
    let mut tree = root.clone();
    for (i, op) in ops.iter().enumerate() {
        let at = format!("ops[{i}]");
        let missing = |id: &str| vec![SceneError(format!("{at}: no node {id:?} in the scene"))];
        match op {
            Op::Set { id, props } => {
                let n = tree.find_mut(id).ok_or_else(|| missing(id))?;
                for (k, v) in props {
                    if v.is_null() {
                        n.props.remove(k);
                    } else {
                        n.props.insert(k.clone(), v.clone());
                    }
                }
            }
            Op::Replace { id, node } => {
                let n = tree.find_mut(id).ok_or_else(|| missing(id))?;
                let trusted = n.trusted;
                *n = node.clone();
                n.set_trust(trusted && node.trusted);
            }
            Op::Remove { id } => {
                if *id == tree.id {
                    return Err(vec![SceneError(format!(
                        "{at}: the root cannot be removed; use ui_clear"
                    ))]);
                }
                if !tree.remove(id) {
                    return Err(missing(id));
                }
            }
            Op::Append {
                parent,
                node,
                before,
            } => {
                let p = tree.find_mut(parent).ok_or_else(|| missing(parent))?;
                if !spec(&p.kind).is_some_and(|s| s.children) {
                    return Err(vec![SceneError(format!(
                        "{at}: a {} has no children (only stack and card do)",
                        p.kind
                    ))]);
                }
                let at_index = match before {
                    None => p.children.len(),
                    Some(b) => p.children.iter().position(|c| &c.id == b).ok_or_else(|| {
                        vec![SceneError(format!("{at}: {parent:?} has no child {b:?}"))]
                    })?,
                };
                p.children.insert(at_index, node.clone());
            }
        }
    }
    if root.trusted {
        check_host_tree(&tree, bindings)?;
    } else {
        check_tree(&tree, allow, bindings)?;
    }
    Ok(tree)
}

/// Whether a node of this type emits events at all.
pub fn is_actionable(kind: &str) -> bool {
    spec(kind).is_some_and(|s| !s.events.is_empty())
}

/// The keys an interactive terminal names (change 56).
pub const TERMINAL_KEYS: &[&str] = &[
    "Enter",
    "Backspace",
    "Delete",
    "Tab",
    "BackTab",
    "Escape",
    "Up",
    "Down",
    "Left",
    "Right",
    "Home",
    "End",
    "PageUp",
    "PageDown",
];
/// An arrow with modifiers held, as an interactive terminal names it
/// (change 59): `Ctrl+`, `Alt+` and `Shift+`, in that order, each at most
/// once and one at least, before `Up`, `Down`, `Left` or `Right`. Gives
/// the arrow and (shift, alt, ctrl).
pub fn terminal_modified_arrow(name: &str) -> Option<(&str, (bool, bool, bool))> {
    let (ctrl, rest) = name
        .strip_prefix("Ctrl+")
        .map_or((false, name), |r| (true, r));
    let (alt, rest) = rest
        .strip_prefix("Alt+")
        .map_or((false, rest), |r| (true, r));
    let (shift, rest) = rest
        .strip_prefix("Shift+")
        .map_or((false, rest), |r| (true, r));
    ((ctrl || alt || shift) && ["Up", "Down", "Left", "Right"].contains(&rest))
        .then_some((rest, (shift, alt, ctrl)))
}

/// A key an interactive terminal may name.
pub fn terminal_key(name: &str) -> bool {
    TERMINAL_KEYS.contains(&name) || terminal_modified_arrow(name).is_some()
}

/// The longest text typed in one message, and the longest paste, in
/// characters.
pub const TERMINAL_TEXT_CHARS: usize = 64;
pub const TERMINAL_PASTE_CHARS: usize = 4096;

/// The value of a terminal's `input` event: exactly one of `key` (one of
/// [`TERMINAL_KEYS`]), `ctrl` (one letter), `text`, `paste`, `link`
/// (`true`, when the node shows one) and `size` (`{cols, rows}`). The
/// errors never quote the value: it is what the user typed.
fn terminal_input(node: &Node, v: &Value) -> Result<(), String> {
    let o = v.as_object().filter(|o| o.len() == 1).ok_or("one input")?;
    let text = |v: &Value, max: usize| match v.as_str() {
        Some(s) if !s.is_empty() && s.chars().count() <= max => Ok(()),
        _ => Err("a text within the bounds".to_string()),
    };
    match o.iter().next() {
        Some((k, v)) if k == "key" => match v.as_str() {
            Some(s) if terminal_key(s) => Ok(()),
            _ => Err("an unknown key".into()),
        },
        Some((k, v)) if k == "ctrl" => match v.as_str().map(str::as_bytes) {
            Some([c]) if c.is_ascii_lowercase() => Ok(()),
            _ => Err("ctrl takes one letter".into()),
        },
        Some((k, v)) if k == "text" => text(v, TERMINAL_TEXT_CHARS),
        Some((k, v)) if k == "paste" => text(v, TERMINAL_PASTE_CHARS),
        Some((k, v)) if k == "link" => {
            let shown = node
                .props
                .get("link")
                .and_then(Value::as_array)
                .is_some_and(|l| !l.is_empty());
            if v == &Value::Bool(true) && shown {
                Ok(())
            } else {
                Err("no link to open".into())
            }
        }
        Some((k, v)) if k == "size" => {
            let n = |key: &str, lo: u64, hi: u64| {
                v.get(key)
                    .and_then(Value::as_u64)
                    .is_some_and(|n| (lo..=hi).contains(&n))
            };
            if v.as_object().is_some_and(|s| s.len() == 2) && n("cols", 20, 160) && n("rows", 5, 40)
            {
                Ok(())
            } else {
                Err("a size inside the grid".into())
            }
        }
        Some((k, v)) if k == "close" => {
            let offered = node.props.get("close").is_some_and(Value::is_string);
            if v == &Value::Bool(true) && offered {
                Ok(())
            } else {
                Err("no close control".into())
            }
        }
        _ => Err("an unknown input".into()),
    }
}

/// Checks a page event against the node it names: the event is one this
/// block emits and its value has the block's shape. Returns the value as
/// it will be handed on (`null` when there is none).
pub fn check_event(node: &Node, name: EventName, value: Option<&Value>) -> Result<Value, String> {
    let Some(spec) = spec(&node.kind) else {
        return Err("unknown block".into());
    };
    if !spec.events.contains(&name) {
        return Err(format!("a {} does not emit {}", node.kind, name.as_str()));
    }
    let v = value.cloned().unwrap_or(Value::Null);
    if v.to_string().len() > 16 * 1024 {
        return Err("value too large".into());
    }
    let p = &node.props;
    let ids = |key: &str| -> Vec<String> {
        p.get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|o| !o.get("disabled").and_then(Value::as_bool).unwrap_or(false))
            .filter_map(|o| o.get("id").and_then(Value::as_str).map(String::from))
            .collect()
    };
    let one_of = |v: &Value, allowed: &[String], multi: bool| -> Result<(), String> {
        let ok = |s: &Value| s.as_str().is_some_and(|s| allowed.iter().any(|a| a == s));
        match v {
            Value::String(_) if ok(v) => Ok(()),
            Value::Array(a) if multi && a.iter().all(ok) => Ok(()),
            _ => Err("not one of the options".into()),
        }
    };
    let start_stop = |v: &Value| match v.as_str() {
        Some("start" | "stop") => Ok(()),
        _ => Err("value is start or stop".to_string()),
    };
    match (node.kind.as_str(), name) {
        ("settings", E::Change | E::Press) => {
            if !node.trusted || p.get("editable") != Some(&Value::Bool(true)) {
                return Err("settings are read only".into());
            }
            let key = v
                .get("key")
                .and_then(Value::as_str)
                .ok_or("missing setting key")?;
            let entries = p
                .get("document")
                .and_then(|d| d.get("settings"))
                .and_then(Value::as_array)
                .ok_or("missing settings")?;
            if !entries.iter().any(|e| {
                e.get("key").and_then(Value::as_str) == Some(key)
                    && e.get("writable") == Some(&Value::Bool(true))
            }) {
                return Err("setting is not writable on this scene".into());
            }
            return Ok(v);
        }

        ("terminal", E::Input) => {
            // Keys reach a program only from a terminal the host itself
            // put on the stage and made interactive: a scene of a model
            // holds no trusted node.
            if !node.trusted || p.get("interactive") != Some(&Value::Bool(true)) {
                return Err("the terminal takes no input".into());
            }
            return terminal_input(node, &v).map(|()| v);
        }
        ("form", E::Change) => {
            let key = v
                .get("key")
                .and_then(Value::as_str)
                .ok_or("value is {key, value}")?;
            let text = v
                .get("value")
                .and_then(Value::as_str)
                .ok_or("value is {key, value}")?;
            if text.chars().count() > 4000 {
                return Err("value too long".into());
            }
            let is_text = p
                .get("fields")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .any(|f| {
                    f.get("id").and_then(Value::as_str) == Some(key)
                        && f.get("kind").and_then(Value::as_str) == Some("text")
                });
            if !is_text {
                return Err("not a text field of the form".into());
            }
            return Ok(v);
        }
        ("button", E::Press) => {
            if p.get("disabled").and_then(Value::as_bool).unwrap_or(false) {
                return Err("the button is disabled".into());
            }
            return Ok(Value::Null);
        }
        ("card" | "progress", E::Dismiss) => return Ok(Value::Null),
        // "Continue in the background": only where the step offers it.
        ("progress", E::Press) => {
            if p.get("background").is_none_or(|b| !b.is_string()) || v != "background" {
                return Err("value is background, where offered".into());
            }
            return Ok(v);
        }
        ("list", E::Press) => {
            let item = v
                .get("item")
                .and_then(Value::as_str)
                .ok_or("value is {item, action?}")?;
            let it = p
                .get("items")
                .and_then(Value::as_array)
                .and_then(|a| {
                    a.iter()
                        .find(|o| o.get("id").and_then(Value::as_str) == Some(item))
                })
                .ok_or("no such item")?;
            if let Some(action) = v.get("action").and_then(Value::as_str) {
                // `open`: the page's own button on an item with a url.
                let opens = action == OPEN_ACTION && it.get("url").is_some_and(Value::is_string);
                let known = opens
                    || it
                        .get("actions")
                        .and_then(Value::as_array)
                        .is_some_and(|a| {
                            a.iter()
                                .any(|x| x.get("id").and_then(Value::as_str) == Some(action))
                        });
                if !known {
                    return Err("no such action".into());
                }
            }
        }
        ("list", E::Select) => {
            let multi = p.get("select").and_then(Value::as_str) == Some("multi");
            one_of(&v, &ids("items"), multi)?;
        }
        ("list", E::Change) => {
            let item = v
                .get("item")
                .and_then(Value::as_str)
                .ok_or("value is {item, value}")?;
            let val = v
                .get("value")
                .and_then(Value::as_str)
                .ok_or("value is {item, value}")?;
            let it = p
                .get("items")
                .and_then(Value::as_array)
                .and_then(|a| {
                    a.iter()
                        .find(|o| o.get("id").and_then(Value::as_str) == Some(item))
                })
                .ok_or("no such item")?;
            let opts = it
                .get("select")
                .and_then(|s| s.get("options"))
                .and_then(Value::as_array)
                .ok_or("item has no select")?;
            let allowed = opts.iter().any(|o| {
                o.get("id").and_then(Value::as_str) == Some(val)
                    && !o.get("disabled").and_then(Value::as_bool).unwrap_or(false)
            });
            if !allowed {
                return Err("not one of the select options".into());
            }
        }
        ("choice", E::Select) => {
            let multi = p.get("multi").and_then(Value::as_bool).unwrap_or(false);
            one_of(&v, &ids("options"), multi)?;
        }
        // A card of an accordion: its header (`{group, open}`), or the
        // row that reveals its other options (`{more}`, a group that has
        // one).
        ("choice", E::Press) => {
            if p.get("layout").and_then(Value::as_str) != Some("accordion") {
                return Err("only an accordion's cards are pressed".into());
            }
            let group = |id: &str| {
                p.get("groups")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .find(|g| g.get("id").and_then(Value::as_str) == Some(id))
            };
            let o = v.as_object().ok_or("value is {group, open} or {more}")?;
            match (
                o.get("group").and_then(Value::as_str),
                o.get("more").and_then(Value::as_str),
            ) {
                (Some(g), None) if o.len() == 2 && o.get("open").is_some_and(Value::is_boolean) => {
                    group(g).ok_or("no such group")?;
                }
                (None, Some(g)) if o.len() == 1 => {
                    group(g)
                        .filter(|g| g.get("more").is_some())
                        .ok_or("no such group with more options")?;
                }
                _ => return Err("value is {group, open} or {more}".into()),
            }
        }
        ("confirm", E::Press) => match v.as_str() {
            Some("confirm" | "cancel") => {}
            // Its second button, when it has one.
            Some("alt") if p.get("altLabel").is_some() => {}
            _ => return Err("value is confirm or cancel".into()),
        },
        ("confirm", E::Change) => {
            if !v.is_boolean() {
                return Err("value is true or false (the checkbox)".into());
            }
        }
        ("input", E::Change) => input_value(p, &v)?,
        ("form", E::Press) => {
            let f = v
                .get("paste")
                .and_then(Value::as_str)
                .ok_or("value is {paste: <field id>}")?;
            let pasteable = p.get("fields").and_then(Value::as_array).is_some_and(|l| {
                l.iter().any(|x| {
                    x.get("id").and_then(Value::as_str) == Some(f) && x.get("pasteLabel").is_some()
                })
            });
            if !pasteable {
                return Err(format!("no field {f:?} with a Paste button"));
            }
        }
        ("form", E::Submit) => {
            let o = v.as_object().ok_or("value is an object of field values")?;
            let fields = p
                .get("fields")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for (k, x) in o {
                let f = fields
                    .iter()
                    .find(|f| f.get("id").and_then(Value::as_str) == Some(k))
                    .and_then(Value::as_object)
                    .ok_or_else(|| format!("no field {k:?}"))?;
                input_value(f, x).map_err(|e| format!("{k}: {e}"))?;
            }
        }
        ("recorder", E::Record) | ("range", E::Play) => start_stop(&v)?,
        // A player also pauses and resumes (the host keeps its place).
        ("player", E::Play) => match v.as_str() {
            Some("start" | "stop" | "pause" | "resume") => {}
            _ => return Err("value is start, stop, pause or resume".into()),
        },
        // Seconds into the clip; the host clamps them to its length.
        ("player", E::Seek) => match v.as_f64() {
            Some(x) if x.is_finite() && (0.0..=36000.0).contains(&x) => {}
            _ => return Err("value is the seconds into the clip".into()),
        },
        ("files", E::Press) => files_event(p, &v)?,
        ("range", E::Range) => {
            let n = |k: &str| v.get(k).and_then(Value::as_f64);
            let (Some(s), Some(e)) = (n("start"), n("end")) else {
                return Err("value is {start, end}".into());
            };
            let d = p.get("durationSecs").and_then(Value::as_f64).unwrap_or(0.0);
            if !(s.is_finite() && e.is_finite() && 0.0 <= s && s <= e && e <= d) {
                return Err("outside the range".into());
            }
        }
        _ => return Err("unexpected event".into()),
    }
    Ok(v)
}

/// A press on the file browser: `{action}` and, for an entry, a crumb or
/// a place, one of the ids the host put in the node (never a path).
fn files_event(p: &Map<String, Value>, v: &Value) -> Result<(), String> {
    let has = |key: &str, id: &str| {
        p.get(key).and_then(Value::as_array).is_some_and(|a| {
            a.iter().any(|o| {
                o.get("id").and_then(Value::as_str) == Some(id)
                    && !o.get("disabled").and_then(Value::as_bool).unwrap_or(false)
            })
        })
    };
    let s = |k: &str| v.get(k).and_then(Value::as_str);
    let flag = |k: &str| p.get(k).and_then(Value::as_bool).unwrap_or(false);
    let multiple = flag("multiple");
    match s("action") {
        Some("up") if flag("canUp") => Ok(()),
        Some("back") if flag("canBack") => Ok(()),
        Some("forward") if flag("canForward") => Ok(()),
        Some("native") => Ok(()),
        Some("select") if multiple => match (s("entry"), s("how")) {
            (Some(id), Some("one" | "toggle" | "range")) if has("entries", id) => Ok(()),
            _ => Err("select takes an entry and how: one, toggle or range".into()),
        },
        Some("unselect") if multiple => match s("item") {
            Some(id) if has("selection", id) => Ok(()),
            _ => Err("no such selected item".into()),
        },
        Some("clear" | "all" | "confirm") if multiple => Ok(()),
        Some("open") => match s("entry") {
            Some(id) if has("entries", id) => Ok(()),
            _ => Err("no such entry".into()),
        },
        Some("crumb") => match s("crumb") {
            Some(id) if has("crumbs", id) => Ok(()),
            _ => Err("no such folder".into()),
        },
        Some("place") => match s("place") {
            Some(id) if has("places", id) => Ok(()),
            _ => Err("no such place".into()),
        },
        Some("sort") => match s("by") {
            Some("name" | "date") => Ok(()),
            _ => Err("sort by name or date".into()),
        },
        Some("filter") => v
            .get("all")
            .and_then(Value::as_bool)
            .map(|_| ())
            .ok_or_else(|| "filter takes {all: bool}".into()),
        Some("page") => {
            let pages = p.get("pages").and_then(Value::as_i64).unwrap_or(1);
            match v.get("page").and_then(Value::as_i64) {
                Some(n) if (0..pages).contains(&n) => Ok(()),
                _ => Err("no such page".into()),
            }
        }
        _ => Err("unknown action".into()),
    }
}

fn input_value(p: &Map<String, Value>, v: &Value) -> Result<(), String> {
    let kind = p.get("kind").and_then(Value::as_str).unwrap_or("text");
    match kind {
        "text" => text(v, 4000),
        "number" | "slider" => v
            .as_f64()
            .filter(|x| x.is_finite())
            .map(|_| ())
            .ok_or("expected a number".into()),
        "toggle" => v
            .is_boolean()
            .then_some(())
            .ok_or("expected true or false".into()),
        "select" | "radio" | "steps" => {
            let s = v.as_str().ok_or("expected an option id")?;
            let known = p.get("options").and_then(Value::as_array).is_some_and(|a| {
                a.iter()
                    .any(|o| o.get("id").and_then(Value::as_str) == Some(s))
            });
            known.then_some(()).ok_or("not one of the options".into())
        }
        _ => Err("unknown input kind".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(v: Value) -> Result<Node, Vec<SceneError>> {
        parse_scene(&v, Allow::Blocks, &Bindings::default())
    }

    fn errs(v: Value) -> String {
        describe(&parse(v).unwrap_err())
    }

    #[test]
    fn settings_events_require_a_host_node_and_a_visible_writable_key() {
        let host = Node::trusted("settings-0", "settings")
            .prop("editable", true)
            .prop(
                "document",
                serde_json::json!({"settings":[{"key":"owner.voiceGate", "writable":true}]}),
            );
        let value = serde_json::json!({"key":"owner.voiceGate","value":false});
        assert!(check_event(&host, E::Change, Some(&value)).is_ok());
        let mut model = host.clone();
        model.trusted = false;
        assert!(check_event(&model, E::Change, Some(&value)).is_err());
        assert!(
            check_event(
                &host,
                E::Change,
                Some(&serde_json::json!({"key":"unknown","value":false}))
            )
            .is_err()
        );
    }

    #[test]
    fn a_good_scene_parses_untrusted() {
        let n = parse(json!({
            "id": "root", "type": "stack", "props": {"gap": "md"},
            "children": [
                {"id": "q", "type": "heading", "props": {"text": "Laquelle ?", "level": 2}},
                {"id": "pick", "type": "choice", "props": {"options": [
                    {"id": "a", "label": "A"}, {"id": "b", "label": "B", "disabled": true, "reason": "Non installé"}
                ], "layout": "cards"}},
                {"id": "go", "type": "button", "props": {"label": "OK", "tone": "primary"}}
            ]
        }))
        .unwrap();
        assert_eq!(n.walk().len(), 4);
        assert!(n.walk().iter().all(|n| !n.trusted));
    }

    #[test]
    fn unknown_types_and_props_are_refused_with_the_lists() {
        let e = errs(json!({"id": "x", "type": "slideshow"}));
        assert!(
            e.contains("unknown type \"slideshow\"") && e.contains("stack, card"),
            "{e}"
        );
        let e = errs(json!({"id": "x", "type": "button", "props": {"label": "a", "color": "red"}}));
        assert!(
            e.contains("unknown prop \"color\"; allowed: label, tone, disabled, reason"),
            "{e}"
        );
        let e = errs(json!({"id": "x", "type": "button", "props": {"tone": "loud"}}));
        assert!(
            e.contains("\"label\" is required") && e.contains("tone: expected one of"),
            "{e}"
        );
    }

    #[test]
    fn ids_must_be_well_formed_unique_and_not_reserved() {
        let e = errs(json!({"id": "Root!", "type": "divider"}));
        assert!(e.contains("1 to 40 characters"), "{e}");
        let e = errs(json!({"id": "a", "type": "stack", "children": [
            {"id": "b", "type": "divider"}, {"id": "b", "type": "divider"}]}));
        assert!(e.contains("used twice"), "{e}");
        let e = errs(json!({"id": "host-approve", "type": "button", "props": {"label": "ok"}}));
        assert!(e.contains("reserved"), "{e}");
        assert!(errs(json!({"id": "a".repeat(41), "type": "divider"})).contains("1 to 40"));
    }

    #[test]
    fn the_trusted_marker_cannot_be_sent() {
        let e = errs(
            json!({"id": "c", "type": "confirm", "trusted": true, "props": {
            "title": "Cloner ?", "confirmLabel": "Oui", "cancelLabel": "Non"}}),
        );
        assert!(e.contains("unknown key \"trusted\""), "{e}");
        let e = errs(
            json!({"id": "c", "type": "confirm", "props": {"trusted": true,
            "title": "t", "confirmLabel": "o", "cancelLabel": "n"}}),
        );
        assert!(e.contains("unknown prop \"trusted\""), "{e}");
    }

    #[test]
    fn sizes_depth_and_text_are_bounded() {
        let e = errs(json!({"id": "t", "type": "text", "props": {"text": "x".repeat(4001)}}));
        assert!(e.contains("at most 4000 characters"), "{e}");
        let mut v = json!({"id": "d13", "type": "divider"});
        for i in (1..13).rev() {
            v = json!({"id": format!("d{i}"), "type": "stack", "children": [v]});
        }
        assert!(errs(v).contains("deeper than 12"));
        let many: Vec<Value> = (0..401)
            .map(|i| json!({"id": format!("n{i}"), "type": "divider"}))
            .collect();
        assert!(
            errs(json!({"id": "r", "type": "stack", "children": many}))
                .contains("more than 400 nodes")
        );
        let e = errs(json!({"id": "t", "type": "text", "props": {"text": 5}}));
        assert!(e.contains("plain text"), "{e}");
        let e = errs(
            json!({"id": "t", "type": "text", "props": {"text": "a"}, "children": [{"id": "u", "type": "divider"}]}),
        );
        assert!(e.contains("has no children"), "{e}");
    }

    #[test]
    fn terminal_rows_and_cursor_are_bounded() {
        let node = |props| json!({"id": "term", "type": "terminal", "props": props});
        assert!(
            parse(node(json!({"lines": ["<script>&", ""], "label": "CLI",
            "cursor": {"row": 1, "col": 0}})))
            .is_ok()
        );
        assert!(parse(node(json!({"lines": []}))).is_ok());
        assert!(
            parse(node(json!({"lines": vec!["é".repeat(160); 40],
            "cursor": {"row": 39, "col": 159}})))
            .is_ok()
        );
        assert!(errs(node(json!({"lines": vec![""; 41]}))).contains("at most 40 rows"));
        // What scrolled off (change 57): the same rows, 500 at most.
        assert!(
            parse(node(json!({"lines": ["$ "], "history": vec!["old"; 500],
                "historyStyles": [[{"len": 3, "fg": 1}]]})))
            .is_ok()
        );
        assert!(
            errs(node(json!({"lines": [], "history": vec![""; 501]}))).contains("at most 500 rows")
        );
        assert!(!errs(node(json!({"lines": [], "history": ["x".repeat(161)]}))).is_empty());
        assert!(
            !errs(node(
                json!({"lines": [], "historyStyles": [[{"len": 1, "fg": "red"}]]})
            ))
            .is_empty()
        );
        assert!(errs(node(json!({"lines": ["x".repeat(161)]}))).contains("160 characters"));
        assert!(parse(node(json!({"lines": [1]}))).is_err());
        for cursor in [
            json!({"row": 40, "col": 0}),
            json!({"row": 0, "col": 160}),
            json!({"row": -1, "col": 0}),
            json!({"row": 0, "col": 0.5}),
            json!({"row": 0}),
            json!({"row": 0, "col": 0, "extra": true}),
        ] {
            assert!(parse(node(json!({"lines": [""], "cursor": cursor}))).is_err());
        }
        assert_eq!(spec("terminal").unwrap().events, [EventName::Input]);
    }

    #[test]
    fn a_terminal_of_a_models_scene_takes_no_input() {
        // A model may show a terminal, and may even call it interactive:
        // its scene is untrusted, so no event of it is an input.
        let shown = parse(json!({"id": "term", "type": "terminal",
            "props": {"lines": ["$ "], "interactive": true}}))
        .unwrap();
        assert!(!shown.trusted);
        let key = json!({"key": "Enter"});
        let refused = check_event(&shown, EventName::Input, Some(&key));
        assert_eq!(refused.unwrap_err(), "the terminal takes no input");
        // The host's own, made interactive, does; not before.
        let mut host = Node::trusted("term", "terminal").prop("lines", json!(["$ "]));
        assert!(check_event(&host, EventName::Input, Some(&key)).is_err());
        host = host.prop("interactive", true);
        assert_eq!(
            check_event(&host, EventName::Input, Some(&key)).unwrap(),
            key
        );
        // The refusal of a value never repeats it.
        let secret = json!({"text": "x".repeat(65)});
        let why = check_event(&host, EventName::Input, Some(&secret)).unwrap_err();
        assert!(!why.contains("xx"), "{why}");
        // The link's cells stay inside the grid.
        let link = |cells| json!({"id": "term", "type": "terminal", "props": {"lines": ["a"], "link": cells}});
        assert!(parse(link(json!([{"row": 0, "col": 0, "len": 1}]))).is_ok());
        assert!(parse(link(json!([{"row": 40, "col": 0, "len": 1}]))).is_err());
        assert!(parse(link(json!([{"row": 0, "col": 0, "len": 0}]))).is_err());
        assert!(parse(link(json!([{"row": 0, "col": 0, "len": 1, "href": "x"}]))).is_err());
        // The close control: only where the host offers it.
        let close = json!({"close": true});
        assert!(check_event(&host, EventName::Input, Some(&close)).is_err());
        let framed = host.clone().prop("close", "Close");
        assert_eq!(
            check_event(&framed, EventName::Input, Some(&close)).unwrap(),
            close
        );
        assert!(check_event(&framed, EventName::Input, Some(&json!({"close": 1}))).is_err());
    }

    #[test]
    fn terminal_styles_are_bounded_data() {
        let node = |styles| {
            json!({"id": "term", "type": "terminal",
                "props": {"lines": ["abcdef", "x"], "styles": styles}})
        };
        assert!(
            parse(node(json!([
                [{"len": 2, "fg": 1, "bold": true},
                 {"len": 1},
                 {"len": 3, "fg": "#0AC85a", "bg": 15, "dim": false, "italic": true,
                  "underline": true, "inverse": true}],
                [],
            ])))
            .is_ok()
        );
        assert!(parse(node(json!([]))).is_ok());
        // The widest row: 160 runs of one character, on 40 rows.
        let widest = vec![vec![json!({"len": 1, "fg": 0}); 160]; 40];
        assert!(parse(node(json!(widest))).is_ok());
        assert!(errs(node(json!(vec![json!([]); 41]))).contains("at most 40 rows"));
        assert!(errs(node(json!([vec![json!({"len": 1}); 161]]))).contains("at most 160 entries"));
        assert!(
            errs(node(json!([[{"len": 100}, {"len": 61}]]))).contains("at most 160 characters")
        );
        for colour in [
            json!(16),
            json!(-1),
            json!(1.5),
            json!("red"),
            json!("#12345"),
            json!("#1234567"),
            json!("#12345g"),
            json!("rgb(1,2,3)"),
            json!("#fff;background:url(x)"),
            json!(true),
            json!(null),
            json!({"r": 1}),
        ] {
            for key in ["fg", "bg"] {
                let e = errs(node(json!([[{"len": 1, key: colour}]])));
                assert!(e.contains("0 to 15"), "{key} {colour}: {e}");
            }
        }
        for run in [
            json!({"fg": 1}),
            json!({"len": 0}),
            json!({"len": 161}),
            json!({"len": 1.5}),
            json!({"len": 1, "bold": "yes"}),
            json!({"len": 1, "style": "color:red"}),
            json!({"len": 1, "class": "x"}),
            json!("ab"),
        ] {
            assert!(parse(node(json!([[run]]))).is_err(), "{run}");
        }
        assert!(parse(node(json!({"0": []}))).is_err());
        assert!(parse(node(json!(["ab"]))).is_err());
    }

    #[test]
    fn custom_only_through_ui_custom_and_capped() {
        let c = json!({"id": "c", "type": "custom", "props": {"html": "<p>hi</p>"}});
        assert!(errs(c.clone()).contains("ui_custom"));
        assert!(parse_scene(&c, Allow::Custom, &Bindings::default()).is_ok());
        let big = json!({"id": "c", "type": "custom", "props": {"html": "x".repeat(MAX_CUSTOM_BYTES + 1)}});
        let e = describe(&parse_scene(&big, Allow::Custom, &Bindings::default()).unwrap_err());
        assert!(e.contains("at most 200 kB"), "{e}");
    }

    #[test]
    fn host_resources_are_named_only_from_what_the_host_offers() {
        let e = errs(json!({"id": "p", "type": "player", "props": {"clip": "/etc/passwd"}}));
        assert!(e.contains("one of the host's clips"), "{e}");
        assert!(
            parse(json!({"id": "p", "type": "player", "props": {"clip": "reference"}})).is_ok()
        );
        let r = json!({"id": "r", "type": "range", "props": {"durationSecs": 60, "start": 1, "end": 11, "source": "file-1"}});
        assert!(errs(r.clone()).contains("probe_audio_file"));
        let mut b = Bindings::default();
        b.sources.insert("file-1".into());
        assert!(parse_scene(&r, Allow::Blocks, &b).is_ok());
        let e = errs(
            json!({"id": "r", "type": "range", "props": {"durationSecs": 10, "start": 8, "end": 2}}),
        );
        assert!(e.contains("start <= end"), "{e}");
        let e = errs(json!({"id": "r", "type": "recorder", "props": {"maxSecs": 120}}));
        assert!(e.contains("from 1 to 30"), "{e}");
    }

    #[test]
    fn nested_lists_options_and_fields_are_checked() {
        let e = errs(json!({"id": "l", "type": "list", "props": {"items": [{"id": "a"}]}}));
        assert!(e.contains("\"title\" is required"), "{e}");
        // The mark of the one in use: true or a known role, nothing else.
        let e = errs(json!({"id": "l", "type": "list", "props": {"items": [
            {"id": "a", "title": "A", "current": "mine"}]}}));
        assert!(e.contains("current:"), "{e}");
        for ok in [json!(true), json!("assistant"), json!("default")] {
            assert!(
                parse(json!({"id": "l", "type": "list", "props": {"items": [
                    {"id": "a", "title": "A", "current": ok}]}}))
                .is_ok()
            );
        }
        // An item's icon: one of the set, nothing else.
        let e = errs(json!({"id": "l", "type": "list", "props": {"items": [
            {"id": "a", "title": "A", "icon": "no-such-icon"}]}}));
        assert!(e.contains("icon is one of"), "{e}");
        assert!(
            parse(json!({"id": "l", "type": "list", "props": {"items": [
                {"id": "a", "title": "A", "icon": "antigravity"}]}}))
            .is_ok()
        );
        let e = errs(json!({"id": "c", "type": "choice", "props": {"options": [
            {"id": "a", "label": "A"}, {"id": "a", "label": "B"}]}}));
        assert!(e.contains("used twice"), "{e}");
        let e = errs(
            json!({"id": "f", "type": "form", "props": {"submitLabel": "OK", "fields": [
            {"id": "name", "kind": "text", "label": "Nom", "colour": 1}]}}),
        );
        assert!(e.contains("unknown prop \"colour\""), "{e}");
        let e =
            errs(json!({"id": "f", "type": "input", "props": {"kind": "select", "label": "L"}}));
        assert!(e.contains("needs options"), "{e}");
    }

    #[test]
    fn only_the_host_shows_a_paste_button_and_only_it_reads_the_clipboard() {
        let form = json!({"id": "f", "type": "form", "props": {"submitLabel": "OK", "fields": [
            {"id": "url", "kind": "text", "label": "Lien", "pasteLabel": "Coller"},
            {"id": "start", "kind": "text", "label": "Début"}]}});
        // A model's scene: refused, in a form and in an input alike.
        assert!(errs(form.clone()).contains("pasteLabel"));
        let input = json!({"id": "i", "type": "input", "props": {"kind": "text", "label": "L", "pasteLabel": "P"}});
        assert!(errs(input).contains("pasteLabel"));
        // The host's step: the press names a field with the button.
        let host = parse_scene(&form, Allow::Host, &Bindings::default()).unwrap();
        assert!(check_event(&host, E::Press, Some(&json!({"paste": "url"}))).is_ok());
        assert!(check_event(&host, E::Press, Some(&json!({"paste": "start"}))).is_err());
        assert!(check_event(&host, E::Press, Some(&json!("url"))).is_err());
    }

    #[test]
    fn events_are_checked_against_their_node() {
        let choice = parse(json!({"id": "c", "type": "choice", "props": {"options": [
            {"id": "a", "label": "A"}, {"id": "b", "label": "B", "disabled": true}]}}))
        .unwrap();
        assert!(check_event(&choice, E::Select, Some(&json!("a"))).is_ok());
        assert!(
            check_event(&choice, E::Select, Some(&json!("b"))).is_err(),
            "disabled"
        );
        assert!(check_event(&choice, E::Select, Some(&json!("z"))).is_err());
        assert!(check_event(&choice, E::Press, None).is_err());
        let form = parse(json!({"id": "f", "type": "form", "props": {"submitLabel": "OK", "fields": [
            {"id": "name", "kind": "text", "label": "Nom"},
            {"id": "lang", "kind": "select", "label": "Langue", "options": [{"id": "fr", "label": "Français"}]}]}}))
        .unwrap();
        assert!(
            check_event(
                &form,
                E::Submit,
                Some(&json!({"name": "Moi", "lang": "fr"}))
            )
            .is_ok()
        );
        assert!(check_event(&form, E::Submit, Some(&json!({"lang": "de"}))).is_err());
        assert!(check_event(&form, E::Submit, Some(&json!({"other": 1}))).is_err());
        let range = parse(json!({"id": "r", "type": "range", "props": {"durationSecs": 30, "start": 0, "end": 10}})).unwrap();
        assert!(check_event(&range, E::Range, Some(&json!({"start": 2, "end": 9}))).is_ok());
        assert!(check_event(&range, E::Range, Some(&json!({"start": 2, "end": 31}))).is_err());
        let b =
            parse(json!({"id": "b", "type": "button", "props": {"label": "x", "disabled": true}}))
                .unwrap();
        assert!(check_event(&b, E::Press, None).is_err());
        let t = parse(json!({"id": "t", "type": "text", "props": {"text": "x"}})).unwrap();
        assert!(!is_actionable(&t.kind) && check_event(&t, E::Press, None).is_err());
    }

    #[test]
    fn patches_apply_and_are_checked_whole() {
        let root = parse(json!({"id": "r", "type": "stack", "children": [
            {"id": "p", "type": "progress", "props": {"fraction": 0.1}}]}))
        .unwrap();
        let b = Bindings::default();
        let ops = parse_ops(&json!([{"op": "set", "id": "p", "props": {"fraction": 0.5, "label": "Moitié"}},
            {"op": "append", "parent": "r", "node": {"id": "n", "type": "notice", "props": {"text": "ok"}}}]), &b)
        .unwrap();
        let t = apply_ops(&root, &ops, Allow::Blocks, &b).unwrap();
        assert_eq!(t.find("p").unwrap().props["fraction"], json!(0.5));
        assert!(t.find("n").is_some());
        // A set that breaks the block is refused, nothing applied.
        let bad = parse_ops(
            &json!([{"op": "set", "id": "p", "props": {"fraction": 3}}]),
            &b,
        )
        .unwrap();
        assert!(apply_ops(&root, &bad, Allow::Blocks, &b).is_err());
        let dup = parse_ops(
            &json!([{"op": "append", "parent": "r", "node": {"id": "p", "type": "divider"}}]),
            &b,
        )
        .unwrap();
        assert!(
            describe(&apply_ops(&root, &dup, Allow::Blocks, &b).unwrap_err())
                .contains("used twice")
        );
        let into_leaf = parse_ops(
            &json!([{"op": "append", "parent": "p", "node": {"id": "z", "type": "divider"}}]),
            &b,
        )
        .unwrap();
        assert!(apply_ops(&root, &into_leaf, Allow::Blocks, &b).is_err());
        let rm_root = parse_ops(&json!([{"op": "remove", "id": "r"}]), &b).unwrap();
        assert!(apply_ops(&root, &rm_root, Allow::Blocks, &b).is_err());
        assert!(parse_ops(&json!([{"op": "explode"}]), &b).is_err());
        let sneaky = parse_ops(
            &json!([{"op": "replace", "id": "p", "node": {"id": "p", "type": "confirm", "trusted": true,
            "props": {"title": "t", "confirmLabel": "a", "cancelLabel": "b"}}}]),
            &b,
        );
        assert!(
            sneaky.is_err(),
            "a patch cannot carry the trusted marker either"
        );
    }

    /// Outside ids (catalogue entries are opaque: dots, spaces, slashes,
    /// any script) inside node and option ids: the host step stays valid
    /// and the id is found again (the run of 2026-11-27: `act-install-`
    /// and a model id with a dot, refused).
    #[test]
    fn outside_ids_make_valid_node_and_option_ids() {
        let ids = [
            "ming-3.0-tts-0.5b",
            "my model v2",
            "org/model:latest",
            "modèle-é",
            "声音模型",
            "a_b",
            "a-very-long-catalogue-entry-id-that-goes-on-and-on-and-on",
        ];
        let room = 40 - "act-install-".len();
        let options: Vec<Value> = ids
            .iter()
            .map(|id| json!({"id": option_key(id), "label": id}))
            .collect();
        let mut root = Node::trusted("root", "stack")
            .child(Node::trusted("answer", "choice").prop("options", Value::Array(options)));
        for id in ids {
            let part = id_part(id, room);
            root = root
                .child(Node::trusted(format!("act-install-{part}"), "button").prop("label", "x"));
            assert_eq!(id_part_of(&part, room, ids), Some(id), "{id}");
            if id.len() <= 60 {
                assert_eq!(option_unkey(&option_key(id)).as_deref(), Some(id), "{id}");
            }
        }
        check_host_tree(&root, &Bindings::default()).unwrap_or_else(|e| panic!("{}", describe(&e)));
        // A safe id stays as it is (fixtures, older steps).
        assert_eq!(id_part("pocket-tts", room), "pocket-tts");
        assert_eq!(option_key("gpt-5.1"), "gpt-5.1");
    }
}
