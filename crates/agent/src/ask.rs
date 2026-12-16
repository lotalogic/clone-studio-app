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

//! A one-off question to a provider (`ask_brain`): one request, no tools,
//! no web, no app context, a neutral instruction. The provider is built by
//! the host for this request only; the assistant's own provider,
//! conversation and settings are not touched.

use crate::message::Message;
use crate::provider::{ChatProvider, ChatRequest, ProviderError};
use cs_server::workflows::ask_brain::Exchange;
use tokio_util::sync::CancellationToken;

/// The longest answer asked for.
pub const MAX_OUTPUT_TOKENS: u32 = 8_192;
/// Tries of a request that failed before any output, when the failure may
/// pass (busy, unreachable).
const TRIES: u32 = 2;

/// The messages of one request: the earlier exchanges of the page, then
/// the question.
pub fn messages(thread: &[Exchange], question: &str) -> Vec<Message> {
    let mut m = Vec::with_capacity(thread.len() * 2 + 1);
    for e in thread {
        m.push(Message::user(e.question.clone()));
        m.push(Message::Assistant {
            text: e.answer.clone(),
            tool_calls: Vec::new(),
            raw: None,
        });
    }
    m.push(Message::user(question.to_string()));
    m
}

/// Asks `provider` once; its answer's text (Markdown), never empty.
pub async fn ask_once(
    provider: &dyn ChatProvider,
    system: &str,
    thread: &[Exchange],
    question: &str,
    cancel: &CancellationToken,
) -> Result<String, ProviderError> {
    let messages = messages(thread, question);
    let request = ChatRequest {
        system,
        messages: &messages,
        tools: &[],
        max_output_tokens: MAX_OUTPUT_TOKENS,
        web: false,
    };
    let mut tries = 0;
    loop {
        tries += 1;
        match provider.complete(&request, &|_| {}, cancel).await {
            Ok(r) if r.text.trim().is_empty() => {
                return Err(ProviderError::Protocol("empty answer".into()));
            }
            Ok(r) => return Ok(r.text),
            Err(e) if e.retryable() && tries < TRIES && !cancel.is_cancelled() => {
                log::info!("ask_once: retrying after {}", e.kind());
                tokio::select! {
                    () = cancel.cancelled() => return Err(ProviderError::Cancelled),
                    () = tokio::time::sleep(std::time::Duration::from_secs(2)) => {}
                }
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thread_comes_before_the_question() {
        let t = [Exchange {
            question: "q1".into(),
            answer: "a1".into(),
        }];
        let m = messages(&t, "q2");
        assert_eq!(m.len(), 3);
        assert!(matches!(&m[0], Message::User { text, .. } if text == "q1"));
        assert!(
            matches!(&m[1], Message::Assistant { text, tool_calls, .. } if text == "a1" && tool_calls.is_empty())
        );
        assert!(matches!(&m[2], Message::User { text, .. } if text == "q2"));
    }
}
