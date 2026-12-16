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

//! The assistant's brains (the language models it can think with): which
//! exist, which the user has set up, and switching between them. Only the
//! in-app assistant gets this (`Tools::with_brains`), never outside agents.
//!
//! The rule, enforced by the host at apply time (`BrainsHost::switch`, over
//! the settings document's one apply path with [`crate::Actor::BrainSwitch`]):
//! the assistant may switch only to a brain that is **ready**, i.e. one the
//! user has already set up in the Settings tab (key or sign-in present, a
//! model), and may change the model and effort within it. Keys and
//! endpoints stay the user's. (The privacy notice is information only:
//! nothing has to be accepted.) A switch asked during a turn takes effect when that turn ends.
//!
//! This module holds the shapes, the spoken summary, and the matching of a
//! spoken target ("Opus", "le modèle local", "Claude Code") against a
//! listing, so the tools, the stage's chooser and the code-level voice
//! commands read brains the same way.

use async_trait::async_trait;
use cs_lang::{Lang, mt, tr};
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::studio::ApiResult;

/// A brain's state: `ready`, or why not.
pub const READY: &str = "ready";

/// How a provider is reached: what the user needs to use it. Declared by
/// the provider (`ProviderKind::access` in cs-agent), never read from its
/// id, so that a list can say it and tell apart two providers of one
/// vendor (its program on a subscription, its API with a key).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// A vendor's own program, on the user's subscription sign-in.
    #[default]
    Subscription,
    /// The vendor's API, with a key the user gives.
    ApiKey,
    /// A model run on this computer: nothing leaves it.
    ThisComputer,
    /// A compatible service at an address the user gives.
    Endpoint,
}

impl Access {
    /// Reached with something the user types in Settings (a key, an
    /// address).
    pub fn keyed(self) -> bool {
        matches!(self, Self::ApiKey | Self::Endpoint)
    }
}

/// One of the variants a model is offered in (a program's list that names
/// one entry per variant, folded by the program's own code): the id
/// requests use for it, and its name.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct BrainVariant {
    pub id: String,
    pub label: String,
    /// The variant this provider uses now.
    pub current: bool,
}

/// One model a provider offers.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct BrainModel {
    /// The id requests use (a Claude Code alias such as `opus`, a registry
    /// id for the local models).
    pub id: String,
    /// Its human name and version ("Claude Haiku 5.5"), from the provider's
    /// list or the app's tables (`catalog::model_name`), when known.
    pub name: Option<String>,
    /// One line about it ("Fastest for quick answers"), when known.
    pub note: Option<String>,
    /// The model this provider uses now.
    pub current: bool,
    /// The effort levels it takes (empty: no effort setting).
    pub efforts: Vec<String>,
    /// The level used when none is chosen, when known.
    pub default_effort: Option<String>,
    /// The provider's model recommended for conversation: the best trade
    /// between response time and intelligence (`provider::recommended` in
    /// cs-agent). A provider chosen with no model of its own starts on it.
    pub recommended: bool,
    /// The level set with it when it is filled in that way (`low`; `off`
    /// for the local model's thinking); `None` on other models.
    pub recommended_effort: Option<String>,
    /// Local models: installed on this computer.
    pub installed: Option<bool>,
    pub disk_bytes: Option<u64>,
    /// Local models: the memory it needs once loaded.
    pub memory_bytes: Option<u64>,
    /// Local models: `fits`, `tight`, `does_not_fit`, `unknown` (by the
    /// load rule, counting what loading it frees), or absent when loaded.
    pub fit: Option<String>,
    pub available_bytes: Option<u64>,
    /// Why it cannot be chosen now (not installed, does not fit).
    pub unavailable: Option<String>,
    /// An earlier version the provider still offers beside its current
    /// models (its own declaration): a list may fold these away.
    pub earlier: bool,
    /// The variants it is offered in, when it has several (`id` is then
    /// the first listed, the one used when none is chosen). A variant's id
    /// is a model id of the provider like any other.
    pub variants: Vec<BrainVariant>,
}

impl BrainModel {
    /// `id` names this model: its own id, or one of its variants'.
    pub fn is(&self, id: &str) -> bool {
        self.id == id || self.variants.iter().any(|v| v.id == id)
    }
}

/// One provider and its state.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct BrainEntry {
    /// `local`, `anthropic`, `openai`, `custom`, `claude-cli`, `codex-cli`.
    pub provider: String,
    pub name: String,
    /// Where it runs: "this computer", "Anthropic's servers"...
    pub runs_on: String,
    /// How it is reached.
    pub access: Access,
    /// [`READY`], or why not: `needs_key`, `needs_endpoint`, `needs_model`,
    /// `not_signed_in`, `cli_missing`, `cli_too_old`,
    /// `cli_unchecked`, `model_not_installed`, `runtime_missing`,
    /// `unsupported`, `does_not_fit`, `quota_exhausted`.
    pub state: String,
    /// Why not, in plain English.
    pub why: Option<String>,
    /// What the user must do (in the Settings tab, or a terminal).
    pub user_must: Option<String>,
    /// `quota_exhausted`: when the provider said the limit resets (Unix
    /// seconds).
    pub quota_resets_at: Option<u64>,
    /// The brain answering now.
    pub current: bool,
    /// The model this provider would use ('' when a CLI uses its default).
    pub model: String,
    pub effort: Option<String>,
    /// The models it can use: `registry` (local), `fetched` (listed by the
    /// provider this session), `suggested` (the app's list),
    /// `claude-code-table` (Claude Code's models, named, from the app's
    /// table), `catalog` (Codex), `configured` (only the one set).
    pub models_from: String,
    pub models: Vec<BrainModel>,
}

impl BrainEntry {
    pub fn ready(&self) -> bool {
        self.state == READY
    }

    /// The model `id` names (a variant's id names its model).
    pub fn model(&self, id: &str) -> Option<&BrainModel> {
        self.models.iter().find(|m| m.is(id))
    }
}

/// Every provider, in the settings' order.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct BrainsReport {
    pub brains: Vec<BrainEntry>,
    /// A switch asked during the turn now running, applied when it ends.
    pub pending: Option<BrainChoice>,
}

impl BrainsReport {
    /// The brain answering now first, and in every provider its model in
    /// use first; the rest in the settings' order (`crate::current`).
    pub fn current_first(mut self) -> Self {
        use crate::current::grouped_current_first;
        // A grouped list: the providers are the groups, their models the
        // items. Only the provider answering now makes a group current (a
        // model marked in another provider is that provider's own choice).
        // Inside a provider the models keep the provider's own order: the
        // one in use is marked, never moved, so choosing a model does not
        // reshuffle the rows under the pointer (the user's decision,
        // `docs/decisions/assistant-and-brains.md`).
        let groups: Vec<(BrainEntry, Vec<BrainModel>)> = self
            .brains
            .into_iter()
            .map(|mut b| {
                let models = std::mem::take(&mut b.models);
                (b, models)
            })
            .collect();
        let shown = grouped_current_first(groups, |b| b.current, &[]);
        self.brains = shown
            .into_iter()
            .map(|g| {
                let mut b = g.group;
                b.models = g.items.into_iter().map(|m| m.item).collect();
                b
            })
            .collect();
        self
    }

