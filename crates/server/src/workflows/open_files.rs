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

//! `open_files`: the file picker. "Je veux ouvrir un fichier", "choisis des
//! fichiers", "montre mes fichiers": the host's `files` block in selection
//! mode (files and folders, several at once; [`Pick`]), then the items
//! chosen, each with the icon of its kind and a preview that fits it (a
//! player for a sound, a thumbnail for an image, the first lines of a text,
//! the count of a folder), and one question: what to do with them. The
//! actions offered are computed from the kinds; each hands over to the
//! workflow that does it with `selection: true`, so the file is never asked
//! again. The selection is recorded for the session ([`Selection`]): "envoie
//! ce fichier à John" later takes it too.
//!
//! | step | expects | then |
//! |---|---|---|
//! | `of-pick` | the picker (confirm in the block, or a double-click on a file); choice: `close` | `of-picked` |
//! | `of-picked` | choice among the actions for these kinds (`listen`, `send`, `clone`, `edit`, `transcribe`, `open`, `change`, `close`); said: "envoie-le à John sur WhatsApp" | `of-to` (send, no recipient yet), `of-pick` (change, open), done (a hand-over, close) |
//! | `of-to` | text: who to send it to (dictated) | done: `send_voice_message` takes over |
//!
//! File names are shown to the user only: the model's view of this workflow
//! holds counts and kinds ([`Selection::model_view`]).

use async_trait::async_trait;
use cs_lang::lex::open_files as w;
use cs_lang::{Lang, mt, tr};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::browser::{Entry, FileBrowser, Pick};
use super::selection::{Item, Kind, Selection};
use super::voice::{self, normalise};
use super::{Ctx, Expect, Input, ModelAnswer, Next, Opt, Step, Workflow, WorkflowDef};
use crate::stage::protocol::Node;

/// The workflows the chosen items hand over to: a host must register
/// them all.
pub const HANDOVER_TARGETS: &[&str] = &[
    "send_voice_message",
    "clone_voice",
    "audio_workbench",
    "open_files",
];

/// Items shown with a preview; the rest are counted.
pub const SHOWN: usize = 12;
/// A text previewed shows this many of its first lines, read from at most
/// [`TEXT_BYTES`].
pub const TEXT_LINES: usize = 8;
pub const TEXT_BYTES: usize = 4096;
/// Audio files one voice message confirmation sends at most.
pub const MAX_SEND: usize = super::voice_message::MAX_PER_CONFIRM;

/// The utterance (name and polite words already off) asks for the picker:
/// a phrase of `open_files.open` whole, or a short request with a verb that
/// opens, shows or chooses and a word for files, no word for folders, no
/// negation, and nothing else asked (a send, a clone…).
pub fn is_open_phrase(lang: Lang, core: &str) -> bool {
    let lex = cs_lang::lexicon(lang);
    let u = normalise(core);
    if lex.is(w::OPEN, &u) {
        return true;
    }
    let n = u.split(' ').filter(|x| !x.is_empty()).count();
    if n == 0 || n > 10 || lex.any_word(w::OPEN_NOT, &u) {
        return false;
    }
    if super::route::classify(lang, core).is_some_and(|i| i != super::route::Intent::Play) {
        return false;
    }
    lex.any_word(w::OPEN_VERBS, &u)
        && lex.any_word(w::FILE_WORDS, &u)
        && !lex.any_word(w::FOLDER_WORDS, &u)
}

/// The utterance asks for the folder explorer ("ouvre un dossier",
/// "explorateur de dossiers"): `browse_directory`.
pub fn is_folder_phrase(lang: Lang, core: &str) -> bool {
    let lex = cs_lang::lexicon(lang);
    let u = normalise(core);
    let n = u.split(' ').filter(|x| !x.is_empty()).count();
    if lex.is(w::OPEN_FOLDERS, &u) {
        return true;
    }
    n > 0
        && n <= 8
        && !lex.any_word(w::OPEN_NOT, &u)
        && lex.any_word(w::OPEN_VERBS, &u)
        && lex.any_word(w::FOLDER_WORDS, &u)
        && !lex.any_word(w::FILE_WORDS, &u)
}

/// The utterance refers to a file in context ("ce fichier", "ces
/// fichiers", "this file"): a word that points followed by a file word.
pub fn refers_to_file(lang: Lang, said: &str) -> bool {
    let lex = cs_lang::lexicon(lang);
    let u = normalise(said);
    let words: Vec<&str> = u.split(' ').filter(|x| !x.is_empty()).collect();
    words.windows(2).any(|p| {
        (lex.word(w::THIS_WORDS, p[0]) || lex.word(w::THIS_PRONOUNS, p[0]))
            && lex.word(w::FILE_WORDS, p[1])
    })
}

/// The utterance refers to something in context, the chosen files: a file
/// it points at ("ce fichier", "these files"), the selection named ("la
/// sélection", "the chosen files"), a word that points at a sound ("this
/// recording", "cette voix", `this_things`) or at nothing named ("clone
/// this"), or a pronoun (`this_pronouns`, which may also be articles: "la" in "la
/// voix d'Alice") only where it stands for something: at the end ("clone
/// it"), before a verb ("je veux le cloner") or before one of
/// `after_pronoun` ("clone-la avec OmniVoice"). A request such as "clone a
/// voice" or "clone the voice of Alice" refers to nothing: a selection
/// recorded earlier is never taken for it.
pub fn refers_to_selection(lang: Lang, said: &str) -> bool {
    if refers_to_file(lang, said) {
        return true;
    }
    let lex = cs_lang::lexicon(lang);
    let u = normalise(said);
    let words: Vec<&str> = u.split(' ').filter(|x| !x.is_empty()).collect();
    words.iter().enumerate().any(|(i, x)| {
        if lex.word(w::SELECTION_WORDS, x) {
            return true;
        }
        let points = lex.word(w::THIS_WORDS, x);
        if !points && !lex.word(w::THIS_PRONOUNS, x) {
            return false;
        }
        match words.get(i + 1) {
            None => true,
            Some(next) => {
                lex.word(w::AFTER_PRONOUN, next)
                    || super::route::classify(lang, next).is_some()
                    // "cette voix", "this recording"; never "this
                    // discussion", which points at something else.
                    || (points && lex.word(w::THIS_THINGS, next))
            }
        }
    })
}

