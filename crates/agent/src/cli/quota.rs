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

//! Non-interactive quota inspection for CLI brains.
//!
//! - **Antigravity CLI (`agy`)**: exposes a non-interactive `agy usage`
//!   subcommand reporting per-model-family 5-hour and weekly remaining
//!   percentages. [`check_agy_usage`] runs it with a short timeout and
//!   [`parse_agy_usage`] parses its text or JSON output.
//! - **Codex (`codex`)**: has no standalone non-interactive usage CLI command
//!   (`/status` and `/usage` are interactive TUI commands and are never run).
//!   While `codex app-server` runs, it emits `account/rateLimits/updated`
//!   JSON-RPC notifications; [`parse_codex_rate_limits`] extracts remaining
//!   percentages from those live frames.
//! - **Claude Code (`claude`)**: has no standalone non-interactive usage CLI
//!   command (`/usage` is interactive TUI only). During non-interactive
//!   `stream-json` runs, it emits `rate_limit_event` frames;
//!   [`parse_claude_rate_limit_event`] reads any reported status/utilization.
//!
//! When a CLI exposes no reliable non-interactive data, these helpers return
//! `None` so the UI never displays invented numbers. No secrets or credential
//! files are ever read or parsed.

use cs_server::quota::{QuotaSnapshot, QuotaWindow};
use serde_json::Value;
use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::process::{Spawn, output};
use super::{CliKind, command};

const USAGE_TIMEOUT: Duration = Duration::from_secs(10);
const USAGE_MAX_BYTES: usize = 256 * 1024;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Runs `agy usage` non-interactively and parses its remaining quota snapshot.
/// Returns `None` if the command fails, times out, or emits no recognizable
/// quota percentages (nothing is invented).
pub async fn check_agy_usage(
    program: &Path,
    home: &Path,
    cwd: &Path,
    env: &(dyn Fn(&str) -> Option<OsString> + Send + Sync),
) -> Option<QuotaSnapshot> {
    let spawn = Spawn {
        program: program.to_path_buf(),
        args: vec![OsString::from("usage")],
        env: command::environment(CliKind::Agy, program, home, env, None),
        cwd: cwd.to_path_buf(),
        stdin: None,
    };
    let (code, stdout, _) = output(&spawn, USAGE_TIMEOUT, USAGE_MAX_BYTES).await.ok()?;
    if code != Some(0) {
        return None;
    }
    parse_agy_usage(&stdout, now_ms())
}

/// Parses `agy usage` output (either structured JSON or plain text lines/tables)
/// into a [`QuotaSnapshot`]. Returns `None` when no valid percentages are found.
pub fn parse_agy_usage(text: &str, checked_at: u64) -> Option<QuotaSnapshot> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && let Ok(val) = serde_json::from_str::<Value>(trimmed)
        && let Some(snap) = parse_agy_json(&val, checked_at)
    {
        return Some(snap);
    }
    parse_agy_text(trimmed, checked_at)
}

fn clamp_pct(v: f64) -> Option<u8> {
    if !v.is_finite() || !(0.0..=100.0).contains(&v) {
        return None;
    }
    Some(v.round() as u8)
}

fn window_kind(label: &str) -> &'static str {
    let l = label.to_ascii_lowercase();
    if l.contains("5h")
        || l.contains("5-h")
        || l.contains("5 h")
        || l.contains("five")
        || l.contains("session")
        || l.contains("short")
    {
        "five_hour"
    } else if l.contains("week") || l.contains("7d") || l.contains("7-d") || l.contains("7 d") {
        "weekly"
    } else {
        "other"
    }
}

