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

//! The settings document: every user-facing setting of the app as
//! self-describing JSON (`SettingsDocument` in api.ts), and the generic
//! checks a change goes through, whoever sends it (the UI, the in-app
//! assistant, an MCP agent).
//!
//! The host (the desktop app) owns the settings and declares one entry per
//! setting next to them; this module holds the shapes, the checks that
//! only need an entry (type, range, option, writability, permission), and
//! the compact form models read. Secrets never carry their value: only
//! whether one is set and a masked hint.

use async_trait::async_trait;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

use crate::studio::ApiResult;

/// `SettingsDocument.version`: bumped when the shape changes.
pub const DOCUMENT_VERSION: u32 = 1;

/// Who sends a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Actor {
    /// The user, in the app.
    User,
    /// A language model: the in-app assistant or an MCP agent. Same rights.
    Assistant,
    /// The in-app assistant's brain switch (`switch_brain`, the stage's
    /// brain chooser, a spoken "passe sur le modèle local"): the
    /// assistant's rights plus the brain's provider, model and effort, to a
    /// brain the user has already set up. Never given to outside agents:
    /// only the in-app host makes it (`crate::brains`).
    BrainSwitch,
}

/// Who may change a setting (`SettingWho` in api.ts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Who {
    User,
    UserAndAssistant,
    /// The user, or the in-app brain switch ([`Actor::BrainSwitch`]), which
    /// the host only lets through to a brain that is ready (set up and
    /// agreed to by the user). Never a model through `update_settings`.
    UserAndBrainSwitch,
}

impl Who {
    pub fn allows(self, actor: Actor) -> bool {
        match actor {
            Actor::User => true,
            Actor::Assistant => self == Who::UserAndAssistant,
            Actor::BrainSwitch => self != Who::User,
        }
    }
}

/// Why something cannot be done now (`SettingReason`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reason {
    /// Stable, for the UI's words: `needs-api-key`, `no-voice`...
    pub code: String,
    /// English.
    pub message: String,
}

impl Reason {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

/// A change the UI confirms first (`SettingConfirm`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Confirm {
    /// i18n key of the question.
    pub key: String,
    /// English.
    pub message: String,
}

impl Confirm {
    pub fn new(key: &str, message: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            message: message.into(),
        }
    }
}

/// One choice of an `enum` (`SettingOption`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionDesc {
    /// `null` is a real choice ("automatic", "provider default").
    pub value: Option<String>,
    /// i18n key; `None` for a proper name (a voice, a device, a model).
    pub label_key: Option<String>,
    /// English, or the proper name.
    pub label: String,
    pub hint_key: Option<String>,
    pub hint: Option<String>,
    /// Options are shown grouped by this (a voice name with several models).
    pub group: Option<String>,
    pub disabled: bool,
    /// Why it is disabled.
    pub reason: Option<Reason>,
    /// Asked before choosing it.
    pub confirm: Option<Confirm>,
    /// Who may choose it (narrower than the setting's for a few options:
    /// a hosted provider).
    pub who: Who,
}

impl OptionDesc {
    pub fn new(value: Option<&str>, label_key: Option<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.map(String::from),
            label_key,
            label: label.into(),
            hint_key: None,
            hint: None,
            group: None,
            disabled: false,
            reason: None,
            confirm: None,
            who: Who::UserAndAssistant,
        }
    }
}

/// How an `enum` is best shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum EnumStyle {
    Select,
    Segmented,
}