/// The place an opening request names ("dans Téléchargements"), by kind.
pub fn place_named(lang: Lang, core: &str) -> Option<&'static str> {
    use cs_lang::lex::browser::places as p;
    let lex = cs_lang::lexicon(lang);
    let u = normalise(core);
    PLACES
        .into_iter()
        .zip([p::DOWNLOADS, p::DOCUMENTS, p::DESKTOP, p::MUSIC, p::MOVIES])
        .find(|(_, c)| lex.has(*c, &u))
        .map(|(k, _)| k)
}

/// The places a folder is named by (`folder`'s values: the user's
/// Downloads, Documents...).
pub const PLACES: [&str; 5] = ["downloads", "documents", "desktop", "music", "movies"];

/// A request about the recorded selection, read in code: the workflow that
/// does it and its arguments (`selection: true`, never a path). "Envoie ce
/// fichier comme message vocal sur WhatsApp à John", "oublie la sélection"
/// (`forget`: no workflow).
#[derive(Debug, Clone, PartialEq)]
pub enum SelectionRequest {
    Start(&'static str, Map<String, Value>),
    Forget,
}

pub fn selection_request(lang: Lang, said: &str, sel: &Selection) -> Option<SelectionRequest> {
    let lex = cs_lang::lexicon(lang);
    let u = normalise(said);
    if lex.is(w::FORGET, &u) {
        return Some(SelectionRequest::Forget);
    }
    // "Montre la sélection", "reviens au fichier": the chosen items again.
    if lex.is(w::SHOW_SELECTION, &u) {
        let mut a = Map::new();
        a.insert("view".into(), "selection".into());
        return Some(SelectionRequest::Start("open_files", a));
    }
    // Any file can be sent (audio as a voice message or a document, the
    // rest as a document); the other actions need a sound.
    if !sel.files().is_empty()
        && refers_to_selection(lang, said)
        && let Some((to, site)) = super::generated_audio::send_words(lang, said)
    {
        let mut a = Map::new();
        a.insert("selection".into(), true.into());
        a.insert("to".into(), to.into());
        if let Some(s) = site {
            a.insert("site".into(), s.into());
        }
        // "Comme document": the form said with the send is never asked.
        if let Some(f) = super::params::send_form_said(lang, said) {
            a.insert("form".into(), f.as_str().into());
        }
        return Some(SelectionRequest::Start("send_voice_message", a));
    }
    if sel.sound_files().is_empty() {
        return None;
    }
    let n = u.split(' ').filter(|x| !x.is_empty()).count();
    if n > 8 || !refers_to_selection(lang, said) {
        return None;
    }
    let mut a = Map::new();
    a.insert("selection".into(), true.into());
    let name = match super::route::classify(lang, said)? {
        super::route::Intent::Clone => "clone_voice",
        super::route::Intent::Edit => "audio_workbench",
        super::route::Intent::Transcribe => {
            a.insert("then".into(), "transcribe".into());
            "audio_workbench"
        }
        _ => return None,
    };
    Some(SelectionRequest::Start(name, a))
}

pub struct Def;

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "open_files"
    }
    fn navigable(&self) -> bool {
        true
    }
    fn description(&self) -> String {
        mt!(workflows::open_files::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::open_files::ARGS)
    }
    fn params(&self) -> &'static [super::params::Param] {
        use super::params::{Param, Source as S, Ty};
        const P: &[Param] = &[
            Param::new("folder", Ty::Place, "of-pick")
                .from(&[S::Args, S::Request])
                .options(&PLACES),
            Param::new("pick", Ty::Choice, "of-pick").options(&["any", "files", "folders"]),
            Param::new("multiple", Ty::Choice, "of-pick").options(&["true", "false"]),
        ];
        P
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let pick = match args.get("pick").and_then(Value::as_str) {
            Some(p) => Pick::from_id(p).ok_or_else(|| mt!(workflows::open_files::BAD_PICK))?,
            None => Pick::Any,
        };
        let multiple = args
            .get("multiple")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let mut browser = FileBrowser::picker(pick, multiple);
        browser.set_native(crate::os_words::open_in_file_manager(ctx.lang));
        let places = ctx.host.places(ctx.lang).await;
        let recorded = ctx.stage.selection();
        let start = match args.get("folder").and_then(Value::as_str) {
            Some(k) => Some(
                places
                    .iter()
                    .find(|p| p.kind.eq_ignore_ascii_case(k))
                    .map(|p| p.path.clone())
                    .ok_or_else(|| mt!(workflows::open_files::BAD_FOLDER))?,
            ),
            // Opened again: where the last selection was made, still ticked.
            None => match recorded.as_ref().and_then(|s| s.items.first()) {
                Some(i) => i.path.parent().map(Path::to_path_buf),
                None => ctx.host.start_dir().await,
            },
        };
        browser.begin(ctx.host.as_ref(), ctx.lang, start).await;
        if multiple && let Some(s) = &recorded {
            browser.set_selection(s.items.iter().map(Item::entry).collect());
        }
        let mut wf = OpenFiles {
            lang: ctx.lang,
            browser,
            at: At::Pick,
            items: Vec::new(),
            previews: Vec::new(),
            pending: Vec::new(),
            to: String::new(),
            notice: args.get("notice").and_then(Value::as_str).map(String::from),
            queue: None,
            transcript: None,
            send_form: None,
            transcribed_now: false,
        };
        // The chosen files again ("montre la sélection", back after an
        // action): the scene as it was.
        if args.get("view").and_then(Value::as_str) == Some("selection") {
            let s = recorded.ok_or_else(|| mt!(workflows::open_files::NO_SELECTION))?;
            let entries = s.items.iter().map(Item::entry).collect();
            wf.take(ctx, entries).await?;
        }
        Ok(Box::new(wf))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Pick,
    Picked,
    To,
}

