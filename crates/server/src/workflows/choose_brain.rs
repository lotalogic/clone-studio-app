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

//! Trusted model cards. Spoken ordinals and clicks use the same displayed order.
//!
//! The setup mode (first run) also installs a vendor's program: a program
//! that is missing, or found but unusable (too old, or it does not run),
//! leads to a trusted question, "let Clone Studio install it?", showing the
//! exact command. *Yes* (a click on the trusted confirm, its box ticked)
//! runs the guarded installation; *No* shows the commands to run by hand
//! for each OS, with Copy buttons, a terminal, the vendor's page and "Done,
//! check". No branch ends the workflow without a step saying why and what
//! to do next.
use super::params::{Param, Source, Ty};
use super::{Ctx, Expect, Field, Input, Next, Opt, Step, Workflow, WorkflowDef};
use crate::brains::{
    self, BrainChoice, BrainsHost, BrainsReport, CliCheck, CliInstall, CliInstallPlan, CliPresence,
    CliSignIn, CliSignInView, CliSignInWay, CliStale, CliTerminalColor, CliTerminalInput,
    CliTerminalRun, CliTerminalView, SwitchOrigin, Target,
};
use crate::stage::protocol::Node;
use async_trait::async_trait;
use cs_lang::lex::choose_brain as w;
use cs_lang::mt;
use cs_lang::{Lang, tr, trn};
use serde_json::{Map, Value, json};
use std::sync::Arc;

pub struct Def {
    pub brains: Arc<dyn BrainsHost>,
}

/// What the choice takes, declared: the provider whose models to show
/// (named in the request, read in code from the lexicon of provider
/// names), a model of it, and the reasoning effort (a level the model
/// declares; its words are the lexicon's). The model and the effort are
/// asked by the setup's own steps, each preselected on the provider's
/// default: none is required, so a user who says nothing is never held.
static PARAMS: &[Param] = &[
    Param::new("provider", Ty::Provider, "brain").from(&[Source::Request, Source::Args]),
    Param::new("model", Ty::Choice, "setup-model"),
    Param::new("effort", Ty::Effort, "setup-model").from(&[Source::Request, Source::Args]),
];

/// How often a running sign-in is read.
const SIGN_IN_POLL: std::time::Duration = std::time::Duration::from_millis(300);
/// How long a sign-in just started may take to show its link (20 s): a
/// program that shows nothing by then is not one the host can read.
const SIGN_IN_SHOWS_POLLS: u32 = 66;
/// How long "Done, check" waits for the program to end by itself (6 s)
/// before reading the signed-in state anyway.
const SIGN_IN_ENDS_POLLS: u32 = 20;

/// How long the program's own sign-in screen may take to show something
/// readable: past it, the vendor's methods from the table are listed.
const TERMINAL_SHOWS: std::time::Duration = std::time::Duration::from_secs(8);
/// The pause before the mirrored screen is read again: at most about
/// three updates of the step a second, however fast the program draws.
const TERMINAL_REFRESH: std::time::Duration = std::time::Duration::from_millis(300);
/// The longest single wait for a change of the mirrored screen.
const TERMINAL_WATCH: std::time::Duration = std::time::Duration::from_secs(5);
/// How long the screen is given to react to a key before the step is
/// shown again (the watch shows what comes later).
const TERMINAL_REACTS: std::time::Duration = std::time::Duration::from_millis(120);
/// How often the vendor's own status command is asked whether the
/// program is signed in while its sign-in screen is shown: the screen is
/// closed as soon as it is, so the user never types into the program's
/// own interface.
const TERMINAL_STATUS_EVERY: std::time::Duration = std::time::Duration::from_secs(4);
/// The pieces of a link's cells the terminal block takes.
const TERMINAL_LINK_ROWS: usize = 8;
/// The stage's terminal block takes this much: a host's view is cropped
/// to it whatever the host did.
const TERMINAL_ROWS: usize = 40;
const TERMINAL_COLS: usize = 160;
/// The rows of its history (what scrolled off the top) the block takes.
const TERMINAL_HISTORY: usize = 500;

/// The status poll of a mirrored sign-in screen.
struct TermPoll {
    /// The vendor's status command said "signed in".
    signed_in: std::sync::atomic::AtomicBool,
    /// One is being asked: never two at once.
    asking: std::sync::atomic::AtomicBool,
    asked: std::sync::Mutex<tokio::time::Instant>,
    /// Wakes the step's watch when `signed_in` is set.
    woke: tokio::sync::Notify,
}

type TermStatus = Arc<TermPoll>;

fn new_term_status() -> TermStatus {
    Arc::new(TermPoll {
        signed_in: std::sync::atomic::AtomicBool::new(false),
        asking: std::sync::atomic::AtomicBool::new(false),
        asked: std::sync::Mutex::new(tokio::time::Instant::now()),
        woke: tokio::sync::Notify::new(),
    })
}

/// Where the first-run setup of one provider is.
#[derive(Debug, Clone, PartialEq)]
enum Setup {
    /// The provider cards.
    Idle,
    /// Is its program installed and usable?
    Checking(BrainChoice),
    /// The install command shown: "let Clone Studio install it?", waiting
    /// for the trusted confirm (yes) or its decline (no: [`Setup::Manual`]).
    Confirm(BrainChoice, Box<CliInstall>),
    /// Running the confirmed install; `Option<String>` is the chosen method
    /// name (`None` for the primary plan, `Some("Homebrew")` for the macOS
    /// Homebrew alternative).
    Installing(BrainChoice, Box<CliInstall>, Option<String>),
    /// The commands to run by hand, then "Done, check".
    Manual(BrainChoice, Box<CliInstall>),
    CheckManual(BrainChoice, Box<CliInstall>),
    /// Installed but not signed in, and its own screen cannot be shown:
    /// the one way there is, a terminal with its command, or check again.
    SignIn(BrainChoice, CliSignIn),
    /// As above, for a program that offers several sign-in methods: which
    /// one, a terminal with its command, or check again.
    Methods(BrainChoice, CliSignIn),
    /// The host starts the program's own sign-in and waits for what it
    /// shows (a link, a code, a prompt).
    /// The `String` is the method started, an id of the host's.
    StartSignIn(BrainChoice, CliSignIn, String),
    /// The program's sign-in runs: its link, its one-time code, the field
    /// for the code its page gives, then "Done, check".
    SigningIn(BrainChoice, CliSignIn),
    CheckSignIn(BrainChoice),
    /// The host starts the program's own sign-in screen in a
    /// pseudo-terminal and waits for it to show something: where a
    /// signed-out program leads when the host can show its screen.
    StartTerminal(BrainChoice, CliSignIn),
    /// The program's own screen, mirrored, with its controls (the view
    /// shown is [`Chooser::term`]).
    Terminal(BrainChoice, CliSignIn),
    /// A text went to the program: the step comes back, its field empty.
    CheckTerminal(BrainChoice, CliSignIn),
    /// The folded "Other options": API keys and the local model.
    Others,
    /// Set up on its recommended model: keep it or pick another, with the
    /// reasoning effort of a model that declares levels. Holds the
    /// provider, the model in use, its level in use and the result to
    /// finish with.
    Model(String, String, Option<String>, Value),
}

/// The id of the list's effort control (`act-<name>`: its change is the
/// action `<name>-<level>`).
const EFFORT_CONTROL: &str = "act-effort";
const EFFORT_ACTION: &str = "effort-";
/// The control of a model's variants, and its action.
const VARIANT_CONTROL: &str = "act-variant";
const VARIANT_ACTION: &str = "variant-";
/// A card's header pressed (unfolded, folded) and its "show more" row.
const OPEN_ACTION: &str = "open-";
const FOLD_ACTION: &str = "fold-";
const MORE_ACTION: &str = "more-";
/// The card the providers reached with a key share while none has one.
pub const KEYS_CARD: &str = "api-key";
/// The rows a card shows before its "show more" row.
const CARD_ROWS: usize = 24;
/// The rows a card holds at most (the stage's limit for one choice).
const CARD_ROWS_MAX: usize = 100;

/// The options of an effort control: `levels`, lowest first as the model
/// declares them, each with its word and, as its description, the line
/// shown while it is the level chosen.
fn effort_options(lang: Lang, levels: &[String]) -> Vec<Opt> {
    levels
        .iter()
        .map(|e| {
            let opt = Opt::new(
                &crate::stage::scene::option_key(e),
                brains::effort_label(lang, e),
            );
            match brains::effort_hint(lang, e) {
                Some(h) => opt.describe(h),
                None => opt,
            }
        })
        .collect()
}

/// The effort control of the list, in the card in use: the levels of the
/// model in use.
fn effort_control(lang: Lang, levels: &[String], value: Option<&str>) -> Node {
    let mut node = Node::trusted(EFFORT_CONTROL, "input")
        .prop("kind", "steps")
        .prop("label", tr!(lang, choose_brain::EFFORT))
        .prop(
            "options",
            super::options_json(&effort_options(lang, levels)),
        );
    if let Some(v) = value {
        node = node.prop("value", crate::stage::scene::option_key(v));
    }
    node
}

/// The choice among the variants of the model in use, in its card: the
/// variants as the provider's list names them, the one in use chosen.
fn variant_control(lang: Lang, model: &brains::BrainModel, in_use: &str) -> Node {
    let key = crate::stage::scene::option_key;
    let options: Vec<Opt> = model
        .variants
        .iter()
        .map(|v| Opt::new(&key(&v.id), v.label.chars().take(120).collect::<String>()))
        .collect();
    let value = model
        .variants
        .iter()
        .find(|v| v.id == in_use)
        .map_or_else(|| key(&model.id), |v| key(&v.id));
    Node::trusted(VARIANT_CONTROL, "choice")
        .prop("question", tr!(lang, choose_brain::VARIANT))
        .prop("layout", "chips")
        .prop("options", super::options_json(&options))
        .prop("value", value)
}

/// The ids of the two choices every sign-in step without the program's
/// own screen ends with.
const OPEN_TERMINAL: &str = "open-terminal";
const CHECK: &str = "check";

/// A colour of a mirrored run as the terminal block takes it: one of its
/// sixteen (a number), or `#rrggbb`. A named colour out of range is none.
fn colour_json(c: CliTerminalColor) -> Option<Value> {
    match c {
        CliTerminalColor::Ansi(n) => (n < 16).then(|| json!(n)),
        CliTerminalColor::Rgb(r, g, b) => Some(json!(format!("#{r:02x}{g:02x}{b:02x}"))),
    }
}

/// How the rows of a mirrored screen are drawn, as the terminal block's
/// `styles`: one list of runs per row of `lines`, each run cut to what is
/// left of its row (a host's view is bounded here whatever the host did).
/// Lengths, colours and flags only: nothing of it is text.
fn styles_json(styles: &[Vec<CliTerminalRun>], lines: &[String]) -> Value {
    let row = |i: usize, line: &String| -> Value {
        let mut left = line.chars().count();
        let mut out = Vec::new();
        for run in styles.get(i).map_or(&[][..], Vec::as_slice) {
            let len = usize::from(run.len).min(left);
            if len == 0 {
                break;
            }
            left -= len;
            let mut o = Map::new();
            o.insert("len".into(), json!(len));
            for (key, colour) in [("fg", run.fg), ("bg", run.bg)] {
                if let Some(c) = colour.and_then(colour_json) {
                    o.insert(key.into(), c);
                }
            }
            for (key, on) in [
                ("bold", run.bold),
                ("dim", run.dim),
                ("italic", run.italic),
                ("underline", run.underline),
                ("inverse", run.inverse),
            ] {
                if on {
                    o.insert(key.into(), true.into());
                }
            }
            out.push(Value::Object(o));
        }
        // The plain end of a row needs no run.
        while out
            .last()
            .is_some_and(|o| o.as_object().is_some_and(|o| o.len() == 1))
        {
            out.pop();
        }
        Value::Array(out)
    };
    Value::Array(lines.iter().enumerate().map(|(i, l)| row(i, l)).collect())
}

/// The card that unfolds the options other than the vendors' programs.
const OTHERS: &str = "others";

/// The setup's vendor programs: (provider, card label, the program
/// installed, as the card says it). Also read by [`crate::brains::lines`].
/// Their icon is [`crate::brains::icon`]'s.
pub(crate) const CLIS: [(&str, &str, &str); 6] = [
    ("claude-cli", "Claude", "Claude Code"),
    ("codex-cli", "ChatGPT", "Codex"),
    ("agy-cli", "Antigravity", "Antigravity CLI"),
    ("opencode-cli", "opencode", "opencode"),
    ("grok-cli", "Grok", "Grok CLI"),
    ("copilot-cli", "GitHub Copilot", "GitHub Copilot CLI"),
];

/// The account a vendor's program signs in to, as its sign-in names it
/// (brands): what "your … subscription" says on its card. A program not
/// listed is said by its setup card's label.
const ACCOUNTS: [(&str, &str); 3] = [
    ("claude-cli", "Claude"),
    ("codex-cli", "ChatGPT"),
    ("agy-cli", "Google"),
];

/// One row of a card of the list: its option, what choosing it asks for,
/// and whether it waits behind the card's "show more" row.
#[derive(Debug, Clone)]
pub(super) struct Row {
    pub(super) opt: Opt,
    pub(super) choice: BrainChoice,
}

/// The list of the brains as cards that fold: what is unfolded, and what
/// the cards shown hold.
#[derive(Debug, Clone, Default)]
pub(super) struct Cards {
    /// The card unfolded.
    open: Option<String>,
    /// The cards whose rows behind "show more" were asked for.
    revealed: Vec<String>,
    /// The cards, in display order, each with its providers.
    cards: Vec<(String, Vec<String>)>,
    /// Projects also keep folded rows for selection by voice.
    pub(super) rows: Vec<Row>,
    /// The brain in use (provider and model), which the controls of its
    /// card change.
    in_use: Option<BrainChoice>,
}

/// A provider's short state on its folded card, and its tone.
fn card_state(lang: Lang, b: &brains::BrainEntry) -> (String, &'static str) {
    let text = match b.state.as_str() {
        brains::READY => return (tr!(lang, choose_brain::READY), "ok"),
        "needs_key" => tr!(lang, choose_brain::STATE_KEY),
        "needs_endpoint" => tr!(lang, choose_brain::STATE_ADDRESS),
        "not_signed_in" => tr!(lang, choose_brain::STATE_SIGN_IN),
        "cli_missing" => tr!(lang, choose_brain::STATE_PROGRAM),
        "runtime_missing" => tr!(lang, choose_brain::STATE_ENGINE),
        "model_not_installed" => tr!(lang, choose_brain::STATE_MODEL),
        _ => tr!(lang, choose_brain::GROUP_TO_SET_UP),
    };
    (text, "warn")
}

/// A vendor's program's own name ("Claude Code"), for a provider that is one.
fn program_name(b: &brains::BrainEntry) -> Option<&'static str> {
    CLIS.iter()
        .find(|(id, ..)| *id == b.provider)
        .map(|(.., tool)| *tool)
}

/// The account a provider reached by subscription signs in to.
fn account(b: &brains::BrainEntry) -> &str {
    ACCOUNTS
        .iter()
        .find(|(id, _)| *id == b.provider)
        .map(|(_, a)| *a)
        .or_else(|| {
            CLIS.iter()
                .find(|(id, ..)| *id == b.provider)
                .map(|(_, label, _)| *label)
        })
        .unwrap_or(&b.name)
}

/// A provider as its card names it: what it means for the local model,
/// the program's own name for a vendor's program, its name otherwise.
fn card_title(lang: Lang, b: &brains::BrainEntry) -> String {
    match b.access {
        brains::Access::ThisComputer => tr!(lang, choose_brain::ON_THIS_COMPUTER),
        _ => program_name(b).map_or_else(|| b.name.clone(), str::to_string),
    }
}

/// How a provider is reached, as its card says it.
fn card_access(lang: Lang, b: &brains::BrainEntry) -> String {
    match b.access {
        brains::Access::Subscription => {
            tr!(
                lang,
                choose_brain::ACCESS_SUBSCRIPTION,
                account = account(b)
            )
        }
        brains::Access::ApiKey => tr!(lang, choose_brain::ACCESS_API_KEY),
        brains::Access::ThisComputer => tr!(lang, choose_brain::ACCESS_THIS_COMPUTER),
        brains::Access::Endpoint => tr!(lang, choose_brain::ACCESS_ENDPOINT),
    }
}

/// One card of the list of the assistant's providers, as [`arrange`]
/// places it.
pub struct Card<'a> {
    /// The provider's id, or [`KEYS_CARD`] for the shared one.
    pub id: String,
    /// Its group: ready to use, or to set up.
    pub ready: bool,
    /// The card of the brain in use (first).
    pub current: bool,
    pub members: Vec<&'a brains::BrainEntry>,
}

/// The cards of the list, in display order, for the stage's list and the
/// window's Models screen alike: one card per provider, the one in use
/// first, then the providers ready to use, then those to set up, each
/// group in the providers' declared order (`crate::current`, the grouped
/// rule: the groups are the two states, their items the cards). The
/// providers reached with a key that have none yet share one card (the
/// last one alone is its own). `shown`: a report already in display order
/// ([`BrainsReport::current_first`]).
pub fn arrange(shown: &BrainsReport) -> Vec<Card<'_>> {
    use brains::BrainEntry;
    let mut cards: Vec<(String, Vec<&BrainEntry>)> = Vec::new();
    for b in &shown.brains {
        let unset = b.access.keyed() && matches!(b.state.as_str(), "needs_key" | "needs_endpoint");
        let id = if unset { KEYS_CARD } else { &b.provider };
        match cards.iter_mut().find(|(card, _)| card == id) {
            Some((_, members)) => members.push(b),
            None => cards.push((id.chars().take(40).collect(), vec![b])),
        }
    }
    for (id, members) in &mut cards {
        if id == KEYS_CARD && members.len() == 1 {
            *id = members[0].provider.chars().take(40).collect();
        }
    }
    let (usable, todo): (Vec<_>, Vec<_>) = cards
        .into_iter()
        .partition(|(_, members)| members.iter().all(|b| b.ready()));
    type Item<'a> = (String, Vec<&'a BrainEntry>);
    let in_use = |(_, members): &Item<'_>| members.iter().any(|b| b.current && b.ready());
    crate::current::grouped_current_first(
        vec![(true, usable), (false, todo)],
        |_| false,
        &[(crate::current::Role::InUse, &in_use)],
    )
    .into_iter()
    .flat_map(|g| {
        let ready = g.group;
        g.items.into_iter().map(move |card| {
            let current = card.is_current();
            let (id, members) = card.item;
            Card {
                id,
                ready,
                current,
                members,
            }
        })
    })
    .collect()
}

/// A model of a provider's card in the window (`BrainCardModel` in
/// api.ts).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardModelView {
    pub id: String,
    pub name: String,
    pub current: bool,
    pub recommended: bool,
    pub earlier: bool,
    pub disk_bytes: Option<u64>,
    pub unavailable: Option<String>,
    pub efforts: Vec<String>,
    pub variants: Vec<brains::BrainVariant>,
}

/// A provider of a card in the window (`BrainCardProvider`).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardProviderView {
    pub provider: String,
    pub icon: &'static str,
    pub name: String,
    /// A program's own name; `None`: said by its access.
    pub title: Option<String>,
    pub access: brains::Access,
    /// The account of a subscription.
    pub account: Option<String>,
    pub state: String,
    pub current: bool,
    pub model_id: String,
    pub effort: Option<String>,
    /// False for a program whose models were never listed.
    pub models_known: bool,
    /// In display order (the one in use first).
    pub models: Vec<CardModelView>,
}

/// A card in the window (`BrainCard`).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardView {
    pub id: String,
    pub ready: bool,
    pub current: bool,
    pub providers: Vec<CardProviderView>,
}

