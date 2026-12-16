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

//! The stage and workflow tools (a child of `tools.rs`): `ui_*` for the
//! displays the model builds itself, `stage_window` to open or close the
//! page, and the workflow tools through which the model starts a workflow
//! and relays the user's answers. Offered only to the in-app assistant:
//! the MCP server for outside agents is built without a stage.

use rmcp::model::{JsonObject, Tool};
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::time::Duration;

use super::{Tools, acting, args, read_only, success, tool};
use crate::reference::ReferenceFacts;
use crate::stage::scene::{self, Allow};
use crate::stage::{Answer, AskError};
use crate::studio::{ApiError, ApiResult};
use crate::tools::ToolOutput;
use crate::workflows::Origin;
use cs_lang::mt;

// The file manager by its name on this system (the model may say it to
// the user); macOS's texts are the historical ones.

/// `close_directory`'s title and description.
fn close_directory_texts() -> (String, String) {
    if cfg!(target_os = "macos") {
        (
            mt!(stage_tools::close_directory::TITLE_MACOS),
            mt!(stage_tools::close_directory::DESCRIPTION_MACOS),
        )
    } else if cfg!(windows) {
        (
            mt!(stage_tools::close_directory::TITLE_WINDOWS),
            mt!(stage_tools::close_directory::DESCRIPTION_WINDOWS),
        )
    } else {
        (
            mt!(stage_tools::close_directory::TITLE_OTHER),
            mt!(stage_tools::close_directory::DESCRIPTION_OTHER),
        )
    }
}

/// `open_directory`'s description.
fn open_directory_help() -> String {
    if cfg!(target_os = "macos") {
        mt!(stage_tools::open_directory::DESCRIPTION_MACOS)
    } else if cfg!(windows) {
        mt!(stage_tools::open_directory::DESCRIPTION_WINDOWS)
    } else {
        mt!(stage_tools::open_directory::DESCRIPTION_OTHER)
    }
}

pub const UI_TOOLS: [&str; 7] = [
    "ui_show",
    "ui_ask",
    "ui_patch",
    "ui_clear",
    "ui_custom",
    "show_sources",
    PASTE_TOOL,
];
/// The brain's description of a paste, on the paste's own scene.
pub const PASTE_TOOL: &str = "show_paste_analysis";
pub const WINDOW_TOOL: &str = "stage_window";
pub const WORKFLOW_TOOLS: [&str; 8] = [
    "open_directory",
    "close_directory",
    "list_workflows",
    "workflow_start",
    "workflow_status",
    "workflow_answer",
    "workflow_back",
    "workflow_cancel",
];
/// Tools that wait for the user: the agent loop gives them a longer
/// timeout than other tools.
pub const LONG_TOOLS: [&str; 2] = ["ui_ask", "workflow_answer"];

