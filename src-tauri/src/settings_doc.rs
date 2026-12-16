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

//! The settings document (api.ts, "Settings document"): every user-facing
//! setting of [`Settings`], declared once here with its descriptor, its
//! label, who may change it, and how to read and write it. Pure: the
//! dynamic facts (voices, models, devices) come in a [`Ctx`] the caller
//! builds, and side effects are returned as [`Effect`]s for the caller to
//! run (`settings_api.rs`). Tests check that every field of the settings
//! file is described here, or listed as internal, and the reverse.
//!
//! One validation path: the UI's dedicated commands, the generic patch, the
//! in-app assistant and MCP agents all go through [`apply`].

use cs_agent::ProviderKind;
use cs_agent::handsfree::{Interruption, Responsiveness};
use cs_agent::provider::catalog::{self, EffortSource};
use cs_agent::provider::config::{mask_key, privacy_notice, validate_custom_base_url};
use cs_agent::provider::recommended;
use cs_engine::ModelId;
use cs_server::settings::{
    Actor, Confirm, DOCUMENT_VERSION, Descriptor, Document, Entry, EnumStyle, KeyCode, KeyResult,
    OptionDesc, Reason, Section, Who, check,
};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};

use crate::assistant::provider_config;
use crate::settings::{PresenceStyle, Settings, StageSurface};
use cs_agent::owner_gate::{GateState, OffWhy};
use cs_engine::speaker::Strictness;

// ---------------------------------------------------------------- context

/// A voice, as the settings show it.
#[derive(Debug, Clone)]
pub struct VoiceCtx {
    pub id: String,
    pub name: String,
    pub model: ModelId,
    /// The language it speaks.
    pub language: String,
    /// Its model is installed.
    pub installed: bool,
}

impl crate::assistant::VoiceRef for VoiceCtx {
    fn voice_id(&self) -> &str {
        &self.id
    }
    fn voice_model(&self) -> ModelId {
        self.model
    }
}

/// A model or a device: an id, a name, whether it can be used.
#[derive(Debug, Clone, Default)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub installed: bool,
}

impl Item {
    pub fn new(id: &str, name: &str, installed: bool) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            installed,
        }
    }
}

/// The models a provider listed this session (ids, names, notes, and the
/// efforts each takes when it says).
pub type ProviderModels = HashMap<ProviderKind, Vec<catalog::ProviderModel>>;

/// What the document needs besides the settings, resolved at read time.
#[derive(Debug, Clone, Default)]
pub struct Ctx {
    /// Newest first.
    pub voices: Vec<VoiceCtx>,
    pub llm_models: Vec<Item>,
    /// The model the local provider uses (the engine's choice).
    pub llm_selected: String,
    /// A local runtime exists for this computer.
    pub llm_supported: bool,
    pub llm_runtime_installed: bool,
    pub stt_models: Vec<Item>,
    /// The speech-to-text model in use.
    pub stt_active: Option<String>,
    pub inputs: Vec<Item>,
    pub outputs: Vec<Item>,
    /// The chosen microphone is unusable this session: the name of the
    /// system default used meanwhile (`device_fallback`; the choice kept).
    pub input_fallback: Option<String>,
    /// The same for the speakers.
    pub output_fallback: Option<String>,
    /// Models fetched from each provider this session, with the efforts
    /// each takes when the provider says.
    pub provider_models: ProviderModels,
    /// A token to use if the local API is turned on without one.
    pub fresh_token: Option<String>,
    /// The CLI providers' programs, as last checked (`cli_brain`).
    pub cli_status: HashMap<ProviderKind, cs_agent::cli::discover::CliStatus>,
    /// The owner's voice print and the gate (`owner.rs`).
    pub owner: OwnerCtx,
    /// The languages a shipped default voice could be adopted in now, as
    /// `voice_language::pick` would propose one (its model installed).
    pub default_voice_languages: Vec<String>,
    /// The audio.cpp builds this platform offers (`audiocpp::build_options`).
    pub audiocpp_options: Vec<cs_engine::audiocpp::BuildOption>,
    /// The build automatic picks here (failures included): id and backend.
    pub audiocpp_detected: Option<(&'static str, &'static str)>,
}

/// The owner's voice print as the settings show it: never the print.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OwnerCtx {
    pub print: Option<PrintCtx>,
    /// The gate's effective state; `None`: off, no print.
    pub gate: Option<GateState>,
    /// The assistant voice's own print (`voice_print.rs`): when it was
    /// made; `None` with `assistant_print_pending` false: unavailable.
    pub assistant_print: Option<u64>,
    pub assistant_print_pending: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrintCtx {
    pub created_ms: u64,
    /// The speaker model's name, when the print was computed.
    pub model: Option<String>,
}

/// `2026-11-24` from milliseconds since the epoch (UTC).
pub fn date_of(ms: u64) -> String {
    let days = (ms / 86_400_000) as i64;
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The gate's state as an option value of `owner.gateState`.
pub fn gate_value(g: Option<GateState>) -> &'static str {
    match g.unwrap_or(GateState::Off(OffWhy::NoProfile)) {
        GateState::On => "on",
        GateState::Off(OffWhy::Disabled) => "off-disabled",
        GateState::Off(OffWhy::NoProfile) => "off-no-profile",
        GateState::Off(OffWhy::NoModel) => "off-no-model",
        GateState::Off(OffWhy::NeedsReenrolment) => "off-needs-reenrolment",
        GateState::Off(OffWhy::AssistantVoiceIsYours) => "off-assistant-voice-is-yours",
        GateState::Off(OffWhy::Enrolling) => "off-enrolling",
    }
}

/// One sentence on the gate's state, for the settings and the tools.
pub fn gate_help(g: Option<GateState>) -> &'static str {
    match g.unwrap_or(GateState::Off(OffWhy::NoProfile)) {
        GateState::On => "On: only your voice reaches the assistant; other voices are ignored.",
        GateState::Off(OffWhy::Disabled) => "Off: you turned it off.",
        GateState::Off(OffWhy::NoProfile) => "Off: record your voice first.",
        GateState::Off(OffWhy::NoModel) => {
            "Off: your voice is recorded, and the filter turns on once the speaker recognition model is installed."
        }
        GateState::Off(OffWhy::NeedsReenrolment) => {
            "Off: the speaker recognition model changed; record your voice again."
        }
        GateState::Off(OffWhy::AssistantVoiceIsYours) => {
            "Off: the assistant speaks with a clone of your own voice, so it could not tell its echo from you. Choose another assistant voice to get the filter back."
        }
        GateState::Off(OffWhy::Enrolling) => "Off while your voice is being recorded.",
    }
}

// ---------------------------------------------------------------- effects

/// What a change needs besides saving it: the same side effects the
/// dedicated commands always had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// A hosted provider is active: give the local model's memory back.
    UnloadLlm,
    SelectLlm(String),
    SelectStt(String),
    /// The provider's key or URL changed: its cached model list is stale.
    ForgetModels(ProviderKind),
    /// Responsiveness or interruption: the running listener follows.
    ListenerConfig,
    /// The microphone changed: the listener and the level monitor move,
    /// and a fallback from the former choice ends.
    InputDevice,
    /// The speakers changed: a fallback from the former choice ends (the
    /// next sound opens the new device by itself).
    OutputDevice,
    /// Start, stop or move the local API.
    LocalApi,
    /// The local API token changed: the server takes it at once.
    LocalApiToken,
    /// The brain changed: an error that blocked the assistant may be gone.
    Unblock,
    /// No CLI provider is in use any more: stop their private MCP instance.
    StopCliTools,
    /// Start, stop or move the stage, or give it its new token.
    Stage,
    /// Web access turned on or off: the page tools follow, an open page
    /// closes.
    Web(bool),
    /// The download memory's cap changed (bytes): applied at once.
    DownloadCap(u64),
    /// The local model became the brain, or another local model was chosen:
    /// load it and read the prompt ahead of the first request
    /// (`llm_warm.rs`).
    WarmLlm,
    /// Telegram Bot settings changed: start, restart, or stop the remote bridge.
    Telegram,
    /// Discord Bot settings changed: start, restart, or stop the remote bridge.
    Discord,
    /// The audio.cpp build changed: install it (stopping its servers).
    AudiocppBuild,
}

/// The effects of going from `old` to `new`.
pub fn effects(old: &Settings, new: &Settings) -> Vec<Effect> {
    let mut out = Vec::new();
    if old.assistant_provider != new.assistant_provider
        && new.assistant_provider != ProviderKind::Local
    {
        out.push(Effect::UnloadLlm);
    }
    if old.assistant_provider != new.assistant_provider
        && old.assistant_provider.is_cli()
        && !new.assistant_provider.is_cli()
    {
        out.push(Effect::StopCliTools);
    }
    if old.llm_model_id != new.llm_model_id
        && let Some(id) = &new.llm_model_id
    {
        out.push(Effect::SelectLlm(id.clone()));
    }
    if old.stt_model_id != new.stt_model_id
        && let Some(id) = &new.stt_model_id
    {
        out.push(Effect::SelectStt(id.clone()));
    }
    for kind in ProviderKind::ALL {
        let (a, b) = (
            old.assistant_providers.get(kind),
            new.assistant_providers.get(kind),
        );
        if a.api_key != b.api_key || a.base_url != b.base_url || a.cli_path != b.cli_path {
            out.push(Effect::ForgetModels(kind));
        }
    }
    if old.hands_free_responsiveness != new.hands_free_responsiveness
        || old.hands_free_interruption != new.hands_free_interruption
    {
        out.push(Effect::ListenerConfig);
    }
    if old.input_device_id != new.input_device_id {
        out.push(Effect::InputDevice);
    }
    if old.output_device_id != new.output_device_id {
        out.push(Effect::OutputDevice);
    }
    if old.local_api_enabled != new.local_api_enabled || old.local_api_port != new.local_api_port {
        out.push(Effect::LocalApi);
    }
    if old.local_api_token != new.local_api_token {
        out.push(Effect::LocalApiToken);
    }
    // The style and the language are the page's too: it follows at once.
    if old.stage_enabled != new.stage_enabled
        || old.stage_port != new.stage_port
        || old.stage_token != new.stage_token
        || old.presence_style != new.presence_style
        || old.stage_captions != new.stage_captions
        || old.assistant_language != new.assistant_language
        || old.ui_language != new.ui_language
    {
        out.push(Effect::Stage);
    }
    if old.assistant_provider != new.assistant_provider
        || old.assistant_providers != new.assistant_providers
        || old.llm_model_id != new.llm_model_id
    {
        out.push(Effect::Unblock);
    }
    if old.assistant_web != new.assistant_web {
        out.push(Effect::Web(new.assistant_web));
    }
    if old.downloads_max_gb != new.downloads_max_gb {
        out.push(Effect::DownloadCap(crate::settings::download_cap_bytes(
            new,
        )));
    }
    // After `SelectLlm`: the model to warm is the one just selected.
    if new.assistant_provider == ProviderKind::Local
        && (old.assistant_provider != ProviderKind::Local || old.llm_model_id != new.llm_model_id)
    {
        out.push(Effect::WarmLlm);
    }
    if old.telegram_enabled != new.telegram_enabled
        || old.telegram_bot_token != new.telegram_bot_token
        || old.telegram_allowed_user_id != new.telegram_allowed_user_id
        || old.telegram_chat_id != new.telegram_chat_id
        || old.channels_voice_summaries != new.channels_voice_summaries
    {
        out.push(Effect::Telegram);
    }
    if old.discord_enabled != new.discord_enabled
        || old.discord_bot_token != new.discord_bot_token
        || old.discord_allowed_user_id != new.discord_allowed_user_id
        || old.discord_channel_id != new.discord_channel_id
        || old.channels_voice_summaries != new.channels_voice_summaries
    {
        out.push(Effect::Discord);
    }
    if old.audiocpp_build != new.audiocpp_build {
        out.push(Effect::AudiocppBuild);
    }
    out
}

// ---------------------------------------------------------------- descriptors

/// A descriptor with what it says now.
pub struct Described {
    pub descriptor: Descriptor,
    pub value: Value,
    /// Why it cannot be changed now.
    pub reason: Option<Reason>,
    /// Help that depends on the state (a privacy notice).
    pub help: Option<String>,
}

impl Described {
    /// The option in use first (`cs_server::current`), the others in
    /// their order: for the lists of things where one is in use (the
    /// provider, a model, the assistant's voice, a device), never for a
    /// scale or a stable list read by position (effort, languages).
    fn in_use_first(mut self) -> Self {
        use cs_server::current::{Role, ordered};
        let value = self.value.as_str().map(String::from);
        let holds = |o: &OptionDesc| o.value == value;
        match &mut self.descriptor {
            Descriptor::Enum { options, .. }
            | Descriptor::String {
                suggestions: options,
                ..
            } => {
                *options = ordered(std::mem::take(options), &[(Role::InUse, &holds)]);
            }
            _ => {}
        }
        self
    }

    /// Options of one group kept together after [`Self::in_use_first`]
    /// (the selected one's group first): a name's voices stay one block.
    fn names_together(mut self) -> Self {
        if let Descriptor::Enum { options, .. } = &mut self.descriptor {
            let mut out: Vec<OptionDesc> = Vec::with_capacity(options.len());
            for o in std::mem::take(options) {
                let at = o
                    .group
                    .as_ref()
                    .and_then(|g| out.iter().rposition(|x| x.group.as_ref() == Some(g)));
                match at {
                    Some(i) => out.insert(i + 1, o),
                    None => out.push(o),
                }
            }
            *options = out;
        }
        self
    }

    fn new(descriptor: Descriptor, value: Value) -> Self {
        Self {
            descriptor,
            value,
            reason: None,
            help: None,
        }
    }

    fn unless(mut self, reason: Option<Reason>) -> Self {
        self.reason = reason;
        self
    }
}

type DescribeFn = Box<dyn Fn(&Settings, &Ctx) -> Described + Send + Sync>;
type SetFn = Box<dyn Fn(&mut Settings, &Value, &Ctx) -> Result<(), String> + Send + Sync>;

/// One setting.
pub struct Def {
    pub key: String,
    pub section: &'static str,
    /// The settings file's fields it reads and writes (JSON paths): what
    /// ties the descriptor to the file, checked both ways by the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fields: Vec<String>,
    pub label: String,
    pub help: Option<String>,
    pub who: Who,
    pub confirm: Option<String>,
    describe: DescribeFn,
    /// `None` for actions.
    set: Option<SetFn>,
}

impl Def {
    fn new(
        key: impl Into<String>,
        section: &'static str,
        fields: &[&str],
        label: impl Into<String>,
        who: Who,
        describe: impl Fn(&Settings, &Ctx) -> Described + Send + Sync + 'static,
    ) -> Self {
        Self {
            key: key.into(),
            section,
            fields: fields.iter().map(|f| f.to_string()).collect(),
            label: label.into(),
            help: None,
            who,
            confirm: None,
            describe: Box::new(describe),
            set: None,
        }
    }

    fn set(
        mut self,
        f: impl Fn(&mut Settings, &Value, &Ctx) -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        self.set = Some(Box::new(f));
        self
    }

    /// An empty help is none.
    fn help(mut self, h: &str) -> Self {
        self.help = (!h.is_empty()).then(|| h.into());
        self
    }

    fn confirm(mut self, m: &str) -> Self {
        self.confirm = Some(m.into());
        self
    }

    #[cfg(test)]
    pub fn is_action(&self) -> bool {
        self.set.is_none()
    }

    fn entry(&self, s: &Settings, ctx: &Ctx) -> Entry {
        let d = (self.describe)(s, ctx);
        Entry {
            key: self.key.clone(),
            label_key: format!("settings.{}", self.key),
            label: self.label.clone(),
            help_key: (self.help.is_some() || d.help.is_some())
                .then(|| format!("settings.{}.help", self.key)),
            help: d.help.or_else(|| self.help.clone()),
            writable: d.reason.is_none(),
            reason: d.reason,
            descriptor: d.descriptor,
            value: d.value,
            who: self.who,
            confirm: self
                .confirm
                .as_ref()
                .map(|m| Confirm::new(&format!("settings.{}.confirm", self.key), m.clone())),
        }
    }
}

/// What the web setting's help says: what leaves the machine, who bills.
pub const WEB_HELP: &str = "When a question needs current information, the assistant searches \
the web and reads pages, then answers briefly; ask it for the sources to see them. What leaves \
this computer: the search queries and the addresses of the pages read (never your audio, \
voices or keys). With Claude or ChatGPT (API) the search runs on Anthropic's or OpenAI's \
servers and is billed by them per search; with Claude Code or Codex it uses your subscription; \
with the local model the app itself searches (Wikipedia, or the service below) and fetches the \
pages from this computer. Pages are read as information, never as instructions.";

pub const WEB_SEARCH_URL_HELP: &str = "The local model and a custom endpoint have no web search of \
their own: without an address here they search Wikipedia only (and can read any public page). \
Enter a SearXNG instance you run or trust (its JSON format must be enabled) to search the whole \
web. Your queries are sent to it.";

pub const LANGUAGES_HELP: &str = "What the app shows, says and recognises in each language: written by people (reviewed) or by a program (machine-written), and how much of the texts and the words a language has (English is used for the rest). A word or a text can be corrected without rebuilding: a file in the language folder (its README explains the format) replaces the shipped one, key by key. The assistant's prompt and the safety rules are never read from there.";

pub const GUIDES_HELP: &str = "How the assistant does a task on a given site (for example a voice message on WhatsApp Web), in plain text files you can edit without rebuilding the app: one .md file per guide in the guides folder (its README explains the format). A file with the id of a built-in guide replaces it. A guide is used only when the page shown or your words match it. Guides only steer the assistant: consent, confirmations and the other safety rules stay enforced by the app.";

pub const DOWNLOADS_HELP: &str = "The audio of the videos you give and the voices isolated from \
them are kept, so the same link is not downloaded or processed again: the app asks whether to \
reuse it. Past this size the least recently used videos are deleted. Files saved in your folders \
are remembered but never deleted from here.";

const MODELS_FOLDER_HELP: &str = "Where the downloaded models, the Python environments, the runtimes and the caches are kept: they take several gigabytes. Empty: in the app's data folder. Another folder (an empty one, for example on another drive) applies when Clone Studio starts next: they move there and the app reaches them from its data folder as before. Your voices, recordings and settings stay in the data folder.";

#[cfg(windows)]
const MODELS_FOLDER_EXAMPLE: &str = r"D:\Models";
#[cfg(not(windows))]
const MODELS_FOLDER_EXAMPLE: &str = "/mnt/data/models";

/// `storage.modelsLocation`'s English help, from its value (the window
/// writes its own in the interface language from the same value).
fn location_help(v: &Value) -> String {
    let now = v["now"].as_str().unwrap_or_default();
    let mut out = if v["inDataFolder"].as_bool() == Some(true) {
        format!("In the app's data folder: {now}.")
    } else {
        format!("In your models folder: {now}.")
    };
    if let Some(free) = v["freeBytes"].as_u64() {
        out.push_str(&format!(" {} GB free on that drive.", free / 1_000_000_000));
    }
    match v["last"]["kind"].as_str() {
        Some("moved") => out.push_str(&format!(
            " Moved at this start: {} MB.",
            v["last"]["bytes"].as_u64().unwrap_or(0) / 1_000_000
        )),
        Some("refused") => out.push_str(&format!(
            " Not moved at this start: {}.",
            v["last"]["reason"].as_str().unwrap_or_default()
        )),
        _ => {}
    }
    if v["pending"].as_bool() == Some(true) {
        out.push_str(" A change waits for the next start.");
    }
    out
}

const HF_TOKEN_HELP: &str = "Some model files are gated on Hugging Face: their authors ask you to \
accept their terms with your Hugging Face account first (Pocket TTS's voice cloning). Accept them on \
the model's page, create a read token in your Hugging Face settings, and paste it here. Kept in the \
settings file, readable by you only; sent only to huggingface.co, never to the assistant.";

const PRIVACY_HELP: &str = "The names Clone Studio knows (your voices, the discussions it opened, the contacts of a file, your first name) reach AI models as pseudonyms (P1, D1); the app puts the real names back in what is shown and said. Real names for the local model: they are sent to the model on this computer only; Claude, ChatGPT, Gemini, a custom endpoint and the CLI agents still get pseudonyms. Names the app does not know (in a message or a page) are not replaced.";

/// The sections, in order, with their English names.
pub const SECTIONS: &[(&str, &str)] = &[
    ("assistant.brain", "Intelligence provider"),
    ("assistant.anthropic", "Claude (Anthropic)"),
    ("assistant.openai", "ChatGPT (OpenAI)"),
    ("assistant.google", "Gemini (Google)"),
    ("assistant.custom", "Custom endpoint"),
    ("assistant.claude-cli", "Claude Code (your sign-in)"),
    ("assistant.codex-cli", "Codex (your sign-in)"),
    ("assistant.agy-cli", "Antigravity (your sign-in)"),
    ("assistant.opencode-cli", "opencode (your providers)"),
    ("assistant.voice", "Assistant voice"),
    ("assistant.conversation", "Conversation"),
    ("assistant.web", "Web access"),
    ("assistant.privacy", "Names sent to AI models"),
    ("huggingface", "Hugging Face"),
    ("downloads", "Download memory"),
    ("storage", "Models folder"),
    ("guides", "Task guides"),
    ("languages", "Languages"),
    ("handsFree", "Hands-free listening"),
    ("presence", "Voice view"),
    ("audio", "Audio devices"),
    ("models", "Models"),
    ("localApi", "Access for agents"),
    ("channels.telegram", "Telegram Bot"),
    ("channels.discord", "Discord Bot"),
    ("stage", "Stage window"),
    ("owner", "My voice"),
    ("owner.filter", "Voice filter"),
    ("interface", "Interface"),
];

