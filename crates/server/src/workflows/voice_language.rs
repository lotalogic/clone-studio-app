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

//! `voice_for_language`: "Do you want me to use an English voice when I
//! speak English?", asked once per language by the app (never started by the
//! model) after an answer in another language than the main voice's. One closed
//! choice, said in the language spoken, answered by a click or in code: use the
//! proposed voice, keep the main voice, later. The answer is remembered per
//! language by the host; "later" only for the session.
//!
//! | step | expects | then |
//! |---|---|---|
//! | `voice-lang` | choice: `use`, `keep`, `later`; `listen` plays the proposed voice | done |

use async_trait::async_trait;
use cs_lang::mt;
use serde_json::{Map, Value, json};
use std::sync::Arc;

use super::{Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef};
use crate::studio::ApiResult;

/// What the user answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LangAnswer {
    Use,
    Keep,
    Later,
}

#[async_trait]
pub trait VoiceLanguageHost: Send + Sync + 'static {
    /// Remembers the answer for `lang` (`Use`: the proposed voice, adopted
    /// if it is a shipped default voice).
    async fn answer(&self, lang: &str, answer: LangAnswer) -> ApiResult<()>;
    /// Plays the proposed voice for `lang`.
    async fn listen(&self, lang: &str) -> ApiResult<()>;
}

pub struct Def {
    pub host: Arc<dyn VoiceLanguageHost>,
}

/// The question and the options, in the language spoken (English for a
/// language whose file has none).
pub fn texts(lang: &str, voice: &str, main: &str) -> [String; 5] {
    use cs_lang::tr;
    let l = cs_lang::Lang::from_code(lang);
    [
        tr!(l, voice_language::QUESTION, voice = voice),
        tr!(l, voice_language::USE, voice = voice),
        tr!(l, voice_language::KEEP, main = main),
        tr!(l, voice_language::LATER),
        tr!(l, voice_language::LISTEN),
    ]
}

/// An option said in any language: the question is in the language
/// spoken, the answer may be in any.
fn any(o: Opt, c: cs_lang::Concept) -> Opt {
    let forms: Vec<String> = cs_lang::universal().forms(c).to_vec();
    let refs: Vec<&str> = forms.iter().map(String::as_str).collect();
    o.aliases(&refs)
}

#[async_trait]
impl WorkflowDef for Def {
    /// Started by the app only.
    fn requested_by_user(&self) -> bool {
        false
    }
    fn name(&self) -> &'static str {
        "voice_for_language"
    }
    fn description(&self) -> String {
        mt!(workflows::voice_for_language::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::voice_for_language::ARGS)
    }
    async fn start(
        &self,
        _ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let get = |k: &str| {
            args.get(k)
                .and_then(Value::as_str)
                .map(str::to_string)
                .filter(|s| !s.is_empty())
        };
        Ok(Box::new(Asking {
            host: self.host.clone(),
            lang: get("lang").ok_or("lang")?,
            voice: get("voice").ok_or("voice")?,
            main: get("main").ok_or("main")?,
        }))
    }
}

struct Asking {
    host: Arc<dyn VoiceLanguageHost>,
    lang: String,
    voice: String,
    main: String,
}

#[async_trait]
impl Workflow for Asking {
    fn step(&self) -> Step {
        use cs_lang::lex::voice_language as w;
        let [q, yes, keep, later, listen] = texts(&self.lang, &self.voice, &self.main);
        let mut s = Step::new(
            "voice-lang",
            q.clone(),
            q,
            Expect::Choice {
                options: vec![
                    any(Opt::new("use", yes).icon("voice"), w::USE),
                    any(Opt::new("keep", keep).icon("close"), w::KEEP),
                    any(Opt::new("later", later), w::LATER),
                    any(Opt::new("listen", listen).icon("play"), w::LISTEN),
                ],
            },
        );
        s.can_back = false;
        s
    }

    async fn answer(&mut self, _ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let a = match input {
            Input::Choice(c) if c == "listen" => {
                self.host.listen(&self.lang).await.map_err(|e| e.message)?;
                return Ok(Next::Show);
            }
            Input::Choice(c) if c == "use" => LangAnswer::Use,
            Input::Choice(c) if c == "keep" => LangAnswer::Keep,
            Input::Choice(c) if c == "later" => LangAnswer::Later,
            _ => return Err(mt!(workflows::voice_for_language::CHOOSE)),
        };
        self.host
            .answer(&self.lang, a)
            .await
            .map_err(|e| e.message)?;
        Ok(Next::Done(
            json!({"lang": self.lang, "answer": format!("{a:?}").to_lowercase()}),
        ))
    }

    async fn progress(&mut self, _ctx: &Ctx<'_>) -> Next {
        Next::Show
    }

    fn back(&mut self) -> bool {
        false
    }

    async fn cleanup(&mut self, _ctx: &Ctx<'_>) {
        // Cancelled or ignored: not asked again this session.
        let _ = self.host.answer(&self.lang, LangAnswer::Later).await;
    }
}

/// A host recording the answers (tests).
#[derive(Default)]
pub struct FakeLanguages {
    pub answers: std::sync::Mutex<Vec<(String, LangAnswer)>>,
    pub listened: std::sync::Mutex<u32>,
}

#[async_trait]
impl VoiceLanguageHost for FakeLanguages {
    async fn answer(&self, lang: &str, answer: LangAnswer) -> ApiResult<()> {
        self.answers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((lang.into(), answer));
        Ok(())
    }
    async fn listen(&self, _lang: &str) -> ApiResult<()> {
        *self.listened.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        Ok(())
    }
}
