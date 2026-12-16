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

//! Spectra for the assistant's presence (api.ts, "assistant: presence
//! spectra"): 24 log-spaced bands from 80 Hz to 8 kHz, one byte each.
//!
//! Pure analysis, no threads: [`SpectrumAnalyzer`] analyses one window,
//! [`SpectrumStream`] turns a live stream into overlapping frames about 30
//! times per second, and [`speech_track`] analyses a whole clip at a fixed
//! hop for the UI to play back against its own clock.
//!
//! The FFT is `realfft` (over `rustfft`), already in the dependency tree
//! through `rubato`, so it adds no crate to the build.

use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

use crate::error::{AudioError, Result};
use crate::level::{MIN_DB, amplitude_to_db};

/// Bands in every frame.
pub const SPECTRUM_BANDS: usize = 24;
pub const SPECTRUM_MIN_HZ: f32 = 80.0;
pub const SPECTRUM_MAX_HZ: f32 = 8000.0;
/// dBFS mapped to 0 and to 255.
pub const SPECTRUM_FLOOR_DB: f32 = -70.0;
pub const SPECTRUM_CEIL_DB: f32 = -10.0;
/// Microphone frames per second.
pub const MIC_SPECTRUM_RATE_HZ: u32 = 30;
/// Hop of a speech track.
pub const SPEECH_TRACK_HOP_MS: u32 = 20;
/// Bytes per speech-track frame: the envelope, then the bands.
pub const SPEECH_TRACK_STRIDE: usize = 1 + SPECTRUM_BANDS;

/// About 40 ms, rounded up to a power of two: 2048 at 44.1/48 kHz, 1024 at
/// 22.05/24 kHz (and at 16 kHz).
pub fn spectrum_window_len(sample_rate: u32) -> usize {
    ((sample_rate as f64 * 0.04).ceil() as usize)
        .max(64)
        .next_power_of_two()
}

/// Edge `i` of the bands: `MIN * (MAX / MIN) ^ (i / BANDS)`, 25 edges.
pub fn band_edges() -> [f32; SPECTRUM_BANDS + 1] {
    let ratio = (SPECTRUM_MAX_HZ / SPECTRUM_MIN_HZ) as f64;
    std::array::from_fn(|i| {
        (SPECTRUM_MIN_HZ as f64 * ratio.powf(i as f64 / SPECTRUM_BANDS as f64)) as f32
    })
}

/// dBFS to a band byte: [-70, -10] to 0..255, clamped, rounded.
pub fn band_byte(db: f32) -> u8 {
    scale_byte(db, SPECTRUM_FLOOR_DB, SPECTRUM_CEIL_DB)
}

/// RMS dBFS to a speech-track envelope byte: [-60, 0] to 0..255.
pub fn envelope_byte(rms_db: f32) -> u8 {
    scale_byte(rms_db, MIN_DB, 0.0)
}

fn scale_byte(db: f32, floor: f32, ceil: f32) -> u8 {
    if db.is_nan() {
        return 0;
    }
    let x = ((db - floor) / (ceil - floor)).clamp(0.0, 1.0);
    (x * 255.0).round() as u8
}

/// One analysed window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectrumFrame {
    /// Band values 0..255, lowest band first.
    pub bands: [u8; SPECTRUM_BANDS],
    /// RMS of the window's samples (not windowed) in dBFS, clamped to
    /// [-60, 0], as `Level::rms_db`.
    pub rms_db: f32,
}

/// Which bins a band averages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BandBins {
    start: usize,
    end: usize,
}

/// Bins whose centre falls in `[lo, hi)`; a band with none takes the bin
/// nearest its (geometric) centre.
fn band_bins(sample_rate: u32, n: usize) -> [BandBins; SPECTRUM_BANDS] {
    let edges = band_edges();
    let bin_hz = sample_rate as f64 / n as f64;
    let last = n / 2;
    std::array::from_fn(|b| {
        let (lo, hi) = (edges[b] as f64, edges[b + 1] as f64);
        let start = ((lo / bin_hz).ceil() as usize).min(last + 1);
        // Exclusive: the first bin whose centre is at or past `hi`.
        let end = ((hi / bin_hz).ceil() as usize).min(last + 1);
        if end > start {
            BandBins { start, end }
        } else {
            let k = (((lo * hi).sqrt() / bin_hz).round() as usize).min(last);
            BandBins {
                start: k,
                end: k + 1,
            }
        }
    })
}

