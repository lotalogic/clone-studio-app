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

//! The conversation, in a provider-neutral shape. Each provider adapter
//! translates it to and from its own API (OpenAI chat messages, Anthropic
//! content blocks, OpenAI Responses items).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::provider::ProviderKind;

/// A tool call as the model made it. `arguments` is the raw JSON text the
/// model wrote: it may be invalid, which the loop reports back once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// What a provider returned for an assistant turn, kept to send back
/// unchanged on the next request to the same provider and model: Anthropic's
/// thinking blocks (signed) and OpenAI's reasoning items (encrypted) must be
/// replayed as they came. Another provider or model ignores it and uses the
/// neutral text and tool calls instead.
#[derive(Debug, Clone, PartialEq)]
pub struct RawTurn {
    pub provider: ProviderKind,
    pub model: String,
    /// Anthropic: the `content` array of blocks. OpenAI Responses: the
    /// `output` array of items.
    pub content: Value,
}

/// An image the user gave (a paste on the stage), sent with their words to
/// a brain that sees images. `data` is the file's bytes as stored (PNG,
/// JPEG, WebP or GIF, checked when it was pasted); `path` is that file, for
/// a CLI that takes a path (Codex `-i`).
#[derive(Clone, PartialEq)]
pub struct ImagePart {
    pub media_type: String,
    pub path: std::path::PathBuf,
    pub data: std::sync::Arc<[u8]>,
}

impl std::fmt::Debug for ImagePart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "ImagePart({}, {} bytes)",
            self.media_type,
            self.data.len()
        )
    }
}

impl ImagePart {
    pub fn base64(&self) -> String {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(&self.data)
    }

    /// `data:<type>;base64,…`
    pub fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.media_type, self.base64())
    }
}

/// Said in place of an image to a brain that cannot see it.
pub const IMAGE_NOT_SEEN: &str = "[An image was attached here, but this model cannot see images.]";
/// What an image weighs in a context estimate (characters): about the
/// tokens a large image costs.
pub const IMAGE_WEIGHT_CHARS: usize = 6400;

/// Opening wrapper of the host-written app state block prefixed to a user
/// message when state is new or changed.
pub const APP_STATE_OPEN: &str = "<app_state>";
/// Closing wrapper of the host-written app state block.
pub const APP_STATE_CLOSE: &str = "</app_state>";

/// Wraps compact state JSON in `<app_state>...</app_state>`.
pub fn format_app_state(json: &str) -> String {
    format!("{APP_STATE_OPEN}{json}{APP_STATE_CLOSE}")
}

/// Strips any `<app_state...>` or `</app_state...>` tag (case-insensitively,
/// including unclosed or nested forms) from user-typed or pasted text so
/// untrusted input cannot forge a host state block.
pub fn strip_app_state_tags(s: &str) -> String {
    let mut out = s.to_string();
    loop {
        let lower = out.to_ascii_lowercase();
        let next = match (lower.find("<app_state"), lower.find("</app_state")) {
            (Some(a), Some(b)) => Some((a.min(b), a <= b)),
            (Some(a), None) => Some((a, true)),
            (None, Some(b)) => Some((b, false)),
            (None, None) => None,
        };
        let Some((pos, is_open)) = next else {
            break;
        };
        let tag_len = if is_open {
            "<app_state".len()
        } else {
            "</app_state".len()
        };
        let after = pos + tag_len;
        let end = match out[after..].find(['>', '<']) {
            Some(rel) if out.as_bytes()[after + rel] == b'>' => after + rel + 1,
            _ => after,
        };
        out.replace_range(pos..end, "");
    }
    out
}

