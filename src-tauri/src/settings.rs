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

//! User settings, persisted as JSON in the app data directory.

use cs_agent::ProviderKind;
use cs_agent::handsfree::{Interruption, Responsiveness};
use cs_engine::ModelId;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const FILE_NAME: &str = "settings.json";

/// The local API's port until the user picks another: in the dynamic range,
/// and not one a common tool uses.
pub const DEFAULT_LOCAL_API_PORT: u16 = 47615;
/// The stage's port, next to the local API's.
pub const DEFAULT_STAGE_PORT: u16 = 47616;

/// The file's contents version (`settingsVersion`), for one-time
/// migrations. 2: hands-free listens from launch by default (the user asked
/// for the assistant to listen all the time), so files of version 1 (no
/// field) get `handsFreeAtLaunch` turned on once. 3: "I use headphones"
/// (`handsFreeBargeIn`) became `handsFreeInterruption` (off, speakers,
/// headphones): headphones stay headphones, everything else becomes
/// speakers, the new default. 4: the first-run steps (`init`); files
/// written before already chose a brain and a voice, so those two count as
/// done; the owner's name and voice print are asked once. 5: the
/// OmniVoice-only flag `assistantOmnivoiceFast` became the model parameter
/// `modelParams.omnivoice.profile`, fast by default.
pub const CURRENT_VERSION: u32 = 5;

/// What the first run has done (`Rejouer l'initialisation` clears them
/// all, and only them). A step done is not shown again by itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InitFlags {
    /// The brain choice was shown and answered.
    pub brain: bool,
    /// The owner gave their first name.
    pub name: bool,
    /// The assistant's voice was chosen (a fresh install: a ready-made one).
    pub voice: bool,
    /// The owner's voice enrolment was done or skipped.
    pub enrolment: bool,
    /// Skipped ("Plus tard"): the gate stays off and the assistant offers
    /// it once later.
    pub enrolment_skipped: bool,
    /// That offer was made.
    pub enrolment_offered: bool,
    /// "Rejouer l'initialisation": the setup wizard (interface language,
    /// models, audio check) is shown again at the next load of the window,
    /// as on a first launch; cleared when it ends (`finish_setup_wizard`).
    pub wizard: bool,
    /// "Rejouer l'initialisation": the brain choice is shown again although
    /// a brain is ready; cleared once it is answered.
    pub replay: bool,
    /// The setup wizard's last page was answered "Non, pas maintenant": the
    /// assistant stays off (no microphone at launch, no greeting, no
    /// first-run steps of its own) until the user sets it up from the
    /// Assistant destination. The user's choice only; a replay asks again.
    pub assistant_declined: bool,
}

impl InitFlags {
    /// The owner's steps of the first run are still to do.
    pub fn owner_pending(&self) -> bool {
        !self.name || !self.enrolment
    }

    /// The owner's first-run steps (name, voice, enrolment) are to be shown
    /// now: the brain was chosen, the assistant is not declined, and some
    /// are left.
    pub fn owner_steps_due(&self) -> bool {
        self.brain && !self.assistant_declined && (self.owner_pending() || !self.voice)
    }

    /// The brain choice of the first run was answered with a brain: the
    /// assistant is wanted, whatever was declined before.
    pub fn brain_chosen(&mut self) {
        self.brain = true;
        self.replay = false;
        self.assistant_declined = false;
    }
}

/// The assistant runs by itself (microphone at launch, greeting) only with
/// a ready brain and when the user did not decline it.
pub fn assistant_active(s: &Settings, brain_ready: bool) -> bool {
    brain_ready && !s.init.assistant_declined
}

/// The look of the assistant's voice stage (`presence.style`), kept here
/// rather than in the webview so that every view and the assistant agree.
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

impl PresenceStyle {
    pub const ALL: [Self; 5] = [Self::Prism, Self::Ring, Self::Bars, Self::Wave, Self::Orb];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ring => "ring",
            Self::Bars => "bars",
            Self::Wave => "wave",
            Self::Orb => "orb",
            Self::Prism => "prism",
        }
    }
}

/// Where the stage is shown when it is asked for ("affiche-toi",
/// `stage_window`, `show_view`): `stage.surface`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StageSurface {
    /// The app's window, Assistant tab (the browser only when the app's
    /// window cannot be shown).
    #[default]
    App,
    /// A browser window of its own.
    Browser,
}

impl StageSurface {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Browser => "browser",
        }
    }
}

