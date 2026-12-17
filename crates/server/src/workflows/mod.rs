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

//! Workflows: multi-step work defined and run by the server, step by step.
//! The model never decides the steps, their order or their validity: it
//! starts a workflow, reads the current step (what to say, what is
//! expected, the valid option ids) and relays what the user *said* with
//! `workflow_answer`. Clicks on the stage need no model at all: the engine
//! validates the answer, acts, shows the next step and speaks its prompt.
//!
//! - A workflow is a [`Workflow`]: its state, the [`Step`] to show now,
//!   and what an answer does. Adding one is a definition (a [`WorkflowDef`]
//!   and a type), not plumbing: rendering, voice matching, the tools, the
//!   timeout and the consent rule are the engine's.
//! - Every step scene is built here from the catalogue and is trusted.
//!   While a workflow runs, model scenes are refused (`ui_*` answer with an
//!   explanation): the workflow keeps the stage until it ends.
//! - **`user_only` steps** (the consent of `clone_voice`, any approval) are
//!   answered only by a click on the step's trusted `confirm` with its box
//!   ticked: [`Input::Confirm`] carries a [`Consent`] that only the click
//!   path makes. `workflow_answer`, voice and model scenes cannot.
//! - One workflow at a time; cancellable at every step (it then removes
//!   what it made); abandoned after [`IDLE_TIMEOUT`] without an answer.

pub mod actions;
pub mod ask_brain;
pub mod audio_devices;
pub mod audio_workbench;
pub mod browse_directory;
pub mod browser;
pub mod choose_brain;
pub mod clone_voice;
pub mod delete_message;
pub mod dev_inbox;
pub mod dictation;
pub mod downloads;
pub mod edit_watch;
pub mod edit_words;
pub mod fake;
pub mod generated_audio;
pub mod history;
pub mod history_list;
pub mod intent;
pub mod isolate_voices;
pub mod known;
pub mod models_list;
pub mod near;
pub mod new_project;
pub mod open_discussion;
pub mod open_files;
pub mod outreach;
pub mod owner_voice;
pub mod params;
pub mod reply_draft;
pub mod resume_work;
pub mod route;
pub mod selection;
pub mod settings;
pub mod slots;
pub mod start_dev_task;
pub mod voice;
pub mod voice_for_model;
pub mod voice_language;
pub mod voice_message;
pub mod voices_list;
pub mod watch_discussion;
pub mod which_kind;

use async_trait::async_trait;
use cs_engine::{ModelId, ModelInfo, VoiceMeta};
use cs_lang::{mt, tr};
use serde_json::{Map, Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, mpsc};
use tokio_util::sync::CancellationToken;

use crate::reference::{ReferenceFacts, ReferenceHost};
use crate::stage::protocol::{EventName, Node};
use crate::stage::{Answer, Consent, Stage};
use crate::studio::{ApiError, ApiResult};
use browser::{Browse, ListError, Listing, Place};
use std::path::{Path, PathBuf};

/// A spoken answer or start that put a step at work returns once this has
/// passed, the work going on ([`Workflows::held_briefly`]).
pub const ANSWER_WAIT: Duration = Duration::from_millis(500);

/// Late lines kept while the turn slot is busy ([`Workflows::say_line`]):
/// past them the oldest is dropped, its moment gone.
const MAX_LINES: usize = 4;

/// Speech and status wait this long at most for a step at work.
pub const LOCK_WAIT: Duration = Duration::from_millis(1500);

/// A workflow nobody answered for this long is cancelled.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Enforces keeping a single voice model loaded when the machine does not
/// have enough memory to keep two different voice models resident side by
/// side.
#[derive(Debug, Clone, Default)]
pub(crate) struct VoiceModelGuard {
    assistant_model: Option<ModelId>,
    disallowed: Vec<ModelId>,
}

impl VoiceModelGuard {
    pub(crate) fn for_models<I>(
        host: &dyn WorkflowHost,
        assistant_model: Option<ModelId>,
        models: I,
    ) -> Self
    where
        I: IntoIterator<Item = ModelId>,
    {
        let mut disallowed = Vec::new();
        if let Some(am) = assistant_model {
            for m in models {
                if m != am && !host.can_coexist_tts(am, m) && !disallowed.contains(&m) {
                    disallowed.push(m);
                }
            }
        }
        Self {
            assistant_model,
            disallowed,
        }
    }

    pub(crate) fn allows(&self, model: ModelId) -> bool {
        !self.disallowed.contains(&model)
    }

    pub(crate) fn allows_opt(&self, model: Option<ModelId>) -> bool {
        model.is_none_or(|m| self.allows(m))
    }

    pub(crate) fn disabled_reason(&self, lang: cs_lang::Lang) -> String {
        let model = self
            .assistant_model
            .map(|m| m.display_name())
            .unwrap_or_default();
        tr!(lang, watch_discussion::VOICE_MODEL_DISABLED, model = model)
    }

    pub(crate) fn refused_reason(&self, lang: cs_lang::Lang) -> String {
        let model = self
            .assistant_model
            .map(|m| m.display_name())
            .unwrap_or_default();
        tr!(lang, watch_discussion::VOICE_DIFFERENT_MODEL, model = model)
    }
}

// ---------------------------------------------------------------- steps

/// One option of a `choice` step.
#[derive(Debug, Clone, PartialEq)]
pub struct Opt {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
    /// Not offered now, with why.
    pub disabled: Option<String>,
    /// Other words that name it, for spoken answers (normalised when
    /// matched).
    pub aliases: Vec<String>,
    /// One of the page's icons (`scene::ICONS`).
    pub icon: Option<&'static str>,
    /// The group it is shown under ([`Step::groups`], by its id).
    pub group: Option<String>,
    /// A short mark beside its label ("recommended").
    pub badge: Option<String>,
    /// The one in use (`crate::current`): the page marks it.
    pub current: Option<crate::current::Role>,
    /// Shown once its card's "more" row was pressed ([`OptGroup::more`]).
    pub extra: bool,
}

/// A group of a `Choice` step's options: a section with its heading (the
/// provider of the models under it, with its mark and its state).
#[derive(Debug, Clone, PartialEq)]
pub struct OptGroup {
    pub id: String,
    pub title: String,
    pub icon: Option<&'static str>,
    /// One short line beside the title (its state: ready, needs a key).
    pub meta: Option<String>,
    /// The group of the one in use.
    pub current: bool,
    /// What follows is for a step shown as cards that fold
    /// ([`Step::accordion`]). One muted line under the title.
    pub subtitle: Option<String>,
    /// A dot before `meta`: `ok` or `warn`.
    pub tone: Option<&'static str>,
    /// The card unfolded (one at most).
    pub open: bool,
    /// A label above the first card of each run of cards naming it.
    pub section: Option<String>,
    /// The label of the row that reveals the card's `extra` options.
    pub more: Option<String>,
    /// Its options are actions, not a set to choose one from.
    pub actions: bool,
}

impl OptGroup {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: None,
            meta: None,
            current: false,
            subtitle: None,
            tone: None,
            open: false,
            section: None,
            more: None,
            actions: false,
        }
    }
}

impl Opt {
    pub fn new(id: &str, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            description: None,
            disabled: None,
            aliases: Vec::new(),
            icon: None,
            group: None,
            badge: None,
            current: None,
            extra: false,
        }
    }

    pub fn extra(mut self, extra: bool) -> Self {
        self.extra = extra;
        self
    }

    pub fn group(mut self, id: impl Into<String>) -> Self {
        self.group = Some(id.into());
        self
    }

    pub fn badge(mut self, text: impl Into<String>) -> Self {
        self.badge = Some(text.into());
        self
    }

    pub fn current(mut self, role: crate::current::Role) -> Self {
        self.current = Some(role);
        self
    }

    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn describe(mut self, d: impl Into<String>) -> Self {
        self.description = Some(d.into());
        self
    }

    pub fn disabled(mut self, why: impl Into<String>) -> Self {
        self.disabled = Some(why.into());
        self
    }

    pub fn aliases(mut self, a: &[&str]) -> Self {
        self.aliases.extend(a.iter().map(|s| s.to_string()));
        self
    }

    /// The forms of a concept in `lang` (and English) as aliases.
    pub fn said(mut self, lang: cs_lang::Lang, c: cs_lang::Concept) -> Self {
        let lex = cs_lang::lexicon(lang);
        self.aliases.extend(lex.forms(c).iter().cloned());
        self
    }
}

/// A field of a `form` step.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub id: String,
    pub label: String,
    /// `text`, `select`, `radio` (the options one per line) or `steps`
    /// (the options as the ordered stops of one track).
    pub kind: &'static str,
    pub value: Option<String>,
    pub placeholder: Option<String>,
    pub help: Option<String>,
    pub options: Vec<Opt>,
    /// The field of the same form whose value decides which of this
    /// field's options are offered ([`Self::by`]).
    pub follows: Option<String>,
    /// For each value of the followed field: the options offered (ids,
    /// among [`Self::options`]) and the one shown chosen. A value without
    /// an entry offers none: the field is not shown.
    pub by: Vec<FieldScope>,
}

/// What a field offers for one value of the field it follows.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldScope {
    pub when: String,
    pub options: Vec<String>,
    pub value: Option<String>,
}

impl Field {
    pub fn text(id: &str, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: "text",
            value: None,
            placeholder: None,
            help: None,
            options: Vec::new(),
            follows: None,
            by: Vec::new(),
        }
    }

    pub fn select(id: &str, label: impl Into<String>, options: Vec<Opt>) -> Self {
        Self {
            kind: "select",
            options,
            ..Self::text(id, label)
        }
    }

    /// One of a few options, shown one per line.
    pub fn radio(id: &str, label: impl Into<String>, options: Vec<Opt>) -> Self {
        Self {
            kind: "radio",
            ..Self::select(id, label, options)
        }
    }

    /// One of a small ordered set of levels, lowest first: a track with a
    /// stop per level (an option's description is the line shown under
    /// the track while it is the level chosen).
    pub fn steps(id: &str, label: impl Into<String>, options: Vec<Opt>) -> Self {
        Self {
            kind: "steps",
            ..Self::select(id, label, options)
        }
    }

    /// The options offered depend on the value of `field`.
    pub fn follows(mut self, field: &str, by: Vec<FieldScope>) -> Self {
        self.follows = Some(field.into());
        self.by = by;
        self
    }

    /// Whether the field is one option among [`Self::options`].
    pub fn one_of_options(&self) -> bool {
        matches!(self.kind, "select" | "radio" | "steps")
    }

    pub fn value(mut self, v: impl Into<String>) -> Self {
        self.value = Some(v.into());
        self
    }

    pub fn placeholder(mut self, v: impl Into<String>) -> Self {
        self.placeholder = Some(v.into());
        self
    }

    pub fn help(mut self, v: impl Into<String>) -> Self {
        self.help = Some(v.into());
        self
    }
}

/// What a step waits for.
#[derive(Debug, Clone, PartialEq)]
pub enum Expect {
    /// One option id.
    Choice {
        options: Vec<Opt>,
    },
    /// One line or a paragraph of text.
    Text {
        label: String,
        value: String,
    },
    Form {
        fields: Vec<Field>,
        submit: String,
    },
    /// A take from the stage's recorder.
    Take {
        max_secs: f32,
        /// Ends by itself after the user spoke and went quiet.
        auto_end: Option<crate::reference::AutoEnd>,
        /// The reading time of the text to read, when there is one: the
        /// automatic end waits for it.
        expect_secs: Option<f32>,
    },
    /// A range over a file the host probed.
    Range {
        source_id: String,
        duration_secs: f64,
        start: f64,
        end: f64,
        min_secs: f64,
        max_secs: f64,
        use_label: String,
    },
    /// A click on the trusted confirm, its box ticked: `user_only`.
    Confirm {
        /// The confirm's own title (what is being agreed to).
        title: String,
        check: String,
        confirm: String,
        cancel: String,
        /// Its cancel is a "no" the workflow answers (an
        /// `Input::Action("decline")`) rather than the end of the workflow.
        decline: bool,
        /// A second way to agree (another form of the same act), its box
        /// ticked as for `confirm`: [`Input::ConfirmAlt`].
        alt: Option<String>,
    },
    /// Nothing: the step works ([`Workflow::progress`]) and moves on.
    Progress {
        label: String,
    },
}

impl Expect {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Choice { .. } => "choice",
            Self::Text { .. } => "text",
            Self::Form { .. } => "form",
            Self::Take { .. } => "take",
            Self::Range { .. } => "range",
            Self::Confirm { .. } => "confirm",
            Self::Progress { .. } => "none",
        }
    }
}

/// A step as the workflow describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub id: &'static str,
    pub title: String,
    /// The prompt, written for speech; shown too.
    pub say: String,
    /// Extra trusted content (a script to read, players, facts).
    pub body: Vec<Node>,
    /// Trusted content shown under the answer block (actions that belong
    /// to it, such as a confirmation of what was typed or said).
    pub after: Vec<Node>,
    pub notice: Option<String>,
    /// The notice confirms what was done ("saved"), shown as a success
    /// rather than a warning.
    pub notice_done: bool,
    pub expects: Expect,
    pub can_back: bool,
    /// The generic Cancel is shown (false: the step offers its own way out).
    pub can_cancel: bool,
    /// An OK beside Cancel: the step's choices act as they are made, so
    /// OK only ends it as done (`DONE_ACTION`); none by default.
    pub can_finish: bool,
    /// Shows a top-right close cross (`×`) on the step's card so long lists
    /// can be closed without scrolling to the bottom.
    pub can_dismiss: bool,
    /// Moves the keyboard focus to the answer form's first field whenever
    /// it changes (0: never); a patch, the page stays.
    pub focus: u32,
    /// The answer runs work worth a "working" scene (an import).
    pub acts: bool,
    /// Shown with the step once the workflow produced it (the new voice).
    pub result: Option<Value>,
    /// A `Progress` step's fraction done (0 to 1), when known.
    pub fraction: Option<f32>,
    /// A `Progress` step whose work can be stopped while it runs (the bar's
    /// Cancel, "annule", `workflow_cancel`): its [`Ctx::stop`] is cancelled
    /// from outside the engine's lock. The workflow then decides where it
    /// goes (an explicit cancel of the workflow follows).
    pub cancellable: bool,
    /// A `Progress` step whose work can go on without it (the bar's
    /// "Continue in the background", `lex::voice::background`): its
    /// [`Ctx::detach`] is cancelled from outside the engine's lock and the
    /// workflow ends, the work announcing its own end through the host.
    pub backgroundable: bool,
    /// A `Progress` step showing the shared install slot's work on this
    /// model: its block follows the slot's status (phase, bytes, detail;
    /// [`Stage::set_install_shown`]) and the app's banner steps aside.
    pub install: Option<String>,
    /// The step acts on the web page shown (waits for it, opens a
    /// discussion on it): the page stays beside it. Otherwise the step
    /// takes the whole view ([`WorkflowHost::page_use`]).
    pub uses_page: bool,
    /// The user may dictate its text field (a `Text` step's, or a form's
    /// first text field): what they say is written into it in code, not
    /// sent to a model ([`dictation`]).
    pub dictation: bool,
    /// Its text field takes a name (a person, a discussion, a voice): what
    /// fills it, typed, said or relayed by a model, loses the sentence
    /// punctuation and quotes speech to text puts around it
    /// ([`cs_lang::trim_heard`]), and a dictated utterance replaces it
    /// rather than adding to it.
    pub name_field: bool,
    /// A `Take` step whose recorder starts as soon as the step is shown
    /// (the user's command was the start: a voice message in their own
    /// voice). Its prompt is shown, not said, so nothing of ours plays into
    /// the take.
    pub record_now: bool,
    /// A `Choice` step whose options are ticked rather than picked: the
    /// ids ticked now. A click toggles one
    /// (`Input::Action("multi-<ids>")`); a pick by voice or by the model
    /// stays one option.
    pub multi: Option<Vec<String>>,
    /// A `Choice` step whose options are shown by group, in this order
    /// (already [`crate::current::grouped_current_first`]'s): each option
    /// names its group ([`Opt::group`]).
    pub groups: Vec<OptGroup>,
    /// A `Choice` step by group shown as cards that fold, one open at a
    /// time (the stage's `accordion` layout): a header pressed is
    /// `Input::Action("open-<group>")` or `"fold-<group>"`, the row that
    /// reveals a card's other options `"more-<group>"`.
    pub accordion: bool,
    /// The option shown chosen in the open card.
    pub chosen: Option<String>,
    /// The label of what a card offers to choose from ("Model").
    pub question: Option<String>,
    /// Trusted controls shown in the open card, under its options (the
    /// settings of what is chosen).
    pub inside: Vec<Node>,
    /// The ids of its text fields (a form's, or `text` for a `Text` step)
    /// that show a Paste button: a click reads the clipboard into that
    /// field only (the page's clipboard API, else the host's own read,
    /// [`WorkflowHost::clipboard_text`]); never submitted.
    pub paste: Vec<&'static str>,
    /// The step mirrors another program's screen and its controls press
    /// that program's keys (a vendor program's own sign-in): only the
    /// user's own click or typing on the page answers it. The engine
    /// refuses every answer, value or press of a model there, and the
    /// model reads none of its actions but Back and Cancel.
    pub mirror: bool,
    /// An answer to the step can start another program for the user (a
    /// vendor program's sign-in): the engine refuses every answer, value
    /// or press of a model there. What the user says or clicks answers it
    /// as on any step.
    pub by_user: bool,
}

impl Step {
    pub fn new(
        id: &'static str,
        title: impl Into<String>,
        say: impl Into<String>,
        expects: Expect,
    ) -> Self {
        Self {
            id,
            title: title.into(),
            say: say.into(),
            body: Vec::new(),
            after: Vec::new(),
            notice: None,
            notice_done: false,
            expects,
            can_back: true,
            can_cancel: true,
            can_finish: false,
            can_dismiss: false,
            focus: 0,
            acts: false,
            result: None,
            fraction: None,
            cancellable: false,
            backgroundable: false,
            install: None,
            uses_page: false,
            dictation: false,
            name_field: false,
            record_now: false,
            multi: None,
            groups: Vec::new(),
            accordion: false,
            chosen: None,
            question: None,
            inside: Vec::new(),
            paste: Vec::new(),
            mirror: false,
            by_user: false,
        }
    }

    pub fn user_only(&self) -> bool {
        matches!(self.expects, Expect::Confirm { .. })
    }
}

/// The action of a step's OK (`Step::can_finish`): its choices are made,
/// the step ends as done.
pub const DONE_ACTION: &str = "wf-done";

/// An answer, already in the step's terms.
#[derive(Debug)]
pub enum Input {
    /// Built only from a validated event on the host settings block.
    Settings(Value),
    Choice(String),
    Text(String),
    Form(Map<String, Value>),
    Take(Result<ReferenceFacts, String>),
    Range(f64, f64),
    /// Only from a click on the trusted confirm: `Some` when its box was
    /// ticked.
    Confirm(Option<Consent>),
    /// The same, from the confirm's second button (`alt`).
    ConfirmAlt(Option<Consent>),
    /// A named action of the step ("record").
    Action(String),
    /// What the user typed, pressed or pasted on the interactive terminal
    /// of a mirrored step: only ever built from the page's `input` event
    /// on the host's own scene. Its `Debug` prints nothing of it.
    Terminal(Typed),
}

/// A value the user typed, kept out of every `Debug` output.
pub struct Typed(pub Value);

impl std::fmt::Debug for Typed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Typed(..)")
    }
}

/// A model's answer as the workflow reads it ([`Workflow::model_answer`]).
#[derive(Debug)]
pub enum ModelAnswer {
    Input(Input),
    Values(Map<String, Value>),
}

/// What an answer did.
#[derive(Debug, Clone, PartialEq)]
pub enum Next {
    /// The workflow moved (or stayed, with its notice): show `step()`.
    Show,
    Done(Value),
}

/// The host side of workflows: the reference pipeline plus voices, models,
/// cloning and speech.
#[async_trait]
pub trait WorkflowHost: ReferenceHost {
    /// The clipboard's text, read natively, for a step's Paste button the
    /// page could not read it for (`None`: no text, or no way to read it
    /// here). Only on that click; never logged nor sent to a model.
    async fn clipboard_text(&self) -> Option<String> {
        None
    }
    async fn close_directory(&self, _dir: Option<&Path>) -> ApiResult<String> {
        Err(ApiError::unavailable(if cfg!(target_os = "macos") {
            "Tracked Finder windows require macOS.".to_string()
        } else {
            mt!(
                workflows::host::CLOSE_WINDOW_UNAVAILABLE,
                file_manager = crate::os_words::file_manager()
            )
        }))
    }

    /// Open a local directory in the operating system's file manager.
    async fn open_directory(&self, _dir: &Path) -> ApiResult<()> {
        Err(ApiError::unavailable(mt!(workflows::host::NO_FILE_MANAGER)))
    }

