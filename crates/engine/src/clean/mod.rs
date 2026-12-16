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

//! Cleaning a reference: removing background music and noise from a take
//! before it is cloned. This module is the seam only: the [`AudioCleaner`]
//! trait, what a cleaner says about itself ([`CleanerSpec`], [`CleanerInfo`]),
//! the registry of the cleaners this build offers ([`registered_cleaners`]:
//! DeepFilterNet 3, a speech denoiser, in [`deepfilter`]), and the chain the
//! engine runs ([`run_chain`]).
//!
//! To plug another cleaner in (a vocals/music separator, later):
//! 1. implement [`AudioCleaner`] in a submodule (its model files are
//!    downloaded by `install` through [`ModelStore`], under
//!    [`AudioCleaner::dir`], never by a third-party library on its own);
//!    a heavy one (a separator takes gigabytes) must also go through the
//!    engine's residency rules, which a cleaner does not see today;
//! 2. add it to [`registered_cleaners`], in the order it must run (the
//!    separator before the denoiser);
//! 3. nothing else: the Engine facade, the Tauri commands, the UI and the
//!    voice metadata already handle any number of cleaners.
//!
//! The test double ([`test_double::TestCleaner`], behind `cfg(test)` or the
//! `test-cleaner` feature) is never registered for users.

use crate::error::{EngineError, Result};
use crate::models::{DownloadProgress, ModelStore};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

pub mod deepfilter;
#[cfg(any(test, feature = "test-cleaner"))]
pub mod test_double;

/// Cleaners keep their files under `<models>/cleaners/<id>/`.
pub const CLEANERS_DIR: &str = "cleaners";

/// What a cleaner removes: `CleanTarget` in api.ts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CleanTarget {
    /// Background music (a source separator keeps the vocals).
    Music,
    /// Noise: hiss, hum, room, traffic (a speech denoiser).
    Noise,
}

/// What a cleaner is, fixed at build time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CleanerSpec {
    /// Stable, filesystem-safe: "demucs-vocals", "deepfilternet3"...
    pub id: &'static str,
    /// Shown to the user.
    pub name: &'static str,
    pub removes: &'static [CleanTarget],
    /// What `install` downloads, in bytes (0 when nothing is).
    pub download_bytes: u64,
    /// The weights' licence, as the model card states it ("MIT").
    pub licence: &'static str,
    /// Credit to show with the cleaner, when its licence asks for one.
    pub attribution: Option<&'static str>,
    /// Memory while it cleans, with its source (`facts.rs`).
    pub memory: crate::facts::MemoryNeed,
}

/// `CleanerInfo` in api.ts: a cleaner and whether it can run now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanerInfo {
    pub id: String,
    pub name: String,
    pub removes: Vec<CleanTarget>,
    pub download_bytes: u64,
    pub licence: String,
    pub attribution: Option<String>,
    pub installed: bool,
}

impl CleanerInfo {
    pub fn new(spec: &CleanerSpec, installed: bool) -> Self {
        Self {
            id: spec.id.into(),
            name: spec.name.into(),
            removes: spec.removes.to_vec(),
            download_bytes: spec.download_bytes,
            licence: spec.licence.into(),
            attribution: spec.attribution.map(Into::into),
            installed,
        }
    }
}

/// One cleaner's work on one clip: `CleaningStage` in api.ts, and kept in
/// `voice.json` (inside [`CleaningRecord`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleaningStage {
    /// The cleaner's [`CleanerSpec::id`].
    pub cleaner: String,
    /// Its name when it ran (for display: a later version may rename it).
    pub name: String,
    pub removes: Vec<CleanTarget>,
    /// Wall time of this stage.
    pub secs: f64,
}

/// How a reference was cleaned: `CleaningRecord` in api.ts and `cleaning`
/// in `voice.json`. At least one stage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleaningRecord {
    pub stages: Vec<CleaningStage>,
}

impl CleaningRecord {
    pub fn total_secs(&self) -> f64 {
        self.stages.iter().map(|s| s.secs).sum()
    }
}

/// Progress of a whole cleaning (`Engine::clean_audio`): the overall
/// fraction, 0.0 to 1.0, and the cleaner running. Called from the cleaning
/// thread.
pub type ChainProgress = Arc<dyn Fn(f32, &CleanerSpec) + Send + Sync>;