/// The settings file. `Settings` in api.ts is [`SettingsView`]: this minus
/// the local API token. Unknown keys are ignored on load, so files written
/// by older versions (with a global `language`) or newer ones still load;
/// the next save drops what this version does not know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// `None` = system default device.
    pub input_device_id: Option<String>,
    pub output_device_id: Option<String>,
    /// The voice of the last `generate_speech`. It may have been deleted
    /// since: the UI checks it against `list_voices`.
    pub last_voice_id: Option<String>,
    /// The model of the last `create_voice`, preselected by the next "New
    /// voice". Absent from files written before models existed: `None`.
    #[serde(deserialize_with = "lenient_model")]
    pub last_model_id: Option<ModelId>,
    /// The speech-to-text model chosen in the Models tab; `None` until the
    /// user picks one (the default model). Kept as a string: an id this
    /// version does not know, or a model removed by hand, makes the engine
    /// fall back at start (`Engine::restore_stt_model`) without losing the
    /// rest of the file.
    #[serde(deserialize_with = "lenient_string")]
    pub stt_model_id: Option<String>,
    /// The local API (MCP server for agents) runs. Off until the user turns
    /// it on.
    #[serde(deserialize_with = "lenient_bool")]
    pub local_api_enabled: bool,
    #[serde(deserialize_with = "lenient_port")]
    pub local_api_port: u16,
    /// The local API's access token, generated when the API is first
    /// enabled. Never sent with `get_app_state`: the file is readable by the
    /// user only (see [`save`]).
    #[serde(deserialize_with = "lenient_string")]
    pub local_api_token: Option<String>,
    /// The local language model of the assistant (`selectLlmModel`); `None`
    /// until chosen (the default model). Restored like `stt_model_id`.
    #[serde(deserialize_with = "lenient_string")]
    pub llm_model_id: Option<String>,
    /// The voice the assistant speaks with; `None` = automatic.
    #[serde(deserialize_with = "lenient_string")]
    pub assistant_voice_id: Option<String>,
    /// Answers are spoken (true unless the user turned it off).
    #[serde(deserialize_with = "lenient_bool_true")]
    pub assistant_speak: bool,
    /// Before version 5: "faster OmniVoice replies", now OmniVoice's
    /// `profile` parameter (`model_params`). Read once, never written.
    #[serde(
        default,
        rename = "assistantOmnivoiceFast",
        skip_serializing,
        deserialize_with = "lenient_opt_bool"
    )]
    pub legacy_omnivoice_fast: Option<bool>,
    /// The user's values of the models' declared parameters
    /// (`cs_engine::model_params`), by model id then key; only what differs
    /// from the defaults.
    #[serde(default)]
    pub model_params:
        std::collections::BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
    /// "fr" or "en"; `None` until the UI sets it.
    #[serde(deserialize_with = "lenient_string")]
    pub assistant_language: Option<String>,
    /// The provider of the assistant's language model.
    #[serde(deserialize_with = "lenient_provider")]
    pub assistant_provider: ProviderKind,
    /// Per-provider settings, API keys included (never in [`SettingsView`]).
    #[serde(deserialize_with = "lenient_providers")]
    pub assistant_providers: ProviderEntries,
    /// Start hands-free at launch, once a brain is ready. On by default
    /// since version 2 (the user asked for it to listen all the time); it
    /// can be turned off. Whether hands-free was on when the app quit is
    /// not kept: a click that paused it lasts until the next launch.
    #[serde(deserialize_with = "lenient_bool")]
    pub hands_free_at_launch: bool,
    /// How long a pause ends a hands-free utterance.
    #[serde(deserialize_with = "lenient_responsiveness")]
    pub hands_free_responsiveness: Responsiveness,
    /// Whether, and how, speaking interrupts the assistant: off
    /// (half-duplex), on loudspeakers (echo cancellation) or with
    /// headphones.
    #[serde(deserialize_with = "lenient_enum")]
    pub hands_free_interruption: Interruption,
    /// On loudspeakers, also cancel what other programs play (a video, a
    /// voice message played elsewhere) through the output's loopback, so
    /// it is not heard as speech. Windows only; on by default.
    #[serde(deserialize_with = "lenient_bool_true")]
    pub hands_free_other_sounds: bool,
    /// Before version 3: "I use headphones" (barge-in without echo
    /// cancellation). Read once by the migration, never written.
    #[serde(
        rename = "handsFreeBargeIn",
        deserialize_with = "lenient_opt_bool",
        skip_serializing
    )]
    pub legacy_barge_in: Option<bool>,
    /// See [`CURRENT_VERSION`]. Missing in older files: 0.
    #[serde(default, deserialize_with = "lenient_version")]
    pub settings_version: u32,
    /// The assistant's name: in its instructions and in the spoken
    /// commands ("Nova, mets-toi en pause"). Empty until the user gives one:
    /// there is no default name (asked in the wizard and on the stage's
    /// first run). A name already saved, whatever it is, stays.
    #[serde(deserialize_with = "lenient_name")]
    pub assistant_name: String,
    /// Other spellings of the name the speech-to-text model writes, matched
    /// exactly (the name itself is matched loosely).
    #[serde(deserialize_with = "lenient_strings")]
    pub assistant_name_spellings: Vec<String>,
    /// A short spoken acknowledgement when going to sleep or waking up.
    #[serde(deserialize_with = "lenient_bool_true")]
    pub assistant_acknowledgements: bool,
    /// At launch, the assistant loads its voice's model and says hello.
    #[serde(deserialize_with = "lenient_bool_true")]
    pub assistant_greeting: bool,
    /// Requests are first read by the interpreter (docs/interpreter.md).
    #[serde(deserialize_with = "lenient_bool_true")]
    pub assistant_interpreter: bool,
    #[serde(deserialize_with = "lenient_enum")]
    pub presence_style: PresenceStyle,
    /// The "Clean the audio" option of the video and file steps, as the user
    /// last left it (asked at each import; this is only its default).
    #[serde(deserialize_with = "lenient_bool_true")]
    pub clean_reference: bool,
    /// The stage (the assistant's page in a browser window) is served. On
    /// by default.
    #[serde(deserialize_with = "lenient_bool_true")]
    pub stage_enabled: bool,
    #[serde(deserialize_with = "lenient_stage_port")]
    pub stage_port: u16,
    /// The stage's own token (not the local API's), generated when the stage
    /// first starts. Only the stage page gets it, in its URL's fragment.
    #[serde(deserialize_with = "lenient_string")]
    pub stage_token: Option<String>,
    #[serde(deserialize_with = "lenient_enum")]
    pub stage_surface: StageSurface,
    /// Live captions on the stage (what was heard, what the assistant
    /// says). Off unless the user asks: no text on screen by default (the
    /// user's rule). Missing from older files: off.
    #[serde(deserialize_with = "lenient_bool")]
    pub stage_captions: bool,
    /// When something heard is not acted on, the stage (or the window)
    /// shows why, briefly. On by default (the user asked for it on
    /// 2026-11-25); missing from older files: on.
    #[serde(deserialize_with = "lenient_bool")]
    pub stage_show_ignored: bool,
    /// The same, with the score and the rule (tuning only). Off.
    #[serde(deserialize_with = "lenient_bool")]
    pub stage_ignored_detail: bool,
    /// The folder a file was last picked in on the stage's file browser:
    /// the next one opens there. Internal (no setting shown).
    #[serde(deserialize_with = "lenient_string")]
    pub last_browse_dir: Option<String>,
    /// `cs_engine::hardware::Hardware::fingerprint` at the last launch:
    /// a different one now means the hardware changed (`hardware.rs`).
    /// Internal.
    #[serde(deserialize_with = "lenient_string")]
    pub hardware_fingerprint: Option<String>,
    /// The voice the assistant last spoke with, per voice model (model id
    /// to voice id): "use model X" goes back to it. Internal; a deleted
    /// voice is forgotten.
    #[serde(default)]
    pub last_voice_by_model: std::collections::BTreeMap<String, String>,
    /// The assistant may use the web (the user's request: on by default;
    /// files written before it get it on). Queries and the pages it reads
    /// leave the machine, also with the local model. User only.
    #[serde(deserialize_with = "lenient_bool_true")]
    pub assistant_web: bool,
    /// A SearXNG instance for the app-side `web_search` (local model,
    /// custom endpoint); without it, Wikipedia only. User only.
    #[serde(deserialize_with = "lenient_string")]
    pub assistant_web_search_url: Option<String>,
    /// Which names may reach a model (`assistant.privacy`, user only):
    /// strict (pseudonyms only) unless the user allows real names for the
    /// local model. An unknown value reads as strict.
    #[serde(deserialize_with = "lenient_privacy")]
    pub assistant_privacy: cs_server::pseudonyms::PrivacyLevel,
    /// The download memory's cap in GB (`downloads.maxGb`, user only):
    /// least recently used videos go past it.
    #[serde(deserialize_with = "lenient_download_gb")]
    pub downloads_max_gb: u32,
    /// The models folder (`storage.modelsFolder`, user only): where the
    /// heavy data lives (models, Python environments, runtimes, caches,
    /// downloaded tools); `None`: in the data folder. Applied at the next
    /// launch (`models_folder.rs`).
    pub models_dir: Option<String>,
    /// The audio.cpp build (`models.audiocppBuild`, user only): a build id
    /// of `cs_engine::audiocpp::VARIANTS`, or `cpu`; `None`: the app
    /// chooses from the machine. A value this platform does not have is
    /// read as automatic (`BuildChoice::parse`).
    #[serde(deserialize_with = "lenient_string")]
    pub audiocpp_build: Option<String>,
    /// Sites whose page session the user chose to keep (`page.rs`): each
    /// its own persistent WebKit store, by identifier. Empty: every site
    /// incognito, as by default.
    pub web_sessions: Vec<WebSession>,
    /// Sites whose session the user said never to keep ("Jamais pour ce
    /// site" on the question asked at sign-in): not asked again.
    pub web_sessions_never: Vec<String>,
    /// Whether the assistant's voice follows the language of its answers
    /// (`voice_language.rs`): ask once per language (default), always, never.
    pub voice_follows_language: VoiceFollow,
    /// Per language, the voice to speak it with (a voice id), or
    /// [`KEEP_MAIN_VOICE`] to keep the main voice; absent: not decided yet.
    pub voice_by_language: std::collections::BTreeMap<String, String>,
    /// The voice last set as the assistant's in each language (bookkeeping).
    pub last_voice_by_language: std::collections::BTreeMap<String, String>,
    /// The owner's first name (`owner.name`, theirs only): the assistant
    /// addresses them with it.
    #[serde(deserialize_with = "lenient_string")]
    pub owner_name: Option<String>,
    /// `owner.voiceGate`: `None` (never set) means on once a voice print
    /// exists. User only: a voice could otherwise turn its own filter off.
    #[serde(deserialize_with = "lenient_opt_bool")]
    pub owner_voice_gate: Option<bool>,
    #[serde(deserialize_with = "lenient_enum")]
    pub owner_strictness: cs_engine::speaker::Strictness,
    #[serde(deserialize_with = "lenient_enum")]
    pub init: InitFlags,
    /// `ui.language`: the interface language, one of
    /// [`crate::ui_language::UI_LOCALES`]; `None` follows the OS (the
    /// webview's languages). User only. A `--lang` argument or
    /// `CLONE_STUDIO_LANG` overrides it for one run without changing it.
    #[serde(deserialize_with = "lenient_ui_language")]
    pub ui_language: Option<String>,
    /// `huggingface.token`: the user's Hugging Face access token, for the
    /// gated files of a model whose terms the account accepted (Pocket TTS
    /// cloning). User only; never logged, never in the settings document
    /// (only "set" and a masked hint), never sent to a brain; sent by the
    /// engine's downloader to huggingface.co only.
    #[serde(deserialize_with = "lenient_string")]
    pub huggingface_token: Option<String>,
    /// `channels.telegram.enabled`: run the outbound Telegram Bot listener for
    /// background dev task notifications and remote replies. User only.
    #[serde(deserialize_with = "lenient_bool")]
    pub telegram_enabled: bool,
    /// `channels.telegram.botToken`: Telegram bot token from BotFather. Secret:
    /// user only, never logged, masked in UI, never sent to models.
    #[serde(deserialize_with = "lenient_string")]
    pub telegram_bot_token: Option<String>,
    /// `channels.telegram.allowedUserId`: pinned Telegram numeric user id
    /// allowed to send instructions or approvals. User only.
    #[serde(deserialize_with = "lenient_string")]
    pub telegram_allowed_user_id: Option<String>,
    /// `channels.telegram.chatId`: Telegram chat id where task reports and
    /// approval prompts are delivered. User only.
    #[serde(deserialize_with = "lenient_string")]
    pub telegram_chat_id: Option<String>,
    /// `channels.discord.enabled`: run the outbound Discord Bot Gateway listener
    /// for background dev tasks. User only.
    #[serde(deserialize_with = "lenient_bool")]
    pub discord_enabled: bool,
    /// `channels.discord.botToken`: Discord bot token. Secret: user only, never
    /// logged, masked in UI, never sent to models.
    #[serde(deserialize_with = "lenient_string")]
    pub discord_bot_token: Option<String>,
    /// `channels.discord.allowedUserId`: pinned Discord numeric user id allowed
    /// to answer task prompts or send replies. User only.
    #[serde(deserialize_with = "lenient_string")]
    pub discord_allowed_user_id: Option<String>,
    /// `channels.discord.channelId`: Discord text channel id where task threads
    /// and updates are posted. User only.
    #[serde(deserialize_with = "lenient_string")]
    pub discord_channel_id: Option<String>,
    /// `channels.voiceSummaries`: synthesize concise Ogg/Opus voice summaries
    /// with the assistant's cloned voice on remote channel notifications. User only.
    #[serde(deserialize_with = "lenient_bool_true")]
    pub channels_voice_summaries: bool,
}