    pub fn current(&self) -> Option<&BrainEntry> {
        self.brains.iter().find(|b| b.current)
    }

    pub fn get(&self, provider: &str) -> Option<&BrainEntry> {
        self.brains.iter().find(|b| b.provider == provider)
    }
}

/// A brain to switch to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrainChoice {
    /// The provider, from list_brains: local, anthropic, openai, custom,
    /// claude-cli, codex-cli.
    pub provider: String,
    /// One of that provider's models, from list_brains. Default: the one
    /// it uses now.
    #[serde(default)]
    pub model: Option<String>,
    /// One of the model's effort levels, or "default". Default: kept if
    /// the model takes it, else the provider's default.
    #[serde(default)]
    pub effort: Option<String>,
}

/// Who asks for the switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchOrigin {
    /// The model, during its turn: applied when the turn ends.
    Tool,
    /// A click on the stage, or an utterance matched in code: applied now
    /// (or at the end of a turn that is running).
    Direct,
}

/// What a switch did.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct SwitchOutcome {
    /// `switched` (applied now), `scheduled` (from the next request: the
    /// turn running finishes with the brain it started with), `unchanged`.
    pub status: String,
    pub provider: String,
    pub provider_name: String,
    pub model: String,
    pub effort: Option<String>,
    /// Said aloud before the switch takes effect (the app says it itself).
    pub say_now: String,
}

#[async_trait]
pub trait BrainsHost: Send + Sync + 'static {
    /// Every provider with its state and models (cached lists only: nothing
    /// is fetched just to list).
    async fn brains(&self) -> BrainsReport;
    /// Switches, by the rule of the module doc. `Err` (`forbidden`,
    /// `unavailable`, `invalid`) with what the user must do when refused;
    /// nothing changed then.
    async fn switch(&self, choice: &BrainChoice, origin: SwitchOrigin) -> ApiResult<SwitchOutcome>;
    /// A user choice during guided setup may need a trip through Settings.
    async fn configure(&self, choice: &BrainChoice) -> ApiResult<SwitchOutcome> {
        self.switch(choice, SwitchOrigin::Direct).await
    }
    /// Opens the Settings tab (where the user sets brains up).
    fn open_settings(&self);

    /// The setup cards' programs (`claude-cli`, `codex-cli`, `agy-cli`,
    /// `opencode-cli`, `grok-cli`, `copilot-cli`) and what was found of each
    /// on this computer.
    async fn clis(&self) -> Vec<(String, CliPresence)> {
        Vec::new()
    }
    /// Where `choice`'s program stands, checked again now: usable (or not
    /// a CLI), signed out, or to install (missing, or found but unusable)
    /// with the automatic plan and the manual commands.
    async fn cli_check(&self, _choice: &BrainChoice) -> ApiResult<CliCheck> {
        Ok(CliCheck::Ready)
    }
    /// Runs the plan shown (or `method`, e.g. `"Homebrew"` on macOS when the
    /// user picked the alternative install), after the user's trusted
    /// confirmation. Each output line goes to `on_line`. `Ok`: what to tell
    /// the user (where it went, and whether a terminal still runs an older
    /// copy).
    async fn install_cli(
        &self,
        _choice: &BrainChoice,
        _method: Option<&str>,
        _on_line: &OnLine,
        _stop: &tokio_util::sync::CancellationToken,
    ) -> ApiResult<String> {
        Err(crate::studio::ApiError::unavailable(mt!(
            brains::host::NO_INSTALL
        )))
    }
    /// Opens a terminal on the CLI's own sign-in command.
    async fn open_sign_in(&self, _choice: &BrainChoice) -> ApiResult<()> {
        Err(crate::studio::ApiError::unavailable(mt!(
            brains::host::NO_TERMINAL
        )))
    }
    /// Opens a terminal on the command of the sign-in method `method` (an
    /// id of [`CliSignIn::methods`]; the command is the host's own).
    async fn open_sign_in_method(&self, choice: &BrainChoice, _method: &str) -> ApiResult<()> {
        self.open_sign_in(choice).await
    }
    /// Starts the sign-in method `method` of the CLI, hidden, on the user's
    /// click (an id of [`CliSignIn::methods`], never a command): the host
    /// reads what it prints and opens the link it shows when that link is
    /// on the vendor's list ([`CliSignInView`]). One at a time: a new start
    /// stops the previous one.
    async fn sign_in_start(&self, _choice: &BrainChoice, _method: &str) -> ApiResult<()> {
        Err(crate::studio::ApiError::unavailable(mt!(
            brains::host::NO_TERMINAL
        )))
    }
    /// What the sign-in started for `choice` shows now (`None`: none was
    /// started).
    async fn sign_in_view(&self, _choice: &BrainChoice) -> Option<CliSignInView> {
        None
    }
    /// Writes the code the vendor's page gave the user to the running
    /// sign-in. `code` is what the user typed or pasted in the step's own
    /// field: never a model's value, never logged nor kept.
    async fn sign_in_code(&self, _choice: &BrainChoice, _code: &str) -> ApiResult<()> {
        Err(crate::studio::ApiError::unavailable(mt!(
            brains::host::NO_TERMINAL
        )))
    }
    /// Stops the running sign-in, if any (its process is killed), and the
    /// mirrored sign-in screen ([`Self::terminal_start`]).
    fn sign_in_stop(&self) {}
    /// Starts the program's own sign-in screen in a pseudo-terminal, on
    /// the user's click: the invocation is the host's own table's, never
    /// the caller's. One at a time: a new start stops the previous one, and
    /// [`Self::sign_in_stop`] stops it. `Err`: no pseudo-terminal here, or
    /// the program did not start.
    async fn terminal_start(&self, _choice: &BrainChoice) -> ApiResult<()> {
        Err(crate::studio::ApiError::unavailable(mt!(
            brains::host::NO_TERMINAL
        )))
    }
    /// What the screen started for `choice` shows now (`None`: none was
    /// started). With `seen` (the revision of the view in hand), waits for
    /// the next change, at most `wait`. A link on the vendor's list goes to
    /// the browser the first time it shows, unless the program opens it
    /// itself.
    async fn terminal_view(
        &self,
        _choice: &BrainChoice,
        _seen: Option<u64>,
        _wait: std::time::Duration,
    ) -> Option<CliTerminalView> {
        None
    }
    /// What the user pressed or typed on the mirrored screen's step, for
    /// the program. Only from a click or a typed field on the page: never
    /// a model's value, never logged nor kept.
    async fn terminal_send(
        &self,
        _choice: &BrainChoice,
        _input: CliTerminalInput,
    ) -> ApiResult<()> {
        Err(crate::studio::ApiError::unavailable(mt!(
            brains::host::NO_TERMINAL
        )))
    }
    /// Whether the program of `choice` is signed in, asked with the
    /// vendor's own command that answers without a prompt and opens
    /// nothing (`None`: the vendor has none, or it did not say). Cheap
    /// enough to ask every few seconds while its sign-in screen is shown.
    async fn signed_in_now(&self, _choice: &BrainChoice) -> Option<bool> {
        None
    }
    /// Opens a terminal on the user's shell, for the commands they run
    /// themselves (nothing typed for them).
    async fn open_terminal(&self) -> ApiResult<()> {
        Err(crate::studio::ApiError::unavailable(mt!(
            brains::host::NO_TERMINAL
        )))
    }
    /// Opens `choice`'s vendor install page (the URL comes from the host's
    /// own table, never from the caller) in the default browser.
    async fn open_install_page(&self, _choice: &BrainChoice) -> ApiResult<()> {
        Err(crate::studio::ApiError::unavailable(mt!(
            brains::host::NO_BROWSER
        )))
    }
}

