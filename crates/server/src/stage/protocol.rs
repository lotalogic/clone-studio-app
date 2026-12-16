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

//! The stage protocol (`docs/stage.md`, "Transport"): the messages between
//! the host and the page, and the scene nodes. One JSON message per text
//! frame.
//!
//! Server messages are only ever serialised here; client messages only
//! parsed. A [`Node`] has no `Deserialize`: nodes from a model are built by
//! [`super::scene::parse_scene`], which checks them against the catalogue
//! and never sets `trusted`; nodes from the host's own code are built with
//! [`Node::trusted`]. So `trusted: true` on the wire can only come from the
//! host, and nothing a client or a model sends can set it.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The protocol version in `hello` and `welcome`.
pub const PROTOCOL: u32 = 1;

/// One node of a scene. `props` and `children` are omitted when empty.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Node {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub props: Map<String, Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
    /// Created by the host's own code (a flow step, an approval card). The
    /// page draws trusted nodes in a frame model scenes cannot draw. Never
    /// read from a client or a model (there is no way to deserialise it).
    #[serde(skip_serializing_if = "is_false")]
    pub trusted: bool,
    /// The labels of the actions in this node and its descendants may be
    /// given to the model with their ids (catalogue data: a model's name);
    /// otherwise only an action's id and kind are (labels may be the user's
    /// data: a file, a discussion). Host code only; never sent to the page.
    #[serde(skip)]
    pub model_labels: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl Node {
    /// A node of the host's own code: trusted, with its children (which the
    /// caller builds with [`Node::trusted`] too).
    pub fn trusted(id: impl Into<String>, kind: &str) -> Self {
        Self {
            id: id.into(),
            kind: kind.into(),
            props: Map::new(),
            children: Vec::new(),
            trusted: true,
            model_labels: false,
        }
    }

    /// Its actions' labels may be given to the model ([`Self::model_labels`]).
    pub fn labels_to_model(mut self) -> Self {
        self.model_labels = true;
        self
    }

    pub fn prop(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.props.insert(key.into(), value.into());
        self
    }

    pub fn child(mut self, node: Node) -> Self {
        self.children.push(node);
        self
    }

    pub fn children(mut self, nodes: impl IntoIterator<Item = Node>) -> Self {
        self.children.extend(nodes);
        self
    }

    /// Every node of the tree, depth first, this one first.
    pub fn walk(&self) -> Vec<&Node> {
        let mut out = vec![self];
        for c in &self.children {
            out.extend(c.walk());
        }
        out
    }

    pub fn find(&self, id: &str) -> Option<&Node> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(id))
    }

    pub(crate) fn find_mut(&mut self, id: &str) -> Option<&mut Node> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter_mut().find_map(|c| c.find_mut(id))
    }

    /// Removes the descendant `id`; false if it is not one.
    pub(crate) fn remove(&mut self, id: &str) -> bool {
        if let Some(i) = self.children.iter().position(|c| c.id == id) {
            self.children.remove(i);
            return true;
        }
        self.children.iter_mut().any(|c| c.remove(id))
    }

    pub(crate) fn set_trust(&mut self, trusted: bool) {
        self.trusted = trusted;
        for c in &mut self.children {
            c.set_trust(trusted);
        }
    }
}

/// An incremental change to the scene.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Op {
    /// Shallow merge of `props` into node `id`'s props (`null` removes a prop).
    Set {
        id: String,
        props: Map<String, Value>,
    },
    Replace {
        id: String,
        node: Node,
    },
    Remove {
        id: String,
    },
    /// `node` becomes the last child of `parent`, or goes before child
    /// `before`.
    Append {
        parent: String,
        node: Node,
        #[serde(skip_serializing_if = "Option::is_none")]
        before: Option<String>,
    },
}

/// The assistant's state for the animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PresenceState {
    Idle,
    Waiting,
    Hearing,
    Transcribing,
    Thinking,
    Tool,
    Speaking,
    Sleeping,
    Paused,
    Blocked,
    Loading,
    /// A brief cue: a voice that is not the owner's was ignored (the
    /// owner's voice gate). Shown for under a second, then the state again.
    Ignored,
}