/// What kind of value a setting holds (`SettingDescriptor`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum Descriptor {
    Boolean,
    Enum {
        options: Vec<OptionDesc>,
        style: EnumStyle,
    },
    Integer {
        min: i64,
        max: i64,
        step: i64,
        unit: Option<String>,
    },
    Number {
        min: f64,
        max: f64,
        step: f64,
        unit: Option<String>,
    },
    String {
        max_length: usize,
        /// A JavaScript regular expression the UI can check as the user
        /// types; the host checks the same rule itself.
        pattern: Option<String>,
        /// Values to propose, with their names and notes (a model list,
        /// shown as a list to choose from); any other value within the rules
        /// goes too ("Other id…").
        suggestions: Vec<OptionDesc>,
        placeholder: Option<String>,
    },
    StringList {
        max_items: usize,
        max_length: usize,
    },
    /// Never carries its value.
    Secret {
        set: bool,
        /// Masked, e.g. "sk-ant-…a1b2".
        hint: Option<String>,
    },
    /// Run with `runSettingAction`, not patched.
    Action,
    /// Information to read, with nothing to set (a provider's privacy
    /// notice): its text is the entry's help.
    Info,
}

impl Descriptor {
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Boolean => "boolean",
            Self::Enum { .. } => "enum",
            Self::Integer { .. } => "integer",
            Self::Number { .. } => "number",
            Self::String { .. } => "string",
            Self::StringList { .. } => "string-list",
            Self::Secret { .. } => "secret",
            Self::Action => "action",
            Self::Info => "info",
        }
    }
}

/// One setting (`SettingEntry`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// Stable dotted path, e.g. `handsFree.responsiveness`.
    pub key: String,
    pub label_key: String,
    /// English fallback for clients without the app's translations.
    pub label: String,
    pub help_key: Option<String>,
    pub help: Option<String>,
    pub descriptor: Descriptor,
    /// `null` for secrets and actions.
    pub value: Value,
    pub writable: bool,
    /// Why it is not writable now.
    pub reason: Option<Reason>,
    pub who: Who,
    pub confirm: Option<Confirm>,
}

/// A group of settings (`SettingsSection`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub group: Option<String>,
    pub advanced: bool,
    pub advanced_keys: Vec<String>,
    pub id: String,
    pub label_key: String,
    pub label: String,
    /// An icon id the window draws before the title (its own icon set),
    /// for the few sections that have one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub settings: Vec<Entry>,
}

/// `SettingsDocument` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub version: u32,
    /// Bumped by every saved change.
    pub revision: u64,
    pub sections: Vec<Section>,
}

impl Document {
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.sections.iter().flat_map(|s| s.settings.iter())
    }

    pub fn entry(&self, key: &str) -> Option<&Entry> {
        self.entries().find(|e| e.key == key)
    }
}

/// The outcome of one key of a patch (`SettingKeyResult.code`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum KeyCode {
    Ok,
    UnknownKey,
    Invalid,
    NotWritable,
    Forbidden,
    /// Valid, but another key of the patch failed: nothing was applied.
    NotApplied,
}

/// `SettingKeyResult` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyResult {
    pub ok: bool,
    pub code: KeyCode,
    /// English, for a failure.
    pub message: Option<String>,
}

impl KeyResult {
    pub fn ok() -> Self {
        Self {
            ok: true,
            code: KeyCode::Ok,
            message: None,
        }
    }

    pub fn failed(code: KeyCode, message: impl Into<String>) -> Self {
        Self {
            ok: false,
            code,
            message: Some(message.into()),
        }
    }
}

/// `SettingsPatchResult` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchOutcome {
    /// All the keys were applied, or none.
    pub applied: bool,
    pub results: BTreeMap<String, KeyResult>,
    pub document: Document,
}

/// A refused key, before anything is applied.
pub type Refusal = (KeyCode, String);

/// The message an assistant gets for a setting it may not change.
pub fn forbidden_message(key: &str) -> String {
    format!(
        "The setting {key} can only be changed by the user, in the Clone Studio app. Tell the user \
         to change it there."
    )
}

/// The checks every change of `entry` goes through, in this order:
/// permission, type, writability, then the value against the descriptor
/// (range, option, length). Returns the value to store, normalised
/// (strings trimmed, lists deduplicated). The host adds the rules that
/// need more than the entry (a URL's scheme, a name's characters).
/// The message a model gets for a brain setting it tried to change with
/// `update_settings`.
pub fn switch_only_message(key: &str) -> String {
    format!(
        "The setting {key} is not changed with update_settings: use switch_brain (list_brains \
         gives the brains the user has set up). Keys and endpoints stay the user's, in the Clone \
         Studio app."
    )
}

