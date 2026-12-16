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

//! The download memory on the stage (cs-engine `downloads`), in-app only:
//!
//! - `web_download`: the page view's download action found the link's file
//!   already saved: one question, "Déjà téléchargé le 26/11/2026 dans
//!   Clone Studio : l'ouvrir ou le retélécharger ?", answered by a click or
//!   in code ("ouvre-le" / "retélécharge"). Started by the host, never by
//!   the model's choice (its start refuses a link with nothing saved).
//! - `downloads_list`: "qu'est-ce que j'ai déjà téléchargé ?": the titles,
//!   dates and sizes shown on the stage, never read aloud and never sent to
//!   the model (a step's body stays on the screen; only its short prompt
//!   reaches the model).
//!
//! | step | expects | then |
//! |---|---|---|
//! | `web-known` | choice: `open` (shows the file in its folder), `again` (downloads it again) | done / `web-again` |
//! | `web-again` | none: the same click on the page, the file saved beside the old one | done (notice on failure) |
//! | `downloads-list` | choice: `close` | done |

use async_trait::async_trait;
use cs_engine::downloads::Remembered;
use cs_lang::mt;
use serde_json::{Map, Value, json};
use std::sync::Arc;

use super::{Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef, known};
use crate::stage::protocol::Node;
use crate::studio::{ApiError, ApiResult};

use cs_lang::lex::downloads as w;
use cs_lang::{Lang, tr};

/// A web file saved before and still there.
#[derive(Debug, Clone, PartialEq)]
pub struct KnownFile {
    /// Its name (shown, never said).
    pub name: String,
    /// The folder's name ("Clone Studio"), said in the question.
    pub folder: String,
    pub at_ms: u64,
    pub bytes: u64,
}

/// The app's side.
#[async_trait]
pub trait DownloadsHost: Send + Sync + 'static {
    /// The file `url` saved before, still where it was saved.
    async fn known_file(&self, url: &str) -> Option<KnownFile>;
    /// Shows that file in its folder (never runs it).
    async fn reveal_file(&self, url: &str) -> ApiResult<()>;
    /// Downloads it again from the page (the same click), saved beside the
    /// old file.
    async fn download_again(&self, url: &str) -> ApiResult<()>;
    /// Everything remembered, most recent first.
    async fn remembered(&self) -> Vec<Remembered>;
}

pub struct WebDef {
    pub host: Arc<dyn DownloadsHost>,
}

#[async_trait]
impl WorkflowDef for WebDef {
    /// Started by the app only.
    fn requested_by_user(&self) -> bool {
        false
    }
    fn name(&self) -> &'static str {
        "web_download"
    }
    fn description(&self) -> String {
        mt!(workflows::web_download::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::web_download::ARGS)
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let url = args
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let file = self
            .host
            .known_file(&url)
            .await
            .ok_or_else(|| mt!(workflows::web_download::NOTHING_SAVED))?;
        Ok(Box::new(WebKnown {
            host: self.host.clone(),
            lang: ctx.lang,
            url,
            file,
            again: false,
            notice: None,
        }))
    }
}

struct WebKnown {
    host: Arc<dyn DownloadsHost>,
    lang: Lang,
    url: String,
    file: KnownFile,
    again: bool,
    notice: Option<String>,
}

/// The options of `web-known`.
pub fn web_options(lang: Lang) -> Vec<Opt> {
    vec![
        Opt::new("open", tr!(lang, downloads::OPEN))
            .icon("file")
            .said(lang, w::OPEN),
        Opt::new("again", tr!(lang, downloads::AGAIN))
            .icon("download")
            .said(lang, cs_lang::lex::known::AGAIN),
    ]
}

#[async_trait]
impl Workflow for WebKnown {
    // Recorded on the page, or downloaded from it: the page stays beside.
    fn uses_page(&self) -> bool {
        true
    }

    fn step(&self) -> Step {
        let lang = self.lang;
        if self.again {
            let mut s = Step::new(
                "web-again",
                tr!(lang, downloads::AGAIN_TITLE),
                "",
                Expect::Progress {
                    label: tr!(lang, downloads::DOWNLOADING),
                },
            );
            s.can_back = false;
            return s;
        }
        let at = known::when(self.file.at_ms, lang);
        let mut s = Step::new(
            "web-known",
            tr!(lang, downloads::KNOWN_TITLE),
            tr!(
                lang,
                downloads::KNOWN_QUESTION,
                when = at,
                folder = self.file.folder
            ),
            Expect::Choice {
                options: web_options(lang),
            },
        );
        s.can_back = false;
        s.notice = self.notice.clone();
        s.body.push(
            Node::trusted("known-file", "text")
                .prop("text", self.file.name.clone())
                .prop("clamp", 2),
        );
        s.body.push(
            Node::trusted("known-facts", "text")
                .prop(
                    "text",
                    format!(
                        "{} · {} · {}",
                        self.file.folder,
                        known::when(self.file.at_ms, lang),
                        known::size(self.file.bytes, lang)
                    ),
                )
                .prop("tone", "muted")
                .prop("size", "sm"),
        );
        s
    }

