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

//! The developer driver (`docs/stage.md`, "Developer driver"): drive the
//! real app without a microphone, for end-to-end tests by a developer tool
//! (`scripts/stage-driver.mjs`). **Debug builds only**: this module, its
//! routes and the `dev` hello flag are compiled out of release builds
//! (`#[cfg(debug_assertions)]`), where the routes answer 404 like any
//! unknown path.
//!
//! - `POST /stage/dev/heard` `{text}`: the host treats `text` as a
//!   transcribed utterance of the owner that passed the voice filter, on
//!   the hands-free path after transcription ([`DevHost::heard`]).
//! - `GET /stage/dev/state`: a compact snapshot for the tool (the stage's
//!   part from [`super::Stage::dev_view`], the rest from
//!   [`DevHost::state`]). No secret, no token. When the step shows the
//!   file browser, its listing: opaque ids, kinds, sizes, and the entries'
//!   names (for the developer only: never sent to a model).
//! - `GET /stage/dev/page`: the page shown, its host, state and counts
//!   ([`DevHost::page`]); never its text.
//! - `GET /stage/dev/scene`: the scene and the cards as the page draws
//!   them, flattened ([`tree`]): each node's id, type, trusted flag and
//!   visible texts, 160 characters each (for the developer only).
//! - `POST /stage/dev/mic` `{on}`: the Conversation header's Pause /
//!   Resume listening button ([`DevHost::mic`]).
//!
//! Guards: the stage's own (127.0.0.1, `Host`, an `Origin` when present
//! must be the stage's), plus the stage token as `Authorization: Bearer`
//! on every request.

use serde_json::{Value, json};

use super::approvals::Approval;
use super::protocol::Node;

/// Longest text `heard` takes (a long dictation, not a document).
pub const MAX_HEARD_CHARS: usize = 2000;

/// The app's side of the driver.
#[async_trait::async_trait]
pub trait DevHost: Send + Sync + 'static {
    /// `text` as the owner's transcribed utterance: queued on the
    /// hands-free path, returns at once with its sequence number, which
    /// every outcome of that utterance carries (`seq` in the snapshot).
    async fn heard(&self, text: String) -> u64;
    /// The app's part of the snapshot (the running workflow and its step,
    /// the page shown, the playback, the recent outcomes): an object.
    async fn state(&self) -> Value;
    /// The page shown in place of the assistant view, for `GET
    /// /stage/dev/page`: its host, its state, and counts only (rows
    /// rendered of the list, audio items); never its text. `{"page":
    /// null}` when none is shown.
    async fn page(&self) -> Value {
        serde_json::json!({"page": null})
    }
    /// The microphone as the Conversation header's button sets it: `false`
    /// pauses the assistant (listening closed, the turn and its sound
    /// cancelled), `true` resumes listening. The hands-free status after.
    async fn mic(&self, _on: bool) -> Value {
        json!({"done": false})
    }
}

/// The longest text kept per prop in [`tree`].
pub const TEXT_CHARS: usize = 160;

/// The props a page draws as text.
const TEXT_PROPS: &[&str] = &[
    "title",
    "label",
    "text",
    "question",
    "value",
    "description",
    "detail",
    "hint",
    "note",
    "placeholder",
    "lines",
    "items",
    "facts",
    "options",
];

fn clip(s: &str) -> String {
    s.chars().take(TEXT_CHARS).collect()
}

/// A prop's visible text: a string, or the strings (or `label` / `text`)
/// of a list, joined.
fn text_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(clip(s)),
        Value::Array(a) => {
            let parts: Vec<String> = a
                .iter()
                .filter_map(|x| match x {
                    Value::String(s) => Some(s.clone()),
                    Value::Object(o) => o
                        .get("label")
                        .or_else(|| o.get("text"))
                        .and_then(Value::as_str)
                        .map(String::from),
                    _ => None,
                })
                .collect();
            (!parts.is_empty()).then(|| clip(&parts.join(" · ")))
        }
        _ => None,
    }
}

/// `node` and its descendants flattened, in drawing order: `{depth, id,
/// type, trusted, texts}` (texts: the visible text props, clipped).
pub fn tree(node: &Node, depth: usize, out: &mut Vec<Value>) {
    let mut texts = serde_json::Map::new();
    for k in TEXT_PROPS {
        if let Some(t) = node.props.get(*k).and_then(text_of) {
            texts.insert((*k).into(), t.into());
        }
    }
    let mut v = json!({"depth": depth, "id": node.id, "type": node.kind});
    if node.trusted {
        v["trusted"] = true.into();
    }
    if !texts.is_empty() {
        v["texts"] = Value::Object(texts);
    }
    out.push(v);
    for c in &node.children {
        tree(c, depth + 1, out);
    }
}

/// The trusted texts of `node` (a confirm step: what is about to be
/// confirmed) and the id of its confirm node, if any.
pub fn trusted_texts(node: &Node) -> (Vec<Value>, Option<String>) {
    let mut all = Vec::new();
    tree(node, 0, &mut all);
    let confirm = all
        .iter()
        .find(|n| n["type"] == "confirm")
        .and_then(|n| n["id"].as_str())
        .map(String::from);
    let texts = all
        .into_iter()
        .filter(|n| n["trusted"] == true && n.get("texts").is_some())
        .map(|mut n| {
            if let Some(o) = n.as_object_mut() {
                o.remove("depth");
                o.remove("trusted");
            }
            n
        })
        .collect();
    (texts, confirm)
}

/// The `mic` body's switch.
pub fn mic_on(body: &[u8]) -> Result<bool, &'static str> {
    let v: Value =
        serde_json::from_slice(body).map_err(|_| "expected JSON {\"on\": true|false}")?;
    v.get("on")
        .and_then(Value::as_bool)
        .ok_or("expected JSON {\"on\": true|false}")
}

/// The approval's kind, for the snapshot.
pub fn approval_kind(a: &Approval) -> &'static str {
    match a {
        Approval::Clone { .. } => "clone",
        Approval::Deletion { .. } => "deletion",
        Approval::Install { .. } => "install",
        Approval::Removal { .. } => "removal",
        Approval::Entry { .. } => "entry",
        Approval::StaySignedIn { .. } => "stay-signed-in",
    }
}

/// The `heard` body's text, checked: present, not blank, not too long.
pub fn heard_text(body: &[u8]) -> Result<String, &'static str> {
    let v: Value = serde_json::from_slice(body).map_err(|_| "expected JSON {\"text\": …}")?;
    let text = v
        .get("text")
        .and_then(Value::as_str)
        .ok_or("expected JSON {\"text\": …}")?
        .trim();
    if text.is_empty() {
        return Err("the text is empty");
    }
    if text.chars().count() > MAX_HEARD_CHARS {
        return Err("the text is too long");
    }
    Ok(text.to_string())
}