fn refused_for(who: Who, key: &str) -> String {
    if who == Who::UserAndBrainSwitch {
        switch_only_message(key)
    } else {
        forbidden_message(key)
    }
}

pub fn check(entry: &Entry, value: &Value, actor: Actor) -> Result<Value, Refusal> {
    if !entry.who.allows(actor) {
        return Err((KeyCode::Forbidden, refused_for(entry.who, &entry.key)));
    }
    let invalid = |m: String| Err((KeyCode::Invalid, format!("{}: {m}", entry.key)));
    if matches!(entry.descriptor, Descriptor::Action) {
        return invalid("this is an action, not a value".into());
    }
    if matches!(entry.descriptor, Descriptor::Info) {
        return invalid("this is information, not a value".into());
    }
    if !entry.writable {
        let why = entry
            .reason
            .as_ref()
            .map(|r| r.message.clone())
            .unwrap_or_else(|| "it cannot be changed now".into());
        return Err((KeyCode::NotWritable, format!("{}: {why}", entry.key)));
    }
    match &entry.descriptor {
        Descriptor::Boolean => match value {
            Value::Bool(_) => Ok(value.clone()),
            _ => invalid("expected true or false".into()),
        },
        Descriptor::Enum { options, .. } => {
            let wanted = match value {
                Value::Null => None,
                Value::String(s) => Some(s.as_str()),
                _ => return invalid("expected one of the options".into()),
            };
            let Some(o) = options.iter().find(|o| o.value.as_deref() == wanted) else {
                let list: Vec<String> = options
                    .iter()
                    .map(|o| o.value.clone().unwrap_or_else(|| "null".into()))
                    .collect();
                return invalid(format!("{} is not one of: {}", value, list.join(", ")));
            };
            if !o.who.allows(actor) {
                return Err((
                    KeyCode::Forbidden,
                    format!(
                        "{} The value {} in particular.",
                        refused_for(o.who, &entry.key),
                        value
                    ),
                ));
            }
            if o.disabled {
                let why = o
                    .reason
                    .as_ref()
                    .map(|r| r.message.clone())
                    .unwrap_or_else(|| "this choice is not available now".into());
                return Err((KeyCode::NotWritable, format!("{}: {why}", entry.key)));
            }
            Ok(value.clone())
        }
        Descriptor::Integer { min, max, step, .. } => match value.as_i64() {
            Some(n) if n >= *min && n <= *max && (*step <= 1 || (n - min) % step == 0) => {
                Ok(Value::from(n))
            }
            _ => invalid(format!("expected a whole number from {min} to {max}")),
        },
        Descriptor::Number { min, max, .. } => match value.as_f64() {
            Some(n) if n.is_finite() && n >= *min && n <= *max => Ok(value.clone()),
            _ => invalid(format!("expected a number from {min} to {max}")),
        },
        Descriptor::String { max_length, .. } => match value {
            Value::String(s) => {
                let s = s.trim();
                if s.chars().count() > *max_length {
                    invalid(format!("at most {max_length} characters"))
                } else if s.chars().any(char::is_control) {
                    invalid("control characters are not allowed".into())
                } else {
                    Ok(Value::String(s.to_string()))
                }
            }
            _ => invalid("expected text".into()),
        },
        Descriptor::StringList {
            max_items,
            max_length,
        } => {
            let Value::Array(items) = value else {
                return invalid("expected a list of texts".into());
            };
            let mut out: Vec<String> = Vec::new();
            for item in items {
                let Some(s) = item.as_str() else {
                    return invalid("expected a list of texts".into());
                };
                let s = s.trim();
                if s.is_empty() {
                    continue;
                }
                if s.chars().count() > *max_length || s.chars().any(char::is_control) {
                    return invalid(format!(
                        "each item is at most {max_length} characters of text"
                    ));
                }
                if !out.iter().any(|x| x == s) {
                    out.push(s.to_string());
                }
            }
            if out.len() > *max_items {
                return invalid(format!("at most {max_items} items"));
            }
            Ok(Value::from(out))
        }
        Descriptor::Secret { .. } => match value {
            Value::Null => Ok(Value::Null),
            Value::String(s) => {
                let s = s.trim();
                if s.is_empty()
                    || s.len() > 1024
                    || s.chars().any(|c| c.is_control() || c.is_whitespace())
                {
                    invalid("this does not look like a key".into())
                } else {
                    Ok(Value::String(s.to_string()))
                }
            }
            _ => invalid("expected a key or null".into()),
        },
        Descriptor::Action => invalid("this is an action, not a value".into()),
        Descriptor::Info => invalid("this is information, not a value".into()),
    }
}