/// Receives an installer's output lines (a type alias, so that
/// `async_trait` keeps the `&str` lifetime higher-ranked).
pub type OnLine = dyn Fn(&str) + Send + Sync;

/// A CLI's installation, exactly as it will run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliInstallPlan {
    /// "Codex".
    pub name: String,
    /// "official install script", "official archive", "Homebrew", "npm".
    pub method: String,
    /// The official script or archive URL downloaded first.
    pub download: Option<String>,
    /// The command line run (for an archive, the file it writes).
    pub command: String,
    /// For an archive: what is taken from it and where it goes. Nothing
    /// runs; the folder is added to the user's PATH when missing.
    pub unpack: Option<CliUnpack>,
    /// The vendor's install page.
    pub docs: String,
    /// Preferred methods passed over, with why.
    pub skipped: Vec<String>,
}

/// The program an archive installation extracts, and the folder it goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliUnpack {
    /// `opencode.exe`.
    pub file: String,
    /// `%USERPROFILE%\.opencode\bin`, as the catalogue names it.
    pub into: String,
}

/// What the user runs to sign in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliSignIn {
    pub name: String,
    /// "codex login".
    pub command: String,
    /// The sign-in methods the vendor's program offers, in its order, from
    /// the host's table. Empty: only the command above, in a terminal.
    pub methods: Vec<CliSignInMethod>,
    /// Shown on the provider cards when the user leaves the sign-in
    /// without signing in: where that leaves the program (`None`: nothing
    /// to add; a program that is not a brain says so here).
    pub left: Option<String>,
    /// The host can show the program's own sign-in screen
    /// ([`BrainsHost::terminal_start`]): the step mirrors it instead of
    /// listing `methods`, which stay the way when it cannot be shown.
    pub terminal: bool,
    /// That screen is the program's own setup (its providers and keys),
    /// which the user closes when done, rather than one account's sign-in.
    pub setup: bool,
}

/// One sign-in method of a vendor's program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliSignInMethod {
    /// The host's id of the method (given back to it, never a command).
    pub id: String,
    /// As the vendor's own screen or help names it.
    pub label: String,
    pub way: CliSignInWay,
}

/// How a sign-in method is carried out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliSignInWay {
    /// The host runs the program's sign-in ([`BrainsHost::sign_in_start`]).
    Here,
    /// The user runs this command in a terminal.
    Terminal(String),
    /// A key entered in the app's settings, not a sign-in to the program.
    Settings,
}

/// What a sign-in the host runs shows now. Its `Debug` hides the link and
/// the code: neither may reach a log.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct CliSignInView {
    /// The program is still running.
    pub running: bool,
    /// The sign-in link, on the vendor's list (opened in the browser by
    /// the program or by the host).
    pub link: Option<String>,
    /// The program showed a link the host does not know: not opened.
    pub refused_link: bool,
    /// A one-time code the program printed, to type on the vendor's page.
    pub code: Option<String>,
    /// The program waits for the code its page gives the user.
    pub wants_code: bool,
}

impl std::fmt::Debug for CliSignInView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CliSignInView")
            .field("running", &self.running)
            .field("link", &self.link.is_some())
            .field("refused_link", &self.refused_link)
            .field("code", &self.code.is_some())
            .field("wants_code", &self.wants_code)
            .finish()
    }
}

/// A numbered choice on the program's own screen, in its words.
#[derive(Clone, PartialEq, Eq)]
pub struct CliTerminalOption {
    pub number: u32,
    pub label: String,
    /// The program's menu is on it.
    pub selected: bool,
}

impl std::fmt::Debug for CliTerminalOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CliTerminalOption")
            .field("number", &self.number)
            .field("selected", &self.selected)
            .finish_non_exhaustive()
    }
}

/// A colour of the mirrored screen, as the program asked for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliTerminalColor {
    /// One of the sixteen named colours (0 to 7, bright 8 to 15): the
    /// stage draws them with its own palette.
    Ansi(u8),
    Rgb(u8, u8, u8),
}

/// `len` characters of a row of the mirrored screen drawn one way. Data
/// for the stage's terminal block: never a style text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CliTerminalRun {
    pub len: u16,
    /// `None`: the terminal's own colour.
    pub fg: Option<CliTerminalColor>,
    pub bg: Option<CliTerminalColor>,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    /// Reverse video.
    pub inverse: bool,
}

/// What a vendor program's own sign-in screen shows now. It is that
/// program's data (it may show an account or a one-time code): shown to
/// the user, never logged, never given to a model, kept nowhere. Its
/// `Debug` prints none of it.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct CliTerminalView {
    /// The rows of the screen.
    pub lines: Vec<String>,
    /// How each row is drawn: its runs in order, their lengths in
    /// characters. Fewer rows than `lines`, or runs shorter than their
    /// row: the rest is plain.
    pub styles: Vec<Vec<CliTerminalRun>>,
    /// The rows that scrolled off the top of the screen, oldest first, and
    /// how each is drawn: what the user scrolls back to. The program's
    /// data as the rows are, kept by the host in memory only.
    pub history: Vec<String>,
    pub history_styles: Vec<Vec<CliTerminalRun>>,
    /// The cursor (row, column), when the program shows it.
    pub cursor: Option<(u16, u16)>,
    pub options: Vec<CliTerminalOption>,
    /// The screen shows a link the host may open (on the vendor's list).
    pub link: bool,
    /// Where that link is written: (row, column, length in characters)
    /// for each row it spans.
    pub link_cells: Vec<(u16, u16, u16)>,
    /// It shows links, none of which the host may open.
    pub refused_link: bool,
    /// The program is still running.
    pub running: bool,
    /// Grows with every change of the screen.
    pub revision: u64,
}

impl CliTerminalView {
    /// Something to read: a row that is not blank.
    pub fn readable(&self) -> bool {
        self.lines.iter().any(|l| !l.trim().is_empty())
    }
}

impl std::fmt::Debug for CliTerminalView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CliTerminalView")
            .field("lines", &self.lines.len())
            .field("options", &self.options.len())
            .field("link", &self.link)
            .field("refused_link", &self.refused_link)
            .field("running", &self.running)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

/// What the user did on the mirrored terminal, for the program. Built
/// only from the page's own `input` event on the step's terminal; the
/// `Debug` prints no content.
#[derive(Clone, PartialEq, Eq)]
pub enum CliTerminalInput {
    /// A key by its name (one of `scene::TERMINAL_KEYS`, or an arrow
    /// with its modifiers: `scene::terminal_modified_arrow`).
    Key(String),
    /// Control with this letter.
    Ctrl(char),
    /// Characters typed.
    Typed(String),
    /// A pasted text.
    Paste(String),
    /// Open the link the screen shows, if the host may.
    OpenLink,
    /// The size the page shows the terminal at, in cells.
    Resize { cols: u16, rows: u16 },
    /// The window's close control (change 70): the program is stopped and
    /// its state checked. Never sent to the program.
    Close,
}