fn parse_agy_json(val: &Value, checked_at: u64) -> Option<QuotaSnapshot> {
    let items: &[Value] = if let Some(arr) = val.as_array() {
        arr
    } else {
        val.get("quotas")
            .or_else(|| val.get("models"))
            .or_else(|| val.get("families"))
            .and_then(Value::as_array)?
    };

    let mut windows = Vec::new();
    for item in items {
        let family = item
            .get("family")
            .or_else(|| item.get("model"))
            .or_else(|| item.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let resets = item
            .get("resetsAt")
            .or_else(|| item.get("resets_at"))
            .and_then(Value::as_str)
            .map(String::from);

        // Explicit 5h / weekly fields on one family object.
        if let Some(pct) = item
            .get("fiveHourRemainingPct")
            .or_else(|| item.get("five_hour_remaining_pct"))
            .and_then(Value::as_f64)
            .and_then(clamp_pct)
        {
            windows.push(QuotaWindow {
                family: family.clone(),
                window: "five_hour".into(),
                remaining_pct: pct,
                resets_at: resets.clone(),
            });
        }
        if let Some(pct) = item
            .get("weeklyRemainingPct")
            .or_else(|| item.get("weekly_remaining_pct"))
            .and_then(Value::as_f64)
            .and_then(clamp_pct)
        {
            windows.push(QuotaWindow {
                family: family.clone(),
                window: "weekly".into(),
                remaining_pct: pct,
                resets_at: resets.clone(),
            });
        }

        // Generic single-window item: `{family?, window, remainingPct | usedPct}`.
        let remaining = item
            .get("remainingPct")
            .or_else(|| item.get("remaining_pct"))
            .or_else(|| item.get("remainingPercent"))
            .and_then(Value::as_f64)
            .and_then(clamp_pct)
            .or_else(|| {
                item.get("usedPct")
                    .or_else(|| item.get("used_pct"))
                    .or_else(|| item.get("usedPercent"))
                    .and_then(Value::as_f64)
                    .and_then(clamp_pct)
                    .map(|u| 100u8.saturating_sub(u))
            });
        if let Some(pct) = remaining {
            let win = item
                .get("window")
                .or_else(|| item.get("period"))
                .and_then(Value::as_str)
                .map(window_kind)
                .unwrap_or("other");
            windows.push(QuotaWindow {
                family,
                window: win.into(),
                remaining_pct: pct,
                resets_at: resets,
            });
        }
    }

    if windows.is_empty() {
        return None;
    }
    Some(QuotaSnapshot::from_windows(
        "agy-cli", windows, false, checked_at,
    ))
}

/// Extracts all `(byte_start, byte_end, percentage)` occurrences in `line`.
fn find_percentages(line: &str) -> Vec<(usize, usize, u8)> {
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let mut end = i;
            while end > 0 && bytes[end - 1] == b' ' {
                end -= 1;
            }
            let mut start = end;
            let mut seen_dot = false;
            while start > 0 {
                let b = bytes[start - 1];
                if b.is_ascii_digit() {
                    start -= 1;
                } else if b == b'.' && !seen_dot {
                    seen_dot = true;
                    start -= 1;
                } else {
                    break;
                }
            }
            if start < end
                && let Ok(num) = line[start..end].parse::<f64>()
                && let Some(pct) = clamp_pct(num)
            {
                out.push((start, i + 1, pct));
            }
        }
        i += 1;
    }
    out
}

fn clean_family(raw: &str) -> Option<String> {
    let cleaned = raw
        .trim()
        .trim_matches(|c: char| {
            matches!(c, '|' | ':' | '-' | '·' | '[' | ']' | '█' | '░' | '▓' | '▒')
        })
        .trim();
    if cleaned.is_empty() {
        return None;
    }
    let lower = cleaned.to_ascii_lowercase();
    // Skip pure window labels or table headings, keep actual model/family names.
    if matches!(
        lower.as_str(),
        "5h" | "5-hour"
            | "5 hour"
            | "five-hour"
            | "five hour"
            | "weekly"
            | "week"
            | "7d"
            | "7-day"
            | "remaining"
            | "left"
            | "used"
            | "quota"
            | "usage"
            | "model"
            | "model family"
            | "family"
    ) {
        return None;
    }
    cleaned
        .chars()
        .any(char::is_alphabetic)
        .then(|| cleaned.chars().take(64).collect())
}

fn parse_agy_text(text: &str, checked_at: u64) -> Option<QuotaSnapshot> {
    let mut windows = Vec::new();
    let mut current_family: Option<String> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line
                .chars()
                .all(|c| matches!(c, '-' | '=' | '─' | '═' | '+' | '|' | ' '))
        {
            continue;
        }
        let pcts = find_percentages(line);
        if pcts.is_empty() {
            // A non-indented header line with letters may name the model family
            // for indented window lines that follow.
            if !raw_line.starts_with(' ')
                && !raw_line.starts_with('\t')
                && let Some(fam) = clean_family(line)
            {
                current_family = Some(fam);
            }
            continue;
        }

        // Derive a family name from text before the first percentage/window keyword.
        let prefix = &line[..pcts[0].0];
        let family_prefix = prefix
            .split('|')
            .next()
            .unwrap_or(prefix)
            .split("  ")
            .next()
            .unwrap_or(prefix);
        // Strip trailing window hint from the family prefix (e.g. "Gemini 4 Pro 5h:").
        let fam_trimmed = strip_trailing_window_hint(family_prefix);
        let line_family = clean_family(fam_trimmed).or_else(|| current_family.clone());

        let mut prev_end = 0usize;
        for (idx, &(start, end, raw_pct)) in pcts.iter().enumerate() {
            let before = &line[prev_end..start];
            let next_start = pcts.get(idx + 1).map_or(line.len(), |p| p.0);
            let after = &line[end..next_start];
            let context = format!("{before} {after}");
            let lower_ctx = context.to_ascii_lowercase();

            let is_used = lower_ctx.contains("used")
                && !lower_ctx.contains("remaining")
                && !lower_ctx.contains("left");
            let remaining_pct = if is_used {
                100u8.saturating_sub(raw_pct)
            } else {
                raw_pct
            };
            let win = window_kind(&context);
            windows.push(QuotaWindow {
                family: line_family.clone(),
                window: win.into(),
                remaining_pct,
                resets_at: None,
            });
            prev_end = end;
        }
    }

    if windows.is_empty() {
        return None;
    }
    Some(QuotaSnapshot::from_windows(
        "agy-cli", windows, false, checked_at,
    ))
}