/// Hann window, power spectrum normalised so that a full-scale sine centred
/// on a bin reads 0 dB in that bin, 24 bands of mean bin power.
///
/// A band's value is a mean over its bins (a spectral density), so white
/// noise reads flat across the bands; a pure tone in a wide band reads
/// lower than 0 dB: about `10 log10(1.5 A² / bins)` (1.5 is the Hann
/// window's noise bandwidth in bins).
pub struct SpectrumAnalyzer {
    n: usize,
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    input: Vec<f32>,
    output: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    /// Divides |X|² so a bin-centred full-scale sine is 1.
    norm: f32,
    bands: [BandBins; SPECTRUM_BANDS],
}

impl SpectrumAnalyzer {
    pub fn new(sample_rate: u32) -> Result<Self> {
        if sample_rate == 0 {
            return Err(AudioError::InvalidArgument(
                "sample rate must be positive".into(),
            ));
        }
        let n = spectrum_window_len(sample_rate);
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(n);
        let window: Vec<f32> = (0..n)
            .map(|i| {
                let x = std::f64::consts::TAU * i as f64 / n as f64;
                (0.5 - 0.5 * x.cos()) as f32
            })
            .collect();
        let half_sum: f64 = window.iter().map(|&w| w as f64).sum::<f64>() / 2.0;
        Ok(Self {
            n,
            input: fft.make_input_vec(),
            output: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            fft,
            window,
            norm: (half_sum * half_sum) as f32,
            bands: band_bins(sample_rate, n),
        })
    }

    pub fn window_len(&self) -> usize {
        self.n
    }

    /// Power of each bin (0..=n/2) of `samples`, normalised as above.
    /// Shorter input is zero-padded at the end; longer input is cut.
    fn power(&mut self, samples: &[f32]) -> impl Iterator<Item = f32> + '_ {
        let len = samples.len().min(self.n);
        for (i, x) in self.input.iter_mut().enumerate() {
            let s = if i < len { samples[i] } else { 0.0 };
            *x = if s.is_finite() { s } else { 0.0 } * self.window[i];
        }
        if self
            .fft
            .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
            .is_err()
        {
            // Buffers come from the plan itself: lengths always match.
            self.output.fill(Complex::new(0.0, 0.0));
        }
        let norm = self.norm;
        self.output.iter().map(move |c| c.norm_sqr() / norm)
    }

    /// Analyses one window of `samples` (see the type's doc).
    pub fn analyse(&mut self, samples: &[f32]) -> SpectrumFrame {
        let len = samples.len().min(self.n);
        let sum_sq: f64 = samples[..len]
            .iter()
            .filter(|s| s.is_finite())
            .map(|&s| (s as f64) * (s as f64))
            .sum();
        let rms = if len == 0 {
            0.0
        } else {
            (sum_sq / len as f64).sqrt() as f32
        };
        let bands_bins = self.bands;
        let power: Vec<f32> = self.power(samples).collect();
        let bands = std::array::from_fn(|b| {
            let BandBins { start, end } = bands_bins[b];
            let bins = &power[start.min(power.len())..end.min(power.len())];
            let mean = bins.iter().map(|&p| p as f64).sum::<f64>() / bins.len().max(1) as f64;
            band_byte((10.0 * (mean + 1e-20).log10()) as f32)
        });
        SpectrumFrame {
            bands,
            rms_db: amplitude_to_db(rms),
        }
    }
}

/// A live stream cut into overlapping windows, one frame every hop (1/30 s).
pub struct SpectrumStream {
    analyzer: SpectrumAnalyzer,
    /// The last `n` samples, oldest first (zeros before the stream began).
    ring: Vec<f32>,
    hop: usize,
    since: usize,
}