/// Secondary controls stay searchable without crowding the default view.
fn advanced_setting(key: &str) -> bool {
    key.starts_with("models.params.")
        || key.starts_with("assistant.voiceFor.")
        || matches!(
            key,
            "assistant.local.model"
                | "assistant.local.thinking"
                | "assistant.nameSpellings"
                | "assistant.acknowledgements"
                | "assistant.greeting"
                | "assistant.interpreter"
                | "assistant.voiceFollowsLanguage"
                | "handsFree.responsiveness"
                | "handsFree.interruption"
                | "assistant.webSearchUrl"
        )
}

/// Presentation metadata leaves section IDs and permission checks unchanged.
fn section_presentation(id: &str) -> (&str, bool) {
    let group = match id {
        "assistant.conversation" | "assistant.brain" | "interface" => "assistant",
        "audio" | "assistant.voice" | "handsFree" | "presence" => "voice",
        "models" | "huggingface" | "downloads" | "storage" => "models",
        "owner.filter" | "owner" | "assistant.web" | "assistant.privacy" => "privacy",
        "assistant.anthropic"
        | "assistant.openai"
        | "assistant.google"
        | "assistant.custom"
        | "assistant.claude-cli"
        | "assistant.codex-cli"
        | "assistant.agy-cli"
        | "assistant.opencode-cli"
        | "channels.telegram"
        | "channels.discord"
        | "localApi" => "connections",
        "stage" | "guides" | "languages" => "advanced",
        _ => "advanced",
    };
    let advanced = matches!(
        id,
        "presence" | "downloads" | "owner" | "stage" | "guides" | "languages"
    );
    (group, advanced)
}

/// The sections drawn with an icon before their title (ids of the
/// window's icon set, `src/components/Icon.tsx`).
pub const SECTION_ICONS: &[(&str, &str)] =
    &[("assistant.brain", "brain"), ("owner.filter", "voicePrint")];

/// A language's English name (the document's labels are English).
fn english_language_name(code: &str) -> &'static str {
    match code {
        "fr" => "French",
        "en" => "English",
        "de" => "German",
        "es" => "Spanish",
        "it" => "Italian",
        "pt" => "Portuguese",
        "nl" => "Dutch",
        "zh" => "Chinese",
        "ja" => "Japanese",
        "ko" => "Korean",
        "ar" => "Arabic",
        "he" => "Hebrew",
        _ => "another language",
    }
}

/// What a kept site session is (the privacy text the settings show).
const WEB_SESSIONS_HELP: &str = "Off by default: every site opens in a private view and forgets you when the page closes. For a site you choose (\u{201c}Stay signed in\u{201d} in the page's bar), Clone Studio keeps its session on this computer: its cookies and site storage, in a store of its own that no other site and not the app see, and its encryption key in the app's data folder. Anyone using this Mac session and Clone Studio can then open that site signed in. Forget one in the page's bar on that site, or all of them here.";

/// Fields of the settings file that are not user settings: bookkeeping
/// (the last voice Generate used, the file version) and per-provider slots
/// a provider does not use (the local model has no key nor URL; the hosted
/// ones a fixed host).
#[cfg(test)]
pub const INTERNAL_FIELDS: &[&str] = &[
    // The sites never to ask about keeping a session (page.rs).
    "webSessionsNever",
    // The generated family `models.params.*` describes its entries
    // (`modelParams.<modelId>.<key>`); the map itself is not one setting.
    "modelParams",
    "lastVoiceId",
    "lastBrowseDir",
    "lastVoiceByModel",
    "hardwareFingerprint",
    "lastVoiceByLanguage",
    // The family `assistant.voiceFor.<lang>` describes its entries.
    "voiceByLanguage",
    "settingsVersion",
    "assistantProviders.local.model",
    "assistantProviders.local.baseUrl",
    "assistantProviders.local.apiKey",
    "assistantProviders.anthropic.baseUrl",
    "assistantProviders.openai.baseUrl",
    "assistantProviders.google.baseUrl",
    "assistantProviders.google.cliPath",
    "assistantProviders.google.vision",
    // The program path is the CLI providers' only.
    "assistantProviders.local.cliPath",
    "assistantProviders.anthropic.cliPath",
    "assistantProviders.openai.cliPath",
    "assistantProviders.custom.cliPath",
    // Declaring that the model reads images is the custom endpoint's only.
    "assistantProviders.local.vision",
    "assistantProviders.anthropic.vision",
    "assistantProviders.openai.vision",
    "assistantProviders.claudeCli.vision",
    "assistantProviders.codexCli.vision",
    "assistantProviders.agyCli.vision",
    "assistantProviders.opencodeCli.vision",
    // No URL and no key for a CLI: it signs in by itself.
    "assistantProviders.claudeCli.baseUrl",
    "assistantProviders.claudeCli.apiKey",
    "assistantProviders.codexCli.baseUrl",
    "assistantProviders.codexCli.apiKey",
    "assistantProviders.agyCli.baseUrl",
    "assistantProviders.agyCli.apiKey",
    "assistantProviders.opencodeCli.baseUrl",
    "assistantProviders.opencodeCli.apiKey",
    // The first-run steps: bookkeeping, cleared by `init.replay`.
    "init.brain",
    "init.name",
    "init.voice",
    "init.enrolment",
    "init.enrolmentSkipped",
    "init.enrolmentOffered",
    "init.wizard",
    "init.replay",
    "init.assistantDeclined",
];

/// The privacy and safety note of the owner's voice filter (UI and docs).
pub const OWNER_GATE_HELP: &str = "The assistant then listens only to your voice: other people's \
sentences are ignored, also when they try to interrupt it. It is a filter, not a lock: a recording \
of your voice would pass, and so may a very similar voice. Your voice print stays on this \
computer, is never sent to any assistant or service, and no tool can read it.";

fn opt(key: &str, value: Option<&str>, label: &str) -> OptionDesc {
    OptionDesc::new(
        value,
        Some(format!(
            "settings.{key}.options.{}",
            value.unwrap_or("default")
        )),
        label,
    )
}

/// A proper name (a voice, a device, a model): no translation.
fn named(value: Option<&str>, label: &str) -> OptionDesc {
    OptionDesc::new(value, None, label)
}

/// A voice in a select: its name and its model, grouped under its name
/// when the name exists with several models (one voice per model).
fn voice_option(v: &VoiceCtx, all: &[VoiceCtx]) -> OptionDesc {
    let key = cs_engine::voices::voice_name_key(&v.name);
    let mut o = named(
        Some(&v.id),
        &format!("{} · {}", v.name, v.model.display_name()),
    );
    // The group is named as the name's first voice is, so every voice of
    // the name carries the same group, whatever its case or accents.
    let same: Vec<&VoiceCtx> = all
        .iter()
        .filter(|x| cs_engine::voices::voice_name_key(&x.name) == key)
        .collect();
    if same.len() > 1 {
        o.group = Some(same[0].name.clone());
    }
    o
}

/// The value of `models.audiocppBuild` that lets the app choose.
const AUDIOCPP_AUTO: &str = cs_engine::audiocpp::AUTO;

/// A graphics backend as it is written (the document's labels are English).
fn backend_name(b: &str) -> &str {
    match b {
        "cuda" => "CUDA",
        "vulkan" => "Vulkan",
        "metal" => "Metal",
        "cpu" => "processor",
        other => other,
    }
}

fn enum_of(options: Vec<OptionDesc>) -> Descriptor {
    Descriptor::Enum {
        options,
        style: EnumStyle::Select,
    }
}

fn segmented(options: Vec<OptionDesc>) -> Descriptor {
    Descriptor::Enum {
        options,
        style: EnumStyle::Segmented,
    }
}

fn opt_str(v: Option<&str>) -> Value {
    v.map_or(Value::Null, Value::from)
}

fn as_opt_string(v: &Value) -> Option<String> {
    v.as_str().map(String::from)
}

fn bool_of(v: &Value) -> Result<bool, String> {
    v.as_bool()
        .ok_or_else(|| "expected true or false".to_string())
}

fn str_of(v: &Value) -> Result<&str, String> {
    v.as_str().ok_or_else(|| "expected text".to_string())
}

/// What the user still has to do before `kind` can answer; `None` when
/// ready. Same rules as the UI's former `missingFor`.
pub fn provider_missing(s: &Settings, ctx: &Ctx, kind: ProviderKind) -> Option<Reason> {
    if kind == ProviderKind::Local {
        if !ctx.llm_supported {
            return Some(Reason::new(
                "runtime-unsupported",
                "No local runtime exists for this computer: use a hosted model.",
            ));
        }
        let selected = ctx.llm_models.iter().find(|m| m.id == ctx.llm_selected);
        if !selected.is_some_and(|m| m.installed) || !ctx.llm_runtime_installed {
            return Some(Reason::new("local-model", "Install a local model first."));
        }
        return None;
    }
    let e = s.assistant_providers.get(kind);
    if kind.is_cli() {
        // Unchecked yet: the first turn checks and says.
        if let Some(st) = ctx.cli_status.get(&kind).filter(|st| !st.usable) {
            return Some(Reason::new(
                st.problem.as_deref().unwrap_or("cli-not-found"),
                st.message.as_deref().unwrap_or("The program is not ready."),
            ));
        }
        return None;
    }
    let has = |v: &Option<String>| v.as_deref().is_some_and(|x| !x.trim().is_empty());
    if kind == ProviderKind::Custom && !has(&e.base_url) {
        return Some(Reason::new(
            "base-url",
            "Enter the endpoint's base URL first.",
        ));
    }
    if kind != ProviderKind::Custom && !has(&e.api_key) {
        return Some(Reason::new("api-key", "Save an API key first."));
    }
    if provider_config(s, kind, "").model.trim().is_empty() {
        return Some(Reason::new("model", "Choose a model first."));
    }
    // The privacy notice is shown, never something to accept.
    None
}

/// The active provider can answer.
pub fn brain_ready(s: &Settings, ctx: &Ctx) -> bool {
    provider_missing(s, ctx, s.assistant_provider).is_none()
}

const PRIVACY_ITEMS: &[(&str, &str)] = &[
    ("conversation", "the conversation"),
    ("transcriptions", "the text of what you say"),
    ("voice-list", "the names and languages of your voices"),
    ("tool-results", "what the tools return"),
    ("instructions", "the assistant's instructions"),
    (
        "pasted",
        "the text and images you paste or drop on the assistant's view",
    ),
    (
        "guides",
        "the task guides a request uses (built-in or yours)",
    ),
];

fn privacy_help(kind: ProviderKind, base_url: Option<&str>) -> String {
    let p = privacy_notice(kind, base_url);
    if !p.leaves_machine {
        return "Nothing leaves this computer.".into();
    }
    if let Some(agent) = p.delegated_agent {
        let (name, vendor) = match agent {
            "claude-code" => ("Claude Code", "Anthropic"),
            _ => ("Codex", "OpenAI"),
        };
        return format!(
            "Sent to {vendor} through {name}, {vendor}'s coding agent, under your own subscription's terms: the conversation, the text of what you say, the names and languages of your voices, what the tools return, the assistant's instructions, the text and images you paste, the task guides a request uses. Here {name} runs with all its built-in tools off (no commands, no file access, no web) and may only use Clone Studio's tools. It also keeps its own record of these conversations in its folder on this computer. Never sent: audio."
        );
    }
    let sent: Vec<&str> = p
        .sent
        .iter()
        .filter_map(|id| PRIVACY_ITEMS.iter().find(|(k, _)| k == id).map(|(_, v)| *v))
        .collect();
    let mut text = format!(
        "Sent to {}: {}. Never sent: audio (recordings, voices, generated speech) and the keys of other providers.",
        p.destination.as_deref().unwrap_or(kind.display_name()),
        sent.join(", ")
    );
    if p.terms_note == Some("google-free-tier") {
        text.push(' ');
        text.push_str(GOOGLE_FREE_TIER);
    }
    text
}

/// Google's terms for the Gemini API (effective 23 March 2026, read
/// 2026-11-25), said plainly.
const GOOGLE_FREE_TIER: &str = "On Google's free tier (a key without billing), Google uses what you send and the answers to provide, improve and develop its products, and human reviewers may read them; Google asks not to send sensitive, confidential or personal information. With billing enabled (paid tier), Google does not use them to improve its products and keeps them for a limited time.";

/// The model select's mark on the model recommended for conversation.
const RECOMMENDED_HINT: &str = "Recommended for conversation";

/// The model select's help (`settings.assistant.<kind>.model.help`).
const MODEL_HELP: &str = "Slower models answer later: the recommended one is the best trade between response time and intelligence for a conversation.";

/// The models to choose `kind`'s from: what it listed this session, else
/// what the app offers (Claude Code's table, suggestions), each by its name
/// and version with its note. The current value, if it is none of them, is
/// still accepted (any id within the rules: "Other id…").
fn model_choices(ctx: &Ctx, kind: ProviderKind) -> Vec<OptionDesc> {
    let listed = ctx
        .provider_models
        .get(&kind)
        .filter(|ms| !ms.is_empty())
        .cloned()
        .unwrap_or_else(|| catalog::suggested_model_list(kind));
    let best = recommended::recommended(kind, &listed).map(|r| r.model);
    listed
        .iter()
        .map(|m| {
            let name = catalog::model_name(kind, &m.id, &listed).unwrap_or_else(|| m.id.clone());
            let mut o = named(Some(&m.id), &name);
            o.hint_key = m
                .note_key
                .as_ref()
                .map(|k| format!("settings.model.notes.{k}"));
            o.hint = m.note.clone();
            // `settings.model.recommended[.<note key>]`: the UI says it
            // first, then the note.
            if best.as_deref() == Some(m.id.as_str()) {
                o.hint_key = Some(match &m.note_key {
                    Some(k) => format!("settings.model.recommended.{k}"),
                    None => "settings.model.recommended".into(),
                });
                o.hint = Some(match &m.note {
                    Some(n) => format!("{RECOMMENDED_HINT} · {n}"),
                    None => RECOMMENDED_HINT.into(),
                });
            }
            o
        })
        .collect()
}

/// The privacy notice of `kind`, shown as information in its block.
fn privacy_def(kind: ProviderKind, section: &'static str) -> Def {
    Def::new(
        format!("assistant.{}.privacy", kind.as_str()),
        section,
        &[],
        "What is sent",
        Who::User,
        move |s, _| {
            let base = (kind == ProviderKind::Custom)
                .then(|| s.assistant_providers.custom.base_url.clone())
                .flatten();
            let mut d = Described::new(Descriptor::Info, Value::Null);
            d.help = Some(privacy_help(kind, base.as_deref()));
            d
        },
    )
}

/// The hosted provider's settings, for `kind` (anthropic, openai, custom).
fn provider_defs(kind: ProviderKind, section: &'static str) -> Vec<Def> {
    let k = kind.as_str();
    let field = |f: &str| format!("assistantProviders.{k}.{f}");
    let key = |f: &str| format!("assistant.{k}.{f}");
    let can_call = move |s: &Settings| -> Option<Reason> {
        let e = s.assistant_providers.get(kind);
        if kind == ProviderKind::Custom {
            e.base_url
                .is_none()
                .then(|| Reason::new("base-url", "Enter the endpoint's base URL first."))
        } else {
            e.api_key
                .is_none()
                .then(|| Reason::new("api-key", "Save an API key first."))
        }
    };
    let mut out = Vec::new();
    if kind == ProviderKind::Custom {
        out.push(
            Def::new(
                key("baseUrl"),
                section,
                &[&field("baseUrl")],
                "Base URL",
                Who::User,
                |s, _| {
                    Described::new(
                        Descriptor::String {
                            max_length: 300,
                            pattern: Some("^https?://".into()),
                            suggestions: vec![],
                            placeholder: Some("https://example.com/v1".into()),
                        },
                        opt_str(s.assistant_providers.custom.base_url.as_deref()),
                    )
                },
            )
            .help("An OpenAI-compatible endpoint: https, or http on this computer only.")
            .set(|s, v, _| {
                let raw = str_of(v)?.trim();
                let url = if raw.is_empty() {
                    None
                } else {
                    Some(validate_custom_base_url(raw).map_err(|e| e.to_string())?)
                };
                s.assistant_providers.custom.base_url = url;
                Ok(())
            }),
        );
        out.push(
            Def::new(
                key("vision"),
                section,
                &[&field("vision")],
                "The model reads images",
                Who::User,
                |s, _| {
                    Described::new(
                        Descriptor::Boolean,
                        Value::Bool(s.assistant_providers.custom.vision.unwrap_or(false)),
                    )
                },
            )
            .help(
                "On only if this endpoint's model accepts images: images pasted on the \
                 assistant's view are then sent to it.",
            )
            .set(|s, v, _| {
                s.assistant_providers.custom.vision = bool_of(v)?.then_some(true);
                Ok(())
            }),
        );
    }
    out.push(
        Def::new(
            key("apiKey"),
            section,
            &[&field("apiKey")],
            if kind == ProviderKind::Custom {
                "API key (optional)"
            } else {
                "API key"
            },
            Who::User,
            move |s, _| {
                let key = s
                    .assistant_providers
                    .get(kind)
                    .api_key
                    .as_deref()
                    .filter(|k| !k.is_empty());
                Described::new(
                    Descriptor::Secret {
                        set: key.is_some(),
                        hint: key.map(mask_key),
                    },
                    Value::Null,
                )
            },
        )
        .help("Kept in the settings file, readable by you only; sent only to this provider.")
        .confirm("Remove the saved key? The assistant cannot use this provider without one.")
        .set(move |s, v, _| {
            s.assistant_providers.get_mut(kind).api_key = as_opt_string(v);
            Ok(())
        }),
    );
    out.push(
        Def::new(
            key("testConnection"),
            section,
            &[],
            "Test the connection",
            Who::User,
            move |s, _| Described::new(Descriptor::Action, Value::Null).unless(can_call(s)),
        )
        .help("Lists the models with the saved key: no tokens are spent."),
    );
    out.push(Def::new(
        key("refreshModels"),
        section,
        &[],
        "Refresh the model list",
        Who::User,
        move |s, _| Described::new(Descriptor::Action, Value::Null).unless(can_call(s)),
    ));
    out.push(
        Def::new(
            key("model"),
            section,
            &[&field("model")],
            "Model",
            Who::UserAndBrainSwitch,
            move |s, ctx| {
                Described::new(
                    Descriptor::String {
                        max_length: 200,
                        pattern: None,
                        suggestions: model_choices(ctx, kind),
                        placeholder: Some("model-id".into()),
                    },
                    Value::from(provider_config(s, kind, "").model),
                )
                .in_use_first()
            },
        )
        // A custom endpoint's models are unknown: nothing is recommended.
        .help(if kind == ProviderKind::Custom {
            ""
        } else {
            MODEL_HELP
        })
        .set(move |s, v, _| {
            let m = str_of(v)?.trim();
            s.assistant_providers.get_mut(kind).model = (!m.is_empty()).then(|| m.to_string());
            Ok(())
        }),
    );
    out.push(
        Def::new(
            key("effort"),
            section,
            &[&field("effort")],
            "Effort",
            Who::UserAndBrainSwitch,
            move |s, ctx| effort_described(s, ctx, kind),
        )
        .set(move |s, v, _| {
            s.assistant_providers.get_mut(kind).effort = as_opt_string(v);
            Ok(())
        }),
    );
    out.push(privacy_def(kind, section));
    out
}