/// The document as a model reads it (`get_settings`): keys, values, the
/// options and ranges, whether it may change each one. Secrets and actions
/// are left out entirely, so neither a key nor a token can reach a model;
/// so is information to read (privacy notices).
pub fn compact(doc: &Document) -> Value {
    let settings: Vec<Value> = doc
        .entries()
        .filter(|e| {
            !matches!(
                e.key.as_str(),
                "channels.discord.allowedUserId" | "channels.discord.channelId"
            )
        })
        .filter(|e| {
            !matches!(
                e.descriptor,
                Descriptor::Secret { .. } | Descriptor::Action | Descriptor::Info
            )
        })
        .map(|e| {
            let mut m = Map::new();
            m.insert("key".into(), Value::from(e.key.clone()));
            m.insert("type".into(), Value::from(e.descriptor.type_name()));
            m.insert("value".into(), e.value.clone());
            match &e.descriptor {
                Descriptor::Enum { options, .. } => {
                    let opts: Vec<Value> = options
                        .iter()
                        .map(|o| {
                            let value = o.value.clone().map_or(Value::Null, Value::from);
                            let closed = o.disabled || !o.who.allows(Actor::Assistant);
                            // Kept short (tool results are cut past a few
                            // thousand characters): a bare value, unless it
                            // needs a name (a voice) or is closed to the model.
                            if o.label_key.is_some() && !closed {
                                return value;
                            }
                            let mut om = Map::new();
                            om.insert("value".into(), value);
                            if o.label_key.is_none() {
                                om.insert("label".into(), Value::from(o.label.clone()));
                            }
                            if closed {
                                om.insert("you_may_choose".into(), Value::Bool(false));
                            }
                            if o.who == Who::UserAndBrainSwitch {
                                om.insert("with".into(), Value::from("switch_brain"));
                            }
                            Value::Object(om)
                        })
                        .collect();
                    m.insert("options".into(), Value::Array(opts));
                }
                Descriptor::Integer { min, max, .. } => {
                    m.insert("min".into(), Value::from(*min));
                    m.insert("max".into(), Value::from(*max));
                }
                Descriptor::Number { min, max, .. } => {
                    m.insert("min".into(), Value::from(*min));
                    m.insert("max".into(), Value::from(*max));
                }
                Descriptor::String { max_length, .. } => {
                    m.insert("max_length".into(), Value::from(*max_length));
                }
                Descriptor::StringList { max_items, .. } => {
                    m.insert("max_items".into(), Value::from(*max_items));
                }
                _ => {}
            }
            let may = e.who.allows(Actor::Assistant) && e.writable;
            m.insert("you_may_change".into(), Value::Bool(may));
            if e.who == Who::UserAndBrainSwitch {
                m.insert("with".into(), Value::from("switch_brain"));
            } else if !e.who.allows(Actor::Assistant) {
                m.insert("only_the_user".into(), Value::Bool(true));
            } else if let Some(r) = e.reason.as_ref().filter(|_| !e.writable) {
                m.insert("why_not".into(), Value::from(r.message.clone()));
            }
            Value::Object(m)
        })
        .collect();
    serde_json::json!({"version": doc.version, "settings": settings})
}

