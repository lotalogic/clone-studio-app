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

//! The stage session: the current scene and its `rev`, the presence, the
//! pages connected, the pending `ui_ask`, the approval cards, and the
//! host-bound blocks (recorder, player, range), whose immediate behaviour
//! the host handles itself without a model round trip.
//!
//! Every message to the pages goes through one broadcast channel, sent
//! while the state lock is held, so all pages see the same order and a
//! page that connects gets a snapshot that the stream continues exactly.
//!
//! Where an event goes (see [`Stage::on_client`]):
//! 0. `host-presence` `press`: the presence as a control, to the host's
//!    [`PresenceHost`] (stop the answer, retry, wake, pause, resume);
//! 1. a card node (`host-…`): the approval cards only;
//! 2. a host-bound block of the scene (record, play, range moves, a
//!    confirm's checkbox): handled here;
//! 3. any other actionable node of the scene the pending ask showed: the
//!    ask's answer;
//! 4. anything else: dropped, with a log line.

use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use super::approvals::{self, Approval, ApprovalHost, Consent, Decision};
use super::paste::{
    BrainFacts, PASTE_ROOT, PasteAction, PasteState, PasteStore, PasteView, Pasted, PastedContent,
    TextKind, action, text_kind,
};
use super::protocol::{
    Activity, AudioSource, ClientMsg, EventName, MODELS_ACTION_ID, ModelCard, ModelCardKind, Node,
    Op, PROTOCOL, PresenceState, PresenceStyle, PressAction, Role, ServerMsg, Tone,
};
use super::scene::{self, Allow, Bindings, SceneError};
use crate::model_install::InstallationStatus;
use crate::reference::{
    AutoEnd, FrameSink, HostClip, MAX_TAKE_SECS, PlayEnd, ReferenceFacts, ReferenceHost, TakeEnd,
    TakeEnded, TakeState,
};
use crate::web_source::WebSource;

/// What the host does with a paste (`docs/stage.md`, "Paste"): the brain's
/// view of it, the actions the user picks, the short sentences said aloud.
#[async_trait::async_trait]
pub trait PasteHost: Send + Sync + 'static {
    /// The brain the paste would go to now.
    async fn brain(&self) -> BrainFacts;
    /// One turn where the brain looks at the paste (as data) and calls
    /// `show_paste_analysis`.
    async fn analyse(&self, view: PasteView);
    /// The user picked an action (not send, do not send, close).
    async fn act(&self, pasted: Arc<Pasted>, kind: Option<TextKind>, action: PasteAction);
    /// A short sentence said aloud with the assistant's voice.
    async fn say(&self, text: &str);
}

/// Messages queued per page before it counts as lagging (and gets a
/// resync instead).
const CHANNEL: usize = 512;

/// What a pending `ui_ask` receives.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// An event on an actionable node of the asked scene.
    Event {
        id: String,
        name: EventName,
        value: Value,
    },
    /// A message from a `custom` node of the asked scene.
    Custom {
        id: String,
        name: String,
        value: Value,
    },
    /// What the user said while the ask was pending.
    Spoken(String),
    /// A stop command said while the ask was pending.
    Stop,
    /// A `recorder` of the asked scene finished its take.
    Take(Result<ReferenceFacts, String>),
    /// The scene was replaced or cleared.
    Replaced,
}

struct Scene {
    root: Node,
    title: Option<String>,
    /// The `rev` of the `scene` message that showed it.
    scene_rev: u64,
    allow: Allow,
    /// Built by the host (a workflow step): every node trusted, events go
    /// to the workflow.
    trusted: bool,
}

struct AskSlot {
    id: u64,
    scene_rev: u64,
    tx: mpsc::UnboundedSender<Answer>,
}

struct Card {
    n: u64,
    approval: Approval,
    checked: bool,
    answering: bool,
    /// Its moment passed unanswered: kept in the waiting list rather than
    /// shown over the stage ([`Stage::set_approvals_waiting`]).
    waiting: bool,
}

/// A message a watch could not show (the stage was busy): its `reply_draft`
/// start, offered from the waiting list.
struct PendingDraft {
    n: u64,
    /// One per discussion: a later message replaces it.
    key: String,
    title: String,
    preview: String,
    args: Map<String, Value>,
}

struct Source {
    path: PathBuf,
}

/// A playback a player started (`play_player`).
struct PlayerRun {
    node: String,
    run: u64,
    /// Where in the clip it was at `since` (a start further in, a seek).
    base: f64,
    since: std::time::Instant,
    secs: Option<f64>,
    /// The host reports its end; otherwise it ends after `secs`.
    tracked: bool,
    /// Paused by the user since then (its place kept).
    paused_at: Option<std::time::Instant>,
    /// Time spent paused before, not counted as played.
    paused_for: std::time::Duration,
    /// The host can pause it.
    pausable: bool,
    /// What the player showed when it started (its clip and length): a
    /// re-shown player with other ones shows other audio (an edit), so it
    /// is not shown playing.
    shown: (Option<String>, Option<f64>),
}

/// A player node's clip and length, as shown.
fn shown_of(n: &Node) -> (Option<String>, Option<f64>) {
    (
        n.props
            .get("clip")
            .and_then(Value::as_str)
            .map(String::from),
        n.props.get("durationSecs").and_then(Value::as_f64),
    )
}

/// What a player node plays.
fn player_clip(node: &Node) -> Option<HostClip> {
    if node.kind != "player" {
        return None;
    }
    Some(match node.props.get("clip").and_then(Value::as_str)? {
        "reference-original" => HostClip::ReferenceOriginal,
        "reference-cleaned" => HostClip::ReferenceCleaned,
        "designed" => HostClip::Designed,
        crate::workflows::voice_message::CLIP => HostClip::VoiceMessage,
        c if crate::workflows::generated_audio::id_of_clip(c).is_some() => {
            HostClip::Generated(crate::workflows::generated_audio::id_of_clip(c)?.to_string())
        }
        c => match (
            crate::isolation::IsolationClip::parse(c),
            crate::editing::EditClip::parse(c),
        ) {
            (Some(i), _) => HostClip::Isolation(i),
            (None, Some(e)) => HostClip::Edited(e),
            (None, None) => HostClip::Reference,
        },
    })
}

/// Terminal `input` events taken in one second; the rest is dropped.
pub const TERMINAL_INPUTS_PER_SECOND: u32 = 120;

struct Inner {
    /// The second being counted and the terminal inputs taken in it.
    terminal_inputs: (std::time::Instant, u32),
    brain: Option<super::protocol::BrainBadge>,
    /// Active speech-to-text and speech-synthesis models (`Stage::set_models`).
    models: (Option<ModelCard>, Option<ModelCard>),
    output_volume: Option<u8>,
    /// The active cloned voice's display name (`Stage::set_active_voice`).
    active_voice: Option<String>,
    /// Work going on in the background (`Stage::set_work` /
    /// `Stage::set_work_with_actions`): its line, progress, and optional Stop
    /// and Edit labels.
    work: Option<(String, Option<f32>, Option<String>, Option<String>)>,
    /// Whether back and forward can move ([`Stage::set_nav`]).
    nav: (bool, bool),
    installation: Option<InstallationStatus>,
    /// When an install status was last passed on to the page (the strip,
    /// the step's block, the install scene): [`INSTALL_UPDATE_EVERY`].
    install_forwarded: Option<std::time::Instant>,
    /// `installation` is newer than what the page was last sent (held back
    /// by the cadence): the trailing flush delivers it.
    install_held: bool,
    /// A trailing flush of the held status is scheduled.
    install_flush: bool,
    /// The last "ignored" shown: its reason, count and time (repeats collapse).
    last_ignored: Option<(String, u32, std::time::Instant)>,
    /// The action the last "ignored" line offered: its nonce and when.
    ignored_offer: Option<(String, std::time::Instant)>,
    /// The model whose install the workflow step on screen shows.
    install_shown: Option<String>,
    rev: u64,
    scene: Option<Scene>,
    presence: PresenceState,
    /// What a press on the presence does now, as the host last said.
    press: Option<PressAction>,
    /// What the `tool` state is doing, for the spoken status.
    activity: Option<Activity>,
    style: PresenceStyle,
    locale: String,
    /// The interface language, when chosen: the page's own words.
    ui_locale: Option<String>,
    /// Live captions (what was heard, what the assistant says) are sent:
    /// off unless the user asked for them (`stage.captions` in the app).
    captions: bool,
    pages: usize,
    /// Of `pages`, those shown inside the app's own window (`hello.embedded`).
    embedded: usize,
    ask: Option<AskSlot>,
    next_ask: u64,
    /// Checkbox states of the scene's `confirm` nodes.
    checked: HashMap<String, bool>,
    /// Current values of the scene's `range` nodes.
    ranges: HashMap<String, (f64, f64)>,
    /// The player last started (by a press, a word or the host): a
    /// workflow reads it to know which item "this one" is.
    last_player: Option<String>,
    sources: HashMap<String, Source>,
    next_source: u64,
    cards: Vec<Card>,
    next_card: u64,
    pending: Vec<PendingDraft>,
    /// The recorder recording now and the token that stops its take.
    recording: Option<(String, CancellationToken)>,
    /// The player whose playback sounds now: every scene shown carries its
    /// state, so a step shown again never resets it.
    player: Option<PlayerRun>,
    /// A player whose start is being asked of the host: a second press
    /// meanwhile starts nothing.
    player_starting: Option<String>,
    /// A Stop came for the player still starting: its playback is stopped
    /// as soon as the host has begun it.
    player_stop_asked: bool,
    /// How the last player's playback ended (its node), until another
    /// starts: "listen one after the other" stops on a Stop.
    last_end: Option<(String, PlayEnd)>,
    next_run: u64,
    /// A workflow is running: its trusted scenes own the stage and model
    /// scenes are refused. Events on its scenes go here.
    workflow: Option<mpsc::UnboundedSender<Answer>>,
    /// The web pages recent turns used (turn id, pages), newest last: what
    /// `show_sources` shows and the only links a press may open.
    links: std::collections::VecDeque<(String, Vec<WebSource>)>,
    /// The paste on screen (its scene is the current one), if any.
    paste: Option<PasteView>,
    /// Host scenes and host updates the scene check refused (what was
    /// refused, newest last, 50 kept): a host scene must never be one its
    /// own server rejects ([`Stage::host_rejections`]).
    rejections: Vec<String>,
}

/// What a press on back (`false`) or forward (`true`) does.
pub type NavHandler = Box<dyn Fn(bool) + Send + Sync>;

/// What a press on one of the three model cards above the presence does.
pub type ModelsHandler = Box<dyn Fn(ModelCardKind) + Send + Sync>;

/// The same "ignored" reason within this long is one line, counted.
pub const IGNORED_COLLAPSE: std::time::Duration = std::time::Duration::from_secs(4);

/// Turns whose web pages are kept.
pub const KEPT_SOURCE_TURNS: usize = 20;
/// Pages kept per turn.
pub const MAX_SOURCES_PER_TURN: usize = 30;

/// Opens a web page in the user's default browser. Called only on a real
/// press on a list item, for a page a turn used.
pub trait LinkHost: Send + Sync + 'static {
    fn open(&self, url: &str) -> crate::ApiResult<()>;
}

/// Why `ui_ask` could not start.
#[derive(Debug, Clone, PartialEq)]
pub enum AskError {
    Invalid(Vec<SceneError>),
    /// Another ask is pending.
    Busy,
}

/// A pending ask: its answers, until dropped.
pub struct Ask {
    rx: mpsc::UnboundedReceiver<Answer>,
    stage: Arc<Stage>,
    id: u64,
    pub rev: u64,
}

impl Ask {
    pub async fn next(&mut self) -> Option<Answer> {
        self.rx.recv().await
    }
}

impl Drop for Ask {
    fn drop(&mut self) {
        let mut g = self.stage.lock();
        if g.ask.as_ref().is_some_and(|a| a.id == self.id) {
            g.ask = None;
        }
        self.stage.note_attention(&g);
    }
}

/// Counts a connected page until dropped (`counted` false: a developer
/// driver's connection, which counts for nothing).
pub struct PageGuard(Arc<Stage>, bool, bool);

impl Drop for PageGuard {
    fn drop(&mut self) {
        if !self.2 {
            return;
        }
        let mut g = self.0.lock();
        g.pages = g.pages.saturating_sub(1);
        if self.1 {
            g.embedded = g.embedded.saturating_sub(1);
        }
        drop(g);
        self.0.emit_install_shown();
    }
}

pub struct Stage {
    /// The stage itself, for work it schedules on its own (the install
    /// status's trailing flush).
    me: std::sync::Weak<Self>,
    session_id: String,
    inner: Mutex<Inner>,
    tx: broadcast::Sender<Arc<str>>,
    reference: OnceLock<Arc<dyn ReferenceHost>>,
    approvals: OnceLock<Arc<dyn ApprovalHost>>,
    presence_host: OnceLock<Arc<dyn PresenceHost>>,
    ignored_host: OnceLock<Arc<dyn IgnoredHost>>,
    volume_events: OnceLock<mpsc::UnboundedSender<Option<u8>>>,
    active_voice_clear: OnceLock<Arc<dyn Fn() + Send + Sync>>,
    work_stop: OnceLock<Arc<dyn Fn() + Send + Sync>>,
    work_edit: OnceLock<Arc<dyn Fn() + Send + Sync>>,
    nav_handler: OnceLock<NavHandler>,
    models_handler: OnceLock<ModelsHandler>,
    /// The model whose install a workflow step shows now, sent on change
    /// (the app's banner steps aside for it: one display per install).
    install_events: OnceLock<mpsc::UnboundedSender<Option<String>>>,
    /// The last value sent on `install_events`.
    install_sent: Mutex<Option<String>>,
    /// Cancel and Retry pressed on the install scene, for the app.
    install_actions: OnceLock<mpsc::UnboundedSender<super::install_scene::InstallAction>>,
    /// Something on the stage waits for the user ([`Stage::needs_user`]),
    /// sent on change: the app brings the stage in front of a web page.
    attention: std::sync::atomic::AtomicBool,
    attention_events: OnceLock<mpsc::UnboundedSender<bool>>,
    link_host: OnceLock<Arc<dyn LinkHost>>,
    paste_store: OnceLock<Arc<PasteStore>>,
    paste_host: OnceLock<Arc<dyn PasteHost>>,
    /// The developer driver's host (debug builds only, `super::dev`).
    #[cfg(debug_assertions)]
    dev_host: OnceLock<Arc<dyn super::dev::DevHost>>,
    /// The files the user chose in the picker, for this session of the app
    /// (`workflows::selection`).
    selection: std::sync::Mutex<Option<crate::workflows::selection::Selection>>,
}

/// What the action an "ignored" line offers does, on the host: turn the
/// owner's voice filter off (`owner.voiceGate`, a user-only setting) through
/// the settings' one apply path. Reached only by a click on the line the
/// host offered, with its nonce: never by a model scene, a spoken answer or
/// a tool.
#[async_trait::async_trait]
pub trait IgnoredHost: Send + Sync + 'static {
    async fn turn_off_voice_filter(&self) -> crate::ApiResult<()>;
}

/// The install slot's progress reaches the page at most this often (four
/// a second): the downloader reports ten times a second, and each report
/// would patch the step's block, the install scene and the strip. A new
/// phase, another model and an outcome always pass at once; a status held
/// back is delivered when its turn comes even if no report follows (a
/// stalled download still shows its last bytes), and the snapshot a page
/// connecting gets is always the latest status.
pub const INSTALL_UPDATE_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

/// How long the action an "ignored" line offered can be pressed.
pub const IGNORED_OFFER_TTL: std::time::Duration = std::time::Duration::from_secs(60);

/// What a press on the presence (`host-presence`) does, on the host: the
/// same rule as a click on the app's voice animation.
#[async_trait::async_trait]
pub trait PresenceHost: Send + Sync + 'static {
    /// `expected`: the action the page showed when the user pressed; the
    /// host acts only if it is still the current one (an answer that just
    /// ended must not turn a "stop" into a "pause").
    async fn press(&self, expected: Option<PressAction>) -> crate::ApiResult<()>;
}

impl Stage {
    pub fn new(locale: &str) -> Arc<Self> {
        let (tx, _) = broadcast::channel(CHANNEL);
        let session_id = crate::token::random_hex(8).unwrap_or_else(|_| "session".into());
        Arc::new_cyclic(|me| Self {
            me: me.clone(),
            session_id,
            inner: Mutex::new(Inner {
                output_volume: None,
                active_voice: None,
                work: None,
                brain: None,
                models: (None, None),
                nav: (false, false),
                installation: None,
                install_forwarded: None,
                install_held: false,
                install_flush: false,
                last_ignored: None,
                ignored_offer: None,
                install_shown: None,
                rev: 0,
                scene: None,
                presence: PresenceState::Idle,
                press: None,
                activity: None,
                style: PresenceStyle::default(),
                locale: locale.into(),
                ui_locale: None,
                captions: false,
                pages: 0,
                embedded: 0,
                ask: None,
                next_ask: 1,
                checked: HashMap::new(),
                ranges: HashMap::new(),
                last_player: None,
                sources: HashMap::new(),
                next_source: 1,
                cards: Vec::new(),
                next_card: 1,
                pending: Vec::new(),
                recording: None,
                terminal_inputs: (std::time::Instant::now(), 0),
                player: None,
                player_starting: None,
                player_stop_asked: false,
                last_end: None,
                next_run: 0,
                workflow: None,
                links: std::collections::VecDeque::new(),
                paste: None,
                rejections: Vec::new(),
            }),
            tx,
            reference: OnceLock::new(),
            approvals: OnceLock::new(),
            presence_host: OnceLock::new(),
            ignored_host: OnceLock::new(),
            volume_events: OnceLock::new(),
            active_voice_clear: OnceLock::new(),
            work_stop: OnceLock::new(),
            work_edit: OnceLock::new(),
            nav_handler: OnceLock::new(),
            models_handler: OnceLock::new(),
            install_events: OnceLock::new(),
            install_sent: Mutex::new(None),
            install_actions: OnceLock::new(),
            attention: std::sync::atomic::AtomicBool::new(false),
            attention_events: OnceLock::new(),
            link_host: OnceLock::new(),
            paste_store: OnceLock::new(),
            paste_host: OnceLock::new(),
            #[cfg(debug_assertions)]
            dev_host: OnceLock::new(),
            selection: std::sync::Mutex::new(None),
        })
    }