/// What a press on the presence does now (`presence.press`), decided by
/// the host: stop the answer in progress, retry after a block, wake,
/// finish what the user is saying and answer it now, pause listening,
/// resume listening. A page's `press` on `host-presence` may carry the
/// action it showed; the host acts only if it still holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PressAction {
    Stop,
    Retry,
    Wake,
    /// The user is speaking (or a request is held for more): the utterance
    /// ends now and the request goes to the model without waiting.
    Finish,
    Pause,
    Resume,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PresenceStyle {
    #[default]
    Prism,
    Ring,
    Bars,
    Wave,
    Orb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AudioSource {
    Mic,
    Speech,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tone {
    Neutral,
    Info,
    Success,
    Warning,
    Danger,
}

/// Messages from the host to the page.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ServerMsg {
    /// Active brain shown on the brain card above the presence. The card
    /// message stays display-only; its underlying data (without `icon`) also
    /// feeds [`crate::state_snapshot::AppStateSnapshot`].
    Brain {
        brain: Option<BrainBadge>,
    },
    /// Active speech-to-text and speech-synthesis models shown on the model
    /// cards above the presence animation (`docs/stage.md`, change 65). The
    /// cards themselves stay host-only display messages; their data is shared
    /// with [`crate::state_snapshot::AppStateSnapshot`].
    Models {
        stt: Option<ModelCard>,
        tts: Option<ModelCard>,
    },
    Welcome {
        protocol: u32,
        session_id: String,
        /// The assistant's language: the step texts the host builds.
        locale: String,
        theme: String,
        /// The interface language when the user chose one (setting or
        /// launch override): the page's own words. Absent: the page uses
        /// its `?ui=` parameter, else its browser's language.
        #[serde(skip_serializing_if = "Option::is_none")]
        ui_locale: Option<String>,
    },
    /// The whole scene; `root: null` shows the presence alone. A resync
    /// answer repeats the current `rev`.
    Scene {
        rev: u64,
        root: Option<Node>,
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    Patch {
        rev: u64,
        ops: Vec<Op>,
    },
    OutputVolume {
        percent: Option<u8>,
    },
    /// The cloned voice currently selected as active for voice messages, if any
    /// (`host-active-voice` `dismiss` clears it).
    ActiveVoice {
        name: Option<String>,
    },
    /// Work going on in the background (a step sent there, or a discussion
    /// watcher): a strip with its line, optional progress, and optional Stop /
    /// Edit buttons (`host-work` `press` `"stop"` / `"edit"`); `label: None`
    /// hides it.
    Work {
        label: Option<String>,
        fraction: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stop_label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        edit_label: Option<String>,
    },
    /// The session's back and forward controls: whether each can move
    /// (`host-nav` events, `press` `back` / `forward`).
    Nav {
        back: bool,
        forward: bool,
    },
    Installation {
        status: crate::model_install::InstallationStatus,
    },
    /// The host's approval cards (every node `trusted`), drawn above the
    /// scene, never inside it, in a frame scenes cannot draw. Sent whole on
    /// every change; `[]` when none waits. Outside `rev`.
    Cards {
        cards: Vec<Node>,
    },
    /// The waiting list: questions set aside unanswered (approval cards
    /// whose moment passed, ids `host-card-…` as in `cards`) and messages a
    /// watch could not show (`host-pending-…`), every node `trusted`. The
    /// page shows `badge` as a button that opens the list under `heading`.
    /// Sent whole on every change; `items` empty when nothing waits.
    /// Outside `rev`.
    Pending {
        badge: String,
        heading: String,
        items: Vec<Node>,
    },
    Presence {
        state: PresenceState,
        style: PresenceStyle,
        /// What a press on the presence does now; absent until the host
        /// said.
        #[serde(skip_serializing_if = "Option::is_none")]
        press: Option<PressAction>,
        /// What the `tool` state is doing, for the spoken status (screen
        /// readers) only: nothing visible. Absent when nothing in particular.
        #[serde(skip_serializing_if = "Option::is_none")]
        activity: Option<Activity>,
    },
    Audio {
        source: AudioSource,
        /// 24 bytes (bands, 80 Hz to 8 kHz on a log scale), base64.
        bands: String,
        level: u8,
    },
    Caption {
        role: Role,
        text: String,
        #[serde(rename = "final")]
        is_final: bool,
    },
    Toast {
        tone: Tone,
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        ttl_ms: Option<u64>,
    },
    /// Something heard was not acted on, and why (a reason code the page
    /// words in its own language: never the words that were heard).
    /// Repeats of one reason within a few seconds come as one, counted.
    Ignored {
        reason: String,
        count: u32,
        /// The assistant's name, for the reasons that suggest saying it.
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// The score and the rule, only in the settings' detail mode.
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        /// A trusted action the line offers (the voice filter turned off
        /// after repeated identity drops): pressed as `press` on
        /// [`IGNORED_ACTION_ID`] with this nonce, a click only.
        #[serde(skip_serializing_if = "Option::is_none")]
        offer: Option<IgnoredOffer>,
    },
    /// Bring the window to the front (`window.focus()`); the host also
    /// activates the browser process it started.
    Focus,
    /// The host closes the session. `reason: "hidden"` means the user asked
    /// to hide the stage: the page closes its window.
    Bye {
        reason: String,
    },
}

/// Only public display labels from the host's current brain report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BrainBadge {
    pub provider: String,
    /// The provider's icon ([`crate::brains::icon`], one of `scene::ICONS`).
    pub icon: &'static str,
    pub name: String,
    pub model: String,
    /// The effort level chosen, when this brain has one: with the model,
    /// the user's choice the page shows under the mark.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl BrainBadge {
    pub fn from_report(report: &crate::brains::BrainsReport) -> Option<Self> {
        let b = report.current()?;
        // A selected but unconfigured provider is not an answering brain.
        if !b.ready() && !matches!(b.state.as_str(), "quota_exhausted" | "does_not_fit") {
            return None;
        }
        Some(Self {
            provider: b.provider.clone(),
            icon: crate::brains::icon(&b.provider),
            name: b.name.clone(),
            // No model configured: the one the provider's own list marks
            // as in use, so the line under the mark is not left empty.
            model: match b.model.as_str() {
                "" => b
                    .models
                    .iter()
                    .find(|m| m.current)
                    .map(|m| crate::brains::model_label(b, &m.id))
                    .unwrap_or_default(),
                id => crate::brains::model_label(b, id),
            },
            effort: b.effort.clone().filter(|e| !e.is_empty()),
        })
    }
}

/// The node id the page presses for the action an `ignored` line offers
/// (`docs/stage.md`, change 43). A `host-` id: no model scene can name it.
pub const IGNORED_ACTION_ID: &str = "host-ignored";

/// The node id the page presses when clicking one of the three model cards
/// above the presence animation (`docs/stage.md`, change 65). A `host-` id:
/// no model scene can name it.
pub const MODELS_ACTION_ID: &str = "host-models";

/// The node id the page presses when clicking Stop on the background work
/// strip (`press` `"stop"`). A `host-` id: no model scene can name it.
pub const WORK_ACTION_ID: &str = "host-work";

/// Metadata of one active model on a card above the presence animation
/// (speech-to-text or speech synthesis). The card itself stays host-only;
/// its data is shared with [`crate::state_snapshot::AppStateSnapshot`] so
/// the displayed cards and the assistant's model never diverge.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModelCard {
    pub id: String,
    pub name: String,
    pub installed: bool,
}