impl CliTerminalInput {
    /// The value of a terminal's `input` event (checked by the stage:
    /// `scene::check_event`) as an input; `None` for any other shape.
    pub fn from_event(v: &Value) -> Option<Self> {
        let o = v.as_object().filter(|o| o.len() == 1)?;
        let (k, v) = o.iter().next()?;
        match k.as_str() {
            "key" => v
                .as_str()
                .filter(|k| crate::stage::scene::terminal_key(k))
                .map(|k| Self::Key(k.into())),
            "ctrl" => v
                .as_str()
                .and_then(|s| s.chars().next())
                .filter(char::is_ascii_lowercase)
                .map(Self::Ctrl),
            "text" => v.as_str().map(|t| Self::Typed(t.into())),
            "paste" => v.as_str().map(|t| Self::Paste(t.into())),
            "link" => (v == &Value::Bool(true)).then_some(Self::OpenLink),
            "close" => (v == &Value::Bool(true)).then_some(Self::Close),
            "size" => {
                let n = |key: &str| {
                    v.get(key)
                        .and_then(Value::as_u64)
                        .and_then(|n| u16::try_from(n).ok())
                };
                Some(Self::Resize {
                    cols: n("cols")?,
                    rows: n("rows")?,
                })
            }
            _ => None,
        }
    }
}

impl std::fmt::Debug for CliTerminalInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            // Which key, letter or text is what the user typed: not
            // printed.
            Self::Key(_) => "Key(..)",
            Self::Ctrl(_) => "Ctrl(..)",
            Self::Typed(_) => "Typed(..)",
            Self::Paste(_) => "Paste(..)",
            Self::OpenLink => "OpenLink",
            Self::Resize { .. } => "Resize",
            Self::Close => "Close",
        })
    }
}

/// What was found of a vendor's program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliPresence {
    Missing,
    Usable,
    /// Usable once signed in.
    NeedsSignIn,
    /// Found, but it cannot be used: never counted as installed.
    Unusable(CliStale),
}

/// A copy found that cannot be used (the nearest to usable when several).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliStale {
    pub path: String,
    /// As it reported it, or as its npm package says when it does not run.
    pub version: Option<String>,
    /// The oldest version the app works with, when this one is older.
    pub minimum: Option<String>,
    /// It did not run, or did not report a version.
    pub broken: bool,
    /// It runs, but is a version the app was not tested with: the series
    /// that was (`2.5.x`).
    pub untested: Option<String>,
    /// How to remove it (an old npm global under its own Node), text only.
    pub uninstall: Option<String>,
}

/// Where a provider's program stands before setting it up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliCheck {
    /// Usable, or not a program: set it up.
    Ready,
    SignIn(CliSignIn),
    /// Missing, or found but unusable.
    Install(Box<CliInstall>),
}

/// Installing a program: by the app (after the user's trusted click) or by
/// the user, from the same table of official methods.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliInstall {
    /// "Codex".
    pub name: String,
    pub stale: Option<CliStale>,
    /// The automatic installation, or why there is none here.
    pub plan: Result<CliInstallPlan, String>,
    /// Optional alternative automatic plan offered alongside `plan` (on
    /// macOS, Homebrew alongside the standard install script).
    pub alt_plan: Option<CliInstallPlan>,
    pub manual: CliManual,
}

/// The commands a user runs to install a program themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliManual {
    /// This computer's OS first.
    pub systems: Vec<CliManualOs>,
    /// The vendor's install page.
    pub docs: String,
    /// Run once installed ("codex login"), when the program has one.
    pub sign_in: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliManualOs {
    /// "macOS", "Linux", "Windows".
    pub os: String,
    pub this_computer: bool,
    /// (method, command line), preferred first.
    pub commands: Vec<(String, String)>,
}

// ---------------------------------------------------------------- lines

/// Where a brain shown as a line stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum BrainLineState {
    /// The brain answering now.
    InUse,
    /// Set up (key or sign-in present, a model): the user may switch to it.
    Ready,
    /// A vendor's program found on this computer and usable, not set up as
    /// a brain yet.
    Installed,
    /// A vendor's program found on this computer that needs its sign-in.
    NeedsSignIn,
}

/// The icon of a provider, wherever one is drawn (the stage's badge, cards,
/// lists and chat header, the desktop's brain list): the only mapping, so
/// that a provider looks the same everywhere. An id of `scene::ICONS`; the
/// desktop's icon set draws the same ids. One product, one icon: an API
/// and the program of the same vendor share theirs, two products never do
/// (tested). An unknown id gets the neutral `brain`.
pub fn icon(provider: &str) -> &'static str {
    match provider {
        "local" => "chip",
        "custom" => "endpoint",
        "anthropic" | "claude-cli" => "claude",
        "openai" | "codex-cli" => "chatgpt",
        "google" => "gemini",
        "agy-cli" => "antigravity",
        "opencode-cli" => "opencode",
        "grok-cli" => "grok",
        "copilot-cli" => "copilot",
        _ => "brain",
    }
}

/// One brain as a list shows it (the stage's models list, the desktop's
/// screen): information only, never a way to switch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BrainLine {
    /// `local`, `anthropic`, `claude-cli`, `agy-cli`...
    pub provider: String,
    /// The provider's icon ([`icon`]).
    pub icon: &'static str,
    pub name: String,
    /// The model it uses, as said ("Claude Sonnet"), when one is set.
    pub model: Option<String>,
    pub state: BrainLineState,
    pub current: bool,
    /// The provider's models, as sub-items: the one it uses first
    /// ([`crate::current`]). Empty when none is known.
    pub models: Vec<BrainLineModel>,
}

/// A model of a [`BrainLine`]: its name alone, under its provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BrainLineModel {
    pub name: String,
    /// The model answering now (its provider is the one in use).
    pub current: bool,
    /// The effort level it answers at, for the model answering now that
    /// has one.
    pub effort: Option<String>,
}

/// The program a CLI provider runs, as the setup cards name it.
fn program_name(provider: &str) -> Option<&'static str> {
    crate::workflows::choose_brain::CLIS
        .iter()
        .find(|(id, ..)| *id == provider)
        .map(|(_, _, tool)| *tool)
}

