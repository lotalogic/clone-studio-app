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

//! Remaining-quota snapshots for CLI brains, obtained only from reliable
//! non-interactive sources (never invented, never scraped from secrets or
//! interactive TUIs).
//!
//! When a provider offers a non-interactive usage query (e.g. `agy usage`) or
//! emits structured rate-limit notifications during a run (`codex app-server`
//! `account/rateLimits/updated`, Claude Code `stream-json` `rate_limit_event`),
//! the host records a [`QuotaSnapshot`]. Below [`LOW_QUOTA_THRESHOLD_PCT`]
//! (10 %), the project workflow and UI warn the user in their language and
//! suggest switching provider.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::RwLock;

/// Remaining percentage below which the app warns the user and suggests
/// switching to another provider.
pub const LOW_QUOTA_THRESHOLD_PCT: u8 = 10;

/// One quota window reported by a vendor CLI (e.g. 5-hour or weekly).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaWindow {
    /// Model family or scope label when reported per family (e.g. "Gemini 4 Pro").
    #[serde(default)]
    pub family: Option<String>,
    /// Window identifier: `"five_hour"`, `"weekly"`, or `"other"`.
    pub window: String,
    /// Remaining capacity percentage (`0..=100`).
    pub remaining_pct: u8,
    /// Optional reset description or timestamp as reported (never a secret).
    #[serde(default)]
    pub resets_at: Option<String>,
}

/// Snapshot of a CLI provider's remaining quota from a non-interactive check
/// or live worker stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaSnapshot {
    pub provider: String,
    /// Observed remaining-capacity windows (may be empty only when the vendor
    /// signalled a warning/rejection without numeric percentages).
    #[serde(default)]
    pub windows: Vec<QuotaWindow>,
    /// Lowest remaining percentage across `windows`, when numeric windows exist.
    #[serde(default)]
    pub min_remaining_pct: Option<u8>,
    /// True when `min_remaining_pct < LOW_QUOTA_THRESHOLD_PCT` or the vendor
    /// explicitly reported a rate-limit warning or rejection.
    #[serde(default)]
    pub low: bool,
    /// Unix milliseconds when this snapshot was captured.
    pub checked_at: u64,
}

impl QuotaSnapshot {
    /// Builds a snapshot from parsed windows, computing `min_remaining_pct`
    /// and `low` against [`LOW_QUOTA_THRESHOLD_PCT`].
    pub fn from_windows(
        provider: impl Into<String>,
        windows: Vec<QuotaWindow>,
        flagged_low: bool,
        checked_at: u64,
    ) -> Self {
        let min_remaining_pct = windows.iter().map(|w| w.remaining_pct).min();
        let low = flagged_low || min_remaining_pct.is_some_and(|pct| pct < LOW_QUOTA_THRESHOLD_PCT);
        Self {
            provider: provider.into(),
            windows,
            min_remaining_pct,
            low,
            checked_at,
        }
    }
}

/// Shared in-memory cache of the latest observed quota snapshots per provider.
#[derive(Debug, Default)]
pub struct QuotaStore {
    by_provider: RwLock<HashMap<String, QuotaSnapshot>>,
}

impl QuotaStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&self, snap: QuotaSnapshot) {
        if let Ok(mut guard) = self.by_provider.write() {
            guard.insert(snap.provider.clone(), snap);
        }
    }

    pub fn get(&self, provider: &str) -> Option<QuotaSnapshot> {
        self.by_provider
            .read()
            .ok()
            .and_then(|guard| guard.get(provider).cloned())
    }

    pub fn all(&self) -> HashMap<String, QuotaSnapshot> {
        self.by_provider
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_minimum_and_low_threshold() {
        let ok = QuotaSnapshot::from_windows(
            "agy-cli",
            vec![
                QuotaWindow {
                    family: Some("Gemini 4 Pro".into()),
                    window: "five_hour".into(),
                    remaining_pct: 45,
                    resets_at: None,
                },
                QuotaWindow {
                    family: Some("Gemini 4 Pro".into()),
                    window: "weekly".into(),
                    remaining_pct: 10,
                    resets_at: None,
                },
            ],
            false,
            1000,
        );
        assert_eq!(ok.min_remaining_pct, Some(10));
        assert!(!ok.low);

        let low = QuotaSnapshot::from_windows(
            "agy-cli",
            vec![QuotaWindow {
                family: Some("Gemini 4 Pro".into()),
                window: "five_hour".into(),
                remaining_pct: 9,
                resets_at: None,
            }],
            false,
            2000,
        );
        assert_eq!(low.min_remaining_pct, Some(9));
        assert!(low.low);

        let flagged = QuotaSnapshot::from_windows("claude-cli", vec![], true, 3000);
        assert_eq!(flagged.min_remaining_pct, None);
        assert!(flagged.low);
    }

    #[test]
    fn store_updates_and_returns_snapshots() {
        let store = QuotaStore::new();
        assert!(store.get("agy-cli").is_none());
        let snap = QuotaSnapshot::from_windows(
            "agy-cli",
            vec![QuotaWindow {
                family: None,
                window: "weekly".into(),
                remaining_pct: 7,
                resets_at: None,
            }],
            false,
            500,
        );
        store.update(snap.clone());
        assert_eq!(store.get("agy-cli"), Some(snap));
        assert_eq!(store.all().len(), 1);
    }
}
