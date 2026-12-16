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

//! `audio_workbench`: "affiche-moi un explorateur de fichiers", then a file
//! picked opens in the audio editor. The file browser is the host-only one of
//! `clone_voice` (opaque ids, names matched in code, never given to the
//! model); the editor works on a copy in the app's data directory
//! (cs-engine `edit`): the file itself is only read.
//!
//! | step | expects | then |
//! |---|---|---|
//! | `wb-files` | the file browser (audio and video files selectable, others greyed); choice: `close` | `wb-editor` once a file is picked (decoded: its first 15 minutes at most) |
//! | `wb-editor` | choice: `transcribe`, `clone`, `export`, `other`, `close`; a player, a range and buttons (`act-keep`, `act-remove`, `act-normalise`, `act-denoise` when a cleaner is installed, `act-undo` and `act-restore` once edited); said, read in code: the edits of `edit_words` ("enlève les 2 dernières secondes", "garde de 3 à 9 secondes", "coupe la fin"), "écoute", "arrête", "transcris (en anglais)", "normalise", "réduis le bruit", "annule" (the last edit), "clone cette voix", "isole les voix", "enregistre sous", "ferme" | `wb-files` (`other`, Back), done (`close`), or `clone_voice` takes over (`clone`: under 3 s refused with the figures; over 20 s, a single span of the file goes to its range step, anything else is asked to be shortened) |
//!
//! What is shown is not read aloud: an edit says a few words ("C'est fait :
//! 9,4 secondes."), a transcript is shown, not said.

use async_trait::async_trait;
use cs_engine::edit::{EditOp, FileSession};
use cs_lang::mt;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::browser::FileBrowser;
use super::edit_words::{self, EditWords};
use super::{Ctx, Expect, Input, ModelAnswer, Next, Opt, Step, Workflow, WorkflowDef};
use crate::editing::{EditClip, EditHost};
use crate::reference::{MAX_RANGE_SECS, MIN_SPEECH_SECS};
use crate::stage::protocol::Node;
use cs_lang::lex::audio_workbench as w;
use cs_lang::{Lang, tr};

fn text(id: &str, s: impl Into<String>) -> Node {
    Node::trusted(id, "text").prop("text", s.into())
}

