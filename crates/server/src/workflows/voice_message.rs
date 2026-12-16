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

//! `send_voice_message`: a voice message spoken with one of the user's
//! voices, sent into the conversation open on the web page shown in place
//! of the assistant view, as a voice note (the page's own record and send
//! controls), not as an attached file. In-app only, with a page shown and
//! the web on (the host refuses otherwise), started by the model in a
//! request of the user, at most one per request.
//!
//! The model never sends anything: it starts the workflow with the ids of
//! the page's record control (and, when it can, of the conversation's
//! header) from its latest inspection, the words the user asked for and the
//! voice they named. The host pins those controls, the app generates the
//! speech, the user listens and **clicks** a trusted confirm naming the
//! conversation and the site; only that click makes the [`Consent`] the
//! host's [`VoiceMessageHost::send`] takes, once. The host then re-checks
//! the page and the conversation, arms the page's virtual microphone with
//! that speech for one take, presses record, waits for the speech to end
//! and presses the send control that appeared (see `src-tauri` `page_mic.js`
//! and `voice_message.rs`). A failure comes back to the confirm with why;
//! sending again needs a new click.
//!
//! *As a file* ([`Form::File`]): the confirm's second button, or its only
//! one when the page has no record control, sends the audio as an attached
//! file (Ogg/Opus when the web engine encodes it, else WAV; a file from
//! disk as it is), dropped on the composer, pasted into it or set on the
//! page's own file input, then the preview's send pressed. A recording that
//! failed is never followed by a file on its own: the confirm comes back
//! with a line offering the file, and that is a new click.
//!
//! | step | expects | then |
//! |---|---|---|
//! | `vm-file` | a file of the user's disk (browser or path), `file: true` | `vm-page` |
//! | `vm-voice` | choice: one of the user's voices | `vm-text` or `vm-generate` |
//! | `vm-text` | text: the message | `vm-generate` |
//! | `vm-generate` | none: the speech is generated | `vm-confirm` (or `vm-text` with why) |
//! | `vm-confirm` | confirm (click only): send it; `act-change-site` when a recipient was said | `vm-sending`; `vm-site` (change the site) |
//! | `vm-sending` | none: record and send on the page (cancellable) | done, or `vm-confirm` with why |

use async_trait::async_trait;
use cs_lang::mt;
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

use super::{Ctx, Expect, Input, ModelAnswer, Next, Opt, Step, Workflow, WorkflowDef, voice};
use crate::messaging_sites::{Content, SendForm};
use crate::stage::Consent;
use crate::stage::protocol::Node;
use crate::studio::ApiResult;
use cs_lang::{Lang, tr};

/// The clip name of the message's player (`HostClip::VoiceMessage`).
pub const CLIP: &str = "voice-message";
/// Longest message, in characters: a voice note, not a speech.
pub const MAX_TEXT_CHARS: usize = 600;
/// Longest speech sent, in seconds.
pub const MAX_SECS: f64 = 90.0;
/// Sends at most this many per [`RATE_WINDOW`], whatever was confirmed.
pub const SENDS_PER_WINDOW: usize = 3;
pub const RATE_WINDOW: Duration = Duration::from_secs(60);
/// Audios one confirmation may send, one after the other.
pub const MAX_PER_CONFIRM: usize = 3;
/// Longest audio file sent as a voice message, in seconds.
pub const MAX_FILE_SECS: f64 = 180.0;
/// Largest file attached as a document (what the page's file offer takes).
pub const MAX_DOCUMENT_BYTES: u64 = 64 * 1024 * 1024;

/// One of the user's voices, as this workflow needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct MessageVoice {
    pub id: String,
    pub name: String,
    /// Cloned from a video or a file: most likely someone else's voice.
    pub someone_else: bool,
    /// Its model: one name may exist with several (`voice_names`).
    pub model: Option<cs_engine::ModelId>,
}

/// The page's conversation, as pinned when the workflow started.
#[derive(Debug, Clone, PartialEq)]
pub struct MessageTarget {
    /// The site, as the bar shows it.
    pub site: String,
    /// The page's address when pinned: a send on another one is refused.
    pub url: String,
    /// The conversation's name read from its header (the site's text,
    /// cleaned), when the model gave the header.
    pub chat: Option<String>,
    /// The host's handles of the record control (empty: the page has
    /// none, only the file can go) and of the header.
    pub record_pin: String,
    pub chat_pin: Option<String>,
    /// The host's handle of the composer's text box (where a file is
    /// dropped or pasted).
    pub box_pin: Option<String>,
}

/// How the audio goes into the conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// Recorded through the page's own recorder: a voice note.
    Voice,
    /// Attached as a file (an audio file, or any document as it is).
    File,
}

impl From<SendForm> for Form {
    fn from(f: SendForm) -> Self {
        match f {
            SendForm::VoiceMessage => Self::Voice,
            SendForm::Document => Self::File,
        }
    }
}

/// A send that did not happen: why, in the user's terms, and whether it
/// was the recording that failed (the file can be offered, on a new
/// click).
#[derive(Debug, Clone, PartialEq)]
pub struct NotSent {
    pub why: String,
    pub try_file: bool,
}

impl From<String> for NotSent {
    fn from(why: String) -> Self {
        Self {
            why,
            try_file: false,
        }
    }
}

/// What the app does for it.
#[async_trait]
pub trait VoiceMessageHost: Send + Sync + 'static {
    /// A model starts a voice message: one per request of the user, none
    /// outside one (a model must not send messages in a loop). Only a
    /// model's start is counted: the user's clicks, words matched in code
    /// and hand-overs are not, and neither are the steps that follow (the
    /// send itself is guarded by the confirm's click and [`RateCap`]).
    async fn take_model_start(&self) -> ApiResult<()> {
        Ok(())
    }
    /// Pins the record control `record` (and the header `chat`), ids of the
    /// latest inspection of the page shown. Refuses without a page,
    /// without the web, or ids that are not (or no longer) the page's.
    /// Without `record`, the host finds the record control itself (and the
    /// open conversation's header, without `chat`), from generic evidence;
    /// it refuses when it cannot find exactly one.
    async fn target(&self, record: Option<&str>, chat: Option<&str>) -> ApiResult<MessageTarget>;
    /// The user's voices.
    async fn voices(&self) -> Vec<MessageVoice>;
    /// The voice cloned last in this session of the app, if any.
    async fn session_voice(&self) -> Option<String>;
    /// The voice the assistant speaks with: listed first, marked.
    async fn assistant_voice(&self) -> Option<String> {
        None
    }
    /// Generates `text` with `voice_id` (the normal speech path); its
    /// length in seconds. It becomes what the [`CLIP`] player plays.
    async fn generate(&self, voice_id: &str, text: &str) -> ApiResult<f64>;
    /// The stage takes the page's place (a step the user must see) or
    /// gives it back (the page shown while it records).
    async fn show_stage(&self, on: bool);
    /// Records the generated speech into the conversation and sends it:
    /// re-checks the page and the conversation, arms the page's microphone
    /// for one take, presses record, waits for the speech, presses send.
    /// Takes the user's click ([`Consent`]): one click, one send. `Err`:
    /// why, already said in the user's terms (the recording discarded or
    /// left on the page, which it says). `form`: as a voice note, or as an
    /// attached file ([`Form::File`]: dropped, pasted or set on the page's
    /// file input, then the preview's send pressed).
    async fn send(
        &self,
        target: &MessageTarget,
        send_label: Option<&str>,
        form: Form,
        consent: &Consent,
        stop: CancellationToken,
    ) -> Result<Sent, NotSent>;
    /// Whether the audio would go as WAV (the web engine encodes no Opus):
    /// larger, and a site may show it as a document; said on the confirm.
    async fn file_is_wav(&self) -> bool {
        false
    }
    /// The generated speech is no longer needed.
    async fn discard(&self);
    /// A generated audio of the Generate list (`audio`): its length, its
    /// voice and its text; it becomes what the [`CLIP`] player plays and
    /// what [`Self::send`] sends. `None`: no such audio.
    async fn use_generated(&self, _id: &str) -> Option<(f64, MessageVoice, String)> {
        None
    }
    /// Shows the messaging site `host` in place of the assistant view (a
    /// page of the task), unless it is the page shown already.
    /// An audio file of the user's disk, chosen on the stage: decoded
    /// whole (at most [`MAX_FILE_SECS`]), mono, as it is (no
    /// normalisation); it becomes what the [`CLIP`] player plays and what
    /// [`Self::send`] sends. Its length and its name; `Err`: why, in the
    /// user's terms.
    async fn use_file(&self, _path: &std::path::Path) -> Result<(f64, String), String> {
        Err(String::new())
    }
    /// A file of the user's disk sent as a document, as it is: never
    /// decoded, at most [`MAX_DOCUMENT_BYTES`]. Its size in bytes and its
    /// name; it becomes what [`Self::send`] attaches ([`Form::File`]).
    /// `Err`: why, in the user's terms.
    async fn use_document(&self, _path: &std::path::Path) -> Result<(u64, String), String> {
        Err(String::new())
    }
    /// The take just recorded in the user's own voice
    /// ([`crate::reference::ReferenceHost::record_message`]), kept as it
    /// is: its length; it becomes what the [`CLIP`] player plays and what
    /// [`Self::send`] sends, and is deleted with the message (sent or
    /// cancelled). `Err`: why, in the user's terms.
    async fn use_own_take(&self) -> Result<f64, String> {
        Err(String::new())
    }
    /// Removes what earlier messages left behind (older than an hour).
    async fn sweep(&self) {}
    /// A web page is shown in place of the assistant view (else the
    /// messaging site is opened first).
    async fn page_open(&self) -> bool {
        true
    }
    async fn open_site(&self, _host: &str) -> ApiResult<()> {
        Err(crate::studio::ApiError::unavailable(mt!(
            workflows::host::NO_PAGE
        )))
    }
}

/// A send pressed: the audio's length, and whether the page showed it went
/// (the recording UI gone, the composer back, or one more item in the
/// conversation). Unverified is not "not sent": it may have gone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sent {
    pub secs: f64,
    pub verified: bool,
}

/// Sends of the last [`RATE_WINDOW`], across workflows.
#[derive(Debug, Default)]
pub struct RateCap {
    sent: VecDeque<Instant>,
}

impl RateCap {
    /// Counts one send now, if the window has room.
    pub fn take(&mut self, now: Instant) -> bool {
        while self
            .sent
            .front()
            .is_some_and(|t| now.duration_since(*t) >= RATE_WINDOW)
        {
            self.sent.pop_front();
        }
        if self.sent.len() >= SENDS_PER_WINDOW {
            return false;
        }
        self.sent.push_back(now);
        true
    }
}

pub struct Def {
    pub host: Arc<dyn VoiceMessageHost>,
    pub rate: Arc<Mutex<RateCap>>,
    /// The messaging site last opened for a message in this session: offered
    /// first when the site is asked.
    pub last_site: Arc<Mutex<Option<String>>>,
}

impl Def {
    pub fn new(host: Arc<dyn VoiceMessageHost>) -> Self {
        Self {
            host,
            rate: Arc::default(),
            last_site: Arc::default(),
        }
    }
}

/// The discussions offered as buttons on the discussion step, at most.
const WHO_ROWS: usize = 5;

/// Opening a site waits this long at most; past it, the step says so.
pub const SITE_OPEN_MAX: Duration = Duration::from_secs(20);