/// Progress of one cleaner, 0.0 to 1.0. Called from the cleaning thread.
pub type CleanProgressFn<'a> = &'a (dyn Fn(f32) + Send + Sync);

/// A cleaner. `clean` is blocking (inference): the engine calls it from a
/// blocking thread, one clip at a time.
#[async_trait::async_trait]
pub trait AudioCleaner: Send + Sync {
    fn spec(&self) -> &CleanerSpec;

    /// The folder that holds all its files: removing the cleaner deletes it.
    fn dir(&self, models: &ModelStore) -> std::path::PathBuf {
        models.root().join(CLEANERS_DIR).join(self.spec().id)
    }

    /// Its files are all on disk (cheap: metadata only). Blocking.
    fn installed(&self, models: &ModelStore) -> bool;

    /// Downloads what it needs into `models` (resumable, with progress, the
    /// sha256 checked: use [`ModelStore::ensure_file`] or `ensure_url`).
    /// Succeeds at once when already installed.
    async fn install(
        &self,
        models: &ModelStore,
        progress: &(dyn Fn(DownloadProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()>;

    /// Cleans mono `samples` at `sample_rate` Hz. Must return exactly as
    /// many samples, at the same rate (resample inside if the model needs
    /// another rate), aligned with the input (no delay). Check `cancel`
    /// between chunks and return `EngineError::Cancelled` when it is set;
    /// report `progress` from 0.0 to 1.0. Clips are at most 20 s long.
    /// Blocking.
    fn clean(
        &self,
        models: &ModelStore,
        samples: &[f32],
        sample_rate: u32,
        progress: CleanProgressFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<Vec<f32>>;
}

/// The cleaners this build offers to users, in the order they run (a
/// separator, if one is added, goes before the denoiser).
pub fn registered_cleaners() -> Vec<Arc<dyn AudioCleaner>> {
    vec![Arc::new(deepfilter::DeepFilterNet3::from_env())]
}

/// Runs every cleaner of `chain` on the clip, one after the other. The
/// progress callback gets the overall fraction (each stage an equal share)
/// and the stage running. Blocking.
pub fn run_chain(
    models: &ModelStore,
    chain: &[Arc<dyn AudioCleaner>],
    samples: &[f32],
    sample_rate: u32,
    progress: &(dyn Fn(f32, &CleanerSpec) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<(Vec<f32>, CleaningRecord)> {
    if chain.is_empty() {
        return Err(EngineError::NoCleaner);
    }
    if sample_rate == 0 || samples.is_empty() {
        return Err(EngineError::InvalidReference(
            "the clip to clean is empty".into(),
        ));
    }
    let n = chain.len() as f32;
    let mut current = samples.to_vec();
    let mut stages = Vec::with_capacity(chain.len());
    for (i, cleaner) in chain.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        let spec = *cleaner.spec();
        progress(i as f32 / n, &spec);
        let t0 = Instant::now();
        let on_progress = |f: f32| progress((i as f32 + f.clamp(0.0, 1.0)) / n, &spec);
        let out = cleaner.clean(models, &current, sample_rate, &on_progress, cancel)?;
        if cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        if out.len() != current.len() {
            return Err(EngineError::CleanerFailed(format!(
                "{} returned {} samples for {}",
                spec.name,
                out.len(),
                current.len()
            )));
        }
        if out.iter().any(|s| !s.is_finite()) {
            return Err(EngineError::CleanerFailed(format!(
                "{} returned invalid samples",
                spec.name
            )));
        }
        stages.push(CleaningStage {
            cleaner: spec.id.into(),
            name: spec.name.into(),
            removes: spec.removes.to_vec(),
            secs: t0.elapsed().as_secs_f64(),
        });
        current = out;
    }
    progress(1.0, chain[chain.len() - 1].spec());
    Ok((current, CleaningRecord { stages }))
}

#[cfg(test)]
mod tests {
    use super::test_double::TestCleaner;
    use super::*;

    fn store() -> (tempfile::TempDir, ModelStore) {
        let dir = tempfile::tempdir().unwrap();
        let s = ModelStore::new(dir.path().join("models"));
        (dir, s)
    }

    #[test]
    fn deepfilternet_is_offered_to_users() {
        let reg = registered_cleaners();
        assert_eq!(
            reg.iter().map(|c| c.spec().id).collect::<Vec<_>>(),
            ["deepfilternet3"]
        );
        let (_d, m) = store();
        assert_eq!(
            reg[0].dir(&m),
            m.root().join("cleaners").join("deepfilternet3")
        );
        assert!(!reg[0].installed(&m));
    }

    #[test]
    fn an_empty_chain_is_no_cleaner() {
        let (_d, m) = store();
        let e = run_chain(
            &m,
            &[],
            &[0.0; 10],
            16_000,
            &|_, _| {},
            &CancellationToken::new(),
        )
        .unwrap_err();
        assert!(matches!(e, EngineError::NoCleaner));
        assert_eq!(e.to_string(), "No cleaning model is installed yet.");
    }

    #[test]
    fn the_chain_runs_in_order_and_reports() {
        let (_d, m) = store();
        let chain: Vec<Arc<dyn AudioCleaner>> = vec![Arc::new(TestCleaner::default())];
        let rate = 16_000;
        // A 220 Hz tone over a 30 Hz hum and faint hiss.
        let samples: Vec<f32> = (0..rate)
            .map(|i| {
                let t = i as f32 / rate as f32;
                let hiss = ((i * 7919 % 101) as f32 / 101.0 - 0.5) * 0.002;
                0.3 * (std::f32::consts::TAU * 220.0 * t).sin()
                    + 0.2 * (std::f32::consts::TAU * 30.0 * t).sin()
                    + hiss
            })
            .collect();
        let seen = std::sync::Mutex::new(Vec::new());
        let (out, rec) = run_chain(
            &m,
            &chain,
            &samples,
            rate as u32,
            &|f, s| seen.lock().unwrap().push((f, s.id)),
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(out.len(), samples.len());
        assert_eq!(rec.stages.len(), 1);
        assert_eq!(rec.stages[0].cleaner, "test-double");
        assert_eq!(rec.stages[0].removes, vec![CleanTarget::Noise]);
        let seen = seen.into_inner().unwrap();
        assert_eq!(seen.first().unwrap().0, 0.0);
        assert_eq!(seen.last().unwrap().0, 1.0);
        assert!(seen.windows(2).all(|w| w[0].0 <= w[1].0), "{seen:?}");
        // The hum is mostly gone, the tone kept.
        let energy = |x: &[f32]| x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32;
        let tone: Vec<f32> = (0..rate)
            .map(|i| 0.3 * (std::f32::consts::TAU * 220.0 * i as f32 / rate as f32).sin())
            .collect();
        let residual: Vec<f32> = out[4000..]
            .iter()
            .zip(&tone[4000..])
            .map(|(a, b)| a - b)
            .collect();
        assert!(
            energy(&residual) < 0.2 * energy(&tone[4000..]),
            "{}",
            energy(&residual)
        );
        // Shapes of api.ts.
        assert_eq!(
            serde_json::to_value(&rec.stages[0]).unwrap()["removes"],
            serde_json::json!(["noise"])
        );
        let info = CleanerInfo::new(TestCleaner::default().spec(), true);
        assert_eq!(
            serde_json::to_value(&info).unwrap(),
            serde_json::json!({"id":"test-double","name":"Test double (high-pass and gate)",
                "removes":["noise"],"downloadBytes":0,"licence":"Apache-2.0",
                "attribution":null,"installed":true})
        );
    }

    #[test]
    fn cancelling_and_bad_output_are_errors() {
        let (_d, m) = store();
        let cancel = CancellationToken::new();
        cancel.cancel();
        let chain: Vec<Arc<dyn AudioCleaner>> = vec![Arc::new(TestCleaner::default())];
        assert!(matches!(
            run_chain(&m, &chain, &[0.1; 1600], 16_000, &|_, _| {}, &cancel),
            Err(EngineError::Cancelled)
        ));
        let bad: Vec<Arc<dyn AudioCleaner>> = vec![Arc::new(TestCleaner {
            drop_samples: 3,
            ..TestCleaner::default()
        })];
        assert!(matches!(
            run_chain(
                &m,
                &bad,
                &[0.1; 1600],
                16_000,
                &|_, _| {},
                &CancellationToken::new()
            ),
            Err(EngineError::CleanerFailed(_))
        ));
    }
}