impl ModelCard {
    /// Active speech-to-text model from the engine's registry snapshot,
    /// selected through [`crate::current::current_first`].
    pub fn from_stt(models: &[cs_engine::SttModelInfo]) -> Option<Self> {
        let active = |m: &&cs_engine::SttModelInfo| m.active;
        crate::current::current_first(
            models.iter().collect(),
            &[(crate::current::Role::InUse, &active)],
        )
        .into_iter()
        .find(|m| m.is(crate::current::Role::InUse))
        .map(|m| Self {
            id: m.item.id.clone(),
            name: m.item.name.clone(),
            installed: m.item.installed,
        })
    }

    /// Active speech-synthesis model from the engine's voice model list and
    /// the current voice's model (else the default model), selected through
    /// [`crate::current::current_first`].
    pub fn from_tts(
        models: &[cs_engine::ModelInfo],
        current: Option<cs_engine::ModelId>,
    ) -> Option<Self> {
        let target = current.unwrap_or_default();
        let is_target = |m: &&cs_engine::ModelInfo| m.id == target;
        crate::current::current_first(
            models.iter().collect(),
            &[(crate::current::Role::InUse, &is_target)],
        )
        .into_iter()
        .find(|m| m.is(crate::current::Role::InUse))
        .map(|m| Self {
            id: m.item.id.as_str().to_string(),
            name: m.item.name.clone(),
            installed: m.item.installed,
        })
        .or_else(|| {
            Some(Self {
                id: target.as_str().to_string(),
                name: target.display_name().to_string(),
                installed: false,
            })
        })
    }
}