/// What an item shows under its line.
#[derive(Debug, Clone, PartialEq)]
enum Preview {
    /// A sound: the host plays the registered file whole (two minutes at
    /// most).
    Player {
        source: String,
        secs: Option<f64>,
    },
    /// An image, through the paste store's checks and caps.
    Image {
        paste: String,
        w: u32,
        h: u32,
    },
    Text(String),
    /// A folder: how many entries it lists.
    Folder(usize),
    None,
}

struct OpenFiles {
    lang: Lang,
    browser: FileBrowser,
    at: At,
    items: Vec<Item>,
    previews: Vec<Preview>,
    /// What the browser confirmed, until it becomes `items`.
    pending: Vec<Entry>,
    /// The recipient typed or said (the send's step).
    to: String,
    /// A line shown on the chosen items (an outcome, a hand-over refused).
    notice: Option<String>,
    /// "Écouter à la suite" under way: stopped by any other action.
    queue: Option<tokio_util::sync::CancellationToken>,
    /// The transcript made in place: the item, its text, the model's name
    /// and the language code. Shown under the item; gone with the items.
    transcript: Option<(usize, String, String, String)>,
    /// A transcript was just made: the step says so instead of asking
    /// again.
    transcribed_now: bool,
    /// The send form its button stated ("as a voice message…", "as a
    /// document…"), carried to the send so it is never asked again.
    send_form: Option<&'static str>,
}

/// The first lines of a text file, or `None` when it is not text.
fn text_head(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; TEXT_BYTES];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    if buf.contains(&0) {
        return None;
    }
    let s = match std::str::from_utf8(&buf) {
        Ok(s) => s.to_string(),
        // Cut inside a character at the end: what comes before.
        Err(e) if e.error_len().is_none() => {
            String::from_utf8_lossy(&buf[..e.valid_up_to()]).into_owned()
        }
        Err(_) => return None,
    };
    let lines: Vec<String> = s
        .lines()
        .take(TEXT_LINES)
        .map(|l| l.chars().take(200).collect())
        .collect();
    Some(lines.join("\n"))
}

fn media_type(name: &str) -> Option<&'static str> {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => return None,
    })
}

impl OpenFiles {
    /// The items confirmed: their previews made (nothing is read before),
    /// the selection recorded.
    async fn take(&mut self, ctx: &Ctx<'_>, entries: Vec<Entry>) -> Result<Next, String> {
        if entries.is_empty() {
            return Err(tr!(self.lang, browser::NOTHING_SELECTED));
        }
        let mut items = Vec::new();
        let mut previews = Vec::new();
        for (i, e) in entries.iter().enumerate() {
            let mut item = Item::from_entry(e, self.browser.duration_of(&e.path));
            let preview = if i >= SHOWN {
                Preview::None
            } else {
                self.preview(ctx, &mut item).await
            };
            items.push(item);
            previews.push(preview);
        }
        log::info!("open_files: {} items chosen", items.len());
        ctx.stage.set_selection(Some(Selection::new(items.clone())));
        if let Some(f) = items.iter().find(|i| i.kind.has_sound()) {
            ctx.host.remember_file(&f.path).await;
        }
        self.items = items;
        self.previews = previews;
        self.transcript = None;
        self.at = At::Picked;
        Ok(Next::Show)
    }

    async fn preview(&self, ctx: &Ctx<'_>, item: &mut Item) -> Preview {
        match item.kind {
            Kind::Audio | Kind::Video => {
                if item.duration.is_none()
                    && let Ok(Ok(p)) = tokio::time::timeout(
                        Duration::from_secs(2),
                        ctx.host.probe_file(&item.path),
                    )
                    .await
                {
                    item.duration = Some(p.duration_secs);
                }
                Preview::Player {
                    source: ctx.stage.register_source(item.path.clone()),
                    secs: item.duration,
                }
            }
            Kind::Image => {
                let (Some(store), Some(t)) = (ctx.stage.paste_store(), media_type(&item.name))
                else {
                    return Preview::None;
                };
                if item
                    .size
                    .is_none_or(|s| s as usize > crate::stage::paste::MAX_IMAGE_BYTES)
                {
                    return Preview::None;
                }
                let path = item.path.clone();
                let stored = tokio::task::spawn_blocking(move || {
                    let bytes = std::fs::read(&path).ok()?;
                    store.store(t, &bytes).ok()
                })
                .await
                .ok()
                .flatten();
                match stored.map(|p| (p.id.clone(), p.content.clone())) {
                    Some((id, crate::stage::paste::PastedContent::Image(f))) => Preview::Image {
                        paste: id,
                        w: f.width,
                        h: f.height,
                    },
                    _ => Preview::None,
                }
            }
            Kind::Text => {
                let path = item.path.clone();
                match tokio::task::spawn_blocking(move || text_head(&path)).await {
                    Ok(Some(t)) if !t.trim().is_empty() => Preview::Text(t),
                    _ => Preview::None,
                }
            }
            Kind::Folder => match ctx.host.list_dir(&item.path).await {
                Ok(l) => Preview::Folder(l.entries.len() + l.more),
                Err(_) => Preview::None,
            },
            Kind::Other => Preview::None,
        }
    }