fn arg<'a>(args: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    args.get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// The voice the user named: an id, or a name that fits one voice only:
/// the same words first, else as heard (every word within one letter,
/// either way: "Alyce" for "Alice", "Alice" for "Alice Taylor").
fn named<'a>(
    lang: Lang,
    voices: &'a [MessageVoice],
    said: &str,
    _assistant: Option<&str>,
) -> crate::voice_names::NameMatch<'a, MessageVoice> {
    use crate::voice_names::{NameMatch, resolve};
    if let Some(v) = voices.iter().find(|v| v.id == said) {
        return NameMatch::One(v);
    }
    // The name read off the words around it ("Alice with OmniVoice"): the
    // model said is read from the whole.
    let heard_num = crate::voice_names::spoken_number_key(lang, said);
    let name = voices
        .iter()
        .map(|v| v.name.as_str())
        .filter(|n| {
            let key = crate::voice_names::spoken_number_key(lang, n);
            heard_num == key || heard_num.starts_with(&format!("{key} "))
        })
        .max_by_key(|n| n.len())
        .unwrap_or(said);
    resolve(
        lang,
        voices,
        |v| v.name.as_str(),
        |v| v.model.unwrap_or_default(),
        name,
        said,
        |_| false,
    )
}

/// The discussion open on the page is the one asked: every word said is
/// one of its header's, as heard.
fn is_open(to: &str, open: &str) -> bool {
    let (to, open) = (cs_lang::trim_heard(to), cs_lang::trim_heard(open));
    cs_lang::fold(to) == cs_lang::fold(open)
        || crate::page_sense::fits(to, &crate::page::clean_title(open))
}

/// `text` without the forms of `c` ("instead", "plutôt"), its own spelling
/// kept for the rest.
fn without(lex: &cs_lang::Lexicon, c: cs_lang::Concept, text: &str) -> String {
    let raw: Vec<&str> = text.split_whitespace().collect();
    let folded: Vec<String> = raw.iter().map(|t| cs_lang::fold(t)).collect();
    let toks: Vec<&str> = folded.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        match lex.starts_at(c, &toks, i) {
            Some(n) if n > 0 => i += n,
            _ => {
                out.push(raw[i]);
                i += 1;
            }
        }
    }
    out.join(" ")
}

/// A file whose sound the decoder reads (else it goes as a document).
fn is_audio(path: &std::path::Path) -> bool {
    path.file_name()
        .is_some_and(|n| super::browser::playable_name(&n.to_string_lossy()))
}

/// A size for the confirm's facts line.
fn size_text(lang: Lang, bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        let n = format!("{:.1}", bytes as f64 / (1024.0 * 1024.0));
        tr!(lang, voice_message::SIZE_MB, n = n)
    } else {
        tr!(lang, voice_message::SIZE_KB, n = bytes.div_ceil(1024))
    }
}

use super::params::{Param, Source as S, Ty};

/// A request to send something (`route`'s send intent) on a service no
/// messaging-site descriptor describes ("send it to Bob on Telegram"
/// with only the tried site shipped): the user's refusal line, said in
/// code before anything else reads the request, so no other site is used
/// in its place.
pub fn send_refusal(lang: Lang, text: &str) -> Option<String> {
    if super::route::classify(lang, text) != Some(super::route::Intent::Send) {
        return None;
    }
    let site = crate::messaging_sites::unsupported_named(lang, text)?;
    Some(tr!(lang, voice_message::SITE_UNSUPPORTED, site = site))
}

/// The user's line refusing a site `said` that no messaging-site
/// descriptor describes, or `None` when one does.
pub fn unsupported_site(lang: Lang, said: &str) -> Option<String> {
    if crate::messaging_sites::host_of(lang, said).is_some() {
        return None;
    }
    let name = crate::messaging_sites::unsupported_named(lang, said)
        .unwrap_or_else(|| cs_lang::trim_heard(said).to_string());
    Some(tr!(lang, voice_message::SITE_UNSUPPORTED, site = name))
}

// Its parameters: the declaration the engine resolves, and the questions
// that ask them (`params::ask_step`, one per type, the step id its `ask`).
// Any file: audio goes as a voice message or a document, the rest as a
// document.
const P_FILES: Param =
    Param::new("files", Ty::Attachments, "vm-file").from(&[S::Context, S::Request]);
// Said, else the discussion open on the page shown.
const P_TO: Param =
    Param::new("to", Ty::Recipient, "vm-who").from(&[S::Args, S::Request, S::Context]);
// Said, else the messaging page shown now (a context provider), else asked.
const P_SITE: Param =
    Param::new("site", Ty::Site, "vm-site").from(&[S::Args, S::Request, S::Context]);
// "As a document": one of the site's forms for the content; asked once
// when the site takes several and none was said.
const P_FORM: Param = Param::new("form", Ty::SendForm, "vm-form").from(&[S::Args, S::Request]);
// "Avec la voix de Bob": one of the user's voices, matched in code; what the
// user said wins over a model's value. `own`: the user's own, recorded.
const P_VOICE: Param = Param::new("voice", Ty::Voice, "vm-voice").from(&[S::Args, S::Request]);
// The words: said, else the reply waiting in the discussion's composer
// (`params::ComposerDraft`), else asked.
const P_TEXT: Param = Param::new("text", Ty::Text, "vm-text").from(&[S::Args, S::Context]);
const P_CONSENT: Param = Param::new("consent", Ty::Choice, "vm-confirm")
    .required()
    .user_only();
const PARAMS: &[Param] = &[P_FILES, P_TO, P_SITE, P_FORM, P_VOICE, P_TEXT, P_CONSENT];

