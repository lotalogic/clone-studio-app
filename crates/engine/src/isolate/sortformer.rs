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

//! NVIDIA Sortformer (streaming, 4 speakers) through transcribe.cpp's
//! DIARIZE role: optional. When installed, the isolation pipeline uses it to
//! find **overlapped speech** (two speakers at once), which is left out of
//! every voice, and to cross-check the number of speakers. The pipeline
//! works without it (CAM++ windows decide who speaks).
//!
//! The speaker trial (section 9) found windows of one speaker model do not
//! help on overlap either; Sortformer is the only part that sees it. Its
//! labels say "speaker 1, 2" within one recording only: it never names a
//! voice by itself.

use crate::error::{EngineError, Result};
use crate::models::PinnedFile;
use std::path::{Path, PathBuf};

pub const ID: &str = "sortformer-4spk-v2.1";
pub const NAME: &str = "NVIDIA Sortformer (4 speakers, v2.1)";
pub const REPO: &str = "handy-computer/diar_streaming_sortformer_4spk-v2.1-gguf";
/// Checked on 2026-11-25 against the Hugging Face API; the file was
/// downloaded once and its SHA-256 matched the LFS oid.
pub const REVISION: &str = "60ebab3ef7cae9869be0abcde13360347e96ba03";
pub const FILE: PinnedFile = PinnedFile {
    path: "diar_streaming_sortformer_4spk-v2.1-Q8_0.gguf",
    size: 139_310_336,
    sha256: "a5dacdc650790266c7a362e54e6bf51952015487edaa606c4e11632bc32442a9",
};
pub const LICENCE: &str = "NVIDIA Open Model License";
pub const LICENCE_URL: &str =
    "https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/";
pub const ATTRIBUTION: &str =
    "Sortformer by NVIDIA (NeMo), GGUF conversion by the transcribe.cpp project.";
pub const MEMORY: crate::facts::MemoryNeed = crate::facts::MemoryNeed::Estimated {
    bytes: 400_000_000,
    rule: "the Q8_0 file (139 MB) plus the 0.25 GB overhead measured on transcribe.cpp's speech-to-text models; not measured for Sortformer",
};
/// Folder under the models root.
pub const DIR: &str = "diarize";

pub fn path(models_root: &Path) -> PathBuf {
    models_root.join(DIR).join(FILE.path)
}

/// On disk at its size (a stat).
pub fn installed(models_root: &Path) -> bool {
    std::fs::metadata(path(models_root)).is_ok_and(|m| m.len() == FILE.size)
}

/// Who spoke when, in seconds, speaker ids 1..=4 in order of arrival.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turn {
    pub start: f32,
    pub end: f32,
    pub speaker: i32,
}

/// Runs Sortformer on 16 kHz mono samples. Blocking (loads the model,
/// runs, frees it): call it from a blocking thread.
pub fn diarise(models_root: &Path, pcm_16k: &[f32]) -> Result<Vec<Turn>> {
    diarise_with_device(models_root, pcm_16k, |_| {})
}

/// Like [`diarise`], reporting the transcribe.cpp backend device chosen once
/// the model is loaded.
pub fn diarise_with_device(
    models_root: &Path,
    pcm_16k: &[f32],
    on_device: impl FnOnce(&str),
) -> Result<Vec<Turn>> {
    crate::stt::native::ensure_runtime_ready()?;
    let p = path(models_root);
    let err = |e: transcribe_cpp::Error| EngineError::Isolation(format!("Sortformer: {e}"));
    let model = transcribe_cpp::Model::load(&p).map_err(err)?;
    on_device(&model.backend().to_string());
    let mut s = model.diarize_session().map_err(err)?;
    let segs = s
        .run(pcm_16k, &transcribe_cpp::DiarizeOptions::default())
        .map_err(err)?;
    Ok(segs
        .into_iter()
        .map(|g| Turn {
            start: g.t0_ms as f32 / 1000.0,
            end: g.t1_ms as f32 / 1000.0,
            speaker: g.speaker_id,
        })
        .collect())
}

/// Frames of `grid` seconds where at least two speakers talk at once.
pub fn overlap_frames(turns: &[Turn], frames: usize, grid: f32) -> Vec<bool> {
    let mut count = vec![0u8; frames];
    for spk in turns
        .iter()
        .map(|t| t.speaker)
        .collect::<std::collections::BTreeSet<_>>()
    {
        let mut mine = vec![false; frames];
        for t in turns.iter().filter(|t| t.speaker == spk) {
            let (a, b) = (
                ((t.start / grid).round().max(0.0) as usize).min(frames),
                ((t.end / grid).round().max(0.0) as usize).min(frames),
            );
            for m in &mut mine[a..b] {
                *m = true;
            }
        }
        for (c, m) in count.iter_mut().zip(mine) {
            *c += u8::from(m);
        }
    }
    count.into_iter().map(|c| c >= 2).collect()
}

/// Speakers with at least `min_secs` of speech.
pub fn speakers(turns: &[Turn], min_secs: f32) -> usize {
    let mut by: std::collections::BTreeMap<i32, f32> = Default::default();
    for t in turns {
        *by.entry(t.speaker).or_default() += t.end - t.start;
    }
    by.values().filter(|s| **s >= min_secs).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlap_is_where_two_speakers_talk() {
        let t = [
            Turn {
                start: 0.0,
                end: 2.0,
                speaker: 1,
            },
            Turn {
                start: 1.5,
                end: 3.0,
                speaker: 2,
            },
            Turn {
                start: 2.5,
                end: 2.8,
                speaker: 2,
            },
        ];
        let o = overlap_frames(&t, 40, 0.1);
        assert!(!o[10] && o[16] && !o[25], "{o:?}");
        assert_eq!(o.iter().filter(|x| **x).count(), 5);
        assert_eq!(speakers(&t, 1.0), 2);
        assert_eq!(speakers(&t, 1.9), 1);
    }
}