    async fn voices(&self) -> Vec<VoiceMeta>;
    async fn voice_models(&self) -> Vec<ModelInfo>;
    /// The audio devices, to choose the microphone of a take (`None`: no
    /// choice here, the current one records).
    fn audio_devices(&self) -> Option<Arc<dyn crate::audio_devices::AudioDevicesHost>> {
        None
    }
    /// The voices of a video (`isolate_voices`); `None`: not available.
    fn isolation(&self) -> Option<Arc<dyn crate::isolation::IsolationHost>> {
        None
    }
    /// The recording kept with voice `id` (`clone_voice`'s `from_voice`)
    /// becomes the reference being prepared, in the version that was
    /// cloned, with its source; the transcript kept with it, when there is
    /// one. Nothing is cloned: the consent step comes as for any take.
    async fn use_voice_original(&self, id: &str) -> ApiResult<VoiceOriginal> {
        let _ = id;
        Err(ApiError::unavailable(mt!(
            workflows::clone_voice::NO_ORIGINAL_HOST
        )))
    }
    /// The most recent file the page view saved that the decoder reads (a
    /// voice note downloaded from a web page): `clone_voice`'s value
    /// `download: "last"`, so its path never passes through the model.
    async fn recent_download(&self) -> Option<PathBuf> {
        None
    }
    /// The `n` most recent such files (newest first): `downloads:
    /// "last:N"`, several voice notes to choose from.
    async fn recent_downloads(&self, n: usize) -> Vec<PathBuf> {
        let _ = n;
        self.recent_download().await.into_iter().collect()
    }
    /// Suitable voice notes the latest audio inspection of the page shown
    /// listed (0: none, or no page).
    async fn page_audio_count(&self) -> usize {
        0
    }
    /// Chooses up to `search.max` voice notes of the discussion open on the
    /// page by the rule in code (`cs_server::page::pick_candidates`),
    /// looking further up when none is shown (`crate::page_notes`),
    /// downloads them, and gives their files with how the search ended.
    async fn collect_page_audio(&self, _search: NotesSearch) -> ApiResult<NotesFound> {
        Err(ApiError::unavailable(mt!(workflows::host::NO_PAGE)))
    }
    /// A web page is shown in place of the assistant view (the host can
    /// open a discussion on it).
    async fn page_shown(&self) -> bool {
        false
    }
    /// The rows the page shown lists (its discussions), their titles, at
    /// most `max`, for the user to pick one on the stage. The site's data:
    /// shown to the user only, never sent to a model.
    async fn page_rows(&self, _max: usize) -> Vec<String> {
        Vec::new()
    }
    /// Opens the discussion `name` (as the user typed or said it) on the
    /// page shown, matched loosely by the page's own ranking (speech to
    /// text's spellings). `Err(Unavailable)`: no page to do it on (the
    /// model's sequence goes on as before).
    async fn open_discussion(&self, _name: &str) -> ApiResult<Discussion> {
        Err(ApiError::unavailable(mt!(workflows::host::NO_PAGE)))
    }
    /// Opens the discussion of row `title`, one of [`Self::page_rows`] the
    /// user pressed: that row itself, not a search by its words.
    async fn open_row(&self, title: &str) -> ApiResult<Discussion> {
        self.open_discussion(title).await
    }
    /// The page's state now, once it has settled a moment (never `Ready`
    /// while it loads or still changes). Hosts without a page: `Ready`.
    async fn page_readiness(&self) -> PageReadiness {
        PageReadiness::Ready
    }
    /// What a workflow does with the web page shown: `Some((task, uses))`
    /// while one shows a step (the clone task it belongs to, and whether
    /// the step acts on the page), `None` once none runs. The host lays
    /// the page out accordingly (beside the step, hidden behind it, or
    /// closed when it was its task's).
    fn page_use(&self, _running: PageUse) {}
    /// Keeps where a resumable workflow stands (`None`: it ended), for the
    /// next launch to offer it again ([`resume_work`]). The host stores it
    /// under the data root; it never reaches a model.
    fn keep_resume_point(&self, _point: Option<resume_work::ResumePoint>) {}
    /// Work sent to the background ended. `Ok(args)`: workflow `workflow`
    /// shows what it made when started with `args` (once nothing else
    /// runs); `Err(line)`: it failed, `line` says why. The host forgets
    /// the resume point after starting it or saying the line.
    fn background_done(&self, _workflow: &'static str, _out: Result<Map<String, Value>, String>) {}
    /// The clone task `old` ended (`new: None`: cancelled or done) or was
    /// replaced by a new request (`new`, with its words): a page opened
    /// for it closes, unless the new request is about the same site.
    fn clone_task_changed(&self, _old: u64, _new: Option<(u64, &str)>) {}
    /// Brings the page in front of the stage, for the user to act on it
    /// (open the discussion themselves, answer a dialog).
    async fn show_page(&self) {}
    /// What is measured on a voice note to choose it
    /// (`cs_engine::note_quality`).
    async fn note_quality(&self, _path: &Path) -> ApiResult<cs_engine::note_quality::NoteQuality> {
        Err(ApiError::unavailable(mt!(workflows::host::NO_MEASUREMENT)))
    }
    /// The audio editor (`audio_workbench`); `None`: not available.
    fn editing(&self) -> Option<Arc<dyn crate::editing::EditHost>> {
        None
    }
    /// Files the install of what `model` needs to clone (the model, or
    /// its cloning parts): a request the user confirms on a trusted card
    /// (or the window's dialog); nothing downloads before. `Unavailable`:
    /// no one to confirm it here.
    async fn request_clone_install(&self, _model: ModelId) -> ApiResult<()> {
        Err(ApiError::unavailable(""))
    }
    /// An install of `model` is waiting for the user's answer or running.
    async fn install_pending(&self, _model: ModelId) -> bool {
        false
    }
    /// Opens the app's settings at the Hugging Face token (the token is
    /// typed there only: never on the stage, never by voice).
    async fn open_token_settings(&self) -> ApiResult<()> {
        Err(ApiError::unavailable(""))
    }
    /// Opens a model's own page (a catalogue entry's gate page, never an
    /// address from a model) in the default browser.
    async fn open_model_page(&self, _url: &str) -> ApiResult<()> {
        Err(ApiError::unavailable(""))
    }
    /// The voice the assistant speaks with (its id), when one is set:
    /// said before it is overwritten by a new voice of its name.
    async fn assistant_voice(&self) -> Option<String> {
        None
    }
    /// The default model for new voices (`voices.defaultModel`).
    async fn default_model(&self) -> Option<ModelId>;
    /// The current voice model: the model of the voice the assistant
    /// speaks with now, else the default model for new voices. Listed
    /// first wherever voice models are offered.
    async fn current_voice_model(&self) -> Option<ModelId> {
        self.default_model().await
    }
    /// Whether the machine has enough memory to keep two different voice
    /// models resident at the same time. Defaults to same-model only.
    fn can_coexist_tts(&self, a: ModelId, b: ModelId) -> bool {
        a == b
    }
    /// Clones the prepared reference. Needs the user's [`Consent`], which
    /// only a click on a trusted confirm makes.
    async fn create_voice(&self, order: VoiceOrder, consent: Consent) -> ApiResult<VoiceMeta>;
    /// Drops the reference (cancel: nothing left behind).
    async fn discard_reference(&self);
    /// Deletes the recording kept with voice `id` (the user unticked
    /// keeping it): the voice stays.
    async fn forget_original(&self, _id: &str) -> ApiResult<VoiceMeta> {
        Err(ApiError::unavailable(mt!(
            workflows::clone_voice::NO_ORIGINAL_HOST
        )))
    }
    /// Says a short text with the assistant's voice (if answers are read
    /// aloud), taking the turn slot so hands-free does not hear it. False
    /// when the slot was busy and nothing was said (the engine says it
    /// later, if the step is still the same).
    async fn say(&self, text: &str) -> bool;
    /// Silences what [`Self::say`] is generating or saying now: the step it
    /// asks was answered meanwhile (a voice model on the CPU can take
    /// longer to generate a prompt than the user takes to click).
    async fn hush(&self) {}
    /// Says `text` with voice `voice_id` (the new voice's first words).
    async fn speak_with(&self, voice_id: &str, text: &str) -> ApiResult<()>;

    /// The sample of ready-made voice `card` (`cs_engine::GALLERY`) in
    /// `language`: generated the first time (about 10 s), cached after. It
    /// becomes what [`HostClip::Designed`](crate::reference::HostClip)
    /// plays.
    async fn design_preview(
        &self,
        _card: &str,
        _language: &str,
    ) -> ApiResult<cs_engine::DesignedPreview> {
        Err(ApiError::unavailable(mt!(workflows::host::NO_DESIGNED)))
    }

    /// Adds the ready-made voice whose sample is `preview_id` to the
    /// voices. Needs no consent: the engine takes only a sample it made
    /// itself, never a recording of someone.
    /// `replace`: as [`VoiceOrder::replace`].
    async fn adopt_designed(
        &self,
        _preview_id: &str,
        _name: &str,
        _replace: Option<&str>,
    ) -> ApiResult<VoiceMeta> {
        Err(ApiError::unavailable(mt!(workflows::host::NO_DESIGNED)))
    }

    /// Lists a folder for the file browser (hidden and system entries
    /// left out, links followed). The default reads the disk.
    async fn list_dir(&self, dir: &Path) -> Result<Listing, ListError> {
        let dir = dir.to_path_buf();
        tokio::task::spawn_blocking(move || browser::read_listing(&dir))
            .await
            .unwrap_or_else(|e| Err(ListError::Other(e.to_string())))
    }

    /// The browser's shortcuts. The default: the usual folders of `$HOME`
    /// and the mounted volumes.
    async fn places(&self, lang: cs_lang::Lang) -> Vec<Place> {
        // On Windows the profile folder is USERPROFILE; HOME, when a Unix
        // shell (Git Bash, MSYS) set it, may be another folder or path form.
        let home = if cfg!(windows) {
            std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
        } else {
            std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
        };
        let Some(home) = home.map(PathBuf::from) else {
            return Vec::new();
        };
        tokio::task::spawn_blocking(move || browser::system_places(&home, lang))
            .await
            .unwrap_or_default()
    }

    /// The folder the browser opens first: the last one a file was picked
    /// in, if known.
    async fn start_dir(&self) -> Option<PathBuf> {
        None
    }

    /// A file was picked in `dir`: the next browser starts there.
    async fn remember_dir(&self, _dir: &Path) {}

    /// An audio file the user chose (a browser, the editor): "this file"
    /// in a later request of this session of the app.
    async fn remember_file(&self, _path: &Path) {}

    /// The audio file chosen last in this session of the app.
    async fn last_file(&self) -> Option<PathBuf> {
        None
    }

    async fn discord_owner(&self) -> Option<settings::discord::Owner> {
        None
    }

    async fn prepare_discord(&self, _owner: &settings::discord::Owner) -> bool {
        false
    }

    async fn discord_rooms(
        &self,
        _owner: &settings::discord::Owner,
    ) -> Vec<settings::discord::Room> {
        vec![]
    }

    async fn open_discord_portal(&self) -> Option<u64> {
        None
    }

    async fn discord_portal_step(&self, _portal: &settings::discord::Portal) -> Value {
        Value::Null
    }

    /// Shows the site `host` in place of the assistant view (nothing when
    /// it is shown already), kept as the user's own page: it stays once the
    /// workflow that opened it ends.
    async fn open_site(&self, _host: &str) -> ApiResult<()> {
        Err(ApiError::unavailable(mt!(workflows::host::NO_PAGE)))
    }

    /// Shows the site `host` for the clone task in progress (a voice from a
    /// messaging site): the page then lives as the task's, closed when the
    /// task ends. The default: as [`Self::open_site`].
    async fn open_site_for_task(&self, host: &str) -> ApiResult<()> {
        self.open_site(host).await
    }

    /// The host can show a messaging site in place of the assistant view
    /// (a page view and web access): the clone's mode step offers them.
    fn opens_sites(&self) -> bool {
        false
    }

    /// The title of the discussion open on the page shown (the site's
    /// data), if one is open: the recipient of a send made there.
    async fn open_chat(&self) -> Option<String> {
        None
    }

    /// The text waiting unsent in the composer of the discussion open on
    /// the page shown (a reply typed there), if any: the words of a voice
    /// message asked for with none said. The site's data, never sent to a
    /// model.
    async fn composer_draft(&self) -> Option<String> {
        None
    }

    /// The host of the web page shown now, if any (a context provider:
    /// a messaging site already open is the site of a send).
    async fn shown_site(&self) -> Option<String> {
        None
    }

    /// Workflow `name` finished with `result` (not cancelled). Called with
    /// the engine's lock held: start nothing here, spawn instead. `result`
    /// may hold a `private` part (a hand-over that names a file): given
    /// here only, never in what the model or the page receives.
    fn workflow_done(&self, _name: &'static str, _result: &Value) {}

    /// The app did something the assistant's model should know on its
    /// next turn (a message sent or deleted in a web discussion): kept in
    /// the host's journal of state changes, which carries no name.
    fn record_change(&self, _change: crate::StateChange) {}

    /// The session's pseudonyms of known names (`crate::pseudonyms`): a
    /// workflow that reads names (a contacts file) makes them known.
    fn known_names(&self) -> Option<std::sync::Arc<crate::pseudonyms::Pseudonyms>> {
        None
    }

    /// The act of that id in the session's action history, with the name of
    /// its discussion (for code only: compared, never shown to a model).
    fn recorded_act(&self, _seq: u64) -> Option<(crate::StateChange, Option<String>)> {
        None
    }

    /// The system's own file dialog ("Browse with the Finder" on macOS); `None` when
    /// the user closed it.
    async fn pick_file(&self) -> ApiResult<Option<PathBuf>> {
        Err(ApiError::unavailable(mt!(workflows::host::NO_FILE_DIALOG)))
    }

    /// Cancels the install running in the shared slot (the Cancel of a
    /// step showing it, or "annule" said meanwhile).
    async fn cancel_install(&self) {}

    /// A clip the user asked for plays now (a sample, a preview, the
    /// reference; not the assistant's own speech): a step's prompt waits
    /// for it to end rather than cut it.
    fn clip_playing(&self) -> bool {
        false
    }
}

/// A prompt waits this long at most for a clip to end; past it, it is
/// dropped (the user is listening to something else).
const PROMPT_WAITS_FOR_CLIP: Duration = Duration::from_secs(60);

/// The recording kept with a voice, made the reference
/// ([`WorkflowHost::use_voice_original`]).
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceOriginal {
    pub reference: ReferenceFacts,
    /// The transcript kept with it; empty when none was.
    pub transcript: String,
}

/// What to clone, once consent is given.
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceOrder {
    pub name: String,
    pub language: String,
    pub model: ModelId,
    pub text: Option<VoiceText>,
    /// Made from the recording kept with this voice (its id), not from the
    /// reference being prepared: the engine's `clone_from_original`, which
    /// puts the new voice in that recording's group.
    pub from_voice: Option<String>,
    /// The voice of the same name and model the new one takes the place of
    /// (its id): set only after the user's click on the trusted overwrite
    /// step, never from a model, a word or the interpreter.
    pub replace: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum VoiceText {
    /// The script that was read: Whisper transcribes the take, the script
    /// is the fallback.
    Script(String),
    /// The text the user checked.
    Transcript(String),
}

/// What a workflow gets to work with.
pub struct Ctx<'a> {
    pub host: &'a Arc<dyn WorkflowHost>,
    pub stage: &'a Arc<Stage>,
    /// The assistant's language: what steps say and how answers are read.
    pub lang: cs_lang::Lang,
    /// Cancelled when the user stops a cancellable progress step
    /// ([`Step::cancellable`]) while it runs; never otherwise.
    pub stop: CancellationToken,
    /// Cancelled when the user sends a backgroundable progress step's work
    /// to the background ([`Step::backgroundable`]): the workflow lets the
    /// work go on by itself and ends; [`Ctx::stop`] still stops the work
    /// ("cancel everything").
    pub detach: CancellationToken,
}

impl Ctx<'_> {
    /// Shows `step` again while its progress runs (a new fraction or
    /// label), without moving the engine's state.
    pub fn show_progress(&self, step: &Step) {
        self.stage
            .show_host(render(step, self.lang), Some(step.title.clone()));
    }
}

#[async_trait]
pub trait Workflow: Send + Sync {
    /// The step to show now.
    fn step(&self) -> Step;

    /// Preserve a local edit across auxiliary steps without accepting it.
    fn typed_draft(&mut self, _key: &str, _value: &str) {}
    /// Checks and acts on an answer to the current step. `Err`: why it is
    /// not valid (the step stays, with that notice).
    async fn answer(&mut self, ctx: &Ctx<'_>, input: Input) -> Result<Next, String>;
    /// Runs the current `Progress` step.
    async fn progress(&mut self, ctx: &Ctx<'_>) -> Next;
    /// Goes back one step; false at the first.
    fn back(&mut self) -> bool;
    /// Every step of this workflow acts on the web page shown (a voice
    /// message recorded there, a download from it): the page stays beside
    /// them. Per step: [`Step::uses_page`].
    fn uses_page(&self) -> bool {
        false
    }
    /// Cancelled, failed or abandoned: remove what it made.
    async fn cleanup(&mut self, ctx: &Ctx<'_>);

    /// The step shown mirrors something that changes by itself (another
    /// program's screen): a wait, of a few seconds at most, for its next
    /// change, with its own pause first (it bounds how often the step is
    /// shown again). The engine then calls [`Self::refresh`]. `None`, the
    /// default: nothing to watch.
    fn watch(&self) -> Option<Watch> {
        None
    }

    /// Reads again what [`Self::watch`] waited for. True when the step
    /// changed: it is shown again (only what changed is sent to the
    /// page), and a progress step it moved to runs.
    async fn refresh(&mut self, _ctx: &Ctx<'_>) -> bool {
        false
    }

    /// Values of the workflow (its slots), given in any order at any step:
    /// applied whole or not at all (`Err`: why). The workflow then shows
    /// the first step still missing a value. Returns the keys applied.
    async fn fill(
        &mut self,
        _ctx: &Ctx<'_>,
        _values: &Map<String, Value>,
    ) -> Result<Vec<String>, String> {
        Err(mt!(workflows::run::TAKES_NO_VALUES))
    }

    /// Whether a model's values reach [`Self::fill`] (the default). False
    /// for a workflow whose values start something only the user may
    /// start (a provider's setup, which runs its program's sign-in): they
    /// are then taken from the user's own words or clicks only.
    fn model_fills(&self) -> bool {
        true
    }

    /// An utterance read in code as values (`None`: code cannot tell).
    fn spoken_values(&self, _text: &str) -> Option<Map<String, Value>> {
        None
    }

    /// Match a closed choice after checking named values.
    fn spoken_answer(&self, step: &Step, text: &str, lang: cs_lang::Lang) -> Option<voice::Spoken> {
        voice::match_spoken(step, text, lang)
    }

    /// On a step only a click answers (a trusted confirm), what an
    /// utterance still does there (`None`, the default: nothing, it goes on
    /// as a request): one of the step's own actions (an `act-*` button,
    /// never the confirm), or one value changed while the others are kept.
    /// The consent stays a click whatever this returns.
    fn spoken_on_confirm(
        &self,
        _step: &Step,
        _text: &str,
        _lang: cs_lang::Lang,
    ) -> Option<ModelAnswer> {
        None
    }

    /// On the step shown, a spoken cancel ("annule") or the Cancel button
    /// is this answer rather than the end of the workflow (`None`: it ends
    /// it, as everywhere).
    fn cancel_as(&self) -> Option<Input> {
        None
    }

    /// What the model relays to the step shown, read by the workflow before
    /// the step's generic rules (`None`: those rules). A name the user said
    /// is a value to confirm, not a typed answer.
    fn model_answer(&self, _answer: &Value) -> Option<ModelAnswer> {
        None
    }

    /// Values the model gives that the workflow reads as an answer to the
    /// step shown (a list installing the model it names) rather than as
    /// values to keep (`None`, the default: [`Self::fill`]).
    fn values_input(&self, _values: &Map<String, Value>) -> Option<Input> {
        None
    }

    /// What the model's press of one of the step's actions does, given the
    /// input a click on it would give (the default: the same). A workflow
    /// whose action is the user's own choice turns it into its request
    /// here (a list's Use of a speech-to-text model: the "use it" card).
    fn model_press(&self, input: Input) -> Input {
        input
    }

    /// An answer to step `step_id`, which is no longer shown, as values.
    fn answer_as_values(&self, _step_id: &str, _answer: &Value) -> Option<Map<String, Value>> {
        None
    }

    /// The values known and those missing, for the model and the views.
    fn slots(&self) -> Value {
        Value::Null
    }

    /// Arguments that show the workflow again where it stands, beyond its
    /// parameters' values (the chosen items: `view: selection`), for the
    /// history ([`Workflows::place_of`]). Never a `user_only` value.
    fn place_args(&self) -> Map<String, Value> {
        Map::new()
    }

    /// The file browser of the step shown, if it has one.
    fn browser(&mut self) -> Option<&mut browser::FileBrowser> {
        None
    }

    /// A file picked in the browser, as the step's answer.
    fn picked(&self, path: PathBuf) -> Input {
        let mut m = Map::new();
        m.insert("path".into(), path.to_string_lossy().into_owned().into());
        Input::Form(m)
    }

    /// The browser's selection confirmed (several mode), as the step's
    /// answer. The default: its first file, as if picked.
    fn confirmed(&mut self, items: Vec<browser::Entry>) -> Input {
        match items.into_iter().find(|e| !e.dir) {
            Some(e) => self.picked(e.path),
            None => Input::Action("confirmed".into()),
        }
    }
}

/// The wait of [`Workflow::watch`].
pub type Watch = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

/// A workflow the model can start.
#[async_trait]
pub trait WorkflowDef: Send + Sync {
    fn name(&self) -> &'static str;
    fn description(&self) -> String;
    /// What `args` may hold, for the tool description.
    fn args_help(&self) -> String;
    /// One line for a reader that only picks the workflow (the
    /// interpreter, `docs/interpreter.md`): the first sentence of
    /// [`Self::description`].
    fn summary(&self) -> String {
        first_sentence(&self.description())
    }
    /// The user may ask for it (the interpreter offers it); false for the
    /// workflows only the app starts (a question it asks by itself).
    fn requested_by_user(&self) -> bool {
        true
    }
    /// The requests it serves ([`route`]): a model may not start it for a
    /// request that asks something else. Empty: not checked.
    fn intents(&self) -> &'static [route::Intent] {
        &[]
    }
    /// Its parameters ([`params`]): what it needs, of which type, from
    /// where. The engine fills them before the start; the workflow's steps
    /// ask only for what is still missing.
    fn params(&self) -> &'static [params::Param] {
        &[]
    }
    /// A place the user returns to (the chosen files, the generated audio,
    /// the editor): the history list offers to show it again. Others (a
    /// clone, a send) did something; they are not places to return to.
    fn navigable(&self) -> bool {
        false
    }
    /// Not an action of the history (the history list itself).
    fn recorded(&self) -> bool {
        true
    }
    /// Offered again at the next launch when the app closed while it ran
    /// ([`resume_work`]): long work the user would not want to set up
    /// again (an isolation, a clone).
    fn resumable(&self) -> bool {
        false
    }
    /// Every step needs the microphone and the speaker to itself (the
    /// owner's voice print): background work that listens or speaks (a
    /// discussion watch) is suspended while it runs. A step that records
    /// ([`Expect::Take`]) asks the same of any workflow.
    fn exclusive_audio(&self) -> bool {
        false
    }
    /// A model starts it anew ([`Origin::Model`]): `Err` refuses the start
    /// (a budget per request of the user, none outside one). Clicks,
    /// utterances matched in code and hand-overs never come here: the
    /// user's own actions are not rationed.
    async fn model_start(&self) -> ApiResult<()> {
        Ok(())
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String>;
}

/// A workflow's start refused with a line made for the user (from the
/// language files): [`user_line`] marks it, so the refusal is shown as it
/// is instead of the generic line a model's text gets.
const USER_LINE: &str = "\u{1}user:";

/// `text` (the user's own line) as a start refusal, shown as it is.
pub fn user_line(text: String) -> String {
    format!("{USER_LINE}{text}")
}

/// The first sentence of a description (up to its first `. `), at most
/// 200 characters.
pub fn first_sentence(text: &str) -> String {
    let end = text.find(". ").map_or(text.len(), |i| i + 1);
    text[..end].chars().take(200).collect()
}

// ---------------------------------------------------------------- rendering

/// A language's name by its code (`fr`), said in `lang` ("Anglais"), as
/// a label (`mid: false`) or mid-sentence ("en anglais", "in English").
fn language_text(lang: cs_lang::Lang, id: &str, mid: bool) -> Option<String> {
    use cs_lang::texts::common::{language_names as n, language_names_mid as m};
    let (label, inside) = match id {
        "fr" => (n::FR, m::FR),
        "en" => (n::EN, m::EN),
        "de" => (n::DE, m::DE),
        "es" => (n::ES, m::ES),
        "it" => (n::IT, m::IT),
        "pt" => (n::PT, m::PT),
        "nl" => (n::NL, m::NL),
        "zh" => (n::ZH, m::ZH),
        "ja" => (n::JA, m::JA),
        "ko" => (n::KO, m::KO),
        "ar" => (n::AR, m::AR),
        "he" => (n::HE, m::HE),
        // Not an app language, but Kokoro has Hindi voices.
        "hi" => (n::HI, m::HI),
        _ => return None,
    };
    Some(cs_lang::text(lang, if mid { inside } else { label }, &[]))
}

/// A language's name by its code (`fr`), said in `lang` ("Anglais").
pub fn language_name(lang: cs_lang::Lang, id: &str) -> Option<String> {
    language_text(lang, id, false)
}

/// A language's name mid-sentence ("en anglais", "in English").
pub fn language_name_mid(lang: cs_lang::Lang, id: &str) -> Option<String> {
    language_text(lang, id, true)
}

/// Every name of the language `code`, folded: its code, its name in each
/// interface language (alone and mid-sentence), its own name, the slot
/// lexicon's forms. What a value or a name is compared with.
pub fn language_forms(code: &str) -> Vec<String> {
    let Some(l) = cs_lang::Lang::find(code) else {
        return Vec::new();
    };
    let mut out = vec![l.code().to_string(), cs_lang::fold(&l.native_name())];
    out.push(cs_lang::fold(&l.english_name()));
    for ui in cs_lang::Lang::all() {
        for mid in [false, true] {
            if let Some(n) = language_text(ui, l.code(), mid) {
                out.push(cs_lang::fold(&n));
            }
        }
    }
    out.extend(slots::language_forms(l.code()));
    out.retain(|f| !f.trim().is_empty());
    out.sort();
    out.dedup();
    out
}

/// The code of a language named by its code or by its name in any
/// interface language ("français", "French", "Deutsch", "de"); `None`
/// otherwise.
pub fn language_code_of(said: &str) -> Option<&'static str> {
    let s = cs_lang::fold(cs_lang::trim_heard(said));
    if s.is_empty() {
        return None;
    }
    cs_lang::Lang::all()
        .find(|l| language_forms(l.code()).contains(&s))
        .map(|l| l.code())
}

/// Whether the words of `name` hold a name of the language `code` (as a
/// whole word or words): a name that swallowed the language said with it
/// ("Test en français" for the name and `fr` for the language).
pub fn name_holds_language(name: &str, code: &str) -> bool {
    let words: Vec<String> = cs_lang::tokens(name)
        .into_iter()
        .map(|t| t.folded)
        .collect();
    // Its names only: a two-letter code is also a word of names ("de").
    language_forms(code)
        .iter()
        .filter(|f| f.as_str() != code)
        .any(|f| {
            let fw: Vec<String> = cs_lang::tokens(f).into_iter().map(|t| t.folded).collect();
            !fw.is_empty() && words.windows(fw.len()).any(|w| w == fw.as_slice())
        })
}

fn options_json(options: &[Opt]) -> Value {
    Value::Array(
        options
            .iter()
            .map(|o| {
                let mut m = Map::new();
                m.insert("id".into(), o.id.clone().into());
                m.insert("label".into(), o.label.clone().into());
                if let Some(d) = &o.description {
                    m.insert("description".into(), d.clone().into());
                }
                if let Some(i) = o.icon {
                    m.insert("icon".into(), i.into());
                }
                if let Some(r) = &o.disabled {
                    m.insert("disabled".into(), true.into());
                    m.insert("reason".into(), r.clone().into());
                }
                if let Some(g) = &o.group {
                    m.insert("group".into(), g.clone().into());
                }
                if let Some(b) = &o.badge {
                    m.insert("badge".into(), b.clone().into());
                }
                if let Some(r) = o.current {
                    m.insert("current".into(), r.scene_value());
                }
                if o.extra {
                    m.insert("extra".into(), true.into());
                }
                Value::Object(m)
            })
            .collect(),
    )
}

/// What a Paste button puts in a field: the clipboard's first non-empty
/// line, trimmed, when it is short enough for a field (a link, an address).
pub fn pasted_line(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    (line.chars().count() <= MAX_PASTED_CHARS).then(|| line.to_string())
}

/// The longest line a Paste button fills a field with.
pub const MAX_PASTED_CHARS: usize = 2000;

fn field_json(f: &Field) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), f.id.clone().into());
    m.insert("kind".into(), f.kind.into());
    m.insert("label".into(), f.label.clone().into());
    if let Some(v) = &f.value {
        m.insert("value".into(), v.clone().into());
    }
    if let Some(v) = &f.placeholder {
        m.insert("placeholder".into(), v.clone().into());
    }
    if let Some(v) = &f.help {
        m.insert("help".into(), v.clone().into());
    }
    if !f.options.is_empty() {
        m.insert("options".into(), options_json(&f.options));
    }
    if let Some(of) = &f.follows {
        m.insert("follows".into(), of.clone().into());
        let by: Map<String, Value> =
            f.by.iter()
                .map(|s| {
                    let mut o = Map::new();
                    o.insert("options".into(), json!(s.options));
                    if let Some(v) = &s.value {
                        o.insert("value".into(), v.clone().into());
                    }
                    (s.when.clone(), Value::Object(o))
                })
                .collect();
        m.insert("by".into(), Value::Object(by));
    }
    Value::Object(m)
}

