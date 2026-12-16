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

//! Keeping a request inside the model's context window (16k tokens for the
//! local model). Estimates only: ~3 characters per token is conservative
//! for French and English with these tokenizers, and the provider's actual
//! count (`usage.input_tokens`) is not needed to stay safe.
//!
//! Rules, in order, until the request fits:
//! 1. A tool result is never longer than [`MAX_TOOL_RESULT_CHARS`] (cut
//!    when it is stored).
//! 2. The oldest whole turns are dropped (a turn starts at a user message,
//!    so a tool call is never separated from its result). The system prompt
//!    and the current turn are never dropped.
//! 3. Tool results of the current turn are cut to [`SHRUNK_TOOL_RESULT_CHARS`].

use crate::message::Message;

pub const CHARS_PER_TOKEN: usize = 3;
pub const MAX_TOOL_RESULT_CHARS: usize = 6_000;
pub const SHRUNK_TOOL_RESULT_CHARS: usize = 1_200;
/// Per-message overhead of chat templates.
const MESSAGE_OVERHEAD: usize = 8;

pub fn estimate_tokens(chars: usize) -> usize {
    chars.div_ceil(CHARS_PER_TOKEN)
}

pub fn message_tokens(m: &Message) -> usize {
    estimate_tokens(m.weight_chars()) + MESSAGE_OVERHEAD
}

/// Cuts a tool result to `max` characters, saying so.
/// Longest result kept for tool `name`: a page read by `web_fetch` gets
/// more room (its text is already cut to `web::extract::TEXT_BUDGET_CHARS`).
pub fn max_result_chars(name: &str) -> usize {
    if name == crate::web::FETCH_TOOL {
        MAX_WEB_PAGE_CHARS
    } else {
        MAX_TOOL_RESULT_CHARS
    }
}

/// A `web_fetch` result: the page text and its JSON framing.
pub const MAX_WEB_PAGE_CHARS: usize = 10_000;

pub fn cut_tool_result(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push_str("\n[… result truncated]");
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fitted {
    pub messages: Vec<Message>,
    /// Whole turns left out, oldest first.
    pub dropped_turns: usize,
    /// Tool results of the current turn that were cut.
    pub shrunk_results: usize,
    pub estimated_tokens: usize,
}

/// The messages to send so that `fixed_tokens` (system prompt and tool
/// schemas) plus history stay within `budget_tokens`.
pub fn fit(messages: &[Message], fixed_tokens: usize, budget_tokens: usize) -> Fitted {
    let current = messages.iter().rposition(Message::is_user).unwrap_or(0);
    // Turn starts before the current one.
    let starts: Vec<usize> = messages[..current]
        .iter()
        .enumerate()
        .filter(|(_, m)| m.is_user())
        .map(|(i, _)| i)
        .collect();
    let total = |ms: &[Message]| fixed_tokens + ms.iter().map(message_tokens).sum::<usize>();
    let mut from = 0usize;
    let mut dropped = 0usize;
    // Messages before the first user message (none in practice) go first.
    let mut candidates = starts
        .iter()
        .skip_while(|s| **s == 0)
        .copied()
        .chain(std::iter::once(current));
    while total(&messages[from..]) > budget_tokens && from < current {
        match candidates.next() {
            Some(next) => {
                from = next;
                dropped += 1;
            }
            None => break,
        }
    }
    let mut kept: Vec<Message> = messages[from..].to_vec();
    let mut shrunk = 0usize;
    if total(&kept) > budget_tokens {
        let turn_at = kept.iter().rposition(Message::is_user).unwrap_or(0);
        for m in kept[turn_at..].iter_mut() {
            if let Message::Tool { content, .. } = m
                && content.chars().count() > SHRUNK_TOOL_RESULT_CHARS
            {
                *content = cut_tool_result(content, SHRUNK_TOOL_RESULT_CHARS);
                shrunk += 1;
            }
        }
    }
    let estimated_tokens = total(&kept);
    Fitted {
        messages: kept,
        dropped_turns: dropped,
        shrunk_results: shrunk,
        estimated_tokens,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::ToolCall;

    fn turn(user: &str, tool_chars: usize, answer: &str) -> Vec<Message> {
        vec![
            Message::user(user),
            Message::Assistant {
                text: String::new(),
                tool_calls: vec![ToolCall {
                    id: format!("c-{user}"),
                    name: "transcribe_file".into(),
                    arguments: "{}".into(),
                }],
                raw: None,
            },
            Message::Tool {
                call_id: format!("c-{user}"),
                name: "transcribe_file".into(),
                content: "x".repeat(tool_chars),
                is_error: false,
            },
            Message::Assistant {
                text: answer.into(),
                tool_calls: vec![],
                raw: None,
            },
        ]
    }

    #[test]
    fn everything_fits() {
        let ms: Vec<Message> = [turn("a", 100, "ok"), turn("b", 100, "ok")].concat();
        let f = fit(&ms, 1000, 16_000);
        assert_eq!(
            (f.messages.len(), f.dropped_turns, f.shrunk_results),
            (8, 0, 0)
        );
    }

    #[test]
    fn oldest_turns_go_first_and_pairs_stay_together() {
        let mut ms: Vec<Message> = Vec::new();
        for i in 0..6 {
            ms.extend(turn(&format!("u{i}"), 5_000, "ok"));
        }
        ms.push(Message::user("now"));
        // ~1700 tokens per old turn; room for about three of them.
        let f = fit(&ms, 1_100, 7_000);
        assert!(f.dropped_turns >= 3, "{}", f.dropped_turns);
        assert!(f.estimated_tokens <= 7_000);
        assert!(f.messages[0].is_user(), "starts on a turn boundary");
        assert_eq!(f.messages.last(), ms.last());
        // Every kept tool result still follows its call.
        for (i, m) in f.messages.iter().enumerate() {
            if let Message::Tool { call_id, .. } = m {
                let has_call = f.messages[..i].iter().any(|p| matches!(p,
                    Message::Assistant { tool_calls, .. } if tool_calls.iter().any(|c| &c.id == call_id)));
                assert!(has_call);
            }
        }
    }

    #[test]
    fn the_current_turn_is_never_dropped_but_its_results_shrink() {
        let ms: Vec<Message> = [turn("old", 100, "ok"), turn("now", 40_000, "")].concat();
        let f = fit(&ms, 1_100, 4_000);
        assert_eq!(f.dropped_turns, 1);
        assert_eq!(f.shrunk_results, 1);
        assert!(f.messages[0] == Message::user("now"));
        let Message::Tool { content, .. } = &f.messages[2] else {
            panic!()
        };
        assert!(content.ends_with("[… result truncated]"));
        assert!(content.chars().count() < 1_300);
    }

    #[test]
    fn cut_results() {
        assert_eq!(cut_tool_result("abc", 10), "abc");
        assert!(cut_tool_result(&"é".repeat(20), 10).starts_with(&"é".repeat(10)));
    }
}