    /// Where a press on a source opens it. Set once.
    pub fn set_link_host(&self, host: Arc<dyn LinkHost>) {
        let _ = self.link_host.set(host);
    }

    /// Keeps the web pages turn `turn_id` used (nothing when empty).
    pub fn remember_sources(&self, turn_id: &str, sources: Vec<WebSource>) {
        if sources.is_empty() {
            return;
        }
        let mut g = self.lock();
        let mut kept: Vec<WebSource> = Vec::new();
        crate::web_source::merge(&mut kept, sources);
        kept.truncate(MAX_SOURCES_PER_TURN);
        g.links.retain(|(t, _)| t != turn_id);
        g.links.push_back((turn_id.to_string(), kept));
        while g.links.len() > KEPT_SOURCE_TURNS {
            g.links.pop_front();
        }
    }

    /// The pages of the `back`-th most recent turn that used the web (0:
    /// the last one), with its turn id.
    pub fn sources(&self, back: usize) -> Option<(String, Vec<WebSource>)> {
        self.lock().links.iter().rev().nth(back).cloned()
    }

    /// Whether `url` is a page a kept turn used.
    pub fn is_known_source(&self, url: &str) -> bool {
        self.lock()
            .links
            .iter()
            .any(|(_, v)| v.iter().any(|s| s.url == url))
    }

    /// A press on a list item's `open`: the page opens in the user's
    /// browser only if a turn used it; anything else is refused with a
    /// toast. Never called without a page's event.
    fn open_link(self: &Arc<Self>, url: &str) {
        if !self.is_known_source(url) {
            log::info!("stage: a link that no answer used was not opened");
            return self.toast(
                Tone::Warning,
                "This link is not one of the pages the answers used: it was not opened.",
                Some(6000),
            );
        }
        let Some(host) = self.link_host.get().cloned() else {
            return log::warn!("stage: no host to open links with");
        };
        if let Err(e) = host.open(url) {
            self.toast(Tone::Warning, &e.shown(self.lang()), Some(6000));
        }
    }

    /// The host's reference pipeline: recorder, player and range blocks
    /// act through it. Set once.
    pub fn set_reference_host(&self, host: Arc<dyn ReferenceHost>) {
        let _ = self.reference.set(host);
    }

    /// Where answers to approval cards go. Set once.
    pub fn set_approval_host(&self, host: Arc<dyn ApprovalHost>) {
        let _ = self.approvals.set(host);
    }

    /// Where presses on the presence go. Set once.
    pub fn set_presence_host(&self, host: Arc<dyn PresenceHost>) {
        let _ = self.presence_host.set(host);
    }