fn clean_text(lang: Lang, text: &str) -> Result<String, String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Err(tr!(lang, voice_message::SAY_OR_TYPE));
    }
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(tr!(
            lang,
            voice_message::TOO_LONG_TEXT,
            max = MAX_TEXT_CHARS
        ));
    }
    Ok(text)
}

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "send_voice_message"
    }
    fn description(&self) -> String {
        mt!(workflows::send_voice_message::DESCRIPTION)
    }
    fn intents(&self) -> &'static [super::route::Intent] {
        &[super::route::Intent::Send]
    }
    fn params(&self) -> &'static [super::params::Param] {
        PARAMS
    }
    fn args_help(&self) -> String {
        mt!(workflows::send_voice_message::ARGS)
    }
    async fn model_start(&self) -> ApiResult<()> {
        self.host.take_model_start().await
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let lang = ctx.lang;
        // A site named that no descriptor describes (never tried): refused,
        // never replaced by another site.
        if let Some(why) = arg(args, "site").and_then(|s| unsupported_site(lang, s)) {
            log::info!("voice message: a site no descriptor describes was named; refused");
            return Err(super::user_line(why));
        }
        let record = arg(args, "record_control");
        let assistant = self.host.assistant_voice().await;
        let voices = crate::current::ordered(
            self.host.voices().await,
            &[(crate::current::Role::Assistant, &|v: &MessageVoice| {
                assistant.as_deref() == Some(v.id.as_str())
            })],
        );
        self.host.sweep().await;
        // The user's own voice, recorded: needs none of theirs cloned.
        let own = args.get("own").and_then(Value::as_bool) == Some(true)
            || arg(args, "voice") == Some(super::params::OWN_VOICE);
        if voices.is_empty() && !own {
            return Err(mt!(workflows::send_voice_message::NO_VOICE));
        }
        // "With her voice": the voice named like the recipient (said, or
        // the discussion open).
        let their_voice = args.get("their_voice").and_then(Value::as_bool) == Some(true);
        let said_voice = arg(args, "voice")
            .or_else(|| arg(args, "to").filter(|_| their_voice))
            .filter(|_| !own)
            .map(String::from);
        let assistant_model = assistant
            .as_deref()
            .and_then(|id| voices.iter().find(|v| v.id == id))
            .and_then(|v| v.model);
        let voice_guard = super::VoiceModelGuard::for_models(
            &**ctx.host,
            assistant_model,
            voices.iter().filter_map(|v| v.model),
        );
        // A name with several models and none said: which one is asked.
        let mut name_models: Vec<String> = Vec::new();
        let mut voice_notice: Option<String> = None;
        let voice = match said_voice.as_deref() {
            _ if own => None,
            Some(said) => match named(lang, &voices, said, assistant.as_deref()) {
                crate::voice_names::NameMatch::One(v) if voice_guard.allows_opt(v.model) => {
                    Some(v.clone())
                }
                crate::voice_names::NameMatch::One(_) => {
                    voice_notice = Some(voice_guard.refused_reason(lang));
                    None
                }
                crate::voice_names::NameMatch::Models(vs) => {
                    let allowed: Vec<&MessageVoice> = vs
                        .iter()
                        .copied()
                        .filter(|v| voice_guard.allows_opt(v.model))
                        .collect();
                    match allowed.as_slice() {
                        [only] => Some((*only).clone()),
                        [] => {
                            voice_notice = Some(voice_guard.refused_reason(lang));
                            None
                        }
                        many => {
                            name_models = many.iter().map(|v| v.id.clone()).collect();
                            None
                        }
                    }
                }
                crate::voice_names::NameMatch::None => None,
            },
            None => match self.host.session_voice().await {
                Some(id) => voices
                    .iter()
                    .find(|v| v.id == id && voice_guard.allows_opt(v.model))
                    .cloned(),
                None if voices.len() == 1 && voice_guard.allows_opt(voices[0].model) => {
                    voices.first().cloned()
                }
                None => None,
            },
        };
        // A voice named that none of the user's fits: asked, with one line
        // and the offer to clone it.
        let voice_missing = said_voice
            .filter(|_| voice.is_none() && name_models.is_empty() && voice_notice.is_none());
        if let Some(v) = &voice_missing {
            log::info!(
                "voice message: no voice of the user fits the one named ({} words)",
                v.split_whitespace().count()
            );
        }
        // An existing generated audio, to someone on a messaging site: the
        // site and the discussion are opened by the host (once the page is
        // ready), then the user confirms.
        let audios: Vec<String> = match args.get("audio") {
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect(),
            Some(Value::String(s)) => s
                .split(',')
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect(),
            _ => Vec::new(),
        };
        if audios.len() > MAX_PER_CONFIRM {
            return Err(mt!(
                workflows::send_voice_message::TOO_MANY_AUDIOS,
                max = MAX_PER_CONFIRM
            ));
        }
        let file_arg = args.get("file");
        let selection = args.get("selection").and_then(Value::as_bool) == Some(true);
        // The files to send, filled by the parameters (the picker's
        // selection, else the file chosen last, when one is referred to).
        let paths: Vec<std::path::PathBuf> = args
            .get("files")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(std::path::PathBuf::from)
                    .collect()
            })
            .unwrap_or_default();
        if selection
            || !paths.is_empty()
            || file_arg.and_then(Value::as_str) == Some("last")
            || file_arg.and_then(Value::as_bool) == Some(true)
        {
            let to = arg(args, "to")
                .map(String::from)
                .ok_or_else(|| mt!(workflows::send_voice_message::NO_RECIPIENT))?;
            // The site: from the parameters (as said, else the messaging
            // page open now), else asked (the last one used first).
            let site = arg(args, "site")
                .map(|s| crate::messaging_sites::host_of(lang, s).unwrap_or_else(|| s.to_string()));
            self.host.show_stage(true).await;
            let mut m = Message::blank(self.host.clone(), self.rate.clone(), lang);
            m.last_site = self.last_site.clone();
            m.target.site = site.clone().unwrap_or_default();
            m.to = Some(to);
            m.send_label = arg(args, "send_label").map(|s| s.chars().take(60).collect());
            m.at = At::File;
            m.chosen = arg(args, "form").and_then(SendForm::parse).map(Form::from);
            // One file that is not audio: every file goes as a document,
            // as it is (no question of form).
            m.doc = !paths.is_empty() && !paths.iter().all(|p| is_audio(p));
            // Nothing in context: the browser (or, for the picker's
            // hand-over, why not).
            if paths.is_empty() && selection {
                return Err(mt!(workflows::send_voice_message::NO_SELECTION));
            }
            if paths.len() > MAX_PER_CONFIRM {
                return Err(mt!(
                    workflows::send_voice_message::TOO_MANY_AUDIOS,
                    max = MAX_PER_CONFIRM
                ));
            }
            if paths.len() > 1 {
                let mut bytes = 0;
                for p in &paths {
                    if m.doc {
                        let (size, name) = self.host.use_document(p).await?;
                        bytes += size;
                        m.files.push((p.clone(), 0.0, name, String::new()));
                    } else {
                        let (secs, name) = self.host.use_file(p).await?;
                        let source = ctx.stage.register_source(p.clone());
                        m.files.push((p.clone(), secs, name, source));
                    }
                }
                m.bytes = m.doc.then_some(bytes);
                m.secs = Some(m.files.iter().map(|f| f.1).sum());
                m.set_site(site);
                return Ok(Box::new(m));
            }
            if let Some(path) = paths.into_iter().next() {
                let used = if m.doc {
                    self.host
                        .use_document(&path)
                        .await
                        .map(|(size, name)| (0.0, name, Some(size)))
                } else {
                    self.host
                        .use_file(&path)
                        .await
                        .map(|(secs, name)| (secs, name, None))
                };
                match used {
                    Ok((secs, name, bytes)) => {
                        m.file = Some(name);
                        m.secs = Some(secs);
                        m.bytes = bytes;
                        m.set_site(site);
                    }
                    Err(why) => m.notice = Some(why),
                }
            }
            return Ok(Box::new(m));
        }
        if let Some(id) = audios.first().map(String::as_str) {
            // Each named audio must exist; the first is shown and heard.
            let mut list = Vec::new();
            for a in &audios {
                let (secs, _, _) = self
                    .host
                    .use_generated(a)
                    .await
                    .ok_or_else(|| mt!(workflows::send_voice_message::UNKNOWN_AUDIO))?;
                list.push((a.clone(), secs));
            }
            let (secs, v, text) = self
                .host
                .use_generated(id)
                .await
                .ok_or_else(|| mt!(workflows::send_voice_message::UNKNOWN_AUDIO))?;
            let to = arg(args, "to")
                .map(String::from)
                .ok_or_else(|| mt!(workflows::send_voice_message::NO_RECIPIENT))?;
            let site = arg(args, "site")
                .map(|s| crate::messaging_sites::host_of(lang, s).unwrap_or_else(|| s.to_string()))
                .or_else(crate::messaging_sites::first_host)
                .unwrap_or_default();
            let mut m = Message {
                host: self.host.clone(),
                rate: self.rate.clone(),
                lang,
                voices: vec![v.clone()],
                assistant,
                voice: Some(v),
                text: Some(text.clone()),
                draft: text,
                send_label: arg(args, "send_label").map(|s| s.chars().take(60).collect()),
                target: MessageTarget {
                    site: site.clone(),
                    url: String::new(),
                    chat: None,
                    record_pin: String::new(),
                    chat_pin: None,
                    box_pin: None,
                },
                secs: Some(secs),
                at: At::Page,
                consent: None,
                notice: None,
                sending: None,
                to: Some(to),
                generated: true,
                audios: list,
                pressed: false,
                resend: false,
                file: None,
                files: Vec::new(),
                browser: Default::default(),
                recording_failed: false,
                form: Form::Voice,
                wav: false,
                open_first: Some(site.clone()),
                last_site: self.last_site.clone(),
                who_page: false,
                chosen: arg(args, "form").and_then(SendForm::parse).map(Form::from),
                doc: false,
                bytes: None,
                own: false,
                who_rows: Vec::new(),
                who_guess: None,
                voice_missing: None,
                name_models: Vec::new(),
            };
            m.at = At::Page;
            m.wav = self.host.file_is_wav().await;
            return Ok(Box::new(m));
        }
        let text = match arg(args, "text").map(|t| clean_text(lang, t)) {
            Some(Ok(t)) => Some(t),
            _ => None,
        };
        // No page shown, or a messaging site was named that is not the page
        // currently shown: the site is opened first (as said, else the one
        // used last, else the only one, else asked), then the discussion of
        // the person named, else "to whom?"; then what the message lacks.
        let requested_site = arg(args, "site")
            .map(|s| crate::messaging_sites::host_of(lang, s).unwrap_or_else(|| s.to_string()));
        let page_matches_site = if self.host.page_open().await {
            match &requested_site {
                None => true,
                Some(wanted) => ctx
                    .host
                    .shown_site()
                    .await
                    .is_some_and(|shown| shown.eq_ignore_ascii_case(wanted)),
            }
        } else {
            false
        };
        if !page_matches_site {
            let site = requested_site
                .or_else(|| {
                    self.last_site
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone()
                })
                .or_else(|| {
                    let all = crate::messaging_sites::all();
                    (all.len() == 1).then(|| all[0].host().to_string())
                });
            let mut m = Message::blank(self.host.clone(), self.rate.clone(), lang);
            m.last_site = self.last_site.clone();
            m.voices = voices;
            m.assistant = assistant;
            m.voice = voice;
            m.voice_missing = voice_missing;
            m.name_models = name_models;
            m.draft = text.clone().unwrap_or_default();
            m.text = text;
            m.own = own;
            m.to = arg(args, "to").map(String::from);
            m.send_label = arg(args, "send_label").map(|s| s.chars().take(60).collect());
            m.chosen = arg(args, "form").and_then(SendForm::parse).map(Form::from);
            m.wav = self.host.file_is_wav().await;
            log::info!("voice message: no page shown; the site is opened first");
            m.set_site(site);
            self.host.show_stage(true).await;
            return Ok(Box::new(m));
        }
        // A recipient named that is not the discussion open: the host opens
        // it (the page step), then the controls are taken there. The one
        // open, when the name fits its header as heard, is taken at once.
        let elsewhere = match arg(args, "to") {
            Some(to) if record.is_none() => {
                let open = ctx.host.open_chat().await;
                (!open.as_deref().is_some_and(|o| is_open(to, o))).then(|| to.to_string())
            }
            _ => None,
        };
        if let Some(to) = elsewhere {
            log::info!(
                "voice message: the recipient is not the discussion open; it is opened first"
            );
            let mut m = Message::blank(self.host.clone(), self.rate.clone(), lang);
            m.last_site = self.last_site.clone();
            m.voices = voices;
            m.assistant = assistant;
            m.voice = voice;
            m.voice_missing = voice_missing;
            m.name_models = name_models;
            m.draft = text.clone().unwrap_or_default();
            m.text = text;
            m.own = own;
            m.to = Some(to);
            m.send_label = arg(args, "send_label").map(|s| s.chars().take(60).collect());
            m.chosen = arg(args, "form").and_then(SendForm::parse).map(Form::from);
            m.wav = self.host.file_is_wav().await;
            m.at = At::Page;
            self.host.show_stage(true).await;
            return Ok(Box::new(m));
        }
        let target = self
            .host
            .target(record, arg(args, "chat"))
            .await
            .map_err(|e| e.message + &mt!(workflows::guard::NO_OTHER_WORKFLOW))?;
        self.host.show_stage(true).await;
        let mut m = Message {
            host: self.host.clone(),
            rate: self.rate.clone(),
            lang,
            voices,
            assistant,
            voice,
            text,
            draft: String::new(),
            send_label: arg(args, "send_label").map(|s| s.chars().take(60).collect()),
            target,
            secs: None,
            at: At::Voice,
            consent: None,
            notice: None,
            sending: None,
            to: None,
            generated: false,
            audios: Vec::new(),
            pressed: false,
            resend: false,
            file: None,
            files: Vec::new(),
            browser: Default::default(),
            recording_failed: false,
            form: Form::Voice,
            wav: false,
            open_first: None,
            last_site: self.last_site.clone(),
            who_page: false,
            chosen: arg(args, "form").and_then(SendForm::parse).map(Form::from),
            doc: false,
            bytes: None,
            own,
            who_rows: Vec::new(),
            who_guess: None,
            voice_missing,
            name_models,
        };
        m.draft = m.text.clone().unwrap_or_default();
        m.at = m.first();
        m.wav = self.host.file_is_wav().await;
        Ok(Box::new(m))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    /// The audio file to send, from the user's disk.
    File,
    /// Which form the send takes (the site takes several for this
    /// content and none was said).
    Form,
    /// The user speaks the message: recorded in their own voice.
    Record,
    /// Which messaging site (not said, none open).
    Site,
    /// Send was pressed but the page did not show it went: may be sent.
    Unknown,
    /// A generated audio: the site loading, then the discussion opened.
    Page,
    /// The discussion could not be opened as said: whose?
    Who,
    Voice,
    Text,
    Generate,
    Confirm,
    Sending,
}

struct Message {
    host: Arc<dyn VoiceMessageHost>,
    rate: Arc<Mutex<RateCap>>,
    lang: Lang,
    /// In the order shown: the assistant's voice first.
    voices: Vec<MessageVoice>,
    /// The assistant's voice (marked in the list).
    assistant: Option<String>,
    voice: Option<MessageVoice>,
    text: Option<String>,
    /// What the text step shows (the last text, or what was typed).
    draft: String,
    send_label: Option<String>,
    target: MessageTarget,
    /// The generated speech's length, once generated for `voice` + `text`.
    secs: Option<f64>,
    at: At,
    /// The user's click on the confirm: taken by the one send it allows.
    consent: Option<Consent>,
    notice: Option<String>,
    /// When the send started (the progress shown).
    sending: Option<Instant>,
    /// The person to send a generated audio to, as said.
    to: Option<String>,
    /// An existing generated audio, not speech made here.
    generated: bool,
    /// The generated audios to send with one click (ids and lengths), in
    /// order; empty for speech made here.
    audios: Vec<(String, f64)>,
    /// Send was pressed once in this workflow: another send only through
    /// "send anyway" (a duplicate otherwise).
    pressed: bool,
    /// The user chose "send anyway" after an unverified send.
    resend: bool,
    /// An audio file of the user's disk (its name), not speech made here.
    file: Option<String>,
    /// Several files of the user's disk, sent with one click (the picker's
    /// selection): path, length, name and the player's source.
    files: Vec<(std::path::PathBuf, f64, String, String)>,
    browser: super::browser::FileBrowser,
    /// A recording failed on this page: the confirm offers the file first.
    recording_failed: bool,
    /// The form of the send under way.
    form: Form,
    /// The file would go as WAV (said on the confirm).
    wav: bool,
    /// A site to open before the discussion (done by the progress step,
    /// never while starting: a page opening must not wait on the engine).
    open_first: Option<String>,
    last_site: Arc<Mutex<Option<String>>>,
    /// The discussion step came from the page (a dialog over it, a failed
    /// open): it offers to show the page, to try again and "it's open".
    who_page: bool,
    /// The form fixed for this send (said, answered, or the only one the
    /// site takes): the confirm offers that one button only.
    chosen: Option<Form>,
    /// The files are not all audio: they go as documents, as they are.
    doc: bool,
    /// Their size, when they go as documents.
    bytes: Option<u64>,
    /// The user's own voice, recorded as it is, instead of a voice of
    /// theirs speaking a text.
    own: bool,
    /// The discussions that fit the name asked (several), offered as
    /// buttons on the discussion step (the site's data, for the user only).
    who_rows: Vec<String>,
    /// A listed discussion near the name asked, asked about (first row,
    /// in the name field).
    who_guess: Option<String>,
    /// A voice the user named that none of theirs fits: said on the voice
    /// step, with the offer to clone it.
    voice_missing: Option<String>,
    /// A name the user said that exists with several models and none of
    /// them said: the voice step offers only these (ids), by model.
    name_models: Vec<String>,
}