pub const DEFAULT_ASK_SECS: u64 = 120;
pub const MAX_ASK_SECS: u64 = 600;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UiShowArgs {
    /// The scene: a tree of nodes {id, type, props?, children?} from the
    /// block catalogue (see the system prompt).
    pub scene: Value,
    /// A short title for the window.
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UiAskArgs {
    /// The scene to show, with at least one block the user can act on.
    pub scene: Value,
    #[serde(default)]
    pub title: Option<String>,
    /// How long to wait for the answer, 5 to 600 s. Default 120.
    #[serde(default)]
    pub timeout_secs: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UiPatchArgs {
    /// Ops: {"op":"set","id":…,"props":{…}}, {"op":"replace","id":…,"node":…},
    /// {"op":"remove","id":…}, {"op":"append","parent":…,"node":…,"before"?:…}.
    pub ops: Value,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PasteAnalysisArgs {
    /// Two or three sentences saying what the pasted content is.
    pub summary: String,
    /// Up to four short actions to offer (a few words each, in the
    /// user's language).
    #[serde(default)]
    pub actions: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PasteAnalysisOut {
    pub shown: bool,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShowSourcesArgs {
    /// Which answer: 0 (default) the last one that used the web, 1 the one
    /// before, and so on.
    #[serde(default)]
    pub back: Option<u32>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ShowSourcesOut {
    pub rev: u64,
    /// The pages shown: title, site and address.
    #[schemars(with = "Vec<Value>")]
    pub sources: Vec<crate::web_source::WebSource>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UiCustomArgs {
    /// A whole HTML document (at most 200 kB), run in a sandbox without
    /// network. Inside, `stage.onAudio(cb)`, `stage.onPresence(cb)`,
    /// `stage.emit(name, value)`.
    pub html: String,
    #[serde(default)]
    pub title: Option<String>,
    /// Height in pixels (40 to 4000).
    #[serde(default)]
    pub height: Option<u32>,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum WindowAction {
    Open,
    Close,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StageWindowArgs {
    /// open: show the stage window (or bring it to the front);
    /// close: hide it.
    pub action: WindowAction,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkflowStartArgs {
    /// The workflow's name, from list_workflows (e.g. "clone_voice").
    pub name: String,
    /// Every value the user already gave (mode, name, language…), as
    /// list_workflows describes them. If the workflow is already running,
    /// it is not restarted: these values are applied to it.
    #[serde(default)]
    pub args: Option<Map<String, Value>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CloseDirectoryArgs {
    /// Original absolute folder path, or omit for the most recently opened window.
    pub path: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpenDirectoryArgs {
    /// Absolute local directory path. For the folder containing a file or app, pass its parent.
    pub path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkflowAnswerArgs {
    /// The running workflow's id (optional).
    #[serde(default)]
    pub workflow_id: Option<String>,
    /// Values the user gave, any of the workflow's (mode, name, language,
    /// model…), in any order, whatever step is shown: {"name": "John",
    /// "language": "fr"}. No step id needed.
    #[serde(default)]
    pub values: Option<Map<String, Value>>,
    /// The id of the step `answer` answers (optional; the step shown if
    /// absent).
    #[serde(default)]
    pub step_id: Option<String>,
    /// An answer to the step shown, in its terms: an option id for a
    /// choice, a string for text, an object of field values for a form,
    /// {"start","end"} for a range, "record" to start the recorder.
    #[serde(default)]
    pub answer: Option<Value>,
    /// The id of one of the step's `actions` (a button, a list item's
    /// action such as "install-3", "back", "cancel"): pressed as the user's
    /// click would. Never a step marked user_only.
    #[serde(default)]
    pub action: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkflowIdArgs {
    pub workflow_id: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkflowCancelArgs {
    #[serde(default)]
    pub workflow_id: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RevOut {
    /// The scene's revision.
    pub rev: u64,
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct UiAskOut {
    /// event, spoken, take, custom, dismissed, timeout or replaced.
    pub answer: String,
    /// The event: {id, name, value}.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<Value>,
    /// What the user said instead of acting on the screen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spoken: Option<String>,
    /// A recorder's finished take.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub take: Option<ReferenceFacts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The scene's ranges ({id: {start, end}}) and checkboxes at that time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<Value>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WindowOut {
    pub done: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WorkflowOut {
    /// {workflow_id, workflow, step, values}, {workflow_id, done, result},
    /// {workflow_id, invalid, step} or {cancelled}; `say_now` is what the
    /// app says aloud now (never repeat it). A step is {id, title, prompt,
    /// expects: {kind, options?, fields?…}, user_only, can_go_back}.
    #[serde(flatten)]
    pub view: Value,
}

fn catalogue_hint() -> String {
    mt!(stage_tools::CATALOGUE_HINT)
}

pub(super) fn tools() -> Vec<Tool> {
    let close_directory = close_directory_texts();
    vec![
        tool::<PasteAnalysisArgs, PasteAnalysisOut>(
            PASTE_TOOL,
            &mt!(stage_tools::show_paste_analysis::TITLE),
            mt!(stage_tools::show_paste_analysis::DESCRIPTION),
            acting().idempotent(true),
        ),
        tool::<UiShowArgs, RevOut>(
            "ui_show",
            &mt!(stage_tools::ui_show::TITLE),
            mt!(stage_tools::ui_show::DESCRIPTION, blocks = catalogue_hint()),
            acting().idempotent(true),
        ),
        tool::<UiAskArgs, UiAskOut>(
            "ui_ask",
            &mt!(stage_tools::ui_ask::TITLE),
            mt!(
                stage_tools::ui_ask::DESCRIPTION,
                default_secs = DEFAULT_ASK_SECS,
                max_secs = MAX_ASK_SECS,
                blocks = catalogue_hint(),
            ),
            acting(),
        ),
        tool::<UiPatchArgs, RevOut>(
            "ui_patch",
            &mt!(stage_tools::ui_patch::TITLE),
            mt!(stage_tools::ui_patch::DESCRIPTION),
            acting(),
        ),
        tool::<super::NoArgs, RevOut>(
            "ui_clear",
            &mt!(stage_tools::ui_clear::TITLE),
            mt!(stage_tools::ui_clear::DESCRIPTION),
            acting().idempotent(true),
        ),
        tool::<UiCustomArgs, RevOut>(
            "ui_custom",
            &mt!(stage_tools::ui_custom::TITLE),
            mt!(stage_tools::ui_custom::DESCRIPTION),
            acting(),
        ),
        tool::<ShowSourcesArgs, ShowSourcesOut>(
            "show_sources",
            &mt!(stage_tools::show_sources::TITLE),
            mt!(stage_tools::show_sources::DESCRIPTION),
            acting().idempotent(true),
        ),
        tool::<StageWindowArgs, WindowOut>(
            WINDOW_TOOL,
            &mt!(stage_tools::stage_window::TITLE),
            mt!(stage_tools::stage_window::DESCRIPTION),
            acting().idempotent(true),
        ),
        tool::<CloseDirectoryArgs, WindowOut>(
            "close_directory",
            &close_directory.0,
            close_directory.1,
            acting().idempotent(true),
        ),
        tool::<OpenDirectoryArgs, WindowOut>(
            "open_directory",
            &mt!(stage_tools::open_directory::TITLE),
            open_directory_help(),
            acting(),
        ),
        tool::<super::NoArgs, WorkflowOut>(
            "list_workflows",
            &mt!(stage_tools::list_workflows::TITLE),
            mt!(stage_tools::list_workflows::DESCRIPTION),
            read_only(),
        ),
        tool::<WorkflowStartArgs, WorkflowOut>(
            "workflow_start",
            &mt!(stage_tools::workflow_start::TITLE),
            mt!(stage_tools::workflow_start::DESCRIPTION),
            acting(),
        ),
        tool::<super::NoArgs, WorkflowOut>(
            "workflow_status",
            &mt!(stage_tools::workflow_status::TITLE),
            mt!(stage_tools::workflow_status::DESCRIPTION),
            read_only(),
        ),
        tool::<WorkflowAnswerArgs, WorkflowOut>(
            "workflow_answer",
            &mt!(stage_tools::workflow_answer::TITLE),
            mt!(stage_tools::workflow_answer::DESCRIPTION),
            acting(),
        ),
        tool::<WorkflowIdArgs, WorkflowOut>(
            "workflow_back",
            &mt!(stage_tools::workflow_back::TITLE),
            mt!(stage_tools::workflow_back::DESCRIPTION),
            acting(),
        ),
        tool::<WorkflowCancelArgs, WorkflowOut>(
            "workflow_cancel",
            &mt!(stage_tools::workflow_cancel::TITLE),
            mt!(stage_tools::workflow_cancel::DESCRIPTION),
            acting(),
        ),
    ]
}

/// The list of sources: one item per page, title and site, its address
/// for the page's open button.
pub fn sources_scene(sources: &[crate::web_source::WebSource]) -> Value {
    let items: Vec<Value> = sources
        .iter()
        .take(crate::stage::session::MAX_SOURCES_PER_TURN)
        .enumerate()
        .map(|(i, s)| {
            serde_json::json!({
                "id": format!("s{i}"),
                "title": s.label().chars().take(200).collect::<String>(),
                "subtitle": s.site.chars().take(300).collect::<String>(),
                "url": s.url,
            })
        })
        .collect();
    serde_json::json!({"id": "sources", "type": "list", "props": {"items": items}})
}

fn scene_err(e: Vec<scene::SceneError>) -> ApiError {
    ApiError::invalid(mt!(
        stage_tools::SCENE_NOT_SHOWN,
        problems = scene::describe(&e)
    ))
}

/// A scene or ops argument as the model meant it. Their schema is any JSON
/// value, and Gemma 4 12B on llama.cpp sends the tree as a string holding
/// its JSON (five ui_show calls of five on 2026-11-27, each refused); such
/// a string is read as that JSON when it parses to an object or an array.
/// It is checked afterwards like any scene.
fn unstring(v: &Value) -> std::borrow::Cow<'_, Value> {
    if let Value::String(s) = v
        && let Ok(inner @ (Value::Object(_) | Value::Array(_))) =
            serde_json::from_str::<Value>(s.trim())
    {
        return std::borrow::Cow::Owned(inner);
    }
    std::borrow::Cow::Borrowed(v)
}

impl Tools {
    fn stage_or(&self) -> ApiResult<&std::sync::Arc<crate::stage::Stage>> {
        self.stage
            .as_ref()
            .ok_or_else(|| ApiError::unavailable(mt!(stage_tools::NO_STAGE)))
    }

    fn workflows_or(&self) -> ApiResult<&std::sync::Arc<crate::workflows::Workflows>> {
        self.workflows
            .as_ref()
            .ok_or_else(|| ApiError::unavailable(mt!(stage_tools::NO_WORKFLOWS)))
    }

    pub(super) async fn run_stage(
        &self,
        name: &str,
        raw: Option<JsonObject>,
    ) -> Option<ApiResult<ToolOutput>> {
        Some(match name {
            "ui_show" if self.stage.is_some() => self.ui_show(raw).await,
            "ui_ask" if self.stage.is_some() => self.ui_ask(raw).await,
            "ui_patch" if self.stage.is_some() => self.ui_patch(raw).await,
            "ui_clear" if self.stage.is_some() => self.ui_clear(raw).await,
            "ui_custom" if self.stage.is_some() => self.ui_custom(raw).await,
            "show_sources" if self.stage.is_some() => self.show_sources(raw).await,
            PASTE_TOOL if self.stage.is_some() => self.paste_analysis(raw).await,
            WINDOW_TOOL if self.window.is_some() => self.stage_window(raw).await,
            "open_directory" if self.workflows.is_some() => self.open_directory(raw).await,
            "close_directory" if self.workflows.is_some() => self.close_directory(raw).await,
            "list_workflows" if self.workflows.is_some() => self.list_workflows(raw).await,
            "workflow_start" if self.workflows.is_some() => self.workflow_start(raw).await,
            "workflow_status" if self.workflows.is_some() => self.workflow_status(raw).await,
            "workflow_answer" if self.workflows.is_some() => self.workflow_answer(raw).await,
            "workflow_back" if self.workflows.is_some() => self.workflow_back(raw).await,
            "workflow_cancel" if self.workflows.is_some() => self.workflow_cancel(raw).await,
            _ => return None,
        })
    }

    /// A model's scene made for the user's request in this turn leaves a
    /// workflow waiting on screen (kept for back), unless that workflow
    /// waits for a trusted click or is at work: those keep the stage.
    async fn leave_for_scene(&self) {
        if let Some(w) = self.workflows.as_ref() {
            w.leave_for_model().await;
        }
    }

    async fn ui_show(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: UiShowArgs = args(raw)?;
        self.leave_for_scene().await;
        let rev = self
            .stage_or()?
            .show(&unstring(&a.scene), a.title.as_deref(), Allow::Blocks)
            .map_err(scene_err)?;
        Ok(success(mt!(stage_tools::ui_show::SHOWN), &RevOut { rev }))
    }

    async fn paste_analysis(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: PasteAnalysisArgs = args(raw)?;
        if a.summary.trim().is_empty() {
            return Err(ApiError::invalid(mt!(
                stage_tools::show_paste_analysis::NO_SUMMARY
            )));
        }
        self.stage_or()?
            .paste_analysis(&a.summary, &a.actions)
            .map_err(ApiError::invalid)?;
        Ok(success(
            mt!(stage_tools::show_paste_analysis::SHOWN),
            &PasteAnalysisOut { shown: true },
        ))
    }

    async fn show_sources(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: ShowSourcesArgs = args(raw)?;
        let stage = self.stage_or()?;
        let back = a.back.unwrap_or(0) as usize;
        let Some((_, sources)) = stage.sources(back) else {
            return Err(ApiError::not_found(mt!(stage_tools::show_sources::NONE)));
        };
        let scene = sources_scene(&sources);
        let rev = stage
            .show(
                &scene,
                Some(mt!(stage_tools::show_sources::SCENE_TITLE).as_str()),
                Allow::Blocks,
            )
            .map_err(scene_err)?;
        let sites: Vec<&str> = sources.iter().map(|s| s.site.as_str()).collect();
        Ok(success(
            if sources.len() == 1 {
                mt!(
                    stage_tools::show_sources::SHOWN_ONE,
                    count = sources.len(),
                    sites = sites.join(", ")
                )
            } else {
                mt!(
                    stage_tools::show_sources::SHOWN_MANY,
                    count = sources.len(),
                    sites = sites.join(", ")
                )
            },
            &ShowSourcesOut { rev, sources },
        ))
    }

    async fn ui_custom(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        self.leave_for_scene().await;
        let a: UiCustomArgs = args(raw)?;
        let mut props = Map::new();
        props.insert("html".into(), a.html.into());
        if let Some(h) = a.height {
            props.insert("height".into(), h.into());
        }
        let scene = serde_json::json!({"id": "custom", "type": "custom", "props": props});
        let rev = self
            .stage_or()?
            .show(&scene, a.title.as_deref(), Allow::Custom)
            .map_err(scene_err)?;
        Ok(success(mt!(stage_tools::ui_custom::SHOWN), &RevOut { rev }))
    }

    async fn ui_patch(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: UiPatchArgs = args(raw)?;
        let rev = self.stage_or()?.patch(&unstring(&a.ops)).map_err(|e| {
            ApiError::invalid(mt!(
                stage_tools::NOTHING_CHANGED,
                problems = scene::describe(&e)
            ))
        })?;
        Ok(success(
            mt!(stage_tools::ui_patch::UPDATED),
            &RevOut { rev },
        ))
    }

    async fn ui_clear(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let super::NoArgs {} = args(raw)?;
        let rev = self
            .stage_or()?
            .clear()
            .map_err(|e| ApiError::busy(scene::describe(&e)))?;
        Ok(success(
            mt!(stage_tools::ui_clear::CLEARED),
            &RevOut { rev },
        ))
    }

    async fn ui_ask(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: UiAskArgs = args(raw)?;
        let secs = a.timeout_secs.unwrap_or(DEFAULT_ASK_SECS);
        if !(5..=MAX_ASK_SECS).contains(&secs) {
            return Err(ApiError::invalid(mt!(
                stage_tools::ui_ask::BAD_TIMEOUT,
                max = MAX_ASK_SECS
            )));
        }
        let stage = self.stage_or()?.clone();
        let mut ask = match stage.ask(&unstring(&a.scene), a.title.as_deref()) {
            Ok(a) => a,
            Err(AskError::Busy) => {
                return Err(ApiError::busy(mt!(stage_tools::ui_ask::BUSY)));
            }
            Err(AskError::Invalid(e)) => return Err(scene_err(e)),
        };
        // Dropping `ask` (cancelled turn, timeout) frees the slot.
        let answer = tokio::select! {
            a = ask.next() => a,
            _ = tokio::time::sleep(Duration::from_secs(secs)) => None,
        };
        let mut out = UiAskOut::default();
        let summary = match answer {
            None => {
                out.answer = "timeout".into();
                mt!(stage_tools::ui_ask::TIMEOUT, secs = secs)
            }
            Some(Answer::Event { id, name, value }) => {
                if name == crate::stage::protocol::EventName::Dismiss {
                    out.answer = "dismissed".into();
                    mt!(stage_tools::ui_ask::DISMISSED)
                } else {
                    out.answer = "event".into();
                    out.event = Some(serde_json::json!({"id": id, "name": name, "value": value}));
                    mt!(stage_tools::ui_ask::EVENT, id = format!("{id:?}"))
                }
            }
            Some(Answer::Spoken(t)) => {
                out.answer = "spoken".into();
                out.spoken = Some(t);
                mt!(stage_tools::ui_ask::SPOKEN)
            }
            Some(Answer::Stop) => {
                out.answer = "dismissed".into();
                mt!(stage_tools::ui_ask::STOP)
            }
            Some(Answer::Take(Ok(f))) => {
                out.answer = "take".into();
                let s = mt!(
                    stage_tools::ui_ask::TAKE,
                    secs = format!("{:.1}", f.duration_secs)
                );
                out.take = Some(f);
                s
            }
            Some(Answer::Take(Err(e))) => {
                out.answer = "take".into();
                out.error = Some(e.clone());
                mt!(stage_tools::ui_ask::TAKE_FAILED, error = e)
            }
            Some(Answer::Custom { id, name, value }) => {
                out.answer = "custom".into();
                out.custom = Some(serde_json::json!({"id": id, "name": name, "value": value}));
                mt!(stage_tools::ui_ask::CUSTOM)
            }
            Some(Answer::Replaced) => {
                out.answer = "replaced".into();
                mt!(stage_tools::ui_ask::REPLACED)
            }
        };
        let state = stage.scene_state();
        if state.as_object().is_some_and(|m| !m.is_empty()) {
            out.state = Some(state);
        }
        Ok(success(summary, &out))
    }

    async fn stage_window(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: StageWindowArgs = args(raw)?;
        let w = self
            .window
            .as_ref()
            .ok_or_else(|| ApiError::unavailable(mt!(stage_tools::NO_STAGE_WINDOW)))?;
        let done = match a.action {
            WindowAction::Open => w.open().await?,
            WindowAction::Close => w.close().await?,
        };
        Ok(success(done.clone(), &WindowOut { done }))
    }

    async fn open_directory(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: OpenDirectoryArgs = args(raw)?;
        self.workflows_or()?
            .open_directory(std::path::Path::new(&a.path))
            .await?;
        Ok(success(
            mt!(stage_tools::DIRECTORY_OPENED),
            &WindowOut {
                done: "opened".into(),
            },
        ))
    }

    async fn close_directory(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: CloseDirectoryArgs = args(raw)?;
        let done = self
            .workflows_or()?
            .close_directory(a.path.as_deref().map(std::path::Path::new))
            .await?;
        Ok(success(done.clone(), &WindowOut { done }))
    }

    async fn list_workflows(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let super::NoArgs {} = args(raw)?;
        let list = self.workflows_or()?.list();
        Ok(success(
            mt!(stage_tools::WORKFLOWS),
            &WorkflowOut {
                view: serde_json::json!({ "workflows": list }),
            },
        ))
    }

    async fn workflow_start(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: WorkflowStartArgs = args(raw)?;
        let out = self
            .workflows_or()?
            .start(&a.name, &a.args.unwrap_or_default(), Origin::Model)
            .await?;
        Ok(workflow_output(out.view))
    }

    async fn workflow_status(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let super::NoArgs {} = args(raw)?;
        let wf = self.workflows_or()?;
        // Nothing running: the last workflow's outcome, which the page may
        // not show (a voice message has no text to read).
        let view = match wf.status_now().await {
            Some(v) => v,
            None => match wf.last_ended() {
                Some(last) => serde_json::json!({"running": false, "last": last}),
                None => serde_json::json!({"running": false}),
            },
        };
        Ok(workflow_output(view))
    }

    async fn workflow_answer(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: WorkflowAnswerArgs = args(raw)?;
        let out = self
            .workflows_or()?
            .answer_from_model(
                a.workflow_id.as_deref(),
                a.step_id.as_deref(),
                a.answer.as_ref(),
                a.values.as_ref(),
                a.action.as_deref(),
            )
            .await?;
        Ok(workflow_output(out.view))
    }

    async fn workflow_back(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: WorkflowIdArgs = args(raw)?;
        let out = self.workflows_or()?.back(&a.workflow_id).await?;
        Ok(workflow_output(out.view))
    }

    async fn workflow_cancel(&self, raw: Option<JsonObject>) -> ApiResult<ToolOutput> {
        let a: WorkflowCancelArgs = args(raw)?;
        let out = self
            .workflows_or()?
            .cancel_from_model(a.workflow_id.as_deref())
            .await?;
        Ok(workflow_output(out.view))
    }
}

fn workflow_output(view: Value) -> ToolOutput {
    let summary = if view.get("done").is_some() {
        mt!(stage_tools::WORKFLOW_DONE)
    } else if let Some(r) = view.get("invalid").and_then(Value::as_str) {
        mt!(stage_tools::WORKFLOW_INVALID, reason = r)
    } else if view.get("cancelled").is_some() {
        mt!(stage_tools::WORKFLOW_CANCELLED)
    } else if view.get("working") == Some(&Value::Bool(true)) {
        // A step at work that goes on after the call (`Workflows::held_briefly`):
        // its `step` is the step's id alone.
        view.get("note")
            .and_then(Value::as_str)
            .map_or_else(|| mt!(workflows::run::WORKING), str::to_string)
    } else if let Some(s) = view.get("step") {
        mt!(
            stage_tools::WORKFLOW_STEP,
            step = s.get("id").and_then(Value::as_str).unwrap_or("?"),
        )
    } else {
        mt!(stage_tools::WORKFLOWS)
    };
    success(summary, &WorkflowOut { view })
}

#[cfg(test)]
mod tests {
    use super::unstring;
    use serde_json::json;

    #[test]
    fn a_scene_sent_as_a_json_string_is_read_as_that_json() {
        let tree = json!({"id": "root", "type": "text", "props": {"text": "Hi"}});
        assert_eq!(*unstring(&json!(tree.to_string())), tree);
        let ops = json!([{"op": "remove", "id": "a"}]);
        assert_eq!(*unstring(&json!(format!(" {ops} "))), ops);
        // Anything else is left as it came, for the scene check to refuse.
        for v in [
            json!("hello"),
            json!("\"quoted\""),
            json!("42"),
            json!(7),
            tree,
        ] {
            assert_eq!(*unstring(&v), v);
        }
    }
}