/// The trusted scene of a step.
pub fn render(step: &Step, lang: cs_lang::Lang) -> Node {
    // The prompt is spoken, not shown: the title and the block's own
    // question say what is asked.
    let mut card = Node::trusted("wf", "card").prop("title", step.title.clone());
    if step.can_dismiss {
        card = card.prop("dismissible", true);
    }
    if let Some(n) = &step.notice {
        card = card.child(
            Node::trusted("wf-notice", "notice")
                .prop(
                    "tone",
                    if step.notice_done {
                        "success"
                    } else {
                        "warning"
                    },
                )
                .prop("text", n.clone()),
        );
    }
    card = card.children(step.body.iter().cloned());
    let answer = Node::trusted("answer", "");
    let answer = match &step.expects {
        Expect::Choice { options } if step.multi.is_some() => Node {
            kind: "choice".into(),
            ..answer
        }
        .prop("options", options_json(options))
        .prop("multi", true)
        .prop("value", json!(step.multi.clone().unwrap_or_default()))
        .prop("layout", "cards"),
        Expect::Choice { options } if !step.groups.is_empty() => Node {
            kind: "choice".into(),
            ..answer
        }
        .prop("options", options_json(options))
        .prop(
            "groups",
            Value::Array(
                step.groups
                    .iter()
                    .map(|g| {
                        let mut m = Map::new();
                        m.insert("id".into(), g.id.clone().into());
                        m.insert("title".into(), g.title.clone().into());
                        if let Some(i) = g.icon {
                            m.insert("icon".into(), i.into());
                        }
                        if let Some(t) = &g.meta {
                            m.insert("meta".into(), t.clone().into());
                        }
                        if g.current {
                            m.insert("current".into(), true.into());
                        }
                        for (k, v) in [
                            ("subtitle", &g.subtitle),
                            ("section", &g.section),
                            ("more", &g.more),
                        ] {
                            if let Some(v) = v {
                                m.insert(k.into(), v.clone().into());
                            }
                        }
                        if let Some(t) = g.tone {
                            m.insert("tone".into(), t.into());
                        }
                        if g.open {
                            m.insert("open".into(), true.into());
                        }
                        if g.actions {
                            m.insert("actions".into(), true.into());
                        }
                        Value::Object(m)
                    })
                    .collect(),
            ),
        )
        .prop("layout", if step.accordion { "accordion" } else { "cards" }),
        Expect::Choice { options } => Node {
            kind: "choice".into(),
            ..answer
        }
        .prop("options", options_json(options))
        .prop(
            "layout",
            if step.id == "setup-provider" {
                "list"
            } else if options.iter().any(|o| o.description.is_some()) {
                "cards"
            } else {
                "chips"
            },
        ),
        Expect::Text { label, value } => Node {
            kind: "form".into(),
            ..answer
        }
        .prop("fields", {
            let mut f = json!({"id": "text", "kind": "text", "label": label, "value": value});
            if step.paste.contains(&"text") {
                f["pasteLabel"] = tr!(lang, workflow::PASTE).into();
            }
            json!([f])
        })
        .prop("submitLabel", tr!(lang, workflow::CONTINUE)),
        Expect::Form { fields, submit } => Node {
            kind: "form".into(),
            ..answer
        }
        .prop(
            "fields",
            Value::Array(
                fields
                    .iter()
                    .map(|f| {
                        let mut j = field_json(f);
                        if step.paste.contains(&f.id.as_str()) {
                            j["pasteLabel"] = tr!(lang, workflow::PASTE).into();
                        }
                        j
                    })
                    .collect(),
            ),
        )
        .prop("submitLabel", submit.clone()),
        Expect::Take {
            max_secs,
            auto_end,
            expect_secs,
        } => {
            let n = Node {
                kind: "recorder".into(),
                ..answer
            }
            .prop("maxSecs", f64::from(*max_secs))
            .prop("state", "idle");
            let n = match auto_end {
                Some(a) => n.prop("autoStop", a.as_str()),
                None => n,
            };
            match expect_secs {
                Some(s) if auto_end.is_some() => {
                    n.prop("expectSecs", (f64::from(*s) * 10.0).round() / 10.0)
                }
                _ => n,
            }
        }
        Expect::Range {
            source_id,
            duration_secs,
            start,
            end,
            min_secs,
            max_secs,
            ..
        } => Node {
            kind: "range".into(),
            ..answer
        }
        .prop("durationSecs", *duration_secs)
        .prop("start", *start)
        .prop("end", *end)
        .prop("minSecs", *min_secs)
        .prop("maxSecs", *max_secs)
        .prop("source", source_id.clone()),
        Expect::Confirm {
            title,
            check,
            confirm,
            cancel,
            alt,
            ..
        } => {
            let n = Node {
                kind: "confirm".into(),
                ..answer
            }
            .prop("title", title.clone())
            .prop("confirmLabel", confirm.clone())
            .prop("cancelLabel", cancel.clone())
            .prop("check", json!({ "label": check }));
            match alt {
                Some(a) => n.prop("altLabel", a.clone()),
                None => n,
            }
        }
        Expect::Progress { label } => {
            let mut n = Node {
                kind: "progress".into(),
                ..answer
            }
            .prop("label", label.clone());
            if let Some(f) = step.fraction {
                n = n.prop("fraction", f64::from(f.clamp(0.0, 1.0)));
            }
            if step.cancellable {
                n = n.prop("cancellable", true);
            }
            if step.backgroundable {
                n = n.prop("background", tr!(lang, voice::BACKGROUND));
            }
            if let Some(m) = &step.install {
                n = n.prop("install", m.clone());
            }
            n
        }
    };
    let answer = if step.focus > 0 && answer.kind == "form" {
        answer.prop("focus", step.focus)
    } else {
        answer
    };
    // Cards that fold: what is chosen, and the controls of the open card.
    let answer = if step.accordion {
        let answer = answer.children(step.inside.iter().cloned());
        let answer = match &step.question {
            Some(q) => answer.prop("question", q.clone()),
            None => answer,
        };
        match &step.chosen {
            Some(v) => answer.prop("value", v.clone()),
            None => answer,
        }
    } else {
        answer
    };
    card = card.child(answer);
    card = card.children(step.after.iter().cloned());
    // One row at the bottom: secondary actions left, the primary right (a
    // form's submit takes the primary's place on the page).
    if !matches!(step.expects, Expect::Progress { .. }) {
        let mut second = Node::trusted("wf-nav-2nd", "stack")
            .prop("direction", "row")
            .prop("gap", "md");
        // A step that mirrors a program shows the program and one answer:
        // going back is the stage's own arrow (and the spoken word), which
        // take the same path as this button.
        if step.can_back && !step.mirror {
            second = second.child(
                Node::trusted("back", "button")
                    .prop("label", tr!(lang, voice::BACK))
                    .prop("tone", "secondary"),
            );
        }
        // A confirm has its own Cancel.
        if step.can_cancel && !matches!(step.expects, Expect::Confirm { .. }) {
            second = second.child(
                Node::trusted("cancel", "button")
                    .prop("label", tr!(lang, voice::CANCEL))
                    .prop("tone", "secondary")
                    .prop("icon", "close"),
            );
        }
        let mut nav = Node::trusted("wf-nav", "stack")
            .prop("direction", "row")
            .prop("align", "between")
            .child(second);
        if step.can_finish {
            nav = nav.child(
                Node::trusted("wf-done", "button")
                    .prop("label", tr!(lang, voice::OK))
                    .prop("tone", "primary")
                    .prop("icon", "check"),
            );
        }
        if let Expect::Range { use_label, .. } = &step.expects {
            nav = nav.child(
                Node::trusted("use", "button")
                    .prop("label", use_label.clone())
                    .prop("tone", "primary")
                    .prop("icon", "check"),
            );
        }
        if !nav.children.iter().all(|c| c.children.is_empty()) {
            card = card.child(nav);
        }
    }
    card
}

/// The step as the model sees it: enough to speak and map an answer,
/// never the scene.
pub fn step_json(step: &Step) -> Value {
    let mut expects = Map::new();
    expects.insert("kind".into(), step.expects.kind().into());
    match &step.expects {
        Expect::Choice { options } => {
            expects.insert("options".into(), options_json(options));
        }
        Expect::Text { label, value } => {
            expects.insert("label".into(), label.clone().into());
            expects.insert("value".into(), value.clone().into());
        }
        Expect::Form { fields, .. } => {
            expects.insert(
                "fields".into(),
                Value::Array(fields.iter().map(field_json).collect()),
            );
        }
        Expect::Take {
            max_secs, auto_end, ..
        } => {
            expects.insert("max_secs".into(), f64::from(*max_secs).into());
            if auto_end.is_some() {
                expects.insert(
                    "ends_by_itself".into(),
                    mt!(workflows::run::TAKE_ENDS_BY_ITSELF).into(),
                );
            }
            expects.insert("how".into(), mt!(workflows::run::TAKE_HOW).into());
        }
        Expect::Range {
            duration_secs,
            start,
            end,
            min_secs,
            max_secs,
            ..
        } => {
            expects.insert("duration_secs".into(), (*duration_secs).into());
            expects.insert("start".into(), (*start).into());
            expects.insert("end".into(), (*end).into());
            expects.insert("min_secs".into(), (*min_secs).into());
            expects.insert("max_secs".into(), (*max_secs).into());
            expects.insert(
                "how".into(),
                "Answer {\"start\": seconds, \"end\": seconds}.".into(),
            );
        }
        Expect::Confirm { .. } => {
            expects.insert("how".into(), mt!(workflows::run::CONFIRM_HOW).into());
        }
        Expect::Progress { label } => {
            expects.insert("label".into(), label.clone().into());
        }
    }
    let mut m = Map::new();
    m.insert("id".into(), step.id.into());
    m.insert("title".into(), step.title.clone().into());
    // Said aloud by the app itself, never to be repeated by the model.
    m.insert("prompt".into(), step.say.clone().into());
    if let Some(n) = &step.notice {
        m.insert("notice".into(), n.clone().into());
    }
    m.insert("expects".into(), Value::Object(expects));
    m.insert("user_only".into(), step.user_only().into());
    m.insert("can_go_back".into(), step.can_back.into());
    // What it shows the user can press, by id: the model presses one as
    // the click would (`workflow_answer {action}`).
    actions::model_json(step, &mut m);
    if let Some(r) = &step.result {
        m.insert("result".into(), r.clone());
    }
    Value::Object(m)
}

fn working_scene(step: &Step, lang: cs_lang::Lang) -> Node {
    render(
        &Step {
            body: Vec::new(),
            notice: None,
            expects: Expect::Progress {
                label: tr!(lang, workflow::ONE_MOMENT),
            },
            ..step.clone()
        },
        lang,
    )
}

// ---------------------------------------------------------------- engine

/// A move in the session's history ([`Workflows::navigate`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    Back,
    Forward,
    /// Back to the last place of this workflow ("reviens à la sélection").
    BackTo(&'static str),
}

/// Where an answer came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// A workflow tool: the model relays the user's words. The prompt to
    /// say comes back as `say_now`, which the turn says itself (cs-agent),
    /// so the model has nothing to add.
    Model,
    /// A click on the stage: the engine speaks the next step (later, when
    /// the turn slot is busy, if the step is still the same).
    Click,
    /// An utterance matched in code: the caller speaks the next step.
    Voice,
}

/// The outcome of a start or an answer, for the model and the speaker.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// `{workflow_id, workflow, step, values}`, `{workflow_id, done,
    /// result}`, `{workflow_id, invalid, step}` or `{cancelled}`.
    pub view: Value,
    /// What to say now (the next step's prompt, or the end).
    pub say: Option<String>,
}

struct Running {
    id: String,
    name: &'static str,
    wf: Box<dyn Workflow>,
    step: Step,
    last: Instant,
    stop: CancellationToken,
    /// The step and prompt last shown: a new one moves the epoch.
    shown: (String, String),
    /// The clone task it was started in ([`CloneTask`]).
    task: Option<u64>,
    /// Where the user goes back to when it ends or is cancelled (the place
    /// a hand-over came from: the chosen files), with its arguments.
    back: Option<(String, Map<String, Value>)>,
    /// The arguments it was started with: with the values gathered since,
    /// what shows it again ([`Workflows::place_of`]).
    args: Map<String, Value>,
    /// Its action in the history list.
    action: Option<u64>,
    /// Its parameters ([`params`]).
    params: &'static [params::Param],
    /// [`WorkflowDef::exclusive_audio`].
    exclusive: bool,
    /// The ids of the steps the user saw in this run, oldest first, a step
    /// shown again cutting what came after it (progress steps left out):
    /// back stays inside the workflow only when a step was seen before the
    /// one shown ([`Workflows::back_inside`]).
    trail: Vec<&'static str>,
    /// The task that shows the step again when what it mirrors changes
    /// ([`Workflow::watch`]); dropped, it ends.
    live: Option<tokio_util::sync::DropGuard>,
}

/// What [`WorkflowHost::open_discussion`] did.
pub use crate::page_steps::{Blocked, Opened as Discussion};

pub use crate::page_notes::{NotesOutcome, NotesPhase};

/// How the host searches the discussion open for voice notes
/// ([`WorkflowHost::collect_page_audio`], `crate::page_notes::collect`).
#[derive(Clone)]
pub struct NotesSearch {
    /// Notes saved at most.
    pub max: usize,
    /// Goes on scrolling up from where an earlier search stopped.
    pub further_up: bool,
    /// When the discussion was opened (the log).
    pub opened: Option<Instant>,
    pub stop: CancellationToken,
    pub progress: Arc<dyn Fn(NotesPhase) + Send + Sync>,
}

impl NotesSearch {
    /// A search with no progress line and no way to stop it.
    pub fn quiet(max: usize) -> Self {
        Self {
            max,
            further_up: false,
            opened: None,
            stop: CancellationToken::new(),
            progress: Arc::new(|_| {}),
        }
    }
}

/// What a search of the page gave: the files saved (newest first) and how
/// it ended.
#[derive(Debug, Clone, PartialEq)]
pub struct NotesFound {
    pub paths: Vec<PathBuf>,
    pub outcome: NotesOutcome,
}

/// A workflow's step and the page ([`WorkflowHost::page_use`]): `Some((the
/// clone task it belongs to, whether the step acts on the page))`, `None`
/// once none runs.
pub type PageUse = Option<(Option<u64>, bool)>;

/// Whether the page shown can be acted on ([`WorkflowHost::page_readiness`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageReadiness {
    /// Loading, or still changing: wait.
    Loading,
    /// The user signs in on it (a QR code, a password): wait for them.
    SignIn,
    /// A dialog that asks the user covers it.
    Blocked(Blocked),
    /// Loaded, settled, with content: the host may act.
    Ready,
}

/// The engine: the definitions and the one running workflow.
pub struct Workflows {
    stage: Arc<Stage>,
    host: Arc<dyn WorkflowHost>,
    defs: Vec<Arc<dyn WorkflowDef>>,
    run: Mutex<Option<Running>>,
    next: AtomicU64,
    idle: Duration,
    me: Weak<Self>,
    /// The session's places and actions ([`history`]).
    history: std::sync::Mutex<history::History>,
    /// The action of the place a navigation shows again (taken by the
    /// start it leads to).
    resumed_action: std::sync::Mutex<Option<u64>>,
    /// Moves whenever the step asked (or its prompt) changes, or a
    /// workflow ends: a deferred prompt is said only if it has not moved.
    epoch: AtomicU64,
    /// A prompt that could not be said (the turn slot was busy), with the
    /// epoch it belongs to. Said when the slot frees, dropped if stale.
    deferred: std::sync::Mutex<Option<(u64, String)>>,
    /// Lines of the app that follow no step and could not be said (the
    /// turn slot was busy): a spoken command's result once its turn ended
    /// ([`Self::say_line`]). Said after the deferred prompt, oldest first.
    lines: std::sync::Mutex<std::collections::VecDeque<String>>,
    /// A step's prompt is being generated or said by the host now.
    saying: std::sync::atomic::AtomicBool,
    /// The stop of the cancellable progress step running now: reachable
    /// without the lock its work holds.
    progress_stop: std::sync::Mutex<Option<CancellationToken>>,
    /// The step at work's [`Ctx::detach`], while it is backgroundable.
    progress_detach: std::sync::Mutex<Option<CancellationToken>>,
    /// The run (its id) whose step shown now needs the audio to itself
    /// ([`Self::exclusive_audio`]); readable without the run's lock, which
    /// a step at work holds.
    exclusive: std::sync::Mutex<Option<String>>,
    /// The workflow that ended last, how, and when: what `workflow_status`
    /// says once nothing runs (a send the page cannot show as text, a
    /// voice message, was still sent).
    last_ended: std::sync::Mutex<Option<(&'static str, history::Outcome, Instant)>>,
    /// The stop tokens of work sent to the background ("cancel
    /// everything" stops it too).
    background: std::sync::Mutex<Vec<CancellationToken>>,
    /// The progress step running now, cancellable or not: readable without
    /// the lock its work holds.
    at_work: std::sync::Mutex<Option<AtWork>>,
    /// The epoch whose prompt was said (or handed to the turn that says
    /// it): never said again for that step state, by any path.
    said: std::sync::Mutex<Option<(u64, String)>>,
    /// The prompt handed to a turn or to the caller of a spoken order, who
    /// says it: the engine's own attempt for the same step state, refused
    /// by a busy slot meanwhile, must not put it back for later.
    handed: std::sync::Mutex<Option<(u64, String)>>,
    /// The step state (epoch) whose "not understood" hint was said: once
    /// per state ([`Self::hint_once`]).
    hinted: std::sync::Mutex<Option<u64>>,
    /// Within an in-app turn ([`Workflows::begin_turn`]): the model's
    /// answers that moved the workflow. One per request: the next step was
    /// never asked to the user, so a second answer would be made up.
    turn_moves: std::sync::Mutex<Option<u32>>,
    /// What the user said in the last requests (normalised), once the
    /// in-app assistant reports them ([`Workflows::begin_turn_heard`]): a
    /// name or a model the model gives must come from them.
    heard: std::sync::Mutex<Option<std::collections::VecDeque<String>>>,
    /// A clone request read in code, waiting for `clone_voice` to start
    /// ([`intent`]).
    intent: std::sync::Mutex<Option<intent::Pending>>,
    /// The clone task in progress ([`CloneTask`]).
    task: std::sync::Mutex<Option<CloneTask>>,
    next_task: AtomicU64,
    /// The utterance [`Workflows::record_request`] recorded for a request
    /// the interpreter read: the brain's turn for the same utterance (a
    /// fallback) does not record it a second time.
    recorded: std::sync::Mutex<Option<String>>,
}

/// A clone task: from the user's request to clone ("I want to clone a voice
/// from WhatsApp") until the `clone_voice` it leads to ends (or a cancel, a
/// new clone request, [`intent::INTENT_TTL`] without a word). The values a
/// model gives the clone (name, model, language) and the discussion it opens on
/// a page must come from these utterances only, never from earlier requests: a
/// delegated CLI resumes its own session and remembers names from earlier
/// attempts.
#[derive(Debug, Clone)]
pub struct CloneTask {
    pub id: u64,
    /// The utterances since the request, the request first.
    pub said: Vec<String>,
    pub last: Instant,
    /// A `clone_voice` of this task has started (the task ends with it).
    pub started: bool,
}

/// Utterances a clone task keeps.
const TASK_KEPT: usize = 40;

/// User requests kept for [`Workflows::begin_turn_heard`].
const HEARD_KEPT: usize = 30;

/// `value` of `key` (a voice's name, a model id) was said by the user in
/// one of `heard`: every word of a name, the first word of a model id
/// (digits off: "zonos3-mini" is said "ZONOS"), accents and case aside.
pub fn said_by_user(lang: cs_lang::Lang, heard: &[String], key: &str, value: &str) -> bool {
    let v = voice::normalise(value);
    if v.is_empty() {
        return true;
    }
    let joined = heard.join(" ");
    match key {
        // The same loose match as the model step's spoken answers.
        "model" => {
            let (id, name) = match cs_engine::ModelId::named(value) {
                Some(m) => (m.as_str(), m.display_name().to_string()),
                None => (value, value.to_string()),
            };
            heard
                .iter()
                .any(|h| intent::heard_model_cost(lang, h, id, &name).is_some())
        }
        // "en anglais", "in English", or the language's name alone.
        "language" => {
            let id = slots::language_id(value);
            id.is_some()
                && heard.iter().any(|h| {
                    intent::read_language(lang, h) == id
                        || h.split(' ').any(|w| slots::language_id(w) == id)
                })
        }
        _ => v.split(' ').all(|w| voice::has_phrase(&joined, w)),
    }
}

/// The host of the messaging site `v` names: a descriptor's id (the
/// interpreter's value), one of its hosts, or its name as said.
pub fn site_host(lang: cs_lang::Lang, v: &str) -> Option<String> {
    let v = cs_lang::trim_heard(v);
    crate::messaging_sites::all()
        .into_iter()
        .find(|s| s.id.eq_ignore_ascii_case(v))
        .map(|s| s.host().to_string())
        .or_else(|| crate::messaging_sites::host_of(lang, v))
}

/// Every word of `text` (a name as the model gives it) is one of the
/// words said, within one letter for words of four letters or more
/// (speech to text's spellings), accents and case aside.
pub fn said_loosely(said: &[String], text: &str) -> bool {
    let words: Vec<String> = said
        .iter()
        .flat_map(|x| {
            voice::normalise(x)
                .split(' ')
                .map(String::from)
                .collect::<Vec<_>>()
        })
        .collect();
    let t = voice::normalise(text);
    let asked: Vec<&str> = t.split(' ').filter(|w| !w.is_empty()).collect();
    !asked.is_empty()
        && asked.iter().all(|a| {
            words
                .iter()
                .any(|w| w == a || (a.chars().count() >= 4 && browser::edit_distance(w, a) <= 1))
        })
}

/// A progress step at work: what a caller that does not wait for it needs.
#[derive(Debug, Clone)]
struct AtWork {
    workflow: &'static str,
    step: &'static str,
    /// The step's own line, said of work that goes on: only for a step
    /// showing an install ([`Step::install`]), which makes no sound. Other
    /// work may play a clip (a sample being auditioned) that a line said
    /// over it would cut.
    say: Option<String>,
    /// The workflow's view as the work started ([`Workflows::status`]
    /// while the engine's lock is held by the work).
    view: Value,
}

tokio::task_local! {
    /// Set while the task of one spoken call runs a progress step it
    /// reached itself: its caller tells its own work from another call's,
    /// behind which it only waits for the engine's lock.
    static OWN_WORK: Arc<std::sync::atomic::AtomicBool>;
}

async fn joined<T>(h: tokio::task::JoinHandle<T>, failed: T) -> T {
    match h.await {
        Ok(v) => v,
        Err(e) => {
            log::warn!("workflow: a task failed: {e}");
            failed
        }
    }
}

impl Workflows {
    pub(crate) async fn close_directory(&self, dir: Option<&Path>) -> ApiResult<String> {
        self.host.close_directory(dir).await
    }

    pub(crate) async fn open_directory(&self, dir: &Path) -> ApiResult<()> {
        if !dir.is_absolute() {
            return Err(ApiError::invalid(mt!(
                workflows::run::ABSOLUTE_DIR_REQUIRED
            )));
        }
        self.host.open_directory(dir).await
    }

    /// The engine with the built-in workflows (`clone_voice`).
    pub fn new(stage: Arc<Stage>, host: Arc<dyn WorkflowHost>) -> Arc<Self> {
        Self::with(
            stage,
            host,
            vec![
                Arc::new(clone_voice::Def),
                Arc::new(isolate_voices::Def),
                Arc::new(browse_directory::Def),
                Arc::new(audio_workbench::Def),
                Arc::new(open_files::Def),
            ],
            IDLE_TIMEOUT,
        )
    }

    pub fn with(
        stage: Arc<Stage>,
        host: Arc<dyn WorkflowHost>,
        defs: Vec<Arc<dyn WorkflowDef>>,
        idle: Duration,
    ) -> Arc<Self> {
        stage.set_reference_host(host.clone());
        // The history list is the engine's own: always there.
        let mut defs = defs;
        if !defs.iter().any(|d| d.name() == history_list::NAME) {
            defs.push(Arc::new(history_list::Def));
        }
        if !defs.iter().any(|d| d.name() == which_kind::NAME) {
            defs.push(Arc::new(which_kind::Def));
        }
        if !defs.iter().any(|d| d.name() == resume_work::NAME) {
            defs.push(Arc::new(resume_work::Def));
        }
        Arc::new_cyclic(|me| Self {
            stage,
            host,
            defs,
            run: Mutex::new(None),
            next: AtomicU64::new(1),
            idle,
            me: me.clone(),
            epoch: AtomicU64::new(0),
            deferred: std::sync::Mutex::new(None),
            lines: std::sync::Mutex::new(std::collections::VecDeque::new()),
            saying: std::sync::atomic::AtomicBool::new(false),
            progress_stop: std::sync::Mutex::new(None),
            progress_detach: std::sync::Mutex::new(None),
            exclusive: std::sync::Mutex::new(None),
            last_ended: std::sync::Mutex::new(None),
            background: std::sync::Mutex::new(Vec::new()),
            at_work: std::sync::Mutex::new(None),
            said: std::sync::Mutex::new(None),
            handed: std::sync::Mutex::new(None),
            hinted: std::sync::Mutex::new(None),
            turn_moves: std::sync::Mutex::new(None),
            heard: std::sync::Mutex::new(None),
            intent: std::sync::Mutex::new(None),
            task: std::sync::Mutex::new(None),
            next_task: AtomicU64::new(1),
            recorded: std::sync::Mutex::new(None),
            history: std::sync::Mutex::new(history::History::default()),
            resumed_action: std::sync::Mutex::new(None),
        })
        .tap_nav()
        .tap_models()
    }

