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

//! `timing_stats`: what clones and generations took on this machine, per
//! model and kind, from the engine's durable record (`cs_engine::stats`).
//! Read-only; it holds no text spoken and no voice names beyond what
//! `list_voices` gives, so only the model ids and the figures go out.
//!
//! In-app only (the assistant and the CLI brains' private MCP): the record
//! is a history of when and how much the user generated, which an outside
//! agent has no need of.

use crate::ApiError;
use cs_engine::stats::{TimingFilter, TimingKind, TimingRecord, TimingSummary, summarise};
use cs_engine::{ModelInfo, VoiceMeta};
use cs_lang::{Lang, mt, tr};
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimingStatsArgs {
    /// Only this voice model: an id or name from list_models.
    #[serde(default)]
    pub model: Option<String>,
    /// Only this voice: an id or name from list_voices.
    #[serde(default)]
    pub voice: Option<String>,
    /// Only clones ("clone") or only generations ("generate").
    #[serde(default)]
    pub kind: Option<String>,
    /// Only records on or after this date, YYYY-MM-DD (UTC).
    #[serde(default)]
    pub since: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TimingRow {
    pub model: String,
    pub model_name: String,
    /// clone or generate.
    pub kind: String,
    pub count: usize,
    pub mean_secs: f64,
    pub median_secs: f64,
    pub p90_secs: f64,
    /// Seconds of work per second of audio made (generations only).
    pub rtf: Option<f64>,
    pub audio_secs: f64,
    /// Unix seconds of the newest record.
    pub last_unix: u64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TimingStatsOut {
    /// The records that matched the filters.
    pub records: usize,
    /// One row per model and kind, the most recently used first.
    pub rows: Vec<TimingRow>,
    /// A ready `list` scene for ui_show.
    pub scene: Value,
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// "YYYY-MM-DD" as Unix seconds at its start (UTC).
pub fn parse_date(s: &str) -> Option<u64> {
    let mut it = s.trim().split('-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    if it.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) || y < 1970 {
        return None;
    }
    u64::try_from(days_from_civil(y, m, d) * 86_400).ok()
}

fn folded_eq(a: &str, b: &str) -> bool {
    cs_lang::fold(a.trim()) == cs_lang::fold(b.trim())
}

/// The filter the arguments give, models and voices named by id or name.
pub fn filter(
    a: &TimingStatsArgs,
    models: &[ModelInfo],
    voices: &[VoiceMeta],
) -> Result<TimingFilter, ApiError> {
    let model = match a.model.as_deref().filter(|s| !s.trim().is_empty()) {
        None => None,
        Some(m) => Some(
            models
                .iter()
                .find(|x| x.id.as_str() == m.trim() || folded_eq(&x.name, m))
                .map(|x| x.id.as_str().to_string())
                .ok_or_else(|| {
                    ApiError::not_found(mt!(
                        tools::timing_stats::UNKNOWN_MODEL,
                        model = format!("{m:?}")
                    ))
                })?,
        ),
    };
    let voice = match a.voice.as_deref().filter(|s| !s.trim().is_empty()) {
        None => None,
        Some(v) => Some(
            voices
                .iter()
                .find(|x| x.id == v.trim() || folded_eq(&x.name, v))
                .map(|x| x.id.clone())
                .ok_or_else(|| {
                    ApiError::not_found(mt!(
                        tools::timing_stats::UNKNOWN_VOICE,
                        voice = format!("{v:?}")
                    ))
                })?,
        ),
    };
    let kind = match a.kind.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some("clone") => Some(TimingKind::Clone),
        Some("generate") => Some(TimingKind::Generate),
        Some(_) => return Err(ApiError::invalid(mt!(tools::timing_stats::BAD_KIND))),
    };
    let since = match a.since.as_deref().filter(|s| !s.trim().is_empty()) {
        None => None,
        Some(s) => Some(
            parse_date(s).ok_or_else(|| ApiError::invalid(mt!(tools::timing_stats::BAD_SINCE)))?,
        ),
    };
    Ok(TimingFilter {
        model,
        voice,
        kind,
        since,
    })
}

/// The rows, the scene in the user's language, and the summary line.
pub fn build(
    records: &[TimingRecord],
    f: &TimingFilter,
    models: &[ModelInfo],
    lang: Lang,
) -> (String, TimingStatsOut) {
    let sums: Vec<TimingSummary> = summarise(records, f);
    let matched: usize = sums.iter().map(|s| s.count).sum();
    let name = |id: &str| {
        models
            .iter()
            .find(|m| m.id.as_str() == id)
            .map(|m| m.name.clone())
            .unwrap_or_else(|| id.to_string())
    };
    let rows: Vec<TimingRow> = sums
        .iter()
        .map(|s| TimingRow {
            model: s.model.clone(),
            model_name: name(&s.model),
            kind: s.kind.as_str().into(),
            count: s.count,
            mean_secs: s.mean_secs,
            median_secs: s.median_secs,
            p90_secs: s.p90_secs,
            rtf: s.rtf,
            audio_secs: s.audio_secs,
            last_unix: s.last_unix,
        })
        .collect();
    let dec = |x: f64| cs_lang::decimal(lang, x, 1);
    let items: Vec<Value> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let kind = if r.kind == "clone" {
                tr!(lang, timing_stats::KIND_CLONE)
            } else {
                tr!(lang, timing_stats::KIND_GENERATE)
            };
            let mut item = json!({
                "id": format!("t{i}"),
                "title": tr!(lang, timing_stats::ITEM, model = r.model_name.clone(), kind = kind),
                "subtitle": tr!(
                    lang,
                    timing_stats::LINE,
                    n = r.count,
                    median = dec(r.median_secs),
                    mean = dec(r.mean_secs),
                    p90 = dec(r.p90_secs)
                ),
            });
            if let Some(rtf) = r.rtf {
                item["meta"] = json!(tr!(
                    lang,
                    timing_stats::RTF,
                    rtf = cs_lang::decimal(lang, rtf, 2)
                ));
            }
            item
        })
        .collect();
    let scene = if items.is_empty() {
        json!({"id": "timings", "type": "text", "props": {"text": tr!(lang, timing_stats::EMPTY)}})
    } else {
        json!({"id": "timings", "type": "list",
               "props": {"title": tr!(lang, timing_stats::TITLE), "items": items}})
    };
    let summary = if rows.is_empty() {
        mt!(tools::timing_stats::NONE)
    } else {
        mt!(
            tools::timing_stats::SUMMARY,
            records = matched,
            groups = rows.len()
        )
    };
    (
        summary,
        TimingStatsOut {
            records: matched,
            rows,
            scene,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(parse_date("1970-01-01"), Some(0));
        assert_eq!(parse_date("2026-12-02"), Some(1_796_169_600));
        assert_eq!(parse_date("2000-02-29"), Some(951_782_400));
        for bad in [
            "",
            "2026-13-01",
            "2026-1",
            "yesterday",
            "1969-12-31",
            "2026-01-01-1",
        ] {
            assert_eq!(parse_date(bad), None, "{bad}");
        }
    }
}