fn strip_trailing_window_hint(s: &str) -> &str {
    let trimmed = s.trim_end_matches([' ', ':', '|', '-']);
    let lower = trimmed.to_ascii_lowercase();
    for suffix in [
        "five-hour",
        "five hour",
        "5-hour",
        "5 hour",
        "5h",
        "weekly",
        "7-day",
        "7 day",
        "7d",
        "remaining",
        "left",
        "used",
    ] {
        if let Some(rest) = lower.strip_suffix(suffix) {
            return trimmed[..rest.len()].trim_end_matches([' ', ':', '|', '-', '(', '[']);
        }
    }
    trimmed
}

/// Parses a `codex app-server` `account/rateLimits/updated` notification or
/// `account/rateLimits/read` response into a [`QuotaSnapshot`].
pub fn parse_codex_rate_limits(msg: &Value, checked_at: u64) -> Option<QuotaSnapshot> {
    let limits = msg
        .pointer("/params/rateLimits")
        .or_else(|| msg.pointer("/result/rateLimits"))?;
    let mut windows = Vec::new();
    for (slot, default_window) in [("primary", "five_hour"), ("secondary", "weekly")] {
        let Some(entry) = limits.get(slot) else {
            continue;
        };
        let Some(used) = entry
            .get("usedPercent")
            .or_else(|| entry.get("used_percent"))
            .and_then(Value::as_f64)
            .and_then(clamp_pct)
        else {
            continue;
        };
        let remaining_pct = 100u8.saturating_sub(used);
        let window = match entry
            .get("windowDurationMins")
            .or_else(|| entry.get("window_duration_mins"))
            .and_then(Value::as_u64)
        {
            Some(m) if m <= 360 => "five_hour",
            Some(m) if m >= 24 * 60 => "weekly",
            _ => default_window,
        };
        let resets_at = entry
            .get("resetsAt")
            .or_else(|| entry.get("resets_at"))
            .and_then(|v| {
                v.as_str()
                    .map(String::from)
                    .or_else(|| v.as_i64().map(|n| n.to_string()))
            });
        windows.push(QuotaWindow {
            family: None,
            window: window.into(),
            remaining_pct,
            resets_at,
        });
    }
    if windows.is_empty() {
        return None;
    }
    Some(QuotaSnapshot::from_windows(
        "codex-cli",
        windows,
        false,
        checked_at,
    ))
}

