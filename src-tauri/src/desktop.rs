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

//! Session-scoped file manager receipts and a trusted chooser for running
//! applications. What the OS does is in `desktop_mac.rs` (Finder through
//! AppleScript, AppKit through JXA) and `desktop_windows.rs` (Explorer's
//! shell windows through COM, top-level windows through Win32); this file
//! keeps the rules both follow: only a window the assistant opened this
//! session is ever closed, and only an application listed on a trusted step
//! and still the same process is brought to the front.
use async_trait::async_trait;
use cs_lang::{mt, tr};
use cs_server::workflows::{Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef};
use cs_server::{ApiError, ApiResult};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[cfg(target_os = "macos")]
#[path = "desktop_mac.rs"]
mod platform;
#[cfg(windows)]
#[path = "desktop_windows.rs"]
mod platform;

/// A file manager window the assistant opened: which instance of the file
/// manager (its process and start, so a restarted one is not confused with
/// it) and the window's id in it.
pub(crate) struct Opened {
    pub instance: String,
    pub id: u64,
}

struct Receipt {
    path: PathBuf,
    instance: String,
    id: u64,
    closed: bool,
}
#[derive(Default)]
pub struct Finder(Mutex<Vec<Receipt>>);
impl Finder {
    /// Blocking.
    pub fn open(&self, path: PathBuf) -> ApiResult<()> {
        let mut history = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let Opened { instance, id } = platform::open_folder(&path)?;
        history.push(Receipt {
            path,
            instance,
            id,
            closed: false,
        });
        Ok(())
    }
    /// Blocking.
    pub fn close(&self, path: Option<&Path>) -> ApiResult<String> {
        self.close_with(path, |w| platform::close_folder(&w.instance, w.id, &w.path))
    }
    fn close_with(
        &self,
        path: Option<&Path>,
        act: impl FnOnce(&Receipt) -> ApiResult<String>,
    ) -> ApiResult<String> {
        let mut history = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let w = history
            .iter_mut()
            .rev()
            .find(|w| path.is_none_or(|p| p == w.path))
            .ok_or_else(|| {
                ApiError::not_found(mt!(
                    desktop::NOT_OPENED,
                    file_manager = platform::FILE_MANAGER
                ))
            })?;
        if w.closed {
            return Ok("already_closed".into());
        }
        let result = act(w)?;
        if !matches!(result.as_str(), "closed" | "already_closed") {
            return Err(ApiError::failed(mt!(
                desktop::UNVERIFIED,
                file_manager = platform::FILE_MANAGER
            )));
        }
        w.closed = true;
        Ok(result)
    }
}

/// One running application (or one of its windows), as listed. `key`
/// names the process instance (and the window), never anything to run.
#[derive(Deserialize)]
pub(crate) struct Row {
    pub key: String,
    pub label: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Apps,
    Windows,
}