    fn sounds(&self) -> usize {
        self.items.iter().filter(|i| i.kind.has_sound()).count()
    }

    /// The items that are files (not folders): what a send attaches.
    fn files(&self) -> usize {
        self.items.iter().filter(|i| i.kind != Kind::Folder).count()
    }

    /// The actions for these kinds, in order.
    fn actions(&self) -> Vec<Opt> {
        let lang = self.lang;
        let mut out = Vec::new();
        let n = self.items.len();
        let sounds = self.sounds();
        let one = n == 1;
        if sounds >= 1 {
            out.push(
                Opt::new("listen", tr!(lang, open_files::LISTEN))
                    .icon("play")
                    .said(lang, w::LISTEN),
            );
        }
        if sounds >= 2 {
            out.push(
                Opt::new("listen_all", tr!(lang, open_files::LISTEN_ALL))
                    .icon("play")
                    .said(lang, w::LISTEN_ALL),
            );
        }
        let files = self.files();
        if files >= 1 && files == n {
            // Each button states its form, so the send never asks it:
            // audio only, as a voice message or as a document; anything
            // else, as a document.
            let too_many = |o: Opt| {
                if files > MAX_SEND {
                    o.disabled(tr!(lang, open_files::SEND_TOO_MANY, max = MAX_SEND))
                } else {
                    o
                }
            };
            if sounds == n {
                out.push(too_many(
                    Opt::new("send", tr!(lang, open_files::SEND))
                        .icon("voice")
                        .said(lang, w::SEND),
                ));
            }
            let doc = Opt::new("send_document", tr!(lang, open_files::SEND_FILE)).icon("file");
            out.push(too_many(if sounds == n {
                doc
            } else {
                doc.said(lang, w::SEND)
            }));
        }
        if one && sounds == 1 {
            out.push(
                Opt::new("clone", tr!(lang, open_files::CLONE))
                    .icon("voice")
                    .said(lang, w::CLONE),
            );
            out.push(
                Opt::new("edit", tr!(lang, open_files::EDIT))
                    .icon("scissors")
                    .said(lang, w::EDIT),
            );
            out.push(
                Opt::new("transcribe", tr!(lang, open_files::TRANSCRIBE))
                    .icon("pencil")
                    .said(lang, w::TRANSCRIBE),
            );
        }
        if one && self.items[0].kind == Kind::Folder {
            out.push(
                Opt::new("open", tr!(lang, open_files::OPEN_FOLDER))
                    .icon("folder")
                    .said(lang, w::OPEN_FOLDER),
            );
        }
        out.push(
            Opt::new("change", tr!(lang, open_files::CHANGE))
                .icon("file")
                .said(lang, w::CHANGE),
        );
        out.push(
            Opt::new("close", tr!(lang, open_files::CLOSE))
                .icon("close")
                .said(lang, w::CLOSE),
        );
        out
    }

    fn item_line(&self, it: &Item) -> String {
        let lang = self.lang;
        let kind = match it.kind {
            Kind::Audio => tr!(lang, open_files::KIND_AUDIO),
            Kind::Video => tr!(lang, open_files::KIND_VIDEO),
            Kind::Image => tr!(lang, open_files::KIND_IMAGE),
            Kind::Text => tr!(lang, open_files::KIND_TEXT),
            Kind::Folder => tr!(lang, open_files::KIND_FOLDER),
            Kind::Other => tr!(lang, open_files::KIND_OTHER),
        };
        format!("{} · {kind}", it.name)
    }

    fn picked_step(&self) -> Step {
        let lang = self.lang;
        let n = self.items.len();
        let say = if self.transcribed_now {
            tr!(lang, open_files::HERE_TRANSCRIPT)
        } else if n == 1 && self.items[0].kind == Kind::Folder {
            tr!(lang, open_files::WHAT_FOLDER)
        } else if n == 1 {
            tr!(lang, open_files::WHAT_FILE)
        } else {
            cs_lang::trn!(lang, open_files::WHAT_SEVERAL, n)
        };
        let mut s = Step::new(
            "of-picked",
            cs_lang::trn!(lang, open_files::PICKED_TITLE, n),
            say,
            Expect::Choice {
                options: self.actions(),
            },
        );
        s.can_back = false;
        s.can_cancel = false;
        // Not `acts`: the working scene would take the players away while
        // Listen looks for them.
        s.notice = self.notice.clone();
        for (i, (it, pv)) in self
            .items
            .iter()
            .zip(&self.previews)
            .enumerate()
            .take(SHOWN)
        {
            let mut row = Node::trusted(format!("of-item-{i}"), "stack").prop("gap", "sm");
            row = row.child(
                Node::trusted(format!("of-name-{i}"), "text")
                    .prop("text", self.item_line(it))
                    .prop("icon", it.kind.icon()),
            );
            match pv {
                Preview::Player { source, secs } => {
                    let mut p = Node::trusted(format!("of-play-{i}"), "player")
                        .prop("clip", source.clone())
                        .prop("label", tr!(lang, open_files::LISTEN))
                        .prop("state", "idle");
                    if let Some(d) = secs {
                        p = p.prop("durationSecs", (d * 10.0).round() / 10.0);
                    }
                    row = row.child(p);
                }
                Preview::Image { paste, w, h } => {
                    row = row.child(
                        Node::trusted(format!("of-img-{i}"), "image")
                            .prop("paste", paste.clone())
                            .prop("alt", it.name.clone())
                            .prop("width", u64::from(*w))
                            .prop("height", u64::from(*h)),
                    );
                }
                Preview::Text(t) => {
                    row = row.child(
                        Node::trusted(format!("of-text-{i}"), "text")
                            .prop("text", t.clone())
                            .prop("mono", true)
                            .prop("size", "sm")
                            .prop("clamp", 4),
                    );
                }
                Preview::Folder(k) => {
                    row = row.child(
                        Node::trusted(format!("of-count-{i}"), "text")
                            .prop("text", cs_lang::trn!(lang, open_files::FOLDER_COUNT, *k))
                            .prop("tone", "muted")
                            .prop("size", "sm"),
                    );
                }
                Preview::None => {}
            }
            if let Some((_, txt, model, code)) = self.transcript.as_ref().filter(|t| t.0 == i) {
                row = row
                    .child(
                        Node::trusted(format!("of-transcript-{i}"), "text")
                            .prop("text", txt.clone()),
                    )
                    .child(
                        Node::trusted(format!("of-transcript-by-{i}"), "text")
                            .prop(
                                "text",
                                tr!(
                                    lang,
                                    open_files::TRANSCRIBED_BY,
                                    model = model,
                                    language = super::language_name_mid(lang, code)
                                        .unwrap_or_else(|| code.clone())
                                ),
                            )
                            .prop("tone", "muted")
                            .prop("size", "sm"),
                    );
            }
            s.body.push(row);
        }
        if n > SHOWN {
            s.body.push(
                Node::trusted("of-more", "text")
                    .prop(
                        "text",
                        cs_lang::trn!(lang, open_files::MORE_ITEMS, n - SHOWN),
                    )
                    .prop("tone", "muted")
                    .prop("size", "sm"),
            );
        }
        s
    }

