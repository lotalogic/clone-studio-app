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

//! Durable timings of clones and generations, to answer "how fast is each
//! model on this machine": `<root>/stats/timings.jsonl`, one JSON record per
//! line, appended (0600). No text, no names, no paths: the kind, the model
//! and voice ids, seconds, the audio's length and the text's character
//! count, the date.
//!
//! Bounded: when the file passes `MAX_BYTES` it becomes `timings.1.jsonl`
//! (the previous one dropped) and a new file starts, so at most twice that
//! is kept and the oldest records go first. Reading takes both, oldest
//! first. A line that does not parse is skipped.

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// One file's size before it rotates (about 10,000 records).
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
const FILE: &str = "timings.jsonl";
const OLD: &str = "timings.1.jsonl";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimingKind {
    /// A voice made from a recording (`clone_checked`).
    Clone,
    /// Speech generated with a voice (`generate_speech`).
    Generate,
}

impl TimingKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clone => "clone",
            Self::Generate => "generate",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimingRecord {
    pub kind: TimingKind,
    pub model: String,
    pub voice: String,
    /// The voices made from one recording share it (clones only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Wall time of the whole operation (a model load included).
    pub secs: f64,
    /// Wall time of the inference alone, when the engine reports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub infer_secs: Option<f64>,
    /// Length of the audio made (generations) or cloned from (clones).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_secs: Option<f64>,
    /// Characters of the text spoken (generations; never the text).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chars: Option<u32>,
    /// Unix seconds.
    pub unix: u64,
}

/// The append-only store. Writes are serialised by a lock; I/O is blocking.
pub struct TimingStore {
    dir: PathBuf,
    max_bytes: u64,
    lock: Mutex<()>,
}

impl TimingStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self::with_cap(dir, MAX_BYTES)
    }

    pub fn with_cap(dir: impl Into<PathBuf>, max_bytes: u64) -> Self {
        Self {
            dir: dir.into(),
            max_bytes,
            lock: Mutex::new(()),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Appends one record (blocking). A failure is logged, never raised:
    /// statistics must not fail a clone or a generation.
    pub fn record(&self, rec: &TimingRecord) {
        if let Err(e) = self.append(rec) {
            log::warn!("timings: {e}");
        }
    }

    fn append(&self, rec: &TimingRecord) -> std::io::Result<()> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        std::fs::create_dir_all(&self.dir)?;
        let path = self.dir.join(FILE);
        if std::fs::metadata(&path).is_ok_and(|m| m.len() >= self.max_bytes) {
            std::fs::rename(&path, self.dir.join(OLD))?;
        }
        let mut line = serde_json::to_vec(rec).map_err(std::io::Error::other)?;
        line.push(b'\n');
        let mut opts = std::fs::OpenOptions::new();
        opts.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        opts.open(&path)?.write_all(&line)
    }

    /// Every record kept, oldest first (blocking).
    pub fn read(&self) -> Vec<TimingRecord> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        for f in [OLD, FILE] {
            let Ok(text) = std::fs::read_to_string(self.dir.join(f)) else {
                continue;
            };
            out.extend(
                text.lines()
                    .filter_map(|l| serde_json::from_str::<TimingRecord>(l).ok()),
            );
        }
        out
    }

    /// Bytes on disk (both files).
    pub fn bytes(&self) -> u64 {
        [FILE, OLD]
            .iter()
            .filter_map(|f| std::fs::metadata(self.dir.join(f)).ok())
            .map(|m| m.len())
            .sum()
    }
}

/// Which records to aggregate.
#[derive(Debug, Clone, Default)]
pub struct TimingFilter {
    pub model: Option<String>,
    pub voice: Option<String>,
    pub kind: Option<TimingKind>,
    /// Unix seconds: records at or after it.
    pub since: Option<u64>,
}

impl TimingFilter {
    fn keeps(&self, r: &TimingRecord) -> bool {
        self.model.as_deref().is_none_or(|m| r.model == m)
            && self.voice.as_deref().is_none_or(|v| r.voice == v)
            && self.kind.is_none_or(|k| r.kind == k)
            && self.since.is_none_or(|s| r.unix >= s)
    }
}

