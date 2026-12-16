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

//! Silero VAD through transcribe.cpp: the speech probability of each 32 ms
//! frame of a live 16 kHz stream, for hands-free listening.
//!
//! Why this one: transcribe.cpp (already linked for speech-to-text) runs
//! Silero, the reference small neural VAD, streaming (`stream_feed` scores
//! each completed 512-sample frame and keeps the recurrent state), from
//! whisper.cpp's own `ggml-silero-v6.2.0.bin` (0.9 MB, MIT). No extra
//! runtime, no ONNX. It tells speech from other sounds of the same energy
//! (a TV, keys, a fan starting), which energy alone cannot. It runs on the
//! CPU on purpose: a frame costs well under a millisecond there, it stays
//! off the GPU the speech-to-text model uses, and a CPU model needs no
//! freeing before exit (Metal's does).
//!
//! The segmentation (thresholds, pre-roll, trailing silence) is cs-audio's
//! `VoiceDetector`; this only scores.

use crate::error::{EngineError, Result};
use crate::models::PinnedFile;
use std::path::{Path, PathBuf};
use transcribe_cpp::{Backend, Model, ModelOptions, VadSession, VadSessionOptions};

/// Folder of the VAD model under the models root.
pub const VAD_DIR: &str = "vad";

/// whisper.cpp's conversion of Silero VAD v6.2.0, from `ggml-org/whisper-vad`
/// at a pinned commit; size and SHA-256 from the Hugging Face tree API
/// (checked against the downloaded file on 2026-11-20).
pub const VAD_REPO: &str = "ggml-org/whisper-vad";
pub const VAD_REVISION: &str = "9ffd54a1e1ee413ddf265af9913beaf518d1639b";
pub const VAD_FILE: PinnedFile = PinnedFile {
    path: "ggml-silero-v6.2.0.bin",
    size: 885_098,
    sha256: "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987",
};
/// Memory while hands-free listening runs: not measured.
pub const VAD_MEMORY: crate::facts::MemoryNeed = crate::facts::MemoryNeed::Estimated {
    bytes: 10_000_000,
    rule: "the 0.9 MB file plus the streaming state of one 512-sample window; bounded at \
           10 MB, not measured",
};
/// Shown in errors and progress.
pub const VAD_NAME: &str = "Silero VAD v6.2";

/// Where the VAD model lives under `models_root`, installed or not.
pub fn vad_path(models_root: &Path) -> PathBuf {
    models_root.join(VAD_DIR).join(VAD_FILE.path)
}

/// Installed: present at its pinned size (the hash was checked when it was
/// downloaded). Blocking (one stat).
pub fn vad_installed(models_root: &Path) -> bool {
    std::fs::metadata(vad_path(models_root)).is_ok_and(|m| m.is_file() && m.len() == VAD_FILE.size)
}

/// A loaded Silero VAD with one streaming session. Blocking calls; one
/// stream per value (`&mut`).
pub struct SileroVad {
    session: VadSession,
    frame: usize,
    _model: Model,
}

impl std::fmt::Debug for SileroVad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SileroVad")
            .field("frame", &self.frame)
            .finish_non_exhaustive()
    }
}

impl SileroVad {
    /// Loads the model file on the CPU.
    pub fn load(path: &Path) -> Result<Self> {
        crate::stt::native::ensure_runtime_ready()?;
        let fail = |e: &dyn std::fmt::Display| {
            EngineError::Stt(format!("could not load the speech detector: {e}"))
        };
        if !path.is_file() {
            return Err(fail(&format!("{} is missing", path.display())));
        }
        let model = Model::load_with(
            path,
            &ModelOptions {
                backend: Backend::Cpu,
                ..ModelOptions::default()
            },
        )
        .map_err(|e| fail(&e))?;
        let info = model.vad_info().map_err(|e| fail(&e))?;
        if info.sample_rate != 16_000 || info.frame_samples <= 0 {
            return Err(fail(&format!(
                "unexpected model ({} Hz, {} samples per frame)",
                info.sample_rate, info.frame_samples
            )));
        }
        // One thread: a 32 ms frame is a few hundred microseconds of work,
        // and the speech-to-text model wants the cores.
        let session = model
            .vad_session_with(&VadSessionOptions { n_threads: 1 })
            .map_err(|e| fail(&e))?;
        Ok(Self {
            session,
            frame: info.frame_samples as usize,
            _model: model,
        })
    }

    /// Samples per probability (512).
    pub fn frame_samples(&self) -> usize {
        self.frame
    }

    /// Appends 16 kHz samples to the stream; returns the probabilities of
    /// the frames they completed (a partial frame waits for the next call).
    pub fn feed(&mut self, samples: &[f32]) -> Result<Vec<f32>> {
        self.session
            .stream_feed(samples)
            .map(|r| r.probs)
            .map_err(|e| EngineError::Stt(format!("speech detector: {e}")))
    }

    /// Forgets the stream (its recurrent state included).
    pub fn reset(&mut self) {
        self.session.stream_reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_file_is_well_formed() {
        assert_eq!(VAD_FILE.sha256.len(), 64);
        assert!(VAD_FILE.sha256.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(VAD_REVISION.len(), 40);
        let root = Path::new("/data/models");
        assert_eq!(
            vad_path(root),
            Path::new("/data/models/vad/ggml-silero-v6.2.0.bin")
        );
        assert!(!vad_installed(Path::new("/nonexistent")));
    }

    /// Needs the model file: `CS_VAD_MODEL=/path/ggml-silero-v6.2.0.bin
    /// cargo test -p cs-engine vad -- --ignored`.
    #[test]
    #[ignore]
    fn scores_frames_in_a_stream() {
        let path = std::env::var("CS_VAD_MODEL").expect("CS_VAD_MODEL");
        let mut vad = SileroVad::load(Path::new(&path)).unwrap();
        assert_eq!(vad.frame_samples(), 512);
        // Silence scores low; frames come out as they complete.
        let p = vad.feed(&[0.0; 700]).unwrap();
        assert_eq!(p.len(), 1);
        assert!(p[0] < 0.2, "{p:?}");
        let p = vad.feed(&[0.0; 400]).unwrap();
        assert_eq!(p.len(), 1);
        vad.reset();
        assert_eq!(vad.feed(&[0.0; 511]).unwrap().len(), 0);
    }
}