    /// The hand-over to workflow `name` with the selection.
    /// The target starts once this one has ended; when it fails, or once
    /// it ends or is cancelled, these chosen items come back.
    fn hand_over(&self, name: &str, mut args: Map<String, Value>) -> Next {
        args.insert("selection".into(), true.into());
        log::info!("open_files: hand-over to {name}");
        Next::Done(json!({
            "handover": name,
            "private": {"start": {
                "workflow": name,
                "args": args,
                "back": {"workflow": "open_files", "args": {"view": "selection"}},
            }},
        }))
    }

    /// The player of the `n`-th item with a sound (0: the first).
    fn player_of(&self, n: usize) -> Option<String> {
        self.items
            .iter()
            .enumerate()
            .filter(|(i, it)| it.kind.has_sound() && *i < SHOWN)
            .nth(n)
            .map(|(i, _)| format!("of-play-{i}"))
    }

    fn send(&self, to: &str, site: Option<&str>) -> Result<Next, String> {
        let s = self.files();
        if s == 0 || s != self.items.len() {
            return Err(tr!(self.lang, open_files::NOT_HERE));
        }
        if s > MAX_SEND {
            return Err(tr!(self.lang, open_files::SEND_TOO_MANY, max = MAX_SEND));
        }
        let mut a = Map::new();
        a.insert("to".into(), to.into());
        if let Some(x) = site {
            a.insert("site".into(), x.into());
        }
        if let Some(f) = self.send_form {
            a.insert("form".into(), f.into());
        }
        Ok(self.hand_over("send_voice_message", a))
    }

    /// The send form said with the send, added to its hand-over.
    fn with_form(&self, out: &mut Next, form: &str) {
        if let Next::Done(v) = out
            && let Some(args) = v
                .pointer_mut("/private/start/args")
                .and_then(Value::as_object_mut)
        {
            args.insert("form".into(), form.into());
        }
    }

    fn spoken_picked(&self, said: &str) -> Option<Input> {
        if let Some((to, site)) = super::generated_audio::send_words(self.lang, said) {
            let form = super::params::send_form_said(self.lang, said).map(|f| f.as_str());
            return Some(Input::Action(format!(
                "send:{}",
                json!({"to": to, "site": site, "form": form})
            )));
        }
        // "Écoute le deuxième": a listen word and a position.
        let lex = cs_lang::lexicon(self.lang);
        let u = normalise(said);
        let words: Vec<&str> = u.split(' ').filter(|x| !x.is_empty()).collect();
        if words.len() <= 5 && words.iter().any(|x| lex.word(w::LISTEN, x)) {
            let n = words.iter().find_map(|x| {
                lex.ordinal(x)
                    .map(|n| n as usize)
                    .or_else(|| x.parse::<usize>().ok())
            });
            if let Some(n) = n.filter(|n| *n >= 1) {
                return Some(Input::Action(format!("listen-{}", n - 1)));
            }
        }
        None
    }
}

impl OpenFiles {
    async fn listen(&mut self, ctx: &Ctx<'_>, n: usize) -> Result<Next, String> {
        let id = self
            .player_of(n)
            .ok_or_else(|| tr!(self.lang, open_files::NOT_HERE))?;
        ctx.stage
            .play_player(&id)
            .await
            .map_err(|e| e.shown(self.lang))?;
        Ok(Next::Show)
    }

    /// Plays the players of the sounds one after the other, each once the
    /// one before has ended (two minutes each at most); any other action
    /// stops the queue.
    fn listen_all(&mut self, ctx: &Ctx<'_>) {
        let ids: Vec<String> = (0..self.sounds())
            .filter_map(|n| self.player_of(n))
            .collect();
        let stop = tokio_util::sync::CancellationToken::new();
        self.queue = Some(stop.clone());
        let stage = ctx.stage.clone();
        tokio::spawn(async move {
            for id in ids {
                if stop.is_cancelled() || stage.play_player(&id).await.is_err() {
                    return;
                }
                // Two minutes of sound at most; time paused does not count.
                let mut played = Duration::ZERO;
                let step = Duration::from_millis(200);
                while let Some((now, paused)) = stage.current_player() {
                    if now != id || stop.is_cancelled() || played > Duration::from_secs(130) {
                        break;
                    }
                    if !paused {
                        played += step;
                    }
                    tokio::time::sleep(step).await;
                }
                if stop.is_cancelled() {
                    return;
                }
                // The user stopped it (a click, "stop"): the queue stops too.
                if stage.player_end(&id) == Some(crate::reference::PlayEnd::Stopped) {
                    log::info!("open_files: listening in turn stopped by the user");
                    return;
                }
            }
        });
    }