/// Which of the three model cards above the presence was pressed (`host-models`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModelCardKind {
    Stt,
    Brain,
    Tts,
}

impl ModelCardKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "stt" => Some(Self::Stt),
            "brain" => Some(Self::Brain),
            "tts" => Some(Self::Tts),
            _ => None,
        }
    }
}

/// The action an `ignored` line offers, and the one-time nonce a press must
/// carry (issued by the host for that line only, never sent to a model).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IgnoredOffer {
    /// `voice-filter-off`: the only action today.
    pub action: String,
    pub nonce: String,
}

impl ServerMsg {
    pub fn to_json(&self) -> String {
        // Serialising these types cannot fail: no maps with non-string
        // keys, no custom serialisers.
        serde_json::to_string(self).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Viewport {
    pub w: u32,
    pub h: u32,
}

/// What the user did, by node type (see the catalogue in `scene.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EventName {
    Press,
    Select,
    Change,
    Submit,
    Dismiss,
    Range,
    Record,
    Play,
    /// A player's position moved by the user (seconds into its clip).
    Seek,
    /// What the user typed, pressed or pasted on an interactive terminal
    /// of a trusted scene (change 56). Never logged.
    Input,
}

impl EventName {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Press => "press",
            Self::Select => "select",
            Self::Change => "change",
            Self::Submit => "submit",
            Self::Dismiss => "dismiss",
            Self::Range => "range",
            Self::Record => "record",
            Self::Play => "play",
            Self::Seek => "seek",
            Self::Input => "input",
        }
    }
}

/// Messages from the page to the host.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClientMsg {
    Hello {
        protocol: u32,
        token: String,
        #[serde(default)]
        viewport: Option<Viewport>,
        #[serde(default)]
        locale: Option<String>,
        /// The page is shown inside the app's own window (a frame), not in
        /// a browser window: it counts for neither opening nor closing the
        /// browser window. Only a count: the page has no other rights.
        #[serde(default)]
        embedded: bool,
        /// A developer tool's connection (`scripts/stage-driver.mjs`):
        /// honoured in debug builds only, where it counts as no page at all
        /// (neither for the browser window nor for whether the stage is
        /// seen). A release build treats it as an ordinary page.
        #[serde(default)]
        dev: bool,
    },
    Event {
        rev: u64,
        id: String,
        name: EventName,
        #[serde(default)]
        value: Option<Value>,
    },
    /// From a `custom` node's iframe: never trusted.
    Custom {
        id: String,
        name: String,
        #[serde(default)]
        value: Option<Value>,
    },
    Resync,
    /// The user pasted (or dropped) content the page uploaded first
    /// (`POST /stage/paste`): `id` names it in the host's paste store.
    Paste {
        id: String,
    },
}