impl SpectrumStream {
    pub fn new(sample_rate: u32) -> Result<Self> {
        let analyzer = SpectrumAnalyzer::new(sample_rate)?;
        let n = analyzer.window_len();
        Ok(Self {
            ring: vec![0.0; n],
            analyzer,
            hop: ((sample_rate / MIC_SPECTRUM_RATE_HZ) as usize).max(1),
            since: 0,
        })
    }

    /// Feeds samples; returns the frames whose hop completed in them.
    pub fn push(&mut self, samples: &[f32]) -> Vec<SpectrumFrame> {
        let mut out = Vec::new();
        let mut rest = samples;
        while !rest.is_empty() {
            let take = (self.hop - self.since).min(rest.len());
            let (now, later) = rest.split_at(take);
            let n = self.ring.len();
            if take >= n {
                self.ring.copy_from_slice(&now[take - n..]);
            } else {
                self.ring.copy_within(take.., 0);
                self.ring[n - take..].copy_from_slice(now);
            }
            self.since += take;
            rest = later;
            if self.since == self.hop {
                self.since = 0;
                out.push(self.analyzer.analyse(&self.ring));
            }
        }
        out
    }

    /// Forgets the past (after a pause): the next window starts from zeros.
    pub fn reset(&mut self) {
        self.ring.fill(0.0);
        self.since = 0;
    }
}

/// A whole clip's spectrum, frame `i` covering `[i * hop, i * hop + window)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeechTrackData {
    pub hop_ms: u32,
    pub frame_count: usize,
    pub duration_secs: f64,
    /// `frame_count * SPEECH_TRACK_STRIDE` bytes: per frame, the envelope
    /// (`envelope_byte` of the window's RMS) then the band bytes.
    pub frames: Vec<u8>,
}