    /// The stage's back and forward controls reach this engine.
    fn tap_nav(self: Arc<Self>) -> Arc<Self> {
        let me = Arc::downgrade(&self);
        self.stage.on_nav(Box::new(move |forward| {
            if let Some(me) = me.upgrade() {
                tokio::spawn(async move {
                    let _ = me
                        .navigate(if forward { Nav::Forward } else { Nav::Back })
                        .await;
                });
            }
        }));
        self
    }

    /// The three model cards above the presence open the existing list
    /// workflow for their kind through the normal click path.
    fn tap_models(self: Arc<Self>) -> Arc<Self> {
        use crate::stage::ModelCardKind;
        use std::sync::atomic::{AtomicBool, Ordering};
        let me = Arc::downgrade(&self);
        let opening = Arc::new(AtomicBool::new(false));
        self.stage.on_models(Box::new(move |kind| {
            if let Some(me) = me.upgrade() {
                if opening.swap(true, Ordering::AcqRel) {
                    return;
                }
                let opening = Arc::clone(&opening);
                tokio::spawn(async move {
                    struct Reset(Arc<AtomicBool>);
                    impl Drop for Reset {
                        fn drop(&mut self) {
                            self.0.store(false, Ordering::Release);
                        }
                    }
                    let _reset = Reset(opening);
                    let (name, args) = match kind {
                        ModelCardKind::Stt => {
                            let mut a = Map::new();
                            a.insert("family".into(), "speech_to_text".into());
                            ("models_list", a)
                        }
                        ModelCardKind::Brain => ("choose_brain", Map::new()),
                        ModelCardKind::Tts => {
                            let mut a = Map::new();
                            a.insert("family".into(), "voice".into());
                            ("models_list", a)
                        }
                    };
                    if let Err(e) = me.start(name, &args, Origin::Click).await {
                        let text = e.shown(me.lang());
                        me.stage
                            .toast(crate::stage::Tone::Warning, &text, Some(5000));
                    }
                });
            }
        }));
        self
    }

    /// The assistant's language: what steps say and how answers are read.
    fn lang(&self) -> cs_lang::Lang {
        cs_lang::Lang::from_code(&self.stage.locale())
    }

    fn ctx(&self) -> Ctx<'_> {
        Ctx {
            host: &self.host,
            stage: &self.stage,
            lang: self.lang(),
            stop: CancellationToken::new(),
            detach: CancellationToken::new(),
        }
    }

    /// Sends the step at work to the background, if it can go (outside the
    /// lock it holds). True when it was sent.
    fn detach_progress(&self) -> bool {
        let t = self
            .progress_detach
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        match t {
            Some(t) => {
                log::info!("workflow: the step at work goes on in the background");
                t.cancel();
                true
            }
            None => false,
        }
    }

    /// Stops the cancellable progress step running now, if any (outside
    /// the lock it holds). True when one was stopped.
    fn stop_progress(&self) -> bool {
        let t = self
            .progress_stop
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        match t {
            Some(t) => {
                t.cancel();
                true
            }
            None => false,
        }
    }

    /// The install the step on screen shows is cancelled in the shared
    /// slot (its download stops; the workflow then shows where it goes).
    fn stop_install(&self) {
        if self.stage.shown_install().is_some() {
            let host = self.host.clone();
            tokio::spawn(async move { host.cancel_install().await });
        }
    }

    pub fn list(&self) -> Value {
        Value::Array(
            self.defs
                .iter()
                .map(|d| {
                    let mut v = json!({"name": d.name(), "description": d.description(), "args": d.args_help()});
                    if !d.params().is_empty() {
                        v["params"] = params::model_list(d.params());
                    }
                    v
                })
                .collect(),
        )
    }