impl Message {
    /// A message with nothing chosen yet (the file source).
    fn blank(host: Arc<dyn VoiceMessageHost>, rate: Arc<Mutex<RateCap>>, lang: Lang) -> Self {
        Self {
            host,
            rate,
            lang,
            voices: Vec::new(),
            assistant: None,
            voice: None,
            text: None,
            draft: String::new(),
            send_label: None,
            target: MessageTarget {
                site: String::new(),
                url: String::new(),
                chat: None,
                record_pin: String::new(),
                chat_pin: None,
                box_pin: None,
            },
            secs: None,
            at: At::File,
            consent: None,
            notice: None,
            sending: None,
            to: None,
            generated: false,
            audios: Vec::new(),
            pressed: false,
            resend: false,
            file: None,
            files: Vec::new(),
            browser: Default::default(),
            recording_failed: false,
            form: Form::Voice,
            wav: false,
            open_first: None,
            last_site: Arc::default(),
            who_page: false,
            chosen: None,
            doc: false,
            bytes: None,
            own: false,
            who_rows: Vec::new(),
            who_guess: None,
            voice_missing: None,
            name_models: Vec::new(),
        }
    }

    /// The site known: opened by the page step (its form asked first when
    /// it takes several); unknown: asked.
    fn set_site(&mut self, site: Option<String>) {
        // None said nor shown: the only site there is, never asked.
        match site.or_else(crate::messaging_sites::only_host) {
            Some(s) => {
                self.target.site = s.clone();
                self.open_first = Some(s);
                self.at = if self.form_asked().is_some() {
                    At::Form
                } else {
                    At::Page
                };
            }
            None => self.at = At::Site,
        }
    }

    /// The forms the site takes for this content, in its order (a site
    /// without a descriptor: both, the voice message first).
    fn site_forms(&self) -> Vec<SendForm> {
        let content = if self.doc {
            Content::Other
        } else {
            Content::Audio
        };
        crate::messaging_sites::by_host(&self.target.site).map_or_else(
            || match content {
                Content::Audio => vec![SendForm::VoiceMessage, SendForm::Document],
                Content::Other => vec![SendForm::Document],
            },
            |site| site.forms(content).to_vec(),
        )
    }

    /// The forms to choose from, when the question is due: a file from the
    /// disk, no form fixed yet, and a site that takes more than one.
    fn form_asked(&self) -> Option<Vec<SendForm>> {
        let from_disk = self.file.is_some() || !self.files.is_empty();
        if !from_disk || self.chosen.is_some() || self.doc {
            return None;
        }
        let forms = self.site_forms();
        (forms.len() > 1).then_some(forms)
    }

    /// A generated audio's way to the confirm: the page ready, the
    /// discussion said opened by the host, the record control found.
    async fn open_page(&mut self, ctx: &Ctx<'_>) {
        let lang = self.lang;
        // The person asked is the discussion open now: nothing to wait for
        // nor to open (a layer the page shows beside it is not the user's
        // concern), straight to the recorder's controls.
        let to = self.to.clone().unwrap_or_default();
        let open = ctx.host.open_chat().await;
        if !to.is_empty() && open.as_deref().is_some_and(|o| is_open(&to, o)) {
            log::info!("voice message: the discussion asked is the one open");
            return self.take_target(lang).await;
        }
        let start = Instant::now();
        loop {
            if ctx.stop.is_cancelled() {
                return;
            }
            match ctx.host.page_readiness().await {
                super::PageReadiness::Ready => break,
                super::PageReadiness::Blocked(b) => {
                    self.notice =
                        Some(tr!(lang, clone_voice::discussion::BLOCKED, asks = b.asks()));
                    self.at = At::Who;
                    self.who_page = true;
                    return;
                }
                _ if start.elapsed() > super::clone_voice::PAGE_WAIT_MAX => {
                    self.notice = Some(tr!(lang, clone_voice::discussion::FAILED));
                    self.at = At::Who;
                    self.who_page = true;
                    return;
                }
                _ => tokio::time::sleep(Duration::from_millis(700)).await,
            }
        }
        let to = self.to.clone().unwrap_or_default();
        // The site is ready and nobody was named: "to whom?", and only that.
        if to.is_empty() {
            self.at = At::Who;
            return;
        }
        match ctx.host.open_discussion(&to).await {
            Ok(super::Discussion::Opened) => {}
            Ok(super::Discussion::Several(labels)) => {
                log::info!(
                    "voice message: {} discussions fit the name asked",
                    labels.len()
                );
                self.who_rows = labels.into_iter().take(WHO_ROWS).collect();
                self.notice = Some(tr!(lang, clone_voice::discussion::SEVERAL));
                self.at = At::Who;
                self.who_page = true;
                return;
            }
            Ok(super::Discussion::Near(t)) => {
                self.who_rows = ctx.host.page_rows(WHO_ROWS).await;
                self.notice = Some(super::near::offer(lang, &t, &mut self.who_rows));
                self.to = Some(t.clone());
                self.who_guess = Some(t);
                self.at = At::Who;
                self.who_page = true;
                return;
            }
            Ok(super::Discussion::NotFound) => {
                self.who_rows = ctx.host.page_rows(WHO_ROWS).await;
                self.notice = Some(tr!(lang, clone_voice::discussion::NOT_FOUND, name = to));
                self.at = At::Who;
                self.who_page = true;
                return;
            }
            Ok(super::Discussion::Blocked(b)) => {
                self.notice = Some(tr!(lang, clone_voice::discussion::BLOCKED, asks = b.asks()));
                self.at = At::Who;
                self.who_page = true;
                return;
            }
            Ok(super::Discussion::Failed(_)) | Err(_) => {
                self.notice = Some(tr!(lang, clone_voice::discussion::FAILED));
                self.at = At::Who;
                self.who_page = true;
                return;
            }
        }
        self.take_target(lang).await;
    }

    /// The open discussion's record control and header, pinned: then the
    /// rest of the message (voice, text, speech), else whose discussion.
    async fn take_target(&mut self, lang: Lang) {
        match self.host.target(None, None).await {
            Ok(t) => {
                self.target = t;
                // An audio already made or chosen: its confirm; else what
                // the message still lacks.
                self.at = if self.secs.is_some() {
                    At::Confirm
                } else {
                    self.first()
                };
            }
            Err(e) => {
                self.notice = Some(e.shown(lang));
                self.at = At::Who;
            }
        }
    }

    /// The confirm's buttons: the form its primary sends, and the other
    /// one. No record control: the file only. After a failed recording:
    /// the file first.
    fn forms(&self) -> (Form, Option<Form>) {
        if self.doc {
            return (Form::File, None);
        }
        match self.chosen {
            // The page has no recorder: only the file can go.
            Some(Form::Voice) if self.target.record_pin.is_empty() => return (Form::File, None),
            // A recording that failed: the file is offered first, the
            // voice note kept as the second button.
            Some(Form::Voice) if self.recording_failed => return (Form::File, Some(Form::Voice)),
            Some(f) => return (f, None),
            None => {}
        }
        if self.target.record_pin.is_empty() {
            (Form::File, None)
        } else if self.recording_failed {
            (Form::File, Some(Form::Voice))
        } else {
            (Form::Voice, Some(Form::File))
        }
    }

    /// A send button's label: it states the form.
    fn send_label_of(&self, form: Form) -> String {
        let lang = self.lang;
        let n = self.audios.len().max(self.files.len());
        match (form, n > 1) {
            (Form::Voice, true) => cs_lang::trn!(lang, voice_message::SEND_SEVERAL, n),
            (Form::File, true) => cs_lang::trn!(lang, voice_message::SEND_SEVERAL_FILES, n),
            (Form::Voice, false) => tr!(lang, voice_message::SEND_AS_VOICE),
            (Form::File, _) if self.doc || self.chosen == Some(Form::File) => {
                tr!(lang, voice_message::SEND_AS_DOCUMENT)
            }
            (Form::File, false) => tr!(lang, voice_message::SEND_AS_FILE),
        }
    }

    fn first(&self) -> At {
        if self.own {
            return if self.secs.is_none() {
                At::Record
            } else {
                At::Confirm
            };
        }
        if self.voice.is_none() {
            At::Voice
        } else if self.text.is_none() {
            At::Text
        } else if self.secs.is_none() {
            At::Generate
        } else {
            At::Confirm
        }
    }

    /// The messaging sites from the descriptors, the one used last first.
    fn site_options(&self) -> Vec<Opt> {
        let lang = self.lang;
        let last = self
            .last_site
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let sites: Vec<(String, String)> = crate::messaging_sites::all()
            .into_iter()
            .map(|s| (s.host().to_string(), s.name))
            .collect();
        let sites = crate::current::ordered(
            sites,
            &[(crate::current::Role::InUse, &|site: &(String, String)| {
                last.as_deref() == Some(site.0.as_str())
            })],
        );
        sites
            .iter()
            .map(|(h, name)| {
                let o = Opt::new(h, name.clone())
                    .icon("globe")
                    .aliases(&[name.as_str()]);
                if last.as_deref() == Some(h.as_str()) {
                    o.describe(tr!(lang, voice_message::SITE_LAST))
                } else {
                    o
                }
            })
            .collect()
    }

    /// The forms to choose from, in the descriptor's order.
    fn form_options(&self) -> Vec<Opt> {
        let lang = self.lang;
        self.form_asked()
            .unwrap_or_default()
            .into_iter()
            .map(|f| match f {
                SendForm::VoiceMessage => {
                    Opt::new(f.as_str(), tr!(lang, voice_message::FORM_VOICE)).icon("voice")
                }
                SendForm::Document => {
                    Opt::new(f.as_str(), tr!(lang, voice_message::FORM_DOCUMENT)).icon("file")
                }
            })
            .collect()
    }