/// The settings, as the tools reach them. The desktop app implements it
/// over its settings store; every change goes through the same validation
/// and side effects as the UI's.
#[async_trait]
pub trait SettingsHost: Send + Sync + 'static {
    /// Runs an action only from the trusted settings scene.
    async fn action(&self, _key: &str) -> ApiResult<()> {
        Err(crate::studio::ApiError::unavailable(""))
    }
    /// The document now (dynamic options resolved).
    async fn document(&self) -> Document;
    /// Validates and applies `patch` atomically for `actor`. `Err` only
    /// when the change could not be saved.
    async fn update(&self, patch: Map<String, Value>, actor: Actor) -> ApiResult<PatchOutcome>;
}

/// A view of the assistant the in-app assistant can open (`AssistantView`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum View {
    /// The assistant's settings.
    Settings,
    /// The written transcript of the conversation.
    Transcript,
    /// The voice-only stage.
    Voice,
}

/// The app's window, for `show_view`. Only the in-app assistant has one.
pub trait ViewHost: Send + Sync + 'static {
    fn show_view(&self, view: View) -> ApiResult<()>;
}

/// A settings host over a fixed document, kept in memory: for tests and
/// the `serve` example. Same checks and all-or-nothing rule as the app.
pub struct MemorySettings {
    doc: std::sync::Mutex<Document>,
    /// Patches applied.
    pub updates: std::sync::atomic::AtomicUsize,
}