/// The brains worth a line: every provider that is ready (the one in use
/// marked), then the vendors' programs found on this computer that are not
/// already a line (usable: installed; signed out: to sign in). Nothing for
/// a provider with no key, a program missing or one that cannot run. The
/// one in use first ([`crate::current`]), the rest in the report's order.
pub fn lines(report: &BrainsReport, clis: &[(String, CliPresence)]) -> Vec<BrainLine> {
    let mut out: Vec<BrainLine> = report
        .brains
        .iter()
        .filter(|b| b.ready())
        .map(|b| BrainLine {
            provider: b.provider.clone(),
            icon: icon(&b.provider),
            name: b.name.clone(),
            model: (!b.model.is_empty()).then(|| model_label(b, &b.model)),
            state: if b.current {
                BrainLineState::InUse
            } else {
                BrainLineState::Ready
            },
            current: b.current,
            models: crate::current::ordered(
                b.models.iter().collect(),
                &[(crate::current::Role::InUse, &|m: &&BrainModel| {
                    m.id == b.model
                })],
            )
            .into_iter()
            .map(|m| {
                let current = b.current && m.id == b.model;
                BrainLineModel {
                    name: model_label(b, &m.id),
                    current,
                    effort: b
                        .effort
                        .clone()
                        .filter(|e| current && m.efforts.contains(e)),
                }
            })
            .collect(),
        })
        .collect();
    for (id, presence) in clis {
        if out.iter().any(|l| &l.provider == id) {
            continue;
        }
        let state = match presence {
            CliPresence::Usable => BrainLineState::Installed,
            CliPresence::NeedsSignIn => BrainLineState::NeedsSignIn,
            CliPresence::Missing | CliPresence::Unusable(_) => continue,
        };
        let name = report
            .get(id)
            .map(|b| b.name.clone())
            .or_else(|| program_name(id).map(String::from))
            .unwrap_or_else(|| id.clone());
        out.push(BrainLine {
            provider: id.clone(),
            icon: icon(id),
            name,
            model: None,
            state,
            current: false,
            models: Vec::new(),
        });
    }
    crate::current::ordered(
        out,
        &[(crate::current::Role::InUse, &|l: &BrainLine| l.current)],
    )
}

// ---------------------------------------------------------------- words

/// "Claude Opus par Claude Code", "Gemma 4 12B sur cet ordinateur": a
/// brain as it is said.
pub fn spoken_brain(lang: Lang, provider: &str, provider_name: &str, model: &str) -> String {
    let model = spoken_model(model);
    let model = model.trim();
    match (provider, model.is_empty()) {
        ("local", true) => tr!(lang, brains::LOCAL_MODEL),
        ("local", false) => tr!(lang, brains::LOCALLY, model = model),
        (_, true) => provider_name.to_string(),
        (p, false) if p.ends_with("-cli") => {
            tr!(
                lang,
                brains::THROUGH,
                model = model,
                provider = provider_name
            )
        }
        _ => format!("{model} ({provider_name})"),
    }
}

/// How `id`, one of `b`'s models, is said: its name and version when the
/// listing has it ("Claude Haiku 5.5"), else [`spoken_model`].
pub fn model_label(b: &BrainEntry, id: &str) -> String {
    b.model(id)
        .and_then(|m| m.name.clone())
        .unwrap_or_else(|| spoken_model(id))
}

/// `opus` → "Claude Opus" (the listing names the version when it can);
/// ids stay ids.
pub fn spoken_model(model: &str) -> String {
    match model {
        "opus" => "Claude Opus".into(),
        "sonnet" => "Claude Sonnet".into(),
        "haiku" => "Claude Haiku".into(),
        "fable" => "Claude Fable".into(),
        m => m.to_string(),
    }
}

/// What is announced before a switch takes effect.
pub fn announcement(lang: Lang, b: &BrainEntry, model: &str, _scheduled: bool) -> String {
    let who = spoken_brain(lang, &b.provider, &b.name, model);
    if b.provider == "local" {
        tr!(lang, brains::SWITCHING_LOCAL, who = who)
    } else {
        tr!(lang, brains::SWITCHING_HOSTED, who = who)
    }
}

/// "J'utilise Claude Opus par Claude Code."
pub fn current_line(lang: Lang, r: &BrainsReport) -> String {
    match r.current() {
        Some(b) => {
            let who = spoken_brain(lang, &b.provider, &b.name, &model_label(b, &b.model));
            match &b.effort {
                Some(e) => tr!(lang, brains::USING_EFFORT, who = who, effort = e),
                None => tr!(lang, brains::USING, who = who),
            }
        }
        None => tr!(lang, brains::NONE),
    }
}

/// The tool's one-line summary, fit to be read aloud.
pub fn summary(r: &BrainsReport) -> String {
    let mut parts = Vec::new();
    if let Some(b) = r.current() {
        let mut s = mt!(brains::summary::NOW, name = b.name);
        if !b.model.is_empty() {
            match b.model(&b.model).and_then(|m| m.name.as_deref()) {
                Some(name) if name != b.model => s.push_str(&mt!(
                    brains::summary::MODEL_NAMED,
                    name = name,
                    id = b.model
                )),
                _ => s.push_str(&mt!(brains::summary::MODEL, id = b.model)),
            }
        }
        if let Some(e) = &b.effort {
            s.push_str(&mt!(brains::summary::EFFORT, effort = e));
        }
        if !b.ready() {
            s.push_str(&mt!(brains::summary::NOT_READY_NOW, state = b.state));
        }
        s.push('.');
        parts.push(s);
    }
    let ready: Vec<&str> = r
        .brains
        .iter()
        .filter(|b| b.ready() && !b.current)
        .map(|b| b.name.as_str())
        .collect();
    parts.push(if ready.is_empty() {
        mt!(brains::summary::NONE_OTHER)
    } else {
        mt!(brains::summary::ALSO_READY, names = ready.join(", "))
    });
    let not: Vec<String> = r
        .brains
        .iter()
        .filter(|b| !b.ready())
        .map(|b| format!("{} ({})", b.name, b.state))
        .collect();
    if !not.is_empty() {
        parts.push(mt!(brains::summary::NOT_READY, brains = not.join(", ")));
    }
    if let Some(p) = &r.pending {
        parts.push(mt!(
            brains::summary::PENDING,
            provider = p.provider,
            model = p
                .model
                .as_deref()
                .map(|m| format!(" {m}"))
                .unwrap_or_default()
        ));
    }
    parts.join(" ")
}

// ---------------------------------------------------------------- matching

/// Names a provider goes by, folded (lower case, no accents): the
/// assistant's language's and English's (`brains.toml`).
pub fn provider_names(lang: Lang, provider: &str) -> Vec<String> {
    match provider_concept(provider) {
        Some(c) => cs_lang::lexicon(lang).forms(c).to_vec(),
        None => Vec::new(),
    }
}

/// The providers that have names in the lexicon (`brains.toml`,
/// `providers`), as the listing names them.
pub const NAMED_PROVIDERS: [&str; 9] = [
    "local",
    "anthropic",
    "openai",
    "google",
    "custom",
    "claude-cli",
    "codex-cli",
    "agy-cli",
    "opencode-cli",
];

fn provider_concept(provider: &str) -> Option<cs_lang::Concept> {
    use cs_lang::lex::brains::providers as p;
    Some(match provider {
        "local" => p::LOCAL,
        "anthropic" => p::ANTHROPIC,
        "openai" => p::OPENAI,
        "google" => p::GOOGLE,
        "custom" => p::CUSTOM,
        "claude-cli" => p::CLAUDE_CLI,
        "codex-cli" => p::CODEX_CLI,
        "agy-cli" => p::AGY_CLI,
        "opencode-cli" => p::OPENCODE_CLI,
        _ => return None,
    })
}

/// The concept of `concepts` whose form is the longest in `text` (the
/// earliest when two are as long), with its id.
fn longest_said(
    lang: Lang,
    text: &str,
    concepts: impl Iterator<Item = (&'static str, cs_lang::Concept)>,
) -> Option<&'static str> {
    longest_span(lang, text, concepts).map(|(id, ..)| id)
}