    /// The one sound of the selection transcribed where it is shown: its
    /// audio decoded (the editor's working copy, removed at once), then the
    /// active speech-to-text model in the default language.
    async fn transcribe_here(&mut self, ctx: &Ctx<'_>) -> Result<Next, String> {
        let lang = self.lang;
        let host = ctx
            .host
            .editing()
            .ok_or_else(|| tr!(lang, open_files::NOT_HERE))?;
        let (i, path) = self
            .items
            .iter()
            .enumerate()
            .find(|(_, it)| it.kind.has_sound())
            .map(|(i, it)| (i, it.path.clone()))
            .ok_or_else(|| tr!(lang, open_files::NOT_HERE))?;
        let root = host.root();
        let decoded = tokio::task::spawn_blocking(move || {
            let s = cs_engine::edit::FileSession::open(&root, &path)?;
            let r = s.samples(&root);
            cs_engine::edit::FileSession::close(&root, &s.id);
            r
        })
        .await
        .map_err(|e| e.to_string())?;
        let (x, rate) = decoded.map_err(|e| match &e {
            cs_engine::EngineError::Edit(e) => super::edit_words::edit_error(e, lang),
            e => e.to_string(),
        })?;
        let code = ctx.host.default_language().await;
        let heard = host
            .transcribe(x, rate, &code)
            .await
            .map_err(|e| e.shown(lang))?;
        log::info!("open_files: transcribed in place");
        self.transcript = Some((i, heard.text, heard.model, code));
        self.transcribed_now = true;
        Ok(Next::Show)
    }

    async fn choice(&mut self, ctx: &Ctx<'_>, c: &str) -> Result<Next, String> {
        let lang = self.lang;
        self.transcribed_now = false;
        if let Some(q) = self.queue.take() {
            q.cancel();
        }
        match c {
            "listen_all" => {
                self.listen_all(ctx);
                Ok(Next::Show)
            }
            "close" => {
                ctx.host.stop_playing().await;
                Ok(Next::Done(json!({"closed": true})))
            }
            "listen" => self.listen(ctx, 0).await,
            "send" | "send_document" => {
                self.send_form = Some(if c == "send" && self.sounds() == self.items.len() {
                    "voice_message"
                } else {
                    "document"
                });
                if self.files() > MAX_SEND {
                    return Err(tr!(lang, open_files::SEND_TOO_MANY, max = MAX_SEND));
                }
                ctx.host.stop_playing().await;
                // A discussion open on the page shown: that is who it goes
                // to (the parameters' context fills it), nothing to ask.
                if ctx.host.open_chat().await.is_some() {
                    let s = self.files();
                    if s == 0 || s != self.items.len() {
                        return Err(tr!(lang, open_files::NOT_HERE));
                    }
                    let mut args = Map::new();
                    args.extend(self.send_form.map(|f| ("form".to_string(), f.into())));
                    return Ok(self.hand_over("send_voice_message", args));
                }
                self.at = At::To;
                Ok(Next::Show)
            }
            // Needs no other screen: the transcript comes under the file.
            "transcribe" if self.sounds() == 1 && ctx.host.editing().is_some() => {
                ctx.host.stop_playing().await;
                self.transcribe_here(ctx).await
            }
            "clone" | "edit" | "transcribe" if self.sounds() == 1 => {
                ctx.host.stop_playing().await;
                let mut a = Map::new();
                let name = if c == "clone" {
                    "clone_voice"
                } else {
                    if c == "transcribe" {
                        a.insert("then".into(), "transcribe".into());
                    }
                    "audio_workbench"
                };
                Ok(self.hand_over(name, a))
            }
            "open" if self.items.len() == 1 && self.items[0].kind == Kind::Folder => {
                let dir = self.items[0].path.clone();
                self.browser.navigate(ctx.host.as_ref(), &dir).await;
                self.at = At::Pick;
                Ok(Next::Show)
            }
            "change" => {
                ctx.host.stop_playing().await;
                self.at = At::Pick;
                Ok(Next::Show)
            }
            _ => Err(tr!(lang, open_files::NOT_HERE)),
        }
    }
}

#[async_trait]
impl Workflow for OpenFiles {
    fn step(&self) -> Step {
        let lang = self.lang;
        match self.at {
            At::Pick => {
                let (title, say) = match self.browser.pick() {
                    Pick::Folders => (
                        tr!(lang, open_files::PICK_FOLDERS_TITLE),
                        tr!(lang, open_files::PICK_FOLDERS_SAY),
                    ),
                    _ => (
                        tr!(lang, open_files::PICK_TITLE),
                        if self.browser.multiple() {
                            tr!(lang, open_files::PICK_SAY)
                        } else {
                            tr!(lang, open_files::PICK_ONE_SAY)
                        },
                    ),
                };
                let mut s = Step::new(
                    "of-pick",
                    title,
                    say,
                    Expect::Choice {
                        options: vec![
                            Opt::new("close", tr!(lang, open_files::CLOSE))
                                .icon("close")
                                .said(lang, w::CLOSE),
                        ],
                    },
                );
                // "Retour" is the browser's back, not a step back.
                s.can_back = false;
                s.can_cancel = false;
                // Confirming reads what the previews need.
                s.acts = true;
                s.body.push(self.browser.node());
                s
            }
            At::Picked => self.picked_step(),
            At::To => {
                let mut s = Step::new(
                    "of-to",
                    tr!(lang, open_files::TO_TITLE),
                    tr!(lang, open_files::TO_SAY),
                    Expect::Text {
                        label: tr!(lang, open_files::TO_LABEL),
                        value: self.to.clone(),
                    },
                );
                s.focus = 1;
                s.dictation = true;
                s.name_field = true;
                s
            }
        }
    }