/// The utterance (name and polite words already off) asks for the
/// workbench: a whole phrase of `audio_workbench.open`, or a short request
/// with a verb that shows or opens and a file browser, "mes fichiers" or
/// the audio editor ("peux-tu m'afficher un explorateur de fichiers"). The
/// system's own file manager ("dans le Finder") is `browse_directory`'s,
/// not this.
pub fn is_open_phrase(lang: Lang, core: &str) -> bool {
    let lex = cs_lang::lexicon(lang);
    let u = super::voice::normalise(core);
    if lex.is(w::OPEN, &u) {
        return true;
    }
    let n = u.split(' ').filter(|x| !x.is_empty()).count();
    if n == 0 || n > 10 || lex.any_word(w::OPEN_NOT, &u) {
        return false;
    }
    let browser =
        (lex.has(w::BROWSER_WORD, &u) && lex.has(w::FILES_WORD, &u)) || lex.has(w::BROWSER, &u);
    browser && lex.any_word(w::OPEN_VERBS, &u)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phrases_that_open_it() {
        for p in [
            "affiche-moi un explorateur de fichiers",
            "Ouvre un explorateur de fichiers.",
            "montre mes fichiers",
            "peux-tu m'afficher un explorateur de fichiers",
            "montre-moi mes fichiers audio",
            "show me a file browser",
            "open the audio editor",
        ] {
            assert!(is_open_phrase(Lang::French, p), "{p}");
        }
        for p in [
            "ouvre mes fichiers dans le Finder",
            "ne montre pas mes fichiers",
            "ferme l'explorateur de fichiers",
            "où sont mes fichiers",
            "explorateur de fichiers",
            "affiche les voix",
        ] {
            assert!(!is_open_phrase(Lang::French, p), "{p}");
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Files,
    Editor,
}

struct Workbench {
    host: Arc<dyn EditHost>,
    lang: Lang,
    language: String,
    at: At,
    browser: FileBrowser,
    session: Option<FileSession>,
    /// The transcript of the version shown, its model and language.
    transcript: Option<(String, String, String)>,
    /// The file name the version shown was saved as.
    exported: Option<String>,
    denoiser: bool,
    /// Bumped by every edit: the range's id carries it.
    edits: u64,
    /// The few words said after an edit, in place of the prompt.
    said_now: Option<String>,
}

pub struct Def;

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "audio_workbench"
    }
    fn navigable(&self) -> bool {
        true
    }
    fn description(&self) -> String {
        mt!(workflows::audio_workbench::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::audio_workbench::ARGS)
    }
    fn params(&self) -> &'static [super::params::Param] {
        use super::params::{Param, Source as S, Ty};
        const P: &[Param] =
            &[Param::new("files", Ty::Files, "wb-files").from(&[S::Context, S::Request])];
        P
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let host = ctx
            .host
            .editing()
            .ok_or_else(|| tr!(ctx.lang, audio_workbench::UNAVAILABLE))?;
        let mut wb = Workbench {
            denoiser: host.can_denoise().await,
            host,
            lang: ctx.lang,
            language: ctx.host.default_language().await,
            at: At::Files,
            browser: FileBrowser::default(),
            session: None,
            transcript: None,
            exported: None,
            edits: 0,
            said_now: None,
        };
        // The file in context (the parameters: the picker's selection, the
        // file chosen last, when referred to): opened at once.
        let file = args
            .get("files")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .map(std::path::PathBuf::from);
        if args.get("selection") == Some(&Value::Bool(true)) && file.is_none() {
            return Err(mt!(workflows::audio_workbench::NO_SELECTION));
        }
        if let Some(path) = file {
            ctx.host.remember_file(&path).await;
            if let Err(why) = wb.open(path).await {
                log::info!("workbench: the chosen file could not be opened: {why}");
                return Err(why);
            }
            // The file is open whatever the transcription does: a failure
            // is said on the editor, never a failed start.
            if args.get("then").and_then(Value::as_str) == Some("transcribe")
                && let Err(why) = wb.transcribe(None).await
            {
                log::info!("workbench: the transcription asked at the start failed: {why}");
                wb.said_now = Some(why);
            }
        }
        Ok(Box::new(wb))
    }
}

/// A transcription language's name mid-sentence ("français", "French").
fn language_label(code: &str, lang: Lang) -> String {
    super::language_name_mid(lang, code).unwrap_or_else(|| code.to_string())
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> cs_engine::Result<T> + Send + 'static,
) -> cs_engine::Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| cs_engine::EngineError::Internal(e.to_string()))?
}

impl Workbench {
    fn root(&self) -> PathBuf {
        self.host.root()
    }

    fn engine_error(&self, e: &cs_engine::EngineError) -> String {
        match e {
            cs_engine::EngineError::Edit(e) => edit_words::edit_error(e, self.lang),
            e => e.to_string(),
        }
    }

    fn close_session(&mut self) {
        if let Some(s) = self.session.take() {
            FileSession::close(&self.root(), &s.id);
        }
        self.transcript = None;
        self.exported = None;
        self.said_now = None;
    }

    fn files_step(&self) -> Step {
        let lang = self.lang;
        let mut s = Step::new(
            "wb-files",
            tr!(lang, audio_workbench::FILES_TITLE),
            tr!(lang, audio_workbench::FILES_SAY),
            Expect::Choice {
                options: vec![
                    Opt::new("close", tr!(lang, audio_workbench::CLOSE))
                        .icon("close")
                        .said(lang, w::CLOSE_FILES),
                ],
            },
        );
        s.can_cancel = false;
        // Opening a file decodes it: the working scene meanwhile.
        s.acts = true;
        s.body.push(self.browser.node());
        s
    }

