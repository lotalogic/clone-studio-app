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

//! Resampling of a live stream, chunk by chunk (the [`Clip::resample`]
//! of a whole clip cannot run on audio that has not arrived yet).
//!
//! [`Clip::resample`]: crate::Clip::resample

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};

use crate::error::{AudioError, Result};

/// Input frames per resampler call: 10 ms at 48 kHz. Short, so the detector
/// sees audio with little delay; the FFT resampler adds about as much.
const CHUNK: usize = 480;

/// Mono stream resampler. Same band-limited FFT method as
/// [`Clip::resample`](crate::Clip::resample); its startup delay (a few ms) is
/// not trimmed, which only shifts the stream.
pub struct StreamResampler {
    inner: Option<Fft<f32>>,
    pending: Vec<f32>,
    from: u32,
    to: u32,
}

impl std::fmt::Debug for StreamResampler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamResampler")
            .field("from", &self.from)
            .field("to", &self.to)
            .finish_non_exhaustive()
    }
}

impl StreamResampler {
    pub fn new(from: u32, to: u32) -> Result<Self> {
        if from == 0 || to == 0 {
            return Err(AudioError::InvalidArgument(format!(
                "cannot resample from {from} Hz to {to} Hz"
            )));
        }
        let inner = if from == to {
            None
        } else {
            Some(
                Fft::<f32>::new(from as usize, to as usize, CHUNK, 1, FixedSync::Input)
                    .map_err(|e| AudioError::Resample(e.to_string()))?,
            )
        };
        Ok(Self {
            inner,
            pending: Vec::with_capacity(2 * CHUNK),
            from,
            to,
        })
    }

    pub fn input_rate(&self) -> u32 {
        self.from
    }

    /// Takes any number of input samples; returns the output they completed.
    pub fn push(&mut self, input: &[f32]) -> Result<Vec<f32>> {
        let Some(r) = self.inner.as_mut() else {
            return Ok(input.to_vec());
        };
        self.pending.extend_from_slice(input);
        let mut out = Vec::new();
        let mut used = 0;
        loop {
            let need = r.input_frames_next();
            if self.pending.len() - used < need {
                break;
            }
            let slice = &self.pending[used..used + need];
            let adapter = InterleavedSlice::new(slice, 1, need)
                .map_err(|e| AudioError::Resample(e.to_string()))?;
            let chunk = r
                .process(&adapter, None)
                .map_err(|e| AudioError::Resample(e.to_string()))?;
            out.extend(chunk.take_data());
            used += need;
        }
        self.pending.drain(..used);
        Ok(out)
    }

    /// Input samples received but not yet resampled (less than one chunk):
    /// the output so far ends this many input samples before the input
    /// does.
    pub fn pending_input(&self) -> usize {
        self.pending.len()
    }

    /// Forgets buffered input and the filter's state (the stream paused).
    pub fn reset(&mut self) {
        self.pending.clear();
        if let Some(r) = self.inner.as_mut() {
            r.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn streaming_matches_the_rate_and_keeps_a_tone() {
        let mut r = StreamResampler::new(48_000, 16_000).unwrap();
        let tone: Vec<f32> = (0..48_000)
            .map(|i| 0.5 * (TAU * 440.0 * i as f32 / 48_000.0).sin())
            .collect();
        let mut out = Vec::new();
        for c in tone.chunks(333) {
            out.extend(r.push(c).unwrap());
        }
        // One second in, one second out, minus what waits in the buffer.
        assert!((15_500..=16_000).contains(&out.len()), "{}", out.len());
        // Away from the start-up, the tone keeps its RMS (0.354).
        let tail = &out[4000..15_000];
        let rms = (tail.iter().map(|x| x * x).sum::<f32>() / tail.len() as f32).sqrt();
        assert!((rms - 0.3536).abs() < 0.01, "{rms}");
    }

    #[test]
    fn same_rate_passes_through() {
        let mut r = StreamResampler::new(16_000, 16_000).unwrap();
        assert_eq!(r.push(&[0.1, 0.2]).unwrap(), [0.1, 0.2]);
        assert!(StreamResampler::new(0, 16_000).is_err());
    }
}