    /// The user's voices (the assistant's first, marked), then their own
    /// voice, recorded: last, so the ordinals keep counting the voices.
    fn voice_options(&self) -> Vec<Opt> {
        let lang = self.lang;
        // One name may exist with several models: those voices are listed
        // together and each says its model.
        let several = |v: &MessageVoice| {
            let key = cs_engine::voices::voice_name_key(&v.name);
            self.voices
                .iter()
                .filter(|x| cs_engine::voices::voice_name_key(&x.name) == key)
                .count()
                > 1
        };
        let grouped = crate::current::grouped_by_name(
            self.voices
                .iter()
                .map(|v| crate::current::Marked {
                    item: v,
                    roles: Vec::new(),
                })
                .collect(),
            |v| v.name.as_str(),
            |_| true,
        );
        grouped
            .into_iter()
            .map(|m| m.item)
            .filter(|v| self.name_models.is_empty() || self.name_models.contains(&v.id))
            .take(40)
            .map(|v| {
                let label = match v.model {
                    Some(m) if several(v) => tr!(
                        lang,
                        voice_message::VOICE_WITH_MODEL,
                        name = v.name.clone(),
                        model = m.display_name()
                    ),
                    _ => v.name.clone(),
                };
                let o = Opt::new(&v.id, label).icon("voice");
                if self.assistant.as_deref() == Some(v.id.as_str()) {
                    o.describe(crate::current::Role::Assistant.label(lang))
                } else {
                    o
                }
            })
            .chain(std::iter::once(
                Opt::new(
                    super::params::OWN_VOICE,
                    tr!(lang, voice_message::OWN_VOICE),
                )
                .icon("voice"),
            ))
            .collect()
    }

    /// Speech generated here from the user's words (not an audio of the
    /// Generate list, nor a file of the disk): its text and voice can change.
    fn made_here(&self) -> bool {
        !self.generated && self.file.is_none() && self.files.is_empty()
    }

    /// A new message from the start, the voice and the recipient kept.
    fn again(&mut self) {
        self.text = None;
        self.draft.clear();
        self.secs = None;
        self.pressed = false;
        self.resend = false;
        self.at = self.first();
    }

    /// The user's click taken: one send, in the form its button stated.
    fn start_sending(&mut self, consent: Consent) {
        self.consent = Some(consent);
        self.resend = false;
        self.sending = Some(Instant::now());
        self.at = At::Sending;
    }

    fn where_(&self) -> String {
        let lang = self.lang;
        let site = &self.target.site;
        match &self.target.chat {
            Some(c) => tr!(lang, voice_message::WHERE_CHAT, chat = c, site = site),
            None => tr!(lang, voice_message::WHERE_OPEN, site = site),
        }
    }

    fn facts(&self) -> Vec<Node> {
        let lang = self.lang;
        let mut out = Vec::new();
        let names = if self.files.len() > 1 {
            Some(
                self.files
                    .iter()
                    .map(|f| f.2.clone())
                    .collect::<Vec<_>>()
                    .join(", "),
            )
        } else {
            self.file.clone()
        };
        if let Some(name) = &names {
            let mut line = tr!(lang, voice_message::FILE_LINE, name = name);
            match (self.bytes, self.secs) {
                (Some(b), _) => line.push_str(&format!(" · {}", size_text(lang, b))),
                (None, Some(s)) => line.push_str(&format!(" · {s:.0} s")),
                (None, None) => {}
            }
            line.push_str(&format!(" · {}", self.target.site));
            out.push(
                Node::trusted("vm-facts", "text")
                    .prop("text", line)
                    .prop("tone", "muted")
                    .prop("size", "sm"),
            );
        }
        if let Some(text) = &self.text {
            out.push(
                Node::trusted("vm-message", "text")
                    .prop("text", text.clone())
                    .prop("clamp", 6),
            );
        }
        if self.own {
            let mut line = tr!(lang, voice_message::OWN_LINE);
            if let Some(s) = self.secs {
                line.push_str(&format!(" · {s:.0} s"));
            }
            line.push_str(&format!(" · {}", self.target.site));
            out.push(
                Node::trusted("vm-facts", "text")
                    .prop("text", line)
                    .prop("tone", "muted")
                    .prop("size", "sm"),
            );
        }
        if let Some(v) = self.voice.as_ref().filter(|_| !self.own) {
            let mut line = tr!(lang, voice_message::VOICE_LINE, name = v.name);
            if let Some(s) = self.secs {
                line.push_str(&format!(" · {s:.0} s"));
            }
            line.push_str(&format!(" · {}", self.target.site));
            out.push(
                Node::trusted("vm-facts", "text")
                    .prop("text", line)
                    .prop("tone", "muted")
                    .prop("size", "sm"),
            );
        }
        if let Some(c) = &self.target.chat {
            out.push(
                Node::trusted("vm-chat", "text")
                    .prop("text", tr!(lang, voice_message::CHAT_LINE, chat = c))
                    .prop("tone", "muted")
                    .prop("size", "sm"),
            );
        }
        if self.voice.as_ref().is_some_and(|v| v.someone_else) {
            out.push(
                Node::trusted("vm-someone", "notice")
                    .prop("tone", "info")
                    .prop("text", tr!(lang, voice_message::SOMEONE_ELSE)),
            );
        }
        out
    }
}

#[async_trait]
impl Workflow for Message {
    // Recorded on the page, or downloaded from it: the page stays beside.
    fn uses_page(&self) -> bool {
        true
    }

    fn step(&self) -> Step {
        let lang = self.lang;
        let mut s = match self.at {
            At::File => {
                let mut s = Step::new(
                    "vm-file",
                    tr!(lang, voice_message::TITLE),
                    tr!(lang, voice_message::WHICH_FILE),
                    Expect::Form {
                        fields: vec![
                            super::Field::text("path", tr!(lang, voice_message::FILE_LABEL))
                                .placeholder(crate::os_words::example_audio_path()),
                        ],
                        submit: tr!(lang, workflow::CONTINUE),
                    },
                );
                if self.browser.ready() {
                    s.body.push(self.browser.node());
                }
                s.can_back = false;
                s
            }
            At::Site => super::params::ask_step(
                &P_SITE,
                lang,
                tr!(lang, voice_message::TITLE),
                self.site_options(),
                String::new(),
            ),
            At::Form => super::params::ask_step(
                &P_FORM,
                lang,
                tr!(lang, voice_message::TITLE),
                self.form_options(),
                String::new(),
            ),
            At::Unknown => {
                let mut s = Step::new(
                    "vm-unknown",
                    tr!(lang, voice_message::TITLE),
                    tr!(lang, voice_message::UNKNOWN),
                    Expect::Choice {
                        options: vec![
                            Opt::new("done", tr!(lang, voice_message::FINISH)).icon("check"),
                            Opt::new("again", tr!(lang, voice_message::SEND_ANYWAY))
                                .icon("warning"),
                        ],
                    },
                );
                s.body.push(
                    Node::trusted("vm-unknown-text", "notice")
                        .prop("tone", "warning")
                        .prop("text", tr!(lang, voice_message::UNKNOWN)),
                );
                s.can_back = false;
                s
            }
            At::Page => {
                let mut s = Step::new(
                    "vm-page",
                    tr!(lang, voice_message::TITLE),
                    tr!(lang, clone_voice::page_wait::SAY),
                    Expect::Progress {
                        label: tr!(lang, voice_message::OPENING_CHAT),
                    },
                );
                s.can_back = false;
                s.cancellable = true;
                s
            }
            At::Who => {
                let mut s = super::params::ask_step(
                    &P_TO,
                    lang,
                    tr!(lang, clone_voice::discussion::TITLE),
                    Vec::new(),
                    self.to.clone().unwrap_or_default(),
                );
                // After a page problem: which discussion, as the page shows it.
                // (The send flow's own question: never the clone's wording.)
                if self.who_page || self.notice.is_some() {
                    s.say = tr!(lang, params::ask::RECIPIENT);
                }
                for (i, r) in self.who_rows.iter().enumerate() {
                    let label: String = r.chars().take(80).collect();
                    let mut b = Node::trusted(format!("act-row-{i}"), "button")
                        .prop("label", label)
                        .prop("icon", "voice");
                    if i == 0 && self.who_guess.is_some() {
                        b = b.prop("tone", "primary");
                    }
                    s.body.push(b);
                }
                if self.who_page {
                    for (id, label, icon) in [
                        ("act-who-page", tr!(lang, voice_message::SHOW_PAGE), "globe"),
                        (
                            "act-who-retry",
                            tr!(lang, clone_voice::discussion::RETRY),
                            "bolt",
                        ),
                        (
                            "act-who-opened",
                            tr!(lang, clone_voice::discussion::OPENED),
                            "check",
                        ),
                    ] {
                        s.body.push(
                            Node::trusted(id, "button")
                                .prop("label", label)
                                .prop("tone", "secondary")
                                .prop("icon", icon),
                        );
                    }
                }
                s
            }
            At::Voice => {
                let mut s = super::params::ask_step(
                    &P_VOICE,
                    lang,
                    tr!(lang, voice_message::TITLE),
                    self.voice_options(),
                    String::new(),
                );
                if let Some(first) = self
                    .name_models
                    .first()
                    .and_then(|id| self.voices.iter().find(|v| &v.id == id))
                {
                    let line = tr!(lang, voice_message::NAME_MODELS, name = first.name.clone());
                    s.say = line.clone();
                    s.body.push(
                        Node::trusted("vm-voice-models", "notice")
                            .prop("tone", "info")
                            .prop("text", line),
                    );
                }
                if let Some(name) = &self.voice_missing {
                    let line = tr!(lang, voice_message::NO_VOICE_NAMED, name = name);
                    s.say = format!("{line} {}", s.say);
                    s.body.push(
                        Node::trusted("vm-voice-missing", "notice")
                            .prop("tone", "info")
                            .prop("text", line),
                    );
                    s.body.push(
                        Node::trusted("act-clone-voice", "button")
                            .prop("label", tr!(lang, voice_message::CLONE_NAMED, name = name))
                            .prop("icon", "voice"),
                    );
                }
                s
            }
            At::Record => {
                // Shown, not said: the take starts at once and must hold
                // nothing of ours.
                let mut s = Step::new(
                    "vm-record",
                    tr!(lang, voice_message::TITLE),
                    "",
                    Expect::Take {
                        max_secs: crate::reference::MAX_MESSAGE_SECS,
                        auto_end: Some(crate::reference::AutoEnd::Message),
                        expect_secs: None,
                    },
                );
                s.body.push(
                    Node::trusted("vm-record-say", "text")
                        .prop("text", tr!(lang, voice_message::RECORD_SAY)),
                );
                s.record_now = true;
                s.can_back = false;
                s
            }
            At::Text => {
                let mut s = super::params::ask_step(
                    &P_TEXT,
                    lang,
                    tr!(lang, voice_message::TITLE),
                    Vec::new(),
                    self.draft.clone(),
                );
                s.can_back = self.voices.len() > 1;
                s
            }
            At::Generate => {
                let mut s = Step::new(
                    "vm-generate",
                    tr!(lang, voice_message::TITLE),
                    "",
                    Expect::Progress {
                        label: tr!(lang, voice_message::GENERATING),
                    },
                );
                s.can_back = false;
                s
            }
            At::Confirm => {
                let title = tr!(lang, voice_message::CONFIRM_TITLE, where = self.where_());
                let (primary, alt) = self.forms();
                let mut s = Step::new(
                    "vm-confirm",
                    tr!(lang, voice_message::TITLE),
                    tr!(lang, voice_message::LISTEN_THEN_CONFIRM),
                    Expect::Confirm {
                        title,
                        check: tr!(lang, voice_message::CHECK),
                        confirm: self.send_label_of(primary),
                        cancel: tr!(lang, voice_message::CANCEL),
                        decline: false,
                        alt: alt.map(|f| self.send_label_of(f)),
                    },
                );
                let several = self.audios.len() > 1;
                if self.doc {
                    // Documents: nothing to listen to.
                } else if self.files.len() > 1 {
                    for (i, (_, secs, _, source)) in self.files.iter().enumerate() {
                        s.body.push(
                            Node::trusted(format!("vm-play-{i}"), "player")
                                .prop("clip", source.clone())
                                .prop("label", tr!(lang, voice_message::LISTEN_NTH, n = i + 1))
                                .prop("durationSecs", *secs),
                        );
                    }
                } else if several {
                    for (i, (id, secs)) in self.audios.iter().enumerate() {
                        s.body.push(
                            Node::trusted(format!("vm-play-{i}"), "player")
                                .prop("clip", super::generated_audio::clip_of(id))
                                .prop("label", tr!(lang, voice_message::LISTEN_NTH, n = i + 1))
                                .prop("durationSecs", *secs),
                        );
                    }
                } else {
                    s.body.push(
                        Node::trusted("vm-play", "player")
                            .prop("clip", CLIP)
                            .prop("label", tr!(lang, voice_message::LISTEN))
                            .prop("durationSecs", self.secs.unwrap_or(0.0)),
                    );
                }
                // Speech made here: another message, or another voice, the
                // rest kept (pressed or said).
                if self.made_here() {
                    for (id, label, icon) in [
                        ("act-again", tr!(lang, voice_message::AGAIN), "bolt"),
                        (
                            "act-change-voice",
                            tr!(lang, voice_message::CHANGE_VOICE),
                            "voice",
                        ),
                    ] {
                        s.body.push(
                            Node::trusted(id, "button")
                                .prop("label", label)
                                .prop("tone", "secondary")
                                .prop("icon", icon),
                        );
                    }
                }
                // A recipient said (the picker's send, a generated audio):
                // the site was chosen for them, so it can be changed here.
                if self.to.is_some() && crate::messaging_sites::all().len() > 1 {
                    s.body.push(
                        Node::trusted("act-change-site", "button")
                            .prop("label", tr!(lang, voice_message::CHANGE_SITE))
                            .prop("tone", "secondary")
                            .prop("icon", "globe"),
                    );
                }
                if self.resend {
                    s.body.push(
                        Node::trusted("vm-resend", "notice")
                            .prop("tone", "warning")
                            .prop("text", tr!(lang, voice_message::MAYBE_SENT_ALREADY)),
                    );
                }
                // As a file: an attachment, not a voice note (and WAV,
                // when the engine has no Opus encoder).
                if !self.doc
                    && self.chosen.is_none()
                    && (primary == Form::File || alt == Some(Form::File))
                {
                    let mut line = tr!(lang, voice_message::AS_FILE_NOTE);
                    if self.wav && self.file.is_none() && self.files.is_empty() {
                        line.push(' ');
                        line.push_str(&tr!(lang, voice_message::AS_WAV_NOTE));
                    }
                    s.body.push(
                        Node::trusted("vm-as-file", "notice")
                            .prop("tone", "info")
                            .prop("text", line),
                    );
                }
                // Always said: the person receives a generated voice (a
                // plain file: that it goes as it is).
                let from_disk = self.file.is_some() || !self.files.is_empty();
                let as_document = self.doc || self.chosen == Some(Form::File);
                s.body.push(match from_disk.then_some(()) {
                    Some(()) => Node::trusted("vm-generated", "notice")
                        .prop("tone", "info")
                        .prop(
                            "text",
                            if as_document {
                                tr!(lang, voice_message::DOCUMENT_REMINDER)
                            } else {
                                tr!(lang, voice_message::FILE_REMINDER)
                            },
                        ),
                    None if self.own => Node::trusted("vm-generated", "notice")
                        .prop("tone", "info")
                        .prop("text", tr!(lang, voice_message::OWN_REMINDER)),
                    None => Node::trusted("vm-generated", "notice")
                        .prop("tone", "warning")
                        .prop("text", tr!(lang, voice_message::GENERATED_REMINDER)),
                });
                s
            }
            At::Sending => {
                let total = self.secs.unwrap_or(0.0);
                let done = self
                    .sending
                    .map_or(0.0, |t| t.elapsed().as_secs_f64())
                    .min(total);
                let mut s = Step::new(
                    "vm-sending",
                    tr!(lang, voice_message::TITLE),
                    "",
                    Expect::Progress {
                        label: tr!(
                            lang,
                            voice_message::RECORDING,
                            done = format!("{done:.0}"),
                            total = format!("{total:.0}")
                        ),
                    },
                );
                if total > 0.0 {
                    s.fraction = Some((done / total) as f32);
                }
                s.can_back = false;
                s.cancellable = true;
                s
            }
        };
        if matches!(self.at, At::Text | At::Confirm | At::Record) {
            let mut facts = self.facts();
            if self.at == At::Text {
                facts.retain(|n| n.id != "vm-message");
            }
            if self.at == At::Record {
                facts.retain(|n| n.id == "vm-chat");
            }
            let mut body = facts;
            body.append(&mut s.body);
            s.body = body;
        }
        s.notice = self.notice.clone();
        s
    }

