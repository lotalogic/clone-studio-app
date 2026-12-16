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

use std::io::Cursor;
use std::path::Path;

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};

use crate::error::{AudioError, Result};

/// Mono audio in memory, samples nominally in [-1, 1].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Clip {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

impl Clip {
    pub fn new(samples: Vec<f32>, sample_rate: u32) -> Self {
        Clip {
            samples,
            sample_rate,
        }
    }

    pub fn duration_secs(&self) -> f32 {
        if self.sample_rate == 0 {
            return 0.0;
        }
        self.samples.len() as f32 / self.sample_rate as f32
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Band-limited (FFT) resampling. The resampler's startup delay is trimmed,
    /// so the output is aligned with the input and has
    /// `round(len * target / source)` samples.
    pub fn resample(&self, target_rate: u32) -> Result<Clip> {
        if target_rate == 0 || self.sample_rate == 0 {
            return Err(AudioError::InvalidArgument(format!(
                "cannot resample from {} Hz to {} Hz",
                self.sample_rate, target_rate
            )));
        }
        if target_rate == self.sample_rate || self.samples.is_empty() {
            return Ok(Clip::new(self.samples.clone(), target_rate));
        }
        let len = self.samples.len();
        let mut resampler = Fft::<f32>::new(
            self.sample_rate as usize,
            target_rate as usize,
            1024,
            1,
            FixedSync::Input,
        )
        .map_err(|e| AudioError::Resample(e.to_string()))?;
        let input = InterleavedSlice::new(&self.samples, 1, len)
            .map_err(|e| AudioError::Resample(e.to_string()))?;
        let out = resampler
            .process_all(&input, len, None)
            .map_err(|e| AudioError::Resample(e.to_string()))?;
        let mut samples = out.take_data();
        // process_all may round up by a frame; keep the length exact.
        let expected = ((len as u64 * target_rate as u64 + self.sample_rate as u64 / 2)
            / self.sample_rate as u64) as usize;
        samples.resize(expected, 0.0);
        Ok(Clip::new(samples, target_rate))
    }

    /// Encodes as a mono PCM16 WAV file.
    pub fn to_wav_bytes(&self) -> Result<Vec<u8>> {
        let mut cursor = Cursor::new(Vec::new());
        self.write_wav(&mut cursor)?;
        Ok(cursor.into_inner())
    }

    pub fn save_wav(&self, path: impl AsRef<Path>) -> Result<()> {
        let file = std::io::BufWriter::new(std::fs::File::create(path)?);
        self.write_wav(file)
    }

    fn write_wav<W: std::io::Write + std::io::Seek>(&self, w: W) -> Result<()> {
        if self.sample_rate == 0 {
            return Err(AudioError::InvalidArgument("sample rate is 0".into()));
        }
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: self.sample_rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::new(w, spec)?;
        {
            let mut i16w = writer.get_i16_writer(self.samples.len() as u32);
            for &s in &self.samples {
                i16w.write_sample(f32_to_i16(s));
            }
            i16w.flush()?;
        }
        writer.finalize()?;
        Ok(())
    }

    /// Decodes any integer (8 to 32 bit) or float WAV, down-mixing to mono.
    pub fn from_wav_bytes(bytes: &[u8]) -> Result<Clip> {
        Self::read_wav(hound::WavReader::new(Cursor::new(bytes))?)
    }

    pub fn load_wav(path: impl AsRef<Path>) -> Result<Clip> {
        Self::read_wav(hound::WavReader::open(path)?)
    }

    fn read_wav<R: std::io::Read>(mut reader: hound::WavReader<R>) -> Result<Clip> {
        let spec = reader.spec();
        if spec.channels == 0 || spec.sample_rate == 0 {
            return Err(AudioError::InvalidArgument(
                "WAV header has no channels or a zero sample rate".into(),
            ));
        }
        let interleaved: Vec<f32> = match spec.sample_format {
            hound::SampleFormat::Float => reader
                .samples::<f32>()
                .collect::<std::result::Result<_, _>>()?,
            hound::SampleFormat::Int => {
                let bits = spec.bits_per_sample;
                if !(1..=32).contains(&bits) {
                    return Err(AudioError::UnsupportedFormat(format!("{bits}-bit WAV")));
                }
                let scale = 1.0 / (1u64 << (bits - 1)) as f64;
                reader
                    .samples::<i32>()
                    .map(|s| s.map(|v| (f64::from(v) * scale) as f32))
                    .collect::<std::result::Result<_, _>>()?
            }
        };
        Ok(Clip::new(
            downmix(&interleaved, spec.channels as usize),
            spec.sample_rate,
        ))
    }
}

fn f32_to_i16(s: f32) -> i16 {
    let s = if s.is_finite() {
        s.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    (s * 32767.0).round() as i16
}

/// Averages interleaved channels into mono. A trailing partial frame is dropped.
pub fn downmix(interleaved: &[f32], channels: usize) -> Vec<f32> {
    match channels {
        0 => Vec::new(),
        1 => interleaved.to_vec(),
        n => {
            let inv = 1.0 / n as f32;
            interleaved
                .chunks_exact(n)
                .map(|f| f.iter().sum::<f32>() * inv)
                .collect()
        }
    }
}

/// A soft two-note chime (about 1 s at 48 kHz, peak about -9 dBFS) used to
/// check the output device. Deliberately quieter than full scale.
pub fn test_tone() -> Clip {
    const RATE: u32 = 48_000;
    const SECS: f32 = 1.0;
    const PEAK: f32 = 0.35;
    let n = (RATE as f32 * SECS) as usize;
    let rate = RATE as f32;
    let fade_in = (0.01 * rate) as usize;
    let fade_out = (0.08 * rate) as usize;

    // E5 then A5 (a rising fourth), each with a quiet octave partial and an
    // exponential decay, like a doorbell chime.
    let note = |t: f32, start: f32, freq: f32| -> f32 {
        if t < start {
            return 0.0;
        }
        let t = t - start;
        let attack = (t / 0.01).min(1.0);
        let env = attack * (-t * 4.0).exp();
        let w = std::f32::consts::TAU * freq * t;
        env * (w.sin() + 0.25 * (2.0 * w).sin() + 0.08 * (3.0 * w).sin())
    };

    let mut samples: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / rate;
            note(t, 0.0, 659.25) + note(t, 0.18, 880.0)
        })
        .collect();

