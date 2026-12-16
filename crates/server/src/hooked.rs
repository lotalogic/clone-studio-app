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

//! The same tools, served with a hook around every call: for the private
//! MCP instance the in-app assistant gives to a delegated agent (a vendor
//! CLI such as Claude Code or Codex, which runs its own loop and reaches
//! Clone Studio only through MCP).
//!
//! The hook does not change what a tool does or which tools exist (still
//! exactly [`crate::TOOL_NAMES`], through [`Tools::run`]); it lets the host
//! refuse a call outside a turn, cancel it with the turn, keep the speak-once
//! rule (wait for the assistant's own speech before `speak`, `listen`,
//! `stop_speaking`), and show the call in the conversation.

use async_trait::async_trait;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, JsonObject, ListToolsResult, PaginatedRequestParams,
    ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::tools::{ToolOutput, Tools};

/// A tool call about to run, as a future the hook may run, wrap or drop.
pub type ToolRun<'a> = Pin<Box<dyn Future<Output = ToolOutput> + Send + 'a>>;

/// Wraps every call of a [`HookedTools`] server.
#[async_trait]
pub trait ToolHook: Send + Sync {
    /// Runs (or refuses) the call `name` with `args`. `run` is the tool
    /// itself; not awaiting it means the tool does not run.
    async fn around(&self, name: &str, args: &JsonObject, run: ToolRun<'_>) -> ToolOutput;
}

/// An MCP handler: [`Tools`] with a [`ToolHook`] around each call.
#[derive(Clone)]
pub struct HookedTools {
    tools: Tools,
    hook: Arc<dyn ToolHook>,
}

impl HookedTools {
    pub fn new(tools: Tools, hook: Arc<dyn ToolHook>) -> Self {
        Self { tools, hook }
    }

    /// Runs `name` through the hook; for tests and the MCP handler.
    pub async fn call(&self, name: &str, args: Option<JsonObject>) -> ToolOutput {
        let names = self.tools.pseudonyms().cloned();
        let args = args.unwrap_or_default();
        // Pseudonyms the CLI's model wrote stand for names: restored before
        // the hook (which shows the call) and the tool see them.
        let args = match &names {
            Some(n) => crate::pseudonyms::inbound_args(n, &args),
            None => args,
        };
        let tools = self.tools.clone();
        let owned = (name.to_string(), args.clone());
        let run: ToolRun<'_> = Box::pin(async move {
            let (name, args) = owned;
            match tools.run(&name, Some(args)).await {
                Ok(o) => o,
                Err(e) => ToolOutput {
                    is_error: true,
                    summary: format!("Error (invalid): {e}"),
                    structured: None,
                },
            }
        });
        let out = self.hook.around(name, &args, run).await;
        match &names {
            Some(n) => crate::pseudonyms::outbound_output(n, out),
            None => out,
        }
    }
}

impl ServerHandler for HookedTools {
    fn get_info(&self) -> ServerConfig {
        self.tools.get_info()
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        self.tools.list_tools(request, context).await
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if !crate::TOOL_NAMES.contains(&request.name.as_ref()) {
            return Err(ErrorData::invalid_params(
                format!("Unknown tool: {:?}", request.name),
                None,
            ));
        }
        let out = self.call(&request.name, request.arguments).await;
        Ok(rmcp::model::CallToolResult::from(out).into())
    }
}