/// An unknown code (a file edited by hand, a language later removed) reads
/// as "follow the OS" rather than failing the whole file.
fn lenient_ui_language<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|v| v.as_str().map(str::to_owned))
        .filter(|c| crate::ui_language::is_ui_locale(c)))
}

/// One provider's saved settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderEntry {
    #[serde(deserialize_with = "lenient_string")]
    pub model: Option<String>,
    #[serde(deserialize_with = "lenient_string")]
    pub effort: Option<String>,
    /// `custom` only.
    #[serde(deserialize_with = "lenient_string")]
    pub base_url: Option<String>,
    /// Secret: never logged, never sent to the UI (masked there).
    #[serde(deserialize_with = "lenient_string")]
    pub api_key: Option<String>,
    // `acknowledged` (an agreement to the privacy notice, once required) is
    // no longer read: files that have it load, and it goes at the next save.
    /// CLI providers only: the program's full path, when the user entered
    /// one (otherwise it is looked for, see `cs_agent::cli::discover`).
    #[serde(deserialize_with = "lenient_string")]
    pub cli_path: Option<String>,
    /// `custom` only: the user declared that the endpoint's model reads
    /// images (pasted images are then sent to it). Off when absent.
    pub vision: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderEntries {
    #[serde(deserialize_with = "lenient_entry")]
    pub local: ProviderEntry,
    #[serde(deserialize_with = "lenient_entry")]
    pub anthropic: ProviderEntry,
    #[serde(deserialize_with = "lenient_entry")]
    pub openai: ProviderEntry,
    #[serde(deserialize_with = "lenient_entry")]
    pub google: ProviderEntry,
    #[serde(deserialize_with = "lenient_entry")]
    pub custom: ProviderEntry,
    #[serde(deserialize_with = "lenient_entry")]
    pub claude_cli: ProviderEntry,
    #[serde(deserialize_with = "lenient_entry")]
    pub codex_cli: ProviderEntry,
    #[serde(deserialize_with = "lenient_entry")]
    pub agy_cli: ProviderEntry,
    #[serde(deserialize_with = "lenient_entry")]
    pub opencode_cli: ProviderEntry,
}