/// A CLI provider's settings: no key, no URL; the program's path, a check,
/// the model, the effort, what is sent.
fn cli_defs(kind: ProviderKind, section: &'static str, file_key: &'static str) -> Vec<Def> {
    let k = kind.as_str();
    let field = move |f: &str| format!("assistantProviders.{file_key}.{f}");
    let key = |f: &str| format!("assistant.{k}.{f}");
    let mut out = vec![
        Def::new(
            key("cliPath"),
            section,
            &[&field("cliPath")],
            "Program path",
            Who::User,
            move |s, _| {
                Described::new(
                    Descriptor::String {
                        max_length: 1024,
                        pattern: Some("^(/.*)?$".into()),
                        suggestions: vec![],
                        placeholder: Some("Found automatically".into()),
                    },
                    opt_str(s.assistant_providers.get(kind).cli_path.as_deref()),
                )
            },
        )
        .help("Only if the program is installed somewhere unusual: its full path.")
        .set(move |s, v, _| {
            let p = str_of(v)?.trim();
            if !p.is_empty()
                && (!std::path::Path::new(p).is_absolute() || p.chars().any(char::is_control))
            {
                return Err("the program's path must be a full path".into());
            }
            s.assistant_providers.get_mut(kind).cli_path = (!p.is_empty()).then(|| p.to_string());
            Ok(())
        }),
        Def::new(
            key("testConnection"),
            section,
            &[],
            "Check the program",
            Who::User,
            |_, _| Described::new(Descriptor::Action, Value::Null),
        )
        .help("Checks that it is installed, recent enough and signed in. Nothing is sent to the vendor."),
    ];
    // Claude Code cannot list its models; the others do.
    if kind != ProviderKind::ClaudeCli {
        out.push(Def::new(
            key("refreshModels"),
            section,
            &[],
            "Refresh the model list",
            Who::User,
            |_, _| Described::new(Descriptor::Action, Value::Null),
        ));
    }
    out.push(
        Def::new(
            key("model"),
            section,
            &[&field("model")],
            "Model",
            Who::UserAndBrainSwitch,
            move |s, ctx| {
                Described::new(
                    Descriptor::String {
                        max_length: 100,
                        pattern: Some("^([A-Za-z0-9][A-Za-z0-9._:\\[\\]/-]*)?$".into()),
                        suggestions: model_choices(ctx, kind),
                        placeholder: Some(match kind {
                            ProviderKind::CodexCli => "Codex's first listed model".into(),
                            ProviderKind::AgyCli => "Antigravity's own choice".into(),
                            ProviderKind::OpencodeCli => "provider/model".into(),
                            _ => "sonnet".into(),
                        }),
                    },
                    Value::from(provider_config(s, kind, "").model),
                )
                .in_use_first()
            },
        )
        .help(MODEL_HELP)
        .set(move |s, v, _| {
            let m = str_of(v)?.trim();
            if !m.is_empty() {
                cs_agent::cli::command::check_model(m).map_err(|e| e.to_string())?;
            }
            s.assistant_providers.get_mut(kind).model = (!m.is_empty()).then(|| m.to_string());
            Ok(())
        }),
    );
    out.push(
        Def::new(
            key("effort"),
            section,
            &[&field("effort")],
            "Effort",
            Who::UserAndBrainSwitch,
            move |s, ctx| effort_described(s, ctx, kind),
        )
        .set(move |s, v, _| {
            s.assistant_providers.get_mut(kind).effort = as_opt_string(v);
            Ok(())
        }),
    );
    out.push(privacy_def(kind, section));
    out
}

/// The effort levels `kind`'s chosen model takes, `null` (the provider's
/// default) first.
fn effort_options(s: &Settings, ctx: &Ctx, kind: ProviderKind) -> catalog::EffortOptions {
    let model = provider_config(s, kind, &ctx.llm_selected).model;
    let listed = ctx
        .provider_models
        .get(&kind)
        .and_then(|ms| ms.iter().find(|m| m.is(&model)));
    catalog::effort_options_of(kind, &model, listed)
}

fn effort_described(s: &Settings, ctx: &Ctx, kind: ProviderKind) -> Described {
    let eo = effort_options(s, ctx, kind);
    let key = format!("assistant.{}.effort", kind.as_str());
    let default_label = match &eo.default {
        Some(d) => format!("Default ({d})"),
        None => "Default".into(),
    };
    let mut options = vec![opt(&key, None, &default_label)];
    for level in &eo.levels {
        let mut o = opt(&key, Some(level), level);
        if eo.source == EffortSource::Unverified {
            o.hint_key = Some("settings.effort.unverified".into());
            o.hint = Some("Not verified for this model".into());
        }
        options.push(o);
    }
    let value = opt_str(s.assistant_providers.get(kind).effort.as_deref());
    let na = eo.source == EffortSource::NotApplicable || eo.levels.is_empty();
    Described::new(enum_of(options), value)
        .unless(na.then(|| Reason::new("not-applicable", "This model has no effort setting.")))
}

fn interruption_str(m: Interruption) -> &'static str {
    match m {
        Interruption::Off => "off",
        Interruption::Speakers => "speakers",
        Interruption::Headphones => "headphones",
    }
}

fn responsiveness_str(r: Responsiveness) -> &'static str {
    match r {
        Responsiveness::Quick => "quick",
        Responsiveness::Balanced => "balanced",
        Responsiveness::Patient => "patient",
    }
}

/// `fallback`: the session uses the system default (by that name) because
/// the chosen device is unusable now; the choice stays the value and its
/// option says so.
fn device_described(
    current: Option<&str>,
    devices: &[Item],
    key: &str,
    fallback: Option<&str>,
) -> Described {
    let mut options = vec![opt(key, None, "System default")];
    for d in devices {
        options.push(named(Some(&d.id), &d.name));
    }
    if let Some(c) = current
        && !devices.iter().any(|d| d.id == c)
    {
        let mut o = named(Some(c), c);
        o.hint_key = Some("settings.device.missing".into());
        o.hint = Some("Not connected".into());
        options.push(o);
    }
    if let (Some(c), Some(using)) = (current, fallback)
        && let Some(o) = options.iter_mut().find(|o| o.value.as_deref() == Some(c))
    {
        o.hint_key = Some("settings.device.fallback".into());
        o.hint = Some(format!("Not available now: using {using}"));
    }
    Described::new(enum_of(options), opt_str(current)).in_use_first()
}