pub struct Def;
struct Desktop {
    rows: Vec<Row>,
    lang: cs_lang::Lang,
    windows: bool,
    offset: usize,
}
const PAGE: usize = 20;
#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "desktop_list"
    }
    fn description(&self) -> String {
        platform::description()
    }
    fn args_help(&self) -> String {
        mt!(desktop::ARGS)
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let kind = match args.get("kind").map(Value::as_str) {
            None | Some(Some("apps")) => Kind::Apps,
            Some(Some("windows")) => Kind::Windows,
            _ => return Err(mt!(desktop::CHOOSE_KIND)),
        };
        let rows = tokio::task::spawn_blocking(move || platform::list(kind))
            .await
            .map_err(|_| "Desktop task failed.")?
            .map_err(|e| e.message)?;
        Ok(Box::new(Desktop {
            rows,
            lang: ctx.lang,
            windows: kind == Kind::Windows,
            offset: 0,
        }))
    }
}
#[async_trait]
impl Workflow for Desktop {
    fn step(&self) -> Step {
        let mut options: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .skip(self.offset)
            .take(PAGE)
            .map(|(i, r)| {
                let app = r.label.split(" — ").next().unwrap_or(&r.label);
                let short = app.strip_prefix("Google ").unwrap_or(app);
                Opt::new(
                    &format!("app{i}"),
                    r.label.chars().take(120).collect::<String>(),
                )
                .aliases(&[app, short])
            })
            .collect();
        if self.offset > 0 {
            options.push(Opt::new("prev", tr!(self.lang, desktop::PREVIOUS)));
        }
        if self.offset + PAGE < self.rows.len() {
            options.push(Opt::new("next", tr!(self.lang, desktop::NEXT)));
        }
        options.push(Opt::new("done", tr!(self.lang, desktop::DONE)));
        let title = if self.windows {
            tr!(self.lang, desktop::WINDOWS)
        } else {
            tr!(self.lang, desktop::APPLICATIONS)
        };
        let mut s = Step::new(
            "desktop",
            title,
            if self.rows.is_empty() {
                tr!(self.lang, desktop::EMPTY)
            } else {
                tr!(self.lang, desktop::WHICH)
            },
            Expect::Choice { options },
        );
        s.can_back = self.offset > 0;
        s
    }
    async fn answer(&mut self, _: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let Input::Choice(choice) = input else {
            return Err(mt!(desktop::CHOOSE_APP));
        };
        if choice == "done" {
            return Ok(Next::Done(json!({"dismissed":true})));
        }
        if choice == "prev" && self.back() {
            return Ok(Next::Show);
        }
        if choice == "next" && self.offset + PAGE < self.rows.len() {
            self.offset += PAGE;
            return Ok(Next::Show);
        }
        let row = choice
            .strip_prefix("app")
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|i| (self.offset..self.offset + PAGE).contains(i))
            .and_then(|i| self.rows.get(i))
            .ok_or_else(|| mt!(desktop::CHOOSE_APP))?;
        let key = row.key.clone();
        tokio::task::spawn_blocking(move || platform::focus(&key))
            .await
            .map_err(|_| "Desktop task failed.")?
            .map_err(|e| e.message)?;
        Ok(Next::Done(json!({"focused":row.label})))
    }
    async fn progress(&mut self, _: &Ctx<'_>) -> Next {
        Next::Show
    }
    fn back(&mut self) -> bool {
        if self.offset == 0 {
            return false;
        }
        self.offset -= PAGE;
        true
    }
    async fn cleanup(&mut self, _: &Ctx<'_>) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chrome_can_be_selected_by_its_spoken_name() {
        use cs_server::workflows::voice::{Spoken, match_spoken};
        let chooser = Desktop {
            rows: vec![Row {
                key: "instance".into(),
                label: "Google Chrome".into(),
            }],
            windows: false,
            lang: cs_lang::Lang::French,
            offset: 0,
        };
        assert!(
            matches!(match_spoken(&chooser.step(), "Je veux sélectionner Chrome", cs_lang::Lang::French),
            Some(Spoken::Input(Input::Choice(id))) if id == "app0")
        );
    }

    #[test]
    fn manual_close_is_remembered_and_errors_are_retryable() {
        let finder = Finder(Mutex::new(vec![Receipt {
            path: "/tmp".into(),
            instance: "finder".into(),
            id: 16,
            closed: false,
        }]));
        assert!(
            finder
                .close_with(Some(Path::new("/other")), |_| panic!())
                .is_err()
        );
        assert!(
            finder
                .close_with(None, |_| Err(ApiError::failed("denied")))
                .is_err()
        );
        assert_eq!(
            finder
                .close_with(None, |w| {
                    assert_eq!(w.id, 16);
                    Ok("already_closed".into())
                })
                .unwrap(),
            "already_closed"
        );
        assert_eq!(
            finder
                .close_with(None, |_| panic!("must not close another window"))
                .unwrap(),
            "already_closed"
        );
    }
}