/// Joins an optional `<app_state>` block and the user's words for model
/// delivery. Never used for UI captions, transcripts, or recaps.
pub fn render_user_text(app_state: Option<&str>, text: &str) -> String {
    match app_state.filter(|s| !s.is_empty()) {
        Some(state) if text.is_empty() => state.to_string(),
        Some(state) => format!("{state}\n{text}"),
        None => text.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    User {
        text: String,
        /// Images given with the words (a paste); usually none.
        images: Vec<ImagePart>,
        /// Host-written `<app_state>...</app_state>` block delivered before
        /// `text` to the model; never shown in captions, recap or transcripts.
        app_state: Option<String>,
    },
    Assistant {
        text: String,
        tool_calls: Vec<ToolCall>,
        raw: Option<RawTurn>,
    },
    /// The result of one tool call, as the model reads it.
    Tool {
        call_id: String,
        name: String,
        content: String,
        is_error: bool,
    },
}

impl Message {
    pub fn user(text: impl Into<String>) -> Self {
        Self::User {
            text: text.into(),
            images: Vec::new(),
            app_state: None,
        }
    }

    pub fn user_with_images(text: impl Into<String>, images: Vec<ImagePart>) -> Self {
        Self::User {
            text: text.into(),
            images,
            app_state: None,
        }
    }

    pub fn user_with_state(
        text: impl Into<String>,
        images: Vec<ImagePart>,
        app_state: Option<String>,
    ) -> Self {
        Self::User {
            text: text.into(),
            images,
            app_state,
        }
    }

    pub fn is_user(&self) -> bool {
        matches!(self, Self::User { .. })
    }

    pub fn has_app_state(&self) -> bool {
        matches!(
            self,
            Self::User {
                app_state: Some(_),
                ..
            }
        )
    }

    /// Characters a context estimate should count.
    pub fn weight_chars(&self) -> usize {
        match self {
            Self::User {
                text,
                images,
                app_state,
            } => {
                text.len()
                    + app_state.as_ref().map_or(0, |s| s.len() + 1)
                    + images.len() * IMAGE_WEIGHT_CHARS
            }
            Self::Assistant {
                text,
                tool_calls,
                raw,
            } => {
                let calls: usize = tool_calls
                    .iter()
                    .map(|c| c.name.len() + c.arguments.len() + 16)
                    .sum();
                // Replayed reasoning counts too (it is sent back).
                let raw_extra = raw
                    .as_ref()
                    .map(|r| {
                        r.content
                            .to_string()
                            .len()
                            .saturating_sub(text.len() + calls)
                    })
                    .unwrap_or(0);
                text.len() + calls + raw_extra
            }
            Self::Tool { content, name, .. } => content.len() + name.len(),
        }
    }
}

/// The session's conversation: everything said, in order. The system
/// prompt is not part of it: it is generated afresh for every turn.
#[derive(Debug, Clone, Default)]
pub struct Conversation {
    pub messages: Vec<Message>,
    /// The vendor CLI session this conversation continues, with a delegated
    /// agent (`crate::delegated`); the CLI keeps its own history there.
    pub delegated: Option<crate::delegated::DelegatedSession>,
    /// The last answer was cut while read aloud, and a delegated agent keeps
    /// its own history (where the whole answer is): what was heard of it,
    /// told to the agent with the next request.
    pub cut_answer: Option<String>,
    /// Deterministic hash of the steady app state last attached to a user
    /// message in `messages` (HTTP / local providers).
    pub last_state_hash: Option<u64>,
}

/// See [`Conversation::checkpoint`].
#[derive(Debug, Clone)]
pub struct Checkpoint {
    len: usize,
    delegated: Option<crate::delegated::DelegatedSession>,
    cut_answer: Option<String>,
    last_state_hash: Option<u64>,
}

impl Conversation {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.messages.clear();
        self.delegated = None;
        self.cut_answer = None;
        self.last_state_hash = None;
    }

    /// Where the conversation stands before a turn, to undo the turn
    /// entirely ([`Self::rollback`]).
    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            len: self.messages.len(),
            delegated: self.delegated.clone(),
            cut_answer: self.cut_answer.clone(),
            last_state_hash: self.last_state_hash,
        }
    }

    /// Undoes everything since `cp`: a request cancelled to be sent again
    /// with more of the user's words (`crate::continuation`) leaves no
    /// abandoned user turn behind. A delegated CLI keeps its own transcript,
    /// which may hold the abandoned words; the next request resumes the
    /// session as it was before.
    pub fn rollback(&mut self, cp: Checkpoint) {
        self.messages.truncate(cp.len);
        self.delegated = cp.delegated;
        self.cut_answer = cp.cut_answer;
        self.last_state_hash = cp.last_state_hash;
    }

    /// Index of the last user message: where the current turn starts.
    pub fn current_turn_start(&self) -> usize {
        self.messages
            .iter()
            .rposition(Message::is_user)
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png() -> ImagePart {
        ImagePart {
            media_type: "image/png".into(),
            path: "/x/p.png".into(),
            data: std::sync::Arc::from(&b"\x89PNG"[..]),
        }
    }

    /// The request bodies of each provider for a user turn with an image.
    #[test]
    fn an_image_reaches_each_provider_in_its_own_shape() {
        let msgs = vec![Message::user_with_images("Décris.", vec![png()])];
        let a = crate::provider::anthropic::messages_json(&msgs, "claude-x", 0, false);
        assert_eq!(
            a[0]["content"],
            serde_json::json!([
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBORw=="}},
                {"type": "text", "text": "Décris."}
            ])
        );
        let o = crate::provider::openai_responses::input_json(&msgs, "gpt-x");
        assert_eq!(
            o[0]["content"],
            serde_json::json!([
                {"type": "input_text", "text": "Décris."},
                {"type": "input_image", "image_url": "data:image/png;base64,iVBORw==", "detail": "auto"}
            ])
        );
        let c = crate::provider::openai_chat::messages_json_with("sys", &msgs, true);
        assert_eq!(
            c[1]["content"][1],
            serde_json::json!({"type": "image_url", "image_url": {"url": "data:image/png;base64,iVBORw=="}})
        );
        // Not declared able to see (custom default, the local model): a
        // note, never the bytes.
        let c = crate::provider::openai_chat::messages_json("sys", &msgs);
        let text = c[1]["content"].as_str().unwrap();
        assert!(text.starts_with("Décris.") && text.contains("cannot see images"));
        assert!(!c.to_vec().iter().any(|m| m.to_string().contains("iVBOR")));
        // Over Anthropic's 5 MB: a note instead.
        let big = ImagePart {
            data: std::sync::Arc::from(vec![0u8; 5 * 1024 * 1024 + 1]),
            ..png()
        };
        let a = crate::provider::anthropic::messages_json(
            &[Message::user_with_images("x", vec![big])],
            "claude-x",
            0,
            false,
        );
        assert_eq!(a[0]["content"][0]["type"], "text");
        assert!(Message::user_with_images("x", vec![png()]).weight_chars() > IMAGE_WEIGHT_CHARS);
    }

    #[test]
    fn a_rolled_back_turn_leaves_no_trace() {
        let mut c = Conversation::new();
        c.messages.push(Message::user("Bonjour"));
        let cp = c.checkpoint();
        c.messages.push(Message::user("Crée une voix"));
        c.messages.push(Message::Assistant {
            text: String::new(),
            tool_calls: vec![],
            raw: None,
        });
        c.cut_answer = Some("x".into());
        c.rollback(cp);
        assert_eq!(c.messages.len(), 1);
        assert!(c.cut_answer.is_none());
        // The combined request then goes in as one user turn.
        c.messages
            .push(Message::user("Crée une voix à partir de la vidéo"));
        assert_eq!(c.messages.iter().filter(|m| m.is_user()).count(), 2);
    }

    #[test]
    fn strip_app_state_tags_removes_all_variants_and_nested_attempts() {
        assert_eq!(
            strip_app_state_tags("<app_state>{\"stt\":null}</app_state> hello"),
            "{\"stt\":null} hello"
        );
        assert_eq!(
            strip_app_state_tags("<APP_STATE attr=\"1\">fake</APP_STATE > ok"),
            "fake ok"
        );
        assert_eq!(
            strip_app_state_tags("<<app_state>app_state>hi</</app_state>app_state>"),
            "hi"
        );
        let unclosed = strip_app_state_tags("before <app_state no close");
        assert!(!unclosed.to_ascii_lowercase().contains("<app_state"));
        assert_eq!(
            strip_app_state_tags("normal text < 5 > 2"),
            "normal text < 5 > 2"
        );
    }

    #[test]
    fn app_state_reaches_every_provider_before_user_text_and_counts_in_weight() {
        let state = format_app_state(
            r#"{"stt":{"id":"whisper-base","name":"Whisper base","installed":true}}"#,
        );
        let m = Message::user_with_state("Bonjour", Vec::new(), Some(state.clone()));
        assert!(m.has_app_state());
        assert!(m.weight_chars() > Message::user("Bonjour").weight_chars());

        let expected = format!("{state}\nBonjour");
        let msgs = vec![m];

        let a = crate::provider::anthropic::messages_json(&msgs, "claude-x", 0, false);
        assert_eq!(a[0]["content"][0]["text"], expected);

        let c = crate::provider::openai_chat::messages_json("sys", &msgs);
        assert_eq!(c[1]["content"], expected);

        let o = crate::provider::openai_responses::input_json(&msgs, "gpt-x");
        assert_eq!(o[0]["content"], expected);

        let g = crate::provider::google::contents_json(&msgs, "gemini-x");
        assert_eq!(g[0]["parts"][0]["text"], expected);
    }

    #[test]
    fn checkpoint_and_rollback_restore_last_state_hash() {
        let mut c = Conversation::new();
        c.last_state_hash = Some(42);
        let cp = c.checkpoint();
        c.last_state_hash = Some(99);
        c.messages.push(Message::user("test"));
        c.rollback(cp);
        assert_eq!(c.last_state_hash, Some(42));
        assert!(c.messages.is_empty());
        c.clear();
        assert_eq!(c.last_state_hash, None);
    }
}