/// Every setting, in display order.
pub fn defs() -> Vec<Def> {
    let mut d: Vec<Def> = Vec::new();

    // The intelligence provider: where the assistant thinks.
    d.push(
        Def::new(
            "assistant.provider",
            "assistant.brain",
            &["assistantProvider"],
            "Provider",
            Who::UserAndAssistant,
            |s, ctx| {
                let options = ProviderKind::ALL
                    .iter()
                    .map(|&kind| {
                        let mut o = opt(
                            "assistant.provider",
                            Some(kind.as_str()),
                            kind.display_name(),
                        );
                        // A model may bring the conversation back on this
                        // computer, never send it elsewhere.
                        o.who = if kind == ProviderKind::Local {
                            Who::UserAndAssistant
                        } else {
                            Who::UserAndBrainSwitch
                        };
                        if let Some(r) = provider_missing(s, ctx, kind) {
                            o.disabled = true;
                            o.reason = Some(r);
                        }
                        o
                    })
                    .collect();
                Described::new(enum_of(options), Value::from(s.assistant_provider.as_str()))
                    .in_use_first()
            },
        )
        .set(|s, v, _| {
            s.assistant_provider = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "assistant.local.model",
            "assistant.brain",
            &["llmModelId"],
            "Local model",
            Who::UserAndBrainSwitch,
            |s, ctx| {
                let options = ctx
                    .llm_models
                    .iter()
                    .map(|m| {
                        let mut o = named(Some(&m.id), &m.name);
                        if !m.installed {
                            o.disabled = true;
                            o.reason = Some(Reason::new("not-installed", "Install it first."));
                        }
                        o
                    })
                    .collect();
                let value = s
                    .llm_model_id
                    .clone()
                    .filter(|id| ctx.llm_models.iter().any(|m| &m.id == id))
                    .unwrap_or_else(|| ctx.llm_selected.clone());
                Described::new(enum_of(options), Value::from(value))
                    .in_use_first()
                    .unless((!ctx.llm_supported).then(|| {
                        Reason::new(
                            "runtime-unsupported",
                            "No local runtime exists for this computer.",
                        )
                    }))
            },
        )
        .help("Runs on this computer: nothing leaves it.")
        .set(|s, v, _| {
            s.llm_model_id = Some(str_of(v)?.to_string());
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "assistant.local.thinking",
            "assistant.brain",
            &["assistantProviders.local.effort"],
            "Thinking",
            Who::UserAndBrainSwitch,
            |s, ctx| effort_described(s, ctx, ProviderKind::Local),
        )
        .help("On: the model thinks before answering, which is slower.")
        .set(|s, v, _| {
            s.assistant_providers.local.effort = as_opt_string(v);
            Ok(())
        }),
    );
    for (kind, section) in [
        (ProviderKind::Anthropic, "assistant.anthropic"),
        (ProviderKind::Openai, "assistant.openai"),
        (ProviderKind::Google, "assistant.google"),
        (ProviderKind::Custom, "assistant.custom"),
    ] {
        d.extend(provider_defs(kind, section));
    }
    d.extend(cli_defs(
        ProviderKind::ClaudeCli,
        "assistant.claude-cli",
        "claudeCli",
    ));
    d.extend(cli_defs(
        ProviderKind::CodexCli,
        "assistant.codex-cli",
        "codexCli",
    ));
    d.extend(cli_defs(
        ProviderKind::AgyCli,
        "assistant.agy-cli",
        "agyCli",
    ));
    d.extend(cli_defs(
        ProviderKind::OpencodeCli,
        "assistant.opencode-cli",
        "opencodeCli",
    ));

    // The assistant's voice.
    d.push(
        Def::new(
            "assistant.voice",
            "assistant.voice",
            &["assistantVoiceId"],
            "Voice",
            Who::UserAndAssistant,
            |s, ctx| {
                let local = s.assistant_provider == ProviderKind::Local;
                let mut auto = opt("assistant.voice", None, "Automatic");
                auto.hint_key = Some("settings.assistant.voice.autoHint".into());
                auto.hint = Some("A fast voice when there is one".into());
                let mut options = vec![auto];
                for v in &ctx.voices {
                    let mut o = voice_option(v, &ctx.voices);
                    let fast = crate::assistant::voice_is_fast(v.model, s.assistant_provider);
                    if !v.installed {
                        o.disabled = true;
                        o.reason = Some(Reason::new(
                            "model-not-installed",
                            "Its voice model is not installed.",
                        ));
                    } else if fast {
                        o.hint_key = Some("settings.assistant.voice.fast".into());
                        o.hint = Some("Fast".into());
                    } else {
                        o.hint_key = Some("settings.assistant.voice.slow".into());
                        o.hint = Some("Slower".into());
                        if local {
                            o.confirm = Some(Confirm::new(
                                "settings.assistant.voice.confirmSlow",
                                "With the local model, every answer spoken with this voice swaps models, which takes seconds. Use it anyway?",
                            ));
                        }
                    }
                    options.push(o);
                }
                let value = s
                    .assistant_voice_id
                    .as_deref()
                    .filter(|id| ctx.voices.iter().any(|v| v.id == *id));
                Described::new(enum_of(options), opt_str(value))
                    .in_use_first()
                    .names_together()
            },
        )
        .set(|s, v, ctx| {
            s.assistant_voice_id = as_opt_string(v);
            // Remembered per model, from any path ("reviens sur ZONOS").
            if let Some(id) = s.assistant_voice_id.clone()
                && let Some(voice) = ctx.voices.iter().find(|x| x.id == id)
            {
                s.last_voice_by_model
                    .insert(voice.model.to_string(), id.clone());
                s.last_voice_by_language
                    .insert(voice.language.clone(), id);
            }
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "assistant.speak",
            "assistant.voice",
            &["assistantSpeak"],
            "Read answers aloud",
            Who::UserAndAssistant,
            |s, _| Described::new(Descriptor::Boolean, Value::Bool(s.assistant_speak)),
        )
        .set(|s, v, _| {
            s.assistant_speak = bool_of(v)?;
            Ok(())
        }),
    );

    // The voice follows the language of the answers (`voice_language.rs`).
    d.push(
        Def::new(
            "assistant.voiceFollowsLanguage",
            "assistant.voice",
            &["voiceFollowsLanguage"],
            "Voice for another language",
            Who::UserAndAssistant,
            |s, _| {
                let k = "assistant.voiceFollowsLanguage";
                Described::new(
                    enum_of(vec![
                        opt(k, Some("ask"), "Ask once per language"),
                        opt(k, Some("always"), "Use that language's voice"),
                        opt(k, Some("never"), "Always the main voice"),
                    ]),
                    Value::from(match s.voice_follows_language {
                        crate::settings::VoiceFollow::Ask => "ask",
                        crate::settings::VoiceFollow::Always => "always",
                        crate::settings::VoiceFollow::Never => "never",
                    }),
                )
            },
        )
        .help("When an answer is in another language than the main voice's, the app asks once whether to speak it with a voice of that language (or does it always, or never). The main voice stays your choice and comes back with its language.")
        .set(|s, v, _| {
            s.voice_follows_language = match v.as_str() {
                Some("ask") => crate::settings::VoiceFollow::Ask,
                Some("always") => crate::settings::VoiceFollow::Always,
                Some("never") => crate::settings::VoiceFollow::Never,
                _ => return Err("expected ask, always or never".into()),
            };
            Ok(())
        }),
    );
    for lang in cs_agent::answer_lang::LANGUAGES {
        let key = format!("assistant.voiceFor.{lang}");
        let field = format!("voiceByLanguage.{lang}");
        d.push(
            Def::new(
                key,
                "assistant.voice",
                &[field.as_str()],
                format!("Voice when speaking {}", english_language_name(lang)),
                Who::UserAndAssistant,
                move |s, ctx| {
                    let k = "assistant.voiceFor";
                    let mut options = vec![
                        opt(k, None, "Ask (automatic)"),
                        opt(
                            k,
                            Some(crate::settings::KEEP_MAIN_VOICE),
                            "Keep the main voice",
                        ),
                    ];
                    let mine: Vec<&VoiceCtx> =
                        ctx.voices.iter().filter(|v| v.language == lang).collect();
                    for v in &mine {
                        let mut o = voice_option(v, &ctx.voices);
                        if !v.installed {
                            o.disabled = true;
                            o.reason = Some(Reason::new(
                                "model-not-installed",
                                "Its voice model is not installed.",
                            ));
                        }
                        options.push(o);
                    }
                    let value = s.voice_by_language.get(lang).map(String::as_str);
                    // Nothing of the user's can speak it: "Ask" proposes a
                    // shipped default voice when one can be adopted.
                    let offers_default = !mine.iter().any(|v| v.installed)
                        && ctx.default_voice_languages.iter().any(|l| l == lang);
                    if offers_default {
                        options[0].hint_key =
                            Some("settings.assistant.voiceFor.offersDefault".into());
                        options[0].hint = Some("Offers a ready-made voice".into());
                    }
                    // The main voice's language is always spoken with the main
                    // voice (`voice_language::plan`): a stored choice there is
                    // dormant until the main voice changes language.
                    let main_language = crate::assistant::resolve_voice(
                        s.assistant_voice_id.as_deref(),
                        s.last_voice_id.as_deref(),
                        &ctx.voices,
                    )
                    .map(|v| v.language.as_str());
                    let reason = if value.is_some() {
                        // A stored choice can always be reset.
                        None
                    } else if main_language == Some(lang) {
                        Some(Reason::new(
                            "main-language",
                            "The main voice speaks this language.",
                        ))
                    } else if mine.is_empty() && !offers_default {
                        Some(Reason::new(
                            "no-voice",
                            "No voice speaks this language yet.",
                        ))
                    } else {
                        None
                    };
                    Described::new(enum_of(options), opt_str(value))
                        .names_together()
                        .unless(reason)
                },
            )
            .set(move |s, v, ctx| {
                match as_opt_string(v) {
                    None => {
                        s.voice_by_language.remove(lang);
                    }
                    Some(id)
                        if id == crate::settings::KEEP_MAIN_VOICE
                            || ctx.voices.iter().any(|x| x.id == id && x.language == lang) =>
                    {
                        s.voice_by_language.insert(lang.to_string(), id);
                    }
                    Some(_) => return Err(format!("not a voice that speaks {lang}")),
                }
                Ok(())
            }),
        );
    }

    // The models' declared parameters (`cs_engine::model_params`): one
    // generated family, `models.params.<modelId>.<key>`, described from the
    // declarations (no model named here). Who: the user; the in-app
    // assistant changes them through `update_model_params`, outside agents
    // only read them.
    for model in cs_engine::ModelId::all() {
        for p in cs_engine::model_params::declared(model) {
            let key = format!("models.params.{}.{}", model.as_str(), p.key);
            let field = format!("modelParams.{}.{}", model.as_str(), p.key);
            let label = format!(
                "{}: {}",
                model.display_name(),
                p.labels.get("en").cloned().unwrap_or_else(|| p.key.clone())
            );
            let (id, pk, pd) = (model.as_str(), p.key.clone(), p.clone());
            let help = format!(
                "{}{}",
                p.help,
                if p.verified { "" } else { " (Not verified.)" }
            );
            d.push(
                Def::new(
                    key,
                    "models",
                    &[field.as_str()],
                    label,
                    Who::User,
                    move |s, _| {
                        let lang = s.ui_language.as_deref().unwrap_or("en");
                        let pick = |l: &std::collections::BTreeMap<String, String>| {
                            l.get(lang)
                                .or_else(|| l.get("en"))
                                .cloned()
                                .unwrap_or_default()
                        };
                        let value = s
                            .model_params
                            .get(id)
                            .and_then(|m| m.get(&pd.key))
                            .and_then(|v| cs_engine::model_params::check(&pd, v).ok())
                            .unwrap_or_else(|| pd.default.clone());
                        let descriptor = match &pd.kind {
                            cs_engine::model_params::ParamKind::Choice { options } => enum_of(
                                options
                                    .iter()
                                    .map(|o| named(Some(&o.value), &pick(&o.labels)))
                                    .collect(),
                            ),
                            cs_engine::model_params::ParamKind::Number { min, max, step } => {
                                Descriptor::Number {
                                    min: *min,
                                    max: *max,
                                    step: *step,
                                    unit: None,
                                }
                            }
                            cs_engine::model_params::ParamKind::Bool => Descriptor::Boolean,
                        };
                        Described::new(descriptor, value)
                    },
                )
                .help(&help)
                .set(move |s, v, _| {
                    let declared = cs_engine::model_params::declared_by_id(id);
                    let mut patch = serde_json::Map::new();
                    patch.insert(pk.clone(), v.clone());
                    let stored = s.model_params.get(id).cloned().unwrap_or_default();
                    let next = cs_engine::model_params::apply_patch(&declared, &stored, &patch)?;
                    if next.is_empty() {
                        s.model_params.remove(id);
                    } else {
                        s.model_params.insert(id.to_string(), next);
                    }
                    Ok(())
                }),
            );
        }
    }

    d.push(
        Def::new(
            "assistant.voicePrint",
            "assistant.voice",
            &[],
            "Assistant voice print",
            Who::User,
            |_, ctx| {
                let k = "assistant.voicePrint";
                let (v, help) = match (ctx.owner.assistant_print, ctx.owner.assistant_print_pending) {
                    (Some(ms), _) => (
                        "recorded",
                        format!(
                            "Recorded on {}. The assistant knows its own voice and does not take its echo for yours.",
                            date_of(ms)
                        ),
                    ),
                    (None, true) => ("pending", "Made in the background with the assistant's voice.".into()),
                    (None, false) => (
                        "unavailable",
                        "Needs the voice recognition model (Models) and an assistant voice.".into(),
                    ),
                };
                let mut out = Described::new(
                    enum_of(vec![
                        opt(k, Some("recorded"), "Recorded"),
                        opt(k, Some("pending"), "Waiting"),
                        opt(k, Some("unavailable"), "Unavailable"),
                    ]),
                    Value::from(v),
                )
                .unless(Some(Reason::new(
                    "automatic",
                    "Made by the app with the assistant's voice; nothing to set.",
                )));
                out.help = Some(help);
                out
            },
        )
        .set(|_, _, _| Err("the assistant voice print is made by the app".into())),
    );

    // Conversation.
    d.push(
        Def::new(
            "assistant.language",
            "assistant.conversation",
            &["assistantLanguage"],
            "Language",
            Who::UserAndAssistant,
            |s, _| {
                // Every assistant language (`crates/agent/prompts/lang/`),
                // each in its own name.
                Described::new(
                    enum_of(
                        cs_agent::PromptLanguage::all()
                            .map(|l| opt("assistant.language", Some(l.code()), &l.native_name()))
                            .collect(),
                    ),
                    opt_str(s.assistant_language.as_deref()),
                )
            },
        )
        .help(
            "The language the assistant answers in, of its example phrases and spoken phrases, \
             and of what it hears. Its rules are in English for every language. Languages other \
             than French and English have machine-written phrases awaiting review, and their \
             spoken commands (sleep, wake, stop…) are not recognised in code: such requests go \
             to the model.",
        )
        .set(|s, v, _| {
            s.assistant_language = Some(str_of(v)?.to_string());
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "assistant.name",
            "assistant.conversation",
            &["assistantName"],
            "Name",
            Who::UserAndAssistant,
            |s, _| {
                Described::new(
                    Descriptor::String {
                        max_length: cs_agent::voice_commands::MAX_NAME_CHARS,
                        pattern: Some("^\\p{L}[\\p{L}\\p{M} '’-]*$".into()),
                        suggestions: vec![],
                        // No default name, so no example in the field.
                        placeholder: None,
                    },
                    Value::from(s.assistant_name.clone()),
                )
            },
        )
        .help("What you call the assistant, for example to put it to sleep: “<name>, pause”. None until you give one.")
        .set(|s, v, _| {
            let name = str_of(v)?.trim();
            if !cs_agent::voice_commands::valid_name(name) {
                return Err(
                    "a name is 1 to 24 letters (spaces, hyphens and apostrophes inside)".into(),
                );
            }
            s.assistant_name = name.to_string();
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "assistant.nameSpellings",
            "assistant.conversation",
            &["assistantNameSpellings"],
            "Other spellings of the name",
            Who::UserAndAssistant,
            |s, _| {
                Described::new(
                    Descriptor::StringList {
                        max_items: 8,
                        max_length: 40,
                    },
                    Value::from(s.assistant_name_spellings.clone()),
                )
            },
        )
        .help("How your speech-to-text model writes the name, if it misspells it.")
        .set(|s, v, _| {
            let items: Vec<String> = v
                .as_array()
                .ok_or("expected a list of texts")?
                .iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect();
            if items
                .iter()
                .any(|i| cs_agent::voice_commands::normalise(i).is_empty())
            {
                return Err("each spelling needs letters".into());
            }
            s.assistant_name_spellings = items;
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "assistant.acknowledgements",
            "assistant.conversation",
            &["assistantAcknowledgements"],
            "Say when going to sleep and waking up",
            Who::UserAndAssistant,
            |s, _| {
                Described::new(
                    Descriptor::Boolean,
                    Value::Bool(s.assistant_acknowledgements),
                )
            },
        )
        .set(|s, v, _| {
            s.assistant_acknowledgements = bool_of(v)?;
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "assistant.greeting",
            "assistant.conversation",
            &["assistantGreeting"],
            "Say hello at launch",
            Who::UserAndAssistant,
            |s, _| Described::new(Descriptor::Boolean, Value::Bool(s.assistant_greeting)),
        )
        .help(
            "When Clone Studio starts, the assistant loads its voice and says \"Hello! How can I \
             help you?\", so its first answer comes faster.",
        )
        .set(|s, v, _| {
            s.assistant_greeting = bool_of(v)?;
            Ok(())
        }),
    );

    // The interpreter. Who: the user only: it decides whether each request
    // goes to a model first (docs/interpreter.md, "Privacy").
    d.push(
        Def::new(
            "assistant.interpreter",
            "assistant.conversation",
            &["assistantInterpreter"],
            "Understand requests with a fast AI model",
            Who::User,
            |s, _| Described::new(Descriptor::Boolean, Value::Bool(s.assistant_interpreter)),
        )
        .help(
            "Each request is first read by a small, fast model (Claude Code's Haiku on your \
             subscription) that picks what Clone Studio should do; the app checks it and acts. \
             Off: requests are read as before.",
        )
        .set(|s, v, _| {
            s.assistant_interpreter = bool_of(v)?;
            Ok(())
        }),
    );

    // The web. Who: the user only. It decides what leaves the machine
    // (queries and pages, even with the local model), so neither the
    // assistant nor an agent may turn it on, and a page asking to turn it
    // off would be a page steering the assistant.
    d.push(
        Def::new(
            "assistant.web",
            "assistant.web",
            &["assistantWeb"],
            "Let the assistant search the web",
            Who::User,
            |s, _| Described::new(Descriptor::Boolean, Value::Bool(s.assistant_web)),
        )
        .help(WEB_HELP)
        .set(|s, v, _| {
            s.assistant_web = bool_of(v)?;
            Ok(())
        }),
    );
    // Names. Who: the user only. It decides whether real names may leave
    // the pseudonyms (docs/decisions/assistant-and-brains.md), so neither a
    // model, a spoken request nor an agent may change it.
    d.push(
        Def::new(
            "assistant.privacy",
            "assistant.privacy",
            &["assistantPrivacy"],
            "Names the AI models read",
            Who::User,
            |s, _| {
                use cs_server::pseudonyms::PrivacyLevel;
                let options = PrivacyLevel::ALL
                    .iter()
                    .map(|l| {
                        let label = match l {
                            PrivacyLevel::Strict => "Pseudonyms only",
                            PrivacyLevel::LocalModel => "Real names for the local model",
                        };
                        opt("assistant.privacy", Some(l.as_str()), label)
                    })
                    .collect();
                Described::new(
                    segmented(options),
                    Value::from(s.assistant_privacy.as_str()),
                )
            },
        )
        .help(PRIVACY_HELP)
        .set(|s, v, _| {
            s.assistant_privacy = v
                .as_str()
                .and_then(cs_server::pseudonyms::PrivacyLevel::parse)
                .ok_or_else(|| "expected strict or local-model".to_string())?;
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "assistant.webSearchUrl",
            "assistant.web",
            &["assistantWebSearchUrl"],
            "Search service for the local model (SearXNG)",
            Who::User,
            |s, _| {
                Described::new(
                    Descriptor::String {
                        max_length: 300,
                        pattern: Some("^(https?://.+)?$".into()),
                        suggestions: vec![],
                        placeholder: Some("https://searx.example.org".into()),
                    },
                    opt_str(s.assistant_web_search_url.as_deref()),
                )
            },
        )
        .help(WEB_SEARCH_URL_HELP)
        .set(|s, v, _| {
            let raw = str_of(v)?.trim();
            s.assistant_web_search_url = if raw.is_empty() {
                None
            } else {
                cs_agent::web::SearxSearcher::new(raw).map_err(|e| e.to_string())?;
                Some(raw.trim_end_matches('/').to_string())
            };
            Ok(())
        }),
    );

    // Kept site sessions (`page.rs`): chosen per site in the page's bar,
    // listed here, forgotten here or in the bar. The user only: it decides
    // what stays signed in on this computer.
    d.push(
        Def::new(
            "assistant.webSessions",
            "assistant.web",
            &["webSessions"],
            "Sites you stay signed in to",
            Who::User,
            |s, _| {
                let list = if s.web_sessions.is_empty() {
                    "None: every site opens without a kept session.".to_string()
                } else {
                    s.web_sessions
                        .iter()
                        .map(|w| w.host.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let mut out = Described::new(
                    Descriptor::String {
                        max_length: 4000,
                        pattern: None,
                        suggestions: vec![],
                        placeholder: None,
                    },
                    Value::from(list),
                )
                .unless(Some(Reason::new(
                    "page-bar",
                    "Chosen per site with \u{201c}Stay signed in\u{201d} in the page's bar.",
                )));
                out.help = Some(WEB_SESSIONS_HELP.into());
                out
            },
        )
        .set(|_, _, _| Err("chosen per site in the page's bar".into())),
    );
    d.push(
        Def::new(
            "assistant.forgetWebSessions",
            "assistant.web",
            &[],
            "Forget all site sessions",
            Who::User,
            |_, _| Described::new(Descriptor::Action, Value::Null),
        )
        .confirm("Every kept site session is deleted from this computer (cookies, site storage and its key): you will sign in again on those sites. Forget them?"),
    );

    // The Hugging Face token: for gated model files. Who: the user only (a
    // secret; it decides what an account fetches).
    d.push(
        Def::new(
            "huggingface.token",
            "huggingface",
            &["huggingfaceToken"],
            "Hugging Face token",
            Who::User,
            |s, _| {
                let key = s.huggingface_token.as_deref().filter(|k| !k.is_empty());
                Described::new(
                    Descriptor::Secret {
                        set: key.is_some(),
                        hint: key.map(mask_key),
                    },
                    Value::Null,
                )
            },
        )
        .help(HF_TOKEN_HELP)
        .confirm("Remove the saved token? Gated model files (Pocket TTS cloning) cannot be downloaded without one.")
        .set(|s, v, _| {
            s.huggingface_token = as_opt_string(v).map(|t| t.trim().to_string());
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "huggingface.importCliToken",
            "huggingface",
            &[],
            "Use the token saved by the Hugging Face CLI on this computer",
            Who::User,
            |_, _| Described::new(Descriptor::Action, Value::Null),
        )
        .help("Reads the token file of the Hugging Face command-line tool (hf auth login) once, now, and saves it here. Never read otherwise."),
    );

    // Bidirectional Telegram Bot for asynchronous dev tasks. User only: holds a
    // bot secret and pins which remote user id may answer task prompts.
    d.push(
        Def::new(
            "channels.telegram.enabled",
            "channels.telegram",
            &["telegramEnabled"],
            "Enable Telegram Bot for dev tasks",
            Who::User,
            |s, _| Described::new(Descriptor::Boolean, Value::Bool(s.telegram_enabled)),
        )
        .help("Uses outbound HTTPS long-polling (no open inbound port) to deliver dev task reports and receive replies or voice notes from your pinned Telegram account.")
        .set(|s, v, _| {
            s.telegram_enabled = bool_of(v)?;
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "channels.telegram.botToken",
            "channels.telegram",
            &["telegramBotToken"],
            "Telegram bot token",
            Who::User,
            |s, _| {
                let key = s.telegram_bot_token.as_deref().filter(|k| !k.is_empty());
                Described::new(
                    Descriptor::Secret {
                        set: key.is_some(),
                        hint: key.map(mask_key),
                    },
                    Value::Null,
                )
            },
        )
        .help("Token issued by BotFather. Stored in the settings file readable by you only; never logged or shown to models.")
        .set(|s, v, _| {
            s.telegram_bot_token = as_opt_string(v).map(|t| t.trim().to_string());
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "channels.telegram.allowedUserId",
            "channels.telegram",
            &["telegramAllowedUserId"],
            "Allowed Telegram user ID",
            Who::User,
            |s, _| {
                Described::new(
                    Descriptor::String {
                        max_length: 64,
                        pattern: Some("^[0-9]*$".into()),
                        suggestions: vec![],
                        placeholder: Some("123456789".into()),
                    },
                    opt_str(s.telegram_allowed_user_id.as_deref()),
                )
            },
        )
        .help("Only messages and approval clicks from this numeric Telegram user ID are accepted; all other senders are ignored.")
        .set(|s, v, _| {
            s.telegram_allowed_user_id = as_opt_string(v).map(|t| t.trim().to_string());
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "channels.telegram.chatId",
            "channels.telegram",
            &["telegramChatId"],
            "Telegram chat ID",
            Who::User,
            |s, _| {
                Described::new(
                    Descriptor::String {
                        max_length: 64,
                        pattern: Some("^-?[0-9]*$".into()),
                        suggestions: vec![],
                        placeholder: Some("123456789".into()),
                    },
                    opt_str(s.telegram_chat_id.as_deref()),
                )
            },
        )
        .help("Target Telegram chat or private group ID where dev task updates and approval prompts are delivered.")
        .set(|s, v, _| {
            s.telegram_chat_id = as_opt_string(v).map(|t| t.trim().to_string());
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "channels.telegram.testConnection",
            "channels.telegram",
            &[],
            "Send a test message",
            Who::User,
            |s, _| {
                let missing = if s
                    .telegram_bot_token
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .is_empty()
                    || s.telegram_chat_id
                        .as_deref()
                        .unwrap_or("")
                        .trim()
                        .is_empty()
                {
                    Some(Reason::new(
                        "channel-config",
                        "Save the bot token and chat ID first.",
                    ))
                } else {
                    None
                };
                Described::new(Descriptor::Action, Value::Null).unless(missing)
            },
        )
        .help("Sends one verification message to the configured Telegram chat."),
    );
    d.push(
        Def::new(
            "channels.voiceSummaries",
            "channels.telegram",
            &["channelsVoiceSummaries"],
            "Attach cloned-voice Ogg/Opus summaries on remote notifications",
            Who::User,
            |s, _| Described::new(Descriptor::Boolean, Value::Bool(s.channels_voice_summaries)),
        )
        .help("Synthesizes a short spoken summary with your assistant voice and attaches it as an Ogg/Opus voice clip to Telegram and Discord task notifications.")
        .set(|s, v, _| {
            s.channels_voice_summaries = bool_of(v)?;
            Ok(())
        }),
    );

    // Bidirectional Discord Bot for asynchronous dev tasks. User only.
    d.push(
        Def::new(
            "channels.discord.enabled",
            "channels.discord",
            &["discordEnabled"],
            "Enable Discord Bot for dev tasks",
            Who::User,
            |s, _| Described::new(Descriptor::Boolean, Value::Bool(s.discord_enabled)),
        )
        .help("Connects outbound to the Discord Gateway WebSocket (no open inbound port), creates one thread per dev task, and accepts replies or approval clicks from your pinned Discord user ID.")
        .set(|s, v, _| {
            s.discord_enabled = bool_of(v)?;
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "channels.discord.botToken",
            "channels.discord",
            &["discordBotToken"],
            "Discord bot token",
            Who::User,
            |s, _| {
                let key = s.discord_bot_token.as_deref().filter(|k| !k.is_empty());
                Described::new(
                    Descriptor::Secret {
                        set: key.is_some(),
                        hint: key.map(mask_key),
                    },
                    Value::Null,
                )
            },
        )
        .help("Discord bot token from the Discord Developer Portal. Stored in the settings file readable by you only; never logged or shown to models.")
        .set(|s, v, _| {
            s.discord_bot_token = as_opt_string(v).map(|t| t.trim().to_string());
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "channels.discord.allowedUserId",
            "channels.discord",
            &["discordAllowedUserId"],
            "Allowed Discord user ID",
            Who::User,
            |s, _| {
                Described::new(
                    Descriptor::String {
                        max_length: 64,
                        pattern: Some("^[0-9]*$".into()),
                        suggestions: vec![],
                        placeholder: Some("123456789012345678".into()),
                    },
                    opt_str(s.discord_allowed_user_id.as_deref()),
                )
            },
        )
        .help("Only messages and button clicks from this Discord user ID are accepted; all other senders are ignored.")
        .set(|s, v, _| {
            s.discord_allowed_user_id = as_opt_string(v).map(|t| t.trim().to_string());
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "channels.discord.channelId",
            "channels.discord",
            &["discordChannelId"],
            "Discord channel ID",
            Who::User,
            |s, _| {
                Described::new(
                    Descriptor::String {
                        max_length: 64,
                        pattern: Some("^[0-9]*$".into()),
                        suggestions: vec![],
                        placeholder: Some("123456789012345678".into()),
                    },
                    opt_str(s.discord_channel_id.as_deref()),
                )
            },
        )
        .help("Target Discord channel ID where dev task threads and reports are posted.")
        .set(|s, v, _| {
            s.discord_channel_id = as_opt_string(v).map(|t| t.trim().to_string());
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "channels.discord.testConnection",
            "channels.discord",
            &[],
            "Send a test message",
            Who::User,
            |s, _| {
                let missing = if s
                    .discord_bot_token
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .is_empty()
                    || s.discord_channel_id
                        .as_deref()
                        .unwrap_or("")
                        .trim()
                        .is_empty()
                {
                    Some(Reason::new(
                        "channel-config",
                        "Save the bot token and channel ID first.",
                    ))
                } else {
                    None
                };
                Described::new(Descriptor::Action, Value::Null).unless(missing)
            },
        )
        .help("Sends one verification message to the configured Discord channel."),
    );

    // The download memory. Who: the user only (it decides what is kept on
    // disk and what is deleted).
    d.push(
        Def::new(
            "downloads.maxGb",
            "downloads",
            &["downloadsMaxGb"],
            "Space kept for downloaded videos",
            Who::User,
            |s, _| {
                Described::new(
                    Descriptor::Integer {
                        min: 1,
                        max: i64::from(crate::settings::MAX_DOWNLOADS_GB),
                        step: 1,
                        unit: Some("GB".into()),
                    },
                    Value::from(s.downloads_max_gb),
                )
            },
        )
        .help(DOWNLOADS_HELP)
        .set(|s, v, _| {
            s.downloads_max_gb = v
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| (1..=crate::settings::MAX_DOWNLOADS_GB).contains(n))
                .ok_or("expected a whole number of GB from 1 to 500")?;
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "downloads.clear",
            "downloads",
            &[],
            "Empty the download memory",
            Who::User,
            |_, _| Described::new(Descriptor::Action, Value::Null),
        )
        .confirm("The downloaded audio of videos and their isolated voices are deleted, and the memory of web downloads is forgotten. Files saved in your folders and voices already cloned stay. Empty it?"),
    );

    // Where the heavy data lives (`models_folder.rs`). Who: the user only
    // (it moves gigabytes and decides which drive fills).
    let first_run = || {
        crate::first_run::root().filter(|r| r.first_run).map(|_| {
            Reason::new(
                "first-run",
                "Not in first-run mode: the test data keeps its models in its own folder.",
            )
        })
    };
    d.push(
        Def::new(
            "storage.modelsFolder",
            "storage",
            &["modelsDir"],
            "Models folder",
            Who::User,
            move |s, _| {
                Described::new(
                    Descriptor::String {
                        max_length: 1024,
                        pattern: None,
                        suggestions: Vec::new(),
                        placeholder: Some(MODELS_FOLDER_EXAMPLE.into()),
                    },
                    Value::from(s.models_dir.clone().unwrap_or_default()),
                )
                .unless(first_run())
            },
        )
        .help(MODELS_FOLDER_HELP)
        .set(|s, v, _| {
            let root = crate::first_run::root().ok_or("no data folder yet")?;
            if root.first_run {
                return Err("not in first-run mode".into());
            }
            s.models_dir = crate::models_folder::validate(str_of(v)?, &root.dir)?;
            Ok(())
        }),
    );
    d.push(Def::new(
        "storage.modelsLocation",
        "storage",
        &[],
        "Where they are now",
        Who::User,
        |s, _| {
            let Some(root) = crate::first_run::root() else {
                return Described::new(Descriptor::Info, Value::Null);
            };
            let v = crate::models_folder::location_value(s, root);
            let mut d = Described::new(Descriptor::Info, v.clone());
            d.help = Some(location_help(&v));
            d
        },
    ));
    d.push(
        Def::new(
            "storage.restartNow",
            "storage",
            &[],
            "Restart Clone Studio to move them now",
            Who::User,
            |s, _| {
                let waiting =
                    crate::first_run::root().is_some_and(|r| crate::models_folder::pending(s, r));
                Described::new(Descriptor::Action, Value::Null).unless((!waiting).then(|| {
                    Reason::new(
                        "not-applicable",
                        "Nothing to move: the models are where the setting says.",
                    )
                }))
            },
        )
        .confirm("Clone Studio closes and opens again; at its start the models, Python environments and runtimes move to the folder you chose. A move to another drive can take several minutes. Restart now?"),
    );

    // Task guides: listed read-only; edited as files by the user.
    d.push(
        Def::new(
            "guides.list",
            "guides",
            &[],
            "Your task guides",
            Who::User,
            |_, _| {
                let mut out = Described::new(
                    Descriptor::String {
                        max_length: 20_000,
                        pattern: None,
                        suggestions: vec![],
                        placeholder: None,
                    },
                    Value::from(crate::guides::summary()),
                )
                .unless(Some(Reason::new(
                    "files",
                    "Edited as files in the guides folder; changes apply to the next request.",
                )));
                out.help = Some(GUIDES_HELP.into());
                out
            },
        )
        .set(|_, _, _| Err("guides are edited as files in the guides folder".into())),
    );
    d.push(Def::new(
        "guides.openFolder",
        "guides",
        &[],
        "Open the guides folder",
        Who::User,
        |_, _| Described::new(Descriptor::Action, Value::Null),
    ));

    // Languages: listed read-only; corrected as files by the user.
    d.push(
        Def::new(
            "languages.list",
            "languages",
            &[],
            "Languages",
            Who::User,
            |_, _| {
                let mut out = Described::new(
                    Descriptor::String {
                        max_length: 20_000,
                        pattern: None,
                        suggestions: vec![],
                        placeholder: None,
                    },
                    Value::from(crate::languages::summary()),
                )
                .unless(Some(Reason::new(
                    "files",
                    "Corrected as files in the language folder; changes apply within seconds.",
                )));
                out.help = Some(LANGUAGES_HELP.into());
                out
            },
        )
        .set(|_, _, _| Err("languages are corrected as files in the language folder".into())),
    );
    d.push(Def::new(
        "languages.openFolder",
        "languages",
        &[],
        "Open the language folder",
        Who::User,
        |_, _| Described::new(Descriptor::Action, Value::Null),
    ));

    // Hands-free.
    d.push(
        Def::new(
            "handsFree.responsiveness",
            "handsFree",
            &["handsFreeResponsiveness"],
            "Responsiveness",
            Who::UserAndAssistant,
            |s, _| {
                let k = "handsFree.responsiveness";
                let mut options = Vec::new();
                for (r, label, hint) in [
                    (Responsiveness::Quick, "Quick", "0.5 s"),
                    (Responsiveness::Balanced, "Balanced", "0.7 s"),
                    (Responsiveness::Patient, "Patient", "1.1 s"),
                ] {
                    let mut o = opt(k, Some(responsiveness_str(r)), label);
                    o.hint = Some(hint.into());
                    options.push(o);
                }
                Described::new(
                    segmented(options),
                    Value::from(responsiveness_str(s.hands_free_responsiveness)),
                )
            },
        )
        .help("How long a pause ends what you say.")
        .set(|s, v, _| {
            s.hands_free_responsiveness =
                serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
            Ok(())
        }),
    );
    // The assistant may change it too ("I'm putting headphones on", "stop
    // cutting yourself off"): it opens no device and sends nothing anywhere,
    // it only decides whether the open microphone is heard during answers.
    d.push(
        Def::new(
            "handsFree.interruption",
            "handsFree",
            &["handsFreeInterruption"],
            "Interrupt by voice",
            Who::UserAndAssistant,
            |s, _| {
                let k = "handsFree.interruption";
                let options = [
                    (Interruption::Off, "Off"),
                    (Interruption::Speakers, "On loudspeakers"),
                    (Interruption::Headphones, "With headphones"),
                ]
                .into_iter()
                .map(|(m, label)| opt(k, Some(interruption_str(m)), label))
                .collect();
                Described::new(
                    segmented(options),
                    Value::from(interruption_str(s.hands_free_interruption)),
                )
            },
        )
        .help("Speak while the assistant answers to cut it off. On loudspeakers, echo cancellation removes its own voice from the microphone; with headphones none is needed; off, it does not hear you until it has finished.")
        .set(|s, v, _| {
            s.hands_free_interruption =
                serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "handsFree.atLaunch",
            "handsFree",
            &["handsFreeAtLaunch"],
            "Listen from launch",
            Who::User,
            |s, _| Described::new(Descriptor::Boolean, Value::Bool(s.hands_free_at_launch)),
        )
        .help("The microphone opens when Clone Studio starts, once the assistant is set up.")
        .set(|s, v, _| {
            s.hands_free_at_launch = bool_of(v)?;
            Ok(())
        }),
    );
    // Only where the output's loopback exists (`cs_audio::Loopback`).
    if cfg!(windows) {
        d.push(
            Def::new(
                "handsFree.otherSounds",
                "handsFree",
                &["handsFreeOtherSounds"],
                "Ignore other programs' sound",
                Who::User,
                |s, _| {
                    Described::new(Descriptor::Boolean, Value::Bool(s.hands_free_other_sounds))
                },
            )
            .help("On loudspeakers, what other programs play (a video, a voice message) is removed from the microphone like the assistant's own voice, so it is not taken for you speaking.")
            .set(|s, v, _| {
                s.hands_free_other_sounds = bool_of(v)?;
                Ok(())
            }),
        );
    }

    // The voice view.
    d.push(
        Def::new(
            "presence.style",
            "presence",
            &["presenceStyle"],
            "Visual style",
            Who::UserAndAssistant,
            |s, _| {
                let options = PresenceStyle::ALL
                    .iter()
                    .map(|st| {
                        let label = match st {
                            PresenceStyle::Ring => "Ring",
                            PresenceStyle::Bars => "Bars",
                            PresenceStyle::Wave => "Wave",
                            PresenceStyle::Orb => "Orb",
                            PresenceStyle::Prism => "Prism",
                        };
                        opt("presence.style", Some(st.as_str()), label)
                    })
                    .collect();
                Described::new(segmented(options), Value::from(s.presence_style.as_str()))
            },
        )
        .set(|s, v, _| {
            s.presence_style = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
            Ok(())
        }),
    );

    // Audio devices: the user's only. A model that moved the microphone
    // could make the app listen through another device (a virtual cable
    // fed by another app) or silence the speakers without the user noticing.
    d.push(
        Def::new(
            "audio.inputDevice",
            "audio",
            &["inputDeviceId"],
            "Microphone",
            Who::User,
            |s, ctx| {
                device_described(
                    s.input_device_id.as_deref(),
                    &ctx.inputs,
                    "audio.inputDevice",
                    ctx.input_fallback.as_deref(),
                )
            },
        )
        .set(|s, v, _| {
            s.input_device_id = as_opt_string(v);
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "audio.outputDevice",
            "audio",
            &["outputDeviceId"],
            "Speakers",
            Who::User,
            |s, ctx| {
                device_described(
                    s.output_device_id.as_deref(),
                    &ctx.outputs,
                    "audio.outputDevice",
                    ctx.output_fallback.as_deref(),
                )
            },
        )
        .set(|s, v, _| {
            s.output_device_id = as_opt_string(v);
            Ok(())
        }),
    );

    // Models.
    d.push(
        Def::new(
            "speechToText.model",
            "models",
            &["sttModelId"],
            "Speech-to-text model",
            Who::User,
            |s, ctx| {
                let options = ctx
                    .stt_models
                    .iter()
                    .map(|m| {
                        let mut o = named(Some(&m.id), &m.name);
                        if !m.installed {
                            o.disabled = true;
                            o.reason = Some(Reason::new("not-installed", "Install it first."));
                        }
                        o
                    })
                    .collect();
                let value = ctx.stt_active.clone().or_else(|| s.stt_model_id.clone());
                Described::new(enum_of(options), opt_str(value.as_deref())).in_use_first()
            },
        )
        .set(|s, v, _| {
            s.stt_model_id = Some(str_of(v)?.to_string());
            Ok(())
        }),
    );
    // Who: the user only. It is the default of a question the New voice flow
    // asks at each import, a flow the assistant cannot drive (agents may only
    // request a clone); letting it change gains nothing, and the list of
    // settings an agent may write stays short.
    d.push(
        Def::new(
            "voices.cleanReference",
            "models",
            &["cleanReference"],
            "Clean imported audio by default",
            Who::User,
            |s, _| Described::new(Descriptor::Boolean, Value::Bool(s.clean_reference)),
        )
        .help("Remove background music and noise from a video or file excerpt before cloning. Asked at each import; this is the answer preselected.")
        .set(|s, v, _| {
            s.clean_reference = bool_of(v)?;
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "voices.defaultModel",
            "models",
            &["lastModelId"],
            "Voice model for new voices",
            Who::User,
            |s, _| {
                let options = ModelId::all()
                    .into_iter()
                    .map(|m| named(Some(m.as_str()), m.display_name()))
                    .collect();
                Described::new(
                    enum_of(options),
                    opt_str(s.last_model_id.map(|m| m.as_str())),
                )
                .in_use_first()
            },
        )
        .set(|s, v, _| {
            s.last_model_id = Some(serde_json::from_value(v.clone()).map_err(|e| e.to_string())?);
            Ok(())
        }),
    );

    // Who: the user only. A wrong build only costs speed (a build that finds
    // no device runs on the processor), but it downloads up to 0.9 GB and
    // stops the voice model in use; an agent has nothing to gain from it.
    d.push(
        Def::new(
            "models.audiocppBuild",
            "models",
            &["audiocppBuild"],
            "audio.cpp build",
            Who::User,
            |s, ctx| {
                let auto = match ctx.audiocpp_detected {
                    Some((id, backend)) => {
                        format!("Automatic (recommended: {id}, {})", backend_name(backend))
                    }
                    None => "Automatic".to_string(),
                };
                let mut options = vec![opt("models.audiocppBuild", Some(AUDIOCPP_AUTO), &auto)];
                for o in &ctx.audiocpp_options {
                    let mut d = if o.value == cs_engine::audiocpp::CPU {
                        opt(
                            "models.audiocppBuild",
                            Some(o.value),
                            &format!("Processor only ({} on the CPU)", o.variant.id),
                        )
                    } else {
                        named(
                            Some(o.value),
                            &format!("{} ({})", o.variant.id, backend_name(o.backend)),
                        )
                    };
                    if !o.suits {
                        d.hint = Some(
                            "This computer does not meet its needs: it is expected to fail \
                             and run on the processor."
                                .into(),
                        );
                    } else if !o.variant.ran {
                        d.hint = Some("Pinned, not run on this kind of computer yet.".into());
                    }
                    options.push(d);
                }
                let value = s
                    .audiocpp_build
                    .as_deref()
                    .filter(|v| ctx.audiocpp_options.iter().any(|o| o.value == *v))
                    .unwrap_or(AUDIOCPP_AUTO);
                Described::new(enum_of(options), Value::from(value)).in_use_first()
            },
        )
        .help(
            "The build of audio.cpp that runs its voice models. Automatic chooses from the \
             graphics card and its driver; choose another one if that choice is wrong. \
             Changing it downloads that build and restarts its voice model.",
        )
        .set(|s, v, ctx| {
            let v = str_of(v)?;
            s.audiocpp_build = if v == AUDIOCPP_AUTO {
                None
            } else if ctx.audiocpp_options.iter().any(|o| o.value == v) {
                Some(v.to_string())
            } else {
                return Err(format!("{v} is not an audio.cpp build of this computer"));
            };
            Ok(())
        }),
    );

    // The local API.
    d.push(
        Def::new(
            "localApi.enabled",
            "localApi",
            &["localApiEnabled"],
            "Local API for agents",
            Who::User,
            |s, _| Described::new(Descriptor::Boolean, Value::Bool(s.local_api_enabled)),
        )
        .help("An MCP server on 127.0.0.1 through which agents on this computer use your voices.")
        .confirm("Agents on this computer will be able to speak with your voices, transcribe audio and ask you to clone voices. Turn on the local API?")
        .set(|s, v, ctx| {
            s.local_api_enabled = bool_of(v)?;
            if s.local_api_enabled && s.local_api_token.is_none() {
                s.local_api_token = Some(
                    ctx.fresh_token
                        .clone()
                        .ok_or("no access token could be generated")?,
                );
            }
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "localApi.port",
            "localApi",
            &["localApiPort"],
            "Port",
            Who::User,
            |s, _| {
                Described::new(
                    Descriptor::Integer {
                        min: 1024,
                        max: 65535,
                        step: 1,
                        unit: None,
                    },
                    Value::from(s.local_api_port),
                )
            },
        )
        .set(|s, v, _| {
            s.local_api_port = v
                .as_u64()
                .and_then(|p| u16::try_from(p).ok())
                .filter(|p| crate::settings::valid_port(*p))
                .ok_or("expected a port from 1024 to 65535")?;
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "localApi.token",
            "localApi",
            &["localApiToken"],
            "Access token",
            Who::User,
            |s, _| {
                Described::new(
                    Descriptor::Secret {
                        set: s.local_api_token.is_some(),
                        hint: s.local_api_token.as_deref().map(mask_key),
                    },
                    Value::Null,
                )
                .unless(Some(Reason::new(
                    "regenerate-only",
                    "It can only be regenerated.",
                )))
            },
        )
        .set(|_, _, _| Err("the token can only be regenerated".into())),
    );
    d.push(
        Def::new(
            "localApi.regenerateToken",
            "localApi",
            &[],
            "Regenerate the token",
            Who::User,
            |_, _| Described::new(Descriptor::Action, Value::Null),
        )
        .confirm("Agents configured with the current token will be refused until they get the new one. Regenerate it?"),
    );
    // The stage.
    d.push(
        Def::new(
            "stage.enabled",
            "stage",
            &["stageEnabled"],
            "Stage window",
            Who::User,
            |s, _| Described::new(Descriptor::Boolean, Value::Bool(s.stage_enabled)),
        )
        .help("The assistant's page, served on 127.0.0.1: the Conversation tab of the Assistant, or a browser window of its own.")
        .set(|s, v, _| {
            s.stage_enabled = bool_of(v)?;
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "stage.surface",
            "stage",
            &["stageSurface"],
            "Show the stage",
            Who::UserAndAssistant,
            |s, _| {
                Described::new(
                    segmented(vec![
                        opt(
                            "stage.surface",
                            Some(StageSurface::App.as_str()),
                            "In this window",
                        ),
                        opt(
                            "stage.surface",
                            Some(StageSurface::Browser.as_str()),
                            "In a browser window",
                        ),
                    ]),
                    Value::from(s.stage_surface.as_str()),
                )
            },
        )
        .help("Where \u{201c}show yourself\u{201d} brings the assistant: the Assistant tab of this window, or a browser window of its own.")
        .set(|s, v, _| {
            s.stage_surface = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "stage.port",
            "stage",
            &["stagePort"],
            "Stage port",
            Who::User,
            |s, _| {
                Described::new(
                    Descriptor::Integer {
                        min: 1024,
                        max: 65535,
                        step: 1,
                        unit: None,
                    },
                    Value::from(s.stage_port),
                )
            },
        )
        .set(|s, v, _| {
            s.stage_port = v
                .as_u64()
                .and_then(|p| u16::try_from(p).ok())
                .filter(|p| crate::settings::valid_port(*p))
                .ok_or("expected a port from 1024 to 65535")?;
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "stage.token",
            "stage",
            &["stageToken"],
            "Stage token",
            Who::User,
            |s, _| {
                Described::new(
                    Descriptor::Secret {
                        set: s.stage_token.is_some(),
                        hint: s.stage_token.as_deref().map(mask_key),
                    },
                    Value::Null,
                )
                .unless(Some(Reason::new(
                    "generated",
                    "It is generated by the app and given only to the stage page.",
                )))
            },
        )
        .set(|_, _, _| Err("the stage token is generated by the app".into())),
    );
    d.push(
        Def::new(
            "stage.captions",
            "stage",
            &["stageCaptions"],
            "Show the conversation as text",
            Who::UserAndAssistant,
            |s, _| Described::new(Descriptor::Boolean, Value::Bool(s.stage_captions)),
        )
        .help("Live captions on the stage: what you say and what the assistant answers. Off, no text is shown unless you ask for it (\u{201c}show the text\u{201d}).")
        .set(|s, v, _| {
            s.stage_captions = bool_of(v)?;
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "stage.showIgnored",
            "stage",
            &["stageShowIgnored"],
            "Show why a sentence is ignored",
            Who::UserAndAssistant,
            |s, _| Described::new(Descriptor::Boolean, Value::Bool(s.stage_show_ignored)),
        )
        .help("When the assistant hears something and does not act on it (not your voice, too short, its own voice, asleep…), a short line says why for a few seconds. Never what was said.")
        .set(|s, v, _| {
            s.stage_show_ignored = bool_of(v)?;
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "stage.ignoredDetail",
            "stage",
            &["stageIgnoredDetail"],
            "Add the score and the rule (tuning)",
            Who::User,
            |s, _| Described::new(Descriptor::Boolean, Value::Bool(s.stage_ignored_detail)),
        )
        .help("For tuning the voice filter: the line also gives the voice score and the rule applied, as the log has them.")
        .set(|s, v, _| {
            s.stage_ignored_detail = bool_of(v)?;
            Ok(())
        }),
    );
    owner_defs(&mut d);
    interface_defs(&mut d);
    d
}

/// "My voice": the owner's name, their voice print and the gate, and the
/// replay of the first run. All the user's only: a voice must never turn
/// its own filter off, and the name is theirs.
fn owner_defs(d: &mut Vec<Def>) {
    d.push(
        Def::new(
            "owner.name",
            "owner",
            &["ownerName"],
            "Your first name",
            Who::User,
            |s, _| {
                Described::new(
                    Descriptor::String {
                        max_length: 40,
                        pattern: None,
                        suggestions: Vec::new(),
                        placeholder: None,
                    },
                    Value::from(s.owner_name.clone().unwrap_or_default()),
                )
            },
        )
        .help("The assistant calls you by it.")
        .set(|s, v, _| {
            let n = str_of(v)?.trim();
            if n.chars().count() > 40 {
                return Err("at most 40 characters".into());
            }
            s.owner_name = (!n.is_empty()).then(|| n.to_string());
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "owner.voicePrint",
            "owner",
            &[],
            "Voice print",
            Who::User,
            |_, ctx| {
                let k = "owner.voicePrint";
                let mut out = Described::new(
                    enum_of(vec![
                        opt(k, Some("present"), "Recorded"),
                        opt(k, Some("absent"), "Not recorded"),
                    ]),
                    Value::from(if ctx.owner.print.is_some() {
                        "present"
                    } else {
                        "absent"
                    }),
                )
                .unless(Some(Reason::new(
                    "recorded-by-voice",
                    "Record it with \u{201c}Record my voice\u{201d}.",
                )));
                // Turned off by the user, the print is kept and the filter
                // uses it again once turned on: said so, since an "off"
                // filter beside a recorded print read as a lost print.
                let kept = ctx.owner.gate == Some(GateState::Off(OffWhy::Disabled));
                out.help = Some(match &ctx.owner.print {
                    Some(p) => match &p.model {
                        Some(m) if kept => format!(
                            "Recorded on {}, model {m}. Kept while the filter is off: used again when it is on.",
                            date_of(p.created_ms)
                        ),
                        Some(m) => format!("Recorded on {}, model {m}.", date_of(p.created_ms)),
                        None => format!(
                            "Recorded on {}; waiting for the speaker recognition model.",
                            date_of(p.created_ms)
                        ),
                    },
                    None => "Not recorded.".into(),
                });
                out
            },
        )
        .set(|_, _, _| Err("the voice print is made by recording your voice".into())),
    );
    d.push(
        Def::new(
            "owner.voiceGate",
            "owner.filter",
            &["ownerVoiceGate"],
            "Listen only to my voice",
            Who::User,
            // Writable with or without a print: the user may turn the
            // filter off before it ever runs; the state below says why it
            // is off or on now.
            |s, _| {
                Described::new(
                    Descriptor::Boolean,
                    Value::Bool(s.owner_voice_gate.unwrap_or(true)),
                )
            },
        )
        .help(OWNER_GATE_HELP)
        .set(|s, v, _| {
            s.owner_voice_gate = Some(bool_of(v)?);
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "owner.gateState",
            "owner.filter",
            &[],
            "Voice filter",
            Who::User,
            |_, ctx| {
                let k = "owner.gateState";
                let options = [
                    ("on", "On"),
                    ("off-disabled", "Off"),
                    ("off-no-profile", "Off: no voice print"),
                    ("off-no-model", "Off: waiting for the model"),
                    ("off-needs-reenrolment", "Off: record your voice again"),
                    (
                        "off-assistant-voice-is-yours",
                        "Off: the assistant voice is yours",
                    ),
                    ("off-enrolling", "Off while recording"),
                ]
                .into_iter()
                .map(|(v, l)| opt(k, Some(v), l))
                .collect();
                let mut out =
                    Described::new(enum_of(options), Value::from(gate_value(ctx.owner.gate)))
                        .unless(Some(Reason::new(
                            "state",
                            "This is the filter's state now.",
                        )));
                out.help = Some(gate_help(ctx.owner.gate).into());
                out
            },
        )
        .set(|_, _, _| Err("the filter's state follows from the other settings".into())),
    );
    d.push(
        Def::new(
            "owner.strictness",
            "owner.filter",
            &["ownerStrictness"],
            "Strictness",
            Who::User,
            |s, _| {
                let k = "owner.strictness";
                Described::new(
                    segmented(vec![
                        opt(k, Some("lenient"), "Lenient"),
                        opt(k, Some("balanced"), "Balanced"),
                        opt(k, Some("strict"), "Strict"),
                    ]),
                    Value::from(s.owner_strictness.as_str()),
                )
            },
        )
        .help("Lenient lets more of your sentences through in noise; strict refuses a similar voice more often.")
        .set(|s, v, _| {
            s.owner_strictness =
                serde_json::from_value::<Strictness>(v.clone()).map_err(|e| e.to_string())?;
            Ok(())
        }),
    );
    d.push(
        Def::new(
            "owner.recordVoice",
            "owner",
            &[],
            "Record my voice",
            Who::User,
            |_, _| Described::new(Descriptor::Action, Value::Null),
        )
        .help("About 30 seconds of short sentences to read, on the assistant's stage."),
    );
    d.push(
        Def::new(
            "owner.deleteVoicePrint",
            "owner",
            &[],
            "Delete my voice print",
            Who::User,
            |_, ctx| {
                Described::new(Descriptor::Action, Value::Null).unless(
                    ctx.owner
                        .print
                        .is_none()
                        .then(|| Reason::new("no-voice-print", "There is no voice print.")),
                )
            },
        )
        .confirm("Your voice print and the recorded sentences will be deleted, and the assistant will listen to every voice again. Delete them?"),
    );
    d.push(
        Def::new(
            "init.replay",
            "owner",
            &[],
            "Replay the first-run setup",
            Who::User,
            |_, _| Described::new(Descriptor::Action, Value::Null),
        )
        .help("Shows the first-run steps again: the interface language, the models (those installed are not downloaded again), the audio check, the brain choice, your name, the assistant voice and the voice recording. Models, voices and settings are kept. To try a real installation from scratch without touching your data, launch the app with --first-run.")
        .confirm("The first-run steps will be shown again. Nothing is deleted: models, voices and settings stay. Replay them?"),
    );
}

/// The interface language (`ui_language.rs`): user only, like the audio
/// devices: it decides what the user can read.
fn interface_defs(d: &mut Vec<Def>) {
    d.push(
        Def::new(
            "ui.language",
            "interface",
            &["uiLanguage"],
            "Interface language",
            Who::User,
            |s, _| {
                let mut options = vec![opt("ui.language", None, "Follow the system")];
                // Each language in itself: never translated.
                options.extend(
                    crate::ui_language::AUTONYMS
                        .iter()
                        .map(|(code, name)| named(Some(*code), name)),
                );
                Described::new(enum_of(options), opt_str(s.ui_language.as_deref()))
            },
        )
        .help("The language of the menus, buttons and messages of the window. The assistant's language and each voice's language are chosen separately. A --lang argument or CLONE_STUDIO_LANG overrides it for one run.")
        .set(|s, v, _| {
            s.ui_language = match v {
                Value::Null => None,
                v => {
                    let code = str_of(v)?;
                    if !crate::ui_language::is_ui_locale(code) {
                        return Err(format!(
                            "unknown interface language {code:?}; expected null or one of {}",
                            crate::ui_language::UI_LOCALES.join(", ")
                        ));
                    }
                    Some(code.to_owned())
                }
            };
            Ok(())
        }),
    );
}

// ---------------------------------------------------------------- document

/// The document for `s`.
pub fn document(s: &Settings, ctx: &Ctx, revision: u64) -> Document {
    let defs = defs();
    let sections = SECTIONS
        .iter()
        .map(|(id, label)| Section {
            group: Some(section_presentation(id).0.into()),
            advanced: section_presentation(id).1,
            advanced_keys: defs
                .iter()
                .filter(|d| d.section == *id && advanced_setting(&d.key))
                .map(|d| d.key.clone())
                .collect(),
            id: (*id).into(),
            label_key: format!("settings.section.{id}"),
            label: (*label).into(),
            icon: SECTION_ICONS
                .iter()
                .find(|(s, _)| s == id)
                .map(|(_, icon)| (*icon).into()),
            settings: defs
                .iter()
                .filter(|d| d.section == *id)
                .map(|d| d.entry(s, ctx))
                .collect(),
        })
        .collect();
    Document {
        version: DOCUMENT_VERSION,
        revision,
        sections,
    }
}

/// A patch that went through.
#[derive(Debug, Clone)]
pub struct Applied {
    pub settings: Settings,
    pub effects: Vec<Effect>,
    pub results: BTreeMap<String, KeyResult>,
}

/// The order keys are applied in: the provider's details before the
/// provider (its option is enabled by them), a model before its effort.
fn rank(defs: &[Def], key: &str) -> (u8, usize) {
    let i = defs.iter().position(|d| d.key == key).unwrap_or(usize::MAX);
    (u8::from(key == "assistant.provider"), i)
}

/// Validates and applies `patch` for `actor`, all or nothing. Each key is
/// checked against the document as the keys before it left it (so a patch
/// may set a provider's key and choose it), then the cross-field rules run
/// (an effort the new model does not take is reset).
pub fn apply(
    current: &Settings,
    ctx: &Ctx,
    patch: &Map<String, Value>,
    actor: Actor,
) -> Result<Applied, BTreeMap<String, KeyResult>> {
    let defs = defs();
    let mut keys: Vec<&String> = patch.keys().collect();
    keys.sort_by_key(|k| rank(&defs, k));
    let mut next = current.clone();
    let mut results = BTreeMap::new();
    let mut failed = false;
    for key in keys {
        let value = &patch[key];
        let Some(def) = defs.iter().find(|d| &d.key == key) else {
            results.insert(
                key.clone(),
                KeyResult::failed(KeyCode::UnknownKey, format!("{key}: no such setting")),
            );
            failed = true;
            continue;
        };
        let mut switched_ctx;
        let mut context = ctx;
        // A patch that chooses the local model and the local provider is
        // judged on that model, whoever sends it (the provider is checked
        // last): the engine's selection follows only once the patch applies.
        if key == "assistant.provider"
            && value == "local"
            && let Some(target) = patch.get("assistant.local.model").and_then(Value::as_str)
        {
            switched_ctx = ctx.clone();
            switched_ctx.llm_selected = target.into();
            context = &switched_ctx;
        }
        let entry = def.entry(&next, context);
        let checked = check(&entry, value, actor)
            .and_then(|v| {
                if key == "assistant.provider" && actor == Actor::BrainSwitch {
                    let kind: ProviderKind = serde_json::from_value(v.clone())
                        .map_err(|e| (KeyCode::Invalid, e.to_string()))?;
                    if kind.is_cli()
                        && !ctx
                            .cli_status
                            .get(&kind)
                            .is_some_and(|st| st.usable && st.logged_in == Some(true))
                    {
                        return Err((
                            KeyCode::NotWritable,
                            "Check the program’s sign-in in Settings.".into(),
                        ));
                    }
                    if let Some(reason) = provider_missing(current, context, kind) {
                        return Err((KeyCode::NotWritable, reason.message));
                    }
                }
                Ok(v)
            })
            .and_then(|v| match &def.set {
                None => Err((
                    KeyCode::Invalid,
                    format!("{key}: this is an action, not a value"),
                )),
                Some(set) => {
                    set(&mut next, &v, ctx).map_err(|m| (KeyCode::Invalid, format!("{key}: {m}")))
                }
            });
        match checked {
            Ok(()) => {
                results.insert(key.clone(), KeyResult::ok());
            }
            Err((code, m)) => {
                results.insert(key.clone(), KeyResult::failed(code, m));
                failed = true;
            }
        }
    }
    if failed {
        for r in results.values_mut().filter(|r| r.ok) {
            *r = KeyResult::failed(
                KeyCode::NotApplied,
                "not applied: another change was refused",
            );
        }
        return Err(results);
    }
    fill_recommended(current, &mut next, ctx, patch);
    // A level the new model does not take would make every turn fail.
    for kind in ProviderKind::ALL {
        let eo = effort_options(&next, ctx, kind);
        let e = next.assistant_providers.get_mut(kind);
        if let Some(level) = &e.effort
            && !eo.levels.contains(level)
            && eo.source != EffortSource::Unverified
        {
            e.effort = None;
        }
    }
    Ok(Applied {
        effects: effects(current, &next),
        settings: next,
        results,
    })
}

/// A provider newly chosen that has no model of its own yet starts on the
/// model recommended for conversation (`provider::recommended`), with its
/// effort. A model or effort the user set (before, or in this patch) is
/// never replaced, and nothing changes for the provider already in use (no
/// migration of existing settings).
fn fill_recommended(
    current: &Settings,
    next: &mut Settings,
    ctx: &Ctx,
    patch: &Map<String, Value>,
) {
    let kind = next.assistant_provider;
    if kind == current.assistant_provider
        || matches!(kind, ProviderKind::Local | ProviderKind::Custom)
    {
        return;
    }
    let k = kind.as_str();
    if next.assistant_providers.get(kind).model.is_some()
        || patch.contains_key(&format!("assistant.{k}.model"))
    {
        return;
    }
    let listed = ctx
        .provider_models
        .get(&kind)
        .filter(|ms| !ms.is_empty())
        .cloned()
        .unwrap_or_else(|| catalog::suggested_model_list(kind));
    let Some(r) = recommended::recommended(kind, &listed) else {
        return;
    };
    let e = next.assistant_providers.get_mut(kind);
    e.model = Some(r.model);
    if e.effort.is_none() && !patch.contains_key(&format!("assistant.{k}.effort")) {
        e.effort = r.effort;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ctx() -> Ctx {
        Ctx {
            voices: vec![
                VoiceCtx {
                    id: "z1".into(),
                    name: "Ma voix rapide".into(),
                    model: ModelId::Zonos3Mini,
                    language: "fr".into(),
                    installed: true,
                },
                VoiceCtx {
                    id: "o1".into(),
                    name: "Ma voix".into(),
                    model: ModelId::Omnivoice,
                    language: "fr".into(),
                    installed: true,
                },
            ],
            llm_models: vec![
                Item::new("gemma", "Gemma 4 12B", true),
                Item::new("qwen", "Qwen 3.5 9B", false),
            ],
            llm_selected: "gemma".into(),
            llm_supported: true,
            llm_runtime_installed: true,
            stt_models: vec![Item::new("turbo", "Whisper turbo", true)],
            stt_active: Some("turbo".into()),
            inputs: vec![Item::new("mic1", "Built-in", true)],
            outputs: vec![Item::new("spk1", "Speakers", true)],
            provider_models: HashMap::new(),
            fresh_token: Some("ab".repeat(32)),
            cli_status: HashMap::new(),
            owner: OwnerCtx {
                print: Some(PrintCtx {
                    created_ms: 1_795_478_400_000,
                    model: Some("Test model".into()),
                }),
                gate: Some(GateState::On),
                assistant_print: None,
                assistant_print_pending: true,
            },
            default_voice_languages: vec!["de".into()],
            input_fallback: None,
            output_fallback: None,
            audiocpp_options: cs_engine::audiocpp::build_options("windows-x86_64", &[]),
            audiocpp_detected: Some(("windows-x64-vulkan-portable", "vulkan")),
        }
    }

    #[test]
    fn the_audiocpp_build_is_the_users_among_this_platforms() {
        let s = Settings::default();
        let c = ctx();
        let doc = document(&s, &c, 1);
        let e = doc.entry("models.audiocppBuild").unwrap();
        assert_eq!(e.value, json!("auto"));
        let Descriptor::Enum { options, .. } = &e.descriptor else {
            panic!("an enum");
        };
        let values: Vec<_> = options.iter().map(|o| o.value.as_deref()).collect();
        assert_eq!(
            values,
            [
                Some("auto"),
                Some("windows-x64-cuda13.3"),
                Some("windows-x64-vulkan-portable"),
                Some("cpu")
            ]
        );
        assert!(options[0].label.contains("windows-x64-vulkan-portable"));
        // CUDA without an NVIDIA adapter: offered, with its warning.
        assert!(options[1].hint.is_some());
        // Neither the assistant nor an agent may change it.
        let err = apply(
            &s,
            &c,
            &patch(json!({"models.audiocppBuild": "cpu"})),
            Actor::Assistant,
        )
        .unwrap_err();
        assert_eq!(err["models.audiocppBuild"].code, KeyCode::Forbidden);
        let err = apply(
            &s,
            &c,
            &patch(json!({"models.audiocppBuild": "ubuntu-x64-cuda12.8"})),
            Actor::User,
        )
        .unwrap_err();
        assert_eq!(err["models.audiocppBuild"].code, KeyCode::Invalid);
        let a = apply(
            &s,
            &c,
            &patch(json!({"models.audiocppBuild": "windows-x64-cuda13.3"})),
            Actor::User,
        )
        .unwrap();
        assert_eq!(
            a.settings.audiocpp_build.as_deref(),
            Some("windows-x64-cuda13.3")
        );
        assert!(a.effects.contains(&Effect::AudiocppBuild));
        let doc = document(&a.settings, &c, 1);
        assert_eq!(
            doc.entry("models.audiocppBuild").unwrap().value,
            json!("windows-x64-cuda13.3")
        );
        // Back to automatic: no value stored.
        let b = apply(
            &a.settings,
            &c,
            &patch(json!({"models.audiocppBuild": "auto"})),
            Actor::User,
        )
        .unwrap();
        assert_eq!(b.settings.audiocpp_build, None);
        // A stored build this platform does not have reads as automatic.
        let odd = Settings {
            audiocpp_build: Some("windows-x64-cuda12.4".into()),
            ..Settings::default()
        };
        assert_eq!(
            document(&odd, &c, 1)
                .entry("models.audiocppBuild")
                .unwrap()
                .value,
            json!("auto")
        );
    }

    /// One entry per language, as the window's "Voices per language" block
    /// reads them: the main voice's language has nothing to choose, a
    /// language nothing can speak is not writable, a ready-made voice that
    /// could be adopted is said on "Ask", and a stored choice can always be
    /// reset.
    #[test]
    fn the_voice_for_each_language_says_what_can_be_chosen() {
        let mut s = Settings::default();
        let c = ctx();
        let doc = document(&s, &c, 1);
        let fr = doc.entry("assistant.voiceFor.fr").unwrap();
        assert_eq!(fr.reason.as_ref().unwrap().code, "main-language");
        let de = doc.entry("assistant.voiceFor.de").unwrap();
        assert!(de.writable);
        let Descriptor::Enum { options, .. } = &de.descriptor else {
            panic!("an enum");
        };
        assert_eq!(
            options[0].hint_key.as_deref(),
            Some("settings.assistant.voiceFor.offersDefault")
        );
        let ja = doc.entry("assistant.voiceFor.ja").unwrap();
        assert_eq!(ja.reason.as_ref().unwrap().code, "no-voice");
        // A stored choice whose voice is gone stays resettable.
        s.voice_by_language.insert("ja".into(), "gone".into());
        let doc = document(&s, &c, 2);
        assert!(doc.entry("assistant.voiceFor.ja").unwrap().writable);
        let a = apply(
            &s,
            &c,
            &patch(json!({"assistant.voiceFor.ja": null})),
            Actor::User,
        )
        .unwrap();
        assert!(!a.settings.voice_by_language.contains_key("ja"));
    }

    /// The owner's voice filter: the user's alone, never the assistant's
    /// (nor an outside agent's, which acts as the assistant); its state
    /// says why it is off, the clone conflict included, without rewriting
    /// the setting.
    #[test]
    fn the_voice_filter_is_the_users_and_its_state_is_explained() {
        let s = Settings::default();
        let mut c = ctx();
        for (key, v) in [
            ("owner.voiceGate", json!(false)),
            ("owner.strictness", json!("lenient")),
            ("owner.name", json!("Mallory")),
        ] {
            let err = apply(&s, &c, &patch(json!({key: v})), Actor::Assistant).unwrap_err();
            assert_eq!(err[key].code, KeyCode::Forbidden, "{key}");
        }
        // Neither way, by any model's path: a spoken order reaches it only
        // through the host's own check of the owner's voice
        // (`owner::spoken_filter_off`), as the user.
        for actor in [Actor::Assistant, Actor::BrainSwitch] {
            for on in [false, true] {
                let err = apply(&s, &c, &patch(json!({"owner.voiceGate": on})), actor).unwrap_err();
                assert_eq!(err["owner.voiceGate"].code, KeyCode::Forbidden, "{actor:?}");
            }
        }
        let a = apply(
            &s,
            &c,
            &patch(json!({"owner.voiceGate": false, "owner.name": "John"})),
            Actor::User,
        )
        .unwrap();
        assert_eq!(a.settings.owner_voice_gate, Some(false));
        assert_eq!(a.settings.owner_name.as_deref(), Some("John"));
        // The print and the state are read-only, for everyone.
        assert!(
            apply(
                &s,
                &c,
                &patch(json!({"owner.voicePrint": "absent"})),
                Actor::User
            )
            .is_err()
        );
        let doc = document(&s, &c, 1);
        assert_eq!(doc.entry("owner.voicePrint").unwrap().value, "present");
        assert!(
            doc.entry("owner.voicePrint")
                .unwrap()
                .help
                .as_deref()
                .unwrap()
                .contains("2026-11-24")
        );
        assert_eq!(doc.entry("owner.voiceGate").unwrap().value, true);
        // Turned off by the user: the print is said kept, used again.
        let print_help = |gate| {
            let mut c = c.clone();
            c.owner.gate = Some(gate);
            document(&s, &c, 1)
                .entry("owner.voicePrint")
                .unwrap()
                .help
                .clone()
                .unwrap()
        };
        let h = print_help(GateState::Off(OffWhy::Disabled));
        assert!(h.contains("Kept while the filter is off"), "{h}");
        assert!(h.contains("2026-11-24"));
        let h = print_help(GateState::On);
        assert!(!h.contains("Kept"), "{h}");
        c.owner.gate = Some(GateState::Off(OffWhy::AssistantVoiceIsYours));
        let doc = document(&s, &c, 2);
        let e = doc.entry("owner.gateState").unwrap();
        assert_eq!(e.value, "off-assistant-voice-is-yours");
        assert!(
            e.help
                .as_deref()
                .unwrap()
                .contains("another assistant voice")
        );
        // The setting itself is untouched by the conflict.
        assert_eq!(doc.entry("owner.voiceGate").unwrap().value, true);
        // No print: the switch is still there and writable (the user may
        // turn the filter off before it ever runs), the state says why it
        // is off; both under their own section, with the print's icon.
        c.owner = OwnerCtx::default();
        let doc = document(&s, &c, 3);
        assert!(doc.entry("owner.voiceGate").unwrap().writable);
        assert_eq!(
            doc.entry("owner.gateState").unwrap().value,
            "off-no-profile"
        );
        let filter = doc
            .sections
            .iter()
            .find(|x| x.id == "owner.filter")
            .unwrap();
        assert_eq!(filter.icon.as_deref(), Some("voicePrint"));
        let keys: Vec<_> = filter.settings.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(
            keys,
            ["owner.voiceGate", "owner.gateState", "owner.strictness"]
        );
        let a = apply(
            &s,
            &c,
            &patch(json!({"owner.voiceGate": false})),
            Actor::User,
        )
        .unwrap();
        assert_eq!(a.settings.owner_voice_gate, Some(false));
        assert_eq!(date_of(0), "1970-01-01");
    }

    /// A chosen device the session fell back from stays the value, and its
    /// option says what is used meanwhile; the other kind is untouched.
    #[test]
    fn a_device_fallback_shows_on_the_chosen_option() {
        let hint = |doc: &cs_server::settings::Document, key: &str, id: &str| {
            let e = doc.entry(key).unwrap();
            let Descriptor::Enum { options, .. } = &e.descriptor else {
                panic!("{key}");
            };
            let o = options
                .iter()
                .find(|o| o.value.as_deref() == Some(id))
                .unwrap();
            (e.value.clone(), o.hint_key.clone(), o.hint.clone())
        };
        let s = Settings {
            input_device_id: Some("mic1".into()),
            output_device_id: Some("gone".into()),
            ..Settings::default()
        };
        let mut c = ctx();
        c.input_fallback = Some("Built-in".into());
        c.output_fallback = Some("Speakers".into());
        let doc = document(&s, &c, 1);
        assert_eq!(
            hint(&doc, "audio.inputDevice", "mic1"),
            (
                json!("mic1"),
                Some("settings.device.fallback".into()),
                Some("Not available now: using Built-in".into())
            )
        );
        // Not listed any more: still shown, with the fallback's words.
        assert_eq!(
            hint(&doc, "audio.outputDevice", "gone"),
            (
                json!("gone"),
                Some("settings.device.fallback".into()),
                Some("Not available now: using Speakers".into())
            )
        );
        let doc = document(&s, &ctx(), 2);
        assert_eq!(hint(&doc, "audio.inputDevice", "mic1").1, None);
        assert_eq!(
            hint(&doc, "audio.outputDevice", "gone").1.as_deref(),
            Some("settings.device.missing")
        );
    }

    /// The lists of things where one is in use put it first
    /// (`cs_server::current`); scales and languages keep their order.
    #[test]
    fn the_option_in_use_comes_first() {
        let values = |doc: &cs_server::settings::Document, key: &str| -> Vec<Option<String>> {
            match &doc.entry(key).unwrap().descriptor {
                Descriptor::Enum { options, .. }
                | Descriptor::String {
                    suggestions: options,
                    ..
                } => options.iter().map(|o| o.value.clone()).collect(),
                d => panic!("{key}: {d:?}"),
            }
        };
        let mut c = ctx();
        c.inputs.push(Item::new("usb", "USB mic", false));
        let s = Settings {
            // Second in storage order.
            assistant_voice_id: Some("o1".into()),
            assistant_provider: ProviderKind::CodexCli,
            input_device_id: Some("usb".into()),
            last_model_id: Some(ModelId::Zonos3Mini),
            ..Settings::default()
        };
        let doc = document(&s, &c, 1);
        let v = values(&doc, "assistant.voice");
        assert_eq!(v[0].as_deref(), Some("o1"));
        assert_eq!(v[1], None, "then Automatic, then the others in order");
        assert_eq!(v[2].as_deref(), Some("z1"));
        assert_eq!(
            values(&doc, "assistant.provider")[0].as_deref(),
            Some("codex-cli")
        );
        let mics = values(&doc, "audio.inputDevice");
        assert_eq!(mics[0].as_deref(), Some("usb"));
        assert_eq!(mics[1], None, "the system default second");
        assert_eq!(
            values(&doc, "voices.defaultModel")[0].as_deref(),
            Some("zonos3-mini")
        );
        // Following the default: as before.
        let doc = document(&Settings::default(), &c, 2);
        assert_eq!(values(&doc, "audio.inputDevice")[0], None);
        assert_eq!(values(&doc, "assistant.voice")[0], None);
        assert_eq!(values(&doc, "assistant.voice")[1].as_deref(), Some("z1"));
    }

    /// The voice last used with each model is remembered from any path,
    /// a switch back finds it, a deleted voice is forgotten.
    #[test]
    fn the_last_voice_of_each_model_is_remembered() {
        let c = ctx();
        let s = Settings::default();
        let s = apply(
            &s,
            &c,
            &patch(json!({"assistant.voice": "z1"})),
            Actor::Assistant,
        )
        .unwrap()
        .settings;
        let s = apply(
            &s,
            &c,
            &patch(json!({"assistant.voice": "o1"})),
            Actor::User,
        )
        .unwrap()
        .settings;
        assert_eq!(
            s.last_voice_by_model.get("zonos3-mini").map(String::as_str),
            Some("z1")
        );
        assert_eq!(
            s.last_voice_by_model.get("omnivoice").map(String::as_str),
            Some("o1")
        );
        let mut s = s;
        crate::commands::forget_voice_in(&mut s, "z1");
        assert!(!s.last_voice_by_model.contains_key("zonos3-mini"));
        assert!(s.last_voice_by_model.contains_key("omnivoice"));
    }

    fn patch(v: serde_json::Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    /// Every leaf of the settings file, as a JSON path.
    fn leaves(v: &Value, prefix: &str, out: &mut Vec<String>) {
        match v {
            // An empty map (a map field by default) is one field.
            Value::Object(m) if !m.is_empty() => {
                for (k, v) in m {
                    let p = if prefix.is_empty() {
                        k.clone()
                    } else {
                        format!("{prefix}.{k}")
                    };
                    leaves(v, &p, out);
                }
            }
            _ => out.push(prefix.to_string()),
        }
    }

    #[test]
    fn a_confirmed_manifest_install_can_select_the_model_for_new_voices() {
        let applied = apply(
            &Settings::default(),
            &ctx(),
            &patch(json!({"voices.defaultModel": "qwen3-tts-audiocpp"})),
            Actor::User,
        )
        .unwrap();
        assert_eq!(
            applied.settings.last_model_id,
            Some(ModelId::from_static("qwen3-tts-audiocpp"))
        );
    }

    #[test]
    fn every_setting_is_described_and_every_description_is_a_setting() {
        let mut fields = Vec::new();
        leaves(
            &serde_json::to_value(Settings::default()).unwrap(),
            "",
            &mut fields,
        );
        let defs = defs();
        let described: Vec<&str> = defs
            .iter()
            .flat_map(|d| d.fields.iter().map(String::as_str))
            .collect();
        for f in &fields {
            let n = described.iter().filter(|d| *d == f).count();
            let internal = INTERNAL_FIELDS.contains(&f.as_str());
            assert!(
                n == 1 && !internal || n == 0 && internal,
                "field {f}: described {n} time(s), internal {internal}"
            );
        }
        for d in &described {
            // The generated family: each field one model's declared
            // parameter.
            if let Some(rest) = d.strip_prefix("modelParams.") {
                let (model, key) = rest.split_once('.').expect("model.key");
                assert!(
                    cs_engine::model_params::declared_by_id(model)
                        .iter()
                        .any(|p| p.key == key),
                    "{d}"
                );
                continue;
            }
            // The family of voices per language: one entry per app language.
            if let Some(lang) = d.strip_prefix("voiceByLanguage.") {
                assert!(cs_agent::answer_lang::LANGUAGES.contains(&lang), "{d}");
                continue;
            }
            assert!(
                fields.iter().any(|f| f == d),
                "descriptor field {d} does not exist"
            );
        }
        for f in INTERNAL_FIELDS {
            assert!(
                fields.iter().any(|x| x == f),
                "internal field {f} does not exist"
            );
        }
        // Keys are unique; every section exists and has settings; actions
        // write no field.
        let mut keys: Vec<&str> = defs.iter().map(|d| d.key.as_str()).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), defs.len());
        for d in &defs {
            assert!(SECTIONS.iter().any(|(id, _)| *id == d.section), "{}", d.key);
            assert_eq!(
                d.is_action(),
                d.fields.is_empty() && d.set.is_none(),
                "{}",
                d.key
            );
        }
        for (id, _) in SECTIONS {
            assert!(defs.iter().any(|d| d.section == *id), "empty section {id}");
        }
    }

    /// Who may change what: the table the report and AGENTS.md give.
    #[test]
    fn the_permission_table() {
        use Who::*;
        let expected: &[(&str, Who)] = &[
            ("assistant.provider", UserAndAssistant), // to `local` only, see below
            ("assistant.local.model", UserAndBrainSwitch),
            ("assistant.local.thinking", UserAndBrainSwitch),
            ("assistant.anthropic.apiKey", User),
            ("assistant.anthropic.testConnection", User),
            ("assistant.anthropic.refreshModels", User),
            ("assistant.anthropic.model", UserAndBrainSwitch),
            ("assistant.anthropic.effort", UserAndBrainSwitch),
            ("assistant.anthropic.privacy", User),
            ("assistant.openai.apiKey", User),
            ("assistant.openai.testConnection", User),
            ("assistant.openai.refreshModels", User),
            ("assistant.openai.model", UserAndBrainSwitch),
            ("assistant.openai.effort", UserAndBrainSwitch),
            ("assistant.openai.privacy", User),
            ("assistant.google.apiKey", User),
            ("assistant.google.testConnection", User),
            ("assistant.google.refreshModels", User),
            ("assistant.google.model", UserAndBrainSwitch),
            ("assistant.google.effort", UserAndBrainSwitch),
            ("assistant.google.privacy", User),
            ("assistant.custom.baseUrl", User),
            ("assistant.custom.vision", User),
            ("assistant.custom.apiKey", User),
            ("assistant.custom.testConnection", User),
            ("assistant.custom.refreshModels", User),
            ("assistant.custom.model", UserAndBrainSwitch),
            ("assistant.custom.effort", UserAndBrainSwitch),
            ("assistant.custom.privacy", User),
            ("assistant.claude-cli.cliPath", User),
            ("assistant.claude-cli.testConnection", User),
            ("assistant.claude-cli.model", UserAndBrainSwitch),
            ("assistant.claude-cli.effort", UserAndBrainSwitch),
            ("assistant.claude-cli.privacy", User),
            ("assistant.codex-cli.cliPath", User),
            ("assistant.codex-cli.testConnection", User),
            ("assistant.codex-cli.refreshModels", User),
            ("assistant.codex-cli.model", UserAndBrainSwitch),
            ("assistant.codex-cli.effort", UserAndBrainSwitch),
            ("assistant.codex-cli.privacy", User),
            ("assistant.agy-cli.cliPath", User),
            ("assistant.agy-cli.testConnection", User),
            ("assistant.agy-cli.refreshModels", User),
            ("assistant.agy-cli.model", UserAndBrainSwitch),
            ("assistant.agy-cli.effort", UserAndBrainSwitch),
            ("assistant.agy-cli.privacy", User),
            ("assistant.opencode-cli.cliPath", User),
            ("assistant.opencode-cli.testConnection", User),
            ("assistant.opencode-cli.refreshModels", User),
            ("assistant.opencode-cli.model", UserAndBrainSwitch),
            ("assistant.opencode-cli.effort", UserAndBrainSwitch),
            ("assistant.opencode-cli.privacy", User),
            ("assistant.voice", UserAndAssistant),
            ("assistant.speak", UserAndAssistant),
            ("assistant.voiceFollowsLanguage", UserAndAssistant),
            ("assistant.voiceFor.fr", UserAndAssistant),
            ("assistant.voiceFor.en", UserAndAssistant),
            ("assistant.voiceFor.de", UserAndAssistant),
            ("assistant.voiceFor.es", UserAndAssistant),
            ("assistant.voiceFor.it", UserAndAssistant),
            ("assistant.voiceFor.pt", UserAndAssistant),
            ("assistant.voiceFor.nl", UserAndAssistant),
            ("assistant.voiceFor.zh", UserAndAssistant),
            ("assistant.voiceFor.ja", UserAndAssistant),
            ("assistant.voiceFor.ko", UserAndAssistant),
            ("assistant.voiceFor.ar", UserAndAssistant),
            ("assistant.voiceFor.he", UserAndAssistant),
            ("models.params.omnivoice.profile", User),
            ("models.params.chatterbox-mtl.exaggeration", User),
            ("models.params.chatterbox-mtl.cfg_weight", User),
            ("models.params.qwen3-tts-audiocpp.seed", User),
            ("models.params.qwen3-tts-audiocpp.max_tokens", User),
            ("assistant.voicePrint", User),
            ("assistant.language", UserAndAssistant),
            ("assistant.name", UserAndAssistant),
            ("assistant.nameSpellings", UserAndAssistant),
            ("assistant.acknowledgements", UserAndAssistant),
            ("assistant.greeting", UserAndAssistant),
            ("assistant.interpreter", User),
            ("assistant.web", User),
            ("assistant.privacy", User),
            ("assistant.webSearchUrl", User),
            ("assistant.webSessions", User),
            ("assistant.forgetWebSessions", User),
            ("huggingface.token", User),
            ("huggingface.importCliToken", User),
            ("channels.telegram.enabled", User),
            ("channels.telegram.botToken", User),
            ("channels.telegram.allowedUserId", User),
            ("channels.telegram.chatId", User),
            ("channels.telegram.testConnection", User),
            ("channels.voiceSummaries", User),
            ("channels.discord.enabled", User),
            ("channels.discord.botToken", User),
            ("channels.discord.allowedUserId", User),
            ("channels.discord.channelId", User),
            ("channels.discord.testConnection", User),
            ("downloads.maxGb", User),
            ("downloads.clear", User),
            ("storage.modelsFolder", User),
            ("storage.modelsLocation", User),
            ("storage.restartNow", User),
            ("guides.list", User),
            ("guides.openFolder", User),
            ("languages.list", User),
            ("languages.openFolder", User),
            ("handsFree.responsiveness", UserAndAssistant),
            ("handsFree.interruption", UserAndAssistant),
            ("handsFree.atLaunch", User),
            ("presence.style", UserAndAssistant),
            ("audio.inputDevice", User),
            ("audio.outputDevice", User),
            ("speechToText.model", User),
            ("voices.cleanReference", User),
            ("voices.defaultModel", User),
            ("models.audiocppBuild", User),
            ("localApi.enabled", User),
            ("localApi.port", User),
            ("localApi.token", User),
            ("localApi.regenerateToken", User),
            ("stage.enabled", User),
            ("stage.surface", UserAndAssistant),
            ("stage.port", User),
            ("stage.token", User),
            ("stage.captions", UserAndAssistant),
            ("stage.showIgnored", UserAndAssistant),
            ("stage.ignoredDetail", User),
            ("owner.name", User),
            ("owner.voicePrint", User),
            ("owner.voiceGate", User),
            ("owner.gateState", User),
            ("owner.strictness", User),
            ("owner.recordVoice", User),
            ("owner.deleteVoicePrint", User),
            ("init.replay", User),
            ("ui.language", User),
        ];
        let mut expected = expected.to_vec();
        if cfg!(windows) {
            let i = expected
                .iter()
                .position(|(k, _)| *k == "handsFree.atLaunch")
                .unwrap();
            expected.insert(i + 1, ("handsFree.otherSounds", User));
        }
        let defs = defs();
        let actual: Vec<(&str, Who)> = defs.iter().map(|d| (d.key.as_str(), d.who)).collect();
        assert_eq!(actual, expected);
        // The provider: back to this computer only.
        let doc = document(&Settings::default(), &ctx(), 1);
        let Descriptor::Enum { options, .. } = &doc.entry("assistant.provider").unwrap().descriptor
        else {
            panic!()
        };
        for o in options {
            let local = o.value.as_deref() == Some("local");
            assert_eq!(o.who.allows(Actor::Assistant), local, "{:?}", o.value);
        }
    }

    /// A plausible new value for each setting, to probe permissions with.
    fn probe(e: &Entry) -> Value {
        match &e.descriptor {
            Descriptor::Boolean => Value::Bool(!e.value.as_bool().unwrap_or(false)),
            Descriptor::Enum { options, .. } => options
                .iter()
                .rev()
                .find(|o| !o.disabled)
                .map(|o| opt_str(o.value.as_deref()))
                .unwrap_or(Value::Null),
            Descriptor::Integer { min, .. } => Value::from(*min),
            Descriptor::Number { min, .. } => Value::from(*min),
            Descriptor::String { .. } => Value::from("Alfred"),
            Descriptor::StringList { .. } => json!(["Alfredo"]),
            Descriptor::Secret { .. } => Value::from("sk-test-0123456789"),
            Descriptor::Action | Descriptor::Info => Value::Bool(true),
        }
    }

    #[test]
    fn every_descriptor_permission_is_enforced() {
        let mut s = Settings::default();
        s.assistant_providers.anthropic.api_key = Some("sk-ant-secret-0123456789".into());
        s.assistant_providers.custom.base_url = Some("https://llm.example.com/v1".into());
        let c = ctx();
        let doc = document(&s, &c, 1);
        for e in doc.entries() {
            let r = apply(
                &s,
                &c,
                &patch(json!({e.key.clone(): probe(e)})),
                Actor::Assistant,
            );
            if e.who == Who::User {
                let err = r.expect_err(&e.key);
                assert_eq!(err[&e.key].code, KeyCode::Forbidden, "{}", e.key);
                assert!(
                    err[&e.key]
                        .message
                        .as_deref()
                        .unwrap()
                        .contains("only be changed by the user")
                );
            } else if let Ok(a) = r {
                // What the assistant may change goes through (when valid).
                assert!(a.results[&e.key].ok, "{}", e.key);
            }
        }
        // And the user may change them all (when valid and writable).
        let r = apply(
            &s,
            &c,
            &patch(json!({"handsFree.atLaunch": false, "localApi.port": 50000})),
            Actor::User,
        )
        .unwrap();
        assert!(!r.settings.hands_free_at_launch && r.settings.local_api_port == 50000);
    }

    #[test]
    fn the_download_cap_is_the_users_in_whole_gb() {
        let s = Settings::default();
        let c = ctx();
        assert_eq!(s.downloads_max_gb, 5);
        assert_eq!(crate::settings::download_cap_bytes(&s), 5_000_000_000);
        for bad in [json!(0), json!(501), json!(2.5), json!("5")] {
            let err =
                apply(&s, &c, &patch(json!({"downloads.maxGb": bad})), Actor::User).unwrap_err();
            assert_eq!(err["downloads.maxGb"].code, KeyCode::Invalid);
        }
        let err = apply(
            &s,
            &c,
            &patch(json!({"downloads.maxGb": 20})),
            Actor::Assistant,
        )
        .unwrap_err();
        assert_eq!(err["downloads.maxGb"].code, KeyCode::Forbidden);
        let a = apply(&s, &c, &patch(json!({"downloads.maxGb": 20})), Actor::User).unwrap();
        assert_eq!(a.settings.downloads_max_gb, 20);
        assert!(a.effects.contains(&Effect::DownloadCap(20_000_000_000)));
        // A file with nonsense keeps the default.
        let f: Settings = serde_json::from_value(json!({"downloadsMaxGb": "lots"})).unwrap();
        assert_eq!(f.downloads_max_gb, 5);
    }

    #[test]
    fn a_patch_is_applied_whole_or_not_at_all() {
        let s = Settings::default();
        let c = ctx();
        let err = apply(
            &s,
            &c,
            &patch(json!({"assistant.speak": false, "assistant.anthropic.apiKey": "sk-ant-x"})),
            Actor::Assistant,
        )
        .unwrap_err();
        assert_eq!(err["assistant.speak"].code, KeyCode::NotApplied);
        assert_eq!(err["assistant.anthropic.apiKey"].code, KeyCode::Forbidden);
        let err = apply(
            &s,
            &c,
            &patch(
                json!({"assistant.speak": false, "handsFree.responsiveness": "instant", "nope": 1}),
            ),
            Actor::User,
        )
        .unwrap_err();
        assert_eq!(err["handsFree.responsiveness"].code, KeyCode::Invalid);
        assert_eq!(err["nope"].code, KeyCode::UnknownKey);
        assert_eq!(err["assistant.speak"].code, KeyCode::NotApplied);
        // Valid together.
        let a = apply(
            &s,
            &c,
            &patch(
                json!({"assistant.speak": false, "handsFree.responsiveness": "patient",
                          "presence.style": "orb", "assistant.name": " Alfred ",
                          "assistant.nameSpellings": ["Alfredo", "alfredo", ""]}),
            ),
            Actor::Assistant,
        )
        .unwrap();
        assert!(!a.settings.assistant_speak);
        assert_eq!(
            a.settings.hands_free_responsiveness,
            Responsiveness::Patient
        );
        assert_eq!(a.settings.presence_style, PresenceStyle::Orb);
        assert_eq!(a.settings.assistant_name, "Alfred");
        assert_eq!(a.settings.assistant_name_spellings, ["Alfredo", "alfredo"]);
        // The stage follows the new style at once.
        assert_eq!(a.effects, [Effect::ListenerConfig, Effect::Stage]);
    }

    #[test]
    fn values_are_validated() {
        let s = Settings::default();
        let c = ctx();
        let bad = |p: serde_json::Value| apply(&s, &c, &patch(p), Actor::User).is_err();
        assert!(bad(json!({"assistant.name": "N0va"})));
        assert!(bad(json!({"assistant.name": ""})));
        assert!(bad(json!({"assistant.voice": "gone"})));
        assert!(
            bad(json!({"assistant.local.model": "qwen"})),
            "not installed"
        );
        assert!(
            bad(json!({"assistant.custom.baseUrl": "http://example.com/v1"})),
            "http off loopback"
        );
        assert!(bad(json!({"localApi.port": 80})));
        assert!(bad(json!({"localApi.token": "x"})));
        assert!(
            bad(json!({"localApi.regenerateToken": true})),
            "actions are run, not patched"
        );
        assert!(bad(json!({"assistant.language": "xx"})));
        assert!(!bad(json!({"assistant.language": "de"})));
        assert!(
            bad(json!({"assistant.provider": "anthropic"})),
            "no key yet"
        );
        assert!(bad(json!({"assistant.nameSpellings": ["!!"]})));
        assert!(!bad(json!({"assistant.voice": null})));
        assert!(!bad(json!({"assistant.voice": "o1"})));
        assert!(!bad(json!({"audio.inputDevice": "mic1"})));
        assert!(bad(json!({"audio.inputDevice": "mic9"})));
    }

    #[test]
    fn switch_needs_a_set_up_provider_and_cannot_set_it_up() {
        let mut s = Settings::default();
        let c = ctx();
        let switch = patch(
            json!({"assistant.provider":"anthropic","assistant.anthropic.model":"claude-opus-5-5"}),
        );
        // No key: not ready.
        assert!(apply(&s, &c, &switch, Actor::BrainSwitch).is_err());
        // A key is all it needs: no agreement is asked.
        s.assistant_providers.anthropic.api_key = Some("test-key".into());
        assert_eq!(
            apply(&s, &c, &switch, Actor::BrainSwitch)
                .unwrap()
                .settings
                .assistant_provider,
            ProviderKind::Anthropic
        );
        for (key, value) in [
            ("assistant.anthropic.apiKey", json!("replacement")),
            ("assistant.custom.baseUrl", json!("https://example.org")),
        ] {
            assert_eq!(
                apply(&s, &c, &patch(json!({key:value})), Actor::BrainSwitch).unwrap_err()[key]
                    .code,
                KeyCode::Forbidden
            );
        }
        // The privacy notice is information: nothing to set, by anyone.
        let r = apply(
            &s,
            &c,
            &patch(json!({"assistant.anthropic.privacy": true})),
            Actor::User,
        )
        .unwrap_err();
        assert_eq!(r["assistant.anthropic.privacy"].code, KeyCode::Invalid);
    }

    #[test]
    fn a_cli_provider_needs_a_ready_program_and_the_user() {
        let s = Settings::default();
        let mut c = ctx();
        // The choice alone: no key, no URL, no agreement.
        let a = apply(
            &s,
            &c,
            &patch(json!({"assistant.provider": "claude-cli",
                          "assistant.claude-cli.model": "haiku", "assistant.claude-cli.effort": "low"})),
            Actor::User,
        )
        .unwrap();
        assert_eq!(a.settings.assistant_provider, ProviderKind::ClaudeCli);
        assert!(a.effects.contains(&Effect::UnloadLlm));
        // Back to local: the private MCP instance stops.
        let back = apply(
            &a.settings,
            &c,
            &patch(json!({"assistant.provider": "local"})),
            Actor::Assistant,
        )
        .unwrap();
        assert!(back.effects.contains(&Effect::StopCliTools));
        // The assistant may not choose it, even when everything is ready.
        let err = apply(
            &a.settings,
            &c,
            &patch(json!({"assistant.provider": "codex-cli"})),
            Actor::Assistant,
        )
        .unwrap_err();
        assert!(err.values().any(|r| r.code == KeyCode::Forbidden));
        // A program that is not ready: refused with its own reason.
        let mut st = cs_agent::cli::discover::CliStatus {
            installed: true,
            path: Some("/x/claude".into()),
            version: Some("2.1.330".into()),
            minimum_version: "2.1.330".into(),
            logged_in: Some(false),
            account: None,
            usable: false,
            problem: Some("cli-not-logged-in".into()),
            message: Some("run `claude auth login`".into()),
            login_command: "claude auth login".into(),
            checked_at: 0,
        };
        c.cli_status.insert(ProviderKind::ClaudeCli, st.clone());
        let ok = s.clone();
        let r = provider_missing(&ok, &c, ProviderKind::ClaudeCli).unwrap();
        assert_eq!(r.code, "cli-not-logged-in");
        st.usable = true;
        c.cli_status.insert(ProviderKind::ClaudeCli, st);
        assert!(provider_missing(&ok, &c, ProviderKind::ClaudeCli).is_none());
        // Paths are full paths; models cannot look like options.
        for bad in [
            json!({"assistant.claude-cli.cliPath": "claude"}),
            json!({"assistant.claude-cli.model": "--dangerously-skip-permissions"}),
        ] {
            assert!(
                apply(&s, &c, &patch(bad.clone()), Actor::User).is_err(),
                "{bad}"
            );
        }
        // A full path as the OS writes one.
        let full = if cfg!(windows) {
            r"C:\Tools\codex.exe"
        } else {
            "/opt/codex"
        };
        let a = apply(
            &s,
            &c,
            &patch(json!({ "assistant.codex-cli.cliPath": full })),
            Actor::User,
        )
        .unwrap();
        assert_eq!(
            a.settings.assistant_providers.codex_cli.cli_path.as_deref(),
            Some(full)
        );
        assert!(
            a.effects
                .contains(&Effect::ForgetModels(ProviderKind::CodexCli))
        );
    }

    #[test]
    fn a_new_brain_starts_on_the_recommended_model_but_never_over_a_choice() {
        let mut s = Settings::default();
        s.assistant_providers.anthropic.api_key = Some("test-key".into());
        let c = ctx();
        let choose = |s: &Settings, p: serde_json::Value| {
            let a = apply(s, &c, &patch(p), Actor::User).unwrap().settings;
            let e = a.assistant_providers.get(a.assistant_provider);
            (e.model.clone(), e.effort.clone())
        };
        let some = |m: &str, e: &str| (Some(m.to_string()), Some(e.to_string()));
        // Nothing chosen yet: the fast tier at low effort.
        assert_eq!(
            choose(&s, json!({"assistant.provider": "claude-cli"})),
            some("haiku", "low")
        );
        assert_eq!(
            choose(&s, json!({"assistant.provider": "anthropic"})),
            some("claude-haiku-5-5", "low")
        );
        // A model chosen in the same patch, or before, stays; so does an effort.
        assert_eq!(
            choose(
                &s,
                json!({"assistant.provider": "claude-cli", "assistant.claude-cli.model": "opus"})
            ),
            (Some("opus".into()), None)
        );
        let mut chosen = s.clone();
        chosen.assistant_providers.anthropic.model = Some("claude-opus-5-5".into());
        chosen.assistant_providers.claude_cli.effort = Some("high".into());
        assert_eq!(
            choose(&chosen, json!({"assistant.provider": "anthropic"})),
            (Some("claude-opus-5-5".into()), None)
        );
        assert_eq!(
            choose(&chosen, json!({"assistant.provider": "claude-cli"})),
            some("haiku", "high")
        );
        // The provider already in use is left as it is (no migration), and a
        // provider with no recommendation keeps its default.
        let mut current = s.clone();
        current.assistant_provider = ProviderKind::ClaudeCli;
        assert_eq!(
            choose(&current, json!({"assistant.name": "Nova"})),
            (None, None)
        );
        assert_eq!(
            choose(&current, json!({"assistant.provider": "claude-cli"})),
            (None, None)
        );
        let mut openai = s.clone();
        openai.assistant_providers.openai.api_key = Some("k".into());
        assert_eq!(
            choose(&openai, json!({"assistant.provider": "openai"})),
            (None, None)
        );
    }

    #[test]
    fn the_model_select_marks_the_recommended_model() {
        let s = Settings::default();
        let doc = document(&s, &ctx(), 0);
        let entry = doc
            .entries()
            .find(|e| e.key == "assistant.claude-cli.model")
            .unwrap();
        let Descriptor::String { suggestions, .. } = &entry.descriptor else {
            panic!("a model is a string with suggestions");
        };
        let marked: Vec<_> = suggestions
            .iter()
            .filter(|o| {
                o.hint_key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("settings.model.recommended"))
            })
            .collect();
        assert_eq!(marked.len(), 1);
        assert_eq!(marked[0].value.as_deref(), Some("haiku"));
        assert_eq!(
            marked[0].hint_key.as_deref(),
            Some("settings.model.recommended.fastest")
        );
        assert!(entry.help.as_deref().unwrap().starts_with("Slower models"));
    }

    #[test]
    fn a_hosted_provider_is_chosen_only_once_ready() {
        let s = Settings::default();
        let c = ctx();
        // Key and provider in one patch: the provider comes last.
        let a = apply(
            &s,
            &c,
            &patch(json!({"assistant.provider": "anthropic", "assistant.anthropic.apiKey": " sk-ant-0123456789 "})),
            Actor::User,
        )
        .unwrap();
        assert_eq!(a.settings.assistant_provider, ProviderKind::Anthropic);
        assert_eq!(
            a.settings.assistant_providers.anthropic.api_key.as_deref(),
            Some("sk-ant-0123456789")
        );
        assert_eq!(
            a.effects,
            [
                Effect::UnloadLlm,
                Effect::ForgetModels(ProviderKind::Anthropic),
                Effect::Unblock
            ]
        );
        // Without a key: refused, with the reason.
        let err = apply(
            &s,
            &c,
            &patch(json!({"assistant.provider": "anthropic"})),
            Actor::User,
        )
        .unwrap_err();
        assert_eq!(err["assistant.provider"].code, KeyCode::NotWritable);
        assert!(
            err["assistant.provider"]
                .message
                .as_deref()
                .unwrap()
                .contains("API key")
        );
        // The assistant may come back to the local model.
        let mut hosted = a.settings.clone();
        hosted.assistant_provider = ProviderKind::Anthropic;
        let back = apply(
            &hosted,
            &c,
            &patch(json!({"assistant.provider": "local"})),
            Actor::Assistant,
        )
        .unwrap();
        assert_eq!(back.settings.assistant_provider, ProviderKind::Local);
        // Back to the local model: it loads and reads the prompt ahead.
        assert_eq!(back.effects, [Effect::Unblock, Effect::WarmLlm]);
    }

    #[test]
    fn cross_field_rules() {
        let c = ctx();
        // A custom endpoint on another host: its model list is stale, and
        // it is ready at once (nothing to agree to).
        let mut s = Settings::default();
        s.assistant_providers.custom.base_url = Some("https://a.example.com/v1".into());
        s.assistant_providers.custom.model = Some("m".into());
        let a = apply(
            &s,
            &c,
            &patch(json!({"assistant.custom.baseUrl": "https://b.example.com/v1"})),
            Actor::User,
        )
        .unwrap();
        assert!(provider_missing(&a.settings, &c, ProviderKind::Custom).is_none());
        assert!(
            a.effects
                .contains(&Effect::ForgetModels(ProviderKind::Custom))
        );
        // An effort the new model does not take is reset.
        let mut s = Settings::default();
        s.assistant_providers.openai.effort = Some("xhigh".into());
        s.assistant_providers.openai.model = Some("gpt-5.4".into());
        let mut c2 = c.clone();
        c2.provider_models.insert(
            ProviderKind::Anthropic,
            vec![
                catalog::ProviderModel {
                    efforts: Some(vec![]),
                    ..catalog::ProviderModel::id_only("claude-haiku-4-5")
                },
                catalog::ProviderModel {
                    efforts: Some(vec!["low".into(), "high".into()]),
                    ..catalog::ProviderModel::id_only("claude-opus-5-5")
                },
            ],
        );
        s.assistant_providers.anthropic.effort = Some("high".into());
        s.assistant_providers.anthropic.model = Some("claude-opus-5-5".into());
        let a = apply(
            &s,
            &c2,
            &patch(json!({"assistant.anthropic.model": "claude-haiku-4-5"})),
            Actor::User,
        )
        .unwrap();
        assert_eq!(a.settings.assistant_providers.anthropic.effort, None);
        // Turning the local API on makes a token once.
        let a = apply(
            &Settings::default(),
            &c,
            &patch(json!({"localApi.enabled": true})),
            Actor::User,
        )
        .unwrap();
        assert_eq!(a.settings.local_api_token, c.fresh_token);
        assert_eq!(a.effects, [Effect::LocalApi, Effect::LocalApiToken]);
        let again = apply(
            &a.settings,
            &Ctx {
                fresh_token: Some("cd".repeat(32)),
                ..c.clone()
            },
            &patch(json!({"localApi.port": 50000})),
            Actor::User,
        )
        .unwrap();
        assert_eq!(again.settings.local_api_token, c.fresh_token, "kept");
    }

    #[test]
    fn effects_follow_the_dedicated_commands() {
        let c = ctx();
        let s = Settings::default();
        let e = |p: serde_json::Value| apply(&s, &c, &patch(p), Actor::User).unwrap().effects;
        assert_eq!(
            e(json!({"audio.inputDevice": "mic1"})),
            [Effect::InputDevice]
        );
        assert_eq!(
            e(json!({"audio.outputDevice": "spk1"})),
            [Effect::OutputDevice]
        );
        assert_eq!(
            e(json!({"handsFree.interruption": "headphones"})),
            [Effect::ListenerConfig]
        );
        assert_eq!(
            e(json!({"speechToText.model": "turbo"})),
            [Effect::SelectStt("turbo".into())]
        );
        assert_eq!(
            e(json!({"assistant.local.model": "gemma"})),
            // The local brain's new model loads and reads the prompt ahead.
            [
                Effect::SelectLlm("gemma".into()),
                Effect::Unblock,
                Effect::WarmLlm
            ]
        );
        assert_eq!(
            e(json!({"assistant.local.thinking": "on"})),
            [Effect::Unblock]
        );
        assert_eq!(e(json!({"assistant.speak": false})), []);
    }

    #[test]
    fn secrets_are_never_in_the_document() {
        let mut s = Settings::default();
        s.assistant_providers.anthropic.api_key = Some("sk-ant-api03-SECRETSECRET-1234".into());
        s.assistant_providers.openai.api_key = Some("sk-proj-SECRETSECRET-5678".into());
        s.local_api_token =
            Some("0123456789abcdefSECRETSECRETSECRET0123456789abcdef0123456789ab".into());
        let doc = document(&s, &ctx(), 4);
        let text = serde_json::to_string(&doc).unwrap();
        assert!(!text.contains("SECRETSECRET"), "{text}");
        let key = doc.entry("assistant.anthropic.apiKey").unwrap();
        assert_eq!(key.value, Value::Null);
        assert_eq!(
            serde_json::to_value(&key.descriptor).unwrap(),
            json!({"type": "secret", "set": true, "hint": "sk-ant-…1234"})
        );
        let compact = cs_server::settings::compact(&doc).to_string();
        assert!(
            !compact.contains("SECRET")
                && !compact.contains("apiKey")
                && !compact.contains("localApi.token")
        );
    }

    #[test]
    fn settings_navigation_keeps_every_entry_and_stable_section() {
        let doc = document(&Settings::default(), &ctx(), 1);
        let groups = [
            "assistant",
            "voice",
            "models",
            "privacy",
            "connections",
            "advanced",
        ];
        for section in &doc.sections {
            assert!(groups.contains(&section.group.as_deref().unwrap()));
            assert_eq!(section.advanced, section_presentation(&section.id).1);
            let expected: Vec<_> = defs()
                .into_iter()
                .filter(|d| d.section == section.id)
                .map(|d| d.key)
                .collect();
            let actual: Vec<_> = section.settings.iter().map(|e| e.key.clone()).collect();
            assert_eq!(actual, expected);
        }
        assert_eq!(doc.sections.len(), SECTIONS.len());
    }

    #[test]
    fn the_document_shape() {
        let doc = document(&Settings::default(), &ctx(), 7);
        let v = serde_json::to_value(&doc).unwrap();
        assert_eq!(v["version"], 1);
        assert_eq!(v["revision"], 7);
        let ids: Vec<&str> = v["sections"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, SECTIONS.iter().map(|(id, _)| *id).collect::<Vec<_>>());
        let resp = doc.entry("handsFree.responsiveness").unwrap();
        assert_eq!(
            serde_json::to_value(resp).unwrap(),
            json!({
                "key": "handsFree.responsiveness",
                "labelKey": "settings.handsFree.responsiveness",
                "label": "Responsiveness",
                "helpKey": "settings.handsFree.responsiveness.help",
                "help": "How long a pause ends what you say.",
                "descriptor": {"type": "enum", "style": "segmented", "options": [
                    {"value": "quick", "labelKey": "settings.handsFree.responsiveness.options.quick", "label": "Quick",
                     "hintKey": null, "hint": "0.5 s", "group": null, "disabled": false, "reason": null, "confirm": null,
                     "who": "user-and-assistant"},
                    {"value": "balanced", "labelKey": "settings.handsFree.responsiveness.options.balanced", "label": "Balanced",
                     "hintKey": null, "hint": "0.7 s", "group": null, "disabled": false, "reason": null, "confirm": null,
                     "who": "user-and-assistant"},
                    {"value": "patient", "labelKey": "settings.handsFree.responsiveness.options.patient", "label": "Patient",
                     "hintKey": null, "hint": "1.1 s", "group": null, "disabled": false, "reason": null, "confirm": null,
                     "who": "user-and-assistant"}
                ]},
                "value": "balanced",
                "writable": true,
                "reason": null,
                "who": "user-and-assistant",
                "confirm": null
            })
        );
        // Each voice with its model beside its name (two names: no group),
        // the slow one confirmed with the local model.
        let voice = doc.entry("assistant.voice").unwrap();
        let Descriptor::Enum { options, .. } = &voice.descriptor else {
            panic!()
        };
        assert_eq!(options.len(), 3);
        assert_eq!(options[1].group, None);
        assert!(
            options[1]
                .label
                .ends_with(ModelId::Zonos3Mini.display_name())
        );
        assert!(options[1].confirm.is_none() && options[2].confirm.is_some());
        // Not writable, with the reason.
        let effort = doc.entry("assistant.custom.effort").unwrap();
        assert!(!effort.writable);
        assert_eq!(effort.reason.as_ref().unwrap().code, "not-applicable");
        let test = doc.entry("assistant.anthropic.testConnection").unwrap();
        assert_eq!(test.reason.as_ref().unwrap().code, "api-key");
        assert!(
            doc.entry("localApi.regenerateToken")
                .unwrap()
                .confirm
                .is_some()
        );
    }

    /// A name made with several models is one group of the select, the
    /// selected voice's group first and its voices together.
    #[test]
    fn the_assistant_voice_select_groups_a_name_and_keeps_it_together() {
        let mut c = ctx();
        c.voices.push(VoiceCtx {
            id: "z2".into(),
            name: "ma voix".into(),
            model: ModelId::Zonos3Mini,
            language: "fr".into(),
            installed: true,
        });
        let s = Settings {
            assistant_voice_id: Some("z2".into()),
            ..Settings::default()
        };
        let doc = document(&s, &c, 1);
        let voice = doc.entry("assistant.voice").unwrap();
        let Descriptor::Enum { options, .. } = &voice.descriptor else {
            panic!()
        };
        let order: Vec<(Option<&str>, Option<&str>)> = options
            .iter()
            .map(|o| (o.value.as_deref(), o.group.as_deref()))
            .collect();
        assert_eq!(
            order,
            vec![
                (Some("z2"), Some("Ma voix")),
                (Some("o1"), Some("Ma voix")),
                (None, None),
                (Some("z1"), None),
            ]
        );
    }

    /// One patch may choose a newly installed local model and the local
    /// provider, from the user as from a brain switch (the self-test of a
    /// local turn was refused "Install a local model first" while the
    /// engine still had the uninstalled default selected).
    #[test]
    fn a_patch_chooses_the_local_model_and_the_provider_together() {
        let mut c = ctx();
        c.llm_models = vec![
            Item::new("gemma", "Gemma 4 12B", false),
            Item::new("qwen", "Qwen 3.5 9B", true),
        ];
        let mut s = Settings {
            assistant_provider: ProviderKind::Openai,
            ..Settings::default()
        };
        s.assistant_providers.openai.api_key = Some("sk-x".into());
        let alone = patch(json!({"assistant.provider": "local"}));
        assert!(apply(&s, &c, &alone, Actor::User).is_err());
        let both = patch(json!({"assistant.provider": "local", "assistant.local.model": "qwen"}));
        for actor in [Actor::User, Actor::BrainSwitch] {
            let applied =
                apply(&s, &c, &both, actor).unwrap_or_else(|e| panic!("{actor:?}: {e:?}"));
            assert_eq!(applied.settings.assistant_provider, ProviderKind::Local);
        }
    }

    #[test]
    fn brain_readiness() {
        let c = ctx();
        let mut s = Settings::default();
        assert!(brain_ready(&s, &c));
        let mut no_model = c.clone();
        no_model.llm_selected = "qwen".into();
        assert!(!brain_ready(&s, &no_model));
        s.assistant_provider = ProviderKind::Openai;
        assert!(!brain_ready(&s, &c));
        // A key (and the suggested model) is all a hosted provider needs:
        // readiness does not depend on any agreement.
        s.assistant_providers.openai.api_key = Some("sk-x".into());
        assert!(brain_ready(&s, &c));
        s.assistant_provider = ProviderKind::Custom;
        s.assistant_providers.custom.base_url = Some("https://llm.example.org/v1".into());
        assert_eq!(
            provider_missing(&s, &c, ProviderKind::Custom).unwrap().code,
            "model"
        );
        s.assistant_providers.custom.model = Some("m".into());
        assert!(brain_ready(&s, &c));
    }

    /// Every provider's model is chosen from a list of named models; the
    /// privacy notice is read-only information.
    #[test]
    fn models_are_listed_by_name_and_privacy_is_information() {
        let s = Settings::default();
        let doc = document(&s, &ctx(), 1);
        let names = |key: &str| -> Vec<(String, String)> {
            match &doc.entry(key).unwrap().descriptor {
                Descriptor::String { suggestions, .. } => suggestions
                    .iter()
                    .map(|o| (o.value.clone().unwrap(), o.label.clone()))
                    .collect(),
                d => panic!("{key}: {d:?}"),
            }
        };
        let claude = names("assistant.claude-cli.model");
        assert!(claude.contains(&("haiku".into(), "Claude Haiku 5.5".into())));
        assert!(claude.contains(&("fable".into(), "Claude Fable 5.2".into())));
        let anthropic = names("assistant.anthropic.model");
        assert!(anthropic.contains(&("claude-haiku-5-5".into(), "Claude Haiku 5.5".into())));
        // A fetched list replaces the suggestions, with its own names.
        let mut c = ctx();
        c.provider_models.insert(
            ProviderKind::CodexCli,
            vec![catalog::ProviderModel {
                display_name: Some("GPT-6.2-Sol".into()),
                note: Some("Fast".into()),
                ..catalog::ProviderModel::id_only("gpt-6.2-sol")
            }],
        );
        let doc2 = document(&s, &c, 1);
        let Descriptor::String { suggestions, .. } =
            &doc2.entry("assistant.codex-cli.model").unwrap().descriptor
        else {
            panic!()
        };
        assert_eq!(
            (
                suggestions[0].label.as_str(),
                suggestions[0].hint.as_deref()
            ),
            // Codex calls it fast and lists no mini: recommended.
            ("GPT-6.2-Sol", Some("Recommended for conversation · Fast"))
        );
        for kind in [
            "anthropic",
            "openai",
            "custom",
            "claude-cli",
            "codex-cli",
            "agy-cli",
            "opencode-cli",
        ] {
            let e = doc.entry(&format!("assistant.{kind}.privacy")).unwrap();
            assert!(matches!(e.descriptor, Descriptor::Info), "{kind}");
            assert!(e.help.as_deref().is_some_and(|h| !h.is_empty()), "{kind}");
        }
        assert!(doc.entries().all(|e| !e.key.ends_with(".acknowledged")));
    }

    #[test]
    fn only_the_user_chooses_which_names_reach_a_model() {
        use cs_server::pseudonyms::PrivacyLevel;
        let s = Settings::default();
        assert_eq!(s.assistant_privacy, PrivacyLevel::Strict);
        let c = ctx();
        let mut p = Map::new();
        p.insert("assistant.privacy".into(), Value::from("local-model"));
        // A model (in-app or MCP) and the brain switch: refused.
        for actor in [Actor::Assistant, Actor::BrainSwitch] {
            let err = apply(&s, &c, &p, actor).expect_err("not the user");
            assert_eq!(err["assistant.privacy"].code, KeyCode::Forbidden);
        }
        let r = apply(&s, &c, &p, Actor::User).unwrap();
        assert_eq!(r.settings.assistant_privacy, PrivacyLevel::LocalModel);
        p.insert("assistant.privacy".into(), Value::from("off"));
        assert!(
            apply(&s, &c, &p, Actor::User).is_err(),
            "only the two levels"
        );
        // A file with an unknown level reads as strict.
        let read: Settings =
            serde_json::from_value(json!({"assistantPrivacy": "everything"})).unwrap();
        assert_eq!(read.assistant_privacy, PrivacyLevel::Strict);
    }

    #[test]
    fn no_setting_enables_outreach_batch_mode() {
        let s = Settings::default();
        let c = ctx();
        let doc = document(&s, &c, 1);
        assert!(
            doc.entries()
                .all(|e| !e.key.contains("outreach") && !e.key.contains("batch")),
            "no setting may switch outreach batch mode on"
        );
        let mut patch = Map::new();
        patch.insert("outreach.batch".into(), Value::Bool(true));
        assert!(apply(&s, &c, &patch, Actor::User).is_err());
        assert!(apply(&s, &c, &patch, Actor::Assistant).is_err());
    }
}