impl std::fmt::Debug for Hello<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Hello { token: <hidden> }")
    }
}

/// A `hello`, for logs: never prints the token.
pub struct Hello<'a>(pub &'a ClientMsg);

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nodes_serialise_without_empty_parts_and_trust_only_when_set() {
        let n = Node::trusted("a", "text").prop("text", "Bonjour");
        assert_eq!(
            serde_json::to_value(&n).unwrap(),
            json!({"id": "a", "type": "text", "props": {"text": "Bonjour"}, "trusted": true})
        );
        let mut m = n.clone();
        m.set_trust(false);
        assert_eq!(
            serde_json::to_value(&m).unwrap(),
            json!({"id": "a", "type": "text", "props": {"text": "Bonjour"}})
        );
    }

    #[test]
    fn client_messages_parse() {
        let m: ClientMsg = serde_json::from_value(json!({
            "type": "event", "rev": 3, "id": "go", "name": "press"
        }))
        .unwrap();
        assert_eq!(
            m,
            ClientMsg::Event {
                rev: 3,
                id: "go".into(),
                name: EventName::Press,
                value: None
            }
        );
        assert!(
            serde_json::from_value::<ClientMsg>(
                json!({"type": "event", "rev": 1, "id": "x", "name": "explode"})
            )
            .is_err()
        );
        let m: ClientMsg = serde_json::from_value(json!({"type": "resync"})).unwrap();
        assert_eq!(m, ClientMsg::Resync);
        assert_eq!(
            format!(
                "{:?}",
                Hello(&ClientMsg::Hello {
                    protocol: 1,
                    token: "secret".into(),
                    viewport: None,
                    locale: None,
                    embedded: false,
                    dev: false,
                })
            ),
            "Hello { token: <hidden> }"
        );
    }

    #[test]
    fn model_cards_serialise_and_parse_kinds() {
        let msg = ServerMsg::Models {
            stt: Some(ModelCard {
                id: "nemotron-3.5-asr".into(),
                name: "Nemotron 3.5 ASR".into(),
                installed: true,
            }),
            tts: Some(ModelCard {
                id: "zonos3-mini".into(),
                name: "ZONOS3-Mini".into(),
                installed: false,
            }),
        };
        assert_eq!(
            serde_json::to_value(&msg).unwrap(),
            json!({
                "type": "models",
                "stt": {"id": "nemotron-3.5-asr", "name": "Nemotron 3.5 ASR", "installed": true},
                "tts": {"id": "zonos3-mini", "name": "ZONOS3-Mini", "installed": false},
            })
        );
        assert_eq!(ModelCardKind::parse("stt"), Some(ModelCardKind::Stt));
        assert_eq!(ModelCardKind::parse("brain"), Some(ModelCardKind::Brain));
        assert_eq!(ModelCardKind::parse("tts"), Some(ModelCardKind::Tts));
        assert_eq!(ModelCardKind::parse("other"), None);
    }

    #[test]
    fn model_card_from_stt_and_tts() {
        use cs_engine::stt::registry::STT_MODELS;
        let stt = vec![
            cs_engine::SttModelInfo::new(&STT_MODELS[0], true, false),
            cs_engine::SttModelInfo::new(&STT_MODELS[1], false, true),
        ];
        let active = ModelCard::from_stt(&stt).unwrap();
        assert_eq!(active.id, STT_MODELS[1].id);
        assert_eq!(active.name, STT_MODELS[1].name);
        assert!(!active.installed);
        assert_eq!(ModelCard::from_stt(&[]), None);

        let tts = ModelCard::from_tts(&[], Some(cs_engine::ModelId::default())).unwrap();
        assert_eq!(tts.id, cs_engine::ModelId::default().as_str());
        assert_eq!(tts.name, cs_engine::ModelId::default().display_name());
        assert!(!tts.installed);
    }
}

/// What the presence's `tool` state is about (the spoken status only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Activity {
    /// Searching the web or reading a page.
    Web,
}
