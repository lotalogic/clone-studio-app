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

//! A TEST DOUBLE for [`AudioCleaner`], so that the cleaning path (engine,
//! commands, both versions kept, choosing one, cloning from it) is covered
//! without a model. It is NOT a cleaner for users and is never registered
//! for them: a zero-phase high-pass at 80 Hz (hum, rumble) and a crude noise
//! gate. Built only for tests (`cfg(test)`, or the `test-cleaner` feature
//! that src-tauri enables for its own tests).

use super::{AudioCleaner, CleanProgressFn, CleanTarget, CleanerSpec};
use crate::error::{EngineError, Result};
use crate::models::{DownloadProgress, ModelStore};
use tokio_util::sync::CancellationToken;

pub const TEST_CLEANER: CleanerSpec = CleanerSpec {
    id: "test-double",
    name: "Test double (high-pass and gate)",
    removes: &[CleanTarget::Noise],
    download_bytes: 0,
    licence: "Apache-2.0",
    attribution: None,
    memory: crate::facts::MemoryNeed::Unknown,
};

#[derive(Debug, Clone)]
pub struct TestCleaner {
    pub spec: CleanerSpec,
    /// Returns this many samples fewer (to test the length check).
    pub drop_samples: usize,
    /// Frames quieter than this (dBFS) are attenuated by 20 dB.
    pub gate_db: f32,
}

impl Default for TestCleaner {
    fn default() -> Self {
        Self {
            spec: TEST_CLEANER,
            drop_samples: 0,
            gate_db: -50.0,
        }
    }
}

/// Second-order Butterworth high-pass (RBJ cookbook), one direction.
fn high_pass(x: &mut [f32], rate: f32, cutoff: f32) {
    let w0 = std::f32::consts::TAU * cutoff / rate;
    let (sin, cos) = w0.sin_cos();
    let alpha = sin / (2.0 * std::f32::consts::FRAC_1_SQRT_2);
    let a0 = 1.0 + alpha;
    let b0 = (1.0 + cos) / 2.0 / a0;
    let b1 = -(1.0 + cos) / a0;
    let b2 = b0;
    let a1 = -2.0 * cos / a0;
    let a2 = (1.0 - alpha) / a0;
    let (mut x1, mut x2, mut y1, mut y2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for s in x.iter_mut() {
        let x0 = *s;
        let y0 = b0 * x0 + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
        (x2, x1, y2, y1) = (x1, x0, y1, y0);
        *s = y0;
    }
}

#[async_trait::async_trait]
impl AudioCleaner for TestCleaner {
    fn spec(&self) -> &CleanerSpec {
        &self.spec
    }

    fn installed(&self, _models: &ModelStore) -> bool {
        true
    }

    async fn install(
        &self,
        _models: &ModelStore,
        _progress: &(dyn Fn(DownloadProgress) + Send + Sync),
        _cancel: &CancellationToken,
    ) -> Result<()> {
        Ok(())
    }

    fn clean(
        &self,
        _models: &ModelStore,
        samples: &[f32],
        sample_rate: u32,
        progress: CleanProgressFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<Vec<f32>> {
        if cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        let rate = sample_rate as f32;
        let mut out = samples.to_vec();
        // Forward then backward: zero phase, so the voice is not shifted.
        high_pass(&mut out, rate, 80.0);
        out.reverse();
        high_pass(&mut out, rate, 80.0);
        out.reverse();
        progress(0.5);
        let frame = ((rate * 0.02) as usize).max(1);
        let threshold = 10f32.powf(self.gate_db / 20.0);
        for chunk in out.chunks_mut(frame) {
            if cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            let rms = (chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len() as f32).sqrt();
            if rms < threshold {
                chunk.iter_mut().for_each(|s| *s *= 0.1);
            }
        }
        out.truncate(out.len().saturating_sub(self.drop_samples));
        progress(1.0);
        Ok(out)
    }
}