/// `listBrainCards` in api.ts: the cards the stage's list shows
/// ([`arrange`]), as data the window draws in its own words.
pub fn card_views(report: BrainsReport) -> Vec<CardView> {
    let shown = report.current_first();
    arrange(&shown)
        .into_iter()
        .map(|c| CardView {
            id: c.id,
            ready: c.ready,
            current: c.current,
            providers: c
                .members
                .into_iter()
                .map(|b| CardProviderView {
                    provider: b.provider.clone(),
                    icon: brains::icon(&b.provider),
                    name: b.name.clone(),
                    title: program_name(b).map(str::to_string),
                    access: b.access,
                    account: (b.access == brains::Access::Subscription)
                        .then(|| account(b).to_string()),
                    state: b.state.clone(),
                    current: b.current,
                    model_id: b.model.clone(),
                    effort: b.effort.clone(),
                    models_known: !(b.access == brains::Access::Subscription
                        && b.models_from == "configured"),
                    models: b
                        .models
                        .iter()
                        .map(|m| CardModelView {
                            id: m.id.clone(),
                            name: m
                                .name
                                .clone()
                                .unwrap_or_else(|| brains::spoken_model(&m.id)),
                            // As the stage marks its row: the model the
                            // provider in use is set to (a variant's id
                            // names its model).
                            current: b.current && m.is(&b.model),
                            recommended: m.recommended,
                            earlier: m.earlier,
                            disk_bytes: m.disk_bytes,
                            unavailable: m.unavailable.clone(),
                            efforts: m.efforts.clone(),
                            variants: m
                                .variants
                                .iter()
                                .map(|v| brains::BrainVariant {
                                    current: v.id == b.model,
                                    ..v.clone()
                                })
                                .collect(),
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect()
}

/// A row's id: the provider and the model it chooses, so that a click on
/// a list drawn before a change still names what it showed.
fn row_id(provider: &str, model: Option<&str>) -> String {
    crate::stage::scene::option_key(&format!("{provider}:{}", model.unwrap_or_default()))
}

/// "~/.nvm/versions/node/v20.19.5/bin": the folder of `path`, the home
/// folder written `~`.
fn folder(path: &str) -> String {
    let dir = std::path::Path::new(path)
        .parent()
        .map_or_else(|| path.to_string(), |d| d.display().to_string());
    // Windows: the profile folder is USERPROFILE (HOME is a Unix shell's),
    // and names are compared without case, as the file system does.
    let home = if cfg!(windows) {
        std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME"))
    } else {
        std::env::var("HOME")
    };
    match home {
        Ok(home)
            if !home.is_empty()
                && dir.len() >= home.len()
                && dir.is_char_boundary(home.len())
                && (dir.starts_with(&home)
                    || (cfg!(windows) && dir[..home.len()].eq_ignore_ascii_case(&home))) =>
        {
            format!("~{}", &dir[home.len()..])
        }
        _ => dir,
    }
}

/// What was found and why it cannot be used, in one sentence.
fn stale_sentence(lang: Lang, tool: &str, s: &CliStale) -> String {
    let dir = folder(&s.path);
    let at = match &s.version {
        Some(v) => tr!(
            lang,
            choose_brain::stale::VERSION_IN,
            version = v,
            dir = dir
        ),
        None => tr!(lang, choose_brain::stale::IN, dir = dir),
    };
    if let Some(tested) = &s.untested {
        return tr!(
            lang,
            choose_brain::stale::UNTESTED,
            tool = tool,
            at = at,
            tested = tested
        );
    }
    match (&s.minimum, s.broken) {
        (Some(_), true) => tr!(lang, choose_brain::stale::OLD_BROKEN, tool = tool, at = at),
        (Some(min), false) => tr!(
            lang,
            choose_brain::stale::OLD,
            tool = tool,
            at = at,
            min = min
        ),
        (None, _) => tr!(lang, choose_brain::stale::BROKEN, tool = tool, at = at),
    }
}

/// A setup card's second line: the program it installs, and its state.
fn cli_card_text(lang: Lang, tool: &str, presence: Option<&CliPresence>) -> String {
    let state = match presence {
        Some(CliPresence::Usable) => tr!(lang, choose_brain::INSTALLED_ON_THIS_COMPUTER),
        Some(CliPresence::NeedsSignIn) => tr!(lang, choose_brain::INSTALLED_SIGN_IN_NEEDED),
        Some(CliPresence::Unusable(s)) => format!(
            "{} {}",
            stale_sentence(lang, tool, s),
            tr!(lang, choose_brain::CLONE_STUDIO_CAN_INSTALL_THE)
        ),
        Some(CliPresence::Missing) | None => {
            tr!(lang, choose_brain::NOT_INSTALLED_CLONE_STUDIO_CAN)
        }
    };
    format!(
        "{tool} ({}) · {state}",
        tr!(lang, choose_brain::COMMAND_LINE_TOOL)
    )
}

/// The install method as the user reads it.
fn method_name(lang: Lang, method: &str) -> String {
    match method {
        "official install script" => tr!(lang, choose_brain::OFFICIAL_SCRIPT),
        "official archive" => tr!(lang, choose_brain::OFFICIAL_ARCHIVE),
        m => m.to_string(),
    }
}

/// "9,5 Go" / "9.5 GB".
fn gigabytes(bytes: u64, lang: Lang) -> String {
    tr!(
        lang,
        choose_brain::GIGABYTES,
        size = cs_lang::decimal(lang, bytes as f64 / 1e9, 1)
    )
}

/// The setup's other options: each provider used with an API key, then the
/// local model with the memory it needs and whether it fits here.
fn other_options(report: &BrainsReport, lang: Lang) -> Vec<Opt> {
    let mut out = Vec::new();
    for id in ["anthropic", "openai", "google", "custom"] {
        let Some(b) = report.get(id) else {
            continue;
        };
        let state = if b.ready() {
            tr!(lang, choose_brain::READY)
        } else {
            b.user_must.clone().unwrap_or_else(|| b.state.clone())
        };
        out.push(
            Opt::new(id, b.name.clone())
                .icon(brains::icon(id))
                .describe(format!(
                    "{} · {state}",
                    tr!(lang, choose_brain::API_KEY_BILLED_PER_USE)
                )),
        );
    }
    let mut desc = vec![tr!(lang, choose_brain::ON_THIS_COMPUTER)];
    let model = report.get("local").and_then(|b| {
        b.models
            .iter()
            .find(|m| m.recommended)
            .or_else(|| b.models.iter().find(|m| m.current))
            .or_else(|| b.models.first())
    });
    if let Some(m) = model {
        desc.push(
            m.name
                .clone()
                .unwrap_or_else(|| brains::spoken_model(&m.id)),
        );
        if let Some(bytes) = m.memory_bytes {
            desc.push(tr!(
                lang,
                choose_brain::OF_MEMORY,
                size = gigabytes(bytes, lang)
            ));
        }
        match m.fit.as_deref() {
            Some("fits") => desc.push(tr!(lang, choose_brain::FITS_IN_MEMORY_HERE)),
            Some("tight") => desc.push(tr!(lang, choose_brain::TIGHT_IN_MEMORY_HERE)),
            Some("does_not_fit") => desc.push(tr!(lang, choose_brain::DOES_NOT_FIT_IN_MEMORY)),
            _ => {}
        }
    }
    out.push(
        Opt::new("local", tr!(lang, choose_brain::LOCAL_LLM))
            .icon(brains::icon("local"))
            .describe(desc.join(" · ")),
    );
    out
}

struct Chooser {
    setup: bool,
    setup_state: Setup,
    /// The provider cards' step, to come back to.
    list_step: Option<Step>,
    /// Said once the brain is ready (where the program was installed).
    installed_note: Option<String>,
    cards: Vec<Opt>,
    /// The list (not the setup): its cards.
    list: Cards,
    lang: Lang,
    host: Arc<dyn BrainsHost>,
    report: BrainsReport,
    choices: Vec<BrainChoice>,
    step: Step,
    result: Option<Next>,
    /// The mirrored screen as last shown ([`Setup::Terminal`]). Another
    /// program's data: on the step's terminal block only.
    term: Option<CliTerminalView>,
    /// The status poll of the mirrored screen: it said "signed in", and
    /// when it was last asked.
    term_status: TermStatus,
    /// The program's own screen could not be shown in this run: its
    /// sign-in goes by the vendor's methods from the table.
    no_terminal: bool,
    /// The effort level asked with the start (the `effort` parameter):
    /// preselected at the setup's model step.
    wanted_effort: Option<String>,
}

impl Chooser {
    #[cfg(test)]
    fn new(host: Arc<dyn BrainsHost>, report: BrainsReport, lang: Lang, setup: bool) -> Self {
        Self::with_installed(host, report, lang, setup, &[], None)
    }

    /// `only`: the one provider whose models are asked for (the `provider`
    /// parameter); the list then opens on its card.
    fn with_installed(
        host: Arc<dyn BrainsHost>,
        report: BrainsReport,
        lang: Lang,
        setup: bool,
        clis: &[(String, CliPresence)],
        only: Option<&str>,
    ) -> Self {
        let mut options = Vec::new();
        let mut choices = Vec::new();
        if setup {
            let title = tr!(lang, choose_brain::WHICH_PROVIDER_WOULD_YOU_LIKE);
            let presence = |id: &str| clis.iter().find(|(p, _)| p == id).map(|(_, s)| s);
            // Installed only when it can be used (or signed in to): a copy
            // that is too old or does not run is not "installed".
            let installed = |id: &str| {
                matches!(
                    presence(id),
                    Some(CliPresence::Usable | CliPresence::NeedsSignIn)
                )
            };
            // The vendors' programs on the user's own subscription come
            // first, those already on this computer on top (a stable sort
            // keeps the order otherwise).
            let mut list = CLIS;
            list.sort_by_key(|(id, ..)| !installed(id));
            // The one in use (a replay of the first run) before them all.
            let in_use = report.current().map(|b| b.provider.clone());
            let list = crate::current::ordered(
                list.to_vec(),
                &[(crate::current::Role::InUse, &|(id, ..): &(
                    &str,
                    &str,
                    &str,
                )| {
                    in_use.as_deref() == Some(*id) && installed(id)
                })],
            );
            for (id, label, tool) in list {
                options.push(
                    Opt::new(id, label)
                        .icon(brains::icon(id))
                        .describe(cli_card_text(lang, tool, presence(id))),
                );
                choices.push(BrainChoice {
                    provider: id.into(),
                    model: None,
                    effort: None,
                });
            }
            // The rest is folded under one card: API keys and the local model.
            let others = other_options(&report, lang);
            options.push(
                Opt::new(OTHERS, tr!(lang, choose_brain::OTHER_OPTIONS))
                    .icon("plus")
                    .describe(tr!(lang, choose_brain::A_PROVIDER_S_API_KEY)),
            );
            let mut step = Step::new(
                "setup-provider",
                title.clone(),
                title,
                Expect::Choice {
                    options: options.clone(),
                },
            );
            // The setup's first screen: nothing is behind it, so it offers
            // no Back (which also keeps the stage's back arrow off).
            step.can_back = false;
            let mut cards = options;
            for o in others {
                choices.push(BrainChoice {
                    provider: o.id.clone(),
                    model: None,
                    effort: None,
                });
                cards.push(o);
            }
            return Self {
                list_step: Some(step.clone()),
                setup,
                setup_state: Setup::Idle,
                installed_note: None,
                host,
                report,
                choices,
                step,
                result: None,
                term: None,
                term_status: new_term_status(),
                no_terminal: false,
                wanted_effort: None,
                list: Cards::default(),
                cards,
                lang,
            };
        }
        let mut step = Step::new(
            "brain",
            tr!(lang, choose_brain::LIST_TITLE),
            brains::current_line(lang, &report),
            Expect::Choice { options: vec![] },
        );
        // A row or a control switches at once: OK only closes the list.
        step.can_finish = true;
        step.can_dismiss = true;
        let mut chooser = Self {
            setup,
            setup_state: Setup::Idle,
            list_step: None,
            installed_note: None,
            host,
            report,
            choices,
            step,
            result: None,
            term: None,
            term_status: new_term_status(),
            no_terminal: false,
            wanted_effort: None,
            list: Cards::default(),
            cards: options,
            lang,
        };
        // Unfolded: the card of the provider asked for, else the one in
        // use. The cards are known once drawn.
        chooser.show_cards();
        chooser.list.open = only
            .and_then(|id| chooser.card_of(id))
            .or_else(|| chooser.card_in_use());
        chooser.show_cards();
        chooser
    }

    /// The card that holds `provider`.
    fn card_of(&self, provider: &str) -> Option<String> {
        self.list
            .cards
            .iter()
            .find(|(_, members)| members.iter().any(|p| p == provider))
            .map(|(card, _)| card.clone())
    }

    fn card_in_use(&self) -> Option<String> {
        let brain = self.list.in_use.as_ref()?;
        self.card_of(&brain.provider)
    }

    fn show_cards(&mut self) {
        self.list
            .draw(&mut self.step, &self.report, self.lang, false);
    }
}

impl Cards {
    pub(super) fn for_project(report: &BrainsReport) -> Self {
        let open = arrange(&report.clone().current_first())
            .into_iter()
            .find(|c| c.current)
            .map(|c| c.id);
        Self {
            open,
            ..Default::default()
        }
    }

    pub(super) fn navigate(&mut self, a: &str) -> bool {
        let card = |prefix: &str| {
            a.strip_prefix(prefix)
                .filter(|c| self.cards.iter().any(|(k, _)| k == c))
                .map(String::from)
        };
        let (opened, folded, more) = (card(OPEN_ACTION), card(FOLD_ACTION), card(MORE_ACTION));
        if let Some(card) = opened {
            self.open = Some(card);
        } else if let Some(card) = folded {
            if self.open.as_ref() == Some(&card) {
                self.open = None;
            }
        } else if let Some(card) = more {
            if !self.revealed.contains(&card) {
                self.revealed.push(card);
            }
        } else {
            return false;
        }
        true
    }

    /// Draws the list from the report: one card per provider, the one in
    /// use first, then the providers ready to use, then those to set up,
    /// each group in the providers' declared order (`crate::current`, the
    /// grouped rule: the groups are the two states, their items the
    /// cards). The providers reached with a key that have none yet share
    /// one card. Only the open card has rows: its models, the one in use
    /// chosen, the earlier versions behind "show older" (the one in use
    /// always shown), or the one action of a provider to set up. The card
    /// in use holds the controls of its model: its variants, its effort.
    pub(super) fn draw(
        &mut self,
        step: &mut Step,
        report: &BrainsReport,
        lang: Lang,
        project: bool,
    ) {
        use brains::Access;
        let shown = report.clone().current_first();
        let arranged = arrange(&shown);
        if !self
            .open
            .as_ref()
            .is_some_and(|open| arranged.iter().any(|c| &c.id == open))
        {
            self.open = None;
        }

        let recommended = tr!(lang, choose_brain::RECOMMENDED_FOR_CONVERSATION);
        let mut groups = Vec::new();
        let mut order = Vec::new();
        let mut rows: Vec<Row> = Vec::new();
        let mut inside = Vec::new();
        let mut chosen = None;
        let mut brain_in_use = None;
        for card in arranged {
            let section = if card.ready {
                tr!(lang, choose_brain::GROUP_READY)
            } else {
                tr!(lang, choose_brain::GROUP_TO_SET_UP)
            };
            let current = card.current;
            let (id, members) = (card.id, card.members);
            let open = self.open.as_deref() == Some(id.as_str());
            let revealed = self.revealed.contains(&id);
            order.push((
                id.clone(),
                members.iter().map(|b| b.provider.clone()).collect(),
            ));
            let mut group;
            if let [b] = members.as_slice() {
                group = super::OptGroup::new(
                    id.clone(),
                    card_title(lang, b).chars().take(120).collect::<String>(),
                );
                group.icon = Some(brains::icon(&b.provider));
                let model = b.model(&b.model);
                let level = b
                    .effort
                    .as_deref()
                    .filter(|e| model.is_some_and(|m| m.efforts.iter().any(|l| l == e)));
                // Its line: how it is reached, then what it uses now,
                // or how many models it offers.
                let mut line = vec![card_access(lang, b)];
                if current {
                    let name = model
                        .and_then(|m| m.name.clone())
                        .unwrap_or_else(|| brains::spoken_model(&b.model));
                    if !name.is_empty() {
                        line.push(name);
                    }
                    if let Some(v) = model.and_then(|m| m.variants.iter().find(|v| v.id == b.model))
                    {
                        line.push(v.label.clone());
                    }
                    if let Some(e) = level {
                        line.push(tr!(
                            lang,
                            choose_brain::EFFORT_AT,
                            level = brains::effort_label(lang, e).to_lowercase()
                        ));
                    }
                    brain_in_use = Some(BrainChoice {
                        provider: b.provider.clone(),
                        model: model.map(|_| b.model.clone()),
                        effort: None,
                    });
                } else if b.access == Access::Subscription && b.models_from == "configured" {
                    // A program whose models were never listed: they
                    // come with its setup.
                    line.push(tr!(lang, choose_brain::MODELS_NOT_KNOWN_YET));
                } else if !b.models.is_empty() {
                    line.push(trn!(lang, choose_brain::MODELS_COUNT, b.models.len()));
                }
                group.subtitle = Some(line.join(" · ").chars().take(200).collect());
                if !current {
                    let (text, tone) = card_state(lang, b);
                    group.meta = Some(text.chars().take(200).collect());
                    group.tone = Some(tone);
                }
                // A provider to set up offers its one action (a local
                // model still to install is chosen by its model); one
                // on its program's default model offers that.
                let mut models: Vec<_> = b.models.iter().map(Some).collect();
                if b.model.is_empty() && b.ready() && !models.is_empty() {
                    models.insert(0, None);
                }
                let to_do = !b.ready() && b.access != Access::ThisComputer;
                if models.is_empty() || to_do {
                    models = vec![None];
                }
                group.actions = to_do;
                if open || project {
                    let (mut visible, mut hidden, mut older) = (0, 0, true);
                    for m in models.into_iter().take(CARD_ROWS_MAX) {
                        let name = m.and_then(|m| m.name.clone()).unwrap_or_else(|| {
                            brains::spoken_model(m.map_or(b.model.as_str(), |m| &m.id))
                        });
                        let label = if to_do {
                            tr!(lang, choose_brain::USE_PROVIDER, name = group.title)
                        } else if !name.is_empty() {
                            name
                        } else {
                            tr!(lang, choose_brain::DEFAULT_MODEL)
                        };
                        let used = current && m.is_none_or(|m| m.is(&b.model));
                        // What is the model's own: a local model's
                        // download size, why it cannot be chosen now;
                        // for a provider to set up, what is to do.
                        let mut facts = Vec::new();
                        if let Some(bytes) = m.and_then(|m| m.disk_bytes) {
                            facts.push(gigabytes(bytes, lang));
                        }
                        if let Some(why) = m.and_then(|m| m.unavailable.as_deref()) {
                            facts.push(why.to_owned());
                        }
                        if let Some(must) = b.user_must.as_deref().filter(|_| to_do) {
                            facts.push(must.to_owned());
                        }
                        let extra = !revealed
                            && !used
                            && (m.is_some_and(|m| m.earlier) || visible >= CARD_ROWS);
                        if extra {
                            hidden += 1;
                            older &= m.is_some_and(|m| m.earlier);
                        } else {
                            visible += 1;
                        }
                        let mut opt = Opt::new(
                            &row_id(&b.provider, m.map(|m| m.id.as_str())),
                            label.chars().take(120).collect::<String>(),
                        )
                        .group(id.clone())
                        // Said with its provider: a model's name may
                        // be another provider's too.
                        .aliases(&[&format!("{} {label}", b.name)])
                        .extra(extra);
                        if !facts.is_empty() {
                            opt = opt
                                .describe(facts.join(" · ").chars().take(500).collect::<String>());
                        }
                        if m.is_some_and(|m| m.recommended) {
                            opt = opt.badge(recommended.chars().take(40).collect::<String>());
                        }
                        if open && used && !to_do {
                            chosen = Some(opt.id.clone());
                        }
                        rows.push(Row {
                            opt,
                            choice: BrainChoice {
                                provider: b.provider.clone(),
                                // The row in use keeps its variant.
                                model: match m {
                                    Some(_) if used => Some(b.model.clone()),
                                    m => m.map(|m| m.id.clone()),
                                },
                                effort: None,
                            },
                        });
                    }
                    if open && hidden > 0 {
                        group.more = Some(if older {
                            tr!(lang, choose_brain::SHOW_OLDER, count = hidden)
                        } else {
                            tr!(lang, choose_brain::SHOW_MORE, count = hidden)
                        });
                    }
                    // The controls of the model in use.
                    if let Some(m) = model.filter(|_| current && !project) {
                        if m.variants.len() > 1 {
                            inside.push(variant_control(lang, m, &b.model));
                        }
                        if m.efforts.len() > 1 {
                            inside.push(effort_control(lang, &m.efforts, level));
                        }
                    }
                }
            } else {
                // The providers reached with a key that have none yet:
                // each a row, with its own state and action.
                group = super::OptGroup::new(id.clone(), tr!(lang, choose_brain::ACCESS_API_KEY));
                group.icon = Some("key");
                group.actions = true;
                group.subtitle = Some(
                    members
                        .iter()
                        .map(|b| b.name.as_str())
                        .collect::<Vec<_>>()
                        .join(" · ")
                        .chars()
                        .take(200)
                        .collect(),
                );
                if let Some(first) = members.first() {
                    let (text, tone) = card_state(lang, first);
                    group.meta = Some(text);
                    group.tone = Some(tone);
                }
                if open || project {
                    for b in &members {
                        rows.push(Row {
                            opt: Opt::new(
                                &row_id(&b.provider, None),
                                b.name.chars().take(120).collect::<String>(),
                            )
                            .icon(brains::icon(&b.provider))
                            .describe(card_state(lang, b).0)
                            .group(id.clone()),
                            choice: BrainChoice {
                                provider: b.provider.clone(),
                                model: None,
                                effort: None,
                            },
                        });
                    }
                }
            }
            group.current = current;
            group.open = open;
            group.section = (!current).then(|| section.clone());
            groups.push(group);
        }
        step.groups = groups;
        step.accordion = true;
        step.chosen = chosen;
        step.question = Some(tr!(lang, choose_brain::MODEL));
        step.inside = inside;
        step.body = vec![
            Node::trusted("wf-sub", "text")
                .prop("text", tr!(lang, choose_brain::LIST_SUBTITLE))
                .prop("tone", "muted"),
        ];
        step.can_back = false;
        self.cards = order;
        self.rows = rows;
        self.in_use = brain_in_use;
        if !project {
            self.sync_options(step);
        }
    }

    pub(super) fn sync_options(&self, step: &mut Step) {
        step.expects = Expect::Choice {
            options: self
                .rows
                .iter()
                .filter(|r| r.opt.group == self.open)
                .map(|r| r.opt.clone())
                .collect(),
        };
    }
}

impl Chooser {
    /// The list after a change: the report read again, `provider`'s card
    /// unfolded.
    async fn show_changed(&mut self, provider: &str) -> Next {
        self.report = self.host.brains().await;
        self.show_cards();
        if let Some(card) = self.card_of(provider) {
            self.list.open = Some(card);
            self.show_cards();
        }
        Next::Show
    }

    /// An answer to the list: a card's header, its "show more" row, a
    /// control of the model in use, or a row. A row and a control switch
    /// through the host's one entry point and the list stays, drawn again
    /// from what is then in use.
    async fn list_answer(&mut self, input: Input) -> Result<Next, String> {
        match input {
            // OK: what was chosen is already in use; the list closes.
            Input::Action(a) if a == super::DONE_ACTION => {
                let in_use = self.list.in_use.clone();
                Ok(Next::Done(json!({
                    "status": "done",
                    "provider": in_use.as_ref().map(|b| b.provider.clone()),
                    "model": in_use.and_then(|b| b.model),
                })))
            }
            Input::Action(a) => {
                if !self.list.navigate(&a) {
                    let brain = self
                        .list
                        .in_use
                        .clone()
                        .ok_or_else(|| mt!(workflows::choose_brain::CHOOSE))?;
                    let key = crate::stage::scene::option_key;
                    let choice = if let Some(level) = a
                        .strip_prefix(EFFORT_ACTION)
                        .and_then(crate::stage::scene::option_unkey)
                    {
                        BrainChoice {
                            effort: Some(level),
                            ..brain
                        }
                    } else if let Some(variant) = a.strip_prefix(VARIANT_ACTION).and_then(|v| {
                        let b = self.report.get(&brain.provider)?;
                        let m = b.model(brain.model.as_deref()?)?;
                        m.variants.iter().find(|x| key(&x.id) == v)
                    }) {
                        BrainChoice {
                            model: Some(variant.id.clone()),
                            ..brain
                        }
                    } else {
                        return Err(mt!(workflows::choose_brain::CHOOSE));
                    };
                    let o = self
                        .host
                        .switch(&choice, SwitchOrigin::Direct)
                        .await
                        .map_err(|e| e.message)?;
                    return Ok(self.show_changed(&o.provider).await);
                }
                self.show_cards();
                Ok(Next::Show)
            }
            Input::Choice(id) => {
                let choice = self
                    .list
                    .rows
                    .iter()
                    .find(|r| r.opt.id == id)
                    .map(|r| r.choice.clone())
                    .ok_or("Unknown brain.")?;
                // The host rechecks readiness even when the list is old;
                // a provider to set up is refused with what is to do.
                let o = self
                    .host
                    .switch(&choice, SwitchOrigin::Direct)
                    .await
                    .map_err(|e| e.message)?;
                Ok(self.show_changed(&o.provider).await)
            }
            _ => Err(mt!(workflows::choose_brain::CHOOSE)),
        }
    }

    /// What is said of the list, without the word that corrects ("actually").
    fn said(&self, text: &str) -> String {
        let lex = cs_lang::lexicon(self.lang);
        let normalized = crate::brains::normalise(text);
        lex.strip_start(w::ACTUALLY, &normalized)
            .filter(|t| !t.is_empty())
            .unwrap_or(normalized)
    }

    fn begin_setup(&mut self, choice: BrainChoice) -> Result<Next, String> {
        let card = self
            .cards
            .iter()
            .find(|c| c.id == choice.provider)
            .ok_or("Unknown provider.")?;
        // A sign-in left for another provider (named aloud) ends here.
        if matches!(self.setup_state, Setup::SigningIn(..) | Setup::Terminal(..)) {
            self.host.sign_in_stop();
            self.term = None;
            // Its screen and controls go with it.
            self.step.body.clear();
            self.step.after.clear();
        }
        self.step.notice = None;
        self.step.expects = Expect::Progress {
            label: tr!(self.lang, choose_brain::SETTING_UP, name = card.label),
        };
        self.setup_state = Setup::Checking(choice);
        Ok(Next::Show)
    }

    fn card_label(&self, choice: &BrainChoice) -> String {
        self.cards
            .iter()
            .find(|c| c.id == choice.provider)
            .map_or_else(|| choice.provider.clone(), |c| c.label.clone())
    }

    /// Back to the provider cards, with `notice`.
    fn show_list(&mut self, notice: Option<String>) -> Next {
        self.setup_state = Setup::Idle;
        if let Some(step) = &self.list_step {
            self.step = step.clone();
        }
        self.step.notice = notice;
        Next::Show
    }

    fn working(&mut self, label: String, state: Setup) -> Next {
        self.step.notice = None;
        self.step.body.clear();
        self.step.after.clear();
        self.step.cancellable = false;
        self.step.expects = Expect::Progress { label };
        self.setup_state = state;
        Next::Show
    }

    /// "Let Clone Studio install it?": the exact command and the official
    /// URL, on the trusted confirm. Its box ticked and "Yes, install"
    /// clicked is the only way to the installation; "No" is a decline that
    /// leads to the manual commands, not the end of the workflow.
    fn confirm_step(&self, install: &CliInstall, plan: &CliInstallPlan) -> Step {
        let lang = self.lang;
        let name = &install.name;
        let question = tr!(lang, choose_brain::WOULD_YOU_LIKE_CLONE_STUDIO, name = name);
        let say = match &install.stale {
            Some(s) => format!(
                "{} {}",
                stale_sentence(lang, name, s),
                tr!(lang, choose_brain::INSTALL_CURRENT)
            ),
            None => {
                tr!(lang, choose_brain::IS_NOT_INSTALLED_ON_THIS, name = name)
            }
        };
        let (confirm_label, alt_label) = match &install.alt_plan {
            Some(alt) if alt.method == "Homebrew" => (
                tr!(lang, choose_brain::YES_INSTALL_STANDARD),
                Some(tr!(lang, choose_brain::YES_INSTALL_HOMEBREW)),
            ),
            Some(alt) => (
                tr!(lang, choose_brain::YES_INSTALL_STANDARD),
                Some(method_name(lang, &alt.method)),
            ),
            None => (tr!(lang, choose_brain::YES_INSTALL), None),
        };
        let mut step = Step::new(
            "install-cli",
            format!("{} {name}", tr!(lang, choose_brain::INSTALL)),
            say,
            Expect::Confirm {
                title: question,
                check: tr!(lang, choose_brain::I_HAVE_READ_THE_COMMAND),
                confirm: confirm_label,
                cancel: tr!(lang, choose_brain::NO_I_WILL_DO_IT),
                decline: true,
                alt: alt_label,
            },
        );
        step.can_back = true;
        step.notice = install
            .stale
            .as_ref()
            .map(|s| stale_sentence(lang, name, s));
        let text = |id: &str, s: String| Node::trusted(id, "text").prop("text", s);
        let mono = |id: &str, s: &str| {
            Node::trusted(id, "text")
                .prop("text", s.to_string())
                .prop("mono", true)
        };
        step.body.push(text(
            "install-method",
            format!(
                "{} {}",
                tr!(lang, choose_brain::METHOD),
                method_name(lang, &plan.method)
            ),
        ));
        if let Some(url) = &plan.download {
            step.body.push(text(
                "install-download-label",
                tr!(lang, choose_brain::DOWNLOADED_FIRST_FROM_THE_OFFICIAL),
            ));
            step.body.push(mono("install-download", url));
        }
        if let Some(unpack) = &plan.unpack {
            step.body.push(text(
                "install-unpack-label",
                tr!(lang, choose_brain::THEN_EXTRACTED_INTO, file = unpack.file),
            ));
            step.body.push(mono("install-unpack", &unpack.into));
            step.body.push(text(
                "install-path",
                tr!(lang, choose_brain::ADDED_TO_USER_PATH),
            ));
        } else {
            step.body.push(text(
                "install-command-label",
                tr!(lang, choose_brain::THEN_RUN),
            ));
            step.body.push(mono("install-command", &plan.command));
        }
        if let Some(alt) = &install.alt_plan {
            step.body.push(text(
                "install-alt-label",
                tr!(
                    lang,
                    choose_brain::OR_WITH_METHOD,
                    method = method_name(lang, &alt.method)
                ),
            ));
            step.body.push(mono("install-alt-command", &alt.command));
        }
        if !plan.skipped.is_empty() {
            step.body.push(
                text(
                    "install-skipped",
                    format!(
                        "{} {}",
                        tr!(lang, choose_brain::NOT_USED),
                        plan.skipped.join("; ")
                    ),
                )
                .prop("tone", "muted"),
            );
        }
        step.body.push(
            text(
                "install-notes",
                format!(
                    "{} {}",
                    tr!(lang, choose_brain::NO_SUDO_FOR_YOUR_ACCOUNT),
                    plan.docs
                ),
            )
            .prop("tone", "muted"),
        );
        step
    }

    /// "Install it yourself": every OS's commands from the vendor's table
    /// (this computer's first), each with Copy, then the sign-in command;
    /// a terminal, the vendor's page, and "Done, check".
    fn manual_step(&self, install: &CliInstall, notice: Option<String>) -> Step {
        let lang = self.lang;
        let name = &install.name;
        let m = &install.manual;
        let say = match &m.sign_in {
            Some(cmd) => tr!(
                lang,
                choose_brain::MANUAL_SAY_SIGN_IN,
                name = name,
                cmd = cmd
            ),
            None => tr!(lang, choose_brain::MANUAL_SAY, name = name),
        };
        let mut options = vec![
            Opt::new("check", tr!(lang, choose_brain::DONE_CHECK)).said(lang, w::CHECK),
            Opt::new("open-terminal", tr!(lang, choose_brain::OPEN_A_TERMINAL))
                .said(lang, w::TERMINAL),
            Opt::new("open-docs", tr!(lang, choose_brain::OPEN_THE_INSTALL_PAGE)),
        ];
        if install.plan.is_ok() {
            options.push(Opt::new(
                "install",
                tr!(lang, choose_brain::LET_CLONE_STUDIO_INSTALL_IT),
            ));
        }
        let mut step = Step::new(
            "install-manual",
            tr!(lang, choose_brain::INSTALL_YOURSELF, name = name),
            say,
            Expect::Choice { options },
        );
        step.can_back = true;
        // Its check can lead to the program's own sign-in screen.
        step.by_user = true;
        step.notice = notice;
        let text = |id: String, s: String| Node::trusted(&id, "text").prop("text", s);
        let command = |id: String, s: &str| {
            Node::trusted(&id, "text")
                .prop("text", s.to_string())
                .prop("mono", true)
                .prop("copy", true)
        };
        if m.systems.iter().any(|s| !s.commands.is_empty()) {
            step.body.push(text(
                "manual-intro".into(),
                tr!(lang, choose_brain::RUN_ONE_OF_THESE_COMMANDS),
            ));
        }
        // One system (the host gives this computer's alone): no heading.
        let headed = m.systems.len() > 1;
        for (i, sys) in m.systems.iter().enumerate() {
            let os = if sys.this_computer {
                format!("{} ({})", sys.os, tr!(lang, choose_brain::THIS_COMPUTER))
            } else {
                sys.os.clone()
            };
            if headed {
                step.body.push(
                    Node::trusted(format!("manual-os-{i}"), "heading")
                        .prop("text", os)
                        .prop("level", 3),
                );
            }
            for (j, (method, line)) in sys.commands.iter().enumerate() {
                step.body.push(
                    text(format!("manual-{i}-{j}-method"), method_name(lang, method))
                        .prop("tone", "muted")
                        .prop("size", "sm"),
                );
                step.body.push(command(format!("manual-{i}-{j}"), line));
            }
        }
        if let Some(cmd) = &m.sign_in {
            step.body.push(text(
                "manual-sign-in-label".into(),
                tr!(lang, choose_brain::THEN_SIGN_IN_TO_YOUR),
            ));
            step.body.push(command("manual-sign-in".into(), cmd));
        }
        if let Some(cmd) = install.stale.as_ref().and_then(|s| s.uninstall.as_ref()) {
            step.body.push(text(
                "manual-uninstall-label".into(),
                tr!(lang, choose_brain::TO_REMOVE_THE_OLD_VERSION),
            ));
            step.body.push(command("manual-uninstall".into(), cmd));
        }
        step.body.push(
            text(
                "manual-docs".into(),
                format!("{} {}", tr!(lang, choose_brain::INSTALL_PAGE), m.docs),
            )
            .prop("tone", "muted"),
        );
        step
    }

    /// Why the program still cannot be used, after "Done, check" or an
    /// installation.
    fn still_missing(&self, install: &CliInstall) -> String {
        let lang = self.lang;
        match &install.stale {
            Some(s) => stale_sentence(lang, &install.name, s),
            None => {
                tr!(lang, choose_brain::STILL_MISSING, name = install.name)
            }
        }
    }

    fn show_manual(
        &mut self,
        choice: BrainChoice,
        install: Box<CliInstall>,
        notice: Option<String>,
    ) -> Next {
        self.step = self.manual_step(&install, notice);
        self.setup_state = Setup::Manual(choice, install);
        Next::Show
    }

    /// The program's own sign-in screen is the way: the host can show it
    /// and it did not fail in this run.
    fn mirrors(&self, s: &CliSignIn) -> bool {
        s.terminal && !self.no_terminal
    }

    /// Where a signed-out program leads: its own sign-in screen, started
    /// at once, when the host can show it (no step in between: the pick of
    /// the provider is the user's click or words, and every way here goes
    /// through one, see [`Step::by_user`] and [`Workflow::model_fills`]);
    /// else the vendor's methods when its program offers several, else the
    /// one way there is, both with a terminal on its command.
    fn show_sign_in(&mut self, choice: BrainChoice, s: CliSignIn, notice: Option<String>) -> Next {
        self.term = None;
        self.term_status = new_term_status();
        if self.mirrors(&s) {
            // The terminal's window at once, at the place and size it will
            // have, with why nothing is in it yet: the program's start and
            // its first screen take seconds.
            let label = if s.setup {
                tr!(self.lang, choose_brain::SETUP_STARTING, name = s.name)
            } else {
                tr!(self.lang, choose_brain::SIGN_IN_STARTING, name = s.name)
            };
            self.step = self.starting_step(&s, label);
            self.setup_state = Setup::StartTerminal(choice, s);
            return Next::Show;
        }
        if s.methods.len() > 1 {
            self.step = self.methods_step(&s, notice);
            self.setup_state = Setup::Methods(choice, s);
        } else {
            self.step = self.sign_in_step(&s, notice);
            self.setup_state = Setup::SignIn(choice, s);
        }
        Next::Show
    }

    /// The methods the vendor's own program offers, in its order and with
    /// its words (the host's table, never the program's live output),
    /// then a terminal on its sign-in command (shown, with Copy) and
    /// "Done, check": the step of a program whose own screen cannot be
    /// shown.
    fn methods_step(&self, s: &CliSignIn, notice: Option<String>) -> Step {
        let lang = self.lang;
        let mut options: Vec<Opt> = s
            .methods
            .iter()
            .map(|m| {
                let o = Opt::new(&m.id, m.label.clone());
                match m.way.clone() {
                    CliSignInWay::Terminal(command) => o.describe(command.clone()),
                    CliSignInWay::Here | CliSignInWay::Settings => o,
                }
            })
            .collect();
        // A method of the host's table keeps its id: ours are not added
        // over one.
        let free = |id: &str| !s.methods.iter().any(|m| m.id == id);
        if free(OPEN_TERMINAL) {
            options.push(
                Opt::new(OPEN_TERMINAL, tr!(lang, choose_brain::OPEN_A_TERMINAL))
                    .describe(s.command.clone())
                    .said(lang, w::TERMINAL),
            );
        }
        if free(CHECK) {
            options.push(Opt::new(CHECK, tr!(lang, choose_brain::DONE_CHECK)).said(lang, w::CHECK));
        }
        let mut step = Step::new(
            "sign-in-method",
            format!("{} {}", tr!(lang, choose_brain::SIGN_IN_TO), s.name),
            tr!(lang, choose_brain::SIGN_IN_METHOD_SAY, name = s.name),
            Expect::Choice { options },
        );
        step.can_back = true;
        // A method the host runs starts its program on the pick.
        step.by_user = true;
        step.body.push(
            Node::trusted("sign-in-command", "text")
                .prop("text", s.command.clone())
                .prop("mono", true)
                .prop("copy", true),
        );
        step.body.push(
            Node::trusted("sign-in-note", "text")
                .prop("text", tr!(lang, choose_brain::SIGN_IN_HAPPENS_IN_THE))
                .prop("tone", "muted"),
        );
        step.notice = notice;
        step
    }

    /// The method picked on [`Self::methods_step`]: the host's sign-in
    /// starts at once (the pick is the user's click), a terminal method
    /// shows its command, a key leads to the app's settings.
    fn pick_method(&mut self, choice: BrainChoice, s: CliSignIn, id: &str) -> Result<Next, String> {
        let Some(m) = s.methods.iter().find(|m| m.id == id).cloned() else {
            return Err(tr!(self.lang, choose_brain::CHOOSE_AN_ACTION_SHOWN));
        };
        match m.way.clone() {
            CliSignInWay::Settings => {
                self.host.open_settings();
                let notice = tr!(self.lang, choose_brain::AN_API_KEY_IS_ENTERED);
                Ok(self.show_sign_in(choice, s, Some(notice)))
            }
            CliSignInWay::Here => {
                let label = tr!(self.lang, choose_brain::SIGN_IN_STARTING, name = s.name);
                let next = self.working(label, Setup::StartSignIn(choice, s, m.id));
                self.step.cancellable = true;
                Ok(next)
            }
            CliSignInWay::Terminal(command) => {
                let one = CliSignIn {
                    command,
                    methods: vec![m],
                    ..s
                };
                self.step = self.sign_in_step(&one, None);
                self.setup_state = Setup::SignIn(choice, one);
                Ok(Next::Show)
            }
        }
    }

    fn sign_in_step(&self, s: &CliSignIn, notice: Option<String>) -> Step {
        let lang = self.lang;
        let now = tr!(lang, choose_brain::SIGN_IN_NOW);
        let mut options = vec![
            Opt::new(OPEN_TERMINAL, tr!(lang, choose_brain::OPEN_A_TERMINAL))
                .describe(s.command.clone())
                .said(lang, w::TERMINAL),
            Opt::new(CHECK, tr!(lang, choose_brain::DONE_CHECK)).said(lang, w::CHECK),
        ];
        // The step of a program whose own screen cannot be shown: "Sign in
        // now" is its one method, when the host runs it.
        let here = matches!(s.methods.as_slice(), [m] if m.way == CliSignInWay::Here);
        let say = if here {
            options.insert(0, Opt::new("sign-in-now", now.clone()));
            tr!(
                lang,
                choose_brain::SIGN_IN_NOW_SAY,
                name = s.name,
                button = now
            )
        } else {
            tr!(
                lang,
                choose_brain::SIGN_IN_SAY,
                name = s.name,
                command = s.command
            )
        };
        let mut step = Step::new(
            "sign-in",
            format!("{} {}", tr!(lang, choose_brain::SIGN_IN_TO), s.name),
            say,
            Expect::Choice { options },
        );
        step.can_back = true;
        // "Sign in now" starts the program.
        step.by_user = true;
        step.body.push(
            Node::trusted("sign-in-command", "text")
                .prop("text", s.command.clone())
                .prop("mono", true)
                .prop("copy", true),
        );
        step.body.push(
            Node::trusted("sign-in-note", "text")
                .prop("text", tr!(lang, choose_brain::SIGN_IN_HAPPENS_IN_THE))
                .prop("tone", "muted"),
        );
        step.notice = notice;
        step
    }

    /// The running sign-in as the host reads it: the link (the browser has
    /// it already; shown to copy when it did not open), the one-time code
    /// to type on the page, and, when the program waits for one, a field
    /// for the code the page gives. The field's value goes to the program
    /// and nowhere else: the step is answered on the page only
    /// (`sign-in-live` is refused to a model by the engine).
    fn live_step(&self, s: &CliSignIn, view: &CliSignInView, notice: Option<String>) -> Step {
        let lang = self.lang;
        let check = tr!(lang, choose_brain::DONE_CHECK);
        let expects = if view.wants_code {
            Expect::Form {
                fields: vec![Field::text(
                    "code",
                    tr!(lang, choose_brain::SIGN_IN_CODE_FIELD),
                )],
                submit: check.clone(),
            }
        } else {
            Expect::Choice {
                options: vec![Opt::new("check", check.clone()).said(lang, w::CHECK)],
            }
        };
        let mut step = Step::new(
            "sign-in-live",
            format!("{} {}", tr!(lang, choose_brain::SIGN_IN_TO), s.name),
            tr!(lang, choose_brain::SIGN_IN_LIVE_SAY, check = check),
            expects,
        );
        step.can_back = true;
        if view.wants_code {
            step.paste = vec!["code"];
        }
        if let Some(code) = &view.code {
            step.body.push(
                Node::trusted("sign-in-code-label", "text")
                    .prop("text", tr!(lang, choose_brain::SIGN_IN_ONE_TIME_CODE)),
            );
            step.body.push(
                Node::trusted("sign-in-code", "text")
                    .prop("text", code.clone())
                    .prop("mono", true)
                    .prop("copy", true),
            );
        }
        if let Some(link) = &view.link {
            step.body.push(
                Node::trusted("sign-in-link-label", "text")
                    .prop("text", tr!(lang, choose_brain::SIGN_IN_PAGE))
                    .prop("tone", "muted"),
            );
            step.body.push(
                Node::trusted("sign-in-link", "text")
                    .prop("text", link.clone())
                    .prop("mono", true)
                    .prop("copy", true),
            );
        }
        step.body.push(
            Node::trusted("sign-in-note", "text")
                .prop("text", tr!(lang, choose_brain::SIGN_IN_HAPPENS_IN_THE))
                .prop("tone", "muted"),
        );
        step.notice = notice;
        step
    }

    fn show_live(
        &mut self,
        choice: BrainChoice,
        s: CliSignIn,
        view: &CliSignInView,
        notice: Option<String>,
    ) -> Next {
        self.step = self.live_step(&s, view, notice);
        self.setup_state = Setup::SigningIn(choice, s);
        Next::Show
    }

    /// Starts the program's sign-in and waits for what it shows. Anything
    /// the host cannot read (no link, a link it does not know, a program
    /// that ends) stops it and leads back to the terminal way, said
    /// plainly.
    async fn start_sign_in(
        &mut self,
        ctx: &Ctx<'_>,
        choice: BrainChoice,
        s: CliSignIn,
        method: String,
    ) -> Next {
        if let Err(e) = self.host.sign_in_start(&choice, &method).await {
            return self.show_sign_in(choice, s, Some(e.message));
        }
        let mut seen: Option<CliSignInView> = None;
        for _ in 0..SIGN_IN_SHOWS_POLLS {
            if ctx.stop.is_cancelled() {
                self.host.sign_in_stop();
                let notice = tr!(self.lang, choose_brain::SIGN_IN_STOPPED);
                return self.show_sign_in(choice, s, Some(notice));
            }
            let Some(view) = self.host.sign_in_view(&choice).await else {
                break;
            };
            let settled = seen.as_ref() == Some(&view);
            let ended = !view.running;
            let shows = view.link.is_some() || view.refused_link;
            seen = Some(view);
            // Twice the same: the prompt that follows a link has arrived.
            if ended || (shows && settled) {
                break;
            }
            tokio::time::sleep(SIGN_IN_POLL).await;
        }
        match seen {
            Some(view) if view.running && view.link.is_some() => {
                self.show_live(choice, s, &view, None)
            }
            // Ended at once: signed in already, or nothing to show.
            Some(view) if !view.running => {
                self.host.sign_in_stop();
                match self.host.cli_check(&choice).await {
                    Ok(CliCheck::Ready) => self.configure(choice).await,
                    _ => {
                        let notice = tr!(
                            self.lang,
                            choose_brain::SIGN_IN_NOTHING_SHOWN,
                            name = s.name
                        );
                        self.show_sign_in(choice, s, Some(notice))
                    }
                }
            }
            other => {
                self.host.sign_in_stop();
                let notice = if other.is_some_and(|v| v.refused_link) {
                    tr!(self.lang, choose_brain::SIGN_IN_LINK_REFUSED, name = s.name)
                } else {
                    tr!(
                        self.lang,
                        choose_brain::SIGN_IN_NOTHING_SHOWN,
                        name = s.name
                    )
                };
                self.show_sign_in(choice, s, Some(notice))
            }
        }
    }

    /// The program's own screen could not be shown, or it closed without
    /// a sign-in: the vendor's methods from the table and a terminal on
    /// its command, for the rest of this run, saying so.
    fn fall_back(&mut self, choice: BrainChoice, s: CliSignIn, notice: String) -> Next {
        self.host.sign_in_stop();
        self.no_terminal = true;
        self.show_sign_in(choice, s, Some(notice))
    }

    /// The mirrored screen as a step: the program's rows in a terminal
    /// block that takes the keyboard (what the user types, presses or
    /// pastes there goes to the program as a terminal would send it; the
    /// link the host may open is a control in place), the note, and
    /// "Done, check". Nothing else: no key, choice or field of ours.
    ///
    /// Everything on it but our labels is the program's data: it is in
    /// the scene's trusted blocks only, never in the prompt, the notice or
    /// the answer's description (what the engine gives a model), and the
    /// step is `mirror`: the engine refuses a model's answer, values and
    /// presses there. The nodes keep their ids and order whatever the
    /// screen shows, so that a change is a patch.
    fn terminal_step(&self, s: &CliSignIn, view: &CliTerminalView, notice: Option<String>) -> Step {
        let lang = self.lang;
        let check = tr!(lang, choose_brain::DONE_CHECK);
        // A program's own setup is the same window; the user closes it
        // when done.
        let (title, say) = if s.setup {
            (
                tr!(lang, choose_brain::SETUP_TITLE, name = s.name),
                tr!(lang, choose_brain::SETUP_TERMINAL_SAY, name = s.name),
            )
        } else {
            (
                format!("{} {}", tr!(lang, choose_brain::SIGN_IN_TO), s.name),
                tr!(
                    lang,
                    choose_brain::SIGN_IN_TERMINAL_SAY,
                    name = s.name,
                    check = check
                ),
            )
        };
        let mut step = Step::new(
            "sign-in-terminal",
            title,
            say,
            Expect::Choice {
                options: vec![Opt::new(CHECK, check)],
            },
        );
        step.can_back = true;
        step.mirror = true;
        let crop = |t: &str, n: usize| t.chars().take(n).collect::<String>();
        let lines: Vec<String> = view
            .lines
            .iter()
            .take(TERMINAL_ROWS)
            .map(|l| crop(l, TERMINAL_COLS))
            .collect();
        // Where the link the host may open is written, inside the rows
        // shown: the page makes those cells the link's own control.
        let link: Vec<Value> = view
            .link_cells
            .iter()
            .filter(|_| view.link)
            .filter(|(row, col, len)| {
                lines.get(usize::from(*row)).is_some_and(|l| {
                    *len > 0 && usize::from(*col) + usize::from(*len) <= l.chars().count()
                })
            })
            .take(TERMINAL_LINK_ROWS)
            .map(|(row, col, len)| json!({"row": row, "col": col, "len": len}))
            .collect();
        let mut screen = Node::trusted("sign-in-screen", "terminal")
            .prop("styles", styles_json(&view.styles, &lines))
            .prop("lines", json!(lines))
            .prop("label", crop(&s.name, 200))
            .prop("interactive", true)
            .prop("close", tr!(lang, choose_brain::TERMINAL_CLOSE))
            .prop("link", link)
            .prop(
                "linkLabel",
                tr!(lang, choose_brain::SIGN_IN_TERMINAL_OPEN_PAGE),
            );
        // What scrolled off the top, the newest rows when a host gave more
        // than the block takes. Absent when there is none, so that a
        // screen that never scrolled is the same scene as before.
        let skip = view.history.len().saturating_sub(TERMINAL_HISTORY);
        let history: Vec<String> = view.history[skip..]
            .iter()
            .map(|l| crop(l, TERMINAL_COLS))
            .collect();
        if !history.is_empty() {
            let styles = view.history_styles.get(skip..).unwrap_or(&[]);
            screen = screen
                .prop("historyStyles", styles_json(styles, &history))
                .prop("history", json!(history));
        }
        if let Some((row, col)) = view
            .cursor
            .filter(|(r, c)| usize::from(*r) < TERMINAL_ROWS && usize::from(*c) < TERMINAL_COLS)
        {
            screen = screen.prop("cursor", json!({"row": row, "col": col}));
        }
        step.body.push(screen);
        // Under the terminal, nothing but the step's answer; a link the
        // app does not open is the one thing said there (the program's
        // screen shows the address, which nothing can press).
        if view.refused_link && !view.link {
            step.body.push(
                Node::trusted("sign-in-note", "text")
                    .prop(
                        "text",
                        tr!(
                            lang,
                            choose_brain::SIGN_IN_TERMINAL_LINK_NOT_OPENED,
                            name = s.name
                        ),
                    )
                    .prop("tone", "muted"),
            );
        }
        step.notice = notice;
        step
    }

    /// The mirrored screen's step while its program starts: the same
    /// window, empty, with a spinner and `label` in it (the block's
    /// `busy`), and the work as the step's progress (its Cancel where the
    /// step's answer will be). The window takes no input yet.
    fn starting_step(&self, s: &CliSignIn, label: String) -> Step {
        let mut step = self.terminal_step(s, &CliTerminalView::default(), None);
        step.body = vec![
            Node::trusted("sign-in-screen", "terminal")
                .prop("lines", json!([]))
                .prop("label", s.name.chars().take(200).collect::<String>())
                .prop("busy", label.chars().take(200).collect::<String>()),
        ];
        step.expects = Expect::Progress { label };
        step.cancellable = true;
        // Leaving is the progress's Cancel until the program is there.
        step.can_back = false;
        step
    }

    fn show_terminal(
        &mut self,
        choice: BrainChoice,
        s: CliSignIn,
        view: CliTerminalView,
        notice: Option<String>,
    ) -> Next {
        self.step = self.terminal_step(&s, &view, notice);
        self.term = Some(view);
        self.setup_state = Setup::Terminal(choice, s);
        Next::Show
    }

    /// Starts the program's own sign-in screen and waits for it to show
    /// something. No pseudo-terminal, a program that ends at once or one
    /// that shows nothing readable in time: the vendor's methods from the
    /// table, said plainly.
    async fn start_terminal(&mut self, ctx: &Ctx<'_>, choice: BrainChoice, s: CliSignIn) -> Next {
        let fallback = tr!(
            self.lang,
            choose_brain::SIGN_IN_TERMINAL_FALLBACK,
            name = s.name
        );
        if self.host.terminal_start(&choice).await.is_err() {
            return self.fall_back(choice, s, fallback);
        }
        // The runtime's clock: a test passes the wait at once.
        let deadline = tokio::time::Instant::now() + TERMINAL_SHOWS;
        let mut view: Option<CliTerminalView> = None;
        loop {
            if ctx.stop.is_cancelled() {
                // Stopped by the user while it started: back to the
                // cards (the sign-in step would start it again).
                self.host.sign_in_stop();
                let notice = tr!(self.lang, choose_brain::SIGN_IN_STOPPED);
                return self.show_list(Some(notice));
            }
            let seen = view.as_ref().map(|v| v.revision);
            view = self.host.terminal_view(&choice, seen, SIGN_IN_POLL).await;
            let settled = view.as_ref().is_none_or(|v| v.readable() || !v.running);
            if settled || tokio::time::Instant::now() >= deadline {
                break;
            }
            // A host that answers at once is not asked in a tight loop.
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        match view {
            Some(v) if v.running && v.readable() => self.show_terminal(choice, s, v, None),
            // Ended at once: signed in already, or not a screen to show.
            Some(v) if !v.running => {
                self.host.sign_in_stop();
                match self.host.cli_check(&choice).await {
                    Ok(CliCheck::Ready) => self.configure(choice).await,
                    _ => self.fall_back(choice, s, fallback),
                }
            }
            _ => self.fall_back(choice, s, fallback),
        }
    }

    /// The mirrored screen read again after a key or a text went to the
    /// program (it is given a moment to react).
    async fn reread(&mut self, choice: &BrainChoice) -> Option<CliTerminalView> {
        let seen = self.term.as_ref().map(|v| v.revision);
        self.host.terminal_view(choice, seen, TERMINAL_REACTS).await
    }

    /// What the user did on the mirrored terminal: it goes to the program
    /// and the step shows what it answers. Only a refusal the user can
    /// act on is said (the program is gone: the check runs).
    async fn terminal_input(&mut self, choice: BrainChoice, s: CliSignIn, typed: &Value) -> Next {
        let Some(input) = CliTerminalInput::from_event(typed) else {
            return Next::Show;
        };
        if input == CliTerminalInput::Close {
            // The window's close control: the program ends, and what it
            // left is checked as when it ends by itself.
            self.host.sign_in_stop();
            let label = tr!(self.lang, choose_brain::SIGN_IN_WAITING, name = s.name);
            return self.working(label, Setup::CheckTerminal(choice, s));
        }
        let (opens, sizes) = (
            input == CliTerminalInput::OpenLink,
            matches!(input, CliTerminalInput::Resize { .. }),
        );
        let notice = match self.host.terminal_send(&choice, input).await {
            Ok(()) if opens => Some(tr!(self.lang, choose_brain::SIGN_IN_TERMINAL_PAGE_OPENED)),
            Ok(()) => None,
            // A size the terminal did not take changes nothing to say.
            Err(_) if sizes => None,
            Err(e) => Some(e.message),
        };
        self.after_send(choice, s, notice).await
    }

    /// The step again, with what the screen shows now; a program that is
    /// gone is checked.
    async fn after_send(
        &mut self,
        choice: BrainChoice,
        s: CliSignIn,
        notice: Option<String>,
    ) -> Next {
        match self.reread(&choice).await.filter(|v| v.running) {
            Some(view) => self.show_terminal(choice, s, view, notice),
            None => {
                let label = tr!(self.lang, choose_brain::SIGN_IN_WAITING, name = s.name);
                self.working(label, Setup::CheckTerminal(choice, s))
            }
        }
    }

    /// "Done, check" on the mirrored screen, or the program ended by
    /// itself: the signed-in state is read. Signed in: the program is
    /// stopped and the brain set up. Not yet, the program running: its
    /// screen stays. Not yet and the program gone: the vendor's methods.
    async fn check_terminal(&mut self, choice: BrainChoice, s: CliSignIn) -> Next {
        let view = self
            .host
            .terminal_view(&choice, None, std::time::Duration::ZERO)
            .await
            .filter(|v| v.running);
        match self.host.cli_check(&choice).await {
            Ok(CliCheck::SignIn(now)) => match view {
                Some(v) => {
                    let notice = if s.setup {
                        tr!(self.lang, choose_brain::SETUP_NOT_YET)
                    } else {
                        tr!(self.lang, choose_brain::SIGN_IN_NOT_YET)
                    };
                    self.show_terminal(choice, s, v, Some(notice))
                }
                // A setup closed with nothing set up: back to the cards,
                // where choosing the program again opens it again.
                None if s.setup => {
                    self.host.sign_in_stop();
                    self.term = None;
                    let notice = tr!(
                        self.lang,
                        choose_brain::SETUP_TERMINAL_ENDED,
                        name = now.name
                    );
                    self.show_list(Some(notice))
                }
                None => {
                    let notice = tr!(
                        self.lang,
                        choose_brain::SIGN_IN_TERMINAL_ENDED,
                        name = now.name
                    );
                    self.fall_back(choice, now, notice)
                }
            },
            Ok(CliCheck::Install(install)) => {
                self.host.sign_in_stop();
                self.term = None;
                let notice = self.still_missing(&install);
                self.show_manual(choice, install, Some(notice))
            }
            Ok(CliCheck::Ready) => {
                self.host.sign_in_stop();
                self.term = None;
                self.configure(choice).await
            }
            Err(e) => {
                self.host.sign_in_stop();
                self.term = None;
                self.show_list(Some(e.message))
            }
        }
    }

    /// "Done, check" while a sign-in runs: the program is given a moment
    /// to finish (it ends by itself once signed in), then the state is
    /// read again. Still signed out with the program running: its step
    /// stays; otherwise the first sign-in step, with why.
    async fn check_sign_in(&mut self, choice: BrainChoice) -> Next {
        let mut view = self.host.sign_in_view(&choice).await;
        for _ in 0..SIGN_IN_ENDS_POLLS {
            if !view.as_ref().is_some_and(|v| v.running) {
                break;
            }
            tokio::time::sleep(SIGN_IN_POLL).await;
            view = self.host.sign_in_view(&choice).await;
        }
        match self.host.cli_check(&choice).await {
            Ok(CliCheck::SignIn(s)) => match view.filter(|v| v.running && v.link.is_some()) {
                Some(v) => {
                    let notice = tr!(self.lang, choose_brain::SIGN_IN_NOT_YET);
                    self.show_live(choice, s, &v, Some(notice))
                }
                None => {
                    self.host.sign_in_stop();
                    let notice = tr!(self.lang, choose_brain::NOT_SIGNED_IN_YET_FINISH);
                    self.show_sign_in(choice, s, Some(notice))
                }
            },
            Ok(CliCheck::Install(install)) => {
                self.host.sign_in_stop();
                let notice = self.still_missing(&install);
                self.show_manual(choice, install, Some(notice))
            }
            Ok(CliCheck::Ready) => {
                self.host.sign_in_stop();
                self.configure(choice).await
            }
            Err(e) => {
                self.host.sign_in_stop();
                self.show_list(Some(e.message))
            }
        }
    }

    /// Where the check left the program: set up, sign in, or install (the
    /// question when the app can install it, else the manual commands with
    /// why).
    async fn after_check(&mut self, choice: BrainChoice, check: CliCheck) -> Next {
        match check {
            CliCheck::Ready => self.configure(choice).await,
            CliCheck::SignIn(s) => self.show_sign_in(choice, s, None),
            CliCheck::Install(install) => match &install.plan {
                Ok(plan) => {
                    self.step = self.confirm_step(&install, plan);
                    self.setup_state = Setup::Confirm(choice, install);
                    Next::Show
                }
                Err(why) => {
                    let notice = tr!(self.lang, choose_brain::CANNOT_INSTALL_HERE, why = why);
                    let notice = match &install.stale {
                        Some(s) => {
                            format!("{} {notice}", stale_sentence(self.lang, &install.name, s))
                        }
                        None => notice,
                    };
                    self.show_manual(choice, install, Some(notice))
                }
            },
        }
    }

    async fn configure(&mut self, choice: BrainChoice) -> Next {
        self.setup_state = Setup::Idle;
        match self.host.configure(&choice).await {
            // A program the assistant cannot run as its brain yet: nothing
            // was chosen. Back to the cards with why, so that the choice
            // never looks made while the assistant stays on another brain.
            Ok(o) if o.status == "installed" => {
                self.installed_note = None;
                self.show_list(Some(o.say_now))
            }
            Ok(o) => {
                let say = self.installed_note.take();
                let done = json!({"status":o.status,"provider":o.provider,"model":o.model,
                    "say": say});
                match self.model_step(&o.provider, &o.model).await {
                    Some((step, current, level)) => {
                        self.step = step;
                        self.setup_state = Setup::Model(o.provider, current, level, done);
                        Next::Show
                    }
                    None => Next::Done(done),
                }
            }
            // A vendor's program that still cannot be set up: back to the
            // cards with why (choosing it again checks it again), never a
            // silent end.
            Err(e) if e.code == crate::ErrorCode::Failed || choice.provider.ends_with("-cli") => {
                self.show_list(Some(e.message))
            }
            Err(e) => Next::Done(json!({"status":"refused","say":e.message})),
        }
    }

    /// The folded options: API keys and the local model.
    fn others_step(&self) -> Step {
        let lang = self.lang;
        let options: Vec<Opt> = self
            .cards
            .iter()
            .filter(|c| !c.id.ends_with("-cli") && c.id != OTHERS)
            .cloned()
            .collect();
        let title = tr!(lang, choose_brain::OTHER_OPTIONS);
        let mut step = Step::new(
            "setup-others",
            title,
            tr!(lang, choose_brain::AN_API_KEY_IS_ENTERED),
            Expect::Choice { options },
        );
        step.can_back = true;
        step
    }

    /// The provider just set up, on its model recommended for conversation:
    /// its models one per line, to keep the one selected or take another,
    /// and under them the reasoning effort of the model selected, for a
    /// model that declares levels (`BrainModel::efforts`, the provider's
    /// own declaration; the control follows the selection and is absent
    /// for a model with fewer than two levels). Preselected: the level in
    /// use for the model in use, else the model's default, so Continue on
    /// what is in use changes nothing. `None` when there is nothing to
    /// choose: one model, without levels to choose among.
    ///
    /// Gives the step, the model in use and its level in use.
    async fn model_step(
        &mut self,
        provider: &str,
        model: &str,
    ) -> Option<(Step, String, Option<String>)> {
        let lang = self.lang;
        let report = self.host.brains().await;
        let b = report.get(provider)?;
        let mut models: Vec<_> = b
            .models
            .iter()
            .filter(|m| m.unavailable.is_none())
            .collect();
        if models.len() < 2 && !models.iter().any(|m| m.efforts.len() > 1) {
            return None;
        }
        // The recommended one first, the rest as the provider lists them;
        // the one in use (a replay) before them all (`crate::current`).
        models.sort_by_key(|m| !m.recommended);
        let models = crate::current::ordered(
            models,
            &[(
                crate::current::Role::InUse,
                &|m: &&crate::brains::BrainModel| m.current && b.current,
            )],
        );
        // A variant's id names its model.
        let stored = |id: &&str| !id.is_empty() && models.iter().any(|m| m.is(id));
        let variant_in_use = [model, b.model.as_str()].into_iter().find(stored);
        let current = variant_in_use
            .and_then(|id| models.iter().find(|m| m.is(id)))
            .map(|m| m.id.clone())
            .or_else(|| models.iter().find(|m| m.current).map(|m| m.id.clone()))
            .unwrap_or_else(|| models[0].id.clone());
        let key = crate::stage::scene::option_key;
        let options = models
            .iter()
            .map(|m| {
                let name = m
                    .name
                    .clone()
                    .unwrap_or_else(|| brains::spoken_model(&m.id));
                let mut opt = Opt::new(&key(&m.id), name);
                if m.recommended {
                    opt = opt.badge(
                        tr!(lang, choose_brain::RECOMMENDED_FOR_CONVERSATION)
                            .chars()
                            .take(40)
                            .collect::<String>(),
                    );
                }
                if m.current && b.current {
                    opt = opt.current(crate::current::Role::InUse);
                }
                opt
            })
            .collect();
        let mut fields = vec![
            Field::radio("model", tr!(lang, choose_brain::MODEL), options)
                .value(key(&current))
                .help(tr!(
                    lang,
                    choose_brain::THE_RECOMMENDED_MODEL_ANSWERS_QUICKLY
                )),
        ];
        // The variants of a model that has several, under the models: the
        // choice follows the model (absent for a model without variants),
        // on the variant in use, else the first listed.
        let mut variants: Vec<Opt> = Vec::new();
        let mut variant_scopes = Vec::new();
        for m in models.iter().filter(|m| m.variants.len() > 1) {
            for v in &m.variants {
                if !variants.iter().any(|o| o.id == key(&v.id)) {
                    variants.push(Opt::new(
                        &key(&v.id),
                        v.label.chars().take(120).collect::<String>(),
                    ));
                }
            }
            let shown = m
                .variants
                .iter()
                .find(|v| variant_in_use == Some(v.id.as_str()))
                .or(m.variants.first());
            variant_scopes.push(super::FieldScope {
                when: key(&m.id),
                options: m.variants.iter().map(|v| key(&v.id)).collect(),
                value: shown.map(|v| key(&v.id)),
            });
        }
        if !variant_scopes.is_empty() {
            fields.push(
                Field::radio("variant", tr!(lang, choose_brain::VARIANT), variants)
                    .follows("model", variant_scopes),
            );
        }
        // Each model's levels and the one shown chosen: the level asked
        // with the start when the model declares it, else the level in
        // use (the model in use), else the model's default, else the one
        // recommended with it.
        let wanted = self.wanted_effort.take();
        let mut in_use = None;
        let mut scopes = Vec::new();
        let mut levels: Vec<String> = Vec::new();
        for m in models.iter().filter(|m| !m.efforts.is_empty()) {
            let known = |e: &Option<String>| e.clone().filter(|e| m.efforts.contains(e));
            let mut level = known(&m.default_effort).or_else(|| known(&m.recommended_effort));
            if m.id == current {
                in_use = known(&b.effort);
                level = in_use.clone().or(level);
            }
            let shown = known(&wanted).or(level);
            for e in &m.efforts {
                if !levels.contains(e) {
                    levels.push(e.clone());
                }
            }
            scopes.push(super::FieldScope {
                when: key(&m.id),
                options: m.efforts.iter().map(|e| key(e)).collect(),
                value: shown.map(|e| key(&e)),
            });
        }
        if !scopes.is_empty() {
            // The track's order is the levels' own, lowest first.
            levels.sort_by_key(|l| {
                brains::EFFORT_LEVELS
                    .iter()
                    .position(|x| x == l)
                    .unwrap_or(usize::MAX)
            });
            let mut effort = Field::steps(
                "effort",
                tr!(lang, choose_brain::EFFORT),
                effort_options(lang, &levels),
            );
            if let Some(v) = scopes
                .iter()
                .find(|s| s.when == key(&current))
                .and_then(|s| s.value.clone())
            {
                effort = effort.value(v);
            }
            fields.push(effort.follows("model", scopes));
        }
        let mut step = Step::new(
            "setup-model",
            tr!(lang, choose_brain::MODEL_TITLE, name = b.name),
            tr!(lang, choose_brain::MODEL_SAY, name = b.name),
            Expect::Form {
                fields,
                submit: tr!(lang, choose_brain::CONTINUE),
            },
        );
        step.can_back = false;
        Some((step, current, in_use))
    }

    /// One provider's setup, step by step (see [`Setup`]).
    async fn setup_progress(&mut self, ctx: &Ctx<'_>) -> Next {
        match std::mem::replace(&mut self.setup_state, Setup::Idle) {
            Setup::Checking(choice) => match self.host.cli_check(&choice).await {
                Ok(check) => self.after_check(choice, check).await,
                Err(e) => self.show_list(Some(e.message)),
            },
            Setup::Installing(choice, install, method) => {
                let base = self.card_label(&choice);
                let base = tr!(self.lang, choose_brain::INSTALLING, name = base);
                let shown = std::sync::Mutex::new((
                    self.step.clone(),
                    std::time::Instant::now() - std::time::Duration::from_secs(1),
                ));
                let stage = ctx.stage.clone();
                let lang = self.lang;
                let on_line = move |line: &str| {
                    let mut g = shown.lock().unwrap_or_else(|e| e.into_inner());
                    if g.1.elapsed() < std::time::Duration::from_millis(250) {
                        return;
                    }
                    g.1 = std::time::Instant::now();
                    g.0.expects = Expect::Progress {
                        label: format!("{base} {}", line.chars().take(160).collect::<String>()),
                    };
                    stage.show_host(super::render(&g.0, lang), Some(g.0.title.clone()));
                };
                match self
                    .host
                    .install_cli(&choice, method.as_deref(), &on_line, &ctx.stop)
                    .await
                {
                    Ok(note) => {
                        self.step.cancellable = false;
                        match self.host.cli_check(&choice).await {
                            Ok(CliCheck::Install(now)) => {
                                // Installed, yet still not usable: say what
                                // is wrong and offer the manual way.
                                let notice = format!("{note} {}", self.still_missing(&now));
                                self.show_manual(choice, now, Some(notice))
                            }
                            Ok(check) => {
                                self.installed_note = Some(note);
                                self.after_check(choice, check).await
                            }
                            Err(e) => self.show_manual(choice, install, Some(e.message)),
                        }
                    }
                    Err(e) => {
                        let notice = if ctx.stop.is_cancelled() {
                            tr!(lang, choose_brain::INSTALLATION_CANCELLED)
                        } else {
                            e.message
                        };
                        self.show_manual(choice, install, Some(notice))
                    }
                }
            }
            Setup::StartSignIn(choice, s, method) => {
                self.start_sign_in(ctx, choice, s, method).await
            }
            Setup::CheckSignIn(choice) => self.check_sign_in(choice).await,
            Setup::StartTerminal(choice, s) => self.start_terminal(ctx, choice, s).await,
            Setup::CheckTerminal(choice, s) => self.check_terminal(choice, s).await,

            Setup::CheckManual(choice, install) => match self.host.cli_check(&choice).await {
                Ok(CliCheck::Install(now)) => {
                    let notice = self.still_missing(&now);
                    self.show_manual(choice, now, Some(notice))
                }
                Ok(CliCheck::SignIn(s)) => {
                    let notice = tr!(self.lang, choose_brain::STILL_SIGN_IN, name = s.name);
                    self.show_sign_in(choice, s, Some(notice))
                }
                Ok(CliCheck::Ready) => self.configure(choice).await,
                Err(e) => self.show_manual(choice, install, Some(e.message)),
            },
            other => {
                self.setup_state = other;
                Next::Show
            }
        }
    }

    async fn setup_answer(&mut self, input: Input) -> Result<Next, String> {
        match (self.setup_state.clone(), input) {
            (Setup::Confirm(choice, install), Input::Confirm(Some(_))) => {
                let label = tr!(self.lang, choose_brain::INSTALLING, name = install.name);
                self.step = Step::new(
                    "install-cli",
                    format!("{} {}", tr!(self.lang, choose_brain::INSTALL), install.name),
                    String::new(),
                    Expect::Progress {
                        label: label.clone(),
                    },
                );
                self.step.can_back = false;
                self.step.cancellable = true;
                self.setup_state = Setup::Installing(choice, install, None);
                Ok(Next::Show)
            }
            (Setup::Confirm(choice, install), Input::ConfirmAlt(Some(_))) => {
                let method = install.alt_plan.as_ref().map(|p| p.method.clone());
                let label = tr!(self.lang, choose_brain::INSTALLING, name = install.name);
                self.step = Step::new(
                    "install-cli",
                    format!("{} {}", tr!(self.lang, choose_brain::INSTALL), install.name),
                    String::new(),
                    Expect::Progress {
                        label: label.clone(),
                    },
                );
                self.step.can_back = false;
                self.step.cancellable = true;
                self.setup_state = Setup::Installing(choice, install, method);
                Ok(Next::Show)
            }
            (Setup::Confirm(..), Input::Confirm(None) | Input::ConfirmAlt(None)) => {
                Err(tr!(self.lang, choose_brain::TICK_THE_BOX_TO_CONFIRM))
            }
            (Setup::Confirm(choice, install), Input::Action(a)) if a == "decline" => {
                Ok(self.show_manual(choice, install, None))
            }
            (Setup::Manual(choice, install), Input::Choice(id)) => match id.as_str() {
                "check" => {
                    let label = tr!(self.lang, choose_brain::CHECKING);
                    Ok(self.working(label, Setup::CheckManual(choice, install)))
                }
                "open-terminal" => {
                    let notice = match self.host.open_terminal().await {
                        Ok(()) => tr!(self.lang, choose_brain::TERMINAL_OPENED_PASTE_A_COMMAND),
                        Err(e) => e.message,
                    };
                    Ok(self.show_manual(choice, install, Some(notice)))
                }
                "open-docs" => {
                    let notice = match self.host.open_install_page(&choice).await {
                        Ok(()) => tr!(self.lang, choose_brain::INSTALL_PAGE_OPENED_IN_YOUR),
                        Err(e) => e.message,
                    };
                    Ok(self.show_manual(choice, install, Some(notice)))
                }
                "install" => match &install.plan {
                    Ok(plan) => {
                        self.step = self.confirm_step(&install, plan);
                        self.setup_state = Setup::Confirm(choice, install);
                        Ok(Next::Show)
                    }
                    Err(why) => Err(why.clone()),
                },
                _ => Err(tr!(self.lang, choose_brain::CHOOSE_AN_ACTION_SHOWN)),
            },
            (Setup::Terminal(choice, s), Input::Action(a) | Input::Choice(a)) if a == CHECK => {
                let label = tr!(self.lang, choose_brain::SIGN_IN_WAITING, name = s.name);
                Ok(self.working(label, Setup::CheckTerminal(choice, s)))
            }
            (Setup::Terminal(choice, s), Input::Terminal(typed)) => {
                Ok(self.terminal_input(choice, s, &typed.0).await)
            }
            (Setup::SignIn(choice, s), Input::Choice(id)) if id == OPEN_TERMINAL => {
                // The command the step shows: its one method's when that
                // is one the user runs in a terminal, else the program's
                // sign-in command.
                let opened = match s.methods.first() {
                    Some(m) if matches!(m.way, CliSignInWay::Terminal(_)) => {
                        self.host.open_sign_in_method(&choice, &m.id).await
                    }
                    _ => self.host.open_sign_in(&choice).await,
                };
                let notice = match opened {
                    Ok(()) => tr!(self.lang, choose_brain::TERMINAL_OPENED_SIGN_IN_THEN),
                    Err(e) => e.message,
                };
                self.step = self.sign_in_step(&s, Some(notice));
                self.setup_state = Setup::SignIn(choice, s);
                Ok(Next::Show)
            }
            (Setup::SignIn(choice, _), Input::Choice(id)) if id == CHECK => {
                let label = tr!(self.lang, choose_brain::CHECKING);
                Ok(self.working(label, Setup::CheckSignIn(choice)))
            }
            // A method of the host's table first, whatever its id.
            (Setup::Methods(choice, s), Input::Choice(id))
                if s.methods.iter().any(|m| m.id == id) =>
            {
                self.pick_method(choice, s, &id)
            }
            (Setup::Methods(choice, _), Input::Choice(id)) if id == CHECK => {
                let label = tr!(self.lang, choose_brain::CHECKING);
                Ok(self.working(label, Setup::CheckSignIn(choice)))
            }
            (Setup::Methods(choice, s), Input::Choice(id)) if id == OPEN_TERMINAL => {
                // The program's sign-in command, as the step shows it.
                let notice = match self.host.open_sign_in(&choice).await {
                    Ok(()) => tr!(self.lang, choose_brain::TERMINAL_OPENED_SIGN_IN_THEN),
                    Err(e) => e.message,
                };
                self.step = self.methods_step(&s, Some(notice));
                self.setup_state = Setup::Methods(choice, s);
                Ok(Next::Show)
            }
            (Setup::Methods(choice, s), Input::Choice(id)) => self.pick_method(choice, s, &id),
            (Setup::SignIn(choice, s), Input::Choice(id))
                if id == "sign-in-now"
                    && matches!(s.methods.as_slice(), [m] if m.way == CliSignInWay::Here) =>
            {
                let label = tr!(self.lang, choose_brain::SIGN_IN_STARTING, name = s.name);
                let method = s.methods[0].id.clone();
                let next = self.working(label, Setup::StartSignIn(choice, s, method));
                self.step.cancellable = true;
                Ok(next)
            }
            (Setup::SigningIn(choice, s), Input::Choice(id)) if id == "check" => {
                let label = tr!(self.lang, choose_brain::SIGN_IN_WAITING, name = s.name);
                Ok(self.working(label, Setup::CheckSignIn(choice)))
            }
            (Setup::SigningIn(choice, s), Input::Form(values)) => {
                // The code the vendor's page gave, typed or pasted in the
                // step's field: handed to the program and dropped. Empty:
                // the page asked for none, only the check.
                let code = values.get("code").and_then(Value::as_str).unwrap_or("");
                if !code.trim().is_empty() {
                    self.host
                        .sign_in_code(&choice, code)
                        .await
                        .map_err(|e| e.message)?;
                }
                let label = tr!(self.lang, choose_brain::SIGN_IN_WAITING, name = s.name);
                Ok(self.working(label, Setup::CheckSignIn(choice)))
            }
            (Setup::Idle, Input::Choice(id)) if id == OTHERS => {
                self.step = self.others_step();
                self.setup_state = Setup::Others;
                Ok(Next::Show)
            }
            (Setup::Model(provider, current, level, mut done), Input::Form(values)) => {
                let said = |k: &str| {
                    values
                        .get(k)
                        .and_then(Value::as_str)
                        .and_then(crate::stage::scene::option_unkey)
                        .filter(|v| !v.is_empty())
                };
                let model = said("model").unwrap_or_else(|| current.clone());
                // A model in several variants is used as the one chosen
                // (a variant's id is a model id of the provider).
                let chosen = said("variant").unwrap_or_else(|| model.clone());
                // Absent for a model without levels to choose among.
                let effort = said("effort");
                // What is shown is what is in use only when the provider
                // has this model configured and the level is the one in
                // use: Continue then changes nothing. With no model
                // configured (the program's own default), another model
                // or another level, confirming records the choice shown,
                // so that it is the one displayed and used afterwards.
                let configured = done["model"].as_str().unwrap_or("") == chosen;
                if model == current && configured && (effort.is_none() || effort == level) {
                    return Ok(Next::Done(done));
                }
                let choice = BrainChoice {
                    provider: provider.clone(),
                    model: Some(chosen),
                    effort,
                };
                match self.host.switch(&choice, SwitchOrigin::Direct).await {
                    Ok(o) => {
                        done["model"] = o.model.into();
                        if let Some(e) = o.effort {
                            done["effort"] = e.into();
                        }
                        Ok(Next::Done(done))
                    }
                    // Still on what was in use: say why, keep the step.
                    Err(e) => {
                        self.setup_state = Setup::Model(provider, current, level, done);
                        Err(e.message)
                    }
                }
            }
            (Setup::Idle | Setup::Others, Input::Choice(id)) => {
                let choice = self
                    .choices
                    .iter()
                    .find(|choice| choice.provider == id)
                    .ok_or("Unknown provider.")?;
                self.begin_setup(choice.clone())
            }
            _ => Err(tr!(self.lang, choose_brain::ANSWER_THE_STEP_SHOWN)),
        }
    }

    async fn select(&self, choice: &BrainChoice) -> Next {
        // The host rechecks readiness even when the displayed list is old.
        let result = self.host.switch(choice, SwitchOrigin::Direct).await;
        match result {
            Ok(o) => Next::Done(json!({"status":o.status, "provider":o.provider, "model":o.model})),
            Err(e) => Next::Done(json!({"status":"refused", "say":e.message})),
        }
    }
}

#[async_trait]
impl Workflow for Chooser {
    fn step(&self) -> Step {
        let mut step = self.step.clone();
        // The setup has no Cancel button: its cards are where every step
        // returns to (Back), and leaving the setup is the host screen's
        // choice (the wizard's "No", another destination). A Cancel there
        // ended the workflow and left an empty stage. The install confirm
        // keeps its own decline, a running install its stop.
        if self.setup {
            step.can_cancel = false;
        }
        step
    }
    async fn answer(&mut self, _: &Ctx<'_>, input: Input) -> Result<Next, String> {
        if self.setup && self.setup_state != Setup::Idle {
            return self.setup_answer(input).await;
        }
        if !self.setup {
            return self.list_answer(input).await;
        }
        let Input::Choice(id) = input else {
            return Err(mt!(workflows::choose_brain::CHOOSE));
        };
        self.setup_answer(Input::Choice(id)).await
    }
    async fn progress(&mut self, ctx: &Ctx<'_>) -> Next {
        if self.setup && self.setup_state != Setup::Idle {
            return self.setup_progress(ctx).await;
        }
        self.result.take().unwrap_or(Next::Show)
    }
    fn back(&mut self) -> bool {
        if self.setup && self.setup_state != Setup::Idle {
            // Leaving a sign-in ends its program.
            if matches!(self.setup_state, Setup::SigningIn(..) | Setup::Terminal(..)) {
                self.host.sign_in_stop();
                self.term = None;
            }
            // Left without signing in: where that leaves the program,
            // when the host has something to say about it.
            let notice = match &self.setup_state {
                Setup::Methods(_, s)
                | Setup::SignIn(_, s)
                | Setup::SigningIn(_, s)
                | Setup::Terminal(_, s) => s.left.clone(),
                _ => None,
            };
            self.show_list(notice);
            return true;
        }
        false
    }
    async fn cleanup(&mut self, _: &Ctx<'_>) {
        // A sign-in still running when the workflow ends is stopped.
        self.host.sign_in_stop();
        self.term = None;
    }
    fn model_fills(&self) -> bool {
        // In the setup a value names the provider to set up, which can
        // start its program's own sign-in screen: the user's words or
        // click only (a model's answer to the cards is refused the same).
        !self.setup
    }
    fn watch(&self) -> Option<super::Watch> {
        let Setup::Terminal(choice, _) = &self.setup_state else {
            return None;
        };
        let (host, choice) = (self.host.clone(), choice.clone());
        let seen = self.term.as_ref().map(|v| v.revision);
        let status = self.term_status.clone();
        Some(Box::pin(async move {
            tokio::time::sleep(TERMINAL_REFRESH).await;
            // The vendor's status command, asked on a task of its own so
            // that neither a key nor the screen waits for it (it is a
            // process); signed in: the wait ends and `refresh` closes the
            // screen.
            use std::sync::atomic::Ordering::SeqCst;
            let asked = *status.asked.lock().unwrap_or_else(|e| e.into_inner());
            let due = TERMINAL_STATUS_EVERY.saturating_sub(asked.elapsed());
            if due.is_zero() && !status.asking.swap(true, SeqCst) {
                *status.asked.lock().unwrap_or_else(|e| e.into_inner()) =
                    tokio::time::Instant::now();
                let (host, choice, status) = (host.clone(), choice.clone(), status.clone());
                tokio::spawn(async move {
                    let yes = host.signed_in_now(&choice).await == Some(true);
                    status.asking.store(false, SeqCst);
                    if yes {
                        status.signed_in.store(true, SeqCst);
                        status.woke.notify_one();
                    }
                });
            }
            tokio::select! {
                _ = host.terminal_view(&choice, seen, TERMINAL_WATCH) => {}
                () = status.woke.notified() => {}
                () = tokio::time::sleep(due.max(TERMINAL_REFRESH)) => {}
            }
        }))
    }
    async fn refresh(&mut self, _: &Ctx<'_>) -> bool {
        let Setup::Terminal(choice, s) = self.setup_state.clone() else {
            return false;
        };
        if self
            .term_status
            .signed_in
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            // Signed in while the program still runs (it went on to its
            // own interface): what "Done, check" does, without a click.
            let label = tr!(self.lang, choose_brain::SIGN_IN_WAITING, name = s.name);
            self.working(label, Setup::CheckTerminal(choice, s));
            return true;
        }
        let view = self
            .host
            .terminal_view(&choice, None, std::time::Duration::ZERO)
            .await;
        match view.filter(|v| v.running) {
            Some(v) if self.term.as_ref() == Some(&v) => false,
            Some(v) => {
                // The notice of the last press stays until the next one.
                let notice = self.step.notice.clone();
                self.show_terminal(choice, s, v, notice);
                true
            }
            // The program ended by itself (signed in, or closed): the
            // check runs without a click.
            None => {
                let label = tr!(self.lang, choose_brain::SIGN_IN_WAITING, name = s.name);
                self.working(label, Setup::CheckTerminal(choice, s));
                true
            }
        }
    }
    fn spoken_values(&self, text: &str) -> Option<Map<String, Value>> {
        let lex = cs_lang::lexicon(self.lang);
        let target = self.said(text);
        if self.setup {
            let id = [
                (w::provider::AGY, "agy-cli"),
                (w::provider::CLAUDE, "claude-cli"),
                (w::provider::CODEX, "codex-cli"),
                (w::provider::OPENCODE, "opencode-cli"),
                (w::provider::GROK, "grok-cli"),
                (w::provider::COPILOT, "copilot-cli"),
                (w::provider::LOCAL, "local"),
            ]
            .into_iter()
            .find(|(c, _)| lex.is(*c, &target))?
            .1;
            return Some(json!({"provider":id}).as_object()?.clone());
        }
        // A provider named alone unfolds its card (`spoken_answer`): the
        // spoken form of a press on its header, not a switch.
        if brains::provider_of(self.lang, &target).is_some_and(|p| self.card_of(p).is_some()) {
            return None;
        }
        let Target::One(choice) = brains::match_target(self.lang, &target, &self.report)? else {
            return None;
        };
        serde_json::to_value(choice).ok()?.as_object().cloned()
    }
    fn spoken_answer(
        &self,
        step: &Step,
        text: &str,
        lang: cs_lang::Lang,
    ) -> Option<super::voice::Spoken> {
        // The mirrored screen's controls press another program's keys:
        // a click only. Speech still goes back or cancels.
        if matches!(self.setup_state, Setup::Terminal(..)) {
            return super::voice::match_spoken(step, text, lang)
                .filter(|s| !matches!(s, super::voice::Spoken::Input(_)));
        }
        if self.setup && self.setup_state != Setup::Idle {
            return super::voice::match_spoken(step, text, lang);
        }
        let press =
            |card: &str| super::voice::Spoken::Input(Input::Action(format!("{OPEN_ACTION}{card}")));
        if let Some(card) =
            brains::provider_of(lang, &self.said(text)).and_then(|p| self.card_of(p))
        {
            return Some(press(&card));
        }
        // An ordinal counts what the open card shows, in its order; with
        // every card folded it counts the cards.
        if self.list.open.is_none() {
            let i = super::voice::ordinal(lang, text, self.list.cards.len())?;
            return Some(press(&self.list.cards[i].0));
        }
        let shown: Vec<&Row> = self.list.rows.iter().filter(|r| !r.opt.extra).collect();
        let i = super::voice::ordinal(lang, text, shown.len())?;
        Some(super::voice::Spoken::Input(Input::Choice(
            shown[i].opt.id.clone(),
        )))
    }
    async fn fill(
        &mut self,
        _: &Ctx<'_>,
        values: &Map<String, Value>,
    ) -> Result<Vec<String>, String> {
        let choice: BrainChoice =
            serde_json::from_value(Value::Object(values.clone())).map_err(|e| e.to_string())?;
        // The engine settles progress steps after filling named values.
        if self.setup {
            if !self.choices.contains(&choice) {
                return Err(mt!(workflows::choose_brain::CHOOSE_DISPLAYED));
            }
            self.begin_setup(choice)?;
            return Ok(values.keys().cloned().collect());
        }
        let result = self.select(&choice).await;
        self.result = Some(result);
        self.step.expects = Expect::Progress {
            label: String::new(),
        };
        Ok(values.keys().cloned().collect())
    }
}

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "choose_brain"
    }
    fn description(&self) -> String {
        mt!(workflows::choose_brain::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::choose_brain::ARGS)
    }
    fn params(&self) -> &'static [Param] {
        PARAMS
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let setup = args.get("setup").and_then(Value::as_bool).unwrap_or(false);
        // Setup reads it too: the other options' states and the local
        // model's memory need (cached lists only, nothing fetched).
        let report = self.brains.brains().await;
        let installed = if setup {
            self.brains.clis().await
        } else {
            Vec::new()
        };
        // The provider whose models are asked for ("show me the models of
        // <provider>"): its id, or one of its names.
        let only = args
            .get("provider")
            .and_then(Value::as_str)
            .and_then(|s| brains::provider_of(ctx.lang, s));
        let mut chooser = Chooser::with_installed(
            self.brains.clone(),
            report,
            ctx.lang,
            setup,
            &installed,
            only.filter(|_| !setup),
        );
        chooser.wanted_effort = args
            .get("effort")
            .and_then(Value::as_str)
            .and_then(brains::effort_of)
            .map(String::from);
        Ok(Box::new(chooser))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brains::tests::report;
    use crate::workflows::{IDLE_TIMEOUT, Origin, Workflows, fake::FakeHost};
    use crate::{ApiResult, SwitchOutcome, stage::Stage};

    #[derive(Default)]
    struct Host(std::sync::Mutex<Vec<BrainChoice>>);
    #[async_trait]
    impl BrainsHost for Host {
        async fn brains(&self) -> BrainsReport {
            report()
        }
        async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
            self.0.lock().unwrap().push(c.clone());
            Ok(SwitchOutcome {
                provider: c.provider.clone(),
                provider_name: c.provider.clone(),
                model: c.model.clone().unwrap_or_default(),
                effort: None,
                status: "scheduled".into(),
                say_now: String::new(),
            })
        }
        fn open_settings(&self) {}
    }

    #[tokio::test]
    async fn setup_shows_each_provider_once_and_accepts_a_spoken_choice_without_a_model() {
        let host = Arc::new(Host::default());
        let wf = Workflows::with(
            Stage::new("fr"),
            Arc::new(FakeHost::default()),
            vec![Arc::new(Def {
                brains: host.clone(),
            })],
            IDLE_TIMEOUT,
        );
        let args = json!({"setup": true}).as_object().unwrap().clone();
        let start = wf
            .start("choose_brain", &args, Origin::Voice)
            .await
            .unwrap();
        assert_eq!(start.view["step"]["id"], "setup-provider");
        let cards = start.view["step"]["expects"]["options"].as_array().unwrap();
        assert_eq!(
            cards
                .iter()
                .map(|c| c["label"].as_str().unwrap())
                .collect::<Vec<_>>(),
            [
                "Claude",
                "ChatGPT",
                "Antigravity",
                "opencode",
                "Grok",
                "GitHub Copilot",
                "Autres options"
            ]
        );
        assert!(cards.iter().all(|c| c["icon"].is_string()));
        // The local model is folded under "Autres options", still named aloud;
        // set up, it offers its models before the workflow ends.
        let local = wf.spoken("finalement en local").await.unwrap();
        assert_eq!(local.view["step"]["id"], "setup-model", "{}", local.view);
        wf.cancel(None).await.unwrap();
        wf.start("choose_brain", &args, Origin::Voice)
            .await
            .unwrap();
        // Codex has one model with one level: nothing to choose, no step.
        let codex = wf.spoken("Codex").await.unwrap();
        assert_ne!(codex.view["step"]["id"], "setup-model", "{}", codex.view);
        let choices = host.0.lock().unwrap();
        assert_eq!(choices[0].provider, "local");
        assert_eq!(choices[1].provider, "codex-cli");
    }

    /// A host whose report follows the switches it is asked for, as the
    /// app's does: a provider that is not ready is refused with what is to
    /// do.
    struct Live(
        std::sync::Mutex<BrainsReport>,
        std::sync::Mutex<Vec<BrainChoice>>,
    );
    impl Live {
        fn new(report: BrainsReport) -> Arc<Self> {
            Arc::new(Self(report.into(), Default::default()))
        }
        fn calls(&self) -> Vec<BrainChoice> {
            self.1.lock().unwrap().clone()
        }
    }
    #[async_trait]
    impl BrainsHost for Live {
        async fn brains(&self) -> BrainsReport {
            self.0.lock().unwrap().clone()
        }
        async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
            self.1.lock().unwrap().push(c.clone());
            let mut r = self.0.lock().unwrap();
            let ready = r.get(&c.provider).is_some_and(|b| b.ready());
            if !ready {
                return Err(crate::ApiError::unavailable("Add the key in Settings."));
            }
            for b in &mut r.brains {
                b.current = b.provider == c.provider;
                if b.current {
                    if let Some(m) = &c.model {
                        b.model = m.clone();
                    }
                    if c.effort.is_some() {
                        b.effort = c.effort.clone();
                    }
                    let model = b.model.clone();
                    for m in &mut b.models {
                        m.current = m.is(&model);
                    }
                }
            }
            let b = r.get(&c.provider).unwrap();
            Ok(SwitchOutcome {
                provider: b.provider.clone(),
                provider_name: b.name.clone(),
                model: b.model.clone(),
                effort: b.effort.clone(),
                status: "switched".into(),
                say_now: String::new(),
            })
        }
        fn open_settings(&self) {}
    }

    fn ctx<'a>(stage: &'a Arc<Stage>, host: &'a Arc<dyn super::super::WorkflowHost>) -> Ctx<'a> {
        Ctx {
            stage,
            host,
            lang: Lang::English,
            stop: Default::default(),
            detach: Default::default(),
        }
    }

    fn ids(c: &Chooser) -> Vec<&str> {
        c.step.groups.iter().map(|g| g.id.as_str()).collect()
    }

    fn labels(c: &Chooser) -> Vec<&str> {
        c.list.rows.iter().map(|r| r.opt.label.as_str()).collect()
    }

    fn open(c: &Chooser) -> Vec<&str> {
        c.step
            .groups
            .iter()
            .filter(|g| g.open)
            .map(|g| g.id.as_str())
            .collect()
    }

    #[test]
    fn the_cards_are_the_one_in_use_then_the_ready_then_those_to_set_up() {
        let c = Chooser::new(Arc::new(Host::default()), report(), Lang::English, false);
        // The provider in use, then the ready ones and those to set up,
        // each in the declared order.
        assert_eq!(
            ids(&c),
            [
                "claude-cli",
                "local",
                "openai",
                "google",
                "codex-cli",
                "anthropic"
            ]
        );
        let sections: Vec<Option<&str>> =
            c.step.groups.iter().map(|g| g.section.as_deref()).collect();
        assert_eq!(
            sections,
            [
                None,
                Some("Ready to use"),
                Some("Ready to use"),
                Some("Ready to use"),
                Some("Ready to use"),
                Some("To set up")
            ]
        );
        // Only the one in use is marked, and it is the card unfolded.
        assert!(c.step.groups[0].current);
        assert_eq!(c.step.groups.iter().filter(|g| g.current).count(), 1);
        assert_eq!(open(&c), ["claude-cli"]);
        assert!(c.step.groups.iter().all(|g| g.icon.is_some()));
        // Each card says how its provider is reached, so that a vendor's
        // program and its API are told apart; the local model is named
        // for what it means.
        let g = |id: &str| c.step.groups.iter().find(|g| g.id == id).unwrap();
        assert_eq!(g("claude-cli").title, "Claude Code");
        assert!(
            g("claude-cli")
                .subtitle
                .as_deref()
                .unwrap()
                .starts_with("With your Claude subscription · ")
        );
        assert_eq!(
            g("anthropic").subtitle.as_deref(),
            Some("With an API key · 1 model")
        );
        assert_eq!(g("local").title, "On this computer");
        assert_eq!(
            g("local").subtitle.as_deref(),
            Some("Local model, nothing is sent · 2 models")
        );
        assert_eq!(
            (g("local").meta.as_deref(), g("local").tone),
            (Some("Ready"), Some("ok"))
        );
        assert_eq!(
            (g("anthropic").meta.as_deref(), g("anthropic").tone),
            (Some("Key to add"), Some("warn"))
        );
        // The open card holds its models, the one in use chosen and first.
        assert_eq!(
            labels(&c),
            [
                "Claude Sonnet",
                "Claude Haiku",
                "Claude Opus",
                "Claude Fable"
            ]
        );
        assert_eq!(c.step.chosen.as_deref(), Some("claude-cli:sonnet"));
        // The page gets cards that fold, valid for the catalogue.
        let scene = super::super::render(&c.step(), Lang::English);
        crate::stage::scene::check_host_tree(&scene, &Default::default()).unwrap();
        let text = serde_json::to_value(&scene).unwrap().to_string();
        assert!(text.contains("\"layout\":\"accordion\"") && text.contains("\"open\":true"));
        assert!(text.contains("One is used at a time"));
    }

    #[tokio::test]
    async fn one_card_is_open_at_a_time() {
        let (stage, host) = ctx_parts();
        let ctx = ctx(&stage, &host);
        let h = Arc::new(Host::default());
        let mut c = Chooser::new(h.clone(), report(), Lang::English, false);
        let next = c
            .answer(&ctx, Input::Action("open-local".into()))
            .await
            .unwrap();
        assert_eq!(next, Next::Show);
        assert_eq!(open(&c), ["local"]);
        assert_eq!(labels(&c), ["Gemma 4 12B", "qwen3.5-9b-q4_k_m"]);
        // Nothing of another card is chosen in it, and the controls of
        // the model in use stay with its own card.
        assert_eq!(c.step.chosen, None);
        assert!(c.step.inside.is_empty());
        // Folded again: no card open, no row.
        c.answer(&ctx, Input::Action("fold-local".into()))
            .await
            .unwrap();
        assert!(open(&c).is_empty() && c.list.rows.is_empty());
        // A fold of a card that is not the open one changes nothing.
        c.answer(&ctx, Input::Action("open-codex-cli".into()))
            .await
            .unwrap();
        c.answer(&ctx, Input::Action("fold-local".into()))
            .await
            .unwrap();
        assert_eq!(open(&c), ["codex-cli"]);
        // Unfolding switches nothing.
        assert!(h.0.lock().unwrap().is_empty());
        // The page's own event is that action.
        let step = c.step();
        let press = |value: Value| {
            super::super::click_input(
                &step,
                crate::stage::session::Answer::Event {
                    id: "answer".into(),
                    name: crate::stage::protocol::EventName::Press,
                    value,
                },
                &stage,
            )
        };
        assert!(matches!(
            press(json!({"group": "local", "open": true})),
            super::super::Click::Input(Input::Action(a)) if a == "open-local"
        ));
        assert!(matches!(
            press(json!({"group": "local", "open": false})),
            super::super::Click::Input(Input::Action(a)) if a == "fold-local"
        ));
        assert!(matches!(
            press(json!({"more": "local"})),
            super::super::Click::Input(Input::Action(a)) if a == "more-local"
        ));
    }

    /// The four providers reached with a key, none set, beside a program
    /// in use.
    fn keyless() -> BrainsReport {
        let mut r = report();
        for b in &mut r.brains {
            if b.access.keyed() {
                b.state = "needs_key".into();
            }
        }
        let custom =
            crate::brains::tests::entry("custom", "Custom endpoint", "needs_endpoint", vec![]);
        r.brains.insert(4, custom);
        r
    }

    /// The window's Models screen gets the stage's cards: the same ones,
    /// in the same order and groups, with what it needs to draw them.
    #[test]
    fn the_window_gets_the_cards_of_the_stage() {
        for r in [report(), keyless()] {
            let c = Chooser::new(Arc::new(Host::default()), r.clone(), Lang::English, false);
            let views = card_views(r);
            let got: Vec<&str> = views.iter().map(|v| v.id.as_str()).collect();
            assert_eq!(got, ids(&c));
            for (v, g) in views.iter().zip(&c.step.groups) {
                assert_eq!(v.current, g.current, "{}", v.id);
                let section = g.section.as_deref().unwrap_or("Ready to use");
                assert_eq!(v.ready, section == "Ready to use", "{}", v.id);
            }
        }
        let views = card_views(keyless());
        let keys = views.iter().find(|v| v.id == KEYS_CARD).unwrap();
        assert_eq!(keys.providers.len(), 4);
        assert!(!keys.ready);
        let claude = &views[0].providers[0];
        assert_eq!(claude.provider, "claude-cli");
        assert_eq!(claude.title.as_deref(), Some("Claude Code"));
        assert_eq!(claude.account.as_deref(), Some("Claude"));
        // The model in use first, as on the stage.
        let names: Vec<&str> = claude.models.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Claude Sonnet",
                "Claude Haiku",
                "Claude Opus",
                "Claude Fable"
            ]
        );
        assert!(claude.models[0].current);
        let local = views.iter().find(|v| v.id == "local").unwrap();
        assert_eq!(local.providers[0].title, None);
        assert_eq!(local.providers[0].account, None);
        let json = serde_json::to_value(&views[0]).unwrap();
        assert!(json["providers"][0]["modelId"].is_string(), "{json}");
        assert_eq!(json["providers"][0]["access"], "subscription");
    }

    #[tokio::test]
    async fn the_key_providers_share_one_card_until_one_has_a_key() {
        let (stage, host) = ctx_parts();
        let ctx = ctx(&stage, &host);
        let h = Live::new(keyless());
        let mut c = Chooser::new(h.clone(), keyless(), Lang::English, false);
        assert_eq!(ids(&c), ["claude-cli", "local", "codex-cli", "api-key"]);
        let card = c.step.groups.last().unwrap().clone();
        assert_eq!(card.title, "With an API key");
        assert_eq!(card.section.as_deref(), Some("To set up"));
        assert_eq!(card.icon, Some("key"));
        assert!(card.actions);
        assert_eq!(
            card.subtitle.as_deref(),
            Some("Claude (Anthropic) · ChatGPT (OpenAI) · Google (Gemini) · Custom endpoint")
        );
        // Unfolded: the four, each with its own state and action.
        c.answer(&ctx, Input::Action("open-api-key".into()))
            .await
            .unwrap();
        let rows: Vec<(&str, Option<&str>)> = c
            .list
            .rows
            .iter()
            .map(|r| (r.opt.label.as_str(), r.opt.description.as_deref()))
            .collect();
        assert_eq!(
            rows,
            [
                ("Claude (Anthropic)", Some("Key to add")),
                ("ChatGPT (OpenAI)", Some("Key to add")),
                ("Google (Gemini)", Some("Key to add")),
                ("Custom endpoint", Some("Address to give")),
            ]
        );
        let scene = super::super::render(&c.step(), Lang::English);
        crate::stage::scene::check_host_tree(&scene, &Default::default()).unwrap();
        // Its action is the host's entry point, which says what is to do;
        // the list stays.
        let id = c.list.rows[1].opt.id.clone();
        let refused = c.answer(&ctx, Input::Choice(id)).await.unwrap_err();
        assert_eq!(refused, "Add the key in Settings.");
        assert_eq!(h.calls()[0].provider, "openai");
        assert_eq!(open(&c), ["api-key"]);
        // One of them has a key: it is a card like any ready provider,
        // the others stay together.
        let mut r = keyless();
        r.brains
            .iter_mut()
            .find(|b| b.provider == "openai")
            .unwrap()
            .state = crate::brains::READY.into();
        let c = Chooser::new(h.clone(), r.clone(), Lang::English, false);
        assert_eq!(
            ids(&c),
            ["claude-cli", "local", "openai", "codex-cli", "api-key"]
        );
        let openai = c.step.groups.iter().find(|g| g.id == "openai").unwrap();
        assert_eq!(openai.section.as_deref(), Some("Ready to use"));
        assert!(!openai.actions);
        // The last one without a key is its own card.
        for id in ["anthropic", "google"] {
            r.brains
                .iter_mut()
                .find(|b| b.provider == id)
                .unwrap()
                .state = crate::brains::READY.into();
        }
        let c = Chooser::new(h, r, Lang::English, false);
        assert_eq!(c.step.groups.last().unwrap().id, "custom");
        assert!(!ids(&c).contains(&"api-key"));
    }

    #[tokio::test]
    async fn earlier_models_wait_behind_a_row_and_the_one_in_use_is_kept() {
        let (stage, host) = ctx_parts();
        let ctx = ctx(&stage, &host);
        let mut r = report();
        let cc = r
            .brains
            .iter_mut()
            .find(|b| b.provider == "claude-cli")
            .unwrap();
        // Two earlier versions, one of them in use.
        cc.models[2].earlier = true;
        cc.models[3].earlier = true;
        cc.model = "fable".into();
        cc.models[3].current = true;
        let mut c = Chooser::new(Arc::new(Host::default()), r, Lang::English, false);
        let shown = |c: &Chooser| -> Vec<(String, bool)> {
            c.list
                .rows
                .iter()
                .map(|r| (r.opt.label.clone(), r.opt.extra))
                .collect()
        };
        assert_eq!(
            shown(&c),
            // The provider's order: the model in use is marked, not moved.
            [
                ("Claude Sonnet".to_string(), false),
                ("Claude Haiku".to_string(), false),
                ("Claude Opus".to_string(), true),
                ("Claude Fable".to_string(), false)
            ]
        );
        assert_eq!(
            c.step.groups[0].more.as_deref(),
            Some("Show older models (1)")
        );
        // An ordinal counts what is shown: there is no fourth.
        assert!(
            c.spoken_answer(&c.step, "the fourth", Lang::English)
                .is_none()
        );
        assert!(
            c.spoken_answer(&c.step, "the third", Lang::English)
                .is_some()
        );
        c.answer(&ctx, Input::Action("more-claude-cli".into()))
            .await
            .unwrap();
        assert!(shown(&c).iter().all(|(_, extra)| !extra));
        assert_eq!(c.step.groups[0].more, None);
        assert!(
            c.spoken_answer(&c.step, "the fourth", Lang::English)
                .is_some()
        );
    }

    #[tokio::test]
    async fn ok_closes_the_list_with_what_is_in_use() {
        let (stage, host) = ctx_parts();
        let ctx = ctx(&stage, &host);
        let mut c = Chooser::new(Arc::new(Host::default()), report(), Lang::English, false);
        assert!(c.step.can_finish);
        let next = c
            .answer(&ctx, Input::Action(super::super::DONE_ACTION.into()))
            .await
            .unwrap();
        match next {
            Next::Done(v) => assert_eq!(v["status"], "done"),
            _ => panic!("OK must end the list"),
        }
    }

    #[tokio::test]
    async fn the_controls_of_the_model_in_use_are_in_its_card() {
        let (stage, host) = ctx_parts();
        let ctx = ctx(&stage, &host);
        let h = Live::new(levelled());
        let mut c = Chooser::new(h.clone(), levelled(), Lang::English, false);
        assert_eq!(labels(&c), ["Model A", "Model B", "Model O", "Model P"]);
        assert_eq!(
            c.step.groups[0].subtitle.as_deref(),
            Some("With your Google subscription · Model A · effort: high")
        );
        // Under the presence: the base model and its level.
        let badge = crate::stage::protocol::BrainBadge::from_report(&levelled()).unwrap();
        assert_eq!(
            (badge.model.as_str(), badge.effort.as_deref()),
            ("Model A", Some("high"))
        );
        // Its effort control, in the card and nowhere else: the model's
        // levels, the one in use chosen.
        assert_eq!(c.step.body.len(), 1);
        assert_eq!(c.step.body[0].kind, "text");
        let control = &c.step.inside[0];
        assert_eq!(control.id, EFFORT_CONTROL);
        assert_eq!(control.props["kind"], "steps");
        assert_eq!(control.props["value"], "high");
        assert_eq!(control.props["options"].as_array().unwrap().len(), 4);
        let scene = crate::workflows::render(&c.step(), Lang::English);
        crate::stage::scene::check_host_tree(&scene, &Default::default()).unwrap();
        let answer = scene.children.iter().find(|n| n.id == "answer").unwrap();
        assert_eq!(answer.children[0].id, EFFORT_CONTROL);
        // A change is the switch of the same brain at that level; the
        // list stays, the control on the new level.
        let next = c
            .answer(&ctx, Input::Action("effort-low".into()))
            .await
            .unwrap();
        assert_eq!(next, Next::Show);
        let calls = h.calls();
        assert_eq!(
            (
                calls[0].provider.as_str(),
                calls[0].model.as_deref(),
                calls[0].effort.as_deref()
            ),
            ("agy-cli", Some("model-a"), Some("low"))
        );
        assert_eq!(c.step.inside[0].props["value"], "low");
        // A model with variants is one row; chosen, the choice among its
        // variants takes the control's place, the first listed in use.
        let row = c.list.rows[2].opt.id.clone();
        c.answer(&ctx, Input::Choice(row)).await.unwrap();
        assert_eq!(h.calls()[1].model.as_deref(), Some("model-o"));
        assert_eq!(c.step.inside.len(), 1);
        let variants = &c.step.inside[0];
        assert_eq!(variants.id, VARIANT_CONTROL);
        assert_eq!(variants.props["question"], "Variant");
        assert_eq!(variants.props["value"], "model-o");
        let names: Vec<&str> = variants.props["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["label"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["One", "Two"]);
        assert_eq!(
            c.step.groups[0].subtitle.as_deref(),
            Some("With your Google subscription · Model O · One")
        );
        let scene = crate::workflows::render(&c.step(), Lang::English);
        crate::stage::scene::check_host_tree(&scene, &Default::default()).unwrap();
        // Another variant is the switch to its own id, which is the
        // program's; the row stays the one chosen.
        c.answer(&ctx, Input::Action("variant-model-o-two".into()))
            .await
            .unwrap();
        assert_eq!(h.calls()[2].model.as_deref(), Some("model-o-two"));
        assert_eq!(c.step.inside[0].props["value"], "model-o-two");
        assert_eq!(c.step.chosen.as_deref(), Some("agy-cli:model-o"));
        assert!(
            c.step.groups[0]
                .subtitle
                .as_deref()
                .unwrap()
                .ends_with("Model O · Two")
        );
        // A variant nobody listed is refused.
        assert!(
            c.answer(&ctx, Input::Action("variant-model-x".into()))
                .await
                .is_err()
        );
        // A model in use without levels or variants: no control.
        c.answer(&ctx, Input::Choice("agy-cli:model-p".into()))
            .await
            .unwrap();
        assert!(c.step.inside.is_empty());
    }

    #[tokio::test]
    async fn a_model_chosen_in_another_card_switches_and_becomes_the_card_in_use() {
        let (stage, host) = ctx_parts();
        let ctx = ctx(&stage, &host);
        let h = Live::new(report());
        let mut c = Chooser::new(h.clone(), report(), Lang::English, false);
        c.answer(&ctx, Input::Action("open-codex-cli".into()))
            .await
            .unwrap();
        let row = c.list.rows[0].opt.id.clone();
        let next = c.answer(&ctx, Input::Choice(row)).await.unwrap();
        // The host's one entry point, with the provider and its model;
        // the list stays, drawn from what is now in use.
        assert_eq!(next, Next::Show);
        let calls = h.calls();
        assert_eq!(
            (calls[0].provider.as_str(), calls[0].model.as_deref()),
            ("codex-cli", Some("gpt-6-luna"))
        );
        assert_eq!(ids(&c)[0], "codex-cli");
        assert!(c.step.groups[0].current && c.step.groups[0].open);
        assert_eq!(c.step.chosen.as_deref(), Some("codex-cli:gpt-6-luna"));
        let before = c.step.groups.iter().find(|g| g.id == "claude-cli").unwrap();
        assert!(!before.current && !before.open);
        assert_eq!(before.section.as_deref(), Some("Ready to use"));
    }

    #[tokio::test]
    async fn a_provider_to_set_up_unfolds_to_its_one_action() {
        let (stage, host) = ctx_parts();
        let ctx = ctx(&stage, &host);
        let h = Live::new(report());
        let mut r = report();
        r.brains[1].user_must = Some("Add the key in Settings.".into());
        let mut c = Chooser::new(h.clone(), r, Lang::English, false);
        c.answer(&ctx, Input::Action("open-anthropic".into()))
            .await
            .unwrap();
        let card = c.step.groups.iter().find(|g| g.open).unwrap();
        assert!(card.actions);
        assert_eq!(labels(&c), ["Use Claude (Anthropic)"]);
        assert_eq!(
            c.list.rows[0].opt.description.as_deref(),
            Some("Add the key in Settings.")
        );
        assert_eq!(c.step.chosen, None);
        let id = c.list.rows[0].opt.id.clone();
        assert!(c.answer(&ctx, Input::Choice(id)).await.is_err());
        assert_eq!(h.calls()[0].provider, "anthropic");
        assert_eq!(h.calls()[0].model, None);
    }

    #[tokio::test]
    async fn an_ordinal_counts_the_open_card_and_a_provider_named_unfolds_its_card() {
        let h = Arc::new(Host::default());
        let wf = Workflows::with(
            Stage::new("fr"),
            Arc::new(FakeHost::default()),
            vec![Arc::new(Def { brains: h.clone() })],
            IDLE_TIMEOUT,
        );
        wf.start("choose_brain", &Map::new(), Origin::Voice)
            .await
            .unwrap();
        assert!(wf.spoken("pas le deuxième").await.is_none());
        // The second row of the card in use: its second model. The list
        // stays.
        let out = wf.spoken("le deuxième").await.unwrap();
        assert_ne!(out.view["done"], true, "{}", out.view);
        {
            let calls = h.0.lock().unwrap();
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].provider, "claude-cli");
            assert_eq!(calls[0].model.as_deref(), Some("haiku"));
        }
        // A provider named alone unfolds its card and switches nothing.
        let out = wf.spoken("codex").await.unwrap();
        assert_ne!(out.view["done"], true, "{}", out.view);
        assert_eq!(h.0.lock().unwrap().len(), 1);
        // The ordinal now counts that card's rows.
        wf.spoken("le premier").await.unwrap();
        let calls = h.0.lock().unwrap();
        assert_eq!(calls[1].provider, "codex-cli");
        assert_eq!(calls[1].model.as_deref(), Some("gpt-6-luna"));
    }

    #[tokio::test]
    async fn with_every_card_folded_an_ordinal_counts_the_cards() {
        let (stage, host) = ctx_parts();
        let ctx = ctx(&stage, &host);
        let mut c = Chooser::new(Arc::new(Host::default()), report(), Lang::English, false);
        c.answer(&ctx, Input::Action("fold-claude-cli".into()))
            .await
            .unwrap();
        let said = |c: &Chooser, text: &str| match c.spoken_answer(&c.step, text, Lang::English) {
            Some(crate::workflows::voice::Spoken::Input(Input::Action(a))) => a,
            _ => panic!("{text}: not a press on a card"),
        };
        assert_eq!(said(&c, "the second"), "open-local");
        assert_eq!(said(&c, "the last"), "open-anthropic");
        // A provider's name does the same, whatever is open.
        assert_eq!(said(&c, "Claude Code"), "open-claude-cli");
        assert!(c.spoken_values("Claude Code").is_none());
        // A model's name is still a choice of that model.
        let v = c.spoken_values("opus").unwrap();
        assert_eq!(v["provider"], "claude-cli");
        assert_eq!(v["model"], "opus");
    }

    #[test]
    fn the_recommended_model_says_so_on_its_row() {
        let mut r = report();
        let cc = r
            .brains
            .iter_mut()
            .find(|b| b.provider == "claude-cli")
            .unwrap();
        cc.models
            .iter_mut()
            .find(|m| m.id == "haiku")
            .unwrap()
            .recommended = true;
        for (fr, words) in [
            (true, "Recommandé pour la conversation"),
            (false, "Recommended for conversation"),
        ] {
            let chooser = Chooser::new(Arc::new(Host::default()), r.clone(), lang_for(fr), false);
            let marked: Vec<_> = chooser
                .list
                .rows
                .iter()
                .filter(|r| r.opt.badge.as_deref() == Some(words))
                .map(|r| r.opt.label.as_str())
                .collect();
            assert_eq!(marked, ["Claude Haiku"]);
        }
    }

    #[tokio::test]
    async fn a_provider_without_a_listed_model_offers_its_default_model() {
        let (stage, host) = ctx_parts();
        let ctx = ctx(&stage, &host);
        let mut r = report();
        let mut agy = crate::brains::tests::entry("agy-cli", "Antigravity", "ready", vec![]);
        agy.models_from = "configured".into();
        r.brains.push(agy);
        let mut c = Chooser::new(Arc::new(Host::default()), r, Lang::English, false);
        let g = c.step.groups.iter().find(|g| g.id == "agy-cli").unwrap();
        // Its models were never listed: the card says so.
        assert!(g.subtitle.as_deref().unwrap().contains("listed once"));
        assert!(!g.actions);
        c.answer(&ctx, Input::Action("open-agy-cli".into()))
            .await
            .unwrap();
        assert_eq!(labels(&c), ["The program’s default model"]);
    }

    #[test]
    fn a_provider_asked_for_opens_the_list_on_its_card() {
        let h: Arc<Host> = Arc::new(Host::default());
        let c = Chooser::with_installed(
            h.clone(),
            report(),
            Lang::French,
            false,
            &[],
            Some("codex-cli"),
        );
        // Every card is there; the one asked for is unfolded.
        assert_eq!(c.step.groups.len(), 6);
        assert_eq!(open(&c), ["codex-cli"]);
        assert_eq!(c.list.rows.len(), 1);
        assert_eq!(c.list.rows[0].choice.provider, "codex-cli");
        assert_eq!(c.list.rows[0].choice.model.as_deref(), Some("gpt-6-luna"));
        // A provider the listing does not hold: the card in use.
        let all = Chooser::with_installed(h, report(), Lang::French, false, &[], Some("agy-cli"));
        assert_eq!(open(&all), ["claude-cli"]);
    }

    /// A provider whose models take different levels, one in use at a
    /// level, as a program's folded list gives them.
    fn levelled() -> BrainsReport {
        let mut a = crate::brains::tests::model("model-a", &["low", "medium", "high", "xhigh"]);
        a.name = Some("Model A".into());
        a.default_effort = Some("high".into());
        a.current = true;
        let mut b = crate::brains::tests::model("model-b", &["low", "medium", "high"]);
        b.name = Some("Model B".into());
        b.default_effort = Some("medium".into());
        // One model in two variants, as the program's folded list has it,
        // and one with nothing to set.
        let mut o = crate::brains::tests::model("model-o", &[]);
        o.name = Some("Model O".into());
        o.variants = [("model-o", "One"), ("model-o-two", "Two")]
            .into_iter()
            .map(|(id, label)| crate::brains::BrainVariant {
                id: id.into(),
                label: label.into(),
                current: false,
            })
            .collect();
        let mut p = crate::brains::tests::model("model-p", &[]);
        p.name = Some("Model P".into());
        let mut agy = crate::brains::tests::entry(
            "agy-cli",
            "Antigravity (CLI)",
            crate::brains::READY,
            vec![a, b, o, p],
        );
        agy.current = true;
        agy.model = "model-a".into();
        agy.effort = Some("high".into());
        BrainsReport {
            brains: vec![agy],
            pending: None,
        }
    }

    /// Answers a fixed report and records the switches, which it applies
    /// as asked.
    struct Fixed(BrainsReport, std::sync::Mutex<Vec<BrainChoice>>);
    #[async_trait]
    impl BrainsHost for Fixed {
        async fn brains(&self) -> BrainsReport {
            self.0.clone()
        }
        async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
            self.1.lock().unwrap().push(c.clone());
            Ok(SwitchOutcome {
                provider: c.provider.clone(),
                provider_name: c.provider.clone(),
                model: c.model.clone().unwrap_or_default(),
                effort: c.effort.clone(),
                status: "scheduled".into(),
                say_now: String::new(),
            })
        }
        fn open_settings(&self) {}
    }

    fn form(pairs: &[(&str, &str)]) -> Input {
        Input::Form(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), Value::from(*v)))
                .collect(),
        )
    }

    #[tokio::test]
    async fn the_setup_has_one_step_for_the_model_and_its_effort() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: Lang::English,
            stop: Default::default(),
            detach: Default::default(),
        };
        // One model without levels to choose among: no step.
        let plain = Arc::new(Host::default());
        let mut c = Chooser::new(plain, report(), Lang::English, true);
        assert!(c.model_step("codex-cli", "gpt-6-luna").await.is_none());
        assert!(c.model_step("openai", "gpt-5.4").await.is_none());

        let h = Arc::new(Fixed(levelled(), Default::default()));
        let mut c = Chooser::new(h.clone(), levelled(), Lang::English, true);
        let (step, current, level) = c.model_step("agy-cli", "model-a").await.unwrap();
        assert_eq!(step.id, "setup-model");
        assert_eq!(
            (current.as_str(), level.as_deref()),
            ("model-a", Some("high"))
        );
        let Expect::Form { fields, .. } = &step.expects else {
            panic!()
        };
        // The models one per line, the one in use first and marked.
        assert_eq!(fields[0].kind, "radio");
        let models: Vec<(&str, &str)> = fields[0]
            .options
            .iter()
            .map(|o| (o.id.as_str(), o.label.as_str()))
            .collect();
        assert_eq!(
            models,
            [
                ("model-a", "Model A"),
                ("model-b", "Model B"),
                ("model-o", "Model O"),
                ("model-p", "Model P")
            ]
        );
        // A model in several variants is one line; its variants follow
        // the model, the first listed shown.
        let variant = fields.iter().find(|f| f.id == "variant").unwrap();
        assert_eq!(
            (variant.kind, variant.follows.as_deref()),
            ("radio", Some("model"))
        );
        assert_eq!(variant.by.len(), 1);
        assert_eq!(variant.by[0].when, "model-o");
        assert_eq!(variant.by[0].options, ["model-o", "model-o-two"]);
        assert_eq!(variant.by[0].value.as_deref(), Some("model-o"));
        assert_eq!(fields[0].value.as_deref(), Some("model-a"));
        assert!(fields[0].options[0].current.is_some());
        // The effort follows the model: each model's own levels, its level
        // in use or its default shown; none for a model without levels.
        let effort = fields.iter().find(|f| f.id == "effort").unwrap();
        assert_eq!(
            (effort.kind, effort.follows.as_deref()),
            ("steps", Some("model"))
        );
        let levels: Vec<(&str, &str)> = effort
            .options
            .iter()
            .map(|o| (o.id.as_str(), o.label.as_str()))
            .collect();
        assert_eq!(
            levels,
            [
                ("low", "Low"),
                ("medium", "Medium"),
                ("high", "High"),
                ("xhigh", "Extra high")
            ]
        );
        assert!(effort.options.iter().all(|o| o.description.is_some()));
        let scopes: Vec<(&str, usize, Option<&str>)> = effort
            .by
            .iter()
            .map(|s| (s.when.as_str(), s.options.len(), s.value.as_deref()))
            .collect();
        assert_eq!(
            scopes,
            [("model-a", 4, Some("high")), ("model-b", 3, Some("medium"))]
        );
        assert_eq!(effort.value.as_deref(), Some("high"));
        // The scene passes the catalogue's checks.
        let scene = crate::workflows::render(&step, Lang::English);
        crate::stage::scene::check_host_tree(&scene, &Default::default()).unwrap();

        // Continue on what is in use changes nothing.
        let done = json!({"model": "model-a"});
        c.step = step.clone();
        c.setup_state = Setup::Model(
            "agy-cli".into(),
            current.clone(),
            level.clone(),
            done.clone(),
        );
        let next = c
            .answer(&ctx, form(&[("model", "model-a"), ("effort", "high")]))
            .await
            .unwrap();
        assert_eq!(next, Next::Done(done.clone()));
        assert!(h.1.lock().unwrap().is_empty());
        // Another level of the same model: recorded through the switch.
        c.setup_state = Setup::Model(
            "agy-cli".into(),
            current.clone(),
            level.clone(),
            done.clone(),
        );
        let Next::Done(out) = c
            .answer(&ctx, form(&[("model", "model-a"), ("effort", "xhigh")]))
            .await
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(
            (out["model"].as_str(), out["effort"].as_str()),
            (Some("model-a"), Some("xhigh"))
        );
        // Another model with the level shown for it; a model without
        // levels sends none.
        c.setup_state = Setup::Model(
            "agy-cli".into(),
            current.clone(),
            level.clone(),
            done.clone(),
        );
        c.answer(&ctx, form(&[("model", "model-b"), ("effort", "medium")]))
            .await
            .unwrap();
        c.setup_state = Setup::Model(
            "agy-cli".into(),
            current.clone(),
            level.clone(),
            done.clone(),
        );
        c.answer(&ctx, form(&[("model", "model-o")])).await.unwrap();
        // No model configured (the program's own default): confirming the
        // selection records the model and the level shown.
        c.setup_state = Setup::Model("agy-cli".into(), current, level, json!({"model": ""}));
        c.answer(&ctx, form(&[("model", "model-a"), ("effort", "high")]))
            .await
            .unwrap();
        let calls: Vec<(Option<String>, Option<String>)> =
            h.1.lock()
                .unwrap()
                .iter()
                .map(|c| (c.model.clone(), c.effort.clone()))
                .collect();
        let pair = |m: &str, e: Option<&str>| (Some(m.to_string()), e.map(String::from));
        assert_eq!(
            calls,
            [
                pair("model-a", Some("xhigh")),
                pair("model-b", Some("medium")),
                pair("model-o", None),
                pair("model-a", Some("high")),
            ]
        );

        // A level asked with the start is shown chosen where the model
        // declares it.
        c.wanted_effort = Some("xhigh".into());
        let (step, ..) = c.model_step("agy-cli", "model-a").await.unwrap();
        let Expect::Form { fields, .. } = &step.expects else {
            panic!()
        };
        let effort = fields.iter().find(|f| f.id == "effort").unwrap();
        let shown: Vec<Option<&str>> = effort.by.iter().map(|s| s.value.as_deref()).collect();
        assert_eq!(shown, [Some("xhigh"), Some("medium")]);
        assert_eq!(c.wanted_effort, None);
        // The variant chosen with its model is the model recorded: its id
        // is the program's own.
        c.setup_state = Setup::Model("agy-cli".into(), "model-a".into(), None, json!({}));
        c.answer(
            &ctx,
            form(&[("model", "model-o"), ("variant", "model-o-two")]),
        )
        .await
        .unwrap();
        assert_eq!(
            h.1.lock().unwrap().last().unwrap().model.as_deref(),
            Some("model-o-two")
        );
    }

    #[tokio::test]
    async fn a_start_with_a_provider_lists_that_provider() {
        let wf = Workflows::with(
            Stage::new("en"),
            Arc::new(FakeHost::default()),
            vec![Arc::new(Def {
                brains: Arc::new(Host::default()),
            })],
            IDLE_TIMEOUT,
        );
        let args = json!({"provider": "codex-cli"})
            .as_object()
            .unwrap()
            .clone();
        let start = wf
            .start("choose_brain", &args, Origin::Voice)
            .await
            .unwrap();
        let options = start.view["step"]["expects"]["options"].as_array().unwrap();
        assert_eq!(options.len(), 1, "{}", start.view);
    }

    #[test]
    fn the_choice_declares_its_provider_model_and_effort() {
        let def = Def {
            brains: Arc::new(Host::default()),
        };
        let keys: Vec<(&str, Ty)> = def.params().iter().map(|p| (p.key, p.ty)).collect();
        assert_eq!(
            keys,
            [
                ("provider", Ty::Provider),
                ("model", Ty::Choice),
                ("effort", Ty::Effort)
            ]
        );
        assert!(def.params().iter().all(|p| !p.required && !p.user_only));
    }

    fn ctx_parts() -> (Arc<Stage>, Arc<dyn super::super::WorkflowHost>) {
        (Stage::new("fr"), Arc::new(FakeHost::default()))
    }

    #[tokio::test]
    async fn setup_lists_installed_programs_first_and_folds_the_other_options() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        let mut r = report();
        let local = r.brains.iter_mut().find(|b| b.provider == "local").unwrap();
        local.models[0].memory_bytes = Some(9_500_000_000);
        local.models[0].fit = Some("does_not_fit".into());
        let installed = [
            ("grok-cli".to_string(), CliPresence::Usable),
            ("codex-cli".to_string(), CliPresence::NeedsSignIn),
        ];
        let mut c = Chooser::with_installed(
            Arc::new(Host::default()),
            r,
            Lang::French,
            true,
            &installed,
            None,
        );
        let ids = |s: &Step| {
            let Expect::Choice { options } = &s.expects else {
                panic!("{s:?}")
            };
            options.iter().map(|o| o.id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(
            ids(&c.step),
            [
                "codex-cli",
                "grok-cli",
                "claude-cli",
                "agy-cli",
                "opencode-cli",
                "copilot-cli",
                OTHERS
            ],
            "installed programs first, in their usual order"
        );
        c.answer(&ctx, Input::Choice(OTHERS.into())).await.unwrap();
        assert_eq!(c.step.id, "setup-others");
        assert!(c.step.can_back);
        assert_eq!(ids(&c.step), ["anthropic", "openai", "google", "local"]);
        let Expect::Choice { options } = &c.step.expects else {
            panic!()
        };
        let local = options.iter().find(|o| o.id == "local").unwrap();
        assert_eq!(
            local.description.as_deref(),
            Some(
                "Sur cet ordinateur · Gemma 4 12B · 9,5 Go de mémoire · ne tient pas en mémoire ici"
            )
        );
        assert!(
            options[0]
                .description
                .as_deref()
                .unwrap()
                .starts_with("Clé d’API")
        );
        assert!(c.back());
        assert_eq!(c.step.id, "setup-provider");
    }

    /// Set up with no model of its own, the host starts it on the model
    /// recommended for conversation (as `AppBrains::prepare`).
    #[derive(Default)]
    struct Recommends(std::sync::Mutex<Vec<BrainChoice>>);
    #[async_trait]
    impl BrainsHost for Recommends {
        async fn brains(&self) -> BrainsReport {
            let mut r = report();
            let cc = r
                .brains
                .iter_mut()
                .find(|b| b.provider == "claude-cli")
                .unwrap();
            cc.models
                .iter_mut()
                .find(|m| m.id == "haiku")
                .unwrap()
                .recommended = true;
            r
        }
        async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
            self.0.lock().unwrap().push(c.clone());
            Ok(SwitchOutcome {
                provider: c.provider.clone(),
                provider_name: "Claude Code".into(),
                model: c.model.clone().unwrap_or_else(|| "haiku".into()),
                effort: None,
                status: "switched".into(),
                say_now: String::new(),
            })
        }
        fn open_settings(&self) {}
    }

    #[tokio::test]
    async fn a_provider_set_up_offers_its_models_with_the_recommended_one_selected() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        for (pick, switches, model) in [("haiku", 1, "haiku"), ("opus", 2, "opus")] {
            let h = Arc::new(Recommends::default());
            let r = h.brains().await;
            let installed = [("claude-cli".to_string(), CliPresence::Usable)];
            let mut c = Chooser::with_installed(h.clone(), r, Lang::French, true, &installed, None);
            c.answer(&ctx, Input::Choice("claude-cli".into()))
                .await
                .unwrap();
            assert_eq!(c.progress(&ctx).await, Next::Show);
            assert_eq!(c.step.id, "setup-model");
            let Expect::Form { fields, .. } = &c.step.expects else {
                panic!("{:?}", c.step)
            };
            assert_eq!(fields[0].value.as_deref(), Some("haiku"));
            assert_eq!(fields[0].options[0].id, "haiku");
            assert!(
                fields[0].options[0]
                    .badge
                    .as_deref()
                    .unwrap_or_default()
                    .contains("Recommandé pour la conversation")
            );
            assert!(fields[0].help.as_deref().unwrap().contains("plus lents"));
            let mut m = Map::new();
            m.insert("model".into(), pick.into());
            let next = c.answer(&ctx, Input::Form(m)).await.unwrap();
            let Next::Done(done) = next else { panic!() };
            assert_eq!(done["model"], model);
            let calls = h.0.lock().unwrap();
            assert_eq!(calls.len(), switches);
            assert_eq!(calls[0].model, None, "set up on the recommended model");
            if switches == 2 {
                assert_eq!(calls[1].model.as_deref(), Some("opus"));
            }
        }
    }

    /// Set up with no model configured (the program's own default): the
    /// host reports none.
    #[derive(Default)]
    struct NoneConfigured(std::sync::Mutex<Vec<BrainChoice>>);
    #[async_trait]
    impl BrainsHost for NoneConfigured {
        async fn brains(&self) -> BrainsReport {
            report()
        }
        async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
            self.0.lock().unwrap().push(c.clone());
            Ok(SwitchOutcome {
                provider: c.provider.clone(),
                provider_name: "Claude Code".into(),
                model: c.model.clone().unwrap_or_default(),
                effort: None,
                status: "switched".into(),
                say_now: String::new(),
            })
        }
        fn open_settings(&self) {}
    }

    /// The model step shows a model selected even when none is configured:
    /// confirming it records that model, so the choice displayed is kept.
    #[tokio::test]
    async fn confirming_the_selected_model_records_it_when_none_was_configured() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        let h = Arc::new(NoneConfigured::default());
        let r = h.brains().await;
        let installed = [("claude-cli".to_string(), CliPresence::Usable)];
        let mut c = Chooser::with_installed(h.clone(), r, Lang::French, true, &installed, None);
        c.answer(&ctx, Input::Choice("claude-cli".into()))
            .await
            .unwrap();
        assert_eq!(c.progress(&ctx).await, Next::Show);
        assert_eq!(c.step.id, "setup-model");
        let Expect::Form { fields, .. } = &c.step.expects else {
            panic!("{:?}", c.step)
        };
        let shown = fields[0].value.clone().unwrap();
        let mut m = Map::new();
        m.insert("model".into(), shown.clone().into());
        let next = c.answer(&ctx, Input::Form(m)).await.unwrap();
        let Next::Done(done) = next else { panic!() };
        assert_eq!(done["model"], shown);
        let calls = h.0.lock().unwrap();
        assert_eq!(calls.last().unwrap().model.as_deref(), Some(shown.as_str()));
    }

    fn plan() -> CliInstallPlan {
        CliInstallPlan {
            name: "Codex".into(),
            method: "official install script".into(),
            download: Some("https://chatgpt.com/codex/install.sh".into()),
            command: "CODEX_NON_INTERACTIVE=1 /bin/sh install.sh".into(),
            unpack: None,
            docs: "https://github.com/openai/codex#installation".into(),
            skipped: vec![],
        }
    }

    fn manual() -> crate::brains::CliManual {
        crate::brains::CliManual {
            systems: vec![
                crate::brains::CliManualOs {
                    os: "macOS".into(),
                    this_computer: true,
                    commands: vec![
                        (
                            "official install script".into(),
                            "curl -fsSL https://chatgpt.com/codex/install.sh | sh".into(),
                        ),
                        ("Homebrew".into(), "brew install --cask codex".into()),
                        ("npm".into(), "npm install -g @openai/codex".into()),
                    ],
                },
                crate::brains::CliManualOs {
                    os: "Windows".into(),
                    this_computer: false,
                    commands: vec![(
                        "official install script".into(),
                        "irm https://chatgpt.com/codex/install.ps1 | iex".into(),
                    )],
                },
            ],
            docs: "https://github.com/openai/codex#installation".into(),
            sign_in: Some("codex login".into()),
        }
    }

    /// The old npm Codex of the user's test: under a Node that is not the
    /// active one, and it does not run.
    fn stale() -> CliStale {
        CliStale {
            path: "/Users/x/.nvm/versions/node/v20.19.5/bin/codex".into(),
            version: Some("0.115.0".into()),
            minimum: Some("0.163.0".into()),
            broken: true,
            untested: None,
            uninstall: Some(
                "PATH=\"/Users/x/.nvm/versions/node/v20.19.5/bin:$PATH\" npm uninstall -g @openai/codex"
                    .into(),
            ),
        }
    }

    fn to_install(stale: Option<CliStale>, automatic: bool) -> CliCheck {
        CliCheck::Install(Box::new(CliInstall {
            name: "Codex".into(),
            stale,
            plan: if automatic {
                Ok(plan())
            } else {
                Err("official install script: curl or wget not found".into())
            },
            alt_plan: None,
            manual: manual(),
        }))
    }

    fn signed_out() -> CliCheck {
        CliCheck::SignIn(CliSignIn {
            name: "Codex".into(),
            command: "codex login".into(),
            methods: Vec::new(),
            left: None,
            terminal: false,
            setup: false,
        })
    }

    /// A scripted host: `cli_check` answers from `checks` in turn (the last
    /// one repeats); every installation, terminal and page is counted.
    #[derive(Default)]
    struct Installer {
        checks: std::sync::Mutex<Vec<CliCheck>>,
        installs: std::sync::Mutex<u32>,
        install_methods: std::sync::Mutex<Vec<Option<String>>>,
        install_fails: Option<String>,
        configure_fails: Option<crate::ApiError>,
        configured: std::sync::Mutex<Vec<BrainChoice>>,
        opened: std::sync::Mutex<Vec<&'static str>>,
    }
    impl Installer {
        fn with(checks: Vec<CliCheck>) -> Self {
            Self {
                checks: std::sync::Mutex::new(checks),
                ..Default::default()
            }
        }
    }
    #[async_trait]
    impl BrainsHost for Installer {
        async fn brains(&self) -> BrainsReport {
            report()
        }
        async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
            if let Some(e) = &self.configure_fails {
                return Err(e.clone());
            }
            self.configured.lock().unwrap().push(c.clone());
            Ok(SwitchOutcome {
                provider: c.provider.clone(),
                provider_name: "Codex".into(),
                model: String::new(),
                effort: None,
                status: "switched".into(),
                say_now: String::new(),
            })
        }
        fn open_settings(&self) {}
        async fn cli_check(&self, _: &BrainChoice) -> ApiResult<CliCheck> {
            let mut c = self.checks.lock().unwrap();
            Ok(if c.len() > 1 {
                c.remove(0)
            } else {
                c.first().cloned().unwrap_or(CliCheck::Ready)
            })
        }
        async fn install_cli(
            &self,
            _: &BrainChoice,
            method: Option<&str>,
            on_line: &brains::OnLine,
            _: &tokio_util::sync::CancellationToken,
        ) -> ApiResult<String> {
            on_line("installing");
            *self.installs.lock().unwrap() += 1;
            self.install_methods
                .lock()
                .unwrap()
                .push(method.map(String::from));
            match &self.install_fails {
                Some(e) => Err(crate::ApiError::failed(e.clone())),
                None => Ok("Codex is installed.".into()),
            }
        }
        async fn open_sign_in(&self, _: &BrainChoice) -> ApiResult<()> {
            self.opened.lock().unwrap().push("sign-in");
            Ok(())
        }
        async fn open_terminal(&self) -> ApiResult<()> {
            self.opened.lock().unwrap().push("terminal");
            Ok(())
        }
        async fn open_install_page(&self, _: &BrainChoice) -> ApiResult<()> {
            self.opened.lock().unwrap().push("page");
            Ok(())
        }
    }

    fn empty() -> BrainsReport {
        BrainsReport {
            brains: vec![],
            pending: None,
        }
    }

    fn body(step: &Step) -> String {
        serde_json::to_string(&step.body).unwrap()
    }

    /// Chooses Codex on the setup cards and runs the check.
    fn lang_for(fr: bool) -> Lang {
        if fr { Lang::French } else { Lang::English }
    }

    async fn choose_codex(h: &Arc<Installer>, ctx: &Ctx<'_>, fr: bool) -> Chooser {
        let mut c = Chooser::with_installed(h.clone(), empty(), lang_for(fr), true, &[], None);
        c.answer(ctx, Input::Choice("codex-cli".into()))
            .await
            .unwrap();
        assert_eq!(c.progress(ctx).await, Next::Show);
        c
    }

    fn texts(step: &Step) -> Vec<String> {
        step.body
            .iter()
            .filter(|n| n.props.get("copy") == Some(&Value::Bool(true)))
            .map(|n| n.props["text"].as_str().unwrap().to_string())
            .collect()
    }

    /// The first-run install: nothing runs before the trusted confirm with
    /// its box ticked; then sign-in, checked again, then the brain is set up.
    #[tokio::test]
    async fn a_missing_cli_installs_only_after_the_trusted_confirm_then_signs_in() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: cs_lang::Lang::English,
            stop: Default::default(),
            detach: Default::default(),
        };
        let h = Arc::new(Installer::with(vec![
            to_install(None, true),
            signed_out(),
            signed_out(),
            CliCheck::Ready,
        ]));
        let c = Chooser::with_installed(
            h.clone(),
            empty(),
            Lang::English,
            true,
            &[("claude-cli".into(), CliPresence::Usable)],
            None,
        );
        let Expect::Choice { options } = &c.step.expects else {
            panic!()
        };
        assert_eq!(
            options[0].description.as_deref(),
            Some("Claude Code (command-line tool) · Installed on this computer")
        );
        assert_eq!(
            options[1].description.as_deref(),
            Some("Codex (command-line tool) · Not installed: Clone Studio can install it")
        );
        let mut c = choose_codex(&h, &ctx, false).await;
        let step = c.step();
        assert_eq!(step.id, "install-cli");
        assert!(step.user_only());
        assert!(step.can_back);
        assert_eq!(
            step.say,
            "Codex is not installed on this computer. Would you like Clone Studio to download and install it?"
        );
        let Expect::Confirm {
            confirm,
            cancel,
            decline,
            ..
        } = &step.expects
        else {
            panic!()
        };
        assert_eq!(
            (confirm.as_str(), cancel.as_str()),
            ("Yes, install", "No, I will do it myself")
        );
        assert!(decline);
        assert!(body(&step).contains("https://chatgpt.com/codex/install.sh"));
        assert!(body(&step).contains("CODEX_NON_INTERACTIVE=1 /bin/sh install.sh"));
        // A spoken or relayed answer cannot stand for the click; an
        // unticked box is refused.
        assert!(
            c.answer(&ctx, Input::Choice("codex-cli".into()))
                .await
                .is_err()
        );
        assert!(c.answer(&ctx, Input::Choice("yes".into())).await.is_err());
        assert!(c.answer(&ctx, Input::Confirm(None)).await.is_err());
        assert!(
            super::super::voice::match_spoken(&step, "oui installe", cs_lang::Lang::English)
                .is_none()
        );
        assert_eq!(*h.installs.lock().unwrap(), 0);
        c.answer(
            &ctx,
            Input::Confirm(Some(crate::stage::Consent::from_card_gesture())),
        )
        .await
        .unwrap();
        assert!(c.step().cancellable);
        assert_eq!(c.progress(&ctx).await, Next::Show);
        assert_eq!(*h.installs.lock().unwrap(), 1);
        assert_eq!(c.step().id, "sign-in");
        assert!(body(&c.step()).contains("codex login"));
        c.answer(&ctx, Input::Choice("check".into())).await.unwrap();
        assert_eq!(c.progress(&ctx).await, Next::Show);
        assert_eq!(c.step().id, "sign-in");
        assert!(c.step().notice.is_some());
        c.answer(&ctx, Input::Choice("check".into())).await.unwrap();
        let next = c.progress(&ctx).await;
        let Next::Done(done) = next else { panic!() };
        assert_eq!(done["status"], "switched");
        assert_eq!(done["say"], "Codex is installed.");
        assert_eq!(h.configured.lock().unwrap()[0].provider, "codex-cli");
    }

    /// The user's case: an old npm Codex found under another Node that
    /// does not run. Its card does not say installed, it is not sorted on
    /// top, and choosing it asks to install the current version.
    #[tokio::test]
    async fn a_found_but_unusable_cli_is_not_installed_and_leads_to_the_install_step() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        let h = Arc::new(Installer::with(vec![to_install(Some(stale()), true)]));
        let c = Chooser::with_installed(
            h.clone(),
            empty(),
            Lang::French,
            true,
            &[
                ("codex-cli".into(), CliPresence::Unusable(stale())),
                ("grok-cli".into(), CliPresence::Usable),
            ],
            None,
        );
        let Expect::Choice { options } = &c.step.expects else {
            panic!()
        };
        assert_eq!(
            options[0].id, "grok-cli",
            "only a usable program goes on top"
        );
        let codex = options.iter().find(|o| o.id == "codex-cli").unwrap();
        let d = codex.description.as_deref().unwrap();
        assert!(
            d.starts_with(
                "Codex (outil en ligne de commande) · Une ancienne version de Codex a été trouvée (0.115.0, dans /Users/x/.nvm/versions/node/v20.19.5/bin) : elle ne fonctionne pas et ne peut pas être utilisée."
            ) || d.contains("(0.115.0, dans ~"),
            "{d}"
        );
        assert!(!d.contains("Installé"), "{d}");
        assert_eq!(codex.label, "ChatGPT");
        let c = choose_codex(&h, &ctx, true).await;
        let step = c.step();
        assert_eq!(step.id, "install-cli");
        assert!(step.user_only());
        assert!(
            step.notice
                .as_deref()
                .unwrap()
                .starts_with("Une ancienne version de Codex a été trouvée (0.115.0"),
            "{:?}",
            step.notice
        );
        assert!(step.say.ends_with(
            "Voulez-vous que Clone Studio télécharge et installe la version actuelle ?"
        ));
        assert_eq!(*h.installs.lock().unwrap(), 0);
    }

    /// "No": the manual commands of every OS (this one first), each with
    /// Copy, the sign-in command and the old copy's removal; a terminal,
    /// the vendor's page; "Back" returns to the cards. Then "Done, check":
    /// not found, too old, not signed in, ready.
    #[tokio::test]
    async fn declining_shows_the_manual_commands_and_done_check_says_what_is_missing() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        let h = Arc::new(Installer::with(vec![
            to_install(Some(stale()), true),
            to_install(None, true),
            to_install(
                Some(CliStale {
                    broken: false,
                    untested: None,
                    version: Some("0.150.0".into()),
                    path: "/opt/homebrew/bin/codex".into(),
                    uninstall: None,
                    ..stale()
                }),
                true,
            ),
            signed_out(),
            CliCheck::Ready,
        ]));
        let mut c = choose_codex(&h, &ctx, true).await;
        c.answer(&ctx, Input::Action("decline".into()))
            .await
            .unwrap();
        let step = c.step();
        assert_eq!(step.id, "install-manual");
        assert!(step.can_back);
        assert_eq!(*h.installs.lock().unwrap(), 0, "no is no");
        let mut want: Vec<String> = manual()
            .systems
            .iter()
            .flat_map(|s| s.commands.iter().map(|(_, l)| l.clone()))
            .collect();
        want.push("codex login".into());
        want.push(stale().uninstall.unwrap());
        assert_eq!(
            texts(&step),
            want,
            "exactly the host's commands, each copyable"
        );
        let b = body(&step);
        assert!(b.contains("macOS (cet ordinateur)"), "{b}");
        assert!(b.find("macOS").unwrap() < b.find("Windows").unwrap());
        let Expect::Choice { options } = &step.expects else {
            panic!()
        };
        assert_eq!(
            options.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(),
            ["check", "open-terminal", "open-docs", "install"]
        );
        c.answer(&ctx, Input::Choice("open-terminal".into()))
            .await
            .unwrap();
        c.answer(&ctx, Input::Choice("open-docs".into()))
            .await
            .unwrap();
        assert_eq!(*h.opened.lock().unwrap(), ["terminal", "page"]);
        assert_eq!(c.step().id, "install-manual");
        assert!(c.step().notice.is_some());
        // Not found.
        c.answer(&ctx, Input::Choice("check".into())).await.unwrap();
        assert_eq!(c.progress(&ctx).await, Next::Show);
        assert_eq!(c.step().id, "install-manual");
        assert!(
            c.step()
                .notice
                .unwrap()
                .starts_with("Codex est toujours introuvable")
        );
        // Too old.
        c.answer(&ctx, Input::Choice("check".into())).await.unwrap();
        assert_eq!(c.progress(&ctx).await, Next::Show);
        let notice = c.step().notice.unwrap();
        assert!(
            notice.contains("0.150.0") && notice.contains("il faut au moins la 0.163.0"),
            "{notice}"
        );
        // Not signed in: the sign-in step says what is left.
        c.answer(&ctx, Input::Choice("check".into())).await.unwrap();
        assert_eq!(c.progress(&ctx).await, Next::Show);
        assert_eq!(c.step().id, "sign-in");
        assert_eq!(
            c.step().notice.as_deref(),
            Some("Codex est installé. Il reste à vous connecter.")
        );
        // Ready.
        c.answer(&ctx, Input::Choice("check".into())).await.unwrap();
        let next = c.progress(&ctx).await;
        assert!(matches!(next, Next::Done(_)));
        assert_eq!(h.configured.lock().unwrap().len(), 1);
        assert_eq!(*h.installs.lock().unwrap(), 0);
        // "Back" from the manual commands: the provider cards.
        let h = Arc::new(Installer::with(vec![to_install(None, true)]));
        let mut c = choose_codex(&h, &ctx, true).await;
        c.answer(&ctx, Input::Action("decline".into()))
            .await
            .unwrap();
        assert!(c.back());
        assert_eq!(c.step().id, "setup-provider");
        // Changed their mind: back to the question, still the click only.
        let mut c = choose_codex(&h, &ctx, true).await;
        c.answer(&ctx, Input::Action("decline".into()))
            .await
            .unwrap();
        c.answer(&ctx, Input::Choice("install".into()))
            .await
            .unwrap();
        assert_eq!(c.step().id, "install-cli");
        assert!(c.step().user_only());
    }

    /// The confirm's "No" button is a decline the workflow answers, not the
    /// end of the workflow; other confirms keep their cancel.
    #[test]
    fn the_install_confirm_declines_into_the_workflow() {
        let stage = Stage::new("fr");
        let h: Arc<dyn BrainsHost> = Arc::new(Installer::default());
        let c = Chooser::new(h, empty(), Lang::French, true);
        let mut install = c.confirm_step(
            &CliInstall {
                name: "Codex".into(),
                stale: None,
                plan: Ok(plan()),
                alt_plan: None,
                manual: manual(),
            },
            &plan(),
        );
        let press = |v: &str| crate::stage::Answer::Event {
            id: "answer".into(),
            name: crate::stage::protocol::EventName::Press,
            value: json!(v),
        };
        assert!(matches!(
            super::super::click_input(&install, press("cancel"), &stage),
            super::super::Click::Input(Input::Action(a)) if a == "decline"
        ));
        assert!(matches!(
            super::super::click_input(&install, press("confirm"), &stage),
            super::super::Click::Input(Input::Confirm(None))
        ));
        if let Expect::Confirm { decline, .. } = &mut install.expects {
            *decline = false;
        }
        assert!(matches!(
            super::super::click_input(&install, press("cancel"), &stage),
            super::super::Click::Cancel
        ));
    }

    /// No branch ends the setup silently: a failed check, a failed or
    /// cancelled installation, an installation that leaves the program
    /// unusable, a set-up refused, and no automatic method each land on a
    /// step with a notice and a way forward.
    #[tokio::test]
    async fn no_branch_ends_without_a_step_that_says_why() {
        let (stage, host) = ctx_parts();
        let fr = true;
        let lang = lang_for(fr);
        let way_forward = |s: &Step| {
            assert!(
                s.notice.as_deref().is_some_and(|n| !n.trim().is_empty()),
                "{s:?}"
            );
            let Expect::Choice { options } = &s.expects else {
                panic!("{s:?}")
            };
            assert!(!options.is_empty() || s.can_back);
        };
        // Installation fails, then is cancelled.
        for cancel in [false, true] {
            let ctx = Ctx {
                stage: &stage,
                host: &host,
                lang,
                stop: Default::default(),
                detach: Default::default(),
            };
            let h = Arc::new(Installer {
                install_fails: Some("Pas de connexion au serveur de l’éditeur.".into()),
                ..Installer::with(vec![to_install(None, true)])
            });
            let mut c = choose_codex(&h, &ctx, fr).await;
            c.answer(
                &ctx,
                Input::Confirm(Some(crate::stage::Consent::from_card_gesture())),
            )
            .await
            .unwrap();
            if cancel {
                ctx.stop.cancel();
            }
            assert_eq!(c.progress(&ctx).await, Next::Show);
            assert_eq!(c.step().id, "install-manual");
            way_forward(&c.step());
            assert_eq!(
                c.step().notice.as_deref().unwrap(),
                if cancel {
                    "Installation annulée."
                } else {
                    "Pas de connexion au serveur de l’éditeur."
                }
            );
        }
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang,
            stop: Default::default(),
            detach: Default::default(),
        };
        // Installed, still unusable (an older copy wins, say).
        let h = Arc::new(Installer::with(vec![
            to_install(None, true),
            to_install(Some(stale()), true),
        ]));
        let mut c = choose_codex(&h, &ctx, fr).await;
        c.answer(
            &ctx,
            Input::Confirm(Some(crate::stage::Consent::from_card_gesture())),
        )
        .await
        .unwrap();
        assert_eq!(c.progress(&ctx).await, Next::Show);
        assert_eq!(c.step().id, "install-manual");
        way_forward(&c.step());
        assert!(c.step().notice.unwrap().contains("Codex is installed."));
        // No automatic method here: the manual commands, with why.
        let h = Arc::new(Installer::with(vec![to_install(None, false)]));
        let c = choose_codex(&h, &ctx, fr).await;
        assert_eq!(c.step().id, "install-manual");
        way_forward(&c.step());
        assert!(c.step().notice.unwrap().contains("curl or wget not found"));
        let Expect::Choice { options } = &c.step().expects else {
            panic!()
        };
        assert!(options.iter().all(|o| o.id != "install"));
        // Usable but refused when set up: back to the cards with why.
        let h = Arc::new(Installer {
            configure_fails: Some(crate::ApiError::unavailable("Codex : modèle indisponible.")),
            ..Installer::with(vec![CliCheck::Ready])
        });
        let c = choose_codex(&h, &ctx, fr).await;
        assert_eq!(c.step().id, "setup-provider");
        way_forward(&c.step());
        // The check itself fails.
        struct Broken;
        #[async_trait]
        impl BrainsHost for Broken {
            async fn brains(&self) -> BrainsReport {
                report()
            }
            async fn switch(&self, _: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
                Err(crate::ApiError::unavailable("no"))
            }
            fn open_settings(&self) {}
            async fn cli_check(&self, _: &BrainChoice) -> ApiResult<CliCheck> {
                Err(crate::ApiError::failed("Home directory unavailable."))
            }
        }
        let mut c = Chooser::new(Arc::new(Broken), empty(), lang_for(fr), true);
        c.answer(&ctx, Input::Choice("codex-cli".into()))
            .await
            .unwrap();
        assert_eq!(c.progress(&ctx).await, Next::Show);
        assert_eq!(c.step().id, "setup-provider");
        way_forward(&c.step());
    }

    #[tokio::test]
    async fn macos_alt_plan_offers_standard_or_homebrew_and_passes_chosen_method() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        let brew = CliInstallPlan {
            name: "Codex".into(),
            method: "Homebrew".into(),
            download: None,
            command: "brew install --cask codex".into(),
            unpack: None,
            docs: "https://github.com/openai/codex#installation".into(),
            skipped: vec![],
        };
        let check = CliCheck::Install(Box::new(CliInstall {
            name: "Codex".into(),
            stale: None,
            plan: Ok(plan()),
            alt_plan: Some(brew),
            manual: manual(),
        }));
        let h = Arc::new(Installer::with(vec![check, CliCheck::Ready]));
        let mut c = choose_codex(&h, &ctx, true).await;
        let step = c.step();
        let Expect::Confirm { confirm, alt, .. } = &step.expects else {
            panic!()
        };
        assert_eq!(confirm, "Oui, installation standard");
        assert_eq!(alt.as_deref(), Some("Installer avec Homebrew"));
        assert!(body(&step).contains("brew install --cask codex"));
        // Unticked box refused for alt too.
        assert!(c.answer(&ctx, Input::ConfirmAlt(None)).await.is_err());
        c.answer(
            &ctx,
            Input::ConfirmAlt(Some(crate::stage::Consent::from_card_gesture())),
        )
        .await
        .unwrap();
        let next = c.progress(&ctx).await;
        assert!(matches!(next, Next::Done(_)));
        assert_eq!(
            *h.install_methods.lock().unwrap(),
            vec![Some("Homebrew".to_string())]
        );
    }

    /// An archive's card says what is downloaded, which file goes where and
    /// that the folder joins the user's PATH; it shows no command to run.
    #[tokio::test]
    async fn an_archive_card_shows_the_url_the_file_and_the_folder() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        let url = "https://opencode.ai/update/api/latest/cli/opencode/opencode-windows-x64.zip";
        let archive = CliInstallPlan {
            name: "Codex".into(),
            method: "official archive".into(),
            download: Some(url.into()),
            command: r"%USERPROFILE%\.opencode\bin\opencode.exe".into(),
            unpack: Some(crate::brains::CliUnpack {
                file: "opencode.exe".into(),
                into: r"%USERPROFILE%\.opencode\bin".into(),
            }),
            docs: "https://opencode.ai/docs".into(),
            skipped: vec![],
        };
        let check = CliCheck::Install(Box::new(CliInstall {
            name: "Codex".into(),
            stale: None,
            plan: Ok(archive),
            alt_plan: None,
            manual: manual(),
        }));
        let h = Arc::new(Installer::with(vec![check, CliCheck::Ready]));
        let c = choose_codex(&h, &ctx, true).await;
        let step = c.step();
        let text = body(&step);
        assert!(text.contains(url), "{text}");
        assert!(text.contains("Archive officielle"), "{text}");
        assert!(text.contains("opencode.exe est extrait dans"), "{text}");
        // The body is read as JSON: its backslashes are escaped.
        assert!(text.contains(r"%USERPROFILE%\\.opencode\\bin"), "{text}");
        assert!(text.contains("Path utilisateur"), "{text}");
        assert!(!text.contains("Puis exécuté"), "{text}");
    }
}