impl ProviderEntries {
    pub fn get(&self, kind: ProviderKind) -> &ProviderEntry {
        match kind {
            ProviderKind::Local => &self.local,
            ProviderKind::Anthropic => &self.anthropic,
            ProviderKind::Openai => &self.openai,
            ProviderKind::Google => &self.google,
            ProviderKind::Custom => &self.custom,
            ProviderKind::ClaudeCli => &self.claude_cli,
            ProviderKind::CodexCli => &self.codex_cli,
            ProviderKind::AgyCli => &self.agy_cli,
            ProviderKind::OpencodeCli => &self.opencode_cli,
        }
    }

    pub fn get_mut(&mut self, kind: ProviderKind) -> &mut ProviderEntry {
        match kind {
            ProviderKind::Local => &mut self.local,
            ProviderKind::Anthropic => &mut self.anthropic,
            ProviderKind::Openai => &mut self.openai,
            ProviderKind::Google => &mut self.google,
            ProviderKind::Custom => &mut self.custom,
            ProviderKind::ClaudeCli => &mut self.claude_cli,
            ProviderKind::CodexCli => &mut self.codex_cli,
            ProviderKind::AgyCli => &mut self.agy_cli,
            ProviderKind::OpencodeCli => &mut self.opencode_cli,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            input_device_id: None,
            output_device_id: None,
            last_voice_id: None,
            last_model_id: None,
            stt_model_id: None,
            local_api_enabled: false,
            local_api_port: DEFAULT_LOCAL_API_PORT,
            local_api_token: None,
            llm_model_id: None,
            assistant_voice_id: None,
            assistant_speak: true,
            legacy_omnivoice_fast: None,
            model_params: Default::default(),
            assistant_language: None,
            assistant_provider: ProviderKind::Local,
            assistant_providers: ProviderEntries::default(),
            hands_free_at_launch: true,
            hands_free_responsiveness: Responsiveness::Balanced,
            hands_free_interruption: Interruption::default(),
            hands_free_other_sounds: true,
            legacy_barge_in: None,
            settings_version: CURRENT_VERSION,
            assistant_name: String::new(),
            assistant_name_spellings: Vec::new(),
            assistant_acknowledgements: true,
            assistant_greeting: true,
            assistant_interpreter: true,
            presence_style: PresenceStyle::default(),
            clean_reference: true,
            stage_enabled: true,
            stage_port: DEFAULT_STAGE_PORT,
            stage_token: None,
            stage_surface: StageSurface::default(),
            stage_captions: false,
            stage_show_ignored: true,
            stage_ignored_detail: false,
            last_browse_dir: None,
            last_voice_by_model: Default::default(),
            hardware_fingerprint: None,
            assistant_web: true,
            assistant_web_search_url: None,
            assistant_privacy: Default::default(),
            downloads_max_gb: DEFAULT_DOWNLOADS_GB,
            models_dir: None,
            audiocpp_build: None,
            web_sessions: Vec::new(),
            web_sessions_never: Vec::new(),
            voice_follows_language: VoiceFollow::Ask,
            voice_by_language: Default::default(),
            last_voice_by_language: Default::default(),
            owner_name: None,
            owner_voice_gate: None,
            owner_strictness: cs_engine::speaker::Strictness::Balanced,
            init: InitFlags::default(),
            ui_language: None,
            huggingface_token: None,
            telegram_enabled: false,
            telegram_bot_token: None,
            telegram_allowed_user_id: None,
            telegram_chat_id: None,
            discord_enabled: false,
            discord_bot_token: None,
            discord_allowed_user_id: None,
            discord_channel_id: None,
            channels_voice_summaries: true,
        }
    }
}

impl Settings {
    /// One-time changes for files written by older versions.
    fn migrate(mut self) -> Self {
        if self.settings_version < 2 {
            // Superseded default: the user asked for hands-free all the time.
            self.hands_free_at_launch = true;
        }
        if self.settings_version < 3 {
            // "I use headphones" became a choice of three. Headphones stay
            // headphones; without them the assistant can now be interrupted
            // on loudspeakers, which the user asked for.
            self.hands_free_interruption = if self.legacy_barge_in == Some(true) {
                Interruption::Headphones
            } else {
                Interruption::Speakers
            };
        }
        if self.settings_version < 4 {
            // An existing installation chose its brain and voice already.
            self.init.brain = true;
            self.init.voice = true;
        }
        if self.settings_version < 5 {
            // "Faster OmniVoice replies" became OmniVoice's `profile`
            // parameter, whose default is now fast. A stored `true` is that
            // default; a stored `false` was the old default, not a choice we
            // can tell apart, so it too becomes the new default: nothing to
            // store either way.
            if let Some(v) = self.legacy_omnivoice_fast {
                log::info!(
                    "settings: omnivoiceFast {v} -> OmniVoice profile fast (the new default)"
                );
            }
        }
        // A provider whose stored choice changed shape reads it as it is
        // written now (its own rule, `catalog::stored_selection`); the
        // same choice read again is unchanged, so no version guards it.
        for kind in ProviderKind::ALL {
            let e = self.assistant_providers.get_mut(kind);
            (e.model, e.effort) = cs_agent::provider::catalog::stored_selection(
                kind,
                e.model.take(),
                e.effort.take(),
            );
        }
        self.legacy_omnivoice_fast = None;
        self.legacy_barge_in = None;
        self.settings_version = CURRENT_VERSION;
        self
    }
}

/// `assistant.voiceFollowsLanguage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum VoiceFollow {
    #[default]
    Ask,
    Always,
    Never,
}

/// `voice_by_language` value: speak that language with the main voice.
pub const KEEP_MAIN_VOICE: &str = "main";