    fn editor_step(&self, sess: &FileSession) -> Step {
        let lang = self.lang;
        let cur = sess.current();
        let secs = cur.secs();
        let options = vec![
            Opt::new("transcribe", tr!(lang, audio_workbench::TRANSCRIBE)).icon("pencil"),
            Opt::new("clone", tr!(lang, audio_workbench::CLONE))
                .icon("voice")
                .said(lang, w::CLONE),
            Opt::new("export", tr!(lang, audio_workbench::EXPORT)).icon("download"),
            Opt::new("other", tr!(lang, audio_workbench::OTHER_FILE))
                .icon("file")
                .said(lang, w::OTHER_FILE),
            Opt::new("close", tr!(lang, audio_workbench::CLOSE))
                .icon("close")
                .said(lang, w::CLOSE_EDITOR),
        ];
        let say = self
            .said_now
            .clone()
            .unwrap_or_else(|| tr!(lang, audio_workbench::EDITOR_SAY));
        let mut s = Step::new(
            "wb-editor",
            tr!(lang, audio_workbench::EDITOR_TITLE),
            say,
            Expect::Choice { options },
        );
        // Cancel leaves, like Fermer; undoing has its own words
        // (`edit_words` `undo`).
        let f = &sess.file;
        let mut what = format!(
            "{} · {} · {}",
            f.file_name,
            edit_words::secs_text(f.duration_secs, lang),
            f.codec
        );
        if f.has_video {
            what.push_str(&tr!(lang, audio_workbench::VIDEO_SOUND_ONLY));
        }
        s.body.push(text("wb-file", what));
        if f.opened_secs + 0.5 < f.duration_secs {
            s.body.push(
                Node::trusted("wb-opened", "notice")
                    .prop("tone", "info")
                    .prop(
                        "text",
                        tr!(
                            lang,
                            audio_workbench::OPENED_PART,
                            minutes = format!("{:.0}", f.opened_secs / 60.0)
                        ),
                    ),
            );
        }
        let len = edit_words::secs_text(secs, lang);
        let mut facts = tr!(
            lang,
            audio_workbench::FACTS,
            length = len,
            db = format!("{:.0}", cur.level_db)
        );
        if sess.edited() {
            let orig = edit_words::secs_text(sess.base.secs(), lang);
            facts.push_str(&tr!(lang, audio_workbench::EDITED, length = orig));
        }
        s.body.push(
            text("wb-len", facts)
                .prop("tone", "muted")
                .prop("size", "sm"),
        );
        if secs < MIN_SPEECH_SECS {
            s.body.push(
                text("wb-short", edit_words::too_short_mark(secs, lang))
                    .prop("tone", "muted")
                    .prop("size", "sm"),
            );
        }
        s.body.push(
            Node::trusted("wb-play", "player")
                .prop(
                    "clip",
                    EditClip {
                        session: sess.id.clone(),
                        version: sess.version(),
                    }
                    .name(),
                )
                .prop("label", tr!(lang, audio_workbench::LISTEN))
                .prop("durationSecs", secs)
                .prop("state", "idle"),
        );
        s.body.push(
            Node::trusted(format!("wb-range-{}", self.edits), "range")
                .prop("durationSecs", secs)
                .prop("start", 0.0)
                .prop("end", secs)
                .prop("label", tr!(lang, audio_workbench::SELECTION)),
        );
        let button = |id: &str, label: String, icon: &str| {
            Node::trusted(id, "button")
                .prop("label", label)
                .prop("tone", "secondary")
                .prop("icon", icon)
        };
        let mut row = Node::trusted("wb-edit", "stack")
            .prop("direction", "row")
            .prop("gap", "sm")
            .child(button(
                "act-keep",
                tr!(lang, audio_workbench::KEEP),
                "check",
            ))
            .child(button(
                "act-remove",
                tr!(lang, audio_workbench::REMOVE),
                "scissors",
            ))
            .child(button(
                "act-normalise",
                tr!(lang, audio_workbench::NORMALISE),
                "wave",
            ));
        if self.denoiser {
            row = row.child(button(
                "act-denoise",
                tr!(lang, audio_workbench::DENOISE),
                "sparkle",
            ));
        }
        if sess.edited() {
            row = row
                .child(button(
                    "act-undo",
                    tr!(lang, audio_workbench::UNDO),
                    "close",
                ))
                .child(button(
                    "act-restore",
                    tr!(lang, audio_workbench::RESTORE),
                    "wave",
                ));
        }
        s.body.push(row);
        if let Some((txt, model, code)) = &self.transcript {
            s.body.push(text("wb-transcript", txt.clone()));
            s.body.push(
                text(
                    "wb-transcript-by",
                    tr!(
                        lang,
                        audio_workbench::TRANSCRIBED_BY,
                        model = model,
                        language = language_label(code, lang)
                    ),
                )
                .prop("tone", "muted")
                .prop("size", "sm"),
            );
        }
        if let Some(name) = &self.exported {
            s.body.push(
                text(
                    "wb-saved",
                    tr!(lang, audio_workbench::SAVED_AS, name = name),
                )
                .prop("tone", "muted")
                .prop("size", "sm"),
            );
        }
        s
    }

