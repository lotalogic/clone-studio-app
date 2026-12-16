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

//! Audio and `.npy` plumbing for ZONOS3-Mini.
//!
//! The encoder reads any audio through ffmpeg, except a float32 `.npy` of
//! mono 44.1 kHz samples, which it loads as is. Handing it that keeps ffmpeg
//! out of the app: the reference WAV is decoded and resampled here.

use crate::error::{EngineError, Result};
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};
use std::path::Path;

/// The encoder refuses more than this (`audio_load_reference(.., 60, ..)`).
pub const MAX_REFERENCE_SECS: usize = 60;
/// Length of a speaker embedding.
pub const EMBEDDING_DIM: usize = 192;

/// Mono samples and their rate.
#[derive(Debug, Clone, PartialEq)]
pub struct Mono {
    pub samples: Vec<f32>,
    pub rate: u32,
}

impl Mono {
    pub fn duration_secs(&self) -> f64 {
        if self.rate == 0 {
            0.0
        } else {
            self.samples.len() as f64 / f64::from(self.rate)
        }
    }
}

fn wav_error(path: &Path, e: hound::Error) -> EngineError {
    match e {
        hound::Error::IoError(e) => EngineError::io(path, e),
        e => EngineError::InvalidReference(format!("{}: {e}", path.display())),
    }
}

/// Reads an integer or float WAV, down-mixing to mono. Blocking.
pub fn read_wav(path: &Path) -> Result<Mono> {
    let reader = hound::WavReader::open(path).map_err(|e| wav_error(path, e))?;
    decode_wav(reader).map_err(|e| wav_error(path, e))
}

/// Same as [`read_wav`] on bytes in memory.
pub fn read_wav_bytes(bytes: &[u8]) -> std::result::Result<Mono, hound::Error> {
    decode_wav(hound::WavReader::new(std::io::Cursor::new(bytes))?)
}

fn decode_wav<R: std::io::Read>(
    mut reader: hound::WavReader<R>,
) -> std::result::Result<Mono, hound::Error> {
    let spec = reader.spec();
    if spec.channels == 0 || spec.sample_rate == 0 {
        return Err(hound::Error::FormatError("no channels or a zero rate"));
    }
    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let bits = spec.bits_per_sample;
            if !(1..=32).contains(&bits) {
                return Err(hound::Error::Unsupported);
            }
            let scale = 1.0 / (1u64 << (bits - 1)) as f64;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| (f64::from(v) * scale) as f32))
                .collect::<Result<_, _>>()?
        }
    };
    let ch = spec.channels as usize;
    let samples = if ch == 1 {
        interleaved
    } else {
        interleaved
            .chunks(ch)
            .map(|f| f.iter().sum::<f32>() / ch as f32)
            .collect()
    };
    Ok(Mono {
        samples,
        rate: spec.sample_rate,
    })
}

/// Band-limited resampling with the same settings as cs-audio's
/// `Clip::resample` (cs-engine must not depend on cs-audio). The output has
/// `round(len * target / source)` samples, aligned with the input.
pub fn resample(input: &Mono, target: u32) -> Result<Mono> {
    if input.rate == 0 || target == 0 {
        return Err(EngineError::Internal(format!(
            "cannot resample from {} Hz to {target} Hz",
            input.rate
        )));
    }
    if input.rate == target || input.samples.is_empty() {
        return Ok(Mono {
            samples: input.samples.clone(),
            rate: target,
        });
    }
    let len = input.samples.len();
    let err = |e: &dyn std::fmt::Display| EngineError::Internal(format!("resampling: {e}"));
    let mut r = Fft::<f32>::new(
        input.rate as usize,
        target as usize,
        1024,
        1,
        FixedSync::Input,
    )
    .map_err(|e| err(&e))?;
    let buf = InterleavedSlice::new(&input.samples, 1, len).map_err(|e| err(&e))?;
    let out = r.process_all(&buf, len, None).map_err(|e| err(&e))?;
    let mut samples = out.take_data();
    let expected = ((len as u64 * u64::from(target) + u64::from(input.rate) / 2)
        / u64::from(input.rate)) as usize;
    samples.resize(expected, 0.0);
    Ok(Mono {
        samples,
        rate: target,
    })
}