/// Analyses `samples` (mono, `sample_rate`) every `hop_ms` (the hop is
/// rounded to whole samples). Windows past the end are zero-padded; there
/// are `ceil(len / hop)` frames.
pub fn speech_track(samples: &[f32], sample_rate: u32, hop_ms: u32) -> Result<SpeechTrackData> {
    if hop_ms == 0 {
        return Err(AudioError::InvalidArgument("hop must be positive".into()));
    }
    let mut analyzer = SpectrumAnalyzer::new(sample_rate)?;
    let hop = ((sample_rate as u64 * hop_ms as u64 + 500) / 1000).max(1) as usize;
    let n = analyzer.window_len();
    let frame_count = samples.len().div_ceil(hop);
    let mut frames = Vec::with_capacity(frame_count * SPEECH_TRACK_STRIDE);
    for i in 0..frame_count {
        let a = i * hop;
        let f = analyzer.analyse(&samples[a..(a + n).min(samples.len())]);
        frames.push(envelope_byte(f.rms_db));
        frames.extend_from_slice(&f.bands);
    }
    Ok(SpeechTrackData {
        hop_ms,
        frame_count,
        duration_secs: samples.len() as f64 / sample_rate as f64,
        frames,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, amp: f32, rate: u32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / rate as f32).sin())
            .collect()
    }

    fn noise(amp: f32, len: usize) -> Vec<f32> {
        let mut s = 0x2545_F491_4F6C_DD1Du64;
        (0..len)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                amp * (2.0 * ((s >> 11) as f32 / (1u64 << 53) as f32) - 1.0)
            })
            .collect()
    }

    fn argmax(b: &[u8]) -> usize {
        b.iter()
            .enumerate()
            .max_by_key(|(_, v)| **v)
            .map(|(i, _)| i)
            .unwrap()
    }

    fn byte_to_db(v: u8) -> f32 {
        SPECTRUM_FLOOR_DB + v as f32 / 255.0 * (SPECTRUM_CEIL_DB - SPECTRUM_FLOOR_DB)
    }

    #[test]
    fn window_sizes() {
        assert_eq!(spectrum_window_len(48_000), 2048);
        assert_eq!(spectrum_window_len(44_100), 2048);
        assert_eq!(spectrum_window_len(24_000), 1024);
        assert_eq!(spectrum_window_len(22_050), 1024);
        assert_eq!(spectrum_window_len(16_000), 1024);
    }

    #[test]
    fn edges_are_log_spaced() {
        let e = band_edges();
        assert!((e[0] - 80.0).abs() < 1e-3);
        assert!((e[24] - 8000.0).abs() < 1e-2);
        assert!((e[12] - 800.0).abs() < 1e-2);
        for w in e.windows(2) {
            assert!((w[1] / w[0] - 100f32.powf(1.0 / 24.0)).abs() < 1e-4);
        }
    }

    #[test]
    fn every_band_has_bins_in_order() {
        for rate in [48_000, 44_100, 24_000, 22_050] {
            let n = spectrum_window_len(rate);
            let bins = band_bins(rate, n);
            let bin_hz = rate as f32 / n as f32;
            for (b, r) in bins.iter().enumerate() {
                assert!(r.end > r.start, "{rate} band {b}");
                assert!(r.end <= n / 2 + 1);
            }
            // Bands wide enough to hold bins do not overlap and hold
            // exactly the bins whose centre is inside.
            let e = band_edges();
            for (b, r) in bins.iter().enumerate() {
                if e[b + 1] - e[b] > 2.0 * bin_hz {
                    assert!(r.start as f32 * bin_hz >= e[b]);
                    assert!(((r.end - 1) as f32) * bin_hz < e[b + 1]);
                    assert!((r.end as f32) * bin_hz >= e[b + 1]);
                }
            }
        }
    }

    #[test]
    fn mapping_bytes() {
        assert_eq!(band_byte(-70.0), 0);
        assert_eq!(band_byte(-100.0), 0);
        assert_eq!(band_byte(-10.0), 255);
        assert_eq!(band_byte(5.0), 255);
        assert_eq!(band_byte(-40.0), 128);
        assert_eq!(band_byte(f32::NAN), 0);
        assert_eq!(envelope_byte(-60.0), 0);
        assert_eq!(envelope_byte(0.0), 255);
        assert_eq!(envelope_byte(-30.0), 128);
    }

    #[test]
    fn full_scale_sine_reads_0_db_in_its_bin() {
        for rate in [48_000u32, 24_000] {
            let mut a = SpectrumAnalyzer::new(rate).unwrap();
            let n = a.window_len();
            let k = 100;
            let f = k as f32 * rate as f32 / n as f32;
            let s = sine(f, 1.0, rate, n);
            let p: Vec<f32> = a.power(&s).collect();
            let db = 10.0 * p[k].log10();
            assert!(db.abs() < 0.05, "{rate}: {db}");
        }
    }

    #[test]
    fn sine_lands_in_its_band_at_the_expected_level() {
        let edges = band_edges();
        for rate in [48_000u32, 44_100, 24_000, 22_050] {
            let mut a = SpectrumAnalyzer::new(rate).unwrap();
            let n = a.window_len();
            let bins = band_bins(rate, n);
            for band in [6usize, 12, 18, 22] {
                let centre = (edges[band] * edges[band + 1]).sqrt();
                let amp = 0.1;
                let fr = a.analyse(&sine(centre, amp, rate, n));
                assert_eq!(argmax(&fr.bands), band, "{rate} Hz, band {band}");
                let width = (bins[band].end - bins[band].start) as f32;
                let expect = 10.0 * (1.5 * amp * amp / width).log10();
                let got = byte_to_db(fr.bands[band]);
                // A byte is 0.24 dB; the main lobe may lose a little at an edge.
                assert!(
                    (got - expect).abs() < 1.5,
                    "{rate} Hz band {band}: {got} vs {expect}"
                );
                assert!((fr.rms_db - amplitude_to_db(amp / 2f32.sqrt())).abs() < 0.2);
            }
        }
    }

    #[test]
    fn silence_is_zero() {
        let mut a = SpectrumAnalyzer::new(48_000).unwrap();
        let f = a.analyse(&vec![0.0; 2048]);
        assert_eq!(f.bands, [0; SPECTRUM_BANDS]);
        assert_eq!(f.rms_db, MIN_DB);
        let f = a.analyse(&[]);
        assert_eq!(f.bands, [0; SPECTRUM_BANDS]);
        let f = a.analyse(&[f32::NAN; 2048]);
        assert_eq!(f.bands, [0; SPECTRUM_BANDS]);
    }

    #[test]
    fn white_noise_is_flat() {
        for rate in [48_000u32, 24_000] {
            let mut a = SpectrumAnalyzer::new(rate).unwrap();
            let n = a.window_len();
            let s = noise(0.5, n * 64);
            // Average 64 windows in dB: one window of noise is ragged.
            let mut sum = [0f32; SPECTRUM_BANDS];
            for w in s.chunks(n) {
                let f = a.analyse(w);
                for (acc, v) in sum.iter_mut().zip(f.bands) {
                    *acc += byte_to_db(v);
                }
            }
            let mean: Vec<f32> = sum.iter().map(|v| v / 64.0).collect();
            // Uniform noise of amplitude A has variance A²/3 spread over
            // n/2 bins: per bin power ~ (A²/3) * 1.5 / (n/2) normalised.
            let expect = 10.0 * ((0.25f32 / 3.0) * 1.5 * 2.0 / n as f32).log10() + 0.0;
            // Bands with one bin fluctuate more; look at the wider ones.
            let wide = &mean[8..];
            let lo = wide.iter().cloned().fold(f32::MAX, f32::min);
            let hi = wide.iter().cloned().fold(f32::MIN, f32::max);
            assert!(hi - lo < 3.0, "{rate}: {mean:?}");
            assert!(
                (wide.iter().sum::<f32>() / wide.len() as f32 - expect).abs() < 3.0,
                "{rate}: {mean:?} vs {expect}"
            );
            assert!(
                mean[..8].iter().all(|v| (v - expect).abs() < 8.0),
                "{mean:?}"
            );
        }
    }

    #[test]
    fn stream_emits_one_frame_per_hop_whatever_the_chunks() {
        let rate = 48_000;
        let s = sine(1000.0, 0.5, rate, rate as usize);
        let mut whole = SpectrumStream::new(rate).unwrap();
        let a = whole.push(&s);
        assert_eq!(a.len(), 30);
        let mut chunked = SpectrumStream::new(rate).unwrap();
        let b: Vec<_> = s.chunks(441).flat_map(|c| chunked.push(c)).collect();
        assert_eq!(a, b);
        // Once the window is full, frames find the tone.
        let band = argmax(&a[29].bands);
        let e = band_edges();
        assert!(e[band] <= 1000.0 && 1000.0 < e[band + 1]);
        whole.reset();
        assert_eq!(whole.push(&vec![0.0; 1600])[0].bands, [0; SPECTRUM_BANDS]);
    }

    #[test]
    fn speech_track_layout() {
        let rate = 24_000;
        // 0.5 s of tone then 0.5 s of silence.
        let mut s = sine(440.0, 0.5, rate, 12_000);
        s.extend(vec![0.0; 12_000]);
        let t = speech_track(&s, rate, SPEECH_TRACK_HOP_MS).unwrap();
        assert_eq!(t.frame_count, 50);
        assert_eq!(t.frames.len(), 50 * SPEECH_TRACK_STRIDE);
        assert!((t.duration_secs - 1.0).abs() < 1e-9);
        let env = |i: usize| t.frames[i * SPEECH_TRACK_STRIDE];
        // RMS of a 0.5 sine: -9 dBFS, i.e. 217.
        assert!((env(5) as i32 - 217).abs() <= 1, "{}", env(5));
        assert_eq!(env(49), 0);
        assert!(
            t.frames[49 * SPEECH_TRACK_STRIDE + 1..]
                .iter()
                .all(|&b| b == 0)
        );
        assert!(speech_track(&s, rate, 0).is_err());
        assert!(speech_track(&s, 0, 20).is_err());
        let empty = speech_track(&[], rate, 20).unwrap();
        assert_eq!((empty.frame_count, empty.frames.len()), (0, 0));
        // 22.05 kHz: a hop of 441 samples.
        assert_eq!(
            speech_track(&[0.0; 442], 22_050, 20).unwrap().frame_count,
            2
        );
    }
}