    /// Opens `path` in the editor.
    async fn open(&mut self, path: PathBuf) -> Result<Next, String> {
        let root = self.root();
        let p = path.clone();
        let sess = blocking(move || FileSession::open(&root, &p))
            .await
            .map_err(|e| self.engine_error(&e))?;
        log::info!(
            "workbench: a file opened ({:.1} s of audio)",
            sess.current().secs()
        );
        self.close_session();
        self.session = Some(sess);
        self.edits += 1;
        self.at = At::Editor;
        Ok(Next::Show)
    }

    /// Runs `f` on the session on a blocking thread; the session comes back
    /// whatever happens.
    async fn with_session<T: Send + 'static>(
        &mut self,
        f: impl FnOnce(&mut FileSession, &Path) -> cs_engine::Result<T> + Send + 'static,
    ) -> Result<T, String> {
        let mut sess = self.session.take().ok_or("no file is open")?;
        let root = self.root();
        let (sess, r) = tokio::task::spawn_blocking(move || {
            let r = f(&mut sess, &root);
            (sess, r)
        })
        .await
        .map_err(|e| e.to_string())?;
        self.session = Some(sess);
        r.map_err(|e| self.engine_error(&e))
    }

    fn after_edit(&mut self) {
        let lang = self.lang;
        let secs = self.session.as_ref().map_or(0.0, |s| s.current().secs());
        self.transcript = None;
        self.exported = None;
        self.edits += 1;
        let len = edit_words::secs_words(secs, lang);
        self.said_now = Some(tr!(lang, audio_workbench::DONE, length = len));
    }

    async fn edit(&mut self, op: EditOp) -> Result<Next, String> {
        let secs = self
            .session
            .as_ref()
            .ok_or("no file is open")?
            .current()
            .secs();
        cs_engine::edit::check(op, secs).map_err(|e| edit_words::edit_error(&e, self.lang))?;
        self.with_session(move |s, root| s.apply(root, op).map(|_| ()))
            .await?;
        self.after_edit();
        Ok(Next::Show)
    }

    fn selection(&self, ctx: &Ctx<'_>) -> Option<(f64, f64)> {
        ctx.stage.range_value(&format!("wb-range-{}", self.edits))
    }

    fn secs(&self) -> f64 {
        self.session.as_ref().map_or(0.0, |s| s.current().secs())
    }

    async fn transcribe(&mut self, language: Option<&str>) -> Result<Next, String> {
        let code = language.unwrap_or(&self.language).to_string();
        let (x, rate) = self.with_session(|s, root| s.samples(root)).await?;
        let heard = self
            .host
            .transcribe(x, rate, &code)
            .await
            .map_err(|e| e.shown(self.lang))?;
        self.transcript = Some((heard.text, heard.model, code));
        self.said_now = Some(tr!(self.lang, audio_workbench::HERE_TRANSCRIPT));
        Ok(Next::Show)
    }

    async fn export(&mut self) -> Result<Next, String> {
        let lang = self.lang;
        let sess = self.session.as_ref().ok_or("no file is open")?;
        let stem = Path::new(&sess.file.file_name)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "audio".into());
        let suggested = tr!(lang, audio_workbench::EDITED_NAME, stem = stem);
        let Some(dest) = self
            .host
            .save_path(&suggested)
            .await
            .map_err(|e| e.shown(lang))?
        else {
            return Ok(Next::Show);
        };
        let d = dest.clone();
        self.with_session(move |s, root| s.export(root, &d)).await?;
        log::info!("workbench: the edited audio was saved");
        self.exported = dest.file_name().map(|n| n.to_string_lossy().into_owned());
        self.said_now = Some(tr!(lang, audio_workbench::SAVED));
        Ok(Next::Show)
    }

    /// "Clone cette voix": the length rule of cloning, then the hand-over.
    fn clone_voice(&mut self) -> Result<Next, String> {
        let lang = self.lang;
        let sess = self.session.as_ref().ok_or("no file is open")?;
        let cur = sess.current();
        let secs = cur.secs();
        if secs < MIN_SPEECH_SECS {
            return Err(edit_words::too_short_to_clone(secs, lang));
        }
        let say = tr!(lang, audio_workbench::PREPARING_CLONE);
        if secs <= MAX_RANGE_SECS + 1e-6 {
            // The edited clip itself is cloned: the session stays until the
            // app has taken it as the reference.
            let id = sess.id.clone();
            self.session = None;
            return Ok(Next::Done(json!({
                "handover": "clone_voice",
                "say": say,
                "private": {"edited": id, "language": self.language},
            })));
        }
        match cur.contiguous().filter(|_| !sess.stack.processed()) {
            Some((a, b)) => {
                let path = sess.file.path.to_string_lossy().into_owned();
                self.close_session();
                Ok(Next::Done(json!({
                    "handover": "clone_voice",
                    "say": say,
                    "private": {"file": path, "start": a, "end": b, "language": self.language},
                })))
            }
            None => Err(tr!(
                lang,
                audio_workbench::TOO_LONG_TO_CLONE,
                length = edit_words::secs_text(secs, lang),
                max = format!("{MAX_RANGE_SECS:.0}")
            )),
        }
    }

    /// "Envoie-le à Alice (par WhatsApp)": the file open here (its edited
    /// version when edited) becomes the file last chosen, and
    /// `send_voice_message` takes over with it (the user confirms there).
    async fn send(&mut self, ctx: &Ctx<'_>, to: &str, site: Option<&str>) -> Result<Next, String> {
        let sess = self.session.as_ref().ok_or("no file is open")?;
        let path = if sess.edited() {
            // Its edited version: the session stays until the app has read
            // it (working copies are swept at launch).
            let p = cs_engine::edit::version_file(&self.root(), &sess.id, sess.version())
                .ok_or("no version")?;
            self.session = None;
            p
        } else {
            let p = sess.file.path.clone();
            self.close_session();
            p
        };
        ctx.host.remember_file(&path).await;
        Ok(Next::Done(json!({
            "send": {"to": to, "site": site},
        })))
    }

    async fn action(&mut self, ctx: &Ctx<'_>, a: &str) -> Result<Next, String> {
        let lang = self.lang;
        if let Some(j) = a.strip_prefix("send:") {
            let v: Value = serde_json::from_str(j).map_err(|e| e.to_string())?;
            let to = v["to"].as_str().unwrap_or_default().to_string();
            return self.send(ctx, &to, v["site"].as_str()).await;
        }
        if !matches!(a, "listen" | "stop" | "isolate") && !a.starts_with("transcribe:") {
            // The audio is about to change: what plays of it stops.
            ctx.stage.stop_player("wb-play").await;
        }
        let no_selection = || tr!(lang, audio_workbench::NO_SELECTION);
        let how_much = || tr!(lang, audio_workbench::HOW_MUCH);
        match a {
            "listen" => {
                ctx.stage
                    .play_player("wb-play")
                    .await
                    .map_err(|e| e.shown(lang))?;
                Ok(Next::Show)
            }
            "stop" => {
                ctx.stage.stop_player("wb-play").await;
                Ok(Next::Show)
            }
            "keep" | "remove" => {
                let (start, end) = self.selection(ctx).ok_or_else(no_selection)?;
                self.edit(if a == "keep" {
                    EditOp::Keep { start, end }
                } else {
                    EditOp::Remove { start, end }
                })
                .await
            }
            "cut-end" => {
                let len = self.secs();
                match self.selection(ctx) {
                    Some((_, end)) if end < len - 0.05 => {
                        self.edit(EditOp::TrimEnd { secs: len - end }).await
                    }
                    _ => Err(how_much()),
                }
            }
            "cut-start" => match self.selection(ctx) {
                Some((start, _)) if start > 0.05 => {
                    self.edit(EditOp::TrimStart { secs: start }).await
                }
                _ => Err(how_much()),
            },
            "normalise" => self.edit(EditOp::Normalise).await,
            "denoise" => {
                if !self.denoiser {
                    return Err(tr!(lang, audio_workbench::NO_CLEANER));
                }
                let (x, rate) = self.with_session(|s, root| s.samples(root)).await?;
                let y = self
                    .host
                    .denoise(x, rate)
                    .await
                    .map_err(|e| e.shown(lang))?;
                self.with_session(move |s, root| {
                    s.push_processed(root, EditOp::Denoise, &y).map(|_| ())
                })
                .await?;
                self.after_edit();
                Ok(Next::Show)
            }
            "undo" => {
                self.with_session(|s, root| s.undo(root).map(|_| ()))
                    .await?;
                self.after_edit();
                let len = edit_words::secs_words(self.secs(), lang);
                self.said_now = Some(tr!(lang, audio_workbench::UNDONE, length = len));
                Ok(Next::Show)
            }
            "restore" => {
                self.with_session(|s, root| s.restore(root).map(|_| ()))
                    .await?;
                self.after_edit();
                let len = edit_words::secs_words(self.secs(), lang);
                self.said_now = Some(tr!(lang, audio_workbench::RESTORED, length = len));
                Ok(Next::Show)
            }
            "isolate" => Err(tr!(lang, audio_workbench::NO_ISOLATION)),
            other => {
                if let Some(code) = other.strip_prefix("transcribe:") {
                    let code = (!code.is_empty()).then(|| code.to_string());
                    return self.transcribe(code.as_deref()).await;
                }
                if let Some(op) = other
                    .strip_prefix("op-")
                    .and_then(|j| serde_json::from_str::<EditOp>(j).ok())
                {
                    return self.edit(op).await;
                }
                Err("unknown action".into())
            }
        }
    }

    /// An utterance on the editor, read in code.
    fn spoken_editor(&self, said: &str) -> Option<Input> {
        let lang = self.lang;
        if let Some(e) = edit_words::parse(lang, said) {
            return Some(Input::Action(match e.what {
                EditWords::Op(op) => format!("op-{}", serde_json::to_string(&op).ok()?),
                EditWords::CutEnd => "cut-end".into(),
                EditWords::CutStart => "cut-start".into(),
                EditWords::CutFrom(t) => format!(
                    "op-{}",
                    serde_json::to_string(&EditOp::Keep { start: 0.0, end: t }).ok()?
                ),
                EditWords::Undo => "undo".into(),
                EditWords::Restore => "restore".into(),
                EditWords::Focus => return None,
            }));
        }
        if let Some((to, site)) = super::generated_audio::send_words(lang, said) {
            return Some(Input::Action(format!(
                "send:{}",
                json!({"to": to, "site": site})
            )));
        }
        let lex = cs_lang::lexicon(lang);
        let u = super::voice::normalise(said);
        let words = u.split(' ').filter(|x| !x.is_empty()).count();
        if lex.is(w::LISTEN, &u) {
            return Some(Input::Action("listen".into()));
        }
        if lex.is(w::STOP, &u) {
            return Some(Input::Action("stop".into()));
        }
        if lex.is(w::NORMALISE, &u) {
            return Some(Input::Action("normalise".into()));
        }
        if lex.is(w::DENOISE, &u) {
            return Some(Input::Action("denoise".into()));
        }
        if lex.is(w::SAVE, &u) {
            return Some(Input::Choice("export".into()));
        }
        if words <= 7 && lex.any_word(w::TRANSCRIBE, &u) {
            let code = edit_words::language_named(said).unwrap_or("");
            return Some(Input::Action(format!("transcribe:{code}")));
        }
        if words <= 7 && lex.any_word(w::ISOLATE, &u) && lex.any_word(w::VOICES, &u) {
            return Some(Input::Action("isolate".into()));
        }
        None
    }
}