    async fn answer(&mut self, ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        match (self.at, input) {
            (_, Input::Choice(c)) if c == "close" => {
                ctx.host.stop_playing().await;
                Ok(Next::Done(json!({"closed": true})))
            }
            (At::Pick, Input::Action(a)) if a == "confirmed" => {
                let items = std::mem::take(&mut self.pending);
                self.take(ctx, items).await
            }
            (At::Pick, Input::Form(f)) => {
                // One file picked (single mode).
                let path = f
                    .get("path")
                    .and_then(Value::as_str)
                    .map(PathBuf::from)
                    .ok_or("no file")?;
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let meta = std::fs::metadata(&path).ok();
                let e = Entry {
                    name,
                    path,
                    dir: meta.as_ref().is_some_and(|m| m.is_dir()),
                    size: meta.as_ref().filter(|m| m.is_file()).map(|m| m.len()),
                    modified: None,
                    link: false,
                };
                self.take(ctx, vec![e]).await
            }
            (At::Picked, Input::Choice(c)) => {
                log::info!("open_files: action {c} on {} items", self.items.len());
                self.notice = None;
                self.choice(ctx, &c).await
            }
            (At::Picked, Input::Action(a)) if a.starts_with("listen-") => {
                let n: usize = a["listen-".len()..].parse().map_err(|_| "bad item")?;
                log::info!(
                    "open_files: action listen (item {n}) on {} items",
                    self.items.len()
                );
                self.listen(ctx, n).await
            }
            (At::Picked, Input::Action(a)) if a.starts_with("send:") => {
                let v: Value =
                    serde_json::from_str(&a["send:".len()..]).map_err(|e| e.to_string())?;
                ctx.host.stop_playing().await;
                let mut out =
                    self.send(v["to"].as_str().unwrap_or_default(), v["site"].as_str())?;
                if let Some(f) = v["form"].as_str() {
                    self.with_form(&mut out, f);
                }
                Ok(out)
            }
            (At::To, Input::Text(t)) => {
                let t = cs_lang::trim_heard(&t).to_string();
                if t.is_empty() {
                    return Err(tr!(lang, open_files::TO_SAY));
                }
                // "Alice sur WhatsApp": the site said with the name.
                let lex = cs_lang::lexicon(lang);
                if let Some(c) = lex.pattern(cs_lang::pat::open_files::RECIPIENT, &t)
                    && let (Some(to), Some(site)) = (c.get("name"), c.get("site"))
                    && let Some(host) = super::generated_audio::site_host(lang, site)
                {
                    return self.send(to.trim(), Some(&host));
                }
                self.send(&t, None)
            }
            _ => Err(tr!(lang, open_files::NOT_HERE)),
        }
    }

    async fn progress(&mut self, _ctx: &Ctx<'_>) -> Next {
        Next::Show
    }

    fn back(&mut self) -> bool {
        if self.at == At::To {
            self.at = At::Picked;
            return true;
        }
        false
    }

    async fn cleanup(&mut self, ctx: &Ctx<'_>) {
        if let Some(q) = self.queue.take() {
            q.cancel();
        }
        ctx.host.stop_playing().await;
    }

    fn browser(&mut self) -> Option<&mut FileBrowser> {
        (self.at == At::Pick).then_some(&mut self.browser)
    }

    fn confirmed(&mut self, items: Vec<Entry>) -> Input {
        self.pending = items;
        Input::Action("confirmed".into())
    }

    fn spoken_answer(&self, step: &Step, said: &str, lang: Lang) -> Option<voice::Spoken> {
        if self.at == At::Picked
            && let Some(i) = self.spoken_picked(said)
        {
            return Some(voice::Spoken::Input(i));
        }
        voice::match_spoken(step, said, lang)
    }

    fn model_answer(&self, answer: &Value) -> Option<ModelAnswer> {
        // What the user said, relayed: the same rules as speech.
        if self.at != At::Picked {
            return None;
        }
        self.spoken_picked(answer.as_str()?).map(ModelAnswer::Input)
    }

    fn place_args(&self) -> Map<String, Value> {
        // The chosen items again (the selection is the stage's).
        let mut m = Map::new();
        if self.at != At::Pick {
            m.insert("view".into(), "selection".into());
        }
        m
    }