    async fn answer(&mut self, _ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        match input {
            Input::Choice(c) if c == "open" => {
                self.host
                    .reveal_file(&self.url)
                    .await
                    .map_err(|e| e.message)?;
                Ok(Next::Done(json!({"opened": true})))
            }
            Input::Choice(c) if c == "again" => {
                self.again = true;
                Ok(Next::Show)
            }
            _ => Err(tr!(lang, downloads::WRONG_ANSWER)),
        }
    }

    async fn progress(&mut self, _ctx: &Ctx<'_>) -> Next {
        match self.host.download_again(&self.url).await {
            Ok(()) => Next::Done(json!({"downloaded_again": true})),
            Err(e) => {
                self.again = false;
                self.notice = Some(e.message);
                Next::Show
            }
        }
    }

    fn back(&mut self) -> bool {
        false
    }

    async fn cleanup(&mut self, _ctx: &Ctx<'_>) {}
}

pub struct ListDef {
    pub host: Arc<dyn DownloadsHost>,
}

#[async_trait]
impl WorkflowDef for ListDef {
    fn name(&self) -> &'static str {
        "downloads_list"
    }
    fn description(&self) -> String {
        mt!(workflows::downloads_list::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::downloads_list::ARGS)
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        _args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        Ok(Box::new(Listing {
            items: self.host.remembered().await,
            lang: ctx.lang,
        }))
    }
}

struct Listing {
    items: Vec<Remembered>,
    lang: Lang,
}

/// The list's items: a title, what was kept, the date and the size.
pub fn list_items(items: &[Remembered], lang: Lang) -> Vec<Value> {
    items
        .iter()
        .take(200)
        .enumerate()
        .map(|(i, r)| {
            let what = if r.kind == "file" {
                tr!(lang, downloads::FILE_FROM_PAGE)
            } else {
                let mut w = tr!(lang, downloads::VIDEO_AUDIO);
                if r.isolations > 0 {
                    w.push_str(&tr!(lang, downloads::VOICES_ISOLATED, n = r.voices));
                }
                if r.excerpts > 0 {
                    w.push_str(&tr!(lang, downloads::EXCERPTS, n = r.excerpts));
                }
                w
            };
            let title: String = r.title.chars().take(200).collect();
            json!({
                "id": format!("d{i}"),
                "title": if title.is_empty() { "—".to_string() } else { title },
                "subtitle": what,
                "meta": format!("{} · {}", known::when(r.at_ms, lang), known::size(r.bytes, lang)),
            })
        })
        .collect()
}

#[async_trait]
impl Workflow for Listing {
    fn step(&self) -> Step {
        let lang = self.lang;
        let mut s = Step::new(
            "downloads-list",
            tr!(lang, downloads::KNOWN_TITLE),
            // Shown, not read: a few words.
            if self.items.is_empty() {
                tr!(lang, downloads::NOTHING_KEPT)
            } else {
                tr!(lang, downloads::KEPT)
            },
            Expect::Choice {
                options: vec![
                    Opt::new("close", tr!(lang, downloads::CLOSE))
                        .icon("close")
                        .said(lang, w::CLOSE),
                ],
            },
        );
        s.can_back = false;
        s.body.push(
            Node::trusted("downloads", "list")
                .prop("items", Value::Array(list_items(&self.items, lang)))
                .prop("empty", tr!(lang, downloads::NOTHING_KEPT)),
        );
        s
    }

    async fn answer(&mut self, _ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        match input {
            Input::Choice(c) if c == "close" => Ok(Next::Done(json!({"closed": true}))),
            _ => Err(tr!(self.lang, downloads::CLOSE_THE_LIST)),
        }
    }

    async fn progress(&mut self, _ctx: &Ctx<'_>) -> Next {
        Next::Show
    }

    fn back(&mut self) -> bool {
        false
    }

    async fn cleanup(&mut self, _ctx: &Ctx<'_>) {}
}

/// A host with no app: a scripted file, calls recorded (tests).
#[derive(Default)]
pub struct FakeDownloads {
    pub file: std::sync::Mutex<Option<KnownFile>>,
    pub items: std::sync::Mutex<Vec<Remembered>>,
    pub fail_again: std::sync::atomic::AtomicBool,
    pub calls: std::sync::Mutex<Vec<String>>,
}

impl FakeDownloads {
    fn log(&self, s: String) {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).push(s);
    }
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[async_trait]
impl DownloadsHost for FakeDownloads {
    async fn known_file(&self, url: &str) -> Option<KnownFile> {
        self.log(format!("known {url}"));
        self.file.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    async fn reveal_file(&self, url: &str) -> ApiResult<()> {
        self.log(format!("reveal {url}"));
        Ok(())
    }
    async fn download_again(&self, url: &str) -> ApiResult<()> {
        self.log(format!("again {url}"));
        if self.fail_again.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(ApiError::failed("The page did not start the download.")); // lang: sample
        }
        Ok(())
    }
    async fn remembered(&self) -> Vec<Remembered> {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}