    async fn answer(&mut self, ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        self.notice = None;
        // A question of a parameter: its answer read by the type's parser
        // (an option chosen, or one named, typed or said).
        let asked = match self.at {
            At::Site => Some((&P_SITE, self.site_options())),
            At::Form => Some((&P_FORM, self.form_options())),
            At::Voice => Some((&P_VOICE, self.voice_options())),
            At::Who => Some((&P_TO, Vec::new())),
            _ => None,
        };
        let input = match asked {
            Some((p, options)) => {
                match super::params::read_answer(p, lang, &input, &options, Default::default()) {
                    Some(Value::String(v)) if p.ty == Ty::Recipient => Input::Text(v),
                    Some(Value::String(v)) => Input::Choice(v),
                    _ => input,
                }
            }
            None => input,
        };
        match (self.at, input) {
            (At::File, Input::Form(m)) => {
                let path = m
                    .get("path")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .ok_or_else(|| tr!(lang, voice_message::CHOOSE_FILE))?;
                let path = std::path::PathBuf::from(path);
                if !path.is_absolute() {
                    return Err(tr!(lang, voice_message::CHOOSE_FILE));
                }
                let (secs, name) = self.host.use_file(&path).await?;
                ctx.host.remember_file(&path).await;
                self.file = Some(name);
                self.secs = Some(secs);
                let site = (!self.target.site.is_empty()).then(|| self.target.site.clone());
                self.set_site(site);
                Ok(Next::Show)
            }
            (At::Form, Input::Choice(f)) => {
                let form = SendForm::parse(&f)
                    .filter(|f| self.site_forms().contains(f))
                    .ok_or_else(|| tr!(lang, voice_message::WHICH_FORM))?;
                log::info!("voice message: sent as {}", form.as_str());
                self.chosen = Some(form.into());
                self.at = At::Page;
                Ok(Next::Show)
            }
            (At::Site, Input::Choice(host)) => {
                if crate::messaging_sites::by_host(&host).is_none() {
                    return Err(tr!(lang, voice_message::WHICH_SITE));
                }
                log::info!("voice message: the site chosen");
                self.set_site(Some(host));
                Ok(Next::Show)
            }
            (At::Voice, Input::Choice(id)) if id == super::params::OWN_VOICE => {
                self.own = true;
                self.voice = None;
                self.secs = None;
                self.at = self.first();
                Ok(Next::Show)
            }
            (At::Record, Input::Take(r)) => {
                r?;
                let secs = self.host.use_own_take().await?;
                if secs < 0.5 {
                    return Err(tr!(lang, voice_message::OWN_TOO_SHORT));
                }
                if secs > f64::from(crate::reference::MAX_MESSAGE_SECS) + 1.0 {
                    return Err(tr!(
                        lang,
                        voice_message::TOO_LONG_SPEECH,
                        secs = format!("{secs:.0}"),
                        max = format!("{:.0}", crate::reference::MAX_MESSAGE_SECS)
                    ));
                }
                log::info!("voice message: the user's own take ({secs:.1} s)");
                self.secs = Some(secs);
                self.pressed = false;
                self.at = At::Confirm;
                Ok(Next::Show)
            }
            (At::Voice, Input::Choice(id)) => {
                let v = self
                    .voices
                    .iter()
                    .find(|v| v.id == id)
                    .cloned()
                    .ok_or_else(|| tr!(lang, voice_message::CHOOSE_VOICE))?;
                if self.own || self.voice.as_ref().map(|x| &x.id) != Some(&v.id) {
                    self.secs = None;
                }
                self.own = false;
                self.voice = Some(v);
                self.voice_missing = None;
                self.name_models.clear();
                self.at = self.first();
                Ok(Next::Show)
            }
            (At::Text, Input::Text(text)) => {
                let text = clean_text(lang, &text)?;
                if self.text.as_deref() != Some(&text) {
                    self.secs = None;
                }
                self.draft = text.clone();
                self.text = Some(text);
                self.at = self.first();
                Ok(Next::Show)
            }
            (At::Unknown, Input::Choice(c)) if c == "done" => Ok(Next::Done(json!({
                "sent": "unknown",
                "say": tr!(lang, voice_message::UNKNOWN),
            }))),
            (At::Unknown, Input::Choice(c)) if c == "again" => {
                self.resend = true;
                self.at = At::Confirm;
                Ok(Next::Show)
            }
            (At::Confirm, Input::Action(a)) if a == "again" && self.made_here() => {
                log::info!("voice message: started again on the confirmation");
                self.again();
                Ok(Next::Show)
            }
            (At::Confirm, Input::Action(a)) if a == "change-voice" && self.made_here() => {
                log::info!("voice message: the voice is changed on the confirmation");
                self.pressed = false;
                self.resend = false;
                self.at = At::Voice;
                Ok(Next::Show)
            }
            (At::Confirm, Input::Action(a)) if a == "change-site" && self.to.is_some() => {
                // The same recipient on another site: a send there is no
                // duplicate of one made here.
                log::info!("voice message: the site is changed on the confirmation");
                self.pressed = false;
                self.resend = false;
                self.recording_failed = false;
                self.at = At::Site;
                Ok(Next::Show)
            }
            (At::Confirm, Input::Confirm(Some(_)) | Input::ConfirmAlt(Some(_)))
                if self.pressed && !self.resend =>
            {
                // A second send in one workflow: only through "send anyway".
                self.at = At::Unknown;
                Ok(Next::Show)
            }
            (At::Confirm, Input::Confirm(Some(consent))) => {
                self.form = self.forms().0;
                self.start_sending(consent);
                Ok(Next::Show)
            }
            (At::Confirm, Input::ConfirmAlt(Some(consent))) => {
                let Some(form) = self.forms().1 else {
                    return Err(tr!(lang, voice_message::NOT_HERE));
                };
                self.form = form;
                self.start_sending(consent);
                Ok(Next::Show)
            }
            (At::Confirm, Input::Confirm(None) | Input::ConfirmAlt(None)) => {
                Err(tr!(lang, voice_message::TICK))
            }
            // The page in front, so the user answers its window or opens
            // the discussion themselves.
            (At::Who, Input::Action(a)) if a == "who-page" => {
                ctx.host.show_page().await;
                self.notice = Some(tr!(lang, voice_message::PAGE_SHOWN));
                Ok(Next::Show)
            }
            (At::Who, Input::Action(a)) if a == "who-retry" => {
                self.who_page = false;
                self.at = At::Page;
                Ok(Next::Show)
            }
            (At::Who, Input::Action(a)) if a == "who-opened" => {
                self.who_page = false;
                self.take_target(lang).await;
                Ok(Next::Show)
            }
            (At::Who, Input::Action(a)) if a == super::near::NO => {
                self.who_guess = None;
                self.to = None;
                self.notice = None;
                Ok(Next::Show)
            }
            (At::Who, Input::Action(a)) if a.starts_with("row-") => {
                let row = a["row-".len()..]
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| self.who_rows.get(i).cloned())
                    .ok_or_else(|| tr!(lang, params::ask::RECIPIENT))?;
                match ctx.host.open_row(&row).await {
                    Ok(super::Discussion::Opened) => {
                        log::info!("voice message: the discussion pressed is open");
                        self.who_rows.clear();
                        self.who_page = false;
                        self.to = Some(row);
                        self.take_target(lang).await;
                    }
                    Ok(_) | Err(_) => {
                        self.notice = Some(tr!(lang, clone_voice::discussion::FAILED));
                        self.who_page = true;
                    }
                }
                Ok(Next::Show)
            }
            // "Clone this voice…": the normal clone flow with the name said
            // (its consent unchanged), then back to this message.
            (At::Voice, Input::Action(a)) if a == "clone-voice" => {
                let name = self
                    .voice_missing
                    .clone()
                    .ok_or_else(|| tr!(lang, voice_message::CHOOSE_VOICE))?;
                log::info!("voice message: hand-over to clone_voice for the voice named");
                let mut back = Map::new();
                back.insert("voice".into(), name.clone().into());
                if let Some(to) = &self.to {
                    back.insert("to".into(), to.clone().into());
                }
                if let Some(t) = &self.text {
                    back.insert("text".into(), t.clone().into());
                }
                Ok(Next::Done(json!({
                    "handover": "clone_voice",
                    "private": {"start": {
                        "workflow": "clone_voice",
                        "args": {"name": name},
                        "back": {"workflow": "send_voice_message", "args": back},
                    }},
                })))
            }
            (At::Who, Input::Text(t)) if !cs_lang::trim_heard(&t).is_empty() => {
                self.who_guess = None;
                self.to = Some(cs_lang::trim_heard(&t).to_string());
                self.at = At::Page;
                Ok(Next::Show)
            }
            _ => Err(tr!(lang, voice_message::NOT_HERE)),
        }
    }

    async fn progress(&mut self, ctx: &Ctx<'_>) -> Next {
        let lang = self.lang;
        match self.at {
            At::Page => {
                if let Some(site) = self.open_first.take() {
                    let opened = tokio::select! {
                        r = tokio::time::timeout(SITE_OPEN_MAX, self.host.open_site(&site)) => r,
                        _ = ctx.stop.cancelled() => {
                            // Stopped while it opened: back to the choice.
                            self.at = At::Site;
                            return Next::Show;
                        }
                    };
                    match opened {
                        Ok(Ok(())) => {
                            *self.last_site.lock().unwrap_or_else(|e| e.into_inner()) = Some(site);
                        }
                        Ok(Err(e)) => {
                            log::info!("voice message: the site did not open: {}", e.message);
                            self.notice = Some(e.shown(lang));
                            self.at = At::Site;
                            return Next::Show;
                        }
                        Err(_) => {
                            log::info!("voice message: the site did not open in time");
                            self.notice = Some(tr!(lang, voice_message::SITE_TOO_LONG));
                            self.at = At::Site;
                            return Next::Show;
                        }
                    }
                }
                self.open_page(ctx).await;
                Next::Show
            }
            At::Generate => {
                let (Some(v), Some(text)) = (self.voice.clone(), self.text.clone()) else {
                    self.at = self.first();
                    return Next::Show;
                };
                match self.host.generate(&v.id, &text).await {
                    Ok(secs) if secs > MAX_SECS => {
                        self.notice = Some(tr!(
                            lang,
                            voice_message::TOO_LONG_SPEECH,
                            secs = format!("{secs:.0}"),
                            max = format!("{MAX_SECS:.0}")
                        ));
                        self.at = At::Text;
                    }
                    Ok(secs) => {
                        self.secs = Some(secs);
                        self.at = At::Confirm;
                    }
                    Err(e) => {
                        log::info!("voice message: the speech was not made: {}", e.message);
                        self.notice = Some(e.shown(lang));
                        self.at = At::Text;
                    }
                }
                Next::Show
            }
            At::Sending => {
                let Some(consent) = self.consent.take() else {
                    self.at = At::Confirm;
                    return Next::Show;
                };
                let allowed = self
                    .rate
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take(Instant::now());
                if !allowed {
                    self.notice = Some(tr!(lang, voice_message::TOO_MANY));
                    self.at = At::Confirm;
                    self.host.show_stage(true).await;
                    return Next::Show;
                }
                self.host.show_stage(false).await;
                // One click for the audios listed: sent one after the other,
                // the page and the discussion checked again before each; the
                // first failure stops the rest.
                // Several files: each made the one sent, in turn.
                let files: Vec<Option<std::path::PathBuf>> = if self.files.len() > 1 {
                    self.files.iter().map(|f| Some(f.0.clone())).collect()
                } else {
                    Vec::new()
                };
                let ids: Vec<Option<String>> = if self.audios.len() > 1 {
                    self.audios.iter().map(|a| Some(a.0.clone())).collect()
                } else if !files.is_empty() {
                    vec![None; files.len()]
                } else {
                    vec![None]
                };
                let total = ids.len();
                let mut sent = 0usize;
                let mut secs_sent = 0.0;
                let mut result: Result<(f64, bool), String> = Ok((0.0, true));
                for (k, id) in ids.into_iter().enumerate() {
                    if let Some(id) = &id
                        && self.host.use_generated(id).await.is_none()
                    {
                        result = Err(mt!(workflows::send_voice_message::UNKNOWN_AUDIO));
                        break;
                    }
                    if let Some(Some(p)) = files.get(k) {
                        let used = if self.doc {
                            self.host.use_document(p).await.map(|_| ())
                        } else {
                            self.host.use_file(p).await.map(|_| ())
                        };
                        if let Err(why) = used {
                            result = Err(why);
                            break;
                        }
                    }
                    let send = self.host.send(
                        &self.target,
                        self.send_label.as_deref(),
                        self.form,
                        &consent,
                        ctx.stop.clone(),
                    );
                    tokio::pin!(send);
                    let mut tick = tokio::time::interval(Duration::from_millis(500));
                    let r = loop {
                        tokio::select! {
                            r = &mut send => break r,
                            _ = tick.tick() => ctx.show_progress(&self.step()),
                        }
                    };
                    match r {
                        Ok(s) => {
                            self.pressed = true;
                            sent += 1;
                            secs_sent += s.secs;
                            result = Ok((secs_sent, s.verified));
                            if !s.verified {
                                // Unknown: the rest waits for the user.
                                break;
                            }
                        }
                        Err(NotSent { why, try_file }) => {
                            // The recording failed: the file is offered on
                            // the confirm, for a new click.
                            if try_file && self.form == Form::Voice {
                                self.recording_failed = true;
                            }
                            result = Err(if sent > 0 {
                                format!(
                                    "{} {why}",
                                    tr!(lang, voice_message::SENT_SOME, sent = sent, total = total)
                                )
                            } else {
                                why
                            });
                            break;
                        }
                    }
                }
                let _ = consent;
                self.sending = None;
                match result {
                    Ok((_, false)) => {
                        // Pressed, not seen to go: never the confirm again
                        // as if nothing happened.
                        self.at = At::Unknown;
                        self.host.show_stage(true).await;
                        Next::Show
                    }
                    Ok((secs, true)) => {
                        self.host.discard().await;
                        // Told to the assistant's next turn: the site, the
                        // form and the length; the discussion's name stays
                        // in code (the action history's handle).
                        let form = match self.form {
                            Form::Voice => SendForm::VoiceMessage,
                            Form::File => SendForm::Document,
                        };
                        ctx.host.record_change(
                            crate::StateChange::message_sent(
                                &self.target.site,
                                form.as_str(),
                                (secs > 0.0).then_some(secs),
                            )
                            .titled(self.target.chat.as_deref()),
                        );
                        Next::Done(json!({
                            "sent": true,
                            "secs": (secs * 10.0).round() / 10.0,
                            "say": tr!(lang, voice_message::SENT),
                        }))
                    }
                    Err(why) => {
                        self.notice = Some(if self.recording_failed && self.form == Form::Voice {
                            format!(
                                "{why} {}",
                                tr!(lang, voice_message::RECORDING_FAILED_TRY_FILE)
                            )
                        } else {
                            why
                        });
                        self.at = At::Confirm;
                        self.host.show_stage(true).await;
                        Next::Show
                    }
                }
            }
            _ => Next::Show,
        }
    }

    fn browser(&mut self) -> Option<&mut super::browser::FileBrowser> {
        (self.at == At::File).then_some(&mut self.browser)
    }

    fn spoken_on_confirm(&self, step: &Step, text: &str, lang: Lang) -> Option<ModelAnswer> {
        use cs_lang::lex::voice_message as vm;
        if self.at != At::Confirm {
            return None;
        }
        // One of its own buttons, said by its label.
        if let Some(voice::Spoken::Input(i @ Input::Action(_))) =
            voice::match_action(step, text, lang)
        {
            return Some(ModelAnswer::Input(i));
        }
        if let Some(v) = self.spoken_values(text) {
            return Some(ModelAnswer::Values(v));
        }
        let lex = cs_lang::lexicon(lang);
        let short = cs_lang::fold(text).split_whitespace().count() <= 6;
        if self.made_here() && short && lex.has(vm::AGAIN, text) {
            return Some(ModelAnswer::Input(Input::Action("again".into())));
        }
        if self.made_here() && short && lex.has(vm::CHANGE_VOICE, text) {
            return Some(ModelAnswer::Input(Input::Action("change-voice".into())));
        }
        None
    }

    /// "With the voice of Bob instead", "send it to Alice instead", "as a
    /// document": one value, read in code; the others are kept.
    fn spoken_values(&self, text: &str) -> Option<Map<String, Value>> {
        use cs_lang::lex::voice_message as vm;
        let lang = self.lang;
        if matches!(self.at, At::Sending | At::Generate | At::Page | At::Text) {
            return None;
        }
        let lex = cs_lang::lexicon(lang);
        let said = without(&lex, vm::INSTEAD, text);
        let mut out = Map::new();
        if self.made_here() && !self.voices.is_empty() {
            let names: Vec<String> = self.voices.iter().map(|v| v.name.clone()).collect();
            if let Some(name) = super::params::voice_named(lang, &said, &names) {
                out.insert("voice".into(), name.into());
            }
        }
        if out.is_empty()
            && let Some((to, _)) = super::generated_audio::send_words(lang, &said)
        {
            out.insert("to".into(), to.into());
        }
        if !self.doc
            && let Some(f) = super::params::send_form_said(lang, &said)
        {
            out.insert("form".into(), f.as_str().into());
        }
        (!out.is_empty()).then_some(out)
    }

    async fn fill(
        &mut self,
        _ctx: &Ctx<'_>,
        values: &Map<String, Value>,
    ) -> Result<Vec<String>, String> {
        let lang = self.lang;
        let mut applied = Vec::new();
        // Checked whole before anything changes.
        let voice = match values.get("voice").and_then(Value::as_str) {
            Some(v) if self.made_here() => {
                match named(lang, &self.voices, v, self.assistant.as_deref()) {
                    crate::voice_names::NameMatch::One(x) => Some(x.clone()),
                    _ => return Err(tr!(lang, voice_message::CHOOSE_VOICE)),
                }
            }
            Some(_) => return Err(tr!(lang, voice_message::NOT_HERE)),
            None => None,
        };
        let form = match values.get("form").and_then(Value::as_str) {
            Some(f) => Some(
                SendForm::parse(f)
                    .filter(|f| self.site_forms().contains(f))
                    .ok_or_else(|| tr!(lang, voice_message::NOT_HERE))?,
            ),
            None => None,
        };
        let to = values
            .get("to")
            .and_then(Value::as_str)
            .map(cs_lang::trim_heard)
            .filter(|t| !t.is_empty())
            .map(String::from);
        if let Some(v) = voice {
            if self.own || self.voice.as_ref().map(|x| &x.id) != Some(&v.id) {
                log::info!("voice message: another voice, the text kept");
                self.secs = None;
            }
            self.own = false;
            self.voice = Some(v);
            applied.push("voice".to_string());
        }
        if let Some(f) = form {
            self.chosen = Some(f.into());
            applied.push("form".to_string());
        }
        if let Some(to) = to {
            // Another discussion: the audio is kept, the discussion opened,
            // and a send there is no duplicate of one made here.
            log::info!("voice message: another recipient, the message kept");
            self.to = Some(to);
            self.target.chat = None;
            self.target.chat_pin = None;
            self.open_first = None;
            self.at = At::Page;
            applied.push("to".to_string());
        }
        if applied.is_empty() {
            return Err(tr!(lang, voice_message::NOT_HERE));
        }
        self.pressed = false;
        self.resend = false;
        self.notice = None;
        if !applied.iter().any(|k| k == "to") {
            self.at = match self.at {
                // The form answered: on to the page.
                At::Form => At::Page,
                // A voice changed: generated again; a form: the confirm.
                At::Confirm | At::Voice if self.made_here() => self.first(),
                at => at,
            };
        }
        Ok(applied)
    }

    fn back(&mut self) -> bool {
        match self.at {
            At::Confirm if self.file.is_some() || !self.files.is_empty() => {
                // Another file.
                self.file = None;
                self.files.clear();
                self.secs = None;
                self.notice = None;
                self.at = At::File;
                true
            }
            At::Confirm if self.own => {
                self.again();
                true
            }
            At::Confirm | At::Text => {
                if self.at == At::Confirm {
                    self.at = At::Text;
                    self.draft = self.text.clone().unwrap_or_default();
                    // Edited, it is said again.
                    self.text = None;
                } else if self.voices.len() > 1 {
                    self.at = At::Voice;
                    self.voice = None;
                } else {
                    return false;
                }
                self.notice = None;
                true
            }
            _ => false,
        }
    }

    async fn cleanup(&mut self, _ctx: &Ctx<'_>) {
        self.consent = None;
        self.host.discard().await;
        self.host.show_stage(false).await;
    }

    fn spoken_answer(&self, step: &Step, said: &str, lang: Lang) -> Option<super::voice::Spoken> {
        // A discussion near the name asked: "yes" takes it, "no" clears it.
        if self.at == At::Who
            && let Some(g) = &self.who_guess
            && let Some(r) = super::near::reply(lang, said, g)
        {
            return Some(super::voice::Spoken::Input(super::near::input(r)));
        }
        super::voice::match_spoken(step, said, lang)
    }

    fn slots(&self) -> Value {
        json!({
            "voice": self.voice.as_ref().map(|v| v.name.clone()),
            "text": self.text.is_some(),
            "site": self.target.site,
            "generated_audio": self.generated,
            "file": self.file.is_some() || !self.files.is_empty(),
            "files": self.files.len(),
            "recording_failed": self.recording_failed,
            "form": self.chosen.map(|f| if f == Form::Voice { "voice_message" } else { "document" }),
            "document": self.doc,
            "own_voice": self.own,
        })
    }
}