/// Parses a Claude Code `stream-json` `rate_limit_event` frame into a
/// [`QuotaSnapshot`]. Returns `None` for non-`rate_limit_event` frames or
/// ordinary `"allowed"` frames that carry no numeric utilization/remaining data.
pub fn parse_claude_rate_limit_event(msg: &Value, checked_at: u64) -> Option<QuotaSnapshot> {
    if msg.get("type").and_then(Value::as_str) != Some("rate_limit_event") {
        return None;
    }
    let info = msg.get("rate_limit_info")?;
    let status = info
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let kind = info
        .get("rateLimitType")
        .or_else(|| info.get("rate_limit_type"))
        .and_then(Value::as_str)
        .map(window_kind)
        .unwrap_or("other");
    let resets_at = info
        .get("resetsAt")
        .or_else(|| info.get("resets_at"))
        .and_then(|v| {
            v.as_str()
                .map(String::from)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        });

    let remaining_pct = info
        .get("remainingPercent")
        .or_else(|| info.get("remaining_percent"))
        .and_then(Value::as_f64)
        .and_then(clamp_pct)
        .or_else(|| {
            info.get("utilization")
                .and_then(Value::as_f64)
                .and_then(|u| {
                    // Claude utilization may be reported as 0.0..=1.0 or 0..=100.
                    let used = if (0.0..=1.0).contains(&u) {
                        u * 100.0
                    } else {
                        u
                    };
                    clamp_pct(used).map(|pct| 100u8.saturating_sub(pct))
                })
        })
        .or_else(|| (status == "rejected").then_some(0));

    let flagged_low = matches!(status, "allowed_warning" | "rejected");
    let mut windows = Vec::new();
    if let Some(pct) = remaining_pct {
        windows.push(QuotaWindow {
            family: None,
            window: kind.into(),
            remaining_pct: pct,
            resets_at,
        });
    }
    if windows.is_empty() && !flagged_low {
        return None;
    }
    Some(QuotaSnapshot::from_windows(
        "claude-cli",
        windows,
        flagged_low,
        checked_at,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_agy_usage_table_fixture_with_low_quota() {
        let fixture = "\
Model Family         5-hour         Weekly
------------------------------------------------
Gemini 4 Pro         8% remaining   42% remaining
Gemini 4 Flash       95% remaining  88% remaining
";
        let snap = parse_agy_usage(fixture, 1234).expect("parsed snapshot");
        assert_eq!(snap.provider, "agy-cli");
        assert_eq!(snap.min_remaining_pct, Some(8));
        assert!(snap.low);
        assert_eq!(snap.windows.len(), 4);
        assert_eq!(snap.windows[0].family.as_deref(), Some("Gemini 4 Pro"));
        assert_eq!(snap.windows[0].remaining_pct, 8);
        assert_eq!(snap.windows[2].family.as_deref(), Some("Gemini 4 Flash"));
        assert_eq!(snap.windows[2].remaining_pct, 95);
    }

    #[test]
    fn parses_agy_usage_multiline_and_json_fixtures() {
        let multiline = "\
Gemini 4 Neon
  5-hour: 65% left
  Weekly: 5% left
";
        let snap = parse_agy_usage(multiline, 2000).expect("multiline parsed");
        assert_eq!(snap.windows.len(), 2);
        assert_eq!(snap.windows[0].family.as_deref(), Some("Gemini 4 Neon"));
        assert_eq!(snap.windows[0].window, "five_hour");
        assert_eq!(snap.windows[0].remaining_pct, 65);
        assert_eq!(snap.windows[1].window, "weekly");
        assert_eq!(snap.windows[1].remaining_pct, 5);
        assert!(snap.low);

        let json_out = r#"{
            "quotas": [
                {"family": "Gemini 4 Pro", "fiveHourRemainingPct": 72, "weeklyRemainingPct": 50}
            ]
        }"#;
        let snap = parse_agy_usage(json_out, 3000).expect("json parsed");
        assert_eq!(snap.min_remaining_pct, Some(50));
        assert!(!snap.low);
        assert_eq!(snap.windows.len(), 2);
    }

    #[test]
    fn agy_usage_returns_none_for_empty_or_unparseable_output() {
        assert!(parse_agy_usage("", 100).is_none());
        assert!(parse_agy_usage("No usage information available", 100).is_none());
    }

    #[test]
    fn parses_codex_app_server_rate_limits_fixture() {
        let msg = json!({
            "jsonrpc": "2.0",
            "method": "account/rateLimits/updated",
            "params": {
                "rateLimits": {
                    "primary": { "usedPercent": 93, "windowDurationMins": 300, "resetsAt": 1765000000 },
                    "secondary": { "usedPercent": 40, "windowDurationMins": 10080, "resetsAt": 1765500000 }
                }
            }
        });
        let snap = parse_codex_rate_limits(&msg, 4000).expect("codex rate limits");
        assert_eq!(snap.provider, "codex-cli");
        assert_eq!(snap.min_remaining_pct, Some(7));
        assert!(snap.low);
        assert_eq!(snap.windows[0].window, "five_hour");
        assert_eq!(snap.windows[0].remaining_pct, 7);
        assert_eq!(snap.windows[1].window, "weekly");
        assert_eq!(snap.windows[1].remaining_pct, 60);
    }

    #[test]
    fn parses_claude_stream_rate_limit_event_fixtures() {
        let warning = json!({
            "type": "rate_limit_event",
            "rate_limit_info": {
                "status": "allowed_warning",
                "rateLimitType": "five_hour",
                "utilization": 0.94,
                "resetsAt": 1765000000
            }
        });
        let snap = parse_claude_rate_limit_event(&warning, 5000).expect("warning parsed");
        assert_eq!(snap.provider, "claude-cli");
        assert_eq!(snap.min_remaining_pct, Some(6));
        assert!(snap.low);
        assert_eq!(snap.windows[0].window, "five_hour");

        let rejected = json!({
            "type": "rate_limit_event",
            "rate_limit_info": {
                "status": "rejected",
                "rateLimitType": "weekly"
            }
        });
        let snap = parse_claude_rate_limit_event(&rejected, 5001).expect("rejected parsed");
        assert_eq!(snap.min_remaining_pct, Some(0));
        assert!(snap.low);

        // Plain allowed event with no numeric data returns None (nothing invented).
        let ok_no_nums = json!({
            "type": "rate_limit_event",
            "rate_limit_info": { "status": "allowed" }
        });
        assert!(parse_claude_rate_limit_event(&ok_no_nums, 5002).is_none());
    }
}