#[async_trait]
impl Workflow for Workbench {
    fn step(&self) -> Step {
        match (&self.at, &self.session) {
            (At::Editor, Some(s)) => self.editor_step(s),
            _ => self.files_step(),
        }
    }

    async fn answer(&mut self, ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        match (self.at, input) {
            (At::Files, Input::Form(f)) => {
                let path = f
                    .get("path")
                    .and_then(Value::as_str)
                    .map(PathBuf::from)
                    .ok_or("no file")?;
                if let Some(dir) = path.parent() {
                    ctx.host.remember_dir(dir).await;
                }
                ctx.host.remember_file(&path).await;
                self.open(path).await
            }
            (_, Input::Choice(c)) if c == "close" => {
                ctx.host.stop_playing().await;
                self.close_session();
                Ok(Next::Done(json!({
                    "closed": true,
                    "say": tr!(lang, audio_workbench::CLOSED),
                })))
            }
            (At::Editor, Input::Choice(c)) => match c.as_str() {
                "transcribe" => self.transcribe(None).await,
                "export" => self.export().await,
                "other" => {
                    ctx.host.stop_playing().await;
                    self.close_session();
                    self.at = At::Files;
                    Ok(Next::Show)
                }
                "clone" => {
                    let r = self.clone_voice();
                    if r.is_ok() {
                        ctx.host.stop_playing().await;
                    }
                    r
                }
                _ => Err(tr!(lang, audio_workbench::CHOOSE_ACTION)),
            },
            (At::Editor, Input::Action(a)) => self.action(ctx, &a).await,
            _ => Err(tr!(lang, audio_workbench::NOT_HERE)),
        }
    }

