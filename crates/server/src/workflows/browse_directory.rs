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

//! Display a local directory on the stage without sending its listing to the model.
use super::{Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef, browser::FileBrowser};
use async_trait::async_trait;
use cs_lang::mt;
use cs_lang::{Lang, tr};
use serde_json::{Map, Value, json};

pub struct Def;

struct Directory {
    browser: FileBrowser,
    lang: Lang,
}

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "browse_directory"
    }
    fn description(&self) -> String {
        if cfg!(target_os = "macos") {
            mt!(workflows::browse_directory::DESCRIPTION_MACOS)
        } else if cfg!(windows) {
            mt!(workflows::browse_directory::DESCRIPTION_WINDOWS)
        } else {
            mt!(workflows::browse_directory::DESCRIPTION_OTHER)
        }
    }
    fn args_help(&self) -> String {
        if cfg!(target_os = "macos") {
            mt!(workflows::browse_directory::ARGS_MACOS)
        } else if cfg!(windows) {
            mt!(workflows::browse_directory::ARGS_WINDOWS)
        } else {
            mt!(workflows::browse_directory::ARGS_OTHER)
        }
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let folder = args
            .get("folder")
            .map(|v| {
                v.as_str()
                    .ok_or_else(|| mt!(workflows::browse_directory::FOLDER_NOT_STRING))
            })
            .transpose()?;
        let browser = FileBrowser::directory(ctx.host.as_ref(), ctx.lang, folder).await?;
        if args.get("native") == Some(&Value::Bool(true)) {
            ctx.host
                .open_directory(browser.dir())
                .await
                .map_err(|e| e.message)?;
        }
        Ok(Box::new(Directory {
            browser,
            lang: ctx.lang,
        }))
    }
}

#[async_trait]
impl Workflow for Directory {
    fn step(&self) -> Step {
        let mut step = Step::new(
            "directory",
            tr!(self.lang, browse_directory::TITLE),
            tr!(self.lang, browse_directory::SAY),
            Expect::Choice {
                options: vec![
                    Opt::new("native", crate::os_words::open_in_file_manager(self.lang)),
                    Opt::new("close", tr!(self.lang, browse_directory::CLOSE)),
                ],
            },
        );
        step.can_back = false;
        step.body.push(self.browser.node());
        step
    }
    fn browser(&mut self) -> Option<&mut FileBrowser> {
        Some(&mut self.browser)
    }
    async fn answer(&mut self, ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        match input {
            Input::Choice(s) if s == "native" => {
                ctx.host
                    .open_directory(self.browser.dir())
                    .await
                    .map_err(|e| e.message)?;
                Ok(Next::Show)
            }
            Input::Choice(s) if s == "close" => Ok(Next::Done(json!({"closed": true}))),
            _ => Err(tr!(self.lang, browse_directory::CHOOSE)),
        }
    }
    async fn progress(&mut self, _: &Ctx<'_>) -> Next {
        Next::Show
    }
    fn back(&mut self) -> bool {
        false
    }
    async fn cleanup(&mut self, _: &Ctx<'_>) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflows::{browser::Browse, fake::FakeHost};

    #[tokio::test]
    async fn lists_all_types_and_only_opens_directories() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("child")).unwrap();
        for name in ["test.txt", "audio.wav"] {
            std::fs::write(root.path().join(name), []).unwrap();
        }
        let host = FakeHost::default();
        let mut browser = FileBrowser::directory(&host, Lang::English, root.path().to_str())
            .await
            .unwrap();
        let node = browser.node();
        let entries = node.props["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0]["name"], "child");
        assert!(browser.to_probe().1.is_empty());
        for file in &entries[1..] {
            assert_eq!(file["disabled"], true);
            assert!(matches!(
                browser
                    .press(&host, &json!({"action":"open", "entry":file["id"]}))
                    .await,
                Browse::Refused(_)
            ));
        }
        assert!(matches!(
            browser
                .press(&host, &json!({"action":"open", "entry":entries[0]["id"]}))
                .await,
            Browse::Shown { .. }
        ));
        assert!(browser.visible().is_empty());
    }
}