    /// Where the action of an "ignored" line goes. Set once.
    pub fn set_ignored_host(&self, host: Arc<dyn IgnoredHost>) {
        let _ = self.ignored_host.set(host);
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn send(&self, msg: &ServerMsg) {
        let _ = self.tx.send(Arc::from(msg.to_json()));
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn set_locale(&self, locale: &str) {
        self.lock().locale = locale.into();
    }

    /// The interface language for the page's own words, sent in the next
    /// `welcome` (a page connected now keeps its words until it reconnects:
    /// the app's frame reloads with the app's window when it changes).
    pub fn set_ui_locale(&self, ui_locale: Option<&str>) {
        self.lock().ui_locale = ui_locale.map(str::to_owned);
    }

    /// The assistant's language: what the host's own texts are in.
    fn lang(&self) -> cs_lang::Lang {
        cs_lang::Lang::from_code(&self.lock().locale)
    }

    pub fn locale(&self) -> String {
        self.lock().locale.clone()
    }

    pub fn pages(&self) -> usize {
        self.lock().pages
    }

    /// Pages open in a browser, not inside the app's window: whether the
    /// stage's own browser window is showing.
    pub fn browser_pages(&self) -> usize {
        let g = self.lock();
        g.pages.saturating_sub(g.embedded)
    }

    pub fn rev(&self) -> u64 {
        self.lock().rev
    }

    /// The current scene, as the page has it (tests, the demo).
    pub fn scene(&self) -> Option<Node> {
        self.lock().scene.as_ref().map(|s| s.root.clone())
    }

    fn scene_msg(g: &Inner) -> ServerMsg {
        ServerMsg::Scene {
            rev: g.rev,
            root: g.scene.as_ref().map(|s| s.root.clone()),
            title: g.scene.as_ref().and_then(|s| s.title.clone()),
        }
    }

    fn cards_msg(g: &Inner) -> ServerMsg {
        let lang = cs_lang::Lang::from_code(&g.locale);
        ServerMsg::Cards {
            cards: g
                .cards
                .iter()
                .filter(|c| !c.answering && !c.waiting)
                .map(|c| approvals::card(c.n, &c.approval, lang))
                .collect(),
        }
    }

    fn pending_msg(g: &Inner) -> ServerMsg {
        let lang = cs_lang::Lang::from_code(&g.locale);
        let mut items: Vec<Node> = g
            .cards
            .iter()
            .filter(|c| c.waiting && !c.answering)
            .map(|c| approvals::card(c.n, &c.approval, lang))
            .collect();
        items.extend(g.pending.iter().map(|d| pending_node(d, lang)));
        ServerMsg::Pending {
            badge: cs_lang::tr!(lang, approvals::pending::BADGE, n = items.len()),
            heading: cs_lang::tr!(lang, approvals::pending::HEADING),
            items,
        }
    }

    /// The cards and the waiting list, to every page.
    fn send_cards(&self, g: &Inner) {
        self.send(&Self::cards_msg(g));
        self.send(&Self::pending_msg(g));
    }

    fn snapshot(g: &Inner) -> Vec<String> {
        let mut messages = vec![
            Self::scene_msg(g).to_json(),
            Self::cards_msg(g).to_json(),
            Self::pending_msg(g).to_json(),
            ServerMsg::Presence {
                state: g.presence,
                style: g.style,
                press: g.press,
                activity: g.activity,
            }
            .to_json(),
        ];
        if let Some(percent) = g.output_volume {
            messages.push(
                ServerMsg::OutputVolume {
                    percent: Some(percent),
                }
                .to_json(),
            );
        }
        if let Some(name) = &g.active_voice {
            messages.push(
                ServerMsg::ActiveVoice {
                    name: Some(name.clone()),
                }
                .to_json(),
            );
        }
        if let Some((label, fraction, stop_label, edit_label)) = &g.work {
            messages.push(
                ServerMsg::Work {
                    label: Some(label.clone()),
                    fraction: *fraction,
                    stop_label: stop_label.clone(),
                    edit_label: edit_label.clone(),
                }
                .to_json(),
            );
        }
        if g.nav != (false, false) {
            messages.push(
                ServerMsg::Nav {
                    back: g.nav.0,
                    forward: g.nav.1,
                }
                .to_json(),
            );
        }
        if let Some(status) = &g.installation {
            messages.push(
                ServerMsg::Installation {
                    status: status.clone(),
                }
                .to_json(),
            );
        }
        messages.push(
            ServerMsg::Models {
                stt: g.models.0.clone(),
                tts: g.models.1.clone(),
            }
            .to_json(),
        );
        messages.push(
            ServerMsg::Brain {
                brain: g.brain.clone(),
            }
            .to_json(),
        );
        messages
    }

    /// The host's active speech-to-text and speech-synthesis models.
    pub fn set_models(&self, stt: Option<ModelCard>, tts: Option<ModelCard>) {
        let next = (stt, tts);
        let mut g = self.lock();
        if g.models != next {
            g.models = next.clone();
            self.send(&ServerMsg::Models {
                stt: next.0,
                tts: next.1,
            });
        }
    }

    /// The active speech-to-text and speech-synthesis model cards last pushed.
    pub fn current_models(&self) -> (Option<ModelCard>, Option<ModelCard>) {
        self.lock().models.clone()
    }

    /// What a press on one of the three model cards above the presence does:
    /// set once by the workflow engine.
    pub fn on_models(&self, f: ModelsHandler) {
        let _ = self.models_handler.set(f);
    }

    /// The host's current brain card, built from `report`.
    pub fn set_brain(&self, report: &crate::brains::BrainsReport) {
        self.set_brain_badge(super::protocol::BrainBadge::from_report(report));
    }

    /// Updates the stage's brain card directly from a pre-built badge (used
    /// when the host builds the cards and the model snapshot together).
    pub fn set_brain_badge(&self, brain: Option<super::protocol::BrainBadge>) {
        let mut g = self.lock();
        if g.brain != brain {
            g.brain = brain.clone();
            self.send(&ServerMsg::Brain { brain });
        }
    }

    /// The active brain badge last pushed to the stage.
    pub fn current_brain(&self) -> Option<super::protocol::BrainBadge> {
        self.lock().brain.clone()
    }

    /// Count of approval cards currently waiting for a user click.
    pub fn pending_approvals_count(&self) -> usize {
        self.lock().cards.iter().filter(|c| !c.answering).count()
    }

    /// Whether back and forward can move now (the workflow engine says).
    pub fn set_nav(&self, back: bool, forward: bool) {
        let mut g = self.lock();
        if g.nav != (back, forward) {
            g.nav = (back, forward);
            self.send(&ServerMsg::Nav { back, forward });
        }
    }

    /// What the back (`false`) and forward (`true`) controls do: set once
    /// by the workflow engine.
    pub fn on_nav(&self, f: NavHandler) {
        let _ = self.nav_handler.set(f);
    }

    pub fn watch_volume_controls(&self) -> mpsc::UnboundedReceiver<Option<u8>> {
        let (tx, rx) = mpsc::unbounded_channel();
        self.volume_events
            .set(tx)
            .expect("only one system volume host");
        rx
    }

    pub fn display_volume(&self, percent: Option<u8>, acknowledge: bool) {
        let mut g = self.lock();
        if acknowledge || g.output_volume != percent {
            g.output_volume = percent;
            self.send(&ServerMsg::OutputVolume { percent });
        }
    }

    pub fn volume_visible(&self) -> bool {
        self.lock().output_volume.is_some()
    }

    pub fn volume_on_screen(&self) -> bool {
        let g = self.lock();
        g.output_volume.is_some() && g.pages > 0
    }

    /// Shows the strip of work going on in the background (`None`: hides
    /// it). Sent only when the line, whole percent, or Stop label changes.
    pub fn set_work(&self, label: Option<String>, fraction: Option<f32>) {
        self.set_work_with_stop(label, fraction, None);
    }

    /// Shows the background work strip with an optional Stop button label
    /// (pressed as `host-work` `press` `"stop"`).
    pub fn set_work_with_stop(
        &self,
        label: Option<String>,
        fraction: Option<f32>,
        stop_label: Option<String>,
    ) {
        self.set_work_with_actions(label, fraction, stop_label, None);
    }

    /// Shows the background work strip with optional Stop and Edit button
    /// labels (pressed as `host-work` `press` `"stop"` / `"edit"`).
    pub fn set_work_with_actions(
        &self,
        label: Option<String>,
        fraction: Option<f32>,
        stop_label: Option<String>,
        edit_label: Option<String>,
    ) {
        let fraction = fraction.map(|f| (f.clamp(0.0, 1.0) * 100.0).floor() / 100.0);
        let next = label.map(|l| (l, fraction, stop_label, edit_label));
        let mut g = self.lock();
        if g.work != next {
            g.work = next.clone();
            let (label, fraction, stop_label, edit_label) = match next {
                Some((l, f, s, e)) => (Some(l), f, s, e),
                None => (None, None, None, None),
            };
            self.send(&ServerMsg::Work {
                label,
                fraction,
                stop_label,
                edit_label,
            });
        }
    }

    /// Called when the user clicks the Stop button on the background work strip.
    pub fn on_work_stop(&self, f: Arc<dyn Fn() + Send + Sync>) {
        let _ = self.work_stop.set(f);
    }

    /// Called when the user clicks the Edit button on the background work strip.
    pub fn on_work_edit(&self, f: Arc<dyn Fn() + Send + Sync>) {
        let _ = self.work_edit.set(f);
    }

    /// The line of the work strip shown now, if any.
    pub fn current_work(&self) -> Option<String> {
        self.lock().work.as_ref().map(|w| w.0.clone())
    }

    /// The Stop button label on the work strip shown now, if any.
    pub fn current_work_stop(&self) -> Option<String> {
        self.lock().work.as_ref().and_then(|w| w.2.clone())
    }

    /// Shows or clears the active cloned voice banner on the stage.
    pub fn set_active_voice(&self, name: Option<String>) {
        let mut g = self.lock();
        if g.active_voice != name {
            g.active_voice = name.clone();
            self.send(&ServerMsg::ActiveVoice { name });
        }
    }

    /// Called when the user dismisses the active voice banner on the stage.
    pub fn on_active_voice_clear(&self, f: Arc<dyn Fn() + Send + Sync>) {
        let _ = self.active_voice_clear.set(f);
    }

    pub fn set_installation(&self, status: InstallationStatus) {
        let mut g = self.lock();
        let changed = g.installation.as_ref().is_none_or(|p| {
            p.model != status.model || p.phase != status.phase || !status.running()
        });
        let due = g
            .install_forwarded
            .is_none_or(|t| t.elapsed() >= INSTALL_UPDATE_EVERY);
        g.installation = Some(status);
        if !changed && !due {
            g.install_held = true;
            if !g.install_flush {
                g.install_flush = true;
                let wait = g.install_forwarded.map_or(INSTALL_UPDATE_EVERY, |t| {
                    INSTALL_UPDATE_EVERY.saturating_sub(t.elapsed())
                });
                self.schedule_install_flush(wait);
            }
            return;
        }
        self.forward_installation(g);
    }

    /// Passes the slot's status on to the page: the message, the install
    /// scene, the step's block, and the shown install for the app.
    fn forward_installation(&self, mut g: MutexGuard<'_, Inner>) {
        let Some(status) = g.installation.clone() else {
            return;
        };
        g.install_forwarded = Some(std::time::Instant::now());
        g.install_held = false;
        self.send(&ServerMsg::Installation { status });
        self.put_install_scene(&mut g);
        drop(g);
        self.show_install_progress();
        self.emit_install_shown();
    }

    /// Delivers a held status after `wait`, on the runtime when the caller
    /// is on one (the downloader may report from a thread of its own).
    fn schedule_install_flush(&self, wait: std::time::Duration) {
        let me = self.me.clone();
        let flush = move || {
            if let Some(stage) = me.upgrade() {
                stage.flush_installation();
            }
        };
        match tokio::runtime::Handle::try_current() {
            Ok(rt) => {
                rt.spawn(async move {
                    tokio::time::sleep(wait).await;
                    flush();
                });
            }
            Err(_) => {
                std::thread::spawn(move || {
                    std::thread::sleep(wait);
                    flush();
                });
            }
        }
    }

    fn flush_installation(&self) {
        let mut g = self.lock();
        g.install_flush = false;
        if g.install_held {
            self.forward_installation(g);
        }
    }

    /// The install scene, in place of the idle view: put, updated, or
    /// taken away, as the slot's status changes. Only where nothing needs
    /// the user more (a workflow, an approval card, a scene of the model's,
    /// another trusted scene): the page's strip shows the install then.
    fn put_install_scene(&self, g: &mut Inner) {
        use super::install_scene as is;
        let Some(s) = g.installation.clone() else {
            return;
        };
        let ours = g.scene.as_ref().is_some_and(|x| x.root.id == is::ROOT);
        let free = g.workflow.is_none() && g.cards.is_empty() && (ours || g.scene.is_none());
        if !free {
            return;
        }
        if s.phase == crate::model_install::InstallationPhase::Cancelled {
            if ours {
                self.put_scene(g, None, None, Allow::Blocks);
            }
            return;
        }
        let root = is::scene(&s, cs_lang::Lang::from_code(&g.locale));
        // The same shape: only the progress and the title change.
        if ours && g.scene.as_ref().is_some_and(|x| same_shape(&x.root, &root)) {
            let ops: Vec<Op> = root
                .walk()
                .iter()
                .map(|n| Op::Set {
                    id: n.id.clone(),
                    props: n.props.clone(),
                })
                .collect();
            if let Some(x) = g.scene.as_ref()
                && let Ok(tree) = scene::apply_ops(&x.root, &ops, x.allow, &Self::bindings(g))
            {
                self.commit_patch(g, tree, ops);
                return;
            }
        }
        self.put_scene(g, Some(root), None, Allow::Blocks);
    }

    /// The install scene, once its outcome was seen: gone (the idle view
    /// comes back), unless something replaced it already.
    pub fn clear_install_scene(&self) {
        let mut g = self.lock();
        if g.scene
            .as_ref()
            .is_some_and(|x| x.root.id == super::install_scene::ROOT)
        {
            self.put_scene(&mut g, None, None, Allow::Blocks);
        }
    }

    /// The workflow step on screen shows the install of `model` (its
    /// `answer` progress block follows the install slot's status), or none.
    pub fn set_install_shown(&self, model: Option<String>) {
        let mut g = self.lock();
        g.install_shown = model;
        drop(g);
        self.emit_install_shown();
        self.show_install_progress();
    }

    /// The model whose install the stage shows now: the workflow step's,
    /// else a running install while a page is connected (the install
    /// scene, or the page's strip when something needs the user more).
    pub fn shown_install(&self) -> Option<String> {
        let g = self.lock();
        Self::shown_of(&g)
    }

    fn shown_of(g: &Inner) -> Option<String> {
        use crate::model_install::InstallationPhase as P;
        // A failure has one report: the install scene when it is on
        // screen (the reason and Retry), else the window's banner.
        if let Some(s) = g.installation.as_ref().filter(|s| s.phase == P::Failed) {
            let scene = g
                .scene
                .as_ref()
                .is_some_and(|x| x.root.id == super::install_scene::ROOT);
            return (scene && g.pages > 0).then(|| s.model.clone());
        }
        g.install_shown.clone().or_else(|| {
            g.installation
                .as_ref()
                .filter(|s| s.running() && g.pages > 0)
                .map(|s| s.model.clone())
        })
    }

    /// Sends [`Stage::shown_install`] to the app when it changed.
    fn emit_install_shown(&self) {
        let now = self.shown_install();
        let mut sent = self.install_sent.lock().unwrap_or_else(|e| e.into_inner());
        if *sent != now {
            *sent = now.clone();
            if let Some(tx) = self.install_events.get() {
                let _ = tx.send(now);
            }
        }
    }

    /// Cancel and Retry pressed on the install scene. Once.
    pub fn watch_install_actions(
        &self,
    ) -> mpsc::UnboundedReceiver<super::install_scene::InstallAction> {
        let (tx, rx) = mpsc::unbounded_channel();
        if self.install_actions.set(tx).is_err() {
            log::warn!("stage: the install actions are already watched");
        }
        rx
    }

    fn install_event(&self, id: &str, name: EventName) {
        use super::install_scene as is;
        if name != EventName::Press {
            return;
        }
        let g = self.lock();
        let on_screen = g.scene.as_ref().is_some_and(|s| s.root.find(id).is_some());
        let model = g.installation.as_ref().map(|s| s.model.clone());
        drop(g);
        if !on_screen {
            return log::info!("stage: a press on an install button that is gone dropped");
        }
        let action = match (id, model) {
            (is::CANCEL, _) => is::InstallAction::Cancel,
            (is::RETRY, Some(m)) => is::InstallAction::Retry(m),
            _ => return,
        };
        log::info!("stage: install {action:?} pressed");
        if let Some(tx) = self.install_actions.get() {
            let _ = tx.send(action);
        }
    }

    /// Changes of [`Stage::shown_install`], for the app's window. Once.
    pub fn watch_install_shown(&self) -> mpsc::UnboundedReceiver<Option<String>> {
        let (tx, rx) = mpsc::unbounded_channel();
        if self.install_events.set(tx).is_err() {
            log::warn!("stage: the shown install is already watched");
        }
        rx
    }

    /// The shown install's status into the step's progress block.
    fn show_install_progress(&self) {
        let props = {
            let g = self.lock();
            let Some(s) = g
                .installation
                .as_ref()
                .filter(|s| g.install_shown.as_deref() == Some(s.model.as_str()))
            else {
                return;
            };
            s.progress_props(cs_lang::Lang::from_code(&g.locale))
        };
        self.host_set("answer", props);
    }

    /// A page passed `hello`: its welcome and snapshot, the stream that
    /// continues them, and the guard that counts it.
    pub fn connect(self: &Arc<Self>) -> (Vec<String>, broadcast::Receiver<Arc<str>>, PageGuard) {
        self.connect_page(false)
    }

    /// [`connect`](Self::connect), saying whether the page is the one
    /// inside the app's window.
    pub fn connect_page(
        self: &Arc<Self>,
        embedded: bool,
    ) -> (Vec<String>, broadcast::Receiver<Arc<str>>, PageGuard) {
        self.connect_counted(embedded, true)
    }

    /// A developer driver's connection (debug builds only): it receives
    /// everything a page does and may send events, but counts as no page,
    /// so the app's own framed page, the browser window and whether the
    /// stage is seen are as without it.
    #[cfg(debug_assertions)]
    pub fn connect_dev(
        self: &Arc<Self>,
    ) -> (Vec<String>, broadcast::Receiver<Arc<str>>, PageGuard) {
        self.connect_counted(false, false)
    }

    fn connect_counted(
        self: &Arc<Self>,
        embedded: bool,
        counted: bool,
    ) -> (Vec<String>, broadcast::Receiver<Arc<str>>, PageGuard) {
        let mut g = self.lock();
        if counted {
            g.pages += 1;
            if embedded {
                g.embedded += 1;
            }
        }
        let rx = self.tx.subscribe();
        let mut first = vec![
            ServerMsg::Welcome {
                protocol: PROTOCOL,
                session_id: self.session_id.clone(),
                locale: g.locale.clone(),
                theme: "auto".into(),
                ui_locale: g.ui_locale.clone(),
            }
            .to_json(),
        ];
        first.extend(Self::snapshot(&g));
        drop(g);
        self.emit_install_shown();
        (first, rx, PageGuard(self.clone(), embedded, counted))
    }

    /// The snapshot again, for `resync` or a page that lagged.
    pub fn resync(&self) -> Vec<String> {
        Self::snapshot(&self.lock())
    }

    fn bindings(g: &Inner) -> Bindings {
        Bindings {
            sources: g.sources.keys().cloned().collect(),
            pastes: g.paste.iter().map(|p| p.pasted.id.clone()).collect(),
        }
    }

    /// Replaces the scene (the caller holds the lock). A pending ask on the
    /// old scene learns it was replaced.
    fn put_scene(&self, g: &mut Inner, root: Option<Node>, title: Option<String>, allow: Allow) {
        let root = root.map(|mut r| {
            Self::overlay_player(g, &mut r);
            r
        });
        g.rev += 1;
        let rev = g.rev;
        g.scene = root.map(|root| Scene {
            trusted: root.trusted,
            root,
            title,
            scene_rev: rev,
            allow,
        });
        g.checked.clear();
        g.ranges.clear();
        if g.scene
            .as_ref()
            .is_none_or(|s| s.root.id != PASTE_ROOT || !s.trusted)
        {
            g.paste = None;
        }
        if let Some((_, stop)) = g.recording.take() {
            stop.cancel();
        }
        if let Some(a) = &g.ask
            && a.scene_rev != rev
        {
            let _ = a.tx.send(Answer::Replaced);
        }
        self.send(&Self::scene_msg(g));
        self.note_attention(g);
    }

    /// Waits for the user: a workflow step that asks something (anything
    /// but a progress step: a question, a form, a consent, a player, a
    /// result), a `ui_ask`, or a pending approval card.
    fn attention_of(g: &Inner) -> bool {
        let step = g.workflow.is_some()
            && g.scene.as_ref().is_some_and(|s| {
                s.trusted
                    && s.root
                        .walk()
                        .iter()
                        .any(|n| n.id == "answer" && n.kind != "progress")
            });
        step || g.ask.is_some() || g.cards.iter().any(|c| !c.waiting)
    }

    fn note_attention(&self, g: &Inner) {
        let now = Self::attention_of(g);
        if self
            .attention
            .swap(now, std::sync::atomic::Ordering::SeqCst)
            != now
            && let Some(tx) = self.attention_events.get()
        {
            let _ = tx.send(now);
        }
    }

    /// Something on the stage waits for the user now.
    pub fn needs_user(&self) -> bool {
        self.attention.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Changes of [`Stage::needs_user`], for the app's window. Once.
    pub fn watch_attention(&self) -> mpsc::UnboundedReceiver<bool> {
        let (tx, rx) = mpsc::unbounded_channel();
        if self.attention_events.set(tx).is_err() {
            log::warn!("stage: attention is already watched");
        }
        rx
    }

    fn checked_title(title: Option<&str>) -> Result<Option<String>, Vec<SceneError>> {
        match title.map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) if t.chars().count() > scene::MAX_TITLE_CHARS => {
                Err(vec![SceneError(format!(
                    "the title is longer than {} characters",
                    scene::MAX_TITLE_CHARS
                ))])
            }
            t => Ok(t.map(String::from)),
        }
    }

    fn no_workflow(g: &Inner) -> Result<(), Vec<SceneError>> {
        if g.workflow.is_some() {
            return Err(vec![SceneError(
                "a workflow is on screen and keeps it until it ends: relay the user's answers \
                 with workflow_answer (or workflow_back, workflow_cancel); ui_* works again once \
                 the workflow is over"
                    .into(),
            )]);
        }
        Ok(())
    }

    /// `ui_show` / `ui_custom`: a model's scene, checked, untrusted.
    pub fn show(
        &self,
        scene: &Value,
        title: Option<&str>,
        allow: Allow,
    ) -> Result<u64, Vec<SceneError>> {
        let title = Self::checked_title(title)?;
        let mut g = self.lock();
        Self::no_workflow(&g)?;
        let root = scene::parse_scene(scene, allow, &Self::bindings(&g))?;
        self.put_scene(&mut g, Some(root), title, allow);
        Ok(g.rev)
    }

    /// `ui_ask`: shows the scene and listens for its answer, atomically
    /// (no event can fall between the two).
    pub fn ask(self: &Arc<Self>, scene: &Value, title: Option<&str>) -> Result<Ask, AskError> {
        let title = Self::checked_title(title).map_err(AskError::Invalid)?;
        let mut g = self.lock();
        if g.ask.is_some() {
            return Err(AskError::Busy);
        }
        Self::no_workflow(&g).map_err(AskError::Invalid)?;
        let root = scene::parse_scene(scene, Allow::Blocks, &Self::bindings(&g))
            .map_err(AskError::Invalid)?;
        self.put_scene(&mut g, Some(root), title, Allow::Blocks);
        let (tx, rx) = mpsc::unbounded_channel();
        let id = g.next_ask;
        g.next_ask += 1;
        g.ask = Some(AskSlot {
            id,
            scene_rev: g.rev,
            tx,
        });
        self.note_attention(&g);
        Ok(Ask {
            rx,
            stage: self.clone(),
            id,
            rev: g.rev,
        })
    }

    /// `ui_patch`: the model's ops, applied to a copy and checked whole.
    pub fn patch(&self, ops: &Value) -> Result<u64, Vec<SceneError>> {
        let mut g = self.lock();
        let bindings = Self::bindings(&g);
        let ops = scene::parse_ops(ops, &bindings)?;
        Self::no_workflow(&g)?;
        let Some(s) = g.scene.as_ref() else {
            return Err(vec![SceneError(
                "nothing is shown: use ui_show first".into(),
            )]);
        };
        let tree = scene::apply_ops(&s.root, &ops, s.allow, &bindings)?;
        self.commit_patch(&mut g, tree, ops);
        Ok(g.rev)
    }

    fn commit_patch(&self, g: &mut Inner, tree: Node, ops: Vec<Op>) {
        g.rev += 1;
        if let Some(s) = g.scene.as_mut() {
            s.root = tree;
        }
        // Nodes that went away lose their state.
        let alive: Vec<String> = g
            .scene
            .as_ref()
            .map(|s| s.root.walk().iter().map(|n| n.id.clone()).collect())
            .unwrap_or_default();
        g.checked.retain(|k, _| alive.contains(k));
        g.ranges.retain(|k, _| alive.contains(k));
        self.send(&ServerMsg::Patch { rev: g.rev, ops });
        self.note_attention(g);
    }

    /// The player playing now, as a scene about to be shown must draw it:
    /// playing, how far it is, how long it lasts. A step shown again while
    /// its clip plays keeps that player playing.
    fn overlay_player(g: &Inner, root: &mut Node) {
        let Some(p) = &g.player else { return };
        let Some(n) = root
            .find_mut(&p.node)
            .filter(|n| n.kind == "player" && shown_of(n) == p.shown)
        else {
            return;
        };
        let state = if p.paused_at.is_some() {
            "paused"
        } else {
            "playing"
        };
        n.props.insert("state".into(), state.into());
        n.props.insert("elapsed".into(), json!(Self::elapsed_of(p)));
        if let Some(secs) = p.secs {
            n.props.insert("durationSecs".into(), json!(secs));
        }
    }

    fn elapsed_of(p: &PlayerRun) -> f64 {
        let now = p.paused_at.unwrap_or_else(std::time::Instant::now);
        let e = p.base
            + now
                .saturating_duration_since(p.since)
                .saturating_sub(p.paused_for)
                .as_secs_f64();
        let e = p.secs.map_or(e, |s| e.min(s));
        (e * 100.0).round() / 100.0
    }

    /// Plays player `id`'s clip, as a press on it does (a workflow's spoken
    /// "écoute la voix 1"). Returns once the sound started; the player shows
    /// playing from then until the host says the playback ended.
    /// The node id of the player last started on this stage.
    pub fn last_player(&self) -> Option<String> {
        self.lock().last_player.clone()
    }

    pub async fn play_player(self: &Arc<Self>, id: &str) -> crate::ApiResult<()> {
        let clip = {
            let g = self.lock();
            g.scene
                .as_ref()
                .and_then(|s| s.root.find(id))
                .and_then(|n| Self::file_clip(&g, n).or_else(|| player_clip(n)))
        }
        .ok_or_else(|| crate::ApiError::not_found("There is no such player."))?;
        self.start_player(id.to_string(), clip).await
    }

    /// Stops what player `id` plays (when it is the one playing).
    pub async fn stop_player(self: &Arc<Self>, id: &str) {
        let Some(host) = self.reference.get().cloned() else {
            return;
        };
        let untracked = {
            let mut g = self.lock();
            match &g.player {
                Some(p) if p.node == id => {
                    if p.tracked {
                        false
                    } else {
                        g.player = None;
                        true
                    }
                }
                // Still starting: stopped once it has begun.
                _ if g.player_starting.as_deref() == Some(id) => {
                    g.player_stop_asked = true;
                    return;
                }
                // Not the one playing: nothing of it sounds.
                other => {
                    return log::info!(
                        "stage: player {id}: stop ignored, the one playing is {:?}",
                        other.as_ref().map(|p| p.node.clone())
                    );
                }
            }
        };
        host.stop_playing().await;
        if untracked {
            self.host_set(id, json!({"state": "idle"}));
        }
    }

    /// Pauses what player `id` plays (when it is the one playing and the
    /// host can pause it); the player shows paused once the host says so.
    pub async fn pause_player(self: &Arc<Self>, id: &str) -> bool {
        let Some(host) = self.reference.get().cloned() else {
            return false;
        };
        let ours = self
            .lock()
            .player
            .as_ref()
            .is_some_and(|p| p.node == id && p.pausable && p.paused_at.is_none());
        if !ours {
            let g = self.lock();
            log::info!(
                "stage: player {id}: pause ignored (playing {:?}, pausable {:?}, paused {:?})",
                g.player.as_ref().map(|p| p.node.as_str()),
                g.player.as_ref().map(|p| p.pausable),
                g.player.as_ref().map(|p| p.paused_at.is_some()),
            );
            return false;
        }
        host.pause_playing().await
    }

    /// Resumes player `id` where it paused.
    pub async fn resume_player(self: &Arc<Self>, id: &str) -> bool {
        let Some(host) = self.reference.get().cloned() else {
            return false;
        };
        let ours = self
            .lock()
            .player
            .as_ref()
            .is_some_and(|p| p.node == id && p.paused_at.is_some());
        ours && host.resume_playing().await
    }

    /// The player playing or paused now, and whether it is paused.
    pub fn current_player(&self) -> Option<(String, bool)> {
        self.lock()
            .player
            .as_ref()
            .map(|p| (p.node.clone(), p.paused_at.is_some()))
    }

    /// How player `id`'s last playback ended, while no other started.
    pub fn player_end(&self, id: &str) -> Option<PlayEnd> {
        self.lock()
            .last_end
            .as_ref()
            .filter(|(n, _)| n == id)
            .map(|(_, e)| *e)
    }

    async fn start_player(self: &Arc<Self>, node: String, clip: HostClip) -> crate::ApiResult<()> {
        self.start_player_at(node, clip, 0.0).await
    }

    /// Moves player `id` to `secs` into its clip, as the user dragged its
    /// slider: the one playing or paused is moved (a paused one stays
    /// paused there); an idle one starts playing from there, as Play would
    /// (it plays only the clip its Play plays: no new capability, so a
    /// model scene's player may seek too). Clamped to the clip's length.
    pub async fn seek_player(self: &Arc<Self>, id: &str, secs: f64, clip: HostClip) {
        let Some(host) = self.reference.get().cloned() else {
            return;
        };
        if !secs.is_finite() {
            return;
        }
        enum What {
            Move { run: u64, secs: f64 },
            Start(f64),
            Nothing,
        }
        let what = {
            let g = self.lock();
            match &g.player {
                // Only a playback whose end the host reports can move: an
                // untracked one ends on a timer set from its start.
                Some(p) if p.node == id && p.tracked => What::Move {
                    run: p.run,
                    secs: p.secs.map_or(secs.max(0.0), |d| secs.clamp(0.0, d)),
                },
                Some(p) if p.node == id => What::Nothing,
                _ if g.player_starting.as_deref() == Some(id) => What::Nothing,
                _ => {
                    let d = g
                        .scene
                        .as_ref()
                        .and_then(|s| s.root.find(id))
                        .and_then(|n| n.props.get("durationSecs"))
                        .and_then(Value::as_f64);
                    What::Start(d.map_or(secs.max(0.0), |d| secs.clamp(0.0, d)))
                }
            }
        };
        match what {
            What::Nothing => {}
            What::Start(at) => {
                if let Err(e) = self.start_player_at(id.to_string(), clip, at).await {
                    self.toast(Tone::Warning, &e.shown(self.lang()), Some(6000));
                }
            }
            What::Move { run, secs } => {
                let Some(pos) = host.seek_playing(secs).await else {
                    return log::info!("stage: player {id} could not move");
                };
                let props = {
                    let mut g = self.lock();
                    let Some(p) = g.player.as_mut().filter(|p| p.run == run) else {
                        return;
                    };
                    let now = std::time::Instant::now();
                    p.base = p.secs.map_or(pos, |d| pos.clamp(0.0, d));
                    p.since = now;
                    p.paused_for = std::time::Duration::ZERO;
                    if p.paused_at.is_some() {
                        p.paused_at = Some(now);
                    }
                    let state = if p.paused_at.is_some() {
                        "paused"
                    } else {
                        "playing"
                    };
                    json!({"state": state, "elapsed": Self::elapsed_of(p)})
                };
                log::info!("stage: player {id} moved to {pos:.2} s");
                self.host_set(id, props);
            }
        }
    }

    /// [`Stage::start_player`], `start` seconds into the clip.
    async fn start_player_at(
        self: &Arc<Self>,
        node: String,
        clip: HostClip,
        start: f64,
    ) -> crate::ApiResult<()> {
        let host = self
            .reference
            .get()
            .cloned()
            .ok_or_else(|| crate::ApiError::unavailable("Nothing can play here."))?;
        let paused_here = self
            .lock()
            .player
            .as_ref()
            .is_some_and(|p| p.node == node && p.paused_at.is_some());
        if paused_here {
            // Play on a paused player: it resumes where it was.
            host.resume_playing().await;
            return Ok(());
        }
        {
            let mut g = self.lock();
            if g.player_starting.as_deref() == Some(node.as_str())
                || g.player.as_ref().is_some_and(|p| p.node == node)
            {
                // The same press twice (or a press and its spoken twin), or
                // a start while it already plays: one playback.
                return Ok(());
            }
            g.player_starting = Some(node.clone());
            g.player_stop_asked = false;
            g.last_player = Some(node.clone());
        }
        let r = if start > 0.0 {
            host.play_tracked_at(clip, start).await
        } else {
            host.play_tracked(clip).await
        };
        let stop_asked = {
            let mut g = self.lock();
            let mine = g.player_starting.as_deref() == Some(node.as_str());
            if mine {
                g.player_starting = None;
            }
            mine && std::mem::take(&mut g.player_stop_asked)
        };
        if stop_asked && r.is_ok() {
            host.stop_playing().await;
            self.host_set(&node, json!({"state": "idle"}));
            return Ok(());
        }
        let mut g = self.lock();
        let played = match r {
            Ok(p) => p,
            Err(e) => {
                let shown = g.player.as_ref().is_some_and(|p| p.node == node);
                drop(g);
                if !shown {
                    self.host_set(&node, json!({"state": "idle"}));
                }
                return Err(e);
            }
        };
        g.next_run += 1;
        let run = g.next_run;
        let duration = played.secs.or_else(|| {
            g.scene
                .as_ref()
                .and_then(|s| s.root.find(&node))
                .and_then(|n| n.props.get("durationSecs"))
                .and_then(Value::as_f64)
        });
        let shown = g
            .scene
            .as_ref()
            .and_then(|s| s.root.find(&node))
            .map(shown_of)
            .unwrap_or_default();
        let built_secs = shown.1;
        let start = duration.map_or(start, |d| start.clamp(0.0, d));
        g.player = Some(PlayerRun {
            node: node.clone(),
            run,
            base: start,
            since: std::time::Instant::now(),
            secs: duration,
            tracked: played.ended.is_some(),
            paused_at: None,
            paused_for: std::time::Duration::ZERO,
            pausable: played.paused.is_some(),
            shown,
        });
        g.last_end = None;
        drop(g);
        let host_secs = played.secs;
        let mut props = json!({"state": "playing", "elapsed": (start * 100.0).round() / 100.0});
        if let Some(d) = played.secs {
            props["durationSecs"] = json!(d);
        }
        self.host_set(&node, props);
        let stage = self.clone();
        let paused = played.paused;
        tokio::spawn(async move {
            let end = match played.ended {
                Some(rx) => {
                    let follow = stage.follow_pauses(&node, run, paused);
                    tokio::pin!(rx);
                    tokio::select! {
                        r = &mut rx => r.ok(),
                        () = follow => rx.await.ok(),
                    }
                }
                None => {
                    let secs = (duration.unwrap_or(0.0) - start).clamp(0.0, 3600.0);
                    tokio::time::sleep(std::time::Duration::from_secs_f64(secs)).await;
                    Some(PlayEnd::Finished)
                }
            };
            let mut g = stage.lock();
            if g.player.as_ref().is_some_and(|p| p.run == run) {
                g.player = None;
                if let Some(e) = end {
                    g.last_end = Some((node.clone(), e));
                }
            }
            // Replaced by a new playback of the same player: that one owns
            // the state now.
            let replayed = g.player.as_ref().is_some_and(|p| p.node == node);
            // The length the step built goes back when ours is still shown:
            // a step shown again builds that one, and a later playback of
            // this player must still recognise its node as the same audio.
            let ours = g
                .scene
                .as_ref()
                .and_then(|s| s.root.find(&node))
                .and_then(|n| n.props.get("durationSecs"))
                .and_then(Value::as_f64);
            drop(g);
            if !replayed {
                let mut idle = json!({"state": "idle"});
                if let (Some(built), Some(h)) = (built_secs, host_secs)
                    && ours == Some(h)
                {
                    idle["durationSecs"] = json!(built);
                }
                stage.host_set(&node, idle);
            }
        });
        Ok(())
    }

    /// Shows player `node`'s pauses and resumptions as the host reports
    /// them, for playback `run`; returns once the host stops reporting.
    async fn follow_pauses(
        self: &Arc<Self>,
        node: &str,
        run: u64,
        paused: Option<tokio::sync::watch::Receiver<bool>>,
    ) {
        let Some(mut paused) = paused else {
            return std::future::pending().await;
        };
        while paused.changed().await.is_ok() {
            let on = *paused.borrow_and_update();
            let elapsed = {
                let mut g = self.lock();
                let Some(p) = g.player.as_mut().filter(|p| p.run == run) else {
                    break;
                };
                let now = std::time::Instant::now();
                match (on, p.paused_at) {
                    (true, None) => p.paused_at = Some(now),
                    (false, Some(at)) => {
                        p.paused_for += now.saturating_duration_since(at);
                        p.paused_at = None;
                    }
                    _ => continue,
                }
                Self::elapsed_of(p)
            };
            let state = if on { "paused" } else { "playing" };
            self.host_set(node, json!({"state": state, "elapsed": elapsed}));
        }
        std::future::pending().await
    }

    /// The host's own `set` on a node of the scene (a recorder's state).
    fn host_set(&self, id: &str, props: Value) {
        let mut g = self.lock();
        let Some(s) = g.scene.as_ref() else { return };
        if s.root.find(id).is_none() {
            return;
        }
        let ops = vec![Op::Set {
            id: id.into(),
            props: props.as_object().cloned().unwrap_or_default(),
        }];
        match scene::apply_ops(&s.root, &ops, s.allow, &Self::bindings(&g)) {
            Ok(tree) => self.commit_patch(&mut g, tree, ops),
            Err(e) => {
                let e = scene::describe(&e);
                log::warn!("stage: a host update did not apply: {e}");
                Self::reject(&mut g, format!("update of {id}: {e}"));
            }
        }
    }

    fn reject(g: &mut Inner, what: String) {
        if g.rejections.len() >= 50 {
            g.rejections.remove(0);
        }
        g.rejections.push(what);
    }

    /// Host scenes and host updates the scene check refused since the
    /// start: always empty when the host builds what its server accepts
    /// (the tests check it after every step they show).
    pub fn host_rejections(&self) -> Vec<String> {
        self.lock().rejections.clone()
    }

    /// Checks a host tree as this session would check its live updates:
    /// the tree itself, then, on each player, the states the host sets
    /// while it plays (playing with its progress, then idle), on each
    /// recorder its recording state and on each progress bar a fraction,
    /// all through [`scene::apply_ops`] with this session's bindings.
    pub fn check_host_scene(&self, root: &Node) -> Result<(), String> {
        let g = self.lock();
        Self::check_host_scene_in(&g, root)
    }

    fn check_host_scene_in(g: &Inner, root: &Node) -> Result<(), String> {
        let bindings = Self::bindings(g);
        let mut root = root.clone();
        root.set_trust(true);
        scene::check_host_tree(&root, &bindings)
            .map_err(|e| format!("the step: {}", scene::describe(&e)))?;
        for n in root.walk() {
            let updates: Vec<Value> = match n.kind.as_str() {
                "player" => vec![
                    json!({"state": "playing", "elapsed": 0.0, "durationSecs": 40.0}),
                    json!({"elapsed": 12.5}),
                    json!({"state": "paused", "elapsed": 12.5}),
                    json!({"state": "playing", "elapsed": 12.5}),
                    json!({"state": "idle"}),
                ],
                "recorder" => vec![json!({"state": "recording"}), json!({"state": "idle"})],
                "progress" => vec![json!({"fraction": 0.5})],
                _ => continue,
            };
            for props in updates {
                let ops = vec![Op::Set {
                    id: n.id.clone(),
                    props: props.as_object().cloned().unwrap_or_default(),
                }];
                scene::apply_ops(&root, &ops, Allow::Blocks, &bindings).map_err(|e| {
                    format!(
                        "{} {:?} with {props}: {}",
                        n.kind,
                        n.id,
                        scene::describe(&e)
                    )
                })?;
            }
        }
        Ok(())
    }

    /// `ui_clear`: back to the presence alone.
    pub fn clear(&self) -> Result<u64, Vec<SceneError>> {
        let mut g = self.lock();
        Self::no_workflow(&g)?;
        self.put_scene(&mut g, None, None, Allow::Blocks);
        Ok(g.rev)
    }

    // ------------------------------------------------------------ workflows

    /// A workflow takes the stage: its events come to `tx` until
    /// [`Stage::end_workflow`]. `false` if one already has it.
    pub fn begin_workflow(&self, tx: mpsc::UnboundedSender<Answer>) -> bool {
        let mut g = self.lock();
        if g.workflow.is_some() {
            return false;
        }
        g.workflow = Some(tx);
        true
    }

    /// The workflow is over; its last scene stays until replaced
    /// (`clear`: removed at once).
    pub fn end_workflow(&self, clear: bool) {
        let mut g = self.lock();
        g.workflow = None;
        if clear {
            self.put_scene(&mut g, None, None, Allow::Blocks);
        }
        self.note_attention(&g);
        drop(g);
        self.set_install_shown(None);
    }

    pub fn workflow_active(&self) -> bool {
        self.lock().workflow.is_some()
    }

    /// Shows a workflow step: a tree the host built, every node trusted.
    /// When the trusted scene on screen has the same shape (the same step,
    /// a value filled in, a folder opened), only the props that changed
    /// are sent, as one `patch`: what the user typed, a range or a ticked
    /// box stays, and nothing flickers.
    pub fn show_host(&self, root: Node, title: Option<String>) {
        debug_assert!(root.walk().iter().all(|n| n.trusted));
        let mut root = root;
        let mut g = self.lock();
        // The host's own step must pass the checks its live updates will
        // go through, or its players and progress would never move.
        if let Err(e) = Self::check_host_scene_in(&g, &root) {
            log::error!("stage: a host step its updates cannot apply to: {e}");
            Self::reject(&mut g, e);
        }
        Self::overlay_player(&g, &mut root);
        if let Some(s) = g.scene.as_ref()
            && s.trusted
            && s.title == title
            && let Some(ops) = prop_diff(&s.root, &root)
        {
            if !ops.is_empty() {
                self.commit_patch(&mut g, root, ops);
            }
            return;
        }
        self.put_scene(&mut g, Some(root), title, Allow::Blocks);
    }

    /// The host's own change to a node of its scene (a progress bar).
    pub fn host_update(&self, id: &str, props: Value) {
        self.host_set(id, props);
    }

    /// Whether the checkbox of `confirm` node `id` of the current trusted
    /// scene is ticked, as the page last said. Never true on a model scene.
    pub fn trusted_checked(&self, id: &str) -> bool {
        let g = self.lock();
        g.scene
            .as_ref()
            .is_some_and(|s| s.trusted && s.root.find(id).is_some_and(|n| n.trusted))
            && g.checked.get(id).copied().unwrap_or(false)
    }

    /// The current value of range node `id`.
    pub fn range_value(&self, id: &str) -> Option<(f64, f64)> {
        self.lock().ranges.get(id).copied()
    }

    /// A take is being recorded.
    pub fn recording(&self) -> bool {
        self.lock().recording.is_some()
    }

    /// Stops the take being recorded, as its Stop button would (a press on
    /// the presence). False when none records.
    pub fn stop_recording(&self) -> bool {
        match self.lock().recording.as_ref() {
            Some((_, stop)) => {
                stop.cancel();
                true
            }
            None => false,
        }
    }

    /// Starts recorder `id` of the current scene, as a press on it would
    /// (a spoken "start recording").
    pub fn start_recorder(self: &Arc<Self>, id: &str) {
        let rev = self.rev();
        self.on_event(rev, id, EventName::Record, Some(&Value::from("start")));
    }

    /// The values of the scene's ranges and checkboxes, for an ask's
    /// result.
    pub fn scene_state(&self) -> Value {
        let g = self.lock();
        let mut out = Map::new();
        if !g.ranges.is_empty() {
            let r: Map<String, Value> = g
                .ranges
                .iter()
                .map(|(k, (s, e))| (k.clone(), json!({"start": s, "end": e})))
                .collect();
            out.insert("ranges".into(), Value::Object(r));
        }
        if !g.checked.is_empty() {
            let c: Map<String, Value> = g
                .checked
                .iter()
                .map(|(k, v)| (k.clone(), Value::Bool(*v)))
                .collect();
            out.insert("checked".into(), Value::Object(c));
        }
        Value::Object(out)
    }

    /// The animation's state; what a press does stays as it was.
    pub fn set_presence(&self, state: PresenceState) {
        let press = self.lock().press;
        self.set_presence_and_press(state, press);
    }

    /// The animation's state and what a press on it does now.
    pub fn set_presence_and_press(&self, state: PresenceState, press: Option<PressAction>) {
        self.set_presence_full(state, press, None);
    }

    /// The same, with what the `tool` state is doing (`activity`, for the
    /// spoken status).
    pub fn set_presence_full(
        &self,
        state: PresenceState,
        press: Option<PressAction>,
        activity: Option<Activity>,
    ) {
        let mut g = self.lock();
        let activity = activity.filter(|_| state == PresenceState::Tool);
        if g.presence == state && g.press == press && g.activity == activity {
            return;
        }
        g.presence = state;
        g.press = press;
        g.activity = activity;
        self.send(&ServerMsg::Presence {
            state,
            style: g.style,
            press,
            activity,
        });
    }

    pub fn set_style(&self, style: PresenceStyle) {
        let mut g = self.lock();
        if g.style == style {
            return;
        }
        g.style = style;
        self.send(&ServerMsg::Presence {
            state: g.presence,
            style,
            press: g.press,
            activity: g.activity,
        });
    }

    pub fn presence(&self) -> PresenceState {
        self.lock().presence
    }

    pub fn press_action(&self) -> Option<PressAction> {
        self.lock().press
    }

    /// One spectrum frame. Dropped when no page is connected.
    pub fn audio(&self, source: AudioSource, bands: [u8; 24], level: u8) {
        use base64::Engine as _;
        if self.tx.receiver_count() == 0 {
            return;
        }
        self.send(&ServerMsg::Audio {
            source,
            bands: base64::engine::general_purpose::STANDARD.encode(bands),
            level,
        });
    }

    /// Turns live captions on or off. Off (the default), [`caption`](Self::caption)
    /// sends nothing at all: the text never reaches a page.
    pub fn set_captions(&self, on: bool) {
        self.lock().captions = on;
    }

    pub fn captions(&self) -> bool {
        self.lock().captions
    }

    /// A caption, if captions are on; otherwise nothing is sent.
    pub fn caption(&self, role: Role, text: &str, is_final: bool) {
        if !self.captions() {
            return;
        }
        self.send(&ServerMsg::Caption {
            role,
            text: text.into(),
            is_final,
        });
    }

    /// Something heard was not acted on (`reason`, a code): shown briefly
    /// on the page; the same reason again within [`IGNORED_COLLAPSE`] is
    /// one line with a count. Returns the count sent.
    pub fn show_ignored(&self, reason: &str, name: Option<&str>, detail: Option<&str>) -> u32 {
        self.ignored_line(reason, name, detail, false)
    }

    /// [`Self::show_ignored`] with the trusted action "Turn off the voice
    /// filter" on the line: a fresh nonce replaces any earlier offer, and a
    /// press carrying it within [`IGNORED_OFFER_TTL`] reaches the
    /// [`IgnoredHost`] once.
    pub fn show_ignored_offering(
        &self,
        reason: &str,
        name: Option<&str>,
        detail: Option<&str>,
    ) -> u32 {
        self.ignored_line(reason, name, detail, true)
    }

    fn ignored_line(
        &self,
        reason: &str,
        name: Option<&str>,
        detail: Option<&str>,
        offering: bool,
    ) -> u32 {
        let offer = offering
            .then(|| crate::token::random_hex(16).ok())
            .flatten()
            .map(|nonce| super::protocol::IgnoredOffer {
                action: "voice-filter-off".into(),
                nonce,
            });
        if let Some(o) = &offer {
            self.lock().ignored_offer = Some((o.nonce.clone(), std::time::Instant::now()));
        }
        let count = {
            let mut g = self.lock();
            let now = std::time::Instant::now();
            let count = match &g.last_ignored {
                Some((r, n, at)) if r == reason && now.duration_since(*at) < IGNORED_COLLAPSE => {
                    n + 1
                }
                _ => 1,
            };
            g.last_ignored = Some((reason.to_string(), count, now));
            count
        };
        self.send(&ServerMsg::Ignored {
            reason: reason.into(),
            count,
            name: name.map(String::from),
            detail: detail.map(String::from),
            offer,
        });
        count
    }

    /// A press on the action an "ignored" line offered: acted on only with
    /// the nonce of the offer still standing (one press, within its time).
    fn ignored_action(self: &Arc<Self>, name: EventName, value: Option<&Value>) {
        let nonce = value.and_then(Value::as_str);
        let taken = {
            let mut g = self.lock();
            match (&g.ignored_offer, nonce) {
                (Some((n, at)), Some(v))
                    if name == EventName::Press && n == v && at.elapsed() < IGNORED_OFFER_TTL =>
                {
                    g.ignored_offer = None;
                    true
                }
                _ => false,
            }
        };
        if !taken {
            return log::info!(
                "stage: a press on an ignored line's action without its offer dropped"
            );
        }
        let Some(host) = self.ignored_host.get().cloned() else {
            return log::warn!("stage: no host for the ignored line's action");
        };
        let stage = self.clone();
        tokio::spawn(async move {
            if let Err(e) = host.turn_off_voice_filter().await {
                stage.toast(Tone::Danger, &e.message, Some(8000));
            }
        });
    }

    pub fn toast(&self, tone: Tone, text: &str, ttl_ms: Option<u64>) {
        self.send(&ServerMsg::Toast {
            tone,
            text: text.into(),
            ttl_ms,
        });
    }

    pub fn focus(&self) {
        self.send(&ServerMsg::Focus);
    }

    pub fn bye(&self, reason: &str) {
        self.send(&ServerMsg::Bye {
            reason: reason.into(),
        });
    }

    /// A file probed for a `range` block: the id a scene names it by.
    /// The selection recorded in the file picker, if any.
    pub fn selection(&self) -> Option<crate::workflows::selection::Selection> {
        self.selection
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Records (or, with `None`, forgets) the picker's selection.
    pub fn set_selection(&self, s: Option<crate::workflows::selection::Selection>) {
        log::info!(
            "stage: selection {}",
            match &s {
                Some(s) => format!("recorded ({} items)", s.items.len()),
                None => "forgotten".into(),
            }
        );
        *self.selection.lock().unwrap_or_else(|e| e.into_inner()) = s;
    }

    pub fn register_source(&self, path: PathBuf) -> String {
        let mut g = self.lock();
        if let Some((id, _)) = g.sources.iter().find(|(_, s)| s.path == path) {
            return id.clone();
        }
        let id = format!("file-{}", g.next_source);
        g.next_source += 1;
        g.sources.insert(id.clone(), Source { path });
        id
    }

    /// A player whose clip is a source id (a file the host registered: a
    /// downloaded voice note to choose from) plays that file whole from its
    /// start (two minutes at most: `cs_engine::media::MAX_WHOLE_LISTEN_SECS`),
    /// not bound by the 3 to 20 s of a selection.
    fn file_clip(g: &Inner, node: &Node) -> Option<HostClip> {
        if node.kind != "player" {
            return None;
        }
        let id = node.props.get("clip").and_then(Value::as_str)?;
        let path = g.sources.get(id)?.path.clone();
        Some(HostClip::WholeFile { path })
    }

    pub fn source_path(&self, id: &str) -> Option<PathBuf> {
        self.lock().sources.get(id).map(|s| s.path.clone())
    }

    // ------------------------------------------------------------ paste

    /// Where pasted content is kept. Set once.
    pub fn set_paste_store(&self, store: Arc<PasteStore>) {
        let _ = self.paste_store.set(store);
    }

    pub fn paste_store(&self) -> Option<Arc<PasteStore>> {
        self.paste_store.get().cloned()
    }

    /// What is done with a paste. Set once.
    /// Where the developer driver's routes go (debug builds only). Set
    /// once.
    #[cfg(debug_assertions)]
    pub fn set_dev_host(&self, host: Arc<dyn super::dev::DevHost>) {
        let _ = self.dev_host.set(host);
    }

    #[cfg(debug_assertions)]
    pub fn dev_host(&self) -> Option<Arc<dyn super::dev::DevHost>> {
        self.dev_host.get().cloned()
    }

    /// The stage's part of the developer snapshot: its rev, the pending
    /// approval cards (kind, request id, card node), the pages counted,
    /// whether a `ui_ask` waits.
    #[cfg(debug_assertions)]
    pub fn dev_view(&self) -> Value {
        let g = self.lock();
        let cards: Vec<Value> = g
            .cards
            .iter()
            .map(|c| {
                json!({
                    "kind": super::dev::approval_kind(&c.approval),
                    "request_id": c.approval.request_id(),
                    "node": format!("host-card-{}", c.n),
                })
            })
            .collect();
        json!({
            "rev": g.rev,
            "cards": cards,
            "pages": g.pages,
            "embedded": g.embedded,
            "ask": g.ask.is_some(),
            "workflow_shown": g.workflow.is_some(),
        })
    }

    /// The scene and the cards as the page draws them, for the developer
    /// driver's `scene` (debug builds only): flattened nodes with their
    /// visible texts ([`super::dev::tree`]).
    #[cfg(debug_assertions)]
    pub fn dev_scene(&self) -> Value {
        let g = self.lock();
        let mut nodes = Vec::new();
        if let Some(s) = g.scene.as_ref() {
            super::dev::tree(&s.root, 0, &mut nodes);
        }
        let lang = cs_lang::Lang::from_code(&g.locale);
        let mut cards = Vec::new();
        for c in g.cards.iter().filter(|c| !c.answering) {
            super::dev::tree(&approvals::card(c.n, &c.approval, lang), 0, &mut cards);
        }
        json!({
            "rev": g.rev,
            "title": g.scene.as_ref().and_then(|s| s.title.clone()),
            "nodes": nodes,
            "cards": cards,
        })
    }

    pub fn set_paste_host(&self, host: Arc<dyn PasteHost>) {
        let _ = self.paste_host.set(host);
    }

    /// The paste on screen, as shown.
    pub fn paste_view(&self) -> Option<PasteView> {
        self.lock().paste.clone()
    }

    fn put_paste(&self, g: &mut Inner, view: PasteView) {
        let root = view.scene();
        let title = Some(cs_lang::tr!(view.lang, paste::TITLE));
        let same = g
            .scene
            .as_ref()
            .filter(|s| s.trusted && s.root.id == PASTE_ROOT && s.title == title)
            .and_then(|s| prop_diff(&s.root, &root));
        match same {
            Some(ops) => {
                if !ops.is_empty() {
                    self.commit_patch(g, root, ops);
                }
            }
            None => self.put_scene(g, Some(root), title, Allow::Host),
        }
        g.paste = Some(view);
    }

    /// Shows a paste's scene now (the host built the view). False while a
    /// workflow owns the stage.
    pub fn show_paste(&self, view: PasteView) -> bool {
        let mut g = self.lock();
        if g.workflow.is_some() {
            return false;
        }
        self.put_paste(&mut g, view);
        true
    }

    /// The page says it pasted (or dropped) upload `id`: shown, then given
    /// to the brain (or held: a secret, an image it cannot see). While a
    /// workflow step is on screen, a link or a file path fills the step's
    /// field of that kind; anything else waits for the step.
    pub fn on_paste(self: &Arc<Self>, id: &str) {
        let lang = self.lang();
        let Some(pasted) = self.paste_store().and_then(|s| s.get(id)) else {
            return log::info!("stage: a paste that is not in the store was dropped");
        };
        log::info!("stage: pasted {}", pasted.describe());
        if self.workflow_active() {
            let filled = match &pasted.content {
                PastedContent::Text { text, .. } => match text_kind(text) {
                    TextKind::YouTube(u) | TextKind::Url(u) => self.fill_field(&["url"], &u),
                    TextKind::AudioPath(p) => self.fill_field(&["path"], &p),
                    _ => false,
                },
                PastedContent::Image(_) => false,
            };
            if !filled {
                self.toast(
                    Tone::Info,
                    &cs_lang::tr!(lang, paste::STEP_ON_SCREEN),
                    Some(6000),
                );
            }
            return;
        }
        let Some(host) = self.paste_host.get().cloned() else {
            return log::warn!("stage: no host for pastes");
        };
        let stage = self.clone();
        tokio::spawn(async move {
            let brain = host.brain().await;
            let view = PasteView::new(pasted, &brain, lang);
            if !stage.show_paste(view.clone()) {
                return;
            }
            match view.state {
                PasteState::Analysing => host.analyse(view).await,
                PasteState::SecretHeld => host.say(&cs_lang::tr!(lang, paste::SAY_SECRET)).await,
                PasteState::CannotSee => host.say(&cs_lang::tr!(lang, paste::SAY_CANNOT_SEE)).await,
                PasteState::Ready | PasteState::NotSent => {}
            }
        });
    }

    /// A choice on the paste's scene (a click, never a model).
    fn paste_choice(self: &Arc<Self>, chosen: &str) {
        let mut g = self.lock();
        let Some(mut view) = g.paste.clone() else {
            return;
        };
        match chosen {
            action::DISMISS => {
                g.paste = None;
                self.put_scene(&mut g, None, None, Allow::Blocks);
            }
            action::DONT_SEND if view.state == PasteState::SecretHeld => {
                view.state = PasteState::NotSent;
                self.put_paste(&mut g, view);
            }
            action::SEND if view.state == PasteState::SecretHeld => {
                view.state = PasteState::Analysing;
                self.put_paste(&mut g, view.clone());
                drop(g);
                if let Some(host) = self.paste_host.get().cloned() {
                    tokio::spawn(async move { host.analyse(view).await });
                }
            }
            id => {
                let found = if id == action::SWITCH_BRAIN && view.state == PasteState::CannotSee {
                    Some(PasteAction {
                        id: id.into(),
                        label: String::new(),
                    })
                } else if matches!(view.state, PasteState::Analysing | PasteState::Ready) {
                    view.action(id)
                } else {
                    None
                };
                drop(g);
                let (Some(a), Some(host)) = (found, self.paste_host.get().cloned()) else {
                    return log::info!("stage: a paste choice without effect");
                };
                tokio::spawn(
                    async move { host.act(view.pasted.clone(), view.kind.clone(), a).await },
                );
            }
        }
    }

    /// `show_paste_analysis`: the brain's description and suggestions on
    /// the paste shown now.
    pub fn paste_analysis(&self, summary: &str, actions: &[String]) -> Result<(), String> {
        let mut g = self.lock();
        let shown = g
            .scene
            .as_ref()
            .is_some_and(|s| s.trusted && s.root.id == PASTE_ROOT);
        let Some(mut view) = g.paste.clone().filter(|_| shown) else {
            return Err("No pasted content is on the stage now.".into());
        };
        if matches!(
            view.state,
            PasteState::SecretHeld | PasteState::NotSent | PasteState::CannotSee
        ) {
            return Err("The pasted content was not given to you.".into());
        }
        view.set_analysis(summary, actions);
        self.put_paste(&mut g, view);
        Ok(())
    }

    /// Fills the first field named one of `fields` in a form of the
    /// workflow step on screen with `value` (a pasted link or path); the
    /// user still submits the step. False when no such field is shown.
    pub fn fill_field(&self, fields: &[&str], value: &str) -> bool {
        let mut g = self.lock();
        let Some(s) = g.scene.as_ref().filter(|s| s.trusted) else {
            return false;
        };
        if g.workflow.is_none() {
            return false;
        }
        let found = s.root.walk().into_iter().find_map(|n| {
            if n.kind != "form" {
                return None;
            }
            let list = n.props.get("fields")?.as_array()?;
            let i = list.iter().position(|f| {
                f.get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| fields.contains(&id))
            })?;
            let mut list = list.clone();
            list[i]["value"] = Value::from(value);
            Some((n.id.clone(), list))
        });
        let Some((id, list)) = found else {
            return false;
        };
        let mut props = Map::new();
        props.insert("fields".into(), Value::Array(list));
        let ops = vec![Op::Set { id, props }];
        match scene::apply_ops(&s.root, &ops, s.allow, &Self::bindings(&g)) {
            Ok(tree) => {
                self.commit_patch(&mut g, tree, ops);
                true
            }
            Err(e) => {
                log::warn!("stage: a pasted value did not fit: {}", scene::describe(&e));
                false
            }
        }
    }

    // ------------------------------------------------------------ voice

    /// An ask waits and could take a spoken answer (not while a recorder
    /// has the microphone).
    pub fn awaits_voice(&self) -> bool {
        let g = self.lock();
        g.ask.is_some() && g.recording.is_none()
    }

    /// The user's utterance while an ask waits: its answer. False when no
    /// ask took it.
    pub fn deliver_spoken(&self, text: &str) -> bool {
        self.deliver(Answer::Spoken(text.to_string()))
    }

    /// A stop command while an ask waits: dismisses it.
    pub fn deliver_stop(&self) -> bool {
        self.deliver(Answer::Stop)
    }

    fn deliver(&self, a: Answer) -> bool {
        let g = self.lock();
        g.ask.as_ref().is_some_and(|s| s.tx.send(a).is_ok())
    }

    // ------------------------------------------------------------ approvals

    /// The requests waiting for the user, as the host has them now. Cards
    /// keep their identity (and a ticked checkbox) across updates.
    pub fn set_approvals(&self, list: Vec<Approval>) {
        self.set_approvals_waiting(list, Vec::new());
    }

    /// [`Self::set_approvals`], with the questions whose moment passed
    /// unanswered (`waiting`): kept, with the same card and the same
    /// trusted buttons, in the waiting list instead of over the stage.
    pub fn set_approvals_waiting(&self, list: Vec<Approval>, waiting: Vec<Approval>) {
        let mut g = self.lock();
        let mut cards = Vec::new();
        let all = list
            .into_iter()
            .map(|a| (a, false))
            .chain(waiting.into_iter().map(|a| (a, true)));
        for (a, waits) in all {
            match g
                .cards
                .iter()
                .position(|c| c.approval.request_id() == a.request_id())
            {
                Some(i) => {
                    let mut c = g.cards.remove(i);
                    if c.approval != a {
                        c.checked = false;
                    }
                    c.approval = a;
                    c.waiting = waits;
                    cards.push(c);
                }
                None => {
                    let n = g.next_card;
                    g.next_card += 1;
                    cards.push(Card {
                        n,
                        approval: a,
                        checked: false,
                        answering: false,
                        waiting: waits,
                    });
                }
            }
        }
        g.cards = cards;
        self.send_cards(&g);
        self.note_attention(&g);
    }

    /// A message a watch could not show now: offered from the waiting list
    /// (`args` start `reply_draft` on the user's press). One per `key` (a
    /// discussion): a later one replaces it.
    pub fn add_pending_draft(
        &self,
        key: &str,
        title: String,
        preview: String,
        args: Map<String, Value>,
    ) {
        let mut g = self.lock();
        g.pending.retain(|d| d.key != key);
        let n = g.next_card;
        g.next_card += 1;
        g.pending.push(PendingDraft {
            n,
            key: key.to_string(),
            title,
            preview,
            args,
        });
        self.send_cards(&g);
    }

    /// How many items the waiting list holds.
    pub fn pending_count(&self) -> usize {
        let g = self.lock();
        g.pending.len() + g.cards.iter().filter(|c| c.waiting).count()
    }

    fn pending_event(self: &Arc<Self>, rest: &str, name: EventName) {
        let Some((n, part)) = rest.split_once('-') else {
            return;
        };
        let Ok(n) = n.parse::<u64>() else { return };
        if name != EventName::Press {
            return;
        }
        let mut g = self.lock();
        let Some(i) = g.pending.iter().position(|d| d.n == n) else {
            return log::info!("stage: event on a waiting item that is gone dropped");
        };
        match part {
            "dismiss" => {
                g.pending.remove(i);
                self.send_cards(&g);
            }
            "show" => {
                let Some(host) = self.approvals.get().cloned() else {
                    return log::warn!("stage: no approval host");
                };
                let d = g.pending.remove(i);
                self.send_cards(&g);
                drop(g);
                let stage = self.clone();
                tokio::spawn(async move {
                    if let Err(e) = host.show_pending(d.args.clone()).await {
                        // Not shown: it stays in the list, with why.
                        let mut g = stage.lock();
                        g.pending.retain(|p| p.key != d.key);
                        g.pending.push(d);
                        stage.send_cards(&g);
                        stage.send(&ServerMsg::Toast {
                            tone: Tone::Danger,
                            text: e.message.clone(),
                            ttl_ms: Some(8000),
                        });
                    }
                });
            }
            _ => log::info!("stage: waiting item event without effect"),
        }
    }

    pub fn approvals(&self) -> Vec<Approval> {
        self.lock()
            .cards
            .iter()
            .map(|c| c.approval.clone())
            .collect()
    }

    fn card_event(self: &Arc<Self>, id: &str, name: EventName, value: Option<&Value>) {
        let rest = &id[scene::HOST_ID_PREFIX.len()..];
        if let Some(rest) = rest.strip_prefix("pending-") {
            return self.pending_event(rest, name);
        }
        let Some(num) = rest.strip_prefix("card-") else {
            return log::info!("stage: event on an unknown host node dropped");
        };
        let (n, part) = match num.split_once('-') {
            Some((n, p)) => (n, Some(p)),
            None => (num, None),
        };
        let Ok(n) = n.parse::<u64>() else { return };
        let lang = self.lang();
        let mut g = self.lock();
        let Some(i) = g.cards.iter().position(|c| c.n == n && !c.answering) else {
            return log::info!("stage: event on a card that is gone dropped");
        };
        let node = approvals::card(n, &g.cards[i].approval, lang);
        let Some(target) = node.find(id) else { return };
        let value = match scene::check_event(target, name, value) {
            Ok(v) => v,
            Err(e) => return log::info!("stage: card event refused: {e}"),
        };
        let Some(host) = self.approvals.get().cloned() else {
            return log::warn!("stage: no approval host");
        };
        let approval = g.cards[i].approval.clone();
        match (part, name, value.as_str()) {
            (Some("source"), EventName::Press, _) => {
                let url = match approval {
                    Approval::Install {
                        source_url: Some(url),
                        ..
                    } => Some(url),
                    Approval::Entry { page, .. } => Some(page),
                    _ => None,
                };
                if let Some(url) = url {
                    drop(g);
                    tokio::spawn(async move {
                        if let Err(e) = host.open_model_card(&url).await {
                            log::warn!("stage: could not open the model card: {e}");
                        }
                    });
                }
            }
            (Some("never"), EventName::Press, _) => {
                g.cards.retain(|c| c.n != n);
                self.send_cards(&g);
                drop(g);
                tokio::spawn(async move {
                    if let Err(e) = host.never(&approval).await {
                        log::warn!("stage: never for this site: {e}");
                    }
                });
            }
            (Some("cloning"), EventName::Press, _) => {
                drop(g);
                tokio::spawn(async move {
                    if let Err(e) = host.want_cloning(&approval).await {
                        log::warn!("stage: cloning too: {e}");
                    }
                });
            }
            (Some("listen"), EventName::Press, _) => {
                drop(g);
                tokio::spawn(async move {
                    if let Err(e) = host.listen(&approval).await {
                        log::warn!("stage: could not play the request: {e}");
                    }
                });
            }
            (Some("confirm"), EventName::Change, _) => {
                g.cards[i].checked = value.as_bool().unwrap_or(false);
            }
            (Some("confirm"), EventName::Press, Some(choice)) => {
                let decision = match choice {
                    "confirm" => {
                        if approval.needs_consent() && !g.cards[i].checked {
                            return log::info!(
                                "stage: approval refused: the consent box was not ticked on the card"
                            );
                        }
                        Decision::Approve(approval.needs_consent().then(Consent::from_card_gesture))
                    }
                    "cancel" => Decision::Reject,
                    // An approval card has no second button.
                    _ => return,
                };
                g.cards[i].answering = true;
                self.send_cards(&g);
                drop(g);
                let stage = self.clone();
                tokio::spawn(async move {
                    let result = host.answer(&approval, decision).await;
                    let mut g = stage.lock();
                    match result {
                        Ok(()) => g.cards.retain(|c| c.n != n),
                        Err(e) => {
                            if let Some(c) = g.cards.iter_mut().find(|c| c.n == n) {
                                c.answering = false;
                            }
                            stage.send(&ServerMsg::Toast {
                                tone: Tone::Danger,
                                text: e.message.clone(),
                                ttl_ms: Some(8000),
                            });
                        }
                    }
                    stage.send_cards(&g);
                    stage.note_attention(&g);
                });
            }
            _ => log::info!("stage: card event without effect"),
        }
    }

    // ------------------------------------------------------------ events

    /// A message from a page (after `hello`). Returns what to send back to
    /// that page only (a resync).
    pub fn on_client(self: &Arc<Self>, msg: ClientMsg) -> Vec<String> {
        match msg {
            ClientMsg::Hello { .. } => {
                log::info!("stage: a second hello was ignored");
                vec![]
            }
            ClientMsg::Resync => self.resync(),
            ClientMsg::Paste { id } => {
                self.on_paste(&id);
                vec![]
            }
            ClientMsg::Event {
                rev,
                id,
                name,
                value,
            } => {
                self.on_event(rev, &id, name, value.as_ref());
                vec![]
            }
            ClientMsg::Custom { id, name, value } => {
                let g = self.lock();
                let is_custom = g
                    .scene
                    .as_ref()
                    .and_then(|s| s.root.find(&id))
                    .is_some_and(|n| n.kind == "custom");
                let value = value.unwrap_or(Value::Null);
                if !is_custom || name.chars().count() > 60 || value.to_string().len() > 16 * 1024 {
                    log::info!("stage: custom message dropped");
                } else if let Some(a) = &g.ask {
                    let _ = a.tx.send(Answer::Custom { id, name, value });
                }
                vec![]
            }
        }
    }

    /// A press on the presence: outside any scene (no `rev` check), never
    /// from a model (the id is the host's) nor from a `custom` frame (its
    /// messages are `custom`, not `event`).
    fn presence_press(self: &Arc<Self>, name: EventName, value: Option<&Value>) {
        if name != EventName::Press {
            return log::info!("stage: presence event other than press dropped");
        }
        let expected = match value {
            None | Some(Value::Null) => None,
            Some(v) => match serde_json::from_value::<PressAction>(v.clone()) {
                Ok(a) => Some(a),
                Err(_) => {
                    return log::info!("stage: presence press with an unknown action dropped");
                }
            },
        };
        let Some(host) = self.presence_host.get().cloned() else {
            return log::warn!("stage: no presence host");
        };
        let stage = self.clone();
        tokio::spawn(async move {
            if let Err(e) = host.press(expected).await {
                stage.toast(Tone::Danger, &e.message, Some(8000));
            }
        });
    }

    fn on_event(self: &Arc<Self>, rev: u64, id: &str, name: EventName, value: Option<&Value>) {
        if id == "host-nav" {
            let dir = value.and_then(Value::as_str);
            let (b, f) = self.lock().nav;
            if name == EventName::Press
                && let Some(h) = self.nav_handler.get()
            {
                match dir {
                    Some("back") if b => h(false),
                    Some("forward") if f => h(true),
                    _ => {}
                }
            }
            return;
        }
        if id == MODELS_ACTION_ID {
            if name == EventName::Press
                && let Some(kind) = value.and_then(Value::as_str).and_then(ModelCardKind::parse)
                && let Some(h) = self.models_handler.get()
            {
                h(kind);
            }
            return;
        }
        if id == "host-output-volume" {
            if self.lock().output_volume.is_some()
                && let Some(tx) = self.volume_events.get()
            {
                match name {
                    EventName::Dismiss => {
                        let _ = tx.send(None);
                    }
                    EventName::Change => {
                        if let Some(n) = value.and_then(Value::as_u64).filter(|n| *n <= 100) {
                            let _ = tx.send(Some(n as u8));
                        }
                    }
                    _ => {}
                }
            }
            return;
        }
        if id == "host-active-voice" {
            if name == EventName::Dismiss
                && let Some(h) = self.active_voice_clear.get()
            {
                h();
            }
            return;
        }
        if id == super::protocol::WORK_ACTION_ID {
            let (has_stop, has_edit) = self
                .lock()
                .work
                .as_ref()
                .map_or((false, false), |w| (w.2.is_some(), w.3.is_some()));
            if name == EventName::Press {
                match value.and_then(Value::as_str) {
                    Some("stop") if has_stop => {
                        if let Some(h) = self.work_stop.get() {
                            h();
                        }
                    }
                    Some("edit") if has_edit => {
                        if let Some(h) = self.work_edit.get() {
                            h();
                        }
                    }
                    _ => {}
                }
            }
            return;
        }
        if id == scene::PRESENCE_ID {
            return self.presence_press(name, value);
        }
        if id == super::protocol::IGNORED_ACTION_ID {
            return self.ignored_action(name, value);
        }
        if id.starts_with(super::install_scene::ROOT) {
            return self.install_event(id, name);
        }
        if id.starts_with(scene::HOST_ID_PREFIX) {
            return self.card_event(id, name, value);
        }
        let mut g = self.lock();
        let Some(s) = g.scene.as_ref() else {
            return log::info!("stage: event with no scene dropped");
        };
        if rev < s.scene_rev || rev > g.rev {
            return log::info!("stage: event on an older scene dropped (rev {rev})");
        }
        let Some(node) = s.root.find(id) else {
            return log::info!("stage: event on a node that is gone dropped");
        };
        let value = match scene::check_event(node, name, value) {
            Ok(v) => v,
            Err(e) => return log::info!("stage: event refused: {e}"),
        };
        let node = node.clone();
        let scene_rev = s.scene_rev;
        let s_trusted = s.trusted;
        let paste_scene = s.root.id == PASTE_ROOT;
        if name == EventName::Input {
            // Keys for a program: from the host's own scene only, and no
            // faster than a person types (a paste is one message).
            if !s_trusted {
                return log::info!("stage: terminal input outside a trusted scene dropped");
            }
            let now = std::time::Instant::now();
            let window = &mut g.terminal_inputs;
            if now.duration_since(window.0) >= std::time::Duration::from_secs(1) {
                *window = (now, 0);
            }
            window.1 += 1;
            if window.1 > TERMINAL_INPUTS_PER_SECOND {
                return log::info!("stage: terminal input over the rate dropped");
            }
        }
        match (node.kind.as_str(), name) {
            ("recorder", EventName::Record) => {
                if value == "start" {
                    if g.recording.is_some() {
                        return;
                    }
                    let Some(host) = self.reference.get().cloned() else {
                        return log::warn!("stage: no host to record with");
                    };
                    let stop = CancellationToken::new();
                    g.recording = Some((id.to_string(), stop.clone()));
                    drop(g);
                    let max = node
                        .props
                        .get("maxSecs")
                        .and_then(Value::as_f64)
                        .map(|m| m as f32)
                        .unwrap_or(MAX_TAKE_SECS);
                    let auto = node
                        .props
                        .get("autoStop")
                        .and_then(Value::as_str)
                        .and_then(AutoEnd::parse)
                        .filter(|_| s_trusted);
                    // The reading time of a phrase, when the step knows it.
                    let expect = node
                        .props
                        .get("expectSecs")
                        .and_then(Value::as_f64)
                        .filter(|_| s_trusted);
                    self.record(
                        host,
                        id.to_string(),
                        max,
                        auto.map(|a| (a, expect)),
                        stop,
                        scene_rev,
                    );
                } else if let Some((rid, stop)) = &g.recording
                    && rid == id
                {
                    stop.cancel();
                }
            }
            ("player", EventName::Play) => {
                let clip = Self::file_clip(&g, &node)
                    .or_else(|| player_clip(&node))
                    .unwrap_or(HostClip::Reference);
                drop(g);
                let (stage, id) = (self.clone(), id.to_string());
                log::info!(
                    "stage: player {id}: {} pressed",
                    value.as_str().unwrap_or("?")
                );
                tokio::spawn(async move {
                    match value.as_str() {
                        Some("pause") => {
                            stage.pause_player(&id).await;
                            return;
                        }
                        Some("resume") => {
                            stage.resume_player(&id).await;
                            return;
                        }
                        Some("start") => {}
                        _ => return stage.stop_player(&id).await,
                    }
                    if let Err(e) = stage.start_player(id, clip).await {
                        stage.toast(Tone::Warning, &e.shown(stage.lang()), Some(6000));
                    }
                });
            }
            ("player", EventName::Seek) => {
                let clip = Self::file_clip(&g, &node)
                    .or_else(|| player_clip(&node))
                    .unwrap_or(HostClip::Reference);
                drop(g);
                let secs = value.as_f64().unwrap_or(0.0);
                let (stage, id) = (self.clone(), id.to_string());
                tokio::spawn(async move { stage.seek_player(&id, secs, clip).await });
            }
            ("range", EventName::Range) => {
                let n = |k: &str| value.get(k).and_then(Value::as_f64).unwrap_or(0.0);
                g.ranges.insert(id.to_string(), (n("start"), n("end")));
            }
            ("range", EventName::Play) => {
                let source = node.props.get("source").and_then(Value::as_str);
                let path = source
                    .and_then(|s| g.sources.get(s))
                    .map(|s| s.path.clone());
                let num = |k: &str| node.props.get(k).and_then(Value::as_f64).unwrap_or(0.0);
                let (start, end) = g
                    .ranges
                    .get(id)
                    .copied()
                    .unwrap_or((num("start"), num("end")));
                drop(g);
                match path {
                    Some(path) => {
                        self.play(value == "start", HostClip::FileRange { path, start, end })
                    }
                    None => log::info!("stage: a range without a source cannot play"),
                }
            }
            ("confirm", EventName::Change) => {
                g.checked
                    .insert(id.to_string(), value.as_bool().unwrap_or(false));
            }
            ("list", EventName::Press)
                if value.get("action").and_then(Value::as_str) == Some(scene::OPEN_ACTION) =>
            {
                let item = value.get("item").and_then(Value::as_str);
                let url = node
                    .props
                    .get("items")
                    .and_then(Value::as_array)
                    .and_then(|a| {
                        a.iter()
                            .find(|o| o.get("id").and_then(Value::as_str) == item)
                    })
                    .and_then(|o| o.get("url"))
                    .and_then(Value::as_str)
                    .map(String::from);
                drop(g);
                if let Some(url) = url {
                    self.open_link(&url);
                }
            }
            _ if s_trusted && paste_scene && g.workflow.is_none() && g.paste.is_some() => {
                drop(g);
                let chosen = match (id, name) {
                    ("paste-close", EventName::Press) => Some(action::DISMISS.to_string()),
                    ("paste-actions", EventName::Select) => value.as_str().map(String::from),
                    _ => None,
                };
                if let Some(a) = chosen {
                    self.paste_choice(&a);
                }
            }
            _ if s_trusted => match &g.workflow {
                Some(tx) => {
                    let _ = tx.send(Answer::Event {
                        id: id.to_string(),
                        name,
                        value,
                    });
                }
                None => log::info!("stage: event on a finished workflow's scene dropped"),
            },
            _ => match &g.ask {
                Some(a) if a.scene_rev == scene_rev => {
                    let _ = a.tx.send(Answer::Event {
                        id: id.to_string(),
                        name,
                        value,
                    });
                }
                _ => log::info!("stage: event with nobody waiting dropped"),
            },
        }
    }

    fn play(self: &Arc<Self>, start: bool, clip: HostClip) {
        let Some(host) = self.reference.get().cloned() else {
            return log::warn!("stage: no host to play with");
        };
        let stage = self.clone();
        tokio::spawn(async move {
            if !start {
                return host.stop_playing().await;
            }
            if let Err(e) = host.play(clip).await {
                stage.toast(Tone::Warning, &e.shown(stage.lang()), Some(6000));
            }
        });
    }

    fn record(
        self: &Arc<Self>,
        host: Arc<dyn ReferenceHost>,
        id: String,
        max: f32,
        auto: Option<(AutoEnd, Option<f64>)>,
        stop: CancellationToken,
        scene_rev: u64,
    ) {
        let stage = self.clone();
        tokio::spawn(async move {
            stage.host_set(&id, json!({"state": "recording"}));
            let frames_stage = stage.clone();
            // The end of the take, from its own level frames.
            let ender = auto.map(|(a, expect)| {
                let e = TakeEnd::new(a);
                let e = match expect {
                    Some(s) => e.expecting(s),
                    None => e,
                };
                std::sync::Mutex::new((e, None))
            });
            let silent = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let ended_auto = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (auto_stop, auto_silent, auto_ended) =
                (stop.clone(), silent.clone(), ended_auto.clone());
            let frames: FrameSink = Arc::new(move |bands, level| {
                frames_stage.audio(AudioSource::Mic, bands, level);
                let Some(e) = &ender else { return };
                let mut g = e.lock().unwrap_or_else(|p| p.into_inner());
                let start = *g.1.get_or_insert_with(std::time::Instant::now);
                match g
                    .0
                    .feed(start.elapsed().as_secs_f64(), TakeEnd::level_db(level))
                {
                    TakeState::Going => {}
                    TakeState::Ended => {
                        auto_ended.store(true, std::sync::atomic::Ordering::SeqCst);
                        auto_stop.cancel();
                    }
                    TakeState::NoSpeech => {
                        auto_silent.store(true, std::sync::atomic::Ordering::SeqCst);
                        auto_stop.cancel();
                    }
                }
            });
            // A voice message in the user's own voice (host scenes only:
            // `autoStop` is read from trusted scenes) records whole into its
            // own slot; anything else is a reference take, capped.
            let mut result = if matches!(auto, Some((AutoEnd::Message, _))) {
                host.record_message(max.min(crate::reference::MAX_MESSAGE_SECS), stop, frames)
                    .await
            } else {
                host.record_take(max.min(MAX_TAKE_SECS), stop, frames).await
            };
            if let Ok(f) = &mut result {
                f.ended = Some(if f.capped {
                    TakeEnded::Cap
                } else if ended_auto.load(std::sync::atomic::Ordering::SeqCst) {
                    TakeEnded::Auto
                } else {
                    TakeEnded::Stop
                });
            }
            if silent.load(std::sync::atomic::Ordering::SeqCst) && result.is_ok() {
                result = Err(crate::studio::ApiError::invalid(cs_lang::tr!(
                    cs_lang::Lang::from_code(&stage.locale()),
                    stage::HEARD_NOTHING
                ))
                .for_user());
            }
            let done = result.is_ok();
            {
                let mut g = stage.lock();
                if g.recording.as_ref().is_some_and(|(r, _)| *r == id) {
                    g.recording = None;
                }
                let answer = Answer::Take(result.map_err(|e| e.message));
                let trusted_scene = g
                    .scene
                    .as_ref()
                    .is_some_and(|s| s.trusted && s.scene_rev == scene_rev);
                if trusted_scene {
                    if let Some(tx) = &g.workflow {
                        let _ = tx.send(answer);
                    }
                } else if let Some(a) = &g.ask
                    && a.scene_rev == scene_rev
                {
                    let _ = a.tx.send(answer);
                }
            }
            stage.host_set(&id, json!({"state": if done { "done" } else { "idle" }}));
        });
    }
}

/// `set` ops turning `old` into `new` when both trees have the same shape
/// (ids, types and children in the same order); `None` otherwise.
pub fn prop_diff(old: &Node, new: &Node) -> Option<Vec<Op>> {
    fn walk(a: &Node, b: &Node, ops: &mut Vec<Op>) -> bool {
        if a.id != b.id
            || a.kind != b.kind
            || a.trusted != b.trusted
            || a.children.len() != b.children.len()
        {
            return false;
        }
        if a.props != b.props {
            let mut props = Map::new();
            for (k, v) in &b.props {
                if a.props.get(k) != Some(v) {
                    props.insert(k.clone(), v.clone());
                }
            }
            for k in a.props.keys() {
                if !b.props.contains_key(k) {
                    props.insert(k.clone(), Value::Null);
                }
            }
            ops.push(Op::Set {
                id: b.id.clone(),
                props,
            });
        }
        a.children
            .iter()
            .zip(&b.children)
            .all(|(x, y)| walk(x, y, ops))
    }
    let mut ops = Vec::new();
    walk(old, new, &mut ops).then_some(ops)
}

/// The same nodes, by id and kind, in the same order.
fn same_shape(a: &Node, b: &Node) -> bool {
    let (a, b) = (a.walk(), b.walk());
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|(x, y)| x.id == y.id && x.kind == y.kind)
}