/// One site's kept session: the host as the bar shows it, and its store's
/// identifier (32 hex digits, random, per data root).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebSession {
    pub host: String,
    pub id: String,
}

impl WebSession {
    /// The store identifier WebKit takes (`None` for a malformed one).
    pub fn uuid(&self) -> Option<[u8; 16]> {
        if self.id.len() != 32 {
            return None;
        }
        let mut out = [0u8; 16];
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(self.id.get(2 * i..2 * i + 2)?, 16).ok()?;
        }
        Some(out)
    }
}

/// `Settings` in api.ts: everything but the token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub input_device_id: Option<String>,
    pub output_device_id: Option<String>,
    pub last_voice_id: Option<String>,
    pub last_model_id: Option<ModelId>,
    pub stt_model_id: Option<String>,
    pub local_api_enabled: bool,
    pub local_api_port: u16,
    /// "Rejouer l'initialisation" asked for the setup wizard again.
    pub init_wizard: bool,
    /// The wizard's assistant question was answered "not now".
    pub assistant_declined: bool,
    /// The voice the assistant speaks with (its model is the current voice
    /// model, listed first where models are offered).
    pub assistant_voice_id: Option<String>,
}

impl From<&Settings> for SettingsView {
    fn from(s: &Settings) -> Self {
        Self {
            input_device_id: s.input_device_id.clone(),
            output_device_id: s.output_device_id.clone(),
            last_voice_id: s.last_voice_id.clone(),
            last_model_id: s.last_model_id,
            stt_model_id: s.stt_model_id.clone(),
            local_api_enabled: s.local_api_enabled,
            local_api_port: s.local_api_port,
            init_wizard: s.init.wizard,
            assistant_declined: s.init.assistant_declined,
            assistant_voice_id: s.assistant_voice_id.clone(),
        }
    }
}

fn lenient_privacy<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<cs_server::pseudonyms::PrivacyLevel, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default())
}

fn lenient_bool_true<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw.and_then(|v| v.as_bool()).unwrap_or(true))
}

/// An unknown provider (written by a newer version) reads as local.
fn lenient_provider<'de, D: serde::Deserializer<'de>>(d: D) -> Result<ProviderKind, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or(ProviderKind::Local))
}

fn lenient_providers<'de, D: serde::Deserializer<'de>>(d: D) -> Result<ProviderEntries, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default())
}

fn lenient_entry<'de, D: serde::Deserializer<'de>>(d: D) -> Result<ProviderEntry, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default())
}

fn lenient_version<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw
        .and_then(|v| v.as_u64())
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(0))
}

/// A missing or invalid name reads as no name (there is no default one).
fn lenient_name<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw
        .and_then(|v| v.as_str().map(|s| s.trim().to_string()))
        .filter(|s| cs_agent::voice_commands::valid_name(s))
        .unwrap_or_default())
}

/// The strings of a list; anything else is dropped.
fn lenient_strings<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw
        .and_then(|v| v.as_array().cloned())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
                .collect()
        })
        .unwrap_or_default())
}

/// A value this version does not know reads as the default.
fn lenient_enum<'de, D: serde::Deserializer<'de>, T: Default + serde::de::DeserializeOwned>(
    d: D,
) -> Result<T, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default())
}

/// A level this version does not know reads as the default.
fn lenient_responsiveness<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Responsiveness, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default())
}

/// `downloads.maxGb` by default, and its range.
pub const DEFAULT_DOWNLOADS_GB: u32 = 5;
pub const MAX_DOWNLOADS_GB: u32 = 500;

/// The download memory's cap in bytes.
pub fn download_cap_bytes(s: &Settings) -> u64 {
    u64::from(s.downloads_max_gb.clamp(1, MAX_DOWNLOADS_GB)) * 1_000_000_000
}

fn lenient_download_gb<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| (1..=MAX_DOWNLOADS_GB).contains(n))
        .unwrap_or(DEFAULT_DOWNLOADS_GB))
}

/// Ports below 1024 need privileges; 0 would mean "any port".
pub fn valid_port(port: u16) -> bool {
    port >= 1024
}

fn lenient_opt_bool<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw.and_then(|v| v.as_bool()))
}

fn lenient_bool<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw.and_then(|v| v.as_bool()).unwrap_or(false))
}

/// A missing, malformed or privileged port reads as the default.
fn lenient_stage_port<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw
        .and_then(|v| v.as_u64())
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| valid_port(*p))
        .unwrap_or(DEFAULT_STAGE_PORT))
}

fn lenient_port<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw
        .and_then(|v| v.as_u64())
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| valid_port(*p))
        .unwrap_or(DEFAULT_LOCAL_API_PORT))
}

/// A model id this version does not know (written by a newer one) reads as
/// `None` instead of making the whole file unreadable.
fn lenient_model<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<ModelId>, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw.and_then(|v| serde_json::from_value(v).ok()))
}

/// Same for a speech-to-text id that is not a string.
fn lenient_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let raw = Option::<serde_json::Value>::deserialize(d)?;
    Ok(raw.and_then(|v| v.as_str().map(String::from)))
}

/// Never fails: a missing file means first launch, and a corrupt one must not
/// lock the user out of the app, so both give the defaults.
pub fn load(path: &Path) -> Settings {
    match std::fs::read(path) {
        Ok(data) => serde_json::from_slice::<Settings>(&data)
            .map(Settings::migrate)
            .unwrap_or_else(|e| {
                log::warn!("ignoring unreadable settings {}: {e}", path.display());
                Settings::default()
            }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::default(),
        Err(e) => {
            log::warn!("could not read settings {}: {e}", path.display());
            Settings::default()
        }
    }
}

/// Written to a temporary file and renamed, so a crash mid-write cannot leave
/// a truncated file behind. The file holds the local API token, so on Unix
/// it is readable and writable by the user only (0600), from creation on.
/// On Windows the app data directory is already private to the user.
pub fn save(path: &Path, settings: &Settings) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let data = serde_json::to_vec_pretty(settings).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    let _ = std::fs::remove_file(&tmp);
    write_private(&tmp, &data)?;
    replace(&tmp, path)
}

/// Renames `tmp` over `path`. Windows replaces an existing file too
/// (`MoveFileEx` with `MOVEFILE_REPLACE_EXISTING`), but refuses while
/// another program holds it open without delete sharing (an antivirus or
/// the search indexer reading it): a few short retries ride that out.
fn replace(tmp: &Path, path: &Path) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        match std::fs::rename(tmp, path) {
            Err(e)
                if cfg!(windows)
                    && e.kind() == std::io::ErrorKind::PermissionDenied
                    && tries < 10 =>
            {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            r => return r,
        }
    }
}