/// A version 1.0 `.npy` of float32 `[n]`, laid out as numpy writes it (the
/// header padded with spaces to a multiple of 64 bytes).
pub fn npy_f32(data: &[f32]) -> Vec<u8> {
    let dict = format!(
        "{{'descr': '<f4', 'fortran_order': False, 'shape': ({},), }}",
        data.len()
    );
    // magic (6) + version (2) + header length (2) + dict + padding + '\n'
    let unpadded = 10 + dict.len() + 1;
    let total = unpadded.div_ceil(64) * 64;
    let mut header = dict.into_bytes();
    header.resize(total - 10 - 1, b' ');
    header.push(b'\n');
    let mut out = Vec::with_capacity(total + data.len() * 4);
    out.extend_from_slice(b"\x93NUMPY\x01\x00");
    out.extend_from_slice(&(header.len() as u16).to_le_bytes());
    out.extend_from_slice(&header);
    for v in data {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Reads a float32 `[n]` `.npy` (version 1 or 2, little-endian, C order).
/// Enough for the embeddings the encoder writes; anything else is refused.
pub fn parse_npy_f32(bytes: &[u8]) -> std::result::Result<Vec<f32>, String> {
    if bytes.len() < 10 || &bytes[..6] != b"\x93NUMPY" {
        return Err("not a .npy file".into());
    }
    let (hlen, start) = match bytes[6] {
        1 => (u16::from_le_bytes([bytes[8], bytes[9]]) as usize, 10),
        2 | 3 if bytes.len() >= 12 => (
            u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize,
            12,
        ),
        v => return Err(format!("unsupported .npy version {v}")),
    };
    let header = bytes
        .get(start..start + hlen)
        .and_then(|h| std::str::from_utf8(h).ok())
        .ok_or("truncated .npy header")?;
    let compact: String = header.chars().filter(|c| !c.is_whitespace()).collect();
    if !compact.contains("'descr':'<f4'") || compact.contains("'fortran_order':True") {
        return Err(format!(
            "not a little-endian float32 array: {}",
            header.trim()
        ));
    }
    let shape = compact
        .split("'shape':(")
        .nth(1)
        .and_then(|s| s.split(')').next())
        .ok_or("no shape in the .npy header")?;
    let dims: Vec<usize> = shape
        .split(',')
        .filter(|d| !d.is_empty())
        .map(|d| d.parse().map_err(|_| format!("bad shape ({shape})")))
        .collect::<std::result::Result<_, _>>()?;
    let n: usize = dims.iter().product();
    let data = &bytes[start + hlen..];
    if dims.len() != 1 || data.len() != n * 4 {
        return Err(format!(
            "expected a flat array, got shape ({shape}) and {} data bytes",
            data.len()
        ));
    }
    Ok(data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect())
}

/// Checks that `bytes` is a usable speaker embedding.
pub fn check_embedding(bytes: &[u8]) -> std::result::Result<(), String> {
    let v = parse_npy_f32(bytes)?;
    if v.len() != EMBEDDING_DIM {
        return Err(format!(
            "the embedding has {} values instead of {EMBEDDING_DIM}",
            v.len()
        ));
    }
    if v.iter().any(|x| !x.is_finite()) || v.iter().all(|x| *x == 0.0) {
        return Err("the embedding is empty or not finite".into());
    }
    Ok(())
}

/// Reads `wav`, resamples it to 44.1 kHz, keeps the first 60 s and writes it
/// as a float32 `.npy` the encoder reads without ffmpeg. Returns the
/// duration kept, in seconds. Blocking.
pub fn reference_npy(wav: &Path, out: &Path) -> Result<f64> {
    let mono = read_wav(wav)?;
    if mono.samples.is_empty() {
        return Err(EngineError::InvalidReference(format!(
            "{} holds no audio",
            wav.display()
        )));
    }
    let mut r = resample(&mono, super::SAMPLE_RATE)?;
    r.samples
        .truncate(MAX_REFERENCE_SECS * super::SAMPLE_RATE as usize);
    std::fs::write(out, npy_f32(&r.samples)).map_err(|e| EngineError::io(out, e))?;
    Ok(r.duration_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_wav(path: &Path, rate: u32, channels: u16, frames: usize) {
        let spec = hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..frames {
            let v =
                ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 16000.0) as i16;
            for _ in 0..channels {
                w.write_sample(v).unwrap();
            }
        }
        w.finalize().unwrap();
    }

    #[test]
    fn npy_round_trip_matches_numpy_layout() {
        let data: Vec<f32> = (0..192).map(|i| i as f32 * 0.5 - 3.0).collect();
        let bytes = npy_f32(&data);
        // numpy's own file for a [192] float32 is 128 + 768 bytes.
        assert_eq!(bytes.len(), 896);
        assert_eq!(&bytes[..10], b"\x93NUMPY\x01\x00\x76\x00");
        assert_eq!(bytes[127], b'\n');
        assert_eq!(parse_npy_f32(&bytes).unwrap(), data);
        assert!(check_embedding(&bytes).is_ok());
        assert!(check_embedding(&npy_f32(&[1.0; 10])).is_err());
        assert!(check_embedding(&npy_f32(&[0.0; 192])).is_err());
        assert!(parse_npy_f32(b"RIFF....").is_err());
        let big = npy_f32(&vec![0.25; 100_000]);
        assert_eq!(big.len() % 4, 0);
        assert_eq!(parse_npy_f32(&big).unwrap().len(), 100_000);
    }

    #[test]
    fn parses_a_file_written_by_the_encoder() {
        // Header of the trial's thomas.npy (spk-encoder-cli output).
        let mut bytes = b"\x93NUMPY\x01\x00\x76\x00".to_vec();
        let mut h = b"{'descr': '<f4', 'fortran_order': False, 'shape': (192,), }".to_vec();
        h.resize(117, b' ');
        h.push(b'\n');
        bytes.extend_from_slice(&h);
        for i in 0..192 {
            bytes.extend_from_slice(&(i as f32 / 100.0 + 0.01).to_le_bytes());
        }
        assert!(check_embedding(&bytes).is_ok());
        let two_d = String::from_utf8(npy_f32(&[1.0; 4]))
            .unwrap_or_default()
            .replace("(4,)", "(2, 2)");
        assert!(parse_npy_f32(two_d.as_bytes()).is_err());
    }

    #[test]
    fn reference_becomes_44k_mono_npy() {
        let tmp = tempfile::tempdir().unwrap();
        let wav = tmp.path().join("ref.wav");
        write_wav(&wav, 24_000, 2, 24_000 * 3);
        let out = tmp.path().join("ref.npy");
        let secs = reference_npy(&wav, &out).unwrap();
        assert!((secs - 3.0).abs() < 1e-3, "{secs}");
        let v = parse_npy_f32(&std::fs::read(&out).unwrap()).unwrap();
        assert_eq!(v.len(), 3 * 44_100);
        let peak = v.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!((0.4..0.6).contains(&peak), "{peak}");

        // Capped at 60 s.
        write_wav(&wav, 16_000, 1, 16_000 * 61);
        let secs = reference_npy(&wav, &out).unwrap();
        assert_eq!(secs, 60.0);

        assert!(matches!(
            reference_npy(&tmp.path().join("missing.wav"), &out),
            Err(EngineError::Io { .. })
        ));
        std::fs::write(&wav, b"not a wav").unwrap();
        assert!(matches!(
            reference_npy(&wav, &out),
            Err(EngineError::InvalidReference(_))
        ));
    }
}