/// [`longest_said`] with where the form is: its first word and how many
/// words it takes, among the text's words.
fn longest_span(
    lang: Lang,
    text: &str,
    concepts: impl Iterator<Item = (&'static str, cs_lang::Concept)>,
) -> Option<(&'static str, usize, usize)> {
    let lex = cs_lang::lexicon(lang);
    let toks = cs_lang::tokens(text);
    let words: Vec<&str> = toks.iter().map(|t| t.folded.as_str()).collect();
    let mut best: Option<(&'static str, usize, usize)> = None;
    for (id, c) in concepts {
        for i in 0..words.len() {
            if let Some(n) = lex.starts_at(c, &words, i)
                && best.is_none_or(|(_, m, at)| n > m || (n == m && i < at))
            {
                best = Some((id, n, i));
            }
        }
    }
    best.map(|(id, n, at)| (id, at, n))
}

/// The provider an utterance names and the utterance without that name
/// (its other words, folded): what a request about one provider is
/// matched on, whatever the provider.
pub fn provider_and_rest(lang: Lang, text: &str) -> Option<(&'static str, String)> {
    let (id, at, n) = longest_span(
        lang,
        text,
        NAMED_PROVIDERS
            .into_iter()
            .filter_map(|id| Some((id, provider_concept(id)?))),
    )?;
    let toks = cs_lang::tokens(text);
    let rest: Vec<&str> = toks
        .iter()
        .enumerate()
        .filter(|(i, _)| *i < at || *i >= at + n)
        .map(|(_, t)| t.folded.as_str())
        .collect();
    Some((id, rest.join(" ")))
}

/// The provider a value names: its id, or one of its names as said
/// ("Claude Code", "the local model").
pub fn provider_of(lang: Lang, s: &str) -> Option<&'static str> {
    let s = cs_lang::trim_heard(s);
    if let Some(p) = NAMED_PROVIDERS.iter().find(|p| p.eq_ignore_ascii_case(s)) {
        return Some(p);
    }
    let folded = cs_lang::fold(s);
    let lex = cs_lang::lexicon(lang);
    let folded = lex
        .strip_start(cs_lang::lex::brains::ARTICLES, &folded)
        .unwrap_or(folded);
    NAMED_PROVIDERS
        .iter()
        .copied()
        .find(|p| provider_names(lang, p).contains(&folded))
}

/// The provider an utterance names, anywhere in it ("show me the models
/// of <provider>"): the longest of the lexicon's provider names wins, so
/// a program's name is not read as the API provider of the same brand.
pub fn provider_said(lang: Lang, text: &str) -> Option<&'static str> {
    longest_said(
        lang,
        text,
        NAMED_PROVIDERS
            .into_iter()
            .filter_map(|id| Some((id, provider_concept(id)?))),
    )
}

/// The effort levels that have words in the lexicon (`brains.toml`,
/// `efforts`). Which of them a model takes is the model's own declaration
/// ([`BrainModel::efforts`]).
pub const EFFORT_LEVELS: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];

/// The effort level a value is: a level's id, as providers name them
/// (lower-case letters). Whether the model takes it is checked where it
/// is applied.
pub fn effort_of(s: &str) -> Option<&str> {
    let s = s.trim();
    (!s.is_empty() && s.len() <= 16 && s.bytes().all(|b| b.is_ascii_lowercase())).then_some(s)
}

/// The effort level an utterance names ("with a high effort"), by the
/// lexicon's words.
pub fn effort_said(lang: Lang, text: &str) -> Option<&'static str> {
    longest_said(lang, text, effort_concepts())
}

fn effort_concepts() -> impl Iterator<Item = (&'static str, cs_lang::Concept)> {
    use cs_lang::lex::brains::efforts as e;
    EFFORT_LEVELS
        .into_iter()
        .zip([e::MINIMAL, e::LOW, e::MEDIUM, e::HIGH, e::XHIGH, e::MAX])
}

/// The effort level an utterance names and the utterance without the
/// words that name it (folded): what is left names the model.
pub fn effort_and_rest(lang: Lang, text: &str) -> Option<(&'static str, String)> {
    let (id, at, n) = longest_span(lang, text, effort_concepts())?;
    let toks = cs_lang::tokens(text);
    let rest: Vec<&str> = toks
        .iter()
        .enumerate()
        .filter(|(i, _)| *i < at || *i >= at + n)
        .map(|(_, t)| t.folded.as_str())
        .collect();
    Some((id, rest.join(" ")))
}

/// The word shown for an effort level (a level's id, as providers name
/// them): the language's own, else the id for a level the language files
/// do not know.
pub fn effort_label(lang: Lang, level: &str) -> String {
    match level {
        "minimal" => tr!(lang, choose_brain::LEVEL_MINIMAL),
        "low" => tr!(lang, choose_brain::LEVEL_LOW),
        "medium" => tr!(lang, choose_brain::LEVEL_MEDIUM),
        "high" => tr!(lang, choose_brain::LEVEL_HIGH),
        "xhigh" => tr!(lang, choose_brain::LEVEL_XHIGH),
        "max" => tr!(lang, choose_brain::LEVEL_MAX),
        other => other.to_string(),
    }
}

/// One line about an effort level, for the level chosen on its control.
pub fn effort_hint(lang: Lang, level: &str) -> Option<String> {
    Some(match level {
        "minimal" => tr!(lang, choose_brain::HINT_MINIMAL),
        "low" => tr!(lang, choose_brain::HINT_LOW),
        "medium" => tr!(lang, choose_brain::HINT_MEDIUM),
        "high" => tr!(lang, choose_brain::HINT_HIGH),
        "xhigh" => tr!(lang, choose_brain::HINT_XHIGH),
        "max" => tr!(lang, choose_brain::HINT_MAX),
        _ => return None,
    })
}

/// Names a model goes by: its id, its display name, its family ("opus",
/// "gemma"), normalised.
pub fn model_names(m: &BrainModel) -> Vec<String> {
    let mut out = vec![normalise(&m.id)];
    if let Some(n) = &m.name {
        out.push(normalise(n));
    }
    let id = m.id.to_ascii_lowercase();
    for family in [
        "opus", "sonnet", "haiku", "fable", "gemma", "qwen", "mini", "nano",
    ] {
        if id.contains(family) {
            out.push(family.to_string());
        }
    }
    // "gpt-5.4" said "gpt 5 4" or "gpt 5.4".
    out.push(normalise(&id.replace(['-', '.', '_'], " ")));
    out.retain(|s| !s.is_empty());
    out.dedup();
    out
}

/// Lower case, accents and punctuation off, single spaces (as the
/// workflows' voice matching).
pub fn normalise(text: &str) -> String {
    cs_engine::stt::junk::normalise(text)
}

/// What a spoken target names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// One brain (and a model when one was named).
    One(BrainChoice),
    /// Several fit: show the chooser.
    Ambiguous,
}