/// A host with no page: scripted answers, calls recorded in order (tests).
pub struct FakeMessages {
    pub voices: Vec<MessageVoice>,
    pub session: Option<String>,
    /// The assistant's voice (listed first).
    pub assistant: Option<String>,
    pub secs: f64,
    /// What the next send answers.
    pub send_result: Mutex<Result<Sent, String>>,
    /// What the next sends answer, in order (then `send_result`).
    pub send_results: Mutex<VecDeque<Result<Sent, String>>>,
    pub target_error: Mutex<Option<String>>,
    pub calls: Mutex<Vec<String>>,
    /// The generated audios `use_generated` knows, by id.
    pub generated: Vec<(String, f64, String)>,
    /// The page has no record control (only a file can go).
    pub no_record: bool,
    /// Voice sends that fail as a recording that did not work.
    pub recording_fails: Mutex<u32>,
    /// `open_site` never answers (a page that never comes).
    pub site_hangs: bool,
    /// No page is shown: the site is opened first.
    pub no_page: bool,
    /// The model's starts per request (`None`: not counted).
    pub budget: Option<Mutex<crate::page::OpenBudget>>,
}

impl Default for FakeMessages {
    fn default() -> Self {
        Self {
            voices: vec![
                MessageVoice {
                    id: "v-alice".into(),
                    name: "Alice".into(),
                    someone_else: true,
                    model: None,
                },
                MessageVoice {
                    id: "v-me".into(),
                    name: "Moi".into(),
                    someone_else: false,
                    model: None,
                },
            ],
            session: Some("v-alice".into()),
            assistant: None,
            secs: 4.0,
            send_result: Mutex::new(Ok(Sent {
                secs: 4.0,
                verified: true,
            })),
            send_results: Mutex::default(),
            target_error: Mutex::new(None),
            calls: Mutex::default(),
            generated: vec![("g-1".into(), 12.0, "Hello from the app".into())], // lang: sample
            no_record: false,
            recording_fails: Mutex::new(0),
            site_hangs: false,
            no_page: false,
            budget: None,
        }
    }
}