    async fn progress(&mut self, _ctx: &Ctx<'_>) -> Next {
        Next::Show
    }

    fn back(&mut self) -> bool {
        if self.at == At::Editor {
            self.close_session();
            self.at = At::Files;
            return true;
        }
        false
    }

    async fn cleanup(&mut self, ctx: &Ctx<'_>) {
        ctx.host.stop_playing().await;
        self.close_session();
    }

    fn browser(&mut self) -> Option<&mut FileBrowser> {
        (self.at == At::Files).then_some(&mut self.browser)
    }

    fn spoken_answer(&self, step: &Step, said: &str, lang: Lang) -> Option<super::voice::Spoken> {
        if self.at == At::Editor
            && let Some(i) = self.spoken_editor(said)
        {
            return Some(super::voice::Spoken::Input(i));
        }
        super::voice::match_spoken(step, said, lang)
    }

    fn model_answer(&self, answer: &Value) -> Option<ModelAnswer> {
        // What the user said, relayed: the same rules as speech.
        if self.at != At::Editor {
            return None;
        }
        self.spoken_editor(answer.as_str()?).map(ModelAnswer::Input)
    }

    fn slots(&self) -> Value {
        // Never the file's name or path: only whether one is open and its
        // length.
        json!({
            "file_open": self.session.is_some(),
            "length_secs": self.session.as_ref().map(|s| (s.current().secs() * 10.0).round() / 10.0),
            "edited": self.session.as_ref().map(|s| s.edited()),
        })
    }
}