    let max = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let gain = if max > 0.0 { PEAK / max } else { 0.0 };
    for (i, s) in samples.iter_mut().enumerate() {
        let fin = if i < fade_in {
            i as f32 / fade_in as f32
        } else {
            1.0
        };
        let fout = if i + fade_out > n {
            (n - i) as f32 / fade_out as f32
        } else {
            1.0
        };
        *s *= gain * fin * fout;
    }
    Clip::new(samples, RATE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn sine(freq: f32, rate: u32, secs: f32, amp: f32) -> Clip {
        let n = (rate as f32 * secs) as usize;
        Clip::new(
            (0..n)
                .map(|i| amp * (TAU * freq * i as f32 / rate as f32).sin())
                .collect(),
            rate,
        )
    }

    fn rms(s: &[f32]) -> f32 {
        (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
    }

    /// Frequency from upward zero crossings, with linear interpolation.
    fn estimate_freq(s: &[f32], rate: u32) -> f32 {
        let mut crossings = Vec::new();
        for i in 1..s.len() {
            if s[i - 1] < 0.0 && s[i] >= 0.0 {
                let frac = -s[i - 1] / (s[i] - s[i - 1]);
                crossings.push((i - 1) as f32 + frac);
            }
        }
        let periods = (crossings.len() - 1) as f32;
        periods * rate as f32 / (crossings[crossings.len() - 1] - crossings[0])
    }

    #[test]
    fn duration() {
        assert_eq!(Clip::new(vec![0.0; 24_000], 48_000).duration_secs(), 0.5);
        assert_eq!(Clip::new(vec![0.0; 10], 0).duration_secs(), 0.0);
    }

    #[test]
    fn wav_round_trip_pcm16() {
        let clip = sine(440.0, 22_050, 0.25, 0.8);
        let bytes = clip.to_wav_bytes().unwrap();
        let back = Clip::from_wav_bytes(&bytes).unwrap();
        assert_eq!(back.sample_rate, 22_050);
        assert_eq!(back.samples.len(), clip.samples.len());
        for (a, b) in clip.samples.iter().zip(&back.samples) {
            assert!((a - b).abs() < 1.0 / 16_000.0, "{a} vs {b}");
        }
    }

    #[test]
    fn wav_clamps_out_of_range() {
        let clip = Clip::new(vec![2.0, -2.0, f32::NAN], 8_000);
        let back = Clip::from_wav_bytes(&clip.to_wav_bytes().unwrap()).unwrap();
        assert!((back.samples[0] - 1.0).abs() < 1e-4);
        assert!((back.samples[1] + 1.0).abs() < 1e-4);
        assert_eq!(back.samples[2], 0.0);
    }

    #[test]
    fn wav_file_round_trip() {
        let dir = std::env::temp_dir().join(format!("cs-audio-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rt.wav");
        let clip = sine(1000.0, 16_000, 0.1, 0.5);
        clip.save_wav(&path).unwrap();
        let back = Clip::load_wav(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(back.samples.len(), clip.samples.len());
        assert_eq!(back.sample_rate, 16_000);
    }

    fn encode(
        spec: hound::WavSpec,
        write: impl FnOnce(&mut hound::WavWriter<&mut Cursor<Vec<u8>>>),
    ) -> Vec<u8> {
        let mut cur = Cursor::new(Vec::new());
        {
            let mut w = hound::WavWriter::new(&mut cur, spec).unwrap();
            write(&mut w);
            w.finalize().unwrap();
        }
        cur.into_inner()
    }

    #[test]
    fn reads_stereo_float_and_downmixes() {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 44_100,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let bytes = encode(spec, |w| {
            for (l, r) in [(0.5f32, -0.5f32), (1.0, 0.0), (0.2, 0.4)] {
                w.write_sample(l).unwrap();
                w.write_sample(r).unwrap();
            }
        });
        let clip = Clip::from_wav_bytes(&bytes).unwrap();
        assert_eq!(clip.sample_rate, 44_100);
        assert_eq!(clip.samples.len(), 3);
        let expected = [0.0, 0.5, 0.3];
        for (a, b) in clip.samples.iter().zip(expected) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn reads_int_24_and_8_bit() {
        let spec24 = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        };
        let bytes = encode(spec24, |w| {
            w.write_sample(1 << 22).unwrap(); // 0.5
            w.write_sample(-(1 << 23)).unwrap(); // -1.0
        });
        let clip = Clip::from_wav_bytes(&bytes).unwrap();
        assert!((clip.samples[0] - 0.5).abs() < 1e-6);
        assert!((clip.samples[1] + 1.0).abs() < 1e-6);

        let spec8 = hound::WavSpec {
            bits_per_sample: 8,
            ..spec24
        };
        let bytes = encode(spec8, |w| {
            w.write_sample(64i8).unwrap();
        });
        let clip = Clip::from_wav_bytes(&bytes).unwrap();
        assert!((clip.samples[0] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn rejects_garbage() {
        assert!(matches!(
            Clip::from_wav_bytes(b"not a wav file"),
            Err(AudioError::Wav(_))
        ));
    }

    #[test]
    fn downmix_averages_channels() {
        assert_eq!(downmix(&[1.0, 0.0, 0.5, 0.5], 2), vec![0.5, 0.5]);
        assert_eq!(downmix(&[0.3, 0.3, 0.3, 9.0], 3), vec![0.3]);
        assert_eq!(downmix(&[0.1, 0.2], 1), vec![0.1, 0.2]);
        assert!(downmix(&[1.0], 0).is_empty());
    }

    fn check_resample(from: u32, to: u32, freq: f32) {
        let clip = sine(freq, from, 1.0, 0.5);
        let out = clip.resample(to).unwrap();
        assert_eq!(out.sample_rate, to);
        assert_eq!(out.samples.len(), to as usize, "{from}->{to}");
        // Ignore the edges, where the band-limited filter rings.
        let mid = &out.samples[to as usize / 10..to as usize * 9 / 10];
        let f = estimate_freq(mid, to);
        assert!((f - freq).abs() / freq < 0.002, "{from}->{to}: {f} Hz");
        let a = rms(mid) * std::f32::consts::SQRT_2;
        assert!((a - 0.5).abs() < 0.01, "{from}->{to}: amplitude {a}");
    }

    #[test]
    fn resample_preserves_sine() {
        check_resample(48_000, 16_000, 440.0);
        check_resample(44_100, 16_000, 1000.0);
        check_resample(24_000, 48_000, 440.0);
        check_resample(24_000, 44_100, 3000.0);
        check_resample(16_000, 48_000, 200.0);
    }

    #[test]
    fn resample_is_aligned() {
        // An impulse in the middle must stay roughly in the middle.
        let mut s = vec![0.0f32; 48_000];
        s[24_000] = 1.0;
        let out = Clip::new(s, 48_000).resample(16_000).unwrap();
        let (idx, _) = out
            .samples
            .iter()
            .enumerate()
            .fold((0, 0.0f32), |(bi, bv), (i, &v)| {
                if v.abs() > bv { (i, v.abs()) } else { (bi, bv) }
            });
        assert!((idx as i64 - 8_000).abs() <= 2, "impulse at {idx}");
    }

    #[test]
    fn resample_edge_cases() {
        let empty = Clip::new(vec![], 44_100).resample(16_000).unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.sample_rate, 16_000);
        let same = sine(440.0, 16_000, 0.1, 0.5);
        assert_eq!(same.resample(16_000).unwrap(), same);
        assert!(same.resample(0).is_err());
        let short = Clip::new(vec![0.5; 3], 48_000).resample(16_000).unwrap();
        assert_eq!(short.samples.len(), 1);
    }

    #[test]
    fn test_tone_is_gentle() {
        let t = test_tone();
        assert!((0.8..=1.5).contains(&t.duration_secs()));
        let peak = t.samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.1 && peak <= 0.5, "peak {peak}");
        // Faded in and out: no click at either end.
        assert!(t.samples[0].abs() < 1e-3);
        assert!(t.samples[t.samples.len() - 1].abs() < 1e-3);
        let first_ms = &t.samples[..48];
        assert!(first_ms.iter().all(|s| s.abs() < 0.05));
        assert!(t.samples.iter().all(|s| s.is_finite()));
    }
}