    pub fn names(&self) -> Vec<&'static str> {
        self.defs.iter().map(|d| d.name()).collect()
    }

    fn view(run: &Running) -> Value {
        let mut v =
            json!({"workflow_id": run.id, "workflow": run.name, "step": step_json(&run.step)});
        let values = run.wf.slots();
        // Where it stands on its parameters: known keys, the first missing
        // one being what its step asks ([`params::status`]).
        if !run.params.is_empty() {
            v["params"] = params::status(run.params, &run.args, &values);
        }
        if !values.is_null() {
            v["values"] = values;
        }
        v
    }

    fn invalid(run: &Running, reason: &str) -> Value {
        json!({"workflow_id": run.id, "invalid": reason, "step": step_json(&run.step)})
    }

    /// The running workflow and its step, if any (waits for a step at
    /// work; [`Self::busy`] and [`Self::status_now`] never do).
    pub async fn status(&self) -> Option<Value> {
        let g = self.run.lock().await;
        g.as_ref().map(Self::view)
    }

    /// [`Self::status`] for a caller that holds the turn slot (a model's
    /// tool call): never waits for a step at work; the view is then the
    /// one taken as the work started, marked `working`.
    fn note_ended(&self, name: &'static str, how: history::Outcome) {
        *self.last_ended.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((name, how, Instant::now()));
    }

    /// The workflow that ended last: its name, how it ended (`done`: what
    /// it did is done, a message sent included) and how long ago.
    pub fn last_ended(&self) -> Option<Value> {
        let g = self.last_ended.lock().unwrap_or_else(|e| e.into_inner());
        g.map(|(name, how, at)| {
            json!({
                "workflow": name,
                "outcome": how.key(),
                "secs_ago": at.elapsed().as_secs(),
            })
        })
    }

    pub async fn status_now(&self) -> Option<Value> {
        loop {
            if let Ok(g) = self.run.try_lock() {
                return g.as_ref().map(Self::view);
            }
            if let Some(w) = self.working() {
                let mut v = w.view;
                if let Some(m) = v.as_object_mut() {
                    m.insert("working".into(), true.into());
                }
                return Some(v);
            }
            // Held by a call that is not a step's work: short.
            if let Ok(g) = tokio::time::timeout(Duration::from_millis(20), self.run.lock()).await {
                return g.as_ref().map(Self::view);
            }
        }
    }

    /// Compact stage state for [`crate::state_snapshot::AppStateSnapshot`]:
    /// running workflow and step ids, `user_only` flag, and pending approval
    /// count. Never waits on a step at work and never includes slots or labels.
    pub async fn stage_state(&self) -> crate::state_snapshot::StageState {
        let approvals_pending = self.stage.pending_approvals_count();
        loop {
            if let Ok(g) = self.run.try_lock() {
                return match g.as_ref() {
                    Some(r) => crate::state_snapshot::StageState {
                        workflow: Some(r.name.to_string()),
                        step: Some(r.step.id.to_string()),
                        user_only: r.step.user_only(),
                        approvals_pending,
                    },
                    None => crate::state_snapshot::StageState {
                        workflow: None,
                        step: None,
                        user_only: false,
                        approvals_pending,
                    },
                };
            }
            if let Some(w) = self.working() {
                return crate::state_snapshot::StageState {
                    workflow: Some(w.workflow.to_string()),
                    step: Some(w.step.to_string()),
                    user_only: false,
                    approvals_pending,
                };
            }
            if let Ok(g) = tokio::time::timeout(Duration::from_millis(20), self.run.lock()).await {
                return match g.as_ref() {
                    Some(r) => crate::state_snapshot::StageState {
                        workflow: Some(r.name.to_string()),
                        step: Some(r.step.id.to_string()),
                        user_only: r.step.user_only(),
                        approvals_pending,
                    },
                    None => crate::state_snapshot::StageState {
                        workflow: None,
                        step: None,
                        user_only: false,
                        approvals_pending,
                    },
                };
            }
        }
    }

    /// What a model's call gets while a step it did not start is at work:
    /// the step, and that nothing can be answered now (at once: its turn
    /// holds the turn slot and would wait for the work's length).
    fn at_work_refusal(w: &AtWork) -> Outcome {
        let mut view = w.view.clone();
        if let Some(m) = view.as_object_mut() {
            m.insert("working".into(), true.into());
            m.insert("invalid".into(), mt!(workflows::run::WORKING).into());
        }
        Outcome { view, say: None }
    }

    /// The answer "started" ([`Self::held_briefly`]) as a model reads it:
    /// what it means, and the step's own line as the one its turn says.
    fn at_work_note(out: &mut Outcome) {
        if out.view.get("working").and_then(Value::as_bool) != Some(true)
            || out.view.get("invalid").is_some()
        {
            return;
        }
        if let Some(m) = out.view.as_object_mut() {
            m.insert("note".into(), mt!(workflows::run::AT_WORK).into());
            if let Some(s) = out.say.as_ref().filter(|s| !s.trim().is_empty()) {
                m.insert("say_now".into(), s.clone().into());
            }
        }
    }

    /// A workflow runs or a step is at work (never waits).
    pub fn busy(&self) -> bool {
        self.run.try_lock().map_or(true, |g| g.is_some())
    }

    /// A workflow needs the microphone and the speaker to itself now (its
    /// declaration, or a step that records): background work suspends.
    pub fn exclusive_audio(&self) -> bool {
        let mut g = self.exclusive.lock().unwrap_or_else(|e| e.into_inner());
        let Some(id) = g.clone() else {
            return false;
        };
        // A free lock tells whether that run still shows a step; a held
        // one is a step at work, of that run or of a later start (which
        // set or cleared the mark when it showed its first step).
        if let Ok(run) = self.run.try_lock()
            && run.as_ref().is_none_or(|r| r.id != id)
        {
            *g = None;
            return false;
        }
        true
    }

    fn mark_exclusive(&self, run: Option<&Running>) {
        let id = run
            .filter(|r| r.exclusive || matches!(r.step.expects, Expect::Take { .. }))
            .map(|r| r.id.clone());
        *self.exclusive.lock().unwrap_or_else(|e| e.into_inner()) = id;
    }

    /// A setup answer may need clarification before a provider exists:
    /// the question of the provider step, which the caller says. Handed
    /// out, it counts as said for this step state: a prompt of the same
    /// step still waiting for the slot is then dropped, not said again.
    pub async fn setup_prompt(&self) -> Option<String> {
        let run = self.run.lock().await;
        let run = run.as_ref()?;
        if run.name != "choose_brain" || run.step.id != "setup-provider" {
            return None;
        }
        let say = run.step.say.clone();
        if !say.trim().is_empty() {
            self.mark_handed(&say);
        }
        Some(say)
    }

    pub async fn active(&self) -> bool {
        self.busy()
    }

    fn arc(&self) -> Arc<Self> {
        // `me` lives as long as `self`: an `&self` exists only through an Arc.
        self.me
            .upgrade()
            .unwrap_or_else(|| unreachable!("Workflows outlived their Arc"))
    }

    /// Starts workflow `name` and shows its first step. If it is already
    /// running, it goes on: `args` fill its values, and the running one is
    /// returned (`already_running`); it is never restarted by accident.
    /// Runs on a task of its own: a cancelled turn cannot cut it halfway.
    pub async fn start(
        &self,
        name: &str,
        args: &Map<String, Value>,
        origin: Origin,
    ) -> ApiResult<Outcome> {
        // A request that asks for something else (a send: "with the voice
        // of Alice" names a voice of the user's) is refused naming the
        // workflow that does it, before the clone guard's plainer refusal.
        if origin == Origin::Model {
            self.check_intent(name).await?;
        }
        // A clone flow starts only from a clone request (or a click): a
        // model must not turn another request into one.
        if name == "clone_voice"
            && origin == Origin::Model
            && self
                .heard
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some()
            && self.current_task().is_none()
            && self.status_now().await.is_none()
        {
            log::info!("workflow: clone_voice refused: the request is not a clone request");
            return Err(ApiError::forbidden(mt!(
                workflows::guard::NOT_A_CLONE_REQUEST
            )));
        }
        let guarded = self.guarded(name);
        let (args, dropped) = if origin == Origin::Model && !guarded.is_empty() {
            self.drop_unsaid(args, &guarded)
        } else {
            (args.clone(), Vec::new())
        };
        let (me, name) = (self.arc(), name.to_string());
        let call = async move { me.start_now(&name, &args, origin, None, None).await };
        let failed = Err(ApiError::failed(mt!(workflows::run::COULD_NOT_START)));
        let mut out = if origin == Origin::Click {
            // Nothing is held behind a click: it waits for what it leads to.
            joined(tokio::spawn(call), failed).await
        } else {
            // A turn waits here (a model's tool call, a spoken command).
            self.held_briefly(call, failed, Ok, Result::ok).await
        };
        if let Ok(o) = out.as_mut() {
            Self::dropped_note(o, &dropped);
            if origin == Origin::Model {
                Self::at_work_note(o);
            }
        }
        out
    }

    /// Starts workflow `name` for an utterance matched in code: its words
    /// are the request its parameters read ([`params::Source::Request`]).
    pub async fn start_for(
        &self,
        name: &str,
        args: &Map<String, Value>,
        origin: Origin,
        request: &str,
    ) -> ApiResult<Outcome> {
        let (me, name, args, request) = (
            self.arc(),
            name.to_string(),
            args.clone(),
            request.to_string(),
        );
        self.held_briefly(
            async move {
                me.start_now(&name, &args, origin, None, Some(request))
                    .await
            },
            Err(ApiError::failed(mt!(workflows::run::COULD_NOT_START))),
            Ok,
            Result::ok,
        )
        .await
    }

    /// The progress step at work now, if any (never waits).
    fn working(&self) -> Option<AtWork> {
        self.at_work
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Runs one spoken call (an answer, a press, a start) on a task of its
    /// own and waits for it, but never behind work it started: once a
    /// progress step this call reached is at work (an install, a page
    /// opening, an isolation: seconds to many minutes), the caller gets
    /// "started" (`working`; with the step's own line when the work is an
    /// install) and the work goes on. The caller is a turn holding the turn slot: held for the work's
    /// length, every later utterance is dropped as busy and the app's own
    /// notices cannot be said. What the work leads to is then delivered as
    /// after a click: the engine says the prompt of the step reached
    /// (deferred while the slot is busy). `wrap` and `outcome_of` map an
    /// [`Outcome`] to and from the call's own result type.
    async fn held_briefly<T: Send + 'static>(
        &self,
        call: impl std::future::Future<Output = T> + Send + 'static,
        failed: T,
        wrap: fn(Outcome) -> T,
        outcome_of: fn(T) -> Option<Outcome>,
    ) -> T {
        let own = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut h = tokio::spawn(OWN_WORK.scope(own.clone(), call));
        loop {
            tokio::select! {
                r = &mut h => {
                    return match r {
                        Ok(v) => v,
                        Err(e) => {
                            log::warn!("workflow: a task failed: {e}");
                            failed
                        }
                    };
                }
                _ = tokio::time::sleep(ANSWER_WAIT) => {
                    if !own.load(Ordering::SeqCst) {
                        continue;
                    }
                    // The call's own step (it holds the engine's lock).
                    let Some(work) = self.working() else { continue };
                    log::info!(
                        "workflow: step {:?} of {} goes on at work; its caller is not held",
                        work.step,
                        work.workflow
                    );
                    let me = self.arc();
                    tokio::spawn(async move {
                        match h.await {
                            Ok(v) => {
                                if let Some(out) = outcome_of(v) {
                                    me.deliver_late(out);
                                }
                            }
                            Err(e) => log::warn!("workflow: a task failed: {e}"),
                        }
                    });
                    return wrap(Outcome {
                        view: json!({
                            "working": true,
                            "workflow": work.workflow,
                            "step": work.step,
                        }),
                        say: work.say,
                    });
                }
            }
        }
    }

    /// A model's `workflow_start` for the user's last request: refused when
    /// that request asks for something the workflow does not do, naming the
    /// workflow that does (the reason "send an audio file" once became a
    /// clone).
    /// Whether workflow `name` serves what `said` asks, read in code
    /// ([`route::classify`]): false only for a workflow that declares
    /// intents, none of them this one. The interpreter's starts are checked
    /// so ("delete the last voice message" never opens the generated
    /// audio).
    pub fn serves_request(&self, name: &str, said: &str) -> bool {
        let Some(def) = self.defs.iter().find(|d| d.name() == name) else {
            return true;
        };
        if def.intents().is_empty() {
            return true;
        }
        route::classify(self.lang(), said).is_none_or(|asked| def.intents().contains(&asked))
    }

    async fn check_intent(&self, name: &str) -> ApiResult<()> {
        let Some(def) = self.defs.iter().find(|d| d.name() == name) else {
            return Ok(());
        };
        if def.intents().is_empty() {
            return Ok(());
        }
        if self
            .status_now()
            .await
            .is_some_and(|s| s["workflow"] == name)
        {
            return Ok(());
        }
        let last = self
            .heard
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|h| h.back().cloned());
        let Some(asked) = last.and_then(|t| route::classify(self.lang(), &t)) else {
            return Ok(());
        };
        if def.intents().contains(&asked) {
            return Ok(());
        }
        let other = self
            .defs
            .iter()
            .find(|d| d.intents().first() == Some(&asked))
            .map(|d| d.name());
        log::info!("workflow: {name} refused: the request asks to {asked:?} ({other:?} does)");
        Err(ApiError::forbidden(match other {
            Some(w) if asked == route::Intent::Send => {
                mt!(workflows::guard::WRONG_WORKFLOW_SEND, workflow = w)
            }
            Some(w) => mt!(
                workflows::guard::WRONG_WORKFLOW,
                asked = asked.asked(),
                workflow = w
            ),
            None => mt!(workflows::guard::WRONG_WORKFLOW_NONE, asked = asked.asked()),
        }))
    }

    async fn start_now(
        &self,
        name: &str,
        args: &Map<String, Value>,
        origin: Origin,
        back: Option<(String, Map<String, Value>)>,
        request_text: Option<String>,
    ) -> ApiResult<Outcome> {
        self.start_with(name, args, origin, back, request_text, false)
            .await
    }

    /// [`Self::start_now`]; `nav`: a place shown again by back or forward
    /// (or the return after a hand-over), not a new action.
    async fn start_with(
        &self,
        name: &str,
        args: &Map<String, Value>,
        origin: Origin,
        back: Option<(String, Map<String, Value>)>,
        request_text: Option<String>,
        nav: bool,
    ) -> ApiResult<Outcome> {
        let def = self
            .defs
            .iter()
            .find(|d| d.name() == name)
            .cloned()
            .ok_or_else(|| {
                ApiError::invalid(mt!(
                    workflows::run::NO_SUCH_WORKFLOW,
                    name = format!("{name:?}"),
                    names = self.names().join(", ")
                ))
            })?;
        let mut g = match tokio::time::timeout(LOCK_WAIT, self.run.lock()).await {
            Ok(g) => g,
            Err(_) => {
                // Another workflow's step at work holds the stage: a
                // request to start this one is refused now, with the reason
                // it would get from a take. Waiting for the work's end
                // would hold the caller (a turn) for its whole length. A
                // click, a navigation and a hand-over wait: nobody is held
                // behind them.
                if origin != Origin::Click
                    && !nav
                    && back.is_none()
                    && let Some(work) = self.working().filter(|w| w.workflow != def.name())
                {
                    log::info!(
                        "workflow: the start of {} refused: step {:?} of {} is at work",
                        def.name(),
                        work.step,
                        work.workflow
                    );
                    return Err(ApiError::busy(mt!(
                        workflows::run::OTHER_RUNNING,
                        name = work.workflow,
                        step = work.step
                    )));
                }
                // Seen in the log when a start waits behind a step at work.
                log::info!(
                    "workflow: the start of {} waits for the workflow at work",
                    def.name()
                );
                self.run.lock().await
            }
        };
        // The clone task this start belongs to: a `clone_voice` still on
        // screen from an earlier request (abandoned without a cancel) is
        // not this one: it ends, and this request starts afresh.
        let task_id = if def.name() == "clone_voice" {
            self.task_for_start()
        } else {
            None
        };
        if let Some(r) = g.as_ref()
            && r.name == "clone_voice"
            && def.name() == "clone_voice"
            && task_id.is_some()
            && r.task != task_id
        {
            let _ = self
                .cancel_locked(&mut g, &mt!(workflows::run::REPLACED_BY_CLONE))
                .await;
        }
        // The user's own request for another workflow (a click, an
        // utterance matched in code, or a model's start made for a request
        // of the user in this turn) leaves the one waiting on screen, as
        // back would: its place kept in the history when it is one, nothing
        // undone. Only a step at work or a take holds the stage; a model
        // never leaves a trusted step (a confirm or a consent waiting for a
        // click) nor moves twice in one request.
        let model_may_leave = origin != Origin::Model
            || (self.in_user_request()
                && self.turn_refusal().is_none()
                && g.as_ref().is_some_and(|r| !r.step.user_only()));
        if model_may_leave
            && !nav
            && let Some(r) = g.as_mut()
            && r.name != def.name()
            && !matches!(r.step.expects, Expect::Progress { .. })
            && !self.stage.recording()
        {
            let navigable = self
                .defs
                .iter()
                .any(|d| d.name() == r.name && d.navigable());
            if navigable && back.is_none() {
                let place = self.place_of(r);
                self.history().push(place);
            }
            log::info!(
                "workflow: {} left for {} (the user's request)",
                r.name,
                def.name()
            );
            r.back = None;
            let _ = self.cancel_locked(&mut g, "left-for-request").await;
        }
        if let Some(r) = g.as_mut() {
            if r.name != def.name() {
                return Err(ApiError::busy(mt!(
                    workflows::run::OTHER_RUNNING,
                    name = r.name,
                    step = r.step.id
                )));
            }
            let mut out = if args.is_empty() || r.step.id == "setup-provider" {
                Outcome {
                    view: Self::view(r),
                    say: Some(r.step.say.clone()),
                }
            } else {
                self.fill_locked(&mut g, args, origin != Origin::Model)
                    .await
            };
            out.view["already_running"] = true.into();
            drop(g);
            self.deliver(origin, &mut out);
            return Ok(out);
        }
        if origin == Origin::Model
            && let Err(e) = def.model_start().await
        {
            log::info!("workflow: {} refused for the model: {}", def.name(), e);
            return Err(e);
        }
        // Who to open on a page comes from this clone task's words only.
        let mut args = args.clone();
        if def.name() == "clone_voice" {
            // The person whose discussion to open: read in this task's words
            // first; else the value a start of the user's own request gave
            // (the interpreter's `person`, checked as said by its
            // validator); never a model's (it may carry a name from an
            // earlier request of its session).
            let given = args
                .remove("person")
                .and_then(|v| v.as_str().map(|s| cs_lang::trim_heard(s).to_string()))
                .filter(|s| !s.is_empty() && origin != Origin::Model);
            args.remove("ask_person");
            // Internal: set by `page_source_choice` only.
            args.remove("open_site");
            let task = self.current_task();
            let read = task.as_ref().and_then(|t| {
                t.said
                    .iter()
                    .filter_map(|x| intent::read_name(self.lang(), x))
                    .next_back()
            });
            match read.or(given) {
                Some(p) => {
                    // The new voice is named after the person unless the
                    // user gave another name.
                    if !args.contains_key("name") {
                        args.insert("name".into(), p.clone().into());
                    }
                    args.insert("person".into(), p.into());
                }
                None if task.is_some() => {
                    args.insert("ask_person".into(), true.into());
                }
                None => {}
            }
            // The messaging site this task's words name ("from <site>").
            if !args.contains_key("site")
                && let Some(h) = task.as_ref().and_then(|t| {
                    t.said
                        .iter()
                        .filter_map(|x| crate::messaging_sites::host_of(self.lang(), x))
                        .next_back()
                })
            {
                args.insert("site".into(), h.into());
            }
        }
        // The parameters: the arguments, the pending request's words
        // (consumed by the workflow that serves its intent), the context,
        // the defaults ([`params`]).
        if !def.params().is_empty() {
            let pending = {
                let mut g = self.intent.lock().unwrap_or_else(|e| e.into_inner());
                let serves = g
                    .as_ref()
                    .is_some_and(|p| p.fresh() && def.intents().contains(&p.intent));
                if serves { g.take() } else { None }
            };
            let mut request: Vec<String> = pending.map(|p| p.said).unwrap_or_default();
            match request_text {
                // Recorded already (the pending request holds it).
                Some(r) if request.last() == Some(&r) => {}
                Some(r) => request.push(r),
                // No pending request: this request's own words.
                None if request.is_empty() => {
                    if let Some(h) = self
                        .heard
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_ref()
                        .and_then(|h| h.back().cloned())
                    {
                        request.push(h);
                    }
                }
                None => {}
            }
            let r = params::resolve(
                def.params(),
                &args,
                &request,
                origin == Origin::Model,
                None,
                self.lang(),
                self.host.as_ref(),
                &self.stage,
            )
            .await;
            if !r.dropped.is_empty() {
                log::info!(
                    "workflow: arguments refused by the parameters: {:?}",
                    r.dropped
                );
            }
            args = r.args;
        }
        if def.name() == "clone_voice" {
            self.page_source_choice(&mut args).await;
        }
        let args = &args;
        let (tx, rx) = mpsc::unbounded_channel();
        if !self.stage.begin_workflow(tx) {
            return Err(ApiError::busy(mt!(workflows::run::STAGE_TAKEN)));
        }
        let ctx = self.ctx();
        let wf = match def.start(&ctx, args).await {
            Ok(wf) => wf,
            Err(e) => {
                if !nav && def.recorded() {
                    let mut h = self.history();
                    let n = h.begin(def.name(), def.name().to_string(), None, None);
                    h.end(n, history::Outcome::Failed);
                }
                self.stage.end_workflow(false);
                // Not started: the task goes on (a later start belongs to it).
                self.end_task(task_id, true);
                return Err(match e.strip_prefix(USER_LINE) {
                    Some(line) => ApiError::invalid(line.to_string()).for_user(),
                    None => ApiError::invalid(e),
                });
            }
        };
        let id = format!("wf{}", self.next.fetch_add(1, Ordering::Relaxed));
        let stop = CancellationToken::new();
        let step = wf.step();
        // The history: a new action leaves the place it came from behind
        // (a hand-over's source) and clears forward; a place shown again
        // is no new action.
        let resumed = self
            .resumed_action
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .filter(|_| nav);
        let action = (!nav && def.recorded()).then(|| {
            let mut h = self.history();
            match &back {
                Some((w, a)) => h.push(history::Place::new(w.clone(), a.clone())),
                None => h.new_action(),
            }
            let place = def
                .navigable()
                .then(|| history::Place::new(def.name(), args.clone()));
            h.begin(def.name(), step.title.clone(), None, place)
        });
        let mut run = Running {
            id: id.clone(),
            name: def.name(),
            step,
            wf,
            last: Instant::now(),
            stop: stop.clone(),
            shown: (String::new(), String::new()),
            task: task_id,
            back,
            args: args.clone(),
            action: action.or(resumed),
            params: def.params(),
            exclusive: def.exclusive_audio(),
            trail: Vec::new(),
            live: None,
        };
        log::info!("workflow {id} ({}) started", def.name());
        // The driver first: a cancellable first step (the work starts at
        // once) must hear its Cancel while it runs. Its other clicks wait
        // for the lock; it stops with the workflow.
        self.spawn_driver(id.clone(), rx, stop);
        let outcome = self.settle(&mut run, None).await;
        *g = outcome.1.then_some(run);
        drop(g);
        let mut out = outcome.0;
        self.deliver(origin, &mut out);
        Ok(out)
    }

    /// A request of the user begins (the in-app assistant's turn): the
    /// model may move the workflow once in it, with what the user said.
    pub fn begin_turn(&self) {
        *self.turn_moves.lock().unwrap_or_else(|e| e.into_inner()) = Some(0);
    }

    /// [`Self::begin_turn`], with the user's words of this request: from
    /// now on a `name` or `model` the model gives (workflow args or
    /// values) is kept only if the user said it in one of the recent
    /// requests; otherwise it is dropped (the step asks) and the model is
    /// told. Clicks and forms are the user's own and are never checked.
    pub fn begin_turn_heard(&self, said: &str) {
        // Already recorded for this request by the interpreter's path
        // (`record_request`), which fell back to the brain: once only.
        let recorded = self
            .recorded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if recorded.as_deref() == Some(said) {
            self.begin_turn();
            return;
        }
        self.hear(said);
    }

    /// The user's request read by the interpreter, recorded before its
    /// decision is carried out exactly as the brain's turn records one
    /// ([`Self::begin_turn_heard`]): the words its parameters read, the
    /// pending request, the clone task, the said-by-user guard. So an
    /// interpreted start is indistinguishable from a code-matched one or a
    /// brain's. A fallback to the brain for the same utterance does not
    /// record it again; [`Self::request_done`] ends that.
    pub fn record_request(&self, said: &str) {
        self.hear(said);
        *self.recorded.lock().unwrap_or_else(|e| e.into_inner()) = Some(said.to_string());
    }

    /// The interpreted request was carried out (no fallback follows).
    pub fn request_done(&self) {
        self.recorded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
    }

    fn hear(&self, said: &str) {
        self.begin_turn();
        let mut g = self.heard.lock().unwrap_or_else(|e| e.into_inner());
        let h = g.get_or_insert_with(Default::default);
        h.push_back(voice::normalise(said));
        while h.len() > HEARD_KEPT {
            h.pop_front();
        }
        drop(g);
        let mut i = self.intent.lock().unwrap_or_else(|e| e.into_inner());
        *i = intent::next(self.lang(), i.take(), said);
        drop(i);
        let lang = self.lang();
        let mut t = self.task.lock().unwrap_or_else(|e| e.into_inner());
        if voice::is_cancel(lang, said) {
            if let Some(old) = t.take() {
                drop(t);
                self.host.clone_task_changed(old.id, None);
            }
        } else if intent::is_clone_request(lang, said) {
            let id = self.next_task.fetch_add(1, Ordering::Relaxed);
            log::info!("workflow: clone task {id} begins (a new clone request)");
            let old = t.replace(CloneTask {
                id,
                said: vec![said.to_string()],
                last: Instant::now(),
                started: false,
            });
            drop(t);
            if let Some(old) = old {
                self.host.clone_task_changed(old.id, Some((id, said)));
            }
        } else if let Some(task) = t.as_mut() {
            task.said.push(said.to_string());
            task.last = Instant::now();
            if task.said.len() > TASK_KEPT {
                task.said.remove(1);
            }
        }
    }

    /// "Cancel everything" (`WindowCommand::CancelAll`): the running workflow cancelled, the clone task and
    /// the clone request forgotten (the host closes the page itself).
    pub async fn cancel_everything(&self) {
        self.stop_install();
        self.stop_progress();
        for t in self
            .background
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain(..)
        {
            t.cancel();
        }
        {
            let mut g = self.run.lock().await;
            if g.is_some() {
                let _ = self.cancel_locked(&mut g, "cancelled: everything").await;
            }
        }
        self.intent.lock().unwrap_or_else(|e| e.into_inner()).take();
        let old = self.task.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(old) = old {
            self.host.clone_task_changed(old.id, None);
        }
    }

    /// The clone task in progress, if it is still going: a word of the
    /// user within [`intent::INTENT_TTL`], and its `clone_voice` not over
    /// (each way a workflow ends ends its task).
    pub fn current_task(&self) -> Option<CloneTask> {
        let mut t = self.task.lock().unwrap_or_else(|e| e.into_inner());
        if t.as_ref()
            .is_some_and(|x| x.last.elapsed() >= intent::INTENT_TTL)
        {
            *t = None;
        }
        t.clone()
    }

    /// The task a `clone_voice` starting now belongs to (marked started).
    fn task_for_start(&self) -> Option<u64> {
        self.current_task()?;
        let mut t = self.task.lock().unwrap_or_else(|e| e.into_inner());
        let task = t.as_mut()?;
        task.started = true;
        Some(task.id)
    }

    /// The `clone_voice` of task `id` ended. A website step that hands
    /// over to the page (`source: website`) keeps the task: the clone goes
    /// on from the page.
    fn end_task(&self, id: Option<u64>, keep: bool) {
        let Some(id) = id else { return };
        let mut t = self.task.lock().unwrap_or_else(|e| e.into_inner());
        if t.as_ref().is_some_and(|x| x.id == id) {
            if keep {
                if let Some(x) = t.as_mut() {
                    x.started = false;
                    x.last = Instant::now();
                }
            } else {
                log::info!("workflow: clone task {id} ends");
                *t = None;
                drop(t);
                self.host.clone_task_changed(id, None);
            }
        }
    }

    /// What the model may open on a page now (`control_page`
    /// `open_item`/`find`): `Err` with the reason during a clone task
    /// whose words name nobody, or name someone else than `text`. Outside
    /// a clone task (or with no requests reported: an outside agent),
    /// anything.
    pub fn may_open_on_page(&self, text: &str) -> Result<(), String> {
        let Some(task) = self.current_task() else {
            return Ok(());
        };
        let lang = self.lang();
        let person = task
            .said
            .iter()
            .filter_map(|x| intent::read_name(lang, x))
            .next_back();
        match person {
            None => {
                log::info!(
                    "page: open_item refused: the clone request names nobody (the app asks)"
                );
                Err(mt!(workflows::run::OPEN_ITEM_NOBODY))
            }
            Some(_) if said_loosely(&task.said, text) => Ok(()),
            Some(p) => {
                log::info!("page: open_item refused: not the person the user named");
                Err(mt!(
                    workflows::run::OPEN_ITEM_OTHER,
                    named = format!("{p:?}"),
                    asked = format!("{text:?}")
                ))
            }
        }
    }

    /// `args` without the names and models the user never said (`None`:
    /// nothing to check: no request reported, an outside agent).
    /// The keys of workflow `name` whose words must come from the user
    /// ([`params::Param::said`]).
    fn guarded(&self, name: &str) -> Vec<&'static str> {
        self.defs
            .iter()
            .find(|d| d.name() == name)
            .map(|d| {
                d.params()
                    .iter()
                    .filter(|p| p.said)
                    .map(|p| p.key)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn drop_unsaid(
        &self,
        args: &Map<String, Value>,
        keys: &[&'static str],
    ) -> (Map<String, Value>, Vec<String>) {
        let g = self.heard.lock().unwrap_or_else(|e| e.into_inner());
        let Some(all) = g.as_ref() else {
            return (args.clone(), Vec::new());
        };
        // The words of this clone task only (from its request on); without
        // one, this request's.
        let last: Vec<String> = all.back().cloned().into_iter().collect();
        drop(g);
        let heard: Vec<String> = match self.current_task() {
            Some(t) => t.said.iter().map(|x| voice::normalise(x)).collect(),
            None => last,
        };
        let mut kept = args.clone();
        let mut dropped = Vec::new();
        for k in keys.iter().copied() {
            if let Some(v) = args.get(k).and_then(Value::as_str)
                && !said_by_user(self.lang(), &heard, k, v)
            {
                kept.remove(k);
                dropped.push(k.to_string());
                if k == "model" {
                    // Numbers only: what the user's last words were closest
                    // to, by catalogue index (the text is never logged).
                    let lang = self.lang();
                    let last = heard.last().map(String::as_str).unwrap_or("");
                    let costs: Vec<String> = cs_engine::ModelId::all()
                        .into_iter()
                        .enumerate()
                        .map(|(i, m)| {
                            let c =
                                intent::heard_model_cost(lang, last, m.as_str(), m.display_name());
                            format!("{i}:{}", c.map_or("-".into(), |c| c.to_string()))
                        })
                        .collect();
                    log::info!(
                        "workflow: model dropped: {} words heard, costs by catalogue index [{}], \
                         none fits the value given",
                        last.split_whitespace().count(),
                        costs.join(" ")
                    );
                }
            }
        }
        if !dropped.is_empty() {
            log::info!("workflow: values the user did not say dropped: {dropped:?}");
        }
        (kept, dropped)
    }

    /// Where a clone request with no source takes its voice from, decided in
    /// code: with a messaging site shown in place of the assistant view, the
    /// person this clone task names is looked for there (`from_page`: their
    /// discussion opened, even when another is open, then their notes); with
    /// nobody named and a discussion open on it, the step offering the
    /// sources offers that discussion too (`page_chat`). A source given (a
    /// mode, a link, a file referred to, a download...) is kept as it is.
    async fn page_source_choice(&self, args: &mut Map<String, Value>) {
        const SOURCES: &[&str] = &[
            "mode",
            "source",
            "url",
            "path",
            "file",
            "files",
            "selection",
            "download",
            "downloads",
            "from_page",
            "isolation",
            "edited",
            "card",
            "voice",
        ];
        args.remove("page_chat");
        let lang = self.lang();
        let str_of = |a: &Map<String, Value>, k: &str| {
            a.get(k)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
        };
        // A messaging site that a descriptor describes, named as where the
        // voice comes from: its voice notes, the site opened by the
        // workflow itself when it is not the one shown.
        let named = str_of(args, "site")
            .and_then(|s| site_host(lang, &s))
            .or_else(|| str_of(args, "source").and_then(|s| site_host(lang, &s)));
        // A site no descriptor describes: as the source the user named
        // (a website: the model opens it first; an unknown word: asked).
        if named.is_none()
            && !args.contains_key("source")
            && let Some(s) = str_of(args, "site")
        {
            args.insert("source".into(), s.into());
        }
        args.remove("site");
        let page_mode = matches!(
            str_of(args, "mode").as_deref(),
            Some("page" | "web" | "website")
        );
        let from_page = args.get("from_page").and_then(Value::as_bool) == Some(true);
        // Any other source given keeps its own way.
        const OTHER: &[&str] = &[
            "url",
            "path",
            "file",
            "files",
            "selection",
            "download",
            "downloads",
            "isolation",
            "edited",
            "card",
            "voice",
        ];
        let other = OTHER.iter().any(|k| args.contains_key(*k))
            || (args.contains_key("mode") && !page_mode);
        let shown = self.host.shown_site().await;
        let shown_id = shown
            .as_deref()
            .and_then(crate::messaging_sites::by_host)
            .map(|s| s.id);
        // `from_page` with no page shown and no site named: the only site
        // there is.
        let named = named.or_else(|| {
            (from_page && shown.is_none())
                .then(crate::messaging_sites::only_host)
                .flatten()
        });
        if let Some(host) = named
            && !other
        {
            args.remove("source");
            args.remove("mode");
            args.insert("from_page".into(), true.into());
            let id = crate::messaging_sites::by_host(&host).map(|s| s.id);
            if id.is_none() || id != shown_id {
                log::info!("clone_voice: the voice from a messaging site not shown: opened first");
                args.insert("open_site".into(), host.into());
            } else {
                log::info!("clone_voice: the voice from the messaging site shown");
            }
            if args.get("person").and_then(Value::as_str).is_none() {
                args.insert("ask_person".into(), true.into());
            }
            return;
        }
        if SOURCES.iter().any(|k| args.contains_key(*k)) {
            return;
        }
        if shown.is_none() {
            return;
        }
        if args.get("person").and_then(Value::as_str).is_some() {
            log::info!(
                "clone_voice: a person named and a messaging site shown: the voice from the page"
            );
            args.insert("from_page".into(), true.into());
            args.remove("ask_person");
        } else if self.host.open_chat().await.is_some() {
            log::info!("clone_voice: nobody named, a discussion open: offered among the sources");
            args.insert("page_chat".into(), true.into());
        }
    }

    /// The step shown asks parameter `key` (its declared `ask`, or a step
    /// named after it).
    fn asks(&self, run: &Running, key: &str) -> bool {
        run.step.id == key
            || self
                .defs
                .iter()
                .find(|d| d.name() == run.name)
                .is_some_and(|d| {
                    d.params()
                        .iter()
                        .any(|p| p.key == key && p.ask == run.step.id)
                })
    }

    /// The "not understood" hint, for the step state shown now, once: `None`
    /// when it was already said for it (nothing more is said then).
    fn hint_once(&self) -> Option<String> {
        let epoch = self.epoch.load(Ordering::SeqCst);
        let mut g = self.hinted.lock().unwrap_or_else(|e| e.into_inner());
        if *g == Some(epoch) {
            return None;
        }
        *g = Some(epoch);
        log::info!("workflow: an answer was not understood: the hint is said");
        Some(cs_lang::tr!(self.lang(), workflow::NOT_UNDERSTOOD))
    }

    fn dropped_note(out: &mut Outcome, dropped: &[String]) {
        if !dropped.is_empty() {
            out.view["dropped"] = mt!(workflows::run::NOT_SAID, keys = dropped.join(", ")).into();
        }
    }

    /// Why the model may not answer now: it already moved the workflow in
    /// this request, so the step shown was never asked to the user.
    fn turn_refusal(&self) -> Option<String> {
        let g = self.turn_moves.lock().unwrap_or_else(|e| e.into_inner());
        g.is_some_and(|n| n >= 1)
            .then(|| mt!(workflows::run::SECOND_MOVE))
    }

    /// A model's scene for the user's request: the workflow waiting on
    /// screen is left as a start of another one would leave it (its place
    /// kept for back), under the same rules; otherwise nothing changes and
    /// the scene is refused as before.
    pub async fn leave_for_model(&self) {
        if !self.in_user_request() || self.turn_refusal().is_some() || self.stage.recording() {
            return;
        }
        let mut g = self.run.lock().await;
        let Some(r) = g.as_mut() else { return };
        if r.step.user_only() || matches!(r.step.expects, Expect::Progress { .. }) {
            return;
        }
        if self
            .defs
            .iter()
            .any(|d| d.name() == r.name && d.navigable())
        {
            let place = self.place_of(r);
            self.history().push(place);
        }
        log::info!(
            "workflow: {} left for a scene of the model (the user's request)",
            r.name
        );
        r.back = None;
        let _ = self.cancel_locked(&mut g, "left-for-request").await;
        drop(g);
        self.refresh_nav().await;
    }

    /// A request of the user is being served by the in-app assistant (its
    /// words were reported, [`Self::begin_turn_heard`]): a model's start
    /// then stands for the user's own order.
    fn in_user_request(&self) -> bool {
        self.heard
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|h| !h.is_empty())
            && self
                .turn_moves
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some()
    }

    /// The model's call moved the workflow (another step, or its end).
    fn count_move(&self, before: u64) {
        if self.epoch.load(Ordering::SeqCst) != before
            && let Some(n) = self
                .turn_moves
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_mut()
        {
            *n += 1;
        }
    }

    /// Who says the prompt: the engine after a click, the model's turn
    /// (`say_now`, said once at the end of the turn: only the step still
    /// waiting is asked) after a tool, the caller after an utterance.
    /// Either way, the step state is marked said: the deferred path never
    /// says it again.
    fn deliver(&self, origin: Origin, out: &mut Outcome) {
        let sayable = out.view.get("invalid").is_none()
            && out.say.as_ref().is_some_and(|s| !s.trim().is_empty());
        match origin {
            Origin::Click => self.speak(out.say.clone()),
            Origin::Model => {
                // The same question, for the same step state, already said:
                // the user's answer was not understood. Asking it again word
                // for word loops; the hint says how to answer (once).
                let epoch = self.epoch.load(Ordering::SeqCst);
                if sayable
                    && let Some(s) = out.say.clone()
                    && self.said_already(epoch, &s)
                {
                    out.say = self.hint_once();
                    if let Some(m) = out.view.as_object_mut() {
                        match &out.say {
                            Some(h) => m.insert("say_now".into(), h.clone().into()),
                            None => m.remove("say_now"),
                        };
                    }
                    return;
                }
                if let Some(s) = out.say.as_ref().filter(|s| !s.trim().is_empty())
                    && let Some(m) = out.view.as_object_mut()
                {
                    m.insert("say_now".into(), s.clone().into());
                }
                if sayable && let Some(s) = &out.say {
                    self.mark_handed(s);
                }
            }
            Origin::Voice => {
                if sayable && let Some(s) = &out.say {
                    self.mark_handed(s);
                }
            }
        }
    }

    /// The outcome of work whose caller left ([`Self::held_briefly`]):
    /// nobody says it but the engine, as after a click. A start marked its
    /// prompt as handed to that caller: the mark is undone first, or the
    /// prompt would count as said and never be heard.
    fn deliver_late(&self, mut out: Outcome) {
        let epoch = self.epoch.load(Ordering::SeqCst);
        if let Some(s) = out.say.as_deref()
            && self.handed_out(epoch, s)
        {
            self.unmark_said(epoch, s);
            self.handed.lock().unwrap_or_else(|e| e.into_inner()).take();
        }
        self.deliver(Origin::Click, &mut out);
    }

    /// `text`, for the step state shown now, is (being) said.
    fn mark_said(&self, text: &str) {
        *self.said.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((self.epoch.load(Ordering::SeqCst), text.to_string()));
    }

    /// `text`, for the step state shown now, is said by a turn or by the
    /// caller of a spoken order.
    fn mark_handed(&self, text: &str) {
        self.mark_said(text);
        *self.handed.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((self.epoch.load(Ordering::SeqCst), text.to_string()));
    }

    fn handed_out(&self, epoch: u64, text: &str) -> bool {
        self.handed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|(e, t)| *e == epoch && t == text)
    }

    fn said_already(&self, epoch: u64, text: &str) -> bool {
        self.said
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|(e, t)| *e == epoch && t == text)
    }

    /// `text` was not said after all (the slot was busy).
    fn unmark_said(&self, epoch: u64, text: &str) {
        let mut g = self.said.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_ref().is_some_and(|(e, t)| *e == epoch && t == text) {
            *g = None;
        }
    }

    /// Shows the current step (only what changed, when it is the same
    /// step) and moves the epoch when the step asked changed.
    fn show(&self, run: &mut Running) {
        self.stage
            .show_host(render(&run.step, self.lang()), Some(run.step.title.clone()));
        self.host
            .page_use(Some((run.task, run.step.uses_page || run.wf.uses_page())));
        self.mark_exclusive(Some(run));
        let install = run
            .step
            .install
            .clone()
            .filter(|_| matches!(run.step.expects, Expect::Progress { .. }));
        self.stage.set_install_shown(install);
        if !matches!(run.step.expects, Expect::Progress { .. }) {
            let id = run.step.id;
            match run.trail.iter().position(|s| *s == id) {
                Some(i) => run.trail.truncate(i + 1),
                None => run.trail.push(id),
            }
        }
        self.nav_state(Some(run));
        let key = (run.step.id.to_string(), run.step.say.clone());
        if run.shown != key {
            run.shown = key;
            self.epoch.fetch_add(1, Ordering::SeqCst);
            // Shown anew: its recorder starts now, never before the step.
            if run.step.record_now && matches!(run.step.expects, Expect::Take { .. }) {
                log::info!("workflow: the take of step {:?} starts", run.step.id);
                self.stage.start_recorder("answer");
            }
        }
    }

    /// A step with a file browser lists its first folder before it shows.
    async fn prepare(&self, run: &mut Running) {
        let host = self.host.clone();
        let lang = self.lang();
        if let Some(b) = run.wf.browser()
            && !b.ready()
        {
            let start = host.start_dir().await;
            b.begin(&*host, lang, start).await;
        }
    }

    /// Runs progress steps until the workflow waits or ends; shows what it
    /// reached. Returns the outcome and whether it still runs.
    async fn settle(&self, run: &mut Running, done: Option<Value>) -> (Outcome, bool) {
        let mut done = done;
        loop {
            if let Some(result) = done.take() {
                log::info!("workflow {} done", run.id);
                self.note_ended(run.name, history::Outcome::Done);
                if result.get("background").and_then(Value::as_bool) != Some(true) {
                    self.forget_resume_point(run.name);
                }
                if let Some(n) = run.action {
                    self.history().end(n, history::Outcome::Done);
                }
                self.host.page_use(None);
                self.mark_exclusive(None);
                self.end_task(
                    run.task,
                    result.get("source").and_then(Value::as_str) == Some("website"),
                );
                self.host.workflow_done(run.name, &result);
                self.stage.end_workflow(true);
                self.nav_state(None);
                self.epoch.fetch_add(1, Ordering::SeqCst);
                run.stop.cancel();
                let mut result = result;
                // A hand-over (the picker's "send it", "clone it"): the next
                // workflow starts once this one has let the stage go, its
                // arguments never shown to the model.
                if let Some(next) = result.pointer("/private/start").cloned()
                    && let Some(name) = next["workflow"].as_str().map(String::from)
                {
                    let args = next["args"].as_object().cloned().unwrap_or_default();
                    let back = next["back"]["workflow"].as_str().map(|w| {
                        (
                            w.to_string(),
                            next["back"]["args"]
                                .as_object()
                                .cloned()
                                .unwrap_or_default(),
                        )
                    });
                    tokio::spawn(Self::hand_over(self.arc(), name, args, back));
                } else if result.get("send").is_none()
                    && result.get("handover").is_none()
                    && let Some(back) = run.back.take()
                {
                    // (A result that hands over itself, through the app,
                    // leads elsewhere: no way back here.)
                    // Done: back where the work came from, with what it said.
                    let note = result.get("say").and_then(Value::as_str).map(String::from);
                    tokio::spawn(Self::go_back_to(self.arc(), back, note));
                }
                if let Some(m) = result.as_object_mut() {
                    m.remove("private");
                }
                let say = result.get("say").and_then(Value::as_str).map(String::from);
                return (
                    Outcome {
                        view: json!({"workflow_id": run.id, "done": true, "result": result}),
                        say,
                    },
                    false,
                );
            }
            self.prepare(run).await;
            run.step = run.wf.step();
            self.show(run);
            // Before any work: a close during it finds the point.
            self.keep_resume_point(run);
            if !matches!(run.step.expects, Expect::Progress { .. }) {
                break;
            }
            let mut pctx = self.ctx();
            if run.step.cancellable || run.step.backgroundable {
                *self.progress_stop.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some(pctx.stop.clone());
            }
            if run.step.backgroundable {
                *self
                    .progress_detach
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = Some(pctx.detach.clone());
            }
            *self.at_work.lock().unwrap_or_else(|e| e.into_inner()) = Some(AtWork {
                workflow: run.name,
                step: run.step.id,
                say: run
                    .step
                    .install
                    .as_ref()
                    .map(|_| run.step.say.clone())
                    .filter(|s| !s.trim().is_empty()),
                view: Self::view(run),
            });
            let _ = OWN_WORK.try_with(|own| own.store(true, Ordering::SeqCst));
            let next = run.wf.progress(&pctx).await;
            let _ = OWN_WORK.try_with(|own| own.store(false, Ordering::SeqCst));
            self.at_work
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            if pctx.detach.is_cancelled() {
                // Gone on by itself: "cancel everything" still stops it.
                let mut b = self.background.lock().unwrap_or_else(|e| e.into_inner());
                b.retain(|t| !t.is_cancelled());
                b.push(pctx.stop.clone());
            }
            pctx.stop = CancellationToken::new();
            self.progress_stop
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            self.progress_detach
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            if let Next::Done(r) = next {
                done = Some(r);
            }
        }
        run.last = Instant::now();
        self.probe_durations(run);
        self.watch_live(run);
        (
            Outcome {
                view: Self::view(run),
                say: Some(run.step.say.clone()),
            },
            true,
        )
    }

    /// A resumable workflow settled on a step: where it stands is kept for
    /// the next launch (its declared values, never a `user_only` one).
    fn keep_resume_point(&self, run: &Running) {
        if !self.resumable(run.name) {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let point = resume_work::point(run.name, run.params, &run.args, &run.wf.slots(), now);
        self.host.keep_resume_point(Some(point));
    }

    /// A resumable workflow ended (done, cancelled, timed out): nothing to
    /// offer again.
    fn forget_resume_point(&self, name: &str) {
        if self.resumable(name) {
            self.host.keep_resume_point(None);
        }
    }

    fn resumable(&self, name: &str) -> bool {
        self.defs.iter().any(|d| d.name() == name && d.resumable())
    }

    /// A step that mirrors something changing by itself is shown again
    /// when it changes ([`Workflow::watch`]): one task per step shown,
    /// ended when the step is settled again or the workflow is gone. It
    /// does not count as activity: the idle timeout still ends a workflow
    /// nobody answers.
    fn watch_live(&self, run: &mut Running) {
        run.live = None;
        let Some(wait) = run.wf.watch() else {
            return;
        };
        let token = CancellationToken::new();
        run.live = Some(token.clone().drop_guard());
        tokio::spawn(Self::live(self.arc(), run.id.clone(), token, wait));
    }

    /// Boxed: it settles the workflow, which starts it.
    fn live(
        me: Arc<Self>,
        id: String,
        token: CancellationToken,
        wait: Watch,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
        Box::pin(async move {
            let mut wait = wait;
            loop {
                tokio::select! {
                    () = token.cancelled() => return,
                    () = &mut wait => {}
                }
                let mut g = me.run.lock().await;
                if token.is_cancelled() {
                    return;
                }
                let Some(run) = g.as_mut().filter(|r| r.id == id) else {
                    return;
                };
                let ctx = me.ctx();
                if run.wf.refresh(&ctx).await {
                    let step = run.wf.step();
                    if matches!(step.expects, Expect::Progress { .. }) {
                        // It moved on by itself (the program ended): as
                        // after a click, without saying the prompt of a
                        // step it comes back to.
                        let before = run.shown.clone();
                        let (mut out, alive) = me.settle(run, None).await;
                        if !alive {
                            *g = None;
                        } else if g.as_ref().is_some_and(|r| r.shown == before) {
                            out.say = None;
                        }
                        drop(g);
                        me.deliver(Origin::Click, &mut out);
                        return;
                    }
                    run.step = step;
                    me.show(run);
                }
                match run.wf.watch() {
                    Some(w) => wait = w,
                    None => {
                        run.live = None;
                        return;
                    }
                }
            }
        })
    }

    /// The durations of the audio files the browser shows, probed in the
    /// background (headers only, a few at most) and patched in.
    fn probe_durations(&self, run: &mut Running) {
        let Some(b) = run.wf.browser() else { return };
        let (listing, paths) = b.to_probe();
        if paths.is_empty() {
            return;
        }
        let (me, id) = (self.arc(), run.id.clone());
        tokio::spawn(async move {
            let mut found = Vec::new();
            for p in paths {
                if let Ok(Ok(i)) =
                    tokio::time::timeout(Duration::from_secs(2), me.host.probe_file(&p)).await
                {
                    found.push((p, i.duration_secs));
                }
            }
            let mut g = me.run.lock().await;
            let Some(run) = g.as_mut().filter(|r| r.id == id) else {
                return;
            };
            let Some(b) = run.wf.browser() else { return };
            if b.set_durations(listing, found) {
                run.step = run.wf.step();
                me.show(run);
            }
        });
    }

    /// The model relays what the user said: `values` for the workflow's
    /// values (any of them, in any order, whatever step is shown), and/or
    /// `answer` to the step shown. A missing or stale `step_id` is not an
    /// error when the answer is a value of the workflow (the user answered
    /// a step that has moved on): it is applied as that value. Anything
    /// invalid comes back as `{invalid, step}` with the step shown now.
    /// Runs on a task of its own: a cancelled turn cannot cut it halfway.
    pub async fn answer_from_model(
        &self,
        workflow_id: Option<&str>,
        step_id: Option<&str>,
        answer: Option<&Value>,
        values: Option<&Map<String, Value>>,
        action: Option<&str>,
    ) -> ApiResult<Outcome> {
        if let Some(w) = self.working() {
            log::info!("workflow: a model's answer while a step is at work: refused at once");
            return Ok(Self::at_work_refusal(&w));
        }
        let me = self.arc();
        let guarded = match self.run.lock().await.as_ref() {
            Some(r) => self.guarded(r.name),
            None => Vec::new(),
        };
        let (values, dropped) = match values {
            Some(v) if !guarded.is_empty() => {
                let (k, d) = self.drop_unsaid(v, &guarded);
                (Some(k), d)
            }
            v => (v.cloned(), Vec::new()),
        };
        if !dropped.is_empty()
            && answer.is_none()
            && action.is_none()
            && values.as_ref().is_none_or(Map::is_empty)
        {
            // Everything given was made up: nothing to apply, the step stays.
            let g = self.run.lock().await;
            if let Some(run) = g.as_ref() {
                let mut out = Outcome {
                    view: Self::view(run),
                    say: None,
                };
                Self::dropped_note(&mut out, &dropped);
                // The step asks one of them: the user's answer was not
                // understood; the hint is said (once), never the same
                // question again.
                if dropped.iter().any(|k| self.asks(run, k))
                    && let Some(h) = self.hint_once()
                    && let Some(m) = out.view.as_object_mut()
                {
                    m.insert("say_now".into(), h.into());
                }
                return Ok(out);
            }
        }
        let (w, s, a, v, p) = (
            workflow_id.map(String::from),
            step_id.map(String::from),
            answer.cloned(),
            values,
            action.map(String::from),
        );
        let call = async move {
            me.answer_now(
                w.as_deref(),
                s.as_deref(),
                a.as_ref(),
                v.as_ref(),
                p.as_deref(),
            )
            .await
        };
        let mut out = self
            .held_briefly(
                call,
                Err(ApiError::failed(mt!(workflows::run::ANSWER_FAILED))),
                Ok,
                Result::ok,
            )
            .await;
        if let Ok(o) = out.as_mut() {
            Self::dropped_note(o, &dropped);
            Self::at_work_note(o);
        }
        out
    }

    async fn answer_now(
        &self,
        workflow_id: Option<&str>,
        step_id: Option<&str>,
        answer: Option<&Value>,
        values: Option<&Map<String, Value>>,
        action: Option<&str>,
    ) -> ApiResult<Outcome> {
        let mut g = self.run.lock().await;
        let run = g
            .as_mut()
            .ok_or_else(|| ApiError::not_found(mt!(workflows::run::NONE_RUNNING_START)))?;
        if run.step.id == "setup-provider" {
            return Err(ApiError::forbidden(mt!(workflows::run::PROVIDER_BY_USER)));
        }
        // A vendor program's running sign-in: its field takes the code the
        // vendor's page gave the user, which goes to that program's stdin.
        // Only the user's own typing on the page fills it: no answer, value
        // or press of a model reaches the step.
        if run.step.id == "sign-in-live" || run.step.mirror || run.step.by_user {
            return Err(ApiError::forbidden(mt!(workflows::run::SIGN_IN_BY_USER)));
        }
        if let Some(w) = workflow_id
            && w != run.id
        {
            return Err(ApiError::invalid(mt!(
                workflows::run::OVER_RUNNING_OTHER,
                id = run.id,
                name = run.name
            )));
        }
        if let Some(why) = self.turn_refusal() {
            log::info!(
                "workflow {}: a second answer of the model in one request refused (step {:?})",
                run.id,
                run.step.id
            );
            return Ok(Outcome {
                view: Self::invalid(run, &why),
                say: None,
            });
        }
        let before = self.epoch.load(Ordering::SeqCst);
        let mut out = None;
        if let Some(id) = action {
            out = Some(self.press_for_model(&mut g, id).await);
        } else if let Some(v) = values.filter(|v| !v.is_empty()) {
            let input = g.as_ref().and_then(|r| r.wf.values_input(v));
            out = Some(match input {
                Some(i) => self.apply(&mut g, i).await,
                None => self.fill_locked(&mut g, v, false).await,
            });
        }
        if let Some(a) = answer
            && let Some(run) = g.as_mut()
        {
            if step_id.is_none_or(|s| s == run.step.id)
                && let Some(m) = run.wf.model_answer(a)
            {
                out = Some(match m {
                    ModelAnswer::Input(i) => self.apply(&mut g, i).await,
                    ModelAnswer::Values(v) => self.fill_locked(&mut g, &v, false).await,
                });
            } else if step_id.is_none_or(|s| s == run.step.id) {
                out = Some(match model_input(&run.step, a, self.lang()) {
                    Ok(i) => self.apply(&mut g, i).await,
                    Err(reason) => Outcome {
                        view: Self::invalid(run, &reason),
                        say: None,
                    },
                });
            } else if out.is_none() {
                out = Some(match run.wf.answer_as_values(step_id.unwrap_or(""), a) {
                    Some(v) => self.fill_locked(&mut g, &v, false).await,
                    None => Outcome {
                        view: Self::invalid(
                            run,
                            &mt!(
                                workflows::run::MOVED_ON,
                                step = format!("{:?}", run.step.id)
                            ),
                        ),
                        say: None,
                    },
                });
            }
        }
        let mut out =
            out.ok_or_else(|| ApiError::invalid(mt!(workflows::run::VALUES_OR_ANSWER)))?;
        drop(g);
        self.count_move(before);
        self.deliver(Origin::Model, &mut out);
        Ok(out)
    }

    /// The model presses the action `id` of the step shown (the lock is
    /// held): the same input as a click on it ([`actions::press`]); never on
    /// a `user_only` step.
    async fn press_for_model(&self, g: &mut Option<Running>, id: &str) -> Outcome {
        let Some(run) = g.as_mut() else {
            return Outcome {
                view: json!({"cancelled": true}),
                say: None,
            };
        };
        if run.step.user_only() {
            return Outcome {
                view: Self::invalid(run, &mt!(workflows::run::CONFIRM_USER_ONLY)),
                say: None,
            };
        }
        match actions::press(&run.step, id) {
            Some(actions::Press::Input(i)) => {
                log::info!(
                    "workflow {}: the model pressed {id:?} on step {:?}",
                    run.id,
                    run.step.id
                );
                let i = run.wf.model_press(i);
                self.apply(g, i).await
            }
            Some(actions::Press::Back) => self.go_back(run).await,
            Some(actions::Press::Cancel) => {
                self.cancel_locked(g, &mt!(workflows::run::CANCELLED_BY_MODEL))
                    .await
            }
            None => {
                let ids: Vec<String> = actions::visible(&run.step)
                    .into_iter()
                    .take(actions::MAX_LISTED)
                    .map(|v| v.id)
                    .collect();
                Outcome {
                    view: Self::invalid(
                        run,
                        &mt!(
                            workflows::run::NOT_AN_ACTION,
                            action = format!("{id:?}"),
                            actions = ids.join(", ")
                        ),
                    ),
                    say: None,
                }
            }
        }
    }

    /// Values for the running workflow (the lock is held): applied, then
    /// the first step still missing one is shown, asking only for that.
    /// `say_refusal`: the values are the user's (read in code from what
    /// they said or clicked), so a refusal is said to them; a model's
    /// values refused are the model's to act on, its reason never said by
    /// the app (it may be written for the model: "this workflow takes no
    /// values"), and a workflow may take none from a model at all
    /// ([`Workflow::model_fills`]).
    async fn fill_locked(
        &self,
        g: &mut Option<Running>,
        values: &Map<String, Value>,
        say_refusal: bool,
    ) -> Outcome {
        let Some(run) = g.as_mut() else {
            return Outcome {
                view: json!({"cancelled": true}),
                say: None,
            };
        };
        if !say_refusal && !run.wf.model_fills() {
            log::info!(
                "workflow {}: a model's values refused (the user's only)",
                run.id
            );
            return Outcome {
                view: Self::invalid(run, &mt!(workflows::run::PROVIDER_BY_USER)),
                say: None,
            };
        }
        run.last = Instant::now();
        let ctx = self.ctx();
        let before = run.shown.clone();
        match run.wf.fill(&ctx, values).await {
            Ok(applied) => {
                let (mut out, alive) = self.settle(run, None).await;
                if !alive {
                    *g = None;
                } else if g.as_ref().is_some_and(|r| r.shown == before) && out.say.is_some() {
                    // The same value again: the prompt was said already.
                    log::info!(
                        "workflow: prompt of step {:?} not said again (the values left the step as it was)",
                        before.0
                    );
                    out.say = None;
                }
                if let Some(m) = out.view.as_object_mut() {
                    m.insert("filled".into(), json!(applied));
                }
                out
            }
            Err(reason) => Outcome {
                view: Self::invalid(run, &reason),
                say: say_refusal.then_some(reason),
            },
        }
    }

    /// Applies `input` to the running workflow (the lock is held).
    async fn apply(&self, g: &mut Option<Running>, input: Input) -> Outcome {
        self.hush_prompt().await;
        let Some(run) = g.as_mut() else {
            return Outcome {
                view: json!({"cancelled": true}),
                say: None,
            };
        };
        // A name field: one cleaning, whoever filled it.
        let input = match input {
            Input::Text(t) if run.step.name_field => {
                Input::Text(cs_lang::trim_heard(&t).to_string())
            }
            i => i,
        };
        run.last = Instant::now();
        if let Input::Action(a) = &input
            && a == "record"
            && matches!(run.step.expects, Expect::Take { .. })
        {
            self.stage.start_recorder("answer");
            let mut view = Self::view(run);
            view["recording"] = true.into();
            return Outcome { view, say: None };
        }
        let ctx = self.ctx();
        if run.step.acts {
            self.stage.show_host(
                working_scene(&run.step, ctx.lang),
                Some(run.step.title.clone()),
            );
        }
        // The step shown before the answer: if the answer leaves it as it
        // was (a "listen" that plays a sample, a filter), its prompt is not
        // said again; it was said when the step was first shown.
        let before = run.shown.clone();
        match run.wf.answer(&ctx, input).await {
            Ok(Next::Show) => {
                let (mut out, alive) = self.settle(run, None).await;
                if !alive {
                    *g = None;
                } else if g.as_ref().is_some_and(|r| r.shown == before) && out.say.is_some() {
                    log::info!(
                        "workflow: prompt of step {:?} not said again (the answer left the step as it was)",
                        before.0
                    );
                    out.say = None;
                }
                out
            }
            Ok(Next::Done(r)) => {
                let (out, _) = self.settle(run, Some(r)).await;
                *g = None;
                out
            }
            Err(reason) => {
                // The step stays, with why.
                let mut step = run.wf.step();
                step.notice = Some(reason.clone());
                run.step = step;
                self.show(run);
                Outcome {
                    view: Self::invalid(run, &reason),
                    say: Some(reason),
                }
            }
        }
    }

    /// What the file browser did, shown (the lock is held).
    async fn browsed(&self, g: &mut Option<Running>, r: Browse, origin: Origin) -> Outcome {
        let Some(run) = g.as_mut() else {
            return Outcome {
                view: json!({"cancelled": true}),
                say: None,
            };
        };
        run.last = Instant::now();
        match r {
            Browse::Shown { say } => {
                run.step = run.wf.step();
                self.show(run);
                self.probe_durations(run);
                Outcome {
                    view: Self::view(run),
                    say: say.filter(|_| origin != Origin::Click),
                }
            }
            Browse::Picked(path) => {
                let input = run.wf.picked(path);
                self.apply(g, input).await
            }
            Browse::Confirmed(items) => {
                let input = run.wf.confirmed(items);
                self.apply(g, input).await
            }
            Browse::Native => {
                let dir = run.wf.browser().map(|b| b.dir().to_path_buf());
                let r = match dir {
                    Some(d) => self.host.open_directory(&d).await,
                    None => Ok(()),
                };
                if let Err(e) = r {
                    log::info!("workflow: the folder was not opened in the file manager");
                    return Outcome {
                        view: Self::invalid(run, &e.message),
                        say: (origin != Origin::Click).then_some(e.message),
                    };
                }
                Outcome {
                    view: Self::view(run),
                    say: None,
                }
            }
            Browse::Refused(why) => {
                log::info!("workflow: the file browser refused: {why}");
                Outcome {
                    view: Self::invalid(run, &why),
                    say: (origin != Origin::Click).then_some(why),
                }
            }
        }
    }

    pub async fn back(&self, workflow_id: &str) -> ApiResult<Outcome> {
        if let Some(w) = self.working() {
            log::info!("workflow: a model's back while a step is at work: refused at once");
            return Ok(Self::at_work_refusal(&w));
        }
        let (me, w) = (self.arc(), workflow_id.to_string());
        let call = async move {
            let mut g = me.run.lock().await;
            let run = g
                .as_mut()
                .ok_or_else(|| ApiError::not_found(mt!(workflows::run::NONE_RUNNING)))?;
            if run.id != w {
                return Err(ApiError::invalid(mt!(workflows::run::OVER)));
            }
            if let Some(why) = me.turn_refusal() {
                return Ok(Outcome {
                    view: Self::invalid(run, &why),
                    say: None,
                });
            }
            let before = me.epoch.load(Ordering::SeqCst);
            let mut out = me.go_back(run).await;
            drop(g);
            me.count_move(before);
            me.deliver(Origin::Model, &mut out);
            Ok(out)
        };
        let mut out = self
            .held_briefly(
                call,
                Err(ApiError::failed(mt!(workflows::run::BACK_FAILED))),
                Ok,
                Result::ok,
            )
            .await;
        if let Ok(o) = out.as_mut() {
            Self::at_work_note(o);
        }
        out
    }

    /// Back inside `run`: its own previous step, only when the user saw a
    /// step of this run before the one shown. A workflow that opened past
    /// its first steps (a hand-over filled them: the editor with the file
    /// open, the clone at its name) has earlier steps the user never saw;
    /// back then leaves for the place the user came from, when there is
    /// one. `false`: back leaves the workflow.
    fn back_inside(&self, run: &mut Running) -> bool {
        if run.trail.len() <= 1 && self.history().can_back() {
            return false;
        }
        run.wf.back()
    }

    async fn go_back(&self, run: &mut Running) -> Outcome {
        if !self.back_inside(run) {
            // At its first step: back leaves for the place before, if any.
            if self.history().can_back() {
                tokio::spawn({
                    let me = self.arc();
                    async move {
                        let _ = me.navigate(Nav::Back).await;
                    }
                });
                return Outcome {
                    view: json!({"workflow_id": run.id, "navigating": "back"}),
                    say: None,
                };
            }
            return Outcome {
                view: Self::invalid(run, &mt!(workflows::run::FIRST_STEP)),
                say: None,
            };
        }
        self.settle(run, None).await.0
    }

    /// Cancels the running workflow: only on an explicit request (the
    /// user's Cancel, "annule", the model's `workflow_cancel`).
    pub async fn cancel(&self, workflow_id: Option<&str>) -> ApiResult<Outcome> {
        self.stop_progress();
        self.hush_prompt().await;
        let (me, w) = (self.arc(), workflow_id.map(String::from));
        let h = tokio::spawn(async move {
            let mut g = me.run.lock().await;
            match g.as_ref() {
                None => return Err(ApiError::not_found(mt!(workflows::run::NONE_RUNNING))),
                Some(r) if w.as_deref().is_some_and(|w| w != r.id) => {
                    return Err(ApiError::invalid(mt!(workflows::run::OVER)));
                }
                _ => {}
            }
            let mut out = me.cancel_locked(&mut g, "cancelled").await;
            drop(g);
            me.deliver(Origin::Model, &mut out);
            Ok(out)
        });
        joined(h, Err(ApiError::failed(mt!(workflows::run::CANCEL_FAILED)))).await
    }

    /// A model's `workflow_cancel`. A step at work that cannot be stopped
    /// ends by itself: the model is told so at once, with the line to say,
    /// instead of its turn waiting for the work's end to cancel what
    /// follows it. Anything else is [`Self::cancel`] (work that can be
    /// stopped stops within moments).
    pub async fn cancel_from_model(&self, workflow_id: Option<&str>) -> ApiResult<Outcome> {
        if let Some(w) = self.working()
            && self
                .progress_stop
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_none()
        {
            log::info!("workflow: a model's cancel while a step that cannot stop is at work");
            let say = tr!(self.lang(), workflow::ENDS_BY_ITSELF);
            let mut view = w.view;
            if let Some(m) = view.as_object_mut() {
                m.insert("working".into(), true.into());
                m.insert("invalid".into(), mt!(workflows::run::ENDS_BY_ITSELF).into());
                m.insert("say_now".into(), say.clone().into());
            }
            return Ok(Outcome {
                view,
                say: Some(say),
            });
        }
        self.cancel(workflow_id).await
    }

    async fn cancel_locked(&self, g: &mut Option<Running>, why: &str) -> Outcome {
        let Some(mut run) = g.take() else {
            return Outcome {
                view: json!({"cancelled": true}),
                say: None,
            };
        };
        run.stop.cancel();
        self.note_ended(run.name, history::Outcome::Cancelled);
        if let Some(n) = run.action {
            self.history().end(n, history::Outcome::Cancelled);
        }
        self.host.page_use(None);
        self.mark_exclusive(None);
        self.end_task(run.task, false);
        self.forget_resume_point(run.name);
        let ctx = self.ctx();
        run.wf.cleanup(&ctx).await;
        self.stage.end_workflow(true);
        self.epoch.fetch_add(1, Ordering::SeqCst);
        log::info!("workflow {} {why}", run.id);
        // The user's own cancel: back where the work came from.
        if (why == "cancelled" || why == mt!(workflows::run::CANCELLED_BY_VOICE))
            && let Some(back) = run.back.take()
        {
            tokio::spawn(Self::go_back_to(self.arc(), back, None));
        }
        Outcome {
            view: json!({"workflow_id": run.id, "cancelled": true, "why": why}),
            say: Some(tr!(ctx.lang, workflow::CANCELLED)),
        }
    }

    /// An utterance while a workflow waits, read in code when it can be
    /// (see [`voice`], [`slots`], [`browser`]): cancel or back; the file
    /// browser's names; the workflow's values, in any order and at any
    /// step; an answer to a closed step. `None` sends it to the model with
    /// the step in its context. Runs on a task of its own.
    pub async fn spoken(&self, text: &str) -> Option<Outcome> {
        self.spoken_for(None, text).await
    }

    /// Use ordinals only for the scene that owns them, even if another flow starts.
    pub async fn spoken_for(&self, workflow: Option<&'static str>, text: &str) -> Option<Outcome> {
        if voice::is_cancel(self.lang(), text) {
            self.stop_install();
            self.stop_progress();
        } else if self.working().is_some()
            && voice::is_background(self.lang(), text)
            && self.detach_progress()
        {
            // What the workflow says as it ends is the answer, delivered
            // as after a click.
            return Some(Outcome {
                view: json!({"background": true}),
                say: None,
            });
        } else if self.working().is_some() {
            // A step at work (a page opening, an isolation, an install):
            // only a cancel reaches it; anything else goes on as a request,
            // at once.
            log::info!("workflow: a step is at work; the utterance goes on as a request");
            return None;
        }
        let (me, text) = (self.arc(), text.to_string());
        // An answer that starts work (a page to open, an isolation) goes
        // on by itself: the caller (the listener) is not held behind it;
        // that work's step shows what it waits for.
        self.held_briefly(
            async move { me.spoken_now(workflow, &text, false).await },
            None,
            Some,
            std::convert::identity,
        )
        .await
    }

    /// [`Self::spoken`] restricted to the instant core the interpreter
    /// leaves to code (see `spoken_now`'s `instant`).
    pub async fn spoken_instant(&self, text: &str) -> Option<Outcome> {
        if voice::is_cancel(self.lang(), text) {
            self.stop_install();
            self.stop_progress();
        } else if self.working().is_some() {
            return None;
        }
        let (me, text) = (self.arc(), text.to_string());
        self.held_briefly(
            async move { me.spoken_now(None, &text, true).await },
            None,
            Some,
            std::convert::identity,
        )
        .await
    }

    /// The user's press, read by the interpreter, of one action or option
    /// of the step shown: the input a click on it gives, on the same path
    /// (`actions::press`: never on a `user_only` step). `None`: no such
    /// action on the step shown now.
    pub async fn press_spoken(&self, action: &str) -> Option<Outcome> {
        let (me, action) = (self.arc(), action.to_string());
        let call = async move {
            let Ok(mut g) = tokio::time::timeout(LOCK_WAIT, me.run.lock()).await else {
                return None;
            };
            let run = g.as_mut()?;
            let before = me.epoch.load(Ordering::SeqCst);
            let mut out = match actions::press(&run.step, &action)? {
                actions::Press::Input(i) => me.apply(&mut g, i).await,
                actions::Press::Back => me.go_back(run).await,
                actions::Press::Cancel => {
                    let as_input = run.wf.cancel_as();
                    match as_input {
                        Some(i) => me.apply(&mut g, i).await,
                        None => {
                            me.cancel_locked(&mut g, &mt!(workflows::run::CANCELLED_BY_VOICE))
                                .await
                        }
                    }
                }
            };
            // A press that changes nothing is never silent.
            if out.say.is_none() && g.is_some() && me.epoch.load(Ordering::SeqCst) == before {
                log::info!("workflow: a spoken press changed nothing (no-effect)");
                out.say = me.hint_once();
            }
            Some(out)
        };
        self.held_briefly(call, None, Some, std::convert::identity)
            .await
    }

    /// The user's spoken cancel of the workflow on screen, however it was
    /// said ("cancel, close the page", "close this"): what its Cancel does
    /// (its own cancel input, else the workflow ends), at any step, work in
    /// progress stopped first. `None`: no workflow runs.
    pub async fn cancel_spoken(&self) -> Option<Outcome> {
        self.stop_install();
        self.stop_progress();
        let me = self.arc();
        let h = tokio::spawn(async move {
            let mut g = me.run.lock().await;
            let run = g.as_mut()?;
            Some(match run.wf.cancel_as() {
                Some(i) => me.apply(&mut g, i).await,
                None => {
                    me.cancel_locked(&mut g, &mt!(workflows::run::CANCELLED_BY_VOICE))
                        .await
                }
            })
        });
        joined(h, None).await
    }

    /// Values of the running workflow the user said, read by the
    /// interpreter (already checked against the declarations and the
    /// user's words): applied as the workflow's slots, all or nothing; a
    /// `user_only` value is never taken. `None`: no workflow runs, or it is
    /// at work.
    pub async fn fill_spoken(&self, values: &Map<String, Value>) -> Option<Outcome> {
        let (me, values) = (self.arc(), values.clone());
        let call = async move {
            let Ok(mut g) = tokio::time::timeout(LOCK_WAIT, me.run.lock()).await else {
                return None;
            };
            let run = g.as_ref()?;
            if run.step.user_only() {
                return None;
            }
            let mut v = values;
            for p in run.params.iter().filter(|p| p.user_only) {
                v.remove(p.key);
            }
            if v.is_empty() {
                return None;
            }
            // A step that takes one free value (a name, a dictated text):
            // the value heard goes through the step's own reader, the
            // function the same words said go through ([`Self::free_words`]).
            // Several values given are never collapsed into that one field:
            // each goes to its own key, through the workflow's slots.
            let several = v.len() > 1 || Self::step_takes(run).len() > 1;
            if (run.step.dictation || run.step.name_field) && !several {
                let asked = Self::asked_key(run);
                let words = asked
                    .and_then(|k| v.get(k))
                    .or_else(|| v.get("text"))
                    .or_else(|| match v.values().collect::<Vec<_>>().as_slice() {
                        [one] => Some(*one),
                        _ => None,
                    })
                    .and_then(Value::as_str)
                    .map(str::to_string);
                if let Some(w) = words
                    && let Some(o) = me.free_words(&mut g, &w).await
                {
                    return Some(o);
                }
            }
            let before = me.epoch.load(Ordering::SeqCst);
            let keys: Vec<String> = v.keys().cloned().collect();
            let mut out = me.fill_locked(&mut g, &v, true).await;
            log::info!(
                "workflow: values heard {keys:?} {}",
                if out.view.get("invalid").is_some() {
                    "refused by the workflow"
                } else {
                    "applied"
                }
            );
            // An answer that changes nothing is never silent.
            if out.say.is_none()
                && g.is_some()
                && me.epoch.load(Ordering::SeqCst) == before
                && out.view.get("invalid").is_none()
            {
                log::info!("workflow: spoken values changed nothing (no-effect)");
                out.say = me.hint_once();
            }
            Some(out)
        };
        self.held_briefly(call, None, Some, std::convert::identity)
            .await
    }

    /// The parameter the step shown asks (its declared `ask`), not known
    /// yet.
    fn asked_key(run: &Running) -> Option<&'static str> {
        let status = params::status(run.params, &run.args, &run.wf.slots());
        let known: Vec<&str> = status["known"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        run.params
            .iter()
            .find(|p| p.ask == run.step.id && !p.user_only && !known.contains(&p.key))
            .map(|p| p.key)
    }

    /// The conversation's words on a dictation step the interpreter judged
    /// no request (`chat`): written into the field as dictation is. `None`:
    /// no dictation step waits.
    pub async fn dictate_spoken(&self, text: &str) -> Option<Outcome> {
        let (me, text) = (self.arc(), text.to_string());
        let h = tokio::spawn(async move {
            let Ok(mut g) = tokio::time::timeout(LOCK_WAIT, me.run.lock()).await else {
                return None;
            };
            if !g.as_ref().is_some_and(|r| r.step.dictation) {
                return None;
            }
            me.free_words(&mut g, &text).await
        });
        joined(h, None).await
    }

    /// Free words for the step on screen, the one reading of a dictation
    /// field and of a name field, whoever heard them (the instant core, the
    /// interpreter's `answer`, its `chat` on a dictation step): dictated
    /// into the field, or read by the step's own spoken answer (the name
    /// of a discussion, a recipient), else, on a name field that takes
    /// text, the words as typed. `None`: not such a step, or a name field
    /// whose reader does not take them (a sentence).
    async fn free_words(&self, g: &mut Option<Running>, text: &str) -> Option<Outcome> {
        let lang = self.lang();
        let run = g.as_mut()?;
        if run.step.user_only() {
            return None;
        }
        if run.step.dictation {
            let next = dictation::apply(
                lang,
                &dictation::value_of(&run.step),
                text,
                run.step.name_field,
            );
            log::info!(
                "workflow: dictated into step {:?} ({} characters)",
                run.step.id,
                next.chars().count()
            );
            dictation::put(&mut run.step, &next);
            self.show(run);
            return Some(Outcome {
                view: json!({"dictated": true, "step": run.step.id}),
                say: None,
            });
        }
        if !run.step.name_field {
            return None;
        }
        let spoken = match run.wf.spoken_answer(&run.step, text, lang) {
            Some(s) => s,
            None => {
                let t = cs_lang::trim_heard(text);
                let short = t.split_whitespace().count() <= clone_voice::MAX_HEARD_NAME_WORDS;
                if !(matches!(run.step.expects, Expect::Text { .. }) && short && !t.is_empty()) {
                    return None;
                }
                voice::Spoken::Input(Input::Text(t.to_string()))
            }
        };
        log::info!(
            "workflow: words heard for the name field of step {:?}",
            run.step.id
        );
        Some(match spoken {
            voice::Spoken::Input(i) => self.apply(g, i).await,
            voice::Spoken::Back => {
                let run = g.as_mut()?;
                self.go_back(run).await
            }
            voice::Spoken::Cancel => match g.as_mut()?.wf.cancel_as() {
                Some(i) => self.apply(g, i).await,
                None => {
                    self.cancel_locked(g, &mt!(workflows::run::CANCELLED_BY_VOICE))
                        .await
                }
            },
        })
    }

    /// What the interpreter is given of the workflows (docs/interpreter.md,
    /// "Context"): the capabilities (the workflows the user may ask for,
    /// with their declared parameters), the step on screen (its options
    /// and actions, labels only where shareable, the parameter it asks),
    /// and the flags the engine knows (the messaging site shown, whether a
    /// discussion is open there, the picker's selection by kind). Never a
    /// discussion name, a file name or page text. Never waits for a step
    /// at work (no step then).
    pub async fn interpreter_view(&self) -> Value {
        let capabilities: Vec<Value> = self
            .defs
            .iter()
            .filter(|d| d.requested_by_user())
            .map(|d| {
                let mut v = json!({"name": d.name(), "summary": d.summary()});
                let p = params::model_list(d.params());
                if p.as_array().is_some_and(|a| !a.is_empty()) {
                    v["params"] = p;
                }
                if !d.intents().is_empty() {
                    v["intents"] = json!(d.intents().iter().map(|i| i.key()).collect::<Vec<_>>());
                }
                v
            })
            .collect();
        let step = match self.run.try_lock() {
            Ok(g) => g.as_ref().map(Self::interpreter_step),
            Err(_) => None,
        };
        let mut flags = Map::new();
        if let Some(host) = self.host.shown_site().await {
            let site = crate::messaging_sites::by_host(&host)
                .map(|s| s.id.clone())
                .unwrap_or_else(|| "other".into());
            flags.insert("page_site".into(), site.into());
            if self.host.open_chat().await.is_some() {
                flags.insert("discussion_open".into(), true.into());
            }
        }
        if let Some(sel) = self.stage.selection() {
            let mut counts: std::collections::BTreeMap<&str, u32> = Default::default();
            for i in &sel.items {
                *counts.entry(i.kind.as_str()).or_default() += 1;
            }
            if !counts.is_empty() {
                flags.insert("selection".into(), json!(counts));
            }
        }
        let mut out = json!({"capabilities": capabilities, "flags": flags});
        if let Some(s) = step {
            out["step"] = s;
        }
        out
    }

    fn interpreter_step(run: &Running) -> Value {
        let asks = Self::asked_key(run);
        let mut v = json!({
            "workflow": run.name,
            "id": run.step.id,
            "kind": run.step.expects.kind(),
        });
        if let Some(a) = asks {
            v["asks"] = a.into();
        }
        if run.step.user_only() {
            v["user_only"] = true.into();
            return v;
        }
        let takes = Self::step_takes(run);
        if !takes.is_empty() {
            v["takes"] = Value::Array(takes);
        }
        if let Expect::Choice { options } = &run.step.expects {
            let o: Vec<Value> = options
                .iter()
                .filter(|o| o.disabled.is_none())
                .map(|o| json!({"id": o.id, "label": o.label}))
                .collect();
            if !o.is_empty() {
                v["options"] = Value::Array(o);
            }
        }
        let a = Self::step_actions(&run.step);
        if !a.is_empty() {
            v["actions"] = Value::Array(a);
        }
        v
    }

    /// Every value the step shown gathers now (the parameters its workflow
    /// asks on it, never a `user_only` one nor files), each with its type
    /// and its fixed options (the parameter's, else the form's select of
    /// that key): what the interpreter needs to split one utterance that
    /// gives several ("Alice in French": the name and the language).
    fn step_takes(run: &Running) -> Vec<Value> {
        let selects: Vec<&Field> = match &run.step.expects {
            Expect::Form { fields, .. } => fields.iter().filter(|f| f.one_of_options()).collect(),
            _ => Vec::new(),
        };
        run.params
            .iter()
            .filter(|p| p.ask == run.step.id && !p.user_only)
            .filter(|p| !matches!(p.ty, params::Ty::Files | params::Ty::Attachments))
            .map(|p| {
                let mut m = json!({"key": p.key, "type": p.ty.as_str()});
                let options: Vec<String> = if p.options.is_empty() {
                    selects
                        .iter()
                        .find(|f| f.id == p.key)
                        .map(|f| f.options.iter().map(|o| o.id.clone()).collect())
                        .unwrap_or_default()
                } else {
                    p.options.iter().map(|o| o.to_string()).collect()
                };
                if !options.is_empty() {
                    m["options"] = json!(options);
                }
                m
            })
            .collect()
    }

    /// The step's visible actions as the model gets them (ids, kinds,
    /// labels only where shareable).
    fn step_actions(step: &Step) -> Vec<Value> {
        actions::visible(step)
            .into_iter()
            .take(actions::MAX_LISTED)
            .map(|x| {
                let mut m = json!({"id": x.id, "kind": x.kind});
                if let Some(l) = x.label {
                    m["label"] = l.into();
                }
                if let Some(i) = x.item {
                    m["item"] = i.into();
                }
                m
            })
            .collect()
    }

    /// The running workflow for the developer driver's snapshot (debug
    /// builds only, `stage::dev`): what [`Self::interpreter_view`] gives of
    /// the step, its actions also on a `user_only` step, plus what the
    /// user sees of it (title, prompt, notice) so a test can assert on it.
    /// `None`: no workflow runs. A step at work holding the engine answers
    /// `{"busy": true}` (never waited for).
    #[cfg(debug_assertions)]
    pub fn dev_view(&self) -> Option<Value> {
        let g = match self.run.try_lock() {
            Ok(g) => g,
            Err(_) => return Some(json!({"busy": true})),
        };
        let run = g.as_ref()?;
        let mut v = Self::interpreter_step(run);
        if v.get("actions").is_none() {
            let a = Self::step_actions(&run.step);
            if !a.is_empty() {
                v["actions"] = Value::Array(a);
            }
        }
        v["title"] = run.step.title.clone().into();
        v["say"] = run.step.say.clone().into();
        if let Some(n) = &run.step.notice {
            v["notice"] = n.clone().into();
        }
        // A confirm: what is about to be confirmed (its trusted texts, the
        // facts and notices as drawn) and the node to press, so a test can
        // check it before pressing.
        let (texts, confirm) = crate::stage::dev::trusted_texts(&render(&run.step, self.lang()));
        if let Some(c) = confirm {
            v["confirm"] = c.into();
        }
        if run.step.user_only() && !texts.is_empty() {
            v["trusted_texts"] = Value::Array(texts);
        }
        if let Some(f) = Self::dev_files(&run.step) {
            v["files"] = f;
        }
        Some(v)
    }

    /// The file browser's current listing for the developer driver only:
    /// each entry's opaque id, kind, size and, for the driver alone, its
    /// name (never sent to a model; the route is debug-only and guarded by
    /// the stage token), with the folder's navigation state. The driver
    /// presses `files` with `{action, entry}` as the page does.
    #[cfg(debug_assertions)]
    fn dev_files(step: &Step) -> Option<Value> {
        fn find(nodes: &[crate::stage::protocol::Node]) -> Option<&crate::stage::protocol::Node> {
            nodes.iter().find_map(|n| {
                if n.id == browser::NODE_ID {
                    Some(n)
                } else {
                    find(&n.children)
                }
            })
        }
        let n = find(&step.body)?;
        let p = &n.props;
        let entries: Vec<Value> = p
            .get("entries")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|e| {
                let mut m = json!({"id": e["id"], "kind": e["kind"]});
                if e["kind"] == "file" {
                    let audio = e["name"].as_str().is_some_and(browser::playable_name);
                    m["kind"] = if audio { "audio" } else { "file" }.into();
                }
                for k in ["size", "duration", "disabled", "selected"] {
                    if let Some(x) = e.get(k) {
                        m[k] = x.clone();
                    }
                }
                m["name"] = e["name"].clone();
                m
            })
            .collect();
        let mut out = json!({"node": browser::NODE_ID, "entries": entries});
        for k in [
            "folder",
            "page",
            "pages",
            "total",
            "canUp",
            "canBack",
            "canForward",
            "pick",
            "multiple",
            "places",
            "crumbs",
            "selection",
        ] {
            if let Some(x) = p.get(k) {
                out[k] = x.clone();
            }
        }
        Some(out)
    }

    /// The step on screen takes a name ([`Step::name_field`]): a request
    /// naming a person ("open the discussion with Alice") answers it with
    /// that name rather than leaving it.
    pub async fn waits_for_name(&self) -> bool {
        let Ok(g) = tokio::time::timeout(LOCK_WAIT, self.run.lock()).await else {
            return false;
        };
        g.as_ref().is_some_and(|r| r.step.name_field)
    }

    /// Whether `text` is an answer the step on screen expects, as matched in
    /// code (an option of a closed choice by its label, an alias or its
    /// position; "retour"; the recorder's "vas-y"), without applying it.
    /// The owner gate is lenient for those (cs-agent
    /// `OwnerGate::judge_explained`): the app has just asked. Not a cancel
    /// (it ends the workflow), not a value of the workflow (names are free
    /// text), never a `user_only` step.
    pub async fn expects_spoken(&self, text: &str) -> bool {
        if self.working().is_some() {
            // A step at work takes one answer only, a cancel
            // ([`Self::spoken_for`]): known at once, without waiting
            // `LOCK_WAIT` for a lock the work holds to its end.
            return voice::is_cancel(self.lang(), text);
        }
        let Ok(g) = tokio::time::timeout(LOCK_WAIT, self.run.lock()).await else {
            log::info!("workflow: a step is at work: not an expected answer");
            return false;
        };
        let Some(run) = g.as_ref() else {
            return false;
        };
        if run.step.user_only() {
            return false;
        }
        if voice::is_cancel(self.lang(), text) {
            // Cancelling is harmless and the user's way out: an answer the
            // app expects (the lenient voice rule), like Back.
            return true;
        }
        if run.step.dictation {
            // What is said only fills the field on screen (nothing is sent
            // before the trusted confirm): the lenient rule, so short
            // dictated phrases are not dropped as unsure.
            return true;
        }
        // Any visible non-consent button/control on the step pressed by its
        // label ("Oui", "Continuer", "Non, le corriger", "Changer de modèle"…).
        if voice::match_action(&run.step, text, self.lang()).is_some() {
            return true;
        }
        matches!(
            run.wf.spoken_answer(&run.step, text, self.lang()),
            Some(voice::Spoken::Input(Input::Choice(_) | Input::Action(_)) | voice::Spoken::Back)
        )
    }

    /// `instant`: only what the interpreter leaves to code (docs/
    /// interpreter.md, "The split"): cancel and back, the file browser's
    /// names, dictation, a visible action or a closed option said by its
    /// own label, an ordinal, the recorder's start. Not the workflow's own
    /// readings (its values, its spoken answers, words on a confirm): the
    /// interpreter reads those.
    async fn spoken_now(
        &self,
        workflow: Option<&str>,
        text: &str,
        instant: bool,
    ) -> Option<Outcome> {
        // A step at work (a page opening, an isolation) holds the engine:
        // the utterance is not lost behind it, it goes on as a request.
        let Ok(mut g) = tokio::time::timeout(LOCK_WAIT, self.run.lock()).await else {
            log::info!("workflow: a step is at work; the utterance goes on as a request");
            return None;
        };
        let run = g.as_mut()?;
        if workflow.is_some_and(|name| name != run.name) {
            return None;
        }
        let lang = self.lang();
        match voice::command(&run.step, text, lang) {
            Some(voice::Spoken::Cancel) => {
                if let Some(i) = run.wf.cancel_as() {
                    return Some(self.apply(&mut g, i).await);
                }
                return Some(
                    self.cancel_locked(&mut g, &mt!(workflows::run::CANCELLED_BY_VOICE))
                        .await,
                );
            }
            Some(voice::Spoken::Back) => return Some(self.go_back(run).await),
            _ => {}
        }
        if run.step.user_only() {
            if instant {
                return None;
            }
            // A confirm takes clicks only; an utterance may still press one
            // of its own buttons or change one value, never consent.
            return match run.wf.spoken_on_confirm(&run.step, text, lang)? {
                ModelAnswer::Input(i @ Input::Action(_)) => Some(self.apply(&mut g, i).await),
                ModelAnswer::Values(v) => Some(self.fill_locked(&mut g, &v, true).await),
                ModelAnswer::Input(_) => None,
            };
        }
        let host = self.host.clone();
        let browsed = match run.wf.browser() {
            Some(b) if b.ready() => match b.match_spoken(text) {
                Some(nav) => Some(b.apply_voice(&*host, nav).await),
                None => None,
            },
            _ => None,
        };
        if let Some(r) = browsed {
            return Some(self.browsed(&mut g, r, Origin::Voice).await);
        }
        // A dictation field: what is said, unless it is a visible action
        // (matched below), is written into it in code, with no model turn.
        // The step keeps the text, so a spoken Continue submits it.
        // A request to clone a voice is an order of its own, never words of
        // the message: it goes to the brain, which may leave this step for
        // it (`start_with`, a start for the user's request).
        if run.step.dictation && route::is_clone_order(lang, text) {
            log::info!(
                "workflow: a clone request is not dictated into {:?}",
                run.step.id
            );
            return None;
        }
        if run.step.dictation && voice::match_action(&run.step, text, lang).is_none() {
            return self.free_words(&mut g, text).await;
        }
        // A visible action said whole ("annulez", "continue", "écoute", "oui"):
        // pressed as a click would, before any reading as values.
        if let Some(a) = voice::match_action(&run.step, text, lang) {
            return match a {
                voice::Spoken::Cancel => match run.wf.cancel_as() {
                    Some(i) => Some(self.apply(&mut g, i).await),
                    None => Some(
                        self.cancel_locked(&mut g, &mt!(workflows::run::CANCELLED_BY_VOICE))
                            .await,
                    ),
                },
                voice::Spoken::Back => Some(self.go_back(run).await),
                voice::Spoken::Input(Input::Range(s, e)) => {
                    let (s, e) = self.stage.range_value("answer").unwrap_or((s, e));
                    Some(self.apply(&mut g, Input::Range(s, e)).await)
                }
                voice::Spoken::Input(i) => Some(self.apply(&mut g, i).await),
            };
        }
        // A name field (whose discussion, the recipient, or a single-field
        // confirmation form): a short answer is the step's own (its reader,
        // the same as for the interpreter's `answer`), unless it is clearly a
        // request (`route::classify`). Only a step asking one value (or a
        // single-field form): where several fields are shown together, the
        // interpreter splits the utterance (the slot reader is its fallback).
        let single_field_form =
            matches!(&run.step.expects, Expect::Form { fields, .. } if fields.len() == 1);
        if instant
            && run.step.name_field
            && (Self::step_takes(run).len() <= 1 || single_field_form)
            && route::classify(lang, text).is_none()
        {
            let short = cs_lang::trim_heard(text).split_whitespace().count()
                <= clone_voice::MAX_HEARD_NAME_WORDS;
            if short && let Some(o) = self.free_words(&mut g, text).await {
                return Some(o);
            }
            return None;
        }
        let run = g.as_mut()?;
        if instant {
            let generic = voice::match_spoken(&run.step, text, lang)?;
            return match generic {
                voice::Spoken::Input(i) => Some(self.apply(&mut g, i).await),
                voice::Spoken::Back => Some(self.go_back(run).await),
                voice::Spoken::Cancel => match run.wf.cancel_as() {
                    Some(i) => Some(self.apply(&mut g, i).await),
                    None => Some(
                        self.cancel_locked(&mut g, &mt!(workflows::run::CANCELLED_BY_VOICE))
                            .await,
                    ),
                },
            };
        }
        if let Some(v) = run.wf.spoken_values(text) {
            return Some(self.fill_locked(&mut g, &v, true).await);
        }
        match run.wf.spoken_answer(&run.step, text, lang)? {
            voice::Spoken::Cancel => match run.wf.cancel_as() {
                Some(i) => Some(self.apply(&mut g, i).await),
                None => Some(
                    self.cancel_locked(&mut g, &mt!(workflows::run::CANCELLED_BY_VOICE))
                        .await,
                ),
            },
            voice::Spoken::Back => Some(self.go_back(run).await),
            voice::Spoken::Input(i) => Some(self.apply(&mut g, i).await),
        }
    }

    /// The workflow's step for the model's context (English for every
    /// assistant language, like the rest of the prompt), or `None`.
    pub async fn context(&self, lang: cs_lang::Lang) -> Option<String> {
        let g = self.run.lock().await;
        let r = g.as_ref()?;
        let values = r.wf.slots();
        let files = r.step.body.iter().any(|n| n.id == browser::NODE_ID);
        let mut out = tr!(
            lang,
            workflow::CONTEXT,
            name = r.name,
            id = r.id,
            step = step_json(&r.step),
            values = values
        );
        if files {
            out.push(' ');
            out.push_str(&tr!(lang, workflow::CONTEXT_FILES));
        }
        if !actions::visible(&r.step).is_empty() {
            out.push(' ');
            out.push_str(&mt!(workflows::run::CONTEXT_ACTIONS));
        }
        Some(out)
    }

    /// Starts the workflow a finished one handed over to. Boxed: a start
    /// may end in a hand-over, which starts again.
    fn hand_over(
        me: Arc<Self>,
        name: String,
        args: Map<String, Value>,
        back: Option<(String, Map<String, Value>)>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
        Box::pin(async move {
            log::info!("workflow: hand-over to {name}");
            if let Err(e) = me
                .start_now(&name, &args, Origin::Click, back.clone(), None)
                .await
            {
                log::info!("workflow: the hand-over to {name} failed: {}", e.message);
                // The user's own action: their text, never the model's.
                let why = e.shown(me.lang());
                match back {
                    // The place it came from comes back, saying why.
                    Some(b) => Self::go_back_to(me, b, Some(why)).await,
                    None => me
                        .stage
                        .toast(crate::stage::Tone::Warning, &why, Some(8000)),
                }
            }
        })
    }

    /// Starts the place a hand-over came from again (`notice`: a line it
    /// shows: the outcome, or why the hand-over failed).
    fn go_back_to(
        me: Arc<Self>,
        back: (String, Map<String, Value>),
        notice: Option<String>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
        Box::pin(async move {
            let (name, mut args) = back;
            if let Some(n) = notice {
                args.insert("notice".into(), n.into());
            }
            log::info!("workflow: back to {name}");
            // It is shown again: no longer a place before; the one before
            // it is where it returns in turn.
            let before = {
                let mut h = me.history();
                h.take_return(&name);
                h.peek_back().map(|p| (p.workflow.clone(), p.args.clone()))
            };
            if let Err(e) = me
                .start_with(&name, &args, Origin::Click, before, None, true)
                .await
            {
                log::info!("workflow: could not go back to {name}: {}", e.message);
            }
            me.refresh_nav().await;
        })
    }

    fn history(&self) -> std::sync::MutexGuard<'_, history::History> {
        self.history.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What shows `run` again as it is: its start arguments and, for each
    /// of its parameters (never a `user_only` one), the value gathered
    /// since (its `slots`).
    fn place_of(&self, run: &Running) -> history::Place {
        let mut args = run.args.clone();
        args.remove("notice");
        args.extend(run.wf.place_args());
        let slots = run.wf.slots();
        if let Some(def) = self.defs.iter().find(|d| d.name() == run.name) {
            for p in def.params().iter().filter(|p| !p.user_only) {
                if let Some(v) = slots.get(p.key).filter(|v| v.is_string() || v.is_number())
                    && !args.contains_key(p.key)
                {
                    args.insert(p.key.into(), v.clone());
                }
            }
        }
        let mut place = history::Place::new(run.name, args);
        place.action = run.action;
        place
    }

    /// The stage's back and forward controls, as `run` and the history
    /// allow them.
    fn nav_state(&self, run: Option<&Running>) {
        let (b, f) = {
            let h = self.history();
            (h.can_back(), h.can_forward())
        };
        self.stage
            .set_nav(b || run.is_some_and(|r| r.step.can_back), f);
    }

    async fn refresh_nav(&self) {
        let g = self.run.lock().await;
        self.nav_state(g.as_ref());
    }

    /// Back, forward, or back to the last place of a workflow: the place
    /// shown again from its arguments; the one left kept for forward (a
    /// workflow holding what the user gave is suspended this way). A step
    /// at work or a take cannot be left: refused with why. Inside a
    /// workflow, the click on Back and "retour" first go to its own
    /// previous step ([`Self::go_back`]); this is what comes after.
    pub async fn navigate(&self, nav: Nav) -> Result<(), String> {
        let lang = self.lang();
        // A step at work holds the engine: it is not left behind.
        let Ok(mut g) = tokio::time::timeout(LOCK_WAIT, self.run.lock()).await else {
            let why = tr!(lang, history::BUSY);
            self.stage.toast(crate::stage::Tone::Info, &why, Some(6000));
            return Err(why);
        };
        if let Some(r) = g.as_ref()
            && (matches!(r.step.expects, Expect::Progress { .. }) || self.stage.recording())
        {
            let why = tr!(lang, history::BUSY);
            drop(g);
            self.stage.toast(crate::stage::Tone::Info, &why, Some(6000));
            return Err(why);
        }
        if nav == Nav::Back
            && let Some(r) = g.as_mut()
            && self.back_inside(r)
        {
            // Its own previous step first.
            let _ = self.settle(r, None).await;
            return Ok(());
        }
        let current = g.as_ref().map(|r| self.place_of(r));
        let target = {
            let mut h = self.history();
            match nav {
                Nav::Back => h.back(current),
                Nav::Forward => h.forward(current),
                Nav::BackTo(w) => h.back_to(w, current),
            }
        };
        let Some(target) = target else {
            let why = match nav {
                Nav::Forward => tr!(lang, history::NOTHING_AFTER),
                _ => tr!(lang, history::NOTHING_BEFORE),
            };
            self.nav_state(g.as_ref());
            drop(g);
            self.stage.toast(crate::stage::Tone::Info, &why, Some(4000));
            return Err(why);
        };
        if let Some(r) = g.as_mut() {
            // Left, not cancelled: no return, its action stays as it was.
            r.back = None;
            r.action = None;
            let _ = self.cancel_locked(&mut g, "navigated-away").await;
        }
        drop(g);
        log::info!("workflow: {nav:?} to {}", target.workflow);
        *self
            .resumed_action
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = target.action;
        let before = self
            .history()
            .peek_back()
            .map(|p| (p.workflow.clone(), p.args.clone()));
        let r = self
            .start_with(
                &target.workflow,
                &target.args,
                Origin::Click,
                before,
                None,
                true,
            )
            .await;
        self.refresh_nav().await;
        r.map(|_| ()).map_err(|e| e.message)
    }

    /// The history list ("montre l'historique"): the recent actions, the
    /// places among them shown again on a click.
    pub async fn show_history(&self, origin: Origin) -> ApiResult<Outcome> {
        let actions = self.history().actions();
        let list: Vec<Value> = actions
            .iter()
            .take(history_list::SHOWN)
            .map(|a| {
                json!({
                    "n": a.n,
                    "workflow": a.workflow,
                    "title": a.title,
                    "summary": a.summary,
                    "ago_secs": a.at.elapsed().as_secs(),
                    "outcome": a.outcome.key(),
                    "place": a.place.as_ref().map(|p| json!({"workflow": p.workflow, "args": p.args})),
                })
            })
            .collect();
        let mut args = Map::new();
        args.insert("actions".into(), Value::Array(list));
        // The place shown now is left for the list, kept in the history:
        // closing the list comes back to it.
        let lang = self.lang();
        let Ok(mut g) = tokio::time::timeout(LOCK_WAIT, self.run.lock()).await else {
            return Err(ApiError::busy(tr!(lang, history::BUSY)).for_user());
        };
        let mut back = None;
        if let Some(r) = g.as_mut() {
            if matches!(r.step.expects, Expect::Progress { .. }) || self.stage.recording() {
                return Err(ApiError::busy(tr!(lang, history::BUSY)).for_user());
            }
            if r.name != history_list::NAME {
                let place = self.place_of(r);
                self.history().push(place.clone());
                back = Some((place.workflow, place.args));
            }
            r.back = None;
            r.action = None;
            let _ = self.cancel_locked(&mut g, "left-for-history").await;
        }
        drop(g);
        let (me, a) = (self.arc(), args);
        let h = tokio::spawn(async move {
            me.start_with(history_list::NAME, &a, origin, back, None, true)
                .await
        });
        joined(
            h,
            Err(ApiError::failed(mt!(workflows::run::COULD_NOT_START))),
        )
        .await
    }

    /// The model's view of the history: counts and action keys only.
    pub fn history_context(&self) -> Value {
        let h = self.history();
        let actions = h.actions();
        json!({
            "can_back": h.can_back(),
            "can_forward": h.can_forward(),
            "actions": actions.iter().take(10).map(|a| json!({"workflow": a.workflow, "outcome": a.outcome.key()})).collect::<Vec<_>>(),
        })
    }

    /// The selection recorded in the picker, for the model's context:
    /// counts by kind, never a name. `None`: nothing selected.
    pub fn selection_context(&self) -> Option<String> {
        let s = self.stage.selection()?;
        Some(mt!(
            workflows::open_files::SELECTION_CONTEXT,
            selection = s.model_view()
        ))
    }

    /// [`WorkflowHost::say`] for a step's prompt, marked while it lasts so
    /// that an answer can silence it ([`Self::hush_prompt`]).
    async fn say_step(&self, text: &str) -> bool {
        self.saying.store(true, Ordering::SeqCst);
        let said = self.host.say(text).await;
        self.saying.store(false, Ordering::SeqCst);
        said
    }

    /// The step was answered: its prompt, if still being generated or
    /// said, goes quiet instead of asking what was just answered.
    async fn hush_prompt(&self) {
        if self.saying.load(Ordering::SeqCst) {
            log::info!("workflow: the step was answered over its prompt; it went quiet");
            self.host.hush().await;
        }
    }

    fn speak(&self, say: Option<String>) {
        let Some(text) = say.filter(|s| !s.trim().is_empty()) else {
            return;
        };
        let epoch = self.epoch.load(Ordering::SeqCst);
        if self.said_already(epoch, &text) {
            log::info!("workflow: prompt not said again (said for this step already)");
            return;
        }
        self.mark_said(&text);
        let me = self.arc();
        tokio::spawn(async move {
            if !me.after_clip(epoch).await {
                return;
            }
            if me.say_step(&text).await {
                log::info!("workflow: prompt said");
            } else if me.handed_out(epoch, &text) {
                // The slot was busy with the very turn that says it.
                log::info!("workflow: prompt left to the turn that says it");
            } else {
                log::info!("workflow: prompt deferred (the turn slot is busy)");
                // Not said yet: the deferred path (or a turn) says it.
                me.unmark_said(epoch, &text);
                *me.deferred.lock().unwrap_or_else(|e| e.into_inner()) = Some((epoch, text));
            }
        });
    }

    /// A clip the user asked for plays: the prompt waits for its end (it
    /// would cut it: one sound at a time). False, with why, when the
    /// prompt is to be dropped: the step changed meanwhile, or the clip
    /// went on past [`PROMPT_WAITS_FOR_CLIP`].
    async fn after_clip(&self, epoch: u64) -> bool {
        if self.host.clip_playing() {
            log::info!("workflow: prompt waits for the clip playing to end");
            let started = tokio::time::Instant::now();
            while self.host.clip_playing() {
                if started.elapsed() >= PROMPT_WAITS_FOR_CLIP {
                    log::info!("workflow: prompt dropped: the clip is still playing");
                    return false;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        if epoch != self.epoch.load(Ordering::SeqCst) {
            log::info!("workflow: prompt dropped: the step changed");
            return false;
        }
        true
    }

    /// A prompt or a line is waiting to be said (the slot was busy when
    /// it came).
    pub fn has_deferred(&self) -> bool {
        self.deferred
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
            || !self
                .lines
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty()
    }

    /// A line of the app that follows no step: the result of work whose
    /// turn ended before it (`crate::late`). Said now when the slot is
    /// free and no clip plays; else kept and said when the slot frees
    /// ([`Self::say_deferred`]), whatever the step shown: it does not ask
    /// anything. At most [`MAX_LINES`] wait; the oldest goes first.
    pub fn say_line(&self, text: String) {
        if text.trim().is_empty() {
            return;
        }
        let me = self.arc();
        tokio::spawn(async move {
            // A clip the user asked for is not cut (one sound at a time).
            let started = tokio::time::Instant::now();
            while me.host.clip_playing() && started.elapsed() < PROMPT_WAITS_FOR_CLIP {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            if !me.host.clip_playing() && me.host.say(&text).await {
                log::info!("workflow: a late line was said");
                return;
            }
            log::info!("workflow: a late line waits for the turn slot");
            me.keep_line(text, false);
        });
    }

    fn keep_line(&self, text: String, front: bool) {
        let mut q = self.lines.lock().unwrap_or_else(|e| e.into_inner());
        if front {
            q.push_front(text);
        } else {
            q.push_back(text);
        }
        while q.len() > MAX_LINES {
            log::info!("workflow: a late line was dropped (too many waiting)");
            q.pop_front();
        }
    }

    /// Says the deferred prompt, then the lines kept ([`Self::say_line`]).
    /// Call when the turn slot frees.
    pub async fn say_deferred(&self) {
        self.say_deferred_prompt().await;
        if self.has_deferred_prompt() {
            return;
        }
        loop {
            let next = self
                .lines
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pop_front();
            let Some(text) = next else { return };
            if self.host.clip_playing() || !self.host.say(&text).await {
                self.keep_line(text, true);
                return;
            }
            log::info!("workflow: a late line was said");
        }
    }

    fn has_deferred_prompt(&self) -> bool {
        self.deferred
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    /// Says the deferred prompt if the step it asks is still the one
    /// shown; drops it otherwise.
    async fn say_deferred_prompt(&self) {
        let p = self
            .deferred
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let Some((epoch, text)) = p else { return };
        if epoch != self.epoch.load(Ordering::SeqCst) {
            log::info!("workflow: a prompt that could not be said was dropped: the step changed");
            return;
        }
        if self.said_already(epoch, &text) {
            log::info!("workflow: a deferred prompt was dropped: said for this step already");
            return;
        }
        self.mark_said(&text);
        if !self.after_clip(epoch).await {
            return;
        }
        if self.say_step(&text).await {
            log::info!("workflow: deferred prompt said");
        } else if self.handed_out(epoch, &text) {
            log::info!("workflow: a deferred prompt was left to the turn that says it");
        } else {
            self.unmark_said(epoch, &text);
            let mut d = self.deferred.lock().unwrap_or_else(|e| e.into_inner());
            if d.is_none() {
                *d = Some((epoch, text));
            }
        }
    }

    /// Clicks on the workflow's scenes, and the idle timeout.
    fn spawn_driver(
        &self,
        id: String,
        mut rx: mpsc::UnboundedReceiver<Answer>,
        stop: CancellationToken,
    ) {
        let me = self.arc();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(5).min(me.idle));
            loop {
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = tick.tick() => {
                        // Busy (a step working): not idle, and the clicks
                        // (a Cancel) must stay heard meanwhile.
                        let Ok(mut g) = me.run.try_lock() else { continue };
                        if g.as_ref().is_some_and(|r| r.id == id && r.last.elapsed() >= me.idle) {
                            me.cancel_locked(&mut g, &mt!(workflows::run::ABANDONED)).await;
                            return;
                        }
                    }
                    a = rx.recv() => {
                        let Some(a) = a else { return };
                        // A click whose answer puts a step at work lasts as
                        // long as that work: the clicks that follow are
                        // still read meanwhile, so the bar's Cancel reaches
                        // the work; the others wait their turn, in order.
                        let mut waiting = std::collections::VecDeque::from([a]);
                        while let Some(a) = waiting.pop_front() {
                            let click = me.on_click(&id, a);
                            tokio::pin!(click);
                            loop {
                                tokio::select! {
                                    () = &mut click => break,
                                    b = rx.recv() => match b {
                                        Some(b) if stops_work(&b) => me.stop_work(),
                                        Some(b) if detaches_work(&b) => {
                                            me.detach_progress();
                                        }
                                        Some(b) => waiting.push_back(b),
                                        None => {
                                            click.await;
                                            return;
                                        }
                                    },
                                }
                            }
                        }
                    }
                }
            }
        });
    }

    /// The progress bar's Cancel: the work stops; the workflow shows where
    /// it goes next.
    fn stop_work(&self) {
        self.stop_install();
        self.stop_progress();
    }

    async fn on_click(&self, id: &str, a: Answer) {
        if stops_work(&a) {
            self.stop_work();
            return;
        }
        if detaches_work(&a) {
            self.detach_progress();
            return;
        }
        let mut g = self.run.lock().await;
        let Some(run) = g.as_mut().filter(|r| r.id == id) else {
            return;
        };
        // A text field as typed: kept in the step, not shown again (the
        // page has it), so that "continue" said later takes it.
        if let Answer::Event {
            id: node,
            name: EventName::Change,
            value,
        } = &a
            && node == "answer"
        {
            if let (Some(key), Some(text)) = (
                value.get("key").and_then(Value::as_str),
                value.get("value").and_then(Value::as_str),
            ) && dictation::put_typed(&mut run.step, key, text)
            {
                run.wf.typed_draft(key, text);
                run.last = Instant::now();
                log::info!(
                    "workflow: typed into step {:?} ({} characters)",
                    run.step.id,
                    text.chars().count()
                );
            }
            return;
        }
        if let Answer::Event {
            id: node,
            name: EventName::Press,
            value,
        } = &a
            && node == browser::NODE_ID
        {
            let host = self.host.clone();
            let r = match run.wf.browser() {
                Some(b) => b.press(&*host, value).await,
                None => return,
            };
            let mut out = self.browsed(&mut g, r, Origin::Click).await;
            drop(g);
            self.deliver(Origin::Click, &mut out);
            return;
        }
        let mut out = match click_input(&run.step, a, &self.stage) {
            Click::None => return,
            Click::Paste(field) => {
                drop(g);
                let text = self
                    .host
                    .clipboard_text()
                    .await
                    .and_then(|t| pasted_line(&t));
                let filled = text.is_some_and(|t| self.stage.fill_field(&[field], &t));
                // Counts only: the clipboard's content is never logged.
                log::info!(
                    "workflow: paste into {field}: {}",
                    if filled { "filled" } else { "nothing usable" }
                );
                return;
            }
            Click::Cancel => match run.wf.cancel_as() {
                Some(i) => self.apply(&mut g, i).await,
                None => self.cancel_locked(&mut g, "cancelled").await,
            },
            Click::Back => self.go_back(run).await,
            Click::Input(i) => self.apply(&mut g, i).await,
        };
        drop(g);
        self.deliver(Origin::Click, &mut out);
    }
}