    fn slots(&self) -> Value {
        // Never a name or a path: counts and kinds.
        json!({
            "step": match self.at { At::Pick => "pick", At::Picked => "picked", At::To => "recipient" },
            "chosen": Selection::new(self.items.clone()).model_view(),
            "in_picker": self.browser.selection().len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phrases_that_open_the_picker() {
        let fr = Lang::French;
        for p in [
            "je veux ouvrir un fichier",
            "ouvre un fichier",
            "choisis un fichier",
            "sélectionne des fichiers",
            "affiche-moi un explorateur de fichiers",
            "montre mes fichiers",
            "ouvre un fichier audio dans Téléchargements",
        ] {
            assert!(is_open_phrase(fr, p), "{p}");
        }
        for p in [
            "envoie ce fichier à John",
            "clone la voix de ce fichier",
            "ne montre pas mes fichiers",
            "ouvre un dossier",
            "ouvre mes fichiers dans le Finder",
            "quelle heure est-il",
        ] {
            assert!(!is_open_phrase(fr, p), "{p}");
        }
        for p in [
            "open a file",
            "choose files",
            "show my files",
            "I want to open a file",
        ] {
            assert!(is_open_phrase(Lang::English, p), "{p}");
        }
        assert!(!is_open_phrase(Lang::English, "send this file to John"));
        assert!(is_folder_phrase(fr, "ouvre un dossier"));
        assert!(is_folder_phrase(fr, "explorateur de dossiers"));
        assert!(!is_folder_phrase(fr, "ouvre un fichier"));
        assert!(is_folder_phrase(Lang::English, "open a folder"));
        assert_eq!(
            place_named(fr, "ouvre un fichier dans Téléchargements"),
            Some("downloads")
        );
        assert_eq!(place_named(fr, "ouvre un fichier"), None);
    }

    fn sel(kinds: &[Kind]) -> Selection {
        Selection::new(
            kinds
                .iter()
                .enumerate()
                .map(|(i, k)| Item {
                    path: PathBuf::from(format!("/t/{i}")),
                    name: format!("item {i}"),
                    kind: *k,
                    size: Some(10),
                    duration: None,
                })
                .collect(),
        )
    }

    #[test]
    fn requests_about_the_selection() {
        let fr = Lang::French;
        let s = sel(&[Kind::Audio]);
        match selection_request(
            fr,
            "envoie ce fichier comme message vocal sur WhatsApp à John",
            &s,
        ) {
            Some(SelectionRequest::Start(n, a)) => {
                assert_eq!(n, "send_voice_message");
                assert_eq!(a["to"], "John");
                assert_eq!(a["selection"], true);
                assert!(a.get("site").is_some(), "{a:?}");
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            selection_request(fr, "clone cette voix", &s),
            Some(SelectionRequest::Start("clone_voice", _))
        ));
        assert!(matches!(
            selection_request(fr, "transcris ce fichier", &s),
            Some(SelectionRequest::Start("audio_workbench", a)) if a["then"] == "transcribe"
        ));
        assert_eq!(
            selection_request(fr, "oublie la sélection", &s),
            Some(SelectionRequest::Forget)
        );
        assert_eq!(selection_request(fr, "quelle heure est-il", &s), None);
        // Any file can be sent: an image goes as a document.
        assert!(matches!(
            selection_request(fr, "envoie ce fichier à John", &sel(&[Kind::Image])),
            Some(SelectionRequest::Start("send_voice_message", _))
        ));
        // A folder is not sent.
        assert_eq!(
            selection_request(fr, "envoie ce fichier à John", &sel(&[Kind::Folder])),
            None
        );
        // The form said with it is carried, never asked again.
        assert!(matches!(
            selection_request(fr, "envoie ce fichier comme document à John", &s),
            Some(SelectionRequest::Start("send_voice_message", a)) if a["form"] == "document"
        ));
        assert!(matches!(
            selection_request(Lang::English, "send this file to John on WhatsApp", &s),
            Some(SelectionRequest::Start("send_voice_message", _))
        ));
    }

    fn wf(kinds: &[Kind]) -> OpenFiles {
        let s = sel(kinds);
        OpenFiles {
            lang: Lang::French,
            browser: FileBrowser::default(),
            at: At::Picked,
            previews: vec![Preview::None; s.items.len()],
            items: s.items,
            pending: Vec::new(),
            to: String::new(),
            notice: None,
            queue: None,
            transcript: None,
            send_form: None,
            transcribed_now: false,
        }
    }

    fn ids(o: &OpenFiles) -> Vec<String> {
        o.actions()
            .into_iter()
            .map(|o| {
                if o.disabled.is_some() {
                    format!("{}(off)", o.id)
                } else {
                    o.id
                }
            })
            .collect()
    }

    #[test]
    fn actions_by_kinds() {
        use Kind::*;
        let cases: &[(&[Kind], &[&str])] = &[
            (
                &[Audio],
                &[
                    "listen",
                    "send",
                    "send_document",
                    "clone",
                    "edit",
                    "transcribe",
                    "change",
                    "close",
                ],
            ),
            (
                &[Video],
                &[
                    "listen",
                    "send",
                    "send_document",
                    "clone",
                    "edit",
                    "transcribe",
                    "change",
                    "close",
                ],
            ),
            (
                &[Audio, Audio],
                &[
                    "listen",
                    "listen_all",
                    "send",
                    "send_document",
                    "change",
                    "close",
                ],
            ),
            (
                &[Audio, Audio, Audio, Audio],
                &[
                    "listen",
                    "listen_all",
                    "send(off)",
                    "send_document(off)",
                    "change",
                    "close",
                ],
            ),
            (&[Folder], &["open", "change", "close"]),
            (&[Image], &["send_document", "change", "close"]),
            (
                &[Text, Audio],
                &["listen", "send_document", "change", "close"],
            ),
            (&[Other], &["send_document", "change", "close"]),
        ];
        for (kinds, want) in cases {
            assert_eq!(ids(&wf(kinds)), *want, "{kinds:?}");
        }
    }

    #[test]
    fn the_question_counts_what_was_chosen() {
        let one = wf(&[Kind::Audio]).picked_step();
        assert!(one.say.contains("ce fichier"), "{}", one.say);
        let two = wf(&[Kind::Audio, Kind::Image]).picked_step();
        assert!(two.say.contains('2'), "{}", two.say);
        let dir = wf(&[Kind::Folder]).picked_step();
        assert!(dir.say.contains("dossier"), "{}", dir.say);
    }

    #[test]
    fn a_text_head_is_bounded_and_binary_is_not_text() {
        let d = tempfile::tempdir().unwrap();
        let t = d.path().join("a.txt");
        let lines: Vec<String> = (0..40).map(|i| format!("line {i}")).collect();
        std::fs::write(&t, lines.join("\n")).unwrap();
        let head = text_head(&t).unwrap();
        assert_eq!(head.lines().count(), TEXT_LINES);
        let b = d.path().join("b.txt");
        std::fs::write(&b, [0u8, 1, 2, 3]).unwrap();
        assert_eq!(text_head(&b), None);
    }
}