impl FakeMessages {
    fn log(&self, s: String) {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).push(s);
    }
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[async_trait]
impl VoiceMessageHost for FakeMessages {
    async fn take_model_start(&self) -> ApiResult<()> {
        match &self.budget {
            None => Ok(()),
            Some(b) => b
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take_voice_message()
                .map_err(|e| crate::studio::ApiError::forbidden(e.to_string())),
        }
    }
    async fn target(&self, record: Option<&str>, chat: Option<&str>) -> ApiResult<MessageTarget> {
        self.log(format!(
            "target {} {}",
            record.unwrap_or("found"),
            chat.unwrap_or("-")
        ));
        if let Some(e) = self
            .target_error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            return Err(crate::studio::ApiError::forbidden(e));
        }
        Ok(MessageTarget {
            site: "chat.example".into(),
            url: "https://chat.example/".into(),
            chat: chat.map(|_| "Alice Martin".into()),
            record_pin: if self.no_record {
                String::new()
            } else {
                "pin-rec".into()
            },
            chat_pin: chat.map(|_| "pin-chat".into()),
            box_pin: Some("pin-box".into()),
        })
    }
    async fn voices(&self) -> Vec<MessageVoice> {
        self.voices.clone()
    }
    async fn session_voice(&self) -> Option<String> {
        self.session.clone()
    }
    async fn assistant_voice(&self) -> Option<String> {
        self.assistant.clone()
    }
    async fn generate(&self, voice_id: &str, text: &str) -> ApiResult<f64> {
        self.log(format!("generate {voice_id} {text}"));
        Ok(self.secs)
    }
    async fn show_stage(&self, on: bool) {
        self.log(format!("stage {on}"));
    }
    async fn send(
        &self,
        target: &MessageTarget,
        send_label: Option<&str>,
        form: Form,
        _consent: &Consent,
        _stop: CancellationToken,
    ) -> Result<Sent, NotSent> {
        if form == Form::File {
            self.log(format!(
                "send-file {}",
                target.box_pin.as_deref().unwrap_or("-")
            ));
        } else {
            self.log(format!(
                "send {} {}",
                target.record_pin,
                send_label.unwrap_or("-")
            ));
            let mut fails = self
                .recording_fails
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if *fails > 0 {
                *fails -= 1;
                return Err(NotSent {
                    why: "The recording did not start.".into(), // lang: sample
                    try_file: true,
                });
            }
        }
        if let Some(r) = self
            .send_results
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
        {
            return r.map_err(NotSent::from);
        }
        self.send_result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .map_err(NotSent::from)
    }
    async fn discard(&self) {
        self.log("discard".into());
    }
    async fn use_generated(&self, id: &str) -> Option<(f64, MessageVoice, String)> {
        self.log(format!("use_generated {id}"));
        let (_, secs, text) = self.generated.iter().find(|g| g.0 == id)?;
        Some((*secs, self.voices[0].clone(), text.clone()))
    }
    async fn use_file(&self, path: &std::path::Path) -> Result<(f64, String), String> {
        self.log(format!("use_file {}", path.display()));
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok((7.0, name))
    }
    async fn use_own_take(&self) -> Result<f64, String> {
        self.log("use_own_take".into());
        Ok(self.secs)
    }
    async fn sweep(&self) {
        self.log("sweep".into());
    }
    async fn page_open(&self) -> bool {
        !self.no_page
    }
    async fn use_document(&self, path: &std::path::Path) -> Result<(u64, String), String> {
        self.log(format!("use_document {}", path.display()));
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok((2048, name))
    }
    async fn open_site(&self, host: &str) -> ApiResult<()> {
        self.log(format!("open_site {host}"));
        if self.site_hangs {
            std::future::pending::<()>().await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rate_cap_counts_a_minute() {
        let mut r = RateCap::default();
        let t0 = Instant::now();
        for _ in 0..SENDS_PER_WINDOW {
            assert!(r.take(t0));
        }
        assert!(!r.take(t0 + Duration::from_secs(30)));
        assert!(r.take(t0 + RATE_WINDOW));
    }

    #[test]
    fn a_voice_is_named_by_id_or_by_a_name_that_fits_one() {
        let vs = vec![
            MessageVoice {
                id: "a".into(),
                name: "Alice".into(),
                someone_else: true,
                model: None,
            },
            MessageVoice {
                id: "b".into(),
                name: "Bob".into(),
                someone_else: false,
                model: None,
            },
            MessageVoice {
                id: "c".into(),
                name: "bob".into(),
                someone_else: false,
                model: None,
            },
        ];
        use crate::voice_names::NameMatch;
        let id = |said: &str| match named(Lang::English, &vs, said, None) {
            NameMatch::One(v) => Some(v.id.clone()),
            _ => None,
        };
        assert_eq!(id("a").as_deref(), Some("a"));
        assert_eq!(id("alice").as_deref(), Some("a"));
        // Two voices called Bob with one model each: the user is asked.
        assert!(id("Bob").is_none());
        assert!(
            matches!(named(Lang::English, &vs, "Bob", None), NameMatch::Models(v) if v.len() == 2)
        );
        assert!(id("Zoé").is_none());
        // Being the assistant voice does not resolve a recipient voice ambiguity.
        assert!(
            matches!(named(Lang::English, &vs, "Bob", Some("c")), NameMatch::Models(v) if v.len() == 2)
        );
    }

    #[test]
    fn the_text_is_one_line_and_bounded() {
        assert_eq!(
            clean_text(Lang::French, "  Salut\n  Paul ").unwrap(),
            "Salut Paul"
        );
        assert!(clean_text(Lang::French, "   ").is_err());
        assert!(clean_text(Lang::French, &"x".repeat(MAX_TEXT_CHARS + 1)).is_err());
    }
}