/// The "Continue in the background" of the progress block.
fn detaches_work(a: &Answer) -> bool {
    matches!(
        a,
        Answer::Event {
            id,
            name: EventName::Press,
            value: Value::String(v),
        } if id == "answer" && v == "background"
    )
}

/// The Cancel of the progress block (the step at work).
fn stops_work(a: &Answer) -> bool {
    matches!(
        a,
        Answer::Event {
            id,
            name: EventName::Dismiss,
            ..
        } if id == "answer"
    )
}

enum Click {
    None,
    Cancel,
    Back,
    Input(Input),
    /// Paste the clipboard into this field of the step (never submitted).
    Paste(&'static str),
}

/// A stage event on the workflow's scene, in the step's terms. The consent
/// is made here and only here: a press on the trusted confirm whose box
/// the page reported ticked.
fn click_input(step: &Step, a: Answer, stage: &Stage) -> Click {
    match a {
        Answer::Take(r) if matches!(step.expects, Expect::Take { .. }) => {
            Click::Input(Input::Take(r))
        }
        Answer::Event { id, name, value } => match (id.as_str(), name, &step.expects) {
            (id, EventName::Change | EventName::Press, _) if id.starts_with("settings-") => {
                Click::Input(Input::Settings(value))
            }
            ("cancel", EventName::Press, _) => Click::Cancel,
            ("wf", EventName::Dismiss, _) if step.can_dismiss => {
                if step.can_finish {
                    Click::Input(Input::Action(DONE_ACTION.into()))
                } else {
                    Click::Cancel
                }
            }
            ("wf-done", EventName::Press, _) if step.can_finish => {
                Click::Input(Input::Action(DONE_ACTION.into()))
            }
            ("back", EventName::Press, _) => Click::Back,
            // The stage checked the event (a trusted, interactive
            // terminal; the value's shape and size). Only a step that
            // mirrors a program takes it.
            (_, EventName::Input, _) => {
                if step.mirror {
                    Click::Input(Input::Terminal(Typed(value)))
                } else {
                    Click::None
                }
            }
            ("answer", EventName::Select, Expect::Choice { .. }) => match value {
                Value::String(v) => Click::Input(Input::Choice(v)),
                // A step whose options are ticked: the ids ticked now.
                Value::Array(items) if step.multi.is_some() => {
                    Click::Input(Input::Action(format!(
                        "multi-{}",
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(",")
                    )))
                }
                _ => Click::None,
            },
            // A card of a step shown as cards that fold: its header, or
            // the row that reveals its other options.
            ("answer", EventName::Press, Expect::Choice { .. }) if step.accordion => {
                let said = |k: &str| value.get(k).and_then(Value::as_str);
                match (said("group"), said("more")) {
                    (Some(g), _) => Click::Input(Input::Action(format!(
                        "{}-{g}",
                        if value.get("open") == Some(&Value::Bool(true)) {
                            "open"
                        } else {
                            "fold"
                        }
                    ))),
                    (None, Some(g)) => Click::Input(Input::Action(format!("more-{g}"))),
                    _ => Click::None,
                }
            }
            ("answer", EventName::Submit, Expect::Text { .. }) => Click::Input(Input::Text(
                value
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .into(),
            )),
            ("answer", EventName::Submit, Expect::Form { .. }) => {
                Click::Input(Input::Form(value.as_object().cloned().unwrap_or_default()))
            }
            // The Paste button of a field the page could not read the
            // clipboard for: the host reads it.
            ("answer", EventName::Press, Expect::Form { .. } | Expect::Text { .. }) => {
                match value.get("paste").and_then(Value::as_str) {
                    Some(f) => match step.paste.iter().find(|p| **p == f) {
                        Some(p) => Click::Paste(p),
                        None => Click::None,
                    },
                    None => Click::None,
                }
            }
            ("use", EventName::Press, Expect::Range { start, end, .. }) => {
                let (s, e) = stage.range_value("answer").unwrap_or((*start, *end));
                Click::Input(Input::Range(s, e))
            }
            ("answer", EventName::Press, Expect::Confirm { decline, alt, .. }) => {
                match value.as_str() {
                    Some("confirm") => Click::Input(Input::Confirm(
                        stage
                            .trusted_checked("answer")
                            .then(Consent::from_card_gesture),
                    )),
                    Some("alt") if alt.is_some() => Click::Input(Input::ConfirmAlt(
                        stage
                            .trusted_checked("answer")
                            .then(Consent::from_card_gesture),
                    )),
                    Some("cancel") if *decline => Click::Input(Input::Action("decline".into())),
                    Some("cancel") => Click::Cancel,
                    _ => Click::None,
                }
            }
            // A list's item action (`act-<list>`, value `{item, action}`):
            // `<action>-<item>`.
            (other, EventName::Press, _)
                if other.starts_with("act-")
                    && value.get("item").and_then(Value::as_str).is_some() =>
            {
                match (
                    value.get("action").and_then(Value::as_str),
                    value.get("item").and_then(Value::as_str),
                ) {
                    (Some(a), Some(i)) => Click::Input(Input::Action(format!("{a}-{i}"))),
                    _ => Click::None,
                }
            }
            // A choice among a step's own actions (`act-<name>`, value: the
            // option picked): `<name>-<option>`.
            (other, EventName::Select, _) if other.starts_with("act-") && value.is_string() => {
                Click::Input(Input::Action(format!(
                    "{}-{}",
                    &other["act-".len()..],
                    value.as_str().unwrap_or_default()
                )))
            }
            // A multi-select list (`act-<list>`, value: the item ids).
            (other, EventName::Select, _) if other.starts_with("act-") => match value.as_array() {
                Some(items) => Click::Input(Input::Action(format!(
                    "multi-{}",
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(",")
                ))),
                None => Click::None,
            },
            (other, EventName::Press, _) if other.starts_with("act-") => {
                Click::Input(Input::Action(other["act-".len()..].to_string()))
            }
            // A list item's select (`act-<list>`, value `{item, value}`):
            // `pick-<item>:<value>`.
            (other, EventName::Change, _)
                if other.starts_with("act-")
                    && value.get("item").and_then(Value::as_str).is_some() =>
            {
                match (
                    value.get("item").and_then(Value::as_str),
                    value.get("value").and_then(Value::as_str),
                ) {
                    (Some(i), Some(val)) => Click::Input(Input::Action(format!("pick-{i}:{val}"))),
                    _ => Click::None,
                }
            }
            // A level picked on one of a step's own controls (`act-<name>`,
            // value: the option's id): `<name>-<option>`.
            (other, EventName::Change, _) if other.starts_with("act-") && value.is_string() => {
                Click::Input(Input::Action(format!(
                    "{}-{}",
                    &other["act-".len()..],
                    value.as_str().unwrap_or_default()
                )))
            }
            // A trusted switch (`act-<name>`): `<name>-on` / `<name>-off`.
            (other, EventName::Change, _) if other.starts_with("act-") && value.is_boolean() => {
                Click::Input(Input::Action(format!(
                    "{}-{}",
                    &other["act-".len()..],
                    if value.as_bool() == Some(true) {
                        "on"
                    } else {
                        "off"
                    }
                )))
            }
            _ => Click::None,
        },
        _ => Click::None,
    }
}

/// What the model relays, in the step's terms. A `user_only` step takes
/// nothing from the model.
fn model_input(step: &Step, v: &Value, lang: cs_lang::Lang) -> Result<Input, String> {
    match &step.expects {
        Expect::Confirm { .. } => Err(mt!(workflows::run::CONFIRM_USER_ONLY)),
        Expect::Progress { .. } => Err(mt!(workflows::run::WORKING)),
        Expect::Choice { options } => {
            let s = v
                .as_str()
                .or_else(|| v.get("option").and_then(Value::as_str))
                .ok_or_else(|| mt!(workflows::run::ANSWER_OPTION))?;
            if let Some(o) = options.iter().find(|o| o.id == s) {
                return Ok(Input::Choice(o.id.clone()));
            }
            // A label or a few words: matched like speech.
            match voice::match_spoken(step, s, lang) {
                Some(voice::Spoken::Input(i)) => Ok(i),
                _ => Err(mt!(
                    workflows::run::NOT_AN_OPTION,
                    answer = format!("{s:?}"),
                    options = options
                        .iter()
                        .map(|o| format!("{} ({})", o.id, o.label))
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
            }
        }
        Expect::Text { .. } => v
            .as_str()
            .or_else(|| v.get("text").and_then(Value::as_str))
            .map(|s| Input::Text(s.into()))
            .ok_or_else(|| mt!(workflows::run::ANSWER_TEXT)),
        Expect::Form { fields, .. } => {
            let o = v
                .as_object()
                .ok_or_else(|| mt!(workflows::run::ANSWER_FORM))?;
            for k in o.keys() {
                if !fields.iter().any(|f| &f.id == k) {
                    return Err(mt!(
                        workflows::run::NO_FIELD,
                        field = format!("{k:?}"),
                        fields = fields
                            .iter()
                            .map(|f| f.id.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
            }
            Ok(Input::Form(o.clone()))
        }
        Expect::Take { .. } => match v.as_str() {
            Some("record") => Ok(Input::Action("record".into())),
            _ => Err(mt!(workflows::run::TAKE_RECORD)),
        },
        Expect::Range { .. } => {
            let n = |k: &str| v.get(k).and_then(Value::as_f64);
            match (n("start"), n("end")) {
                (Some(s), Some(e)) => Ok(Input::Range(s, e)),
                _ => Err("Answer {\"start\": seconds, \"end\": seconds}.".into()),
            }
        }
    }
}