impl MemorySettings {
    pub fn new(doc: Document) -> Self {
        Self {
            doc: std::sync::Mutex::new(doc),
            updates: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Document> {
        self.doc.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A small document with settings of each kind and both permissions.
    pub fn sample() -> Document {
        let e = |key: &str, who: Who, descriptor: Descriptor, value: Value| Entry {
            key: key.into(),
            label_key: format!("settings.{key}"),
            label: key.into(),
            help_key: None,
            help: None,
            descriptor,
            value,
            writable: true,
            reason: None,
            who,
            confirm: None,
        };
        let opt = |v: &str, who: Who| {
            let mut o = OptionDesc::new(Some(v), None, v);
            o.who = who;
            o
        };
        let enum_of = |options: Vec<OptionDesc>| Descriptor::Enum {
            options,
            style: EnumStyle::Select,
        };
        Document {
            version: DOCUMENT_VERSION,
            revision: 1,
            sections: vec![Section {
                group: None,
                advanced: false,
                advanced_keys: Vec::new(),
                id: "assistant".into(),
                label_key: "settings.section.assistant".into(),
                label: "Assistant".into(),
                icon: None,
                settings: vec![
                    e(
                        "assistant.speak",
                        Who::UserAndAssistant,
                        Descriptor::Boolean,
                        Value::Bool(true),
                    ),
                    e(
                        "assistant.provider",
                        Who::UserAndAssistant,
                        enum_of(vec![
                            opt("local", Who::UserAndAssistant),
                            opt("anthropic", Who::User),
                        ]),
                        Value::from("local"),
                    ),
                    e(
                        "handsFree.responsiveness",
                        Who::UserAndAssistant,
                        enum_of(vec![
                            opt("quick", Who::UserAndAssistant),
                            opt("balanced", Who::UserAndAssistant),
                            opt("patient", Who::UserAndAssistant),
                        ]),
                        Value::from("balanced"),
                    ),
                    e(
                        "assistant.anthropic.apiKey",
                        Who::User,
                        Descriptor::Secret {
                            set: true,
                            hint: Some("sk-ant-…1234".into()),
                        },
                        Value::Null,
                    ),
                    e(
                        "localApi.port",
                        Who::User,
                        Descriptor::Integer {
                            min: 1024,
                            max: 65535,
                            step: 1,
                            unit: None,
                        },
                        Value::from(47615),
                    ),
                    e(
                        "localApi.regenerateToken",
                        Who::User,
                        Descriptor::Action,
                        Value::Null,
                    ),
                    // The owner's: the name, the print's presence, the
                    // voice filter (all the user's only).
                    e(
                        "owner.name",
                        Who::User,
                        Descriptor::String {
                            max_length: 40,
                            pattern: None,
                            suggestions: Vec::new(),
                            placeholder: None,
                        },
                        Value::from("John"),
                    ),
                    e(
                        "owner.voicePrint",
                        Who::User,
                        enum_of(vec![opt("present", Who::User), opt("absent", Who::User)]),
                        Value::from("present"),
                    ),
                    e(
                        "owner.voiceGate",
                        Who::User,
                        Descriptor::Boolean,
                        Value::Bool(true),
                    ),
                ],
            }],
        }
    }

    pub fn value(&self, key: &str) -> Value {
        self.lock()
            .entry(key)
            .map(|e| e.value.clone())
            .unwrap_or(Value::Null)
    }
}

#[async_trait]
impl SettingsHost for MemorySettings {
    async fn document(&self) -> Document {
        self.lock().clone()
    }

    async fn update(&self, patch: Map<String, Value>, actor: Actor) -> ApiResult<PatchOutcome> {
        let mut doc = self.lock();
        let mut results = BTreeMap::new();
        let mut accepted = Vec::new();
        for (key, value) in &patch {
            match doc.entry(key) {
                None => {
                    results.insert(
                        key.clone(),
                        KeyResult::failed(KeyCode::UnknownKey, format!("unknown setting {key}")),
                    );
                }
                Some(e) => match check(e, value, actor) {
                    Ok(v) => {
                        results.insert(key.clone(), KeyResult::ok());
                        accepted.push((key.clone(), v));
                    }
                    Err((code, m)) => {
                        results.insert(key.clone(), KeyResult::failed(code, m));
                    }
                },
            }
        }
        let applied = results.values().all(|r| r.ok);
        if applied {
            for (key, v) in accepted {
                for s in doc.sections.iter_mut() {
                    for e in s.settings.iter_mut().filter(|e| e.key == key) {
                        if let Descriptor::Secret { set, hint } = &mut e.descriptor {
                            *set = !v.is_null();
                            *hint = v.as_str().map(|_| "••••".to_string());
                        } else {
                            e.value = v.clone();
                        }
                    }
                }
            }
            doc.revision += 1;
            self.updates
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        } else {
            for r in results.values_mut().filter(|r| r.ok) {
                *r = KeyResult::failed(KeyCode::NotApplied, "another change was refused");
            }
        }
        Ok(PatchOutcome {
            applied,
            results,
            document: doc.clone(),
        })
    }
}

/// A [`ViewHost`] that remembers what it was asked to show.
#[derive(Default)]
pub struct RecordedViews(pub std::sync::Mutex<Vec<View>>);

impl ViewHost for RecordedViews {
    fn show_view(&self, view: View) -> ApiResult<()> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(view);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn entry(key: &str, who: Who, descriptor: Descriptor, value: Value) -> Entry {
        Entry {
            key: key.into(),
            label_key: format!("settings.{key}"),
            label: key.into(),
            help_key: None,
            help: None,
            descriptor,
            value,
            writable: true,
            reason: None,
            who,
            confirm: None,
        }
    }

    #[test]
    fn permission_comes_first() {
        let e = entry(
            "assistant.anthropic.apiKey",
            Who::User,
            Descriptor::Secret {
                set: false,
                hint: None,
            },
            Value::Null,
        );
        let (code, msg) = check(&e, &Value::from("sk-x"), Actor::Assistant).unwrap_err();
        assert_eq!(code, KeyCode::Forbidden);
        assert!(msg.contains("assistant.anthropic.apiKey") && msg.contains("user"));
        assert_eq!(
            check(&e, &Value::from(" sk-x "), Actor::User),
            Ok(Value::from("sk-x"))
        );
        assert_eq!(check(&e, &Value::Null, Actor::User), Ok(Value::Null));
        assert!(check(&e, &Value::from("a b"), Actor::User).is_err());
        // Forbidden even when not writable: the agent learns who, not why.
        let mut e2 = e.clone();
        e2.writable = false;
        assert_eq!(
            check(&e2, &Value::Null, Actor::Assistant).unwrap_err().0,
            KeyCode::Forbidden
        );
    }

    #[test]
    fn values_are_checked_against_the_descriptor() {
        let b = entry(
            "a.b",
            Who::UserAndAssistant,
            Descriptor::Boolean,
            Value::Bool(true),
        );
        assert!(check(&b, &Value::Bool(false), Actor::Assistant).is_ok());
        assert_eq!(
            check(&b, &Value::from("yes"), Actor::Assistant)
                .unwrap_err()
                .0,
            KeyCode::Invalid
        );

        let mut local = OptionDesc::new(Some("local"), None, "Local");
        local.who = Who::UserAndAssistant;
        let mut hosted = OptionDesc::new(Some("anthropic"), None, "Claude");
        hosted.who = Who::User;
        let mut off = OptionDesc::new(Some("custom"), None, "Custom");
        off.disabled = true;
        off.reason = Some(Reason::new(
            "needs-base-url",
            "Enter the endpoint's URL first.",
        ));
        let p = entry(
            "assistant.provider",
            Who::UserAndAssistant,
            Descriptor::Enum {
                options: vec![local, hosted, off],
                style: EnumStyle::Select,
            },
            Value::from("local"),
        );
        assert!(check(&p, &Value::from("local"), Actor::Assistant).is_ok());
        assert_eq!(
            check(&p, &Value::from("anthropic"), Actor::Assistant)
                .unwrap_err()
                .0,
            KeyCode::Forbidden
        );
        assert!(check(&p, &Value::from("anthropic"), Actor::User).is_ok());
        let (code, msg) = check(&p, &Value::from("custom"), Actor::User).unwrap_err();
        assert_eq!(code, KeyCode::NotWritable);
        assert!(msg.contains("URL"));
        assert_eq!(
            check(&p, &Value::from("x"), Actor::User).unwrap_err().0,
            KeyCode::Invalid
        );
        assert_eq!(
            check(&p, &Value::Null, Actor::User).unwrap_err().0,
            KeyCode::Invalid
        );

        let port = entry(
            "localApi.port",
            Who::User,
            Descriptor::Integer {
                min: 1024,
                max: 65535,
                step: 1,
                unit: None,
            },
            Value::from(47615),
        );
        assert!(check(&port, &Value::from(50000), Actor::User).is_ok());
        for bad in [
            Value::from(80),
            Value::from(70000),
            Value::from(1.5),
            Value::from("1"),
        ] {
            assert_eq!(
                check(&port, &bad, Actor::User).unwrap_err().0,
                KeyCode::Invalid,
                "{bad}"
            );
        }

        let s = entry(
            "assistant.name",
            Who::UserAndAssistant,
            Descriptor::String {
                max_length: 5,
                pattern: None,
                suggestions: vec![],
                placeholder: None,
            },
            Value::from("Nova"),
        );
        assert_eq!(
            check(&s, &Value::from(" Ada "), Actor::Assistant),
            Ok(Value::from("Ada"))
        );
        assert!(
            check(&s, &Value::from("Novalis"), Actor::Assistant).is_err(),
            "too long"
        );
        assert!(check(&s, &Value::from("A\u{7}"), Actor::Assistant).is_err());

        let l = entry(
            "assistant.nameSpellings",
            Who::UserAndAssistant,
            Descriptor::StringList {
                max_items: 2,
                max_length: 4,
            },
            Value::Array(vec![]),
        );
        assert_eq!(
            check(&l, &serde_json::json!(["a", " a ", "", "b"]), Actor::User),
            Ok(serde_json::json!(["a", "b"]))
        );
        assert!(check(&l, &serde_json::json!(["a", "b", "c"]), Actor::User).is_err());
        assert!(check(&l, &serde_json::json!(["abcde"]), Actor::User).is_err());

        let act = entry("x.test", Who::User, Descriptor::Action, Value::Null);
        assert_eq!(
            check(&act, &Value::Null, Actor::User).unwrap_err().0,
            KeyCode::Invalid
        );

        let mut nw = b.clone();
        nw.writable = false;
        nw.reason = Some(Reason::new("no-voice", "No voice yet."));
        let (code, msg) = check(&nw, &Value::Bool(true), Actor::User).unwrap_err();
        assert_eq!(
            (code, msg.as_str()),
            (KeyCode::NotWritable, "a.b: No voice yet.")
        );
    }

    #[test]
    fn the_compact_form_has_no_secret_and_no_action() {
        let doc = Document {
            version: DOCUMENT_VERSION,
            revision: 3,
            sections: vec![Section {
                group: None,
                advanced: false,
                advanced_keys: Vec::new(),
                id: "s".into(),
                label_key: "s".into(),
                label: "S".into(),
                icon: None,
                settings: vec![
                    entry(
                        "k.apiKey",
                        Who::User,
                        Descriptor::Secret {
                            set: true,
                            hint: Some("sk-ant-…cret".into()),
                        },
                        Value::Null,
                    ),
                    entry("k.test", Who::User, Descriptor::Action, Value::Null),
                    entry(
                        "k.speak",
                        Who::UserAndAssistant,
                        Descriptor::Boolean,
                        Value::Bool(true),
                    ),
                    entry(
                        "k.port",
                        Who::User,
                        Descriptor::Integer {
                            min: 1,
                            max: 2,
                            step: 1,
                            unit: None,
                        },
                        Value::from(1),
                    ),
                ],
            }],
        };
        let v = compact(&doc);
        let text = v.to_string();
        assert!(!text.contains("apiKey") && !text.contains("sk-ant") && !text.contains("k.test"));
        let settings = v["settings"].as_array().unwrap();
        assert_eq!(settings.len(), 2);
        assert_eq!(settings[0]["you_may_change"], true);
        assert_eq!(settings[1]["only_the_user"], true);
        assert_eq!(settings[1]["you_may_change"], false);
    }

    #[test]
    fn shapes_match_api_ts() {
        let mut o = OptionDesc::new(
            None,
            Some("settings.assistant.voice.auto".into()),
            "Automatic",
        );
        o.group = Some("ZONOS3-Mini".into());
        let e = entry(
            "assistant.voice",
            Who::UserAndAssistant,
            Descriptor::Enum {
                options: vec![o],
                style: EnumStyle::Select,
            },
            Value::Null,
        );
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["descriptor"]["type"], "enum");
        assert_eq!(v["descriptor"]["style"], "select");
        assert_eq!(v["descriptor"]["options"][0]["value"], Value::Null);
        assert_eq!(
            v["descriptor"]["options"][0]["labelKey"],
            "settings.assistant.voice.auto"
        );
        assert_eq!(v["descriptor"]["options"][0]["who"], "user-and-assistant");
        assert_eq!(v["who"], "user-and-assistant");
        assert_eq!(v["labelKey"], "settings.assistant.voice");
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        for k in [
            "key",
            "labelKey",
            "label",
            "helpKey",
            "help",
            "descriptor",
            "value",
            "writable",
            "reason",
            "who",
            "confirm",
        ] {
            assert!(keys.contains(&k), "{k}");
        }
        let d = serde_json::to_value(Descriptor::StringList {
            max_items: 1,
            max_length: 2,
        })
        .unwrap();
        assert_eq!(
            d,
            serde_json::json!({"type": "string-list", "maxItems": 1, "maxLength": 2})
        );
        let d = serde_json::to_value(Descriptor::Secret {
            set: true,
            hint: None,
        })
        .unwrap();
        assert_eq!(
            d,
            serde_json::json!({"type": "secret", "set": true, "hint": null})
        );
        assert_eq!(
            serde_json::to_value(Descriptor::Boolean).unwrap(),
            serde_json::json!({"type": "boolean"})
        );
        assert_eq!(
            serde_json::to_value(KeyCode::NotWritable).unwrap(),
            "not-writable"
        );
        assert_eq!(
            serde_json::to_value(View::Transcript).unwrap(),
            "transcript"
        );
    }
}