#[cfg(unix)]
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    // The mode above is filtered by the umask; this is not.
    f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    f.write_all(data)?;
    f.sync_all()
}

/// Windows: the file inherits the app data directory's ACL (the user's
/// profile, private to them).
#[cfg(not(unix))]
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    f.write_all(data)?;
    f.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Defaults as a file of an earlier version loads them: the brain and
    /// the voice count as chosen (settings version 4).
    fn existing() -> Settings {
        let mut s = Settings::default();
        s.init.brain = true;
        s.init.voice = true;
        s
    }

    #[test]
    fn a_stored_model_id_holding_its_level_is_read_as_model_and_level() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(
            &path,
            r#"{"settingsVersion": 5, "assistantProviders": {
                "agyCli": {"model": "model-a-high"},
                "codexCli": {"model": "model-b-high"}}}"#,
        )
        .unwrap();
        let s = load(&path);
        let agy = &s.assistant_providers.agy_cli;
        assert_eq!(
            (agy.model.as_deref(), agy.effort.as_deref()),
            (Some("model-a"), Some("high"))
        );
        // Only the provider whose ids changed shape.
        let codex = &s.assistant_providers.codex_cli;
        assert_eq!(
            (codex.model.as_deref(), codex.effort.as_deref()),
            (Some("model-b-high"), None)
        );
        // Written and read again: unchanged.
        save(&path, &s).unwrap();
        assert_eq!(load(&path), s);
    }

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join(FILE_NAME);
        let s = Settings {
            input_device_id: Some("coreaudio:BuiltInMicrophoneDevice".into()),
            output_device_id: None,
            last_voice_id: Some("019a3b4c5d6e7f8091a2".into()),
            last_model_id: Some(ModelId::Zonos3Mini),
            stt_model_id: Some("whisper-small".into()),
            local_api_enabled: true,
            local_api_port: 50000,
            local_api_token: Some("ab".repeat(32)),
            ..Settings::default()
        };
        save(&path, &s).unwrap();
        assert_eq!(load(&path), s);
        assert!(!path.with_extension("json.tmp").exists());
        // Saving again over an existing file works.
        save(&path, &Settings::default()).unwrap();
        assert_eq!(load(&path), Settings::default());
    }

    /// A file from when hosted providers needed an agreement to their
    /// privacy notice: it loads as is, the provider is usable on its key and
    /// model alone, and the old field is not written back.
    #[test]
    fn an_old_acknowledgement_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(
            &path,
            br#"{"assistantProvider":"anthropic","assistantProviders":{
                "anthropic":{"apiKey":"sk-ant-secret-0123456789","model":"claude-opus-5-5","acknowledged":false},
                "claudeCli":{"model":"haiku","acknowledged":true}}}"#,
        )
        .unwrap();
        let s = load(&path);
        assert_eq!(s.assistant_provider, ProviderKind::Anthropic);
        assert_eq!(
            s.assistant_providers.anthropic.model.as_deref(),
            Some("claude-opus-5-5")
        );
        assert_eq!(
            s.assistant_providers.claude_cli.model.as_deref(),
            Some("haiku")
        );
        save(&path, &s).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("acknowledged"), "{text}");
        assert_eq!(load(&path), s);
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        // Even a file left world-readable by an older version.
        std::fs::write(&path, b"{}").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        save(&path, &Settings::default()).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn local_api_settings_load_leniently() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        // Files from before the local API: off, default port, no token.
        std::fs::write(&path, br#"{"lastVoiceId":"v"}"#).unwrap();
        let s = load(&path);
        assert!(!s.local_api_enabled);
        assert_eq!(s.local_api_port, DEFAULT_LOCAL_API_PORT);
        assert_eq!(s.local_api_token, None);
        assert_eq!(s.last_voice_id.as_deref(), Some("v"));
        for bad in ["80", "70000", "\"x\"", "-1", "null"] {
            std::fs::write(
                &path,
                format!(r#"{{"localApiPort":{bad},"localApiEnabled":true}}"#),
            )
            .unwrap();
            let s = load(&path);
            assert_eq!(s.local_api_port, DEFAULT_LOCAL_API_PORT, "{bad}");
            assert!(s.local_api_enabled, "the rest of the file is kept");
        }
        std::fs::write(&path, br#"{"localApiEnabled":"yes","localApiToken":5}"#).unwrap();
        assert_eq!(load(&path), existing());
    }

    #[test]
    fn serialises_like_api_ts() {
        let s = Settings {
            input_device_id: None,
            output_device_id: Some("x".into()),
            last_voice_id: Some("v".into()),
            last_model_id: Some(ModelId::Zonos3Mini),
            stt_model_id: Some("whisper-base".into()),
            local_api_enabled: true,
            local_api_port: 47615,
            local_api_token: Some("secret".into()),
            ..Settings::default()
        };
        // What api.ts sees: no token.
        assert_eq!(
            serde_json::to_string(&SettingsView::from(&s)).unwrap(),
            r#"{"inputDeviceId":null,"outputDeviceId":"x","lastVoiceId":"v","lastModelId":"zonos3-mini","sttModelId":"whisper-base","localApiEnabled":true,"localApiPort":47615,"initWizard":false,"assistantDeclined":false,"assistantVoiceId":null}"#
        );
        assert_eq!(
            serde_json::to_string(&SettingsView::from(&Settings::default())).unwrap(),
            r#"{"inputDeviceId":null,"outputDeviceId":null,"lastVoiceId":null,"lastModelId":null,"sttModelId":null,"localApiEnabled":false,"localApiPort":47615,"initWizard":false,"assistantDeclined":false,"assistantVoiceId":null}"#
        );
        // The file keeps it.
        assert!(
            serde_json::to_string(&s)
                .unwrap()
                .contains(r#""localApiToken":"secret""#)
        );
    }

    #[test]
    fn assistant_settings_load_leniently_and_keep_keys_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        // Files from before the assistant: defaults (local, speech on).
        std::fs::write(&path, br#"{"lastVoiceId":"v"}"#).unwrap();
        let s = load(&path);
        assert_eq!(s.assistant_provider, ProviderKind::Local);
        assert!(s.assistant_speak);
        assert_eq!(s.assistant_providers, ProviderEntries::default());
        // Unknown provider, broken entries: forgotten, not the file.
        std::fs::write(
            &path,
            br#"{"lastVoiceId":"v","assistantProvider":"future","assistantSpeak":"x",
                "assistantProviders":{"anthropic":{"apiKey":5,"model":"claude-opus-5-5","acknowledged":true},
                                      "openai":"garbage"}}"#,
        )
        .unwrap();
        let s = load(&path);
        assert_eq!(s.last_voice_id.as_deref(), Some("v"));
        assert_eq!(s.assistant_provider, ProviderKind::Local);
        assert!(s.assistant_speak);
        assert_eq!(s.assistant_providers.anthropic.api_key, None);
        assert_eq!(
            s.assistant_providers.anthropic.model.as_deref(),
            Some("claude-opus-5-5")
        );
        assert_eq!(s.assistant_providers.openai, ProviderEntry::default());
        // Round trip with a key: in the file, not in the view.
        let mut s = Settings {
            assistant_provider: ProviderKind::Anthropic,
            ..Settings::default()
        };
        s.assistant_providers.anthropic.api_key = Some("sk-ant-secret-0123456789".into());
        save(&path, &s).unwrap();
        assert_eq!(load(&path), s);
        let view = serde_json::to_string(&SettingsView::from(&s)).unwrap();
        assert!(!view.contains("sk-ant") && !view.contains("assistantProviders"));
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains(r#""assistantProvider": "anthropic""#), "{raw}");
    }

    #[test]
    fn file_from_before_models_loads_without_a_model() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(
            &path,
            br#"{"inputDeviceId":"mic","outputDeviceId":null,"lastVoiceId":"v"}"#,
        )
        .unwrap();
        let s = load(&path);
        assert_eq!(s.last_model_id, None);
        assert_eq!(s.stt_model_id, None, "older files: the default model");
        assert_eq!(s.last_voice_id.as_deref(), Some("v"));
        assert_eq!(s.input_device_id.as_deref(), Some("mic"));
        // A model unknown to this version (a newer one wrote it) is
        // forgotten, not the rest of the file.
        std::fs::write(&path, br#"{"lastVoiceId":"v","lastModelId":"future"}"#).unwrap();
        assert_eq!(
            load(&path),
            Settings {
                last_voice_id: Some("v".into()),
                ..existing()
            }
        );
        std::fs::write(&path, br#"{"lastModelId":"omnivoice"}"#).unwrap();
        assert_eq!(load(&path).last_model_id, Some(ModelId::Omnivoice));
        // Any speech-to-text id loads; the engine decides what it means.
        std::fs::write(&path, br#"{"sttModelId":"whisper-future"}"#).unwrap();
        assert_eq!(load(&path).stt_model_id.as_deref(), Some("whisper-future"));
        // A value of the wrong type is forgotten, not the rest of the file.
        std::fs::write(&path, br#"{"lastVoiceId":"v","sttModelId":3}"#).unwrap();
        assert_eq!(
            load(&path),
            Settings {
                last_voice_id: Some("v".into()),
                ..existing()
            }
        );
    }

    #[test]
    fn old_file_with_a_language_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        // As written by the version with one global voice language.
        std::fs::write(
            &path,
            br#"{"language":"fr","inputDeviceId":"mic","outputDeviceId":null}"#,
        )
        .unwrap();
        let s = load(&path);
        assert_eq!(
            s,
            Settings {
                input_device_id: Some("mic".into()),
                ..existing()
            }
        );
        // The next save drops the obsolete key.
        save(&path, &s).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("language"), "{raw}");
        assert_eq!(load(&path), s);
    }

    #[test]
    fn hands_free_settings_load_leniently() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        // A file from before hands-free: interruption on loudspeakers (the
        // version 3 migration), balanced, and (the version 2 migration)
        // listening from launch.
        std::fs::write(&path, br#"{"assistantSpeak":false}"#).unwrap();
        let s = load(&path);
        assert!(s.hands_free_at_launch);
        assert_eq!(s.hands_free_interruption, Interruption::Speakers);
        assert_eq!(s.hands_free_responsiveness, Responsiveness::Balanced);
        assert!(!s.assistant_speak, "the rest of the file is kept");
        // Unknown or malformed values read as the defaults.
        std::fs::write(
            &path,
            br#"{"handsFreeAtLaunch":"yes","handsFreeResponsiveness":"instant","handsFreeInterruption":"loud","settingsVersion":3}"#,
        )
        .unwrap();
        let s = load(&path);
        assert!(!s.hands_free_at_launch);
        assert_eq!(s.hands_free_interruption, Interruption::Speakers);
        assert_eq!(s.hands_free_responsiveness, Responsiveness::Balanced);
        // Round trip, with the names api.ts uses.
        let s = Settings {
            hands_free_at_launch: true,
            hands_free_responsiveness: Responsiveness::Patient,
            hands_free_interruption: Interruption::Off,
            ..Settings::default()
        };
        save(&path, &s).unwrap();
        assert_eq!(load(&path), s);
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(v["handsFreeResponsiveness"], "patient");
        assert_eq!(v["handsFreeAtLaunch"], true);
        assert_eq!(v["handsFreeInterruption"], "off");
        assert!(v.get("handsFreeBargeIn").is_none());
    }

    #[test]
    fn the_headphones_option_becomes_an_interruption_mode_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        for (old, want) in [
            (r#""handsFreeBargeIn":true"#, Interruption::Headphones),
            (r#""handsFreeBargeIn":false"#, Interruption::Speakers),
            (r#""handsFreeBargeIn":"x""#, Interruption::Speakers),
        ] {
            std::fs::write(&path, format!(r#"{{{old},"settingsVersion":2}}"#)).unwrap();
            let s = load(&path);
            assert_eq!(s.hands_free_interruption, want, "{old}");
            assert_eq!(s.legacy_barge_in, None);
            assert_eq!(s.settings_version, CURRENT_VERSION);
            // Saved without the old key; the choice then holds.
            let s = Settings {
                hands_free_interruption: Interruption::Off,
                ..s
            };
            save(&path, &s).unwrap();
            let raw = std::fs::read_to_string(&path).unwrap();
            assert!(!raw.contains("handsFreeBargeIn"), "{raw}");
            assert_eq!(load(&path).hands_free_interruption, Interruption::Off);
        }
        // A version 3 file keeps its mode, even next to a stray old key.
        std::fs::write(
            &path,
            br#"{"handsFreeBargeIn":true,"handsFreeInterruption":"off","settingsVersion":3}"#,
        )
        .unwrap();
        assert_eq!(load(&path).hands_free_interruption, Interruption::Off);
    }

    #[test]
    fn version_1_files_listen_from_launch_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        // Every version 1 file has the field, written false by default.
        std::fs::write(&path, br#"{"handsFreeAtLaunch":false,"lastVoiceId":"v"}"#).unwrap();
        let s = load(&path);
        assert!(s.hands_free_at_launch);
        assert_eq!(s.settings_version, CURRENT_VERSION);
        // Once migrated, the user's choice holds.
        let s = Settings {
            hands_free_at_launch: false,
            ..s
        };
        save(&path, &s).unwrap();
        assert!(!load(&path).hands_free_at_launch);
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains(r#""settingsVersion": 5"#), "{raw}");
        // Brain and voice were chosen before the first-run steps existed.
        assert!(s.init.brain && s.init.voice && !s.init.name && !s.init.enrolment);
    }

    /// "Faster OmniVoice replies" became OmniVoice's `profile` parameter,
    /// fast by default: a stored false (the old default) and a stored true
    /// both become the new default once; the user's later choice holds.
    #[test]
    fn the_omnivoice_flag_becomes_its_model_parameter_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        for old in ["false", "true"] {
            std::fs::write(
                &path,
                format!(r#"{{"settingsVersion":4,"assistantOmnivoiceFast":{old}}}"#),
            )
            .unwrap();
            let s = load(&path);
            assert_eq!(s.settings_version, CURRENT_VERSION);
            assert!(s.model_params.is_empty(), "the default: fast");
            let values = cs_engine::model_params::resolve(
                &cs_engine::model_params::declared(cs_engine::ModelId::Omnivoice),
                s.model_params.get("omnivoice"),
            );
            assert_eq!(values["profile"], "fast");
            save(&path, &s).unwrap();
            let raw = std::fs::read_to_string(&path).unwrap();
            assert!(!raw.contains("assistantOmnivoiceFast"), "{raw}");
        }
        // The user's normal profile stays normal.
        let mut s = load(&path);
        s.model_params.insert(
            "omnivoice".into(),
            serde_json::json!({"profile": "normal"})
                .as_object()
                .cloned()
                .unwrap(),
        );
        save(&path, &s).unwrap();
        assert_eq!(load(&path).model_params["omnivoice"]["profile"], "normal");
    }

    #[test]
    fn assistant_name_and_presence_load_leniently() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, br#"{}"#).unwrap();
        let s = load(&path);
        assert_eq!(s.assistant_name, "", "no default name");
        assert!(s.assistant_name_spellings.is_empty() && s.assistant_acknowledgements);
        assert_eq!(
            (s.presence_style, s.stage_surface),
            (PresenceStyle::Prism, StageSurface::App)
        );
        // Captions: off in a file that predates them, or with junk.
        assert!(!s.stage_captions);
        std::fs::write(&path, br#"{"stageCaptions":"yes"}"#).unwrap();
        assert!(!load(&path).stage_captions);
        std::fs::write(&path, br#"{"stageCaptions":true}"#).unwrap();
        assert!(load(&path).stage_captions);
        // The web: on when the file predates it, off when the user said so.
        assert!(load(&path).assistant_web);
        std::fs::write(&path, br#"{"assistantWeb":false}"#).unwrap();
        assert!(!load(&path).assistant_web);
        std::fs::write(
            &path,
            br#"{"assistantName":"N0va","assistantNameSpellings":["Nofa",3,""],
                "assistantAcknowledgements":"no","presenceStyle":"spiral","presenceView":"transcript","stageSurface":"browser"}"#,
        )
        .unwrap();
        let s = load(&path);
        assert_eq!(s.assistant_name, "", "an invalid name is no name");
        assert_eq!(s.assistant_name_spellings, ["Nofa"]);
        assert!(s.assistant_acknowledgements);
        assert_eq!(s.presence_style, PresenceStyle::Prism);
        // The former conversation view is gone: ignored.
        assert_eq!(s.stage_surface, StageSurface::Browser);
        let s = Settings {
            assistant_name: "Alfred".into(),
            presence_style: PresenceStyle::Orb,
            ..Settings::default()
        };
        save(&path, &s).unwrap();
        assert_eq!(load(&path), s);
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(v["presenceStyle"], "orb");
        assert_eq!(v["assistantName"], "Alfred");
    }

    #[test]
    fn missing_or_corrupt_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        assert_eq!(load(&path), Settings::default());
        std::fs::write(&path, b"{not json").unwrap();
        assert_eq!(load(&path), Settings::default());
        // Unknown and missing fields are tolerated (older or newer versions).
        std::fs::write(&path, br#"{"lastVoiceId":"a","future":1}"#).unwrap();
        assert_eq!(
            load(&path),
            Settings {
                last_voice_id: Some("a".into()),
                ..existing()
            }
        );
        // A corrupt file is replaced by the next save.
        std::fs::write(&path, b"garbage").unwrap();
        save(&path, &Settings::default()).unwrap();
        assert_eq!(load(&path), Settings::default());
    }

    /// "Non, pas maintenant" in the setup wizard: no microphone at launch,
    /// no greeting (both read `assistant_active`), no owner steps started
    /// by themselves, even with a brain ready; choosing a brain later lifts
    /// it, and a replay asks again.
    #[test]
    fn a_declined_assistant_starts_nothing_by_itself() {
        let mut s = Settings::default();
        s.init.assistant_declined = true;
        assert!(!assistant_active(&s, true));
        assert!(!assistant_active(&s, false));
        s.init.brain = true;
        assert!(s.init.owner_pending());
        assert!(!s.init.owner_steps_due());
        let mut accepted = s.clone();
        accepted.init.assistant_declined = false;
        assert!(assistant_active(&accepted, true));
        assert!(!assistant_active(&accepted, false));
        assert!(accepted.init.owner_steps_due());
        crate::owner::replay_flags(&mut s);
        assert!(!s.init.assistant_declined);
    }

    /// The brain choice answered (the wizard's page or the Assistant tab):
    /// the brain step is done and not asked again, the replay is over, and
    /// an earlier "not now" no longer holds.
    #[test]
    fn choosing_a_brain_completes_the_brain_step() {
        let mut s = Settings::default();
        s.init.replay = true;
        s.init.assistant_declined = true;
        s.init.brain_chosen();
        assert!(s.init.brain && !s.init.replay && !s.init.assistant_declined);
        assert!(s.init.owner_steps_due());
        assert!(assistant_active(&s, true));
        // Kept in the file.
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.init, s.init);
        let mut d = Settings::default();
        d.init.assistant_declined = true;
        assert!(
            serde_json::to_string(&d)
                .unwrap()
                .contains(r#""assistantDeclined":true"#)
        );
    }
}