/// One model and kind: how many, how long.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TimingSummary {
    pub model: String,
    pub kind: TimingKind,
    pub count: usize,
    pub mean_secs: f64,
    pub median_secs: f64,
    pub p90_secs: f64,
    /// Seconds of work per second of audio (the inference time when known,
    /// else the whole time), over the records with an audio length; below 1
    /// is faster than real time. Generations only.
    pub rtf: Option<f64>,
    /// Total seconds of audio made.
    pub audio_secs: f64,
    /// Unix seconds of the newest record.
    pub last_unix: u64,
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// Nearest-rank percentile of sorted values (`p` in 0..=1).
fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (p * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

/// Per model and kind, in the order each first appears among the newest
/// records (the most recently used model first).
pub fn summarise(records: &[TimingRecord], filter: &TimingFilter) -> Vec<TimingSummary> {
    let mut keys: Vec<(String, TimingKind)> = Vec::new();
    for r in records.iter().rev().filter(|r| filter.keeps(r)) {
        let k = (r.model.clone(), r.kind);
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    keys.into_iter()
        .map(|(model, kind)| {
            let rs: Vec<&TimingRecord> = records
                .iter()
                .filter(|r| filter.keeps(r) && r.model == model && r.kind == kind)
                .collect();
            let mut secs: Vec<f64> = rs.iter().map(|r| r.secs).collect();
            secs.sort_by(f64::total_cmp);
            let audio: f64 = rs.iter().filter_map(|r| r.audio_secs).sum();
            let rtf = (kind == TimingKind::Generate)
                .then(|| {
                    let (work, sound) = rs
                        .iter()
                        .filter_map(|r| {
                            r.audio_secs
                                .filter(|a| *a > 0.0)
                                .map(|a| (r.infer_secs.unwrap_or(r.secs), a))
                        })
                        .fold((0.0, 0.0), |(w, s), (x, a)| (w + x, s + a));
                    (sound > 0.0).then(|| round2(work / sound))
                })
                .flatten();
            TimingSummary {
                count: rs.len(),
                mean_secs: round2(secs.iter().sum::<f64>() / secs.len() as f64),
                median_secs: round2(percentile(&secs, 0.5)),
                p90_secs: round2(percentile(&secs, 0.9)),
                rtf,
                audio_secs: round2(audio),
                last_unix: rs.iter().map(|r| r.unix).max().unwrap_or(0),
                model,
                kind,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(
        kind: TimingKind,
        model: &str,
        secs: f64,
        audio: Option<f64>,
        unix: u64,
    ) -> TimingRecord {
        TimingRecord {
            kind,
            model: model.into(),
            voice: "v1".into(),
            group: None,
            secs,
            infer_secs: None,
            audio_secs: audio,
            chars: Some(12),
            unix,
        }
    }

    #[test]
    fn records_are_appended_private_and_read_back() {
        let tmp = tempfile::tempdir().unwrap();
        let s = TimingStore::new(tmp.path().join("stats"));
        assert!(s.read().is_empty());
        let a = rec(TimingKind::Clone, "omnivoice", 4.2, Some(8.0), 10);
        s.record(&a);
        s.record(&rec(
            TimingKind::Generate,
            "zonos3-mini",
            1.0,
            Some(3.0),
            11,
        ));
        assert_eq!(s.read().len(), 2);
        assert_eq!(s.read()[0], a);
        let text = std::fs::read_to_string(tmp.path().join("stats").join(FILE)).unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(!text.contains("text"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(tmp.path().join("stats").join(FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // A broken line is skipped.
        std::fs::write(tmp.path().join("stats").join(FILE), text + "{not json\n").unwrap();
        assert_eq!(s.read().len(), 2);
    }

    #[test]
    fn the_store_is_bounded_by_rotation() {
        let tmp = tempfile::tempdir().unwrap();
        let s = TimingStore::with_cap(tmp.path(), 400);
        for i in 0..200 {
            s.record(&rec(TimingKind::Generate, "kokoro", 1.0, Some(2.0), i));
        }
        // At most two files of about the cap each: the oldest are gone.
        assert!(s.bytes() < 2 * 400 + 200, "{}", s.bytes());
        let kept = s.read();
        assert!(kept.len() < 200 && !kept.is_empty());
        assert_eq!(kept.last().unwrap().unix, 199);
        // Oldest first, in order.
        assert!(kept.windows(2).all(|w| w[0].unix < w[1].unix));
    }

    #[test]
    fn summaries_per_model_and_kind() {
        let rs = vec![
            rec(TimingKind::Generate, "omnivoice", 2.0, Some(4.0), 1),
            rec(TimingKind::Generate, "omnivoice", 4.0, Some(4.0), 2),
            rec(TimingKind::Generate, "omnivoice", 10.0, Some(2.0), 3),
            rec(TimingKind::Clone, "omnivoice", 6.0, Some(9.0), 4),
            TimingRecord {
                infer_secs: Some(0.5),
                ..rec(TimingKind::Generate, "zonos3-mini", 1.5, Some(5.0), 5)
            },
        ];
        let all = summarise(&rs, &TimingFilter::default());
        // The most recently used first.
        assert_eq!(
            all.iter()
                .map(|s| (s.model.as_str(), s.kind))
                .collect::<Vec<_>>(),
            [
                ("zonos3-mini", TimingKind::Generate),
                ("omnivoice", TimingKind::Clone),
                ("omnivoice", TimingKind::Generate)
            ]
        );
        let omni = &all[2];
        assert_eq!(omni.count, 3);
        assert_eq!(omni.mean_secs, 5.33);
        assert_eq!(omni.median_secs, 4.0);
        assert_eq!(omni.p90_secs, 10.0);
        assert_eq!(omni.rtf, Some(1.6));
        assert_eq!(omni.audio_secs, 10.0);
        assert_eq!(omni.last_unix, 3);
        // The inference time when known.
        assert_eq!(all[0].rtf, Some(0.1));
        // Clones have no real-time factor.
        assert_eq!(all[1].rtf, None);
        let since = summarise(
            &rs,
            &TimingFilter {
                kind: Some(TimingKind::Generate),
                since: Some(3),
                ..TimingFilter::default()
            },
        );
        assert_eq!(since.len(), 2);
        assert_eq!(since[1].count, 1);
        assert!(
            summarise(
                &rs,
                &TimingFilter {
                    model: Some("kokoro".into()),
                    ..TimingFilter::default()
                }
            )
            .is_empty()
        );
    }
}
