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

//! Clone Studio's local API: an MCP server (Model Context Protocol, over the
//! Streamable HTTP transport) on 127.0.0.1, through which local agents
//! speak with the user's cloned voices, transcribe speech, and *ask* the
//! user to clone a voice.
//!
//! - [`studio`]: what the server needs from its host, as traits
//!   ([`Studio`] for the engine, [`HostAudio`] for the speakers and the
//!   microphone). No Tauri, no cs-audio: the desktop app implements them,
//!   a future web server can too.
//! - [`tools`]: the MCP tools (schemas, descriptions, dispatch).
//! - [`clone_queue`]: clone requests, which only the user can approve.
//! - [`http`]: the HTTP routes and their security checks.
//! - [`hooked`]: the same tools with a hook around each call, for the
//!   private instance the in-app assistant gives to a vendor CLI.
//! - [`audio_file`]: the validated, read-only access to audio files.
//! - [`settings`]: the self-describing settings document, its checks and
//!   permissions, and the host trait the settings tools go through.
//! - [`brains`]: the brains the in-app assistant can think with, and the
//!   switch between those the user has set up.
//! - [`model_install`]: model installs the in-app assistant asks for, which
//!   only the user can confirm.
//! - [`voice_deletion`]: deletion requests from the in-app assistant, which
//!   only the user can confirm (outside agents do not get the tool).
//! - [`stage`]: the assistant's interface in a browser page (scenes,
//!   WebSocket, approval cards on the page).
//! - [`page`]: a web page the in-app assistant shows in place of its view
//!   (the request and its limits; the host isolates the page).
//! - [`projects`]: the user's projects (a goal, the brain it runs with, the
//!   folder it works in), stored under the data root.
//! - [`reference`]: the reference of a new voice being prepared (take,
//!   video or file range, cleaning, transcript), behind a host trait.

pub mod action_history;
pub mod audio_devices;
pub mod audio_file;
pub mod brains;
pub mod channels;
pub mod clone_queue;
pub mod current;
pub mod dev_tasks;
pub mod discussion_watch;
pub mod editing;
pub mod hooked;
pub mod http;
pub mod isolation;
pub mod late;
pub mod messaging_sites;
pub mod model_entry;
pub mod model_families;
pub mod model_install;
pub mod models_tool;
pub mod os_words;
pub mod outreach;
pub mod own_messages;
pub mod owner;
pub mod page;
pub mod page_notes;
pub mod page_sense;
pub mod page_steps;
pub mod page_tabs;
pub mod projects;
pub mod pseudonyms;
pub mod quota;
pub mod range_text;
pub mod reference;
pub mod resume;
pub mod runtime_tool;
pub mod settings;
pub mod setup_stt;
pub mod speech_latency;
pub mod stage;
pub mod state_snapshot;
pub mod studio;
pub mod timing_stats;
pub mod token;
pub mod tools;
pub mod voice_deletion;
pub mod voice_model;
pub mod voice_names;
pub mod web_source;
pub mod workflows;
pub mod worktree;

pub use brains::{
    BrainChoice, BrainEntry, BrainLine, BrainLineState, BrainModel, BrainsHost, BrainsReport,
    CliCheck, CliInstall, CliInstallPlan, CliManual, CliManualOs, CliPresence, CliSignIn,
    CliSignInMethod, CliSignInView, CliSignInWay, CliStale, CliTerminalColor, CliTerminalInput,
    CliTerminalOption, CliTerminalRun, CliTerminalView, CliUnpack, OnLine, SwitchOrigin,
    SwitchOutcome,
};
pub use clone_queue::{
    AgentCloneQueue, ApprovedClone, CloneEvent, CloneQueue, CloneRequest, CloneState, Notify,
    QueueError,
};
pub use hooked::{HookedTools, ToolHook, ToolRun};
pub use http::{LocalServer, StartError, TokenCell, mcp_url, start, start_with};
pub use model_entry::{ModelEntryHost, ProposalLimits};
pub use model_install::{
    ModelInstallHost, ModelKind, ModelRemovalHost, ModelToInstall, ModelToRemove,
};
pub use models_tool::{BrainInfo, ModelFacts};
pub use page::{OpenPage, PageHost, PageOpened, PageRequest};
pub use runtime_tool::{
    ActiveTaskOut, FinishedTaskOut, GpuOut, LoadedComponentOut, MachineOut, ResidencyOut,
    RuntimeReport, SttRunOut, TurnHistory, TurnTimingOut, TurnToolOut,
};
pub use settings::{Actor, SettingsHost, View, ViewHost};
pub use state_snapshot::{
    AppStateSnapshot, BrainState, BuiltState, StageState, StateChange, StateChangeJournal,
    StateChangeKind, TtsState, VoiceRef, build_state,
};
pub use studio::{
    ApiError, ApiResult, ErrorCode, Generated, HostAudio, LoadOutcome, Recorded, Studio,
};
pub use token::generate_token;
pub use tools::{
    LONG_TOOLS, PASTE_TOOL, TOOL_NAMES, ToolOutput, ToolSpec, Tools, UI_TOOLS, UnknownTool,
    WINDOW_TOOL, WORKFLOW_TOOLS, tool_specs,
};
pub use voice_deletion::{VoiceDeletionHost, VoiceToDelete};
pub use web_source::WebSource;