/// A waiting message's item: what came, and its two trusted buttons.
fn pending_node(d: &PendingDraft, lang: cs_lang::Lang) -> Node {
    let id = format!("{}pending-{}", scene::HOST_ID_PREFIX, d.n);
    let mut card = Node::trusted(id.clone(), "card")
        .prop("title", d.title.clone())
        .prop("tone", "warning");
    if !d.preview.is_empty() {
        card =
            card.child(Node::trusted(format!("{id}-text"), "text").prop("text", d.preview.clone()));
    }
    card.child(
        Node::trusted(format!("{id}-show"), "button")
            .prop("label", cs_lang::tr!(lang, approvals::pending::SHOW))
            .prop("tone", "primary"),
    )
    .child(
        Node::trusted(format!("{id}-dismiss"), "button")
            .prop("label", cs_lang::tr!(lang, approvals::pending::DISMISS))
            .prop("tone", "secondary"),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::reference::*;
    use crate::studio::{ApiError, ApiResult};
    use async_trait::async_trait;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    /// A reference host that records nothing real.
    #[derive(Default)]
    pub struct FakeRef {
        pub plays: Mutex<Vec<HostClip>>,
        pub takes: AtomicUsize,
    }

    pub fn facts(kind: ReferenceKind, secs: f64) -> ReferenceFacts {
        ReferenceFacts {
            kind,
            duration_secs: secs,
            trimmed_secs: 0.0,
            cut_secs: 0.0,
            capped: false,
            too_short: secs < MIN_SPEECH_SECS,
            version: None,
            noisy: false,
            snr_db: None,
            ended: None,
        }
    }

    #[async_trait]
    impl ReferenceHost for FakeRef {
        async fn default_language(&self) -> String {
            "fr".into()
        }
        async fn cleaning(&self) -> CleaningOffer {
            CleaningOffer {
                available: false,
                enabled: true,
            }
        }
        async fn record_take(
            &self,
            _max: f32,
            stop: CancellationToken,
            frames: FrameSink,
        ) -> ApiResult<ReferenceFacts> {
            self.takes.fetch_add(1, Ordering::SeqCst);
            frames([10; 24], 100);
            stop.cancelled().await;
            Ok(facts(ReferenceKind::Recording, 8.5))
        }
        async fn import_video(&self, _: &str, s: f64, e: f64) -> ApiResult<ReferenceFacts> {
            Ok(facts(ReferenceKind::Video, e - s))
        }
        async fn probe_file(&self, _: &std::path::Path) -> ApiResult<ProbedFile> {
            Err(ApiError::not_found("no"))
        }
        async fn import_file(
            &self,
            _: &std::path::Path,
            s: f64,
            e: f64,
        ) -> ApiResult<ReferenceFacts> {
            Ok(facts(ReferenceKind::File, e - s))
        }
        async fn play(&self, clip: HostClip) -> ApiResult<()> {
            self.plays.lock().unwrap().push(clip);
            Ok(())
        }
        async fn stop_playing(&self) {}
        async fn clean(&self) -> ApiResult<CleanedFacts> {
            Err(ApiError::unavailable("no cleaner"))
        }
        async fn choose_version(&self, _: bool) -> ApiResult<ReferenceFacts> {
            Err(ApiError::unavailable("no"))
        }
        async fn transcribe(&self, _: &str) -> ApiResult<String> {
            Ok("Bonjour".into())
        }
        async fn reference(&self) -> Option<ReferenceFacts> {
            None
        }
        async fn reference_audio(&self) -> ApiResult<cs_engine::zonos::audio::Mono> {
            Err(ApiError::not_found("no reference"))
        }
    }

    #[derive(Default)]
    pub struct FakeApprovals {
        pub answers: Mutex<Vec<(String, bool, bool)>>,
        pub shown: Mutex<Vec<Map<String, Value>>>,
    }

    #[async_trait]
    impl ApprovalHost for FakeApprovals {
        async fn answer(&self, a: &Approval, d: Decision) -> ApiResult<()> {
            let (approve, consent) = match d {
                Decision::Approve(c) => (true, c.is_some()),
                Decision::Reject => (false, false),
            };
            self.answers
                .lock()
                .unwrap()
                .push((a.request_id().into(), approve, consent));
            Ok(())
        }
        async fn listen(&self, _: &Approval) -> ApiResult<()> {
            Ok(())
        }
        async fn show_pending(&self, args: Map<String, Value>) -> ApiResult<()> {
            self.shown.lock().unwrap().push(args);
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakePresence {
        presses: Mutex<Vec<Option<PressAction>>>,
    }

    #[async_trait]
    impl PresenceHost for FakePresence {
        async fn press(&self, expected: Option<PressAction>) -> ApiResult<()> {
            self.presses.lock().unwrap().push(expected);
            if expected == Some(PressAction::Retry) {
                return Err(ApiError::failed("nothing to retry"));
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn active_voice_syncs_and_dismisses() {
        let stage = Stage::new("fr");
        let cleared = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = cleared.clone();
        stage.on_active_voice_clear(Arc::new(move || {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
        }));
        let mut rx = stage.tx.subscribe();
        stage.set_active_voice(Some("John".into()));
        let msg: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(msg["type"], "activeVoice");
        assert_eq!(msg["name"], "John");
        // Snapshot for newly connected stage clients carries the active voice.
        let snap = Stage::snapshot(&stage.lock());
        assert!(
            snap.iter()
                .any(|s| s.contains("\"activeVoice\"") && s.contains("\"John\""))
        );
        // Dismiss event invokes the clear callback.
        stage.on_event(stage.rev(), "host-active-voice", EventName::Dismiss, None);
        assert!(cleared.load(std::sync::atomic::Ordering::SeqCst));
        stage.set_active_voice(None);
        let msg: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(msg["type"], "activeVoice");
        assert!(msg["name"].is_null());
    }

    #[tokio::test]
    async fn output_volume_requires_a_visible_control_and_a_valid_percentage() {
        let stage = Stage::new("fr");
        let mut controls = stage.watch_volume_controls();
        let change = |v| {
            stage.on_event(
                stage.rev(),
                "host-output-volume",
                EventName::Change,
                Some(&Value::from(v)),
            )
        };
        change(50);
        assert!(controls.try_recv().is_err());
        stage.display_volume(Some(30), false);
        assert!(
            stage
                .resync()
                .iter()
                .any(|msg| msg.contains("outputVolume"))
        );
        change(101);
        change(-5);
        assert!(controls.try_recv().is_err());
        change(45);
        assert_eq!(controls.try_recv().unwrap(), Some(45));
        stage.on_event(stage.rev(), "host-output-volume", EventName::Dismiss, None);
        assert_eq!(controls.try_recv().unwrap(), None);
    }

    #[tokio::test]
    async fn a_press_on_the_presence_goes_to_the_host_only() {
        let s = Stage::new("fr");
        let host = Arc::new(FakePresence::default());
        s.set_presence_host(host.clone());
        let (_, mut rx, _g) = s.connect();
        // Any rev: the presence is outside the scene.
        s.on_client(ev(0, "host-presence", EventName::Press, json!("stop")));
        s.on_client(ClientMsg::Event {
            rev: 42,
            id: "host-presence".into(),
            name: EventName::Press,
            value: None,
        });
        // Not a press, or an action that does not exist: dropped.
        s.on_client(ev(0, "host-presence", EventName::Select, json!("stop")));
        s.on_client(ev(0, "host-presence", EventName::Press, json!("approve")));
        // A custom frame cannot reach it.
        s.on_client(ClientMsg::Custom {
            id: "host-presence".into(),
            name: "press".into(),
            value: Some(json!("stop")),
        });
        settle().await;
        assert_eq!(
            *host.presses.lock().unwrap(),
            vec![Some(PressAction::Stop), None]
        );
        // A failure is a toast.
        texts(&mut rx);
        s.on_client(ev(0, "host-presence", EventName::Press, json!("retry")));
        settle().await;
        let msgs = texts(&mut rx);
        assert!(
            msgs.iter()
                .any(|m| m["type"] == "toast" && m["text"] == "nothing to retry")
        );
        // A press does not answer a pending ask nor touch the cards.
        assert!(s.approvals().is_empty());
    }

    #[test]
    fn no_model_scene_can_take_the_presence_id() {
        let s = Stage::new("fr");
        let scene = json!({"id": "root", "type": "stack", "children": [
            {"id": "host-presence", "type": "button", "props": {"label": "Stop", "tone": "primary"}}]});
        assert!(s.show(&scene, None, Allow::Blocks).is_err());
        let root = json!({"id": "host-presence", "type": "presence", "props": {"size": "sm"}});
        assert!(s.show(&root, None, Allow::Blocks).is_err());
    }

    #[test]
    fn the_presence_carries_what_a_press_does() {
        let s = Stage::new("fr");
        let (first, mut rx, _g) = s.connect();
        assert!(!first[3].contains("press"));
        s.set_presence_and_press(PresenceState::Speaking, Some(PressAction::Stop));
        s.set_presence(PresenceState::Speaking);
        s.set_style(PresenceStyle::Orb);
        let msgs = texts(&mut rx);
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0]["press"], "stop");
        assert_eq!(msgs[1]["press"], "stop");
        assert_eq!(s.press_action(), Some(PressAction::Stop));
    }

    #[test]
    fn captions_are_sent_only_when_asked_for() {
        let s = Stage::new("fr");
        let (_first, mut rx, _g) = s.connect();
        assert!(!s.captions());
        s.caption(Role::User, "Montre-moi mes voix", true);
        s.caption(Role::Assistant, "Voici vos voix.", false);
        assert!(texts(&mut rx).is_empty(), "no caption while off");
        s.set_captions(true);
        s.caption(Role::Assistant, "Voici vos voix.", true);
        let msgs = texts(&mut rx);
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0]["type"], "caption");
        assert_eq!(msgs[0]["text"], "Voici vos voix.");
        s.set_captions(false);
        s.caption(Role::User, "Cache le texte", true);
        assert!(texts(&mut rx).is_empty());
    }

    fn ev(rev: u64, id: &str, name: EventName, value: Value) -> ClientMsg {
        ClientMsg::Event {
            rev,
            id: id.into(),
            name,
            value: Some(value),
        }
    }

    fn texts(rx: &mut broadcast::Receiver<Arc<str>>) -> Vec<Value> {
        let mut out = Vec::new();
        while let Ok(m) = rx.try_recv() {
            out.push(serde_json::from_str(&m).unwrap());
        }
        out
    }

    async fn settle() {
        tokio::time::sleep(Duration::from_millis(30)).await;
    }

    fn choice_scene() -> Value {
        json!({"id": "root", "type": "stack", "children": [
            {"id": "pick", "type": "choice", "props": {"options": [{"id": "a", "label": "A"}, {"id": "b", "label": "B"}]}},
            {"id": "ok", "type": "confirm", "props": {"title": "Cloner ?", "confirmLabel": "Oui", "cancelLabel": "Non",
                "check": {"label": "C’est ma propre voix, ou la personne qui parle dans cet enregistrement m’a donné l’autorisation de cloner sa voix."}}}
        ]})
    }

    #[derive(Default)]
    struct Links(Mutex<Vec<String>>);
    impl LinkHost for Links {
        fn open(&self, url: &str) -> crate::ApiResult<()> {
            self.0.lock().unwrap().push(url.into());
            Ok(())
        }
    }

    /// A press on a source opens it, only if a turn used that page; a
    /// model's list with any other address opens nothing.
    #[tokio::test]
    async fn only_pages_a_turn_used_are_opened() {
        let s = Stage::new("fr");
        let links = Arc::new(Links::default());
        s.set_link_host(links.clone());
        let used = WebSource::new("https://maree.example/brest", "Marées").unwrap();
        s.remember_sources("t1", vec![used.clone()]);
        let scene = crate::tools::sources_scene_for_tests(std::slice::from_ref(&used));
        let rev = s.show(&scene, None, Allow::Blocks).unwrap();
        let open = |item: &str| {
            ev(
                rev,
                "sources",
                EventName::Press,
                json!({"item": item, "action": "open"}),
            )
        };
        s.on_client(open("s0"));
        assert_eq!(
            links.0.lock().unwrap().as_slice(),
            std::slice::from_ref(&used.url)
        );
        // A model's own list pointing elsewhere (a phishing page, the router).
        let rev = s
            .show(
                &json!({"id": "l", "type": "list", "props": {"items": [
                    {"id": "a", "title": "Votre banque", "url": "https://evil.example/login"}
                ]}}),
                None,
                Allow::Blocks,
            )
            .unwrap();
        s.on_client(ev(
            rev,
            "l",
            EventName::Press,
            json!({"item": "a", "action": "open"}),
        ));
        assert_eq!(links.0.lock().unwrap().len(), 1, "not opened");
        // Not an http(s) address: refused when the scene is checked.
        assert!(
            s.show(
                &json!({"id": "l", "type": "list", "props": {"items": [
                    {"id": "a", "title": "x", "url": "javascript:alert(1)"}
                ]}}),
                None,
                Allow::Blocks,
            )
            .is_err()
        );
        // Pages are kept per turn, newest last, for `show_sources`.
        s.remember_sources(
            "t2",
            vec![WebSource::new("https://b.example/", "B").unwrap()],
        );
        assert_eq!(s.sources(0).unwrap().0, "t2");
        assert_eq!(s.sources(1).unwrap().1[0].site, "maree.example");
        assert!(s.sources(2).is_none());
    }

    #[tokio::test]
    async fn rev_scene_patch_and_resync() {
        let s = Stage::new("fr");
        let (first, mut rx, _g) = s.connect();
        assert_eq!(first.len(), 7);
        assert!(first[0].contains("\"welcome\"") && first[1].contains("\"root\":null"));
        let r1 = s
            .show(&choice_scene(), Some("Choix"), Allow::Blocks)
            .unwrap();
        let r2 = s
            .patch(&json!([{"op": "set", "id": "pick", "props": {"question": "Lequel ?"}}]))
            .unwrap();
        assert_eq!((r1, r2), (1, 2));
        let msgs = texts(&mut rx);
        assert_eq!(msgs[0]["type"], "scene");
        assert_eq!(msgs[0]["rev"], 1);
        assert_eq!(msgs[1]["type"], "patch");
        assert_eq!(msgs[1]["rev"], 2);
        // A page reconnecting gets the patched scene at the current rev.
        let again: Value = serde_json::from_str(&s.resync()[0]).unwrap();
        assert_eq!(again["rev"], 2);
        assert_eq!(
            again["root"]["children"][0]["props"]["question"],
            "Lequel ?"
        );
        assert!(again["root"].get("trusted").is_none());
        // A bad patch changes nothing.
        assert!(s.patch(&json!([{"op": "remove", "id": "nope"}])).is_err());
        assert_eq!(s.rev(), 2);
        assert_eq!(s.clear().unwrap(), 3);
        assert!(s.scene().is_none());
    }

    #[test]
    fn brain_badge_snapshots_changes_and_clearing() {
        use crate::brains::{BrainChoice, tests::report};
        let stage = Stage::new("en");
        let (initial, mut rx, _page) = stage.connect();
        let last: Value = serde_json::from_str(initial.last().unwrap()).unwrap();
        assert_eq!(last, json!({"type": "brain", "brain": null}));
        let mut r = report();
        r.pending = Some(BrainChoice {
            provider: "local".into(),
            model: None,
            effort: None,
        });
        stage.set_brain(&r);
        let messages = texts(&mut rx);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["brain"]["provider"], "claude-cli");
        assert_eq!(messages[0]["brain"]["icon"], "claude");
        assert_eq!(messages[0]["brain"]["model"], "Claude Sonnet");
        stage.set_brain(&r);
        assert!(texts(&mut rx).is_empty());
        let current = r.brains.iter_mut().find(|b| b.current).unwrap();
        current.models[0].name = Some("Claude Sonnet 5.5".into());
        stage.set_brain(&r);
        assert_eq!(texts(&mut rx)[0]["brain"]["model"], "Claude Sonnet 5.5");
        let snapshot: Value = serde_json::from_str(stage.resync().last().unwrap()).unwrap();
        assert_eq!(snapshot["brain"]["model"], "Claude Sonnet 5.5");
        // The effort chosen follows at once, and is left out without one.
        assert!(snapshot["brain"].get("effort").is_none());
        r.brains.iter_mut().find(|b| b.current).unwrap().effort = Some("high".into());
        stage.set_brain(&r);
        assert_eq!(texts(&mut rx)[0]["brain"]["effort"], "high");
        r.brains.iter_mut().find(|b| b.current).unwrap().effort = None;
        stage.set_brain(&r);
        assert!(texts(&mut rx)[0]["brain"].get("effort").is_none());
        let current = r.brains.iter_mut().find(|b| b.current).unwrap();
        current.model = "example-model".into();
        stage.set_brain(&r);
        assert_eq!(texts(&mut rx)[0]["brain"]["model"], "example-model");
        r.brains
            .iter_mut()
            .find(|b| b.current)
            .unwrap()
            .model
            .clear();
        stage.set_brain(&r);
        assert_eq!(texts(&mut rx)[0]["brain"]["model"], "");
        r.brains.iter_mut().find(|b| b.current).unwrap().state = "needs_key".into();
        stage.set_brain(&r);
        assert_eq!(
            texts(&mut rx),
            vec![json!({"type": "brain", "brain": null})]
        );
        r.brains.iter_mut().find(|b| b.current).unwrap().state = crate::brains::READY.into();
        stage.set_brain(&r);
        texts(&mut rx);
        r.brains.clear();
        stage.set_brain(&r);
        assert_eq!(
            texts(&mut rx),
            vec![json!({"type": "brain", "brain": null})]
        );
    }

    #[test]
    fn model_cards_snapshot_dedup_and_host_presses() {
        let stage = Stage::new("en");
        let (initial, mut rx, _page) = stage.connect();
        let initial_msgs: Vec<Value> = initial
            .iter()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        assert!(initial_msgs.contains(&json!({"type": "models", "stt": null, "tts": null})));

        let stt = ModelCard {
            id: "nemotron-3.5-asr".into(),
            name: "Nemotron 3.5 ASR".into(),
            installed: true,
        };
        let tts = ModelCard {
            id: "zonos3-mini".into(),
            name: "ZONOS3-Mini".into(),
            installed: true,
        };
        stage.set_models(Some(stt.clone()), Some(tts.clone()));
        let sent = texts(&mut rx);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["type"], "models");
        assert_eq!(sent[0]["stt"]["id"], "nemotron-3.5-asr");
        assert_eq!(sent[0]["tts"]["id"], "zonos3-mini");

        // Unchanged call emits nothing.
        stage.set_models(Some(stt.clone()), Some(tts.clone()));
        assert!(texts(&mut rx).is_empty());

        // Resync carries the current cards.
        let resync: Vec<Value> = stage
            .resync()
            .iter()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        assert!(resync.iter().any(|m| {
            m["type"] == "models"
                && m["stt"]["name"] == "Nemotron 3.5 ASR"
                && m["tts"]["name"] == "ZONOS3-Mini"
        }));

        // Host presses: valid kinds dispatch; non-press events, bad kinds and custom messages drop.
        let pressed = Arc::new(Mutex::new(Vec::new()));
        let sink = pressed.clone();
        stage.on_models(Box::new(move |k| sink.lock().unwrap().push(k)));
        stage.on_client(ev(0, MODELS_ACTION_ID, EventName::Press, json!("stt")));
        stage.on_client(ev(0, MODELS_ACTION_ID, EventName::Press, json!("brain")));
        stage.on_client(ev(0, MODELS_ACTION_ID, EventName::Press, json!("tts")));
        stage.on_client(ev(0, MODELS_ACTION_ID, EventName::Select, json!("stt")));
        stage.on_client(ev(0, MODELS_ACTION_ID, EventName::Press, json!("unknown")));
        stage.on_client(ClientMsg::Custom {
            id: MODELS_ACTION_ID.into(),
            name: "press".into(),
            value: Some(json!("stt")),
        });
        assert_eq!(
            *pressed.lock().unwrap(),
            vec![ModelCardKind::Stt, ModelCardKind::Brain, ModelCardKind::Tts]
        );
    }

    #[tokio::test]
    async fn an_ask_resolves_on_its_own_scene_only() {
        let s = Stage::new("fr");
        let mut ask = s.ask(&choice_scene(), None).unwrap();
        assert!(
            matches!(s.ask(&choice_scene(), None), Err(AskError::Busy)),
            "one at a time"
        );
        // A stale rev, an unknown node and a bad value are dropped.
        s.on_client(ev(0, "pick", EventName::Select, json!("a")));
        s.on_client(ev(ask.rev, "nope", EventName::Select, json!("a")));
        s.on_client(ev(ask.rev, "pick", EventName::Select, json!("z")));
        // The checkbox is state, not an answer.
        s.on_client(ev(ask.rev, "ok", EventName::Change, json!(true)));
        s.on_client(ev(ask.rev, "pick", EventName::Select, json!("b")));
        assert_eq!(
            ask.next().await,
            Some(Answer::Event {
                id: "pick".into(),
                name: EventName::Select,
                value: json!("b")
            })
        );
        assert_eq!(s.scene_state()["checked"]["ok"], true);
        assert!(s.awaits_voice());
        assert!(s.deliver_spoken("le deuxième"));
        assert_eq!(ask.next().await, Some(Answer::Spoken("le deuxième".into())));
        s.show(&json!({"id": "x", "type": "divider"}), None, Allow::Blocks)
            .unwrap();
        assert_eq!(ask.next().await, Some(Answer::Replaced));
        drop(ask);
        assert!(!s.awaits_voice());
        assert!(!s.deliver_spoken("personne"), "nobody waits any more");
        assert!(
            s.ask(&choice_scene(), None).is_ok(),
            "the slot is free once dropped"
        );
    }

    #[tokio::test]
    async fn host_bound_blocks_act_without_the_model() {
        let s = Stage::new("en");
        let host = Arc::new(FakeRef::default());
        s.set_reference_host(host.clone());
        let src = s.register_source(PathBuf::from("/tmp/a.m4a"));
        let mut ask = s
            .ask(
                &json!({"id": "root", "type": "stack", "children": [
                    {"id": "rec", "type": "recorder", "props": {"maxSecs": 30}},
                    {"id": "hear", "type": "player", "props": {"clip": "reference"}},
                    {"id": "sel", "type": "range", "props": {"durationSecs": 60, "start": 0, "end": 10, "minSecs": 3, "maxSecs": 20, "source": src}},
                    {"id": "go", "type": "button", "props": {"label": "Use"}}
                ]}),
                None,
            )
            .unwrap();
        let rev = ask.rev;
        let (_, mut rx, _g) = s.connect();
        s.on_client(ev(rev, "hear", EventName::Play, json!("start")));
        s.on_client(ev(
            rev,
            "sel",
            EventName::Range,
            json!({"start": 4, "end": 14}),
        ));
        s.on_client(ev(rev, "sel", EventName::Play, json!("start")));
        settle().await;
        assert_eq!(
            *host.plays.lock().unwrap(),
            vec![
                HostClip::Reference,
                HostClip::FileRange {
                    path: "/tmp/a.m4a".into(),
                    start: 4.0,
                    end: 14.0
                }
            ]
        );
        s.on_client(ev(rev, "rec", EventName::Record, json!("start")));
        settle().await;
        assert!(!s.awaits_voice(), "the take has the microphone");
        let sent = texts(&mut rx);
        assert!(
            sent.iter()
                .any(|m| m["type"] == "audio" && m["source"] == "mic")
        );
        assert!(
            sent.iter()
                .any(|m| m["type"] == "patch" && m["ops"][0]["props"]["state"] == "recording")
        );
        s.on_client(ev(s.rev(), "rec", EventName::Record, json!("stop")));
        match ask.next().await {
            Some(Answer::Take(Ok(f))) => assert_eq!(f.duration_secs, 8.5),
            other => panic!("{other:?}"),
        }
        // A press on the presence stops a take the same way.
        assert!(!s.stop_recording(), "nothing records");
        s.on_client(ev(s.rev(), "rec", EventName::Record, json!("start")));
        settle().await;
        assert!(s.recording());
        assert!(s.stop_recording());
        assert!(matches!(ask.next().await, Some(Answer::Take(Ok(_)))));
        settle().await;
        assert!(!s.recording());
        assert_eq!(
            s.scene_state()["ranges"]["sel"],
            json!({"start": 4.0, "end": 14.0})
        );
        s.on_client(ev(s.rev(), "go", EventName::Press, Value::Null));
        assert!(matches!(ask.next().await, Some(Answer::Event { .. })));
    }

    fn clone_approval(id: &str) -> Approval {
        Approval::Clone {
            request_id: id.into(),
            name: "Maman".into(),
            language: "fr".into(),
            model: "OmniVoice".into(),
            duration_secs: 8.0,
            by_assistant: true,
        }
    }

    fn stay_approval(host: &str) -> Approval {
        Approval::StaySignedIn {
            request_id: format!("stay-{host}"),
            host: host.into(),
        }
    }

    fn message_of(s: &Stage, kind: &str) -> Value {
        s.resync()
            .iter()
            .map(|m| serde_json::from_str::<Value>(m).unwrap())
            .find(|m| m["type"] == kind)
            .unwrap()
    }

    /// A question whose moment passed unanswered leaves the stage for the
    /// waiting list, with the same card and buttons; answered there, it is
    /// gone. It no longer counts as something the stage waits on.
    #[tokio::test]
    async fn an_unanswered_question_waits_in_the_list_and_is_answered_there() {
        let s = Stage::new("fr");
        let host = Arc::new(FakeApprovals::default());
        s.set_approval_host(host.clone());
        s.set_approvals(vec![stay_approval("web.example.org")]);
        assert_eq!(
            message_of(&s, "cards")["cards"].as_array().unwrap().len(),
            1
        );
        assert!(
            message_of(&s, "pending")["items"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert!(s.needs_user());

        s.set_approvals_waiting(Vec::new(), vec![stay_approval("web.example.org")]);
        assert!(
            message_of(&s, "cards")["cards"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        let pending = message_of(&s, "pending");
        assert_eq!(pending["badge"], "En attente (1)");
        let item = &pending["items"][0];
        assert_eq!(item["id"], "host-card-1", "the same card, the same ids");
        assert_eq!(item["trusted"], true);
        assert_eq!(s.pending_count(), 1);
        assert!(!s.needs_user());

        s.on_client(ev(
            0,
            "host-card-1-confirm",
            EventName::Press,
            json!("cancel"),
        ));
        settle().await;
        assert_eq!(
            host.answers.lock().unwrap().as_slice(),
            &[("stay-web.example.org".to_string(), false, false)]
        );
        assert_eq!(s.pending_count(), 0);
        assert_eq!(
            message_of(&s, "pending")["items"].as_array().unwrap().len(),
            0
        );
    }

    /// A watch's message set aside: one per discussion (the later replaces
    /// it), shown or dismissed by the user's press only.
    #[tokio::test]
    async fn a_waiting_message_is_replaced_shown_or_dismissed() {
        let s = Stage::new("en");
        let host = Arc::new(FakeApprovals::default());
        s.set_approval_host(host.clone());
        let args = |t: &str| {
            let mut m = Map::new();
            m.insert("received".into(), json!(t));
            m
        };
        s.add_pending_draft("site|Alice", "From Alice".into(), "one".into(), args("one"));
        s.add_pending_draft("site|Alice", "From Alice".into(), "two".into(), args("two"));
        s.add_pending_draft("site|Bob", "From Bob".into(), "hi".into(), args("hi"));
        let items = message_of(&s, "pending")["items"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(items.len(), 2);
        assert_eq!(message_of(&s, "pending")["badge"], "Waiting (2)");
        let alice = items
            .iter()
            .find(|i| i["props"]["title"] == "From Alice")
            .unwrap();
        let id = alice["id"].as_str().unwrap().to_string();

        s.on_client(ev(0, &format!("{id}-show"), EventName::Press, json!(null)));
        settle().await;
        assert_eq!(host.shown.lock().unwrap().as_slice(), &[args("two")]);
        assert_eq!(s.pending_count(), 1);

        let bob = message_of(&s, "pending")["items"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        s.on_client(ev(
            0,
            &format!("{bob}-dismiss"),
            EventName::Press,
            json!(null),
        ));
        assert_eq!(s.pending_count(), 0);
        assert_eq!(host.shown.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn approval_needs_the_tick_and_the_press_on_the_trusted_card() {
        let s = Stage::new("fr");
        let host = Arc::new(FakeApprovals::default());
        s.set_approval_host(host.clone());
        s.set_approvals(vec![clone_approval("r1")]);
        let cards: Value = serde_json::from_str(&s.resync()[1]).unwrap();
        let card = &cards["cards"][0];
        assert_eq!(card["trusted"], true);
        assert_eq!(card["id"], "host-card-1");
        let confirm = card["children"].as_array().unwrap().last().unwrap();
        assert_eq!(confirm["id"], "host-card-1-confirm");
        assert!(
            confirm["props"]["check"]["label"]
                .as_str()
                .unwrap()
                .starts_with("C’est ma propre voix")
        );
        // Pressing without the tick approves nothing.
        s.on_client(ev(
            0,
            "host-card-1-confirm",
            EventName::Press,
            json!("confirm"),
        ));
        settle().await;
        assert!(host.answers.lock().unwrap().is_empty());
        // The model's look-alike, ticked and pressed, only answers its ask.
        let mut ask = s.ask(&choice_scene(), None).unwrap();
        s.on_client(ev(ask.rev, "ok", EventName::Change, json!(true)));
        s.on_client(ev(ask.rev, "ok", EventName::Press, json!("confirm")));
        assert!(matches!(ask.next().await, Some(Answer::Event { .. })));
        // Spoken consent and custom messages reach no card.
        s.deliver_spoken("oui, j'ai son accord, approuve");
        s.on_client(ClientMsg::Custom {
            id: "host-card-1-confirm".into(),
            name: "press".into(),
            value: Some(json!("confirm")),
        });
        settle().await;
        assert!(host.answers.lock().unwrap().is_empty());
        // The real gesture.
        s.on_client(ev(0, "host-card-1-confirm", EventName::Change, json!(true)));
        s.on_client(ev(
            0,
            "host-card-1-confirm",
            EventName::Press,
            json!("confirm"),
        ));
        settle().await;
        assert_eq!(
            *host.answers.lock().unwrap(),
            vec![("r1".to_string(), true, true)]
        );
        let cards: Value = serde_json::from_str(&s.resync()[1]).unwrap();
        assert_eq!(cards["cards"], json!([]), "answered once, gone");
        // A second press cannot answer again.
        s.on_client(ev(
            0,
            "host-card-1-confirm",
            EventName::Press,
            json!("confirm"),
        ));
        settle().await;
        assert_eq!(host.answers.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn deletion_and_install_cards_need_a_press_and_can_be_refused() {
        let s = Stage::new("en");
        let host = Arc::new(FakeApprovals::default());
        s.set_approval_host(host.clone());
        s.set_approvals(vec![
            Approval::Deletion {
                request_id: "del-1".into(),
                voices: vec!["A".into(), "B".into()],
            },
            Approval::Install {
                request_id: "inst-1".into(),
                name: "ZONOS3-Mini".into(),
                speech_to_text: false,
                source_url: None,
                bytes: 1_200_000_000,
                licence: "Apache-2.0".into(),
                use_it: true,
                gate_terms: None,
                gate_url: None,
                languages: vec![],
                cloning: None,
                runtime: None,
            },
        ]);
        let cards: Value = serde_json::from_str(&s.resync()[1]).unwrap();
        assert_eq!(cards["cards"][0]["props"]["title"], "Delete 2 voices?");
        assert_eq!(
            cards["cards"][1]["children"]
                .as_array()
                .unwrap()
                .last()
                .unwrap()["props"]["confirmLabel"],
            "Accept Apache-2.0 and download (1.2 GB)"
        );
        for c in cards["cards"].as_array().unwrap() {
            scene::check_host_tree(&node_of(c), &Default::default()).unwrap();
        }
        s.on_client(ev(
            0,
            "host-card-1-confirm",
            EventName::Press,
            json!("confirm"),
        ));
        s.on_client(ev(
            0,
            "host-card-2-confirm",
            EventName::Press,
            json!("cancel"),
        ));
        settle().await;
        let mut a = host.answers.lock().unwrap().clone();
        a.sort();
        assert_eq!(
            a,
            vec![
                ("del-1".into(), true, false),
                ("inst-1".into(), false, false)
            ]
        );
    }

    /// A proposed catalogue entry is accepted only by a press on its
    /// trusted card; an event naming another node does nothing.
    #[tokio::test]
    async fn an_entry_card_is_accepted_by_a_press_only() {
        let s = Stage::new("en");
        let host = Arc::new(FakeApprovals::default());
        s.set_approval_host(host.clone());
        s.set_approvals(vec![Approval::Entry {
            request_id: "entry-1".into(),
            name: "Pocket TTS French (community)".into(),
            adapter: "Pocket TTS".into(),
            sources: vec!["someone/pocket-tts-fr".into()],
            page: "https://huggingface.co/someone/pocket-tts-fr".into(),
            code_licence: "MIT".into(),
            weights_licence: "cc-by-4.0".into(),
            claimed_licence: None,
            commercial_use: true,
            bytes: 219_000_000,
            languages: vec!["fr".into()],
        }]);
        let cards: Value = serde_json::from_str(&s.resync()[1]).unwrap();
        let card = &cards["cards"][0];
        assert_eq!(
            card["props"]["title"],
            "Add Pocket TTS French (community) to the model catalogue?"
        );
        scene::check_host_tree(&node_of(card), &Default::default()).unwrap();
        s.on_client(ev(
            0,
            "host-card-1-facts",
            EventName::Press,
            json!("confirm"),
        ));
        settle().await;
        assert!(host.answers.lock().unwrap().is_empty());
        s.on_client(ev(
            0,
            "host-card-1-confirm",
            EventName::Press,
            json!("confirm"),
        ));
        settle().await;
        assert_eq!(
            host.answers.lock().unwrap().clone(),
            vec![("entry-1".into(), true, false)]
        );
    }

    fn node_of(v: &Value) -> Node {
        Node {
            id: v["id"].as_str().unwrap().into(),
            kind: v["type"].as_str().unwrap().into(),
            props: v
                .get("props")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
            children: v
                .get("children")
                .and_then(Value::as_array)
                .map(|a| a.iter().map(node_of).collect())
                .unwrap_or_default(),
            trusted: true,
            model_labels: false,
        }
    }

    fn installing(phase: crate::model_install::InstallationPhase, rev: u64) -> InstallationStatus {
        InstallationStatus {
            revision: rev,
            model: "pocket-tts".into(),
            name: "Pocket TTS".into(),
            phase,
            downloaded_bytes: Some(100),
            total_bytes: Some(384),
            detail: Some("fr/voices/alba.safetensors".into()),
        }
    }

    fn root_id(stage: &Stage) -> Option<String> {
        stage.lock().scene.as_ref().map(|s| s.root.id.clone())
    }

    #[tokio::test]
    async fn a_running_install_shows_on_the_stage_unless_something_needs_the_user() {
        use crate::model_install::InstallationPhase as P;
        use crate::stage::install_scene as is;
        let stage = Stage::new("fr");
        let mut shown = stage.watch_install_shown();
        let mut actions = stage.watch_install_actions();
        // No page: nothing shown, the window's banner keeps it.
        stage.set_installation(installing(P::Downloading, 1));
        assert_eq!(stage.shown_install(), None);
        // A page connects: the scene takes the idle view's place and the
        // banner is told to step aside.
        let (_, _, page) = stage.connect();
        assert_eq!(shown.recv().await, Some(Some("pocket-tts".into())));
        stage.set_installation(installing(P::Downloading, 2));
        assert_eq!(root_id(&stage).as_deref(), Some(is::ROOT));
        // Progress updates patch the same scene (at most four a second).
        tokio::time::sleep(super::INSTALL_UPDATE_EVERY).await;
        let rev = stage.rev();
        stage.set_installation(installing(P::Downloading, 3));
        assert_eq!(root_id(&stage).as_deref(), Some(is::ROOT));
        assert!(stage.rev() > rev);
        // Cancel goes to the app.
        stage.on_event(stage.rev(), is::CANCEL, EventName::Press, None);
        assert_eq!(actions.recv().await, Some(is::InstallAction::Cancel));
        // The page leaves: the banner takes it back.
        drop(page);
        assert_eq!(shown.recv().await, Some(None));
        // A failure offers Retry.
        let (_, _, _page) = stage.connect();
        stage.set_installation(installing(P::Failed, 4));
        assert!(
            stage
                .lock()
                .scene
                .as_ref()
                .unwrap()
                .root
                .find(is::RETRY)
                .is_some()
        );
        stage.on_event(stage.rev(), is::RETRY, EventName::Press, None);
        assert_eq!(
            actions.recv().await,
            Some(is::InstallAction::Retry("pocket-tts".into()))
        );
        // A workflow step keeps priority: the scene is not replaced.
        stage.clear_install_scene();
        let (tx, _rx) = mpsc::unbounded_channel();
        assert!(stage.begin_workflow(tx));
        stage.set_installation(installing(P::Downloading, 5));
        assert_ne!(root_id(&stage).as_deref(), Some(is::ROOT));
        // Still shown (the page's strip): the banner stays aside.
        assert_eq!(stage.shown_install().as_deref(), Some("pocket-tts"));
        stage.end_workflow(true);
        // Installed: the outcome, then the follow-up replaces it.
        stage.set_installation(installing(P::Installed, 6));
        assert_eq!(root_id(&stage).as_deref(), Some(is::ROOT));
        assert_eq!(stage.shown_install(), None);
        stage.clear_install_scene();
        assert_eq!(root_id(&stage), None);
    }
}