/// Reads `target` (the words after "passe sur", "utilise"...) against the
/// listing: providers by their names (the longest first: "claude code"
/// before "claude"), then models by theirs. `None` when nothing is named.
/// Among several fits, the ready ones win; still several: ambiguous.
pub fn match_target(lang: Lang, target: &str, r: &BrainsReport) -> Option<Target> {
    let lex = cs_lang::lexicon(lang);
    let normalized = normalise(target);
    let target = lex
        .strip_start(cs_lang::lex::brains::ARTICLES, &normalized)
        .unwrap_or(normalized);
    // A level said with the target ("<model> with a high effort") is read
    // apart; what is left names the brain. Whether the model takes the
    // level is checked where the choice is applied.
    let (effort, target) = match effort_and_rest(lang, &target) {
        Some((level, rest)) if !rest.is_empty() => (Some(level.to_string()), rest),
        _ => (None, target),
    };
    let target = target.as_str();
    let through = lex.forms(cs_lang::lex::brains::THROUGH);
    if target.is_empty() {
        return None;
    }
    let mut hits = Vec::new();
    for brain in &r.brains {
        let names = provider_names(lang, &brain.provider);
        if names.iter().any(|n| n == target) {
            hits.push((brain, None));
        }
        for model in &brain.models {
            let matches = model_names(model).iter().any(|alias| {
                target == alias
                    || names.iter().any(|name| {
                        target == format!("{name} {alias}")
                            || through.iter().any(|by| {
                                // "opus par claude code", and the brand
                                // said before it ("claude opus par …").
                                target == format!("{alias} {by} {name}")
                                    || target == format!("claude {alias} {by} {name}")
                            })
                    })
                    || (brain.provider == "claude-cli" && target == format!("claude {alias}"))
            });
            if matches {
                hits.push((brain, Some(model)));
            }
        }
    }
    if hits.iter().any(|(b, _)| b.ready()) {
        hits.retain(|(b, _)| b.ready());
    }
    match hits.as_slice() {
        [] => None,
        [(b, m)] => Some(Target::One(BrainChoice {
            provider: b.provider.clone(),
            model: m.map(|m| m.id.clone()),
            effort,
        })),
        _ => Some(Target::Ambiguous),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn model(id: &str, efforts: &[&str]) -> BrainModel {
        BrainModel {
            id: id.into(),
            name: None,
            note: None,
            current: false,
            efforts: efforts.iter().map(|s| s.to_string()).collect(),
            default_effort: None,
            recommended: false,
            recommended_effort: None,
            installed: None,
            disk_bytes: None,
            memory_bytes: None,
            fit: None,
            available_bytes: None,
            unavailable: None,
            earlier: false,
            variants: Vec::new(),
        }
    }

    /// How the providers of the tests are reached, as cs-agent declares it.
    pub fn access_of(provider: &str) -> Access {
        match provider {
            "local" => Access::ThisComputer,
            "custom" => Access::Endpoint,
            p if p.ends_with("-cli") => Access::Subscription,
            _ => Access::ApiKey,
        }
    }

    pub fn entry(provider: &str, name: &str, state: &str, models: Vec<BrainModel>) -> BrainEntry {
        BrainEntry {
            provider: provider.into(),
            name: name.into(),
            runs_on: "x".into(),
            access: access_of(provider),
            state: state.into(),
            why: None,
            user_must: None,
            quota_resets_at: None,
            current: false,
            model: models.first().map(|m| m.id.clone()).unwrap_or_default(),
            effort: None,
            models_from: "registry".into(),
            models,
        }
    }

    pub fn report() -> BrainsReport {
        let mut local = entry(
            "local",
            "Local model",
            READY,
            vec![
                model("gemma-4-12b-it-q4_k_m", &["on"]),
                model("qwen3.5-9b-q4_k_m", &[]),
            ],
        );
        local.models[0].name = Some("Gemma 4 12B".into());
        let anthropic = entry(
            "anthropic",
            "Claude (Anthropic)",
            "needs_key",
            vec![model("claude-opus-5-5", &["low", "high"])],
        );
        let mut cc = entry(
            "claude-cli",
            "Claude Code (CLI)",
            READY,
            ["sonnet", "haiku", "opus", "fable"]
                .iter()
                .map(|m| model(m, &["low", "high"]))
                .collect(),
        );
        cc.current = true;
        let codex = entry(
            "codex-cli",
            "Codex (CLI)",
            READY,
            vec![model("gpt-6-luna", &["low"])],
        );
        let openai = entry(
            "openai",
            "ChatGPT (OpenAI)",
            READY,
            vec![model("gpt-5.4", &[])],
        );
        let google = entry(
            "google",
            "Google (Gemini)",
            READY,
            vec![model("gemini-3.8-flash", &["low"])],
        );
        BrainsReport {
            brains: vec![local, anthropic, openai, google, cc, codex],
            pending: None,
        }
    }

    #[test]
    fn the_brain_in_use_comes_first_and_its_models_keep_their_order() {
        let mut r = report();
        let cc = r
            .brains
            .iter_mut()
            .find(|b| b.provider == "claude-cli")
            .unwrap();
        cc.model = "opus".into();
        cc.models[2].current = true;
        let r = r.current_first();
        let order: Vec<&str> = r.brains.iter().map(|b| b.provider.as_str()).collect();
        assert_eq!(
            order,
            [
                "claude-cli",
                "local",
                "anthropic",
                "openai",
                "google",
                "codex-cli"
            ]
        );
        // The provider's own order: the model in use is marked, not moved.
        let models: Vec<&str> = r.brains[0].models.iter().map(|m| m.id.as_str()).collect();
        let before = report();
        let listed: Vec<&str> = before
            .brains
            .iter()
            .find(|b| b.provider == "claude-cli")
            .unwrap()
            .models
            .iter()
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(models, listed);
        assert!(
            r.brains[0]
                .models
                .iter()
                .any(|m| m.id == "opus" && m.current)
        );
        // Again: nothing moves.
        assert_eq!(r.clone().current_first(), r);
    }

    /// The provider ids of `cs_agent::ProviderKind::ALL` (a test of the
    /// desktop crate checks this list against it) and of the setup's
    /// programs, with the vendor each belongs to.
    const PROVIDER_VENDORS: [(&str, &str); 11] = [
        ("local", "local"),
        ("custom", "custom"),
        ("anthropic", "anthropic"),
        ("claude-cli", "anthropic"),
        ("openai", "openai"),
        ("codex-cli", "openai"),
        ("google", "gemini"),
        ("agy-cli", "antigravity"),
        ("opencode-cli", "opencode"),
        ("grok-cli", "xai"),
        ("copilot-cli", "github"),
    ];

    #[test]
    fn every_provider_has_its_own_icon_of_the_stage_set() {
        let icons = crate::stage::scene::ICONS;
        for (id, ..) in crate::workflows::choose_brain::CLIS {
            assert!(
                PROVIDER_VENDORS.iter().any(|(p, _)| *p == id),
                "{id}: a setup program without a vendor in this test"
            );
        }
        for (id, vendor) in PROVIDER_VENDORS {
            let i = icon(id);
            assert!(icons.contains(&i), "{id}: {i} is not a stage icon");
            assert_ne!(i, "brain", "{id}: the fallback, not an icon of its own");
            for (other, other_vendor) in PROVIDER_VENDORS {
                assert_eq!(
                    i == icon(other),
                    vendor == other_vendor,
                    "{id} and {other}: one icon per vendor, never shared"
                );
            }
        }
        // An id nobody declared: the neutral icon, itself drawn.
        assert_eq!(icon("unknown-cli"), "brain");
        assert!(icons.contains(&"brain"));
    }

    #[test]
    fn lines_show_the_usable_brains_and_the_programs_found_once() {
        let mut r = report();
        // Claude Code is current but listed after the others in the report.
        let clis = vec![
            ("claude-cli".to_string(), CliPresence::Usable),
            ("codex-cli".to_string(), CliPresence::Usable),
            ("agy-cli".to_string(), CliPresence::Usable),
            ("opencode-cli".to_string(), CliPresence::NeedsSignIn),
            ("grok-cli".to_string(), CliPresence::Missing),
        ];
        let l = lines(&r, &clis);
        let got: Vec<(&str, BrainLineState, bool)> = l
            .iter()
            .map(|l| (l.provider.as_str(), l.state, l.current))
            .collect();
        use BrainLineState::*;
        assert_eq!(
            got,
            [
                ("claude-cli", InUse, true),
                ("local", Ready, false),
                ("openai", Ready, false),
                ("google", Ready, false),
                ("codex-cli", Ready, false),
                ("agy-cli", Installed, false),
                ("opencode-cli", NeedsSignIn, false),
            ]
        );
        // The key not set: no line; a program only found: its own name.
        assert!(!l.iter().any(|l| l.provider == "anthropic"));
        assert_eq!(l[5].name, "Antigravity CLI");
        assert_eq!(l[5].icon, "antigravity");
        assert_eq!(l[0].icon, "claude");
        assert_eq!(l[1].icon, "chip");
        assert_eq!(l[0].model.as_deref(), Some("Claude Sonnet"));
        assert_eq!(l[1].model.as_deref(), Some("Gemma 4 12B"));
        // A program signed out that is also a brain entry: one line, the
        // entry's name, to sign in.
        r.brains
            .iter_mut()
            .find(|b| b.provider == "codex-cli")
            .unwrap()
            .state = "not_signed_in".into();
        let clis = vec![("codex-cli".to_string(), CliPresence::NeedsSignIn)];
        let l = lines(&r, &clis);
        let codex: Vec<&BrainLine> = l.iter().filter(|l| l.provider == "codex-cli").collect();
        assert_eq!(codex.len(), 1);
        assert_eq!(codex[0].state, NeedsSignIn);
        assert_eq!(codex[0].name, "Codex (CLI)");
        // Serialised for the desktop screen.
        assert_eq!(
            serde_json::to_value(NeedsSignIn).unwrap(),
            serde_json::json!("needs-sign-in")
        );
        // Nothing set up, nothing found: no line.
        let mut none = report();
        for b in &mut none.brains {
            b.state = "needs_key".into();
        }
        assert!(lines(&none, &[("grok-cli".into(), CliPresence::Missing)]).is_empty());
    }

    fn one(text: &str) -> Option<(String, Option<String>)> {
        match match_target(Lang::French, text, &report())? {
            Target::One(c) => Some((c.provider, c.model)),
            Target::Ambiguous => Some(("?".into(), None)),
        }
    }

    #[test]
    fn a_model_said_with_an_effort_is_the_model_and_the_level() {
        let mut r = report();
        let mut neon = model("gemini-4-neon", &["low", "medium", "high", "xhigh"]);
        neon.name = Some("Gemini 4 Neon".into());
        r.brains
            .push(entry("agy-cli", "Antigravity (CLI)", READY, vec![neon]));
        let said = |lang: Lang, text: &str| match match_target(lang, text, &r) {
            Some(Target::One(c)) => Some((c.provider, c.model, c.effort)),
            _ => None,
        };
        let neon = |e: Option<&str>| {
            Some((
                "agy-cli".to_string(),
                Some("gemini-4-neon".to_string()),
                e.map(String::from),
            ))
        };
        for text in [
            "Gemini 4 Neon with a high effort",
            "Gemini 4 Neon at high effort",
            "Gemini 4 Neon, high effort",
        ] {
            assert_eq!(said(Lang::English, text), neon(Some("high")), "{text}");
        }
        for text in [
            "Gemini 4 Neon avec un effort élevé",
            "Gemini 4 Neon en effort élevé",
            "Gemini 4 Neon en high",
            "Gemini 4 Neon effort high",
        ] {
            assert_eq!(said(Lang::French, text), neon(Some("high")), "{text}");
        }
        assert_eq!(
            said(Lang::French, "Gemini 4 Neon en xhigh"),
            neon(Some("xhigh"))
        );
        // Without a level, as before; a level alone names no brain.
        assert_eq!(said(Lang::French, "Gemini 4 Neon"), neon(None));
        assert_eq!(said(Lang::English, "high effort"), None);
        // The words shown for the levels, and an unknown level as its id.
        assert_eq!(effort_label(Lang::French, "xhigh"), "Très élevé");
        assert_eq!(effort_label(Lang::English, "on"), "on");
        assert!(effort_hint(Lang::English, "low").is_some());
        assert_eq!(effort_hint(Lang::English, "on"), None);
    }

    #[test]
    fn spoken_targets() {
        let p = |s: &str, m: Option<&str>| Some((s.to_string(), m.map(String::from)));
        assert_eq!(one("le modèle local"), p("local", None));
        assert_eq!(one("Gemma"), p("local", Some("gemma-4-12b-it-q4_k_m")));
        assert_eq!(one("Qwen"), p("local", Some("qwen3.5-9b-q4_k_m")));
        assert_eq!(one("Claude Code"), p("claude-cli", None));
        // Opus: the API's is not set up, Claude Code's is.
        assert_eq!(one("Opus"), p("claude-cli", Some("opus")));
        assert_eq!(
            one("Claude Opus par Claude Code"),
            p("claude-cli", Some("opus"))
        );
        assert_eq!(one("Codex"), p("codex-cli", None));
        assert_eq!(one("ChatGPT (Codex)"), p("codex-cli", None));
        assert_eq!(one("ChatGPT"), p("openai", None));
        assert_eq!(one("Gemini"), p("google", None));
        assert_eq!(one("Google"), p("google", None));
        // Claude alone is the API (not set up): still that one, the host
        // says what is missing.
        assert_eq!(one("Claude"), p("anthropic", None));
        assert_eq!(one("Claude Opus"), p("claude-cli", Some("opus")));
        assert_eq!(one("gpt 5.4"), p("openai", Some("gpt-5.4")));
        // Codex's and ChatGPT's both fit "luna or 5.4"? No: two providers
        // named, two ready: the chooser.
        assert_eq!(one("Codex ou ChatGPT"), None);
        assert_eq!(one("Opus pour écrire un poème"), None);
        assert_eq!(one("la météo"), None);
        assert_eq!(one(""), None);
    }

    #[test]
    fn words_for_speech() {
        let r = report();
        assert_eq!(
            current_line(Lang::French, &r),
            "J'utilise Claude Sonnet par Claude Code (CLI)."
        );
        let b = r.get("claude-cli").unwrap();
        assert_eq!(
            announcement(Lang::French, b, "opus", true),
            "Je passe sur Claude Opus par Claude Code (CLI) ; vos prochaines demandes lui seront envoyées."
        );
        let l = r.get("local").unwrap();
        assert!(announcement(Lang::English, l, "", false).contains("stay on this computer"));
        let s = summary(&r);
        assert!(
            s.starts_with("Now: Claude Code (CLI), model sonnet."),
            "{s}"
        );
        assert!(
            s.contains("Not ready: Claude (Anthropic) (needs_key)"),
            "{s}"
        );
    }
}
