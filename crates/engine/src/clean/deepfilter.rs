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

//! DeepFilterNet 3, a speech denoiser, as the reference cleaner (see
//! AGENTS.md, "Cleaning a reference", for why this one).
//!
//! It runs in process: upstream's libDF (`deep_filter`, pinned to v0.5.6)
//! with its pure Rust ONNX runtime (tract), on the CPU, one clip at a time.
//! The model, an 8 MB `.tar.gz` of three ONNX graphs and a config, is
//! downloaded by [`AudioCleaner::install`] (pinned commit, size and SHA-256)
//! into `models/cleaners/deepfilternet3/`, loaded for each clean and freed
//! after it: about 50 MB while it runs, so it unloads nothing (see the
//! memory rule in AGENTS.md).
//!
//! What it removes, honestly: steady and non-speech background (hiss, hum,
//! room, traffic), and music quiet enough to sit well under the voice (the
//! trial took the user's excerpt from -41 to -61 dB between words). It is
//! not a source separator: loud music and a second speaker stay, and under
//! loud music it starts to take energy from the voice itself.
//!
//! What the seam asks, and how it is kept:
//! - Same length, rate and timing: the network works at 48 kHz in frames of
//!   480 samples, 1440 samples late (STFT overlap plus two frames of
//!   lookahead). The clip is resampled to 48 kHz with the engine's
//!   resampler, padded at the end by that delay, filtered, the delay cut off
//!   the front, resampled back, and cut to the input's length.
//! - Floats all the way: nothing goes through 16-bit, and the output never
//!   exceeds full scale (see [`match_level`]).
//! - No loudness jump against the original: the output's level over the
//!   speech is matched to the input's.
//! - A conservative attenuation limit, so the voice is not thinned for the
//!   sake of a few more dB of silence ([`ATTEN_LIM_DB`]).

use super::{AudioCleaner, CleanProgressFn, CleanTarget, CleanerSpec};
use crate::error::{EngineError, Result};
use crate::models::{DownloadProgress, ModelStore, PinnedFile};
use crate::zonos::audio::{Mono, resample};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

pub const DEEPFILTERNET3: CleanerSpec = CleanerSpec {
    id: "deepfilternet3",
    name: "DeepFilterNet 3",
    removes: &[CleanTarget::Noise],
    download_bytes: MODEL_FILE.size,
    licence: "MIT OR Apache-2.0",
    attribution: Some("DeepFilterNet by Hendrik Schröter et al."),
    memory: crate::facts::MemoryNeed::Measured {
        min_bytes: 50_000_000,
        max_bytes: 50_000_000,
        note: "peak memory of upstream's deep-filter 0.5.6 (the same libDF and model) \
               cleaning a 15.7 s excerpt in the denoise trial of 2026-11-21 on the M2 Pro \
               (~/Dev/denoise-trial/RESULTS.md): 0.05 GB",
    },
};

/// The model archive at upstream's v0.5.6 tag (the git blob is
/// `1c4f4ffe1015fbb4541433cf291234ca32338871`; a plain file, not LFS).
pub const MODEL_FILE: PinnedFile = PinnedFile {
    path: "DeepFilterNet3_onnx.tar.gz",
    size: 7_983_136,
    sha256: "c94d91f70911001c946e0fabb4aa9adc37045f45a03b56008cb0c8244cb63616",
};

/// Pinned to the commit of the v0.5.6 tag, not the tag: a tag can move.
pub const MODEL_URL: &str = "https://raw.githubusercontent.com/Rikorose/DeepFilterNet/978576aa8400552a4ce9730838c635aa30db5e61/models/DeepFilterNet3_onnx.tar.gz";

/// Development shortcut: a copy of [`MODEL_FILE`] on disk. When set, install
/// copies it (after checking its size and SHA-256) instead of downloading.
pub const MODEL_PATH_VAR: &str = "CLONE_STUDIO_DEEPFILTER_MODEL";

/// The rate the network runs at.
pub const MODEL_RATE: u32 = 48_000;

/// How much the network may take off any time-frequency bin, in dB: the
/// noisy signal is mixed back in at this level (upstream's `--atten-lim`;
/// its docs give 12 dB as an example of a mild limit; its default, 100, is
/// none). Measured with `examples/deepfilter_check.rs` on the user's
/// excerpt (A) and its loud-music variant (E), level-matched:
///
/// | limit | A between words | A voice, 1-3 kHz | E between words | E voice, 1-3 kHz |
/// |---|---|---|---|---|
/// | none | -60.6 dB | -0.32 dB | -49.5 dB | -1.65 dB |
/// | 24 dB | -57.6 dB | -0.30 dB | -43.7 dB | -1.47 dB |
/// | 12 dB | -51.3 dB | -0.25 dB | -33.5 dB | -0.76 dB |
///
/// (A itself is at -41.4 dB between words, E at -22.6 dB.) 24 dB keeps
/// most of the cleaning the user heard and approved (16 dB off the
/// background between words instead of 19), while the bins the network
/// judges pure noise keep a floor instead of going to near silence, which
/// is where a mask can sound metallic. It is not what protects the voice:
/// on a clean excerpt the network hardly touches it at any limit, and
/// under loud music it takes 1.5 dB out of 1 to 3 kHz even so.
pub const ATTEN_LIM_DB: f32 = 24.0;

/// The network's settings, apart from the model. The defaults are
/// [`DfSettings::CONSERVATIVE`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DfSettings {
    /// See [`ATTEN_LIM_DB`]; 100 or more means no limit.
    pub atten_lim_db: f32,
    /// Below this local SNR (dB) a frame is taken for pure noise: the mask
    /// goes to zero (then the attenuation limit applies).
    pub min_db_thresh: f32,
    /// Above this local SNR the frame is clean speech: left untouched.
    pub max_db_erb_thresh: f32,
    /// Above this local SNR only the first stage (band gains) runs, not the
    /// deep filter.
    pub max_db_df_thresh: f32,
    /// Upstream's post-filter "slightly over-attenuates very noisy
    /// sections": 0 keeps it off.
    pub post_filter_beta: f32,
}

impl DfSettings {
    /// What the app uses: the `deep-filter` binary's thresholds (-15, 35,
    /// 35, as the trial ran it), the attenuation limit, no post-filter.
    /// libDF's own `RuntimeParams` defaults (-10, 30, 20) look gentler on
    /// paper (more frames skipped) but measured worse on the user's
    /// excerpt: 2.5 dB out of the voice's 1 to 3 kHz band and 4 dB under
    /// 100 Hz, against 0.3 dB at most with these (`deepfilter_check`).
    pub const CONSERVATIVE: DfSettings = DfSettings {
        atten_lim_db: ATTEN_LIM_DB,
        min_db_thresh: -15.0,
        max_db_erb_thresh: 35.0,
        max_db_df_thresh: 35.0,
        post_filter_beta: 0.0,
    };

    /// The `deep-filter` binary's defaults, as the trial ran it (`-D`, no
    /// other flag). For comparisons only.
    pub const BINARY_DEFAULTS: DfSettings = DfSettings {
        atten_lim_db: 100.0,
        min_db_thresh: -15.0,
        max_db_erb_thresh: 35.0,
        max_db_df_thresh: 35.0,
        post_filter_beta: 0.0,
    };
}

impl Default for DfSettings {
    fn default() -> Self {
        Self::CONSERVATIVE
    }
}

/// Where the model comes from (a field so tests can serve their own).
#[derive(Debug, Clone)]
pub struct ModelSource {
    pub url: String,
    pub file: PinnedFile,
}

impl Default for ModelSource {
    fn default() -> Self {
        Self {
            url: MODEL_URL.to_string(),
            file: MODEL_FILE,
        }
    }
}

/// The DeepFilterNet 3 cleaner.
#[derive(Debug, Clone)]
pub struct DeepFilterNet3 {
    pub settings: DfSettings,
    pub source: ModelSource,
    /// A local copy of the model to install from ([`MODEL_PATH_VAR`]).
    pub dev_model: Option<PathBuf>,
}

impl DeepFilterNet3 {
    /// The cleaner users get: conservative settings, the pinned download,
    /// and the development shortcut if [`MODEL_PATH_VAR`] is set.
    pub fn from_env() -> Self {
        Self {
            settings: DfSettings::CONSERVATIVE,
            source: ModelSource::default(),
            dev_model: std::env::var_os(MODEL_PATH_VAR)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
        }
    }

    /// Where the model archive is (or will be).
    pub fn model_path(&self, models: &ModelStore) -> PathBuf {
        self.dir(models).join(self.source.file.path)
    }

    /// Loads the model and makes a fresh filter (a few hundred ms: tract
    /// optimises the three graphs). Blocking.
    pub fn load(&self, models: &ModelStore) -> Result<TractFilter> {
        TractFilter::load(&self.model_path(models), &self.settings)
    }
}

#[async_trait::async_trait]
impl AudioCleaner for DeepFilterNet3 {
    fn spec(&self) -> &CleanerSpec {
        &DEEPFILTERNET3
    }

    fn installed(&self, models: &ModelStore) -> bool {
        std::fs::metadata(self.model_path(models))
            .is_ok_and(|m| m.is_file() && m.len() == self.source.file.size)
    }

    async fn install(
        &self,
        models: &ModelStore,
        progress: &(dyn Fn(DownloadProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let dest = self.model_path(models);
        let file = self.source.file;
        if let Some(src) = &self.dev_model {
            let (src, dest2) = (src.clone(), dest.clone());
            tokio::task::spawn_blocking(move || copy_checked(&src, &dest2, &file))
                .await
                .map_err(|e| EngineError::Internal(format!("install task: {e}")))??;
            progress(DownloadProgress {
                downloaded_bytes: file.size,
                total_bytes: file.size,
                file: String::new(),
            });
            return Ok(());
        }
        models
            .ensure_url(
                &self.source.url,
                file.path,
                file.size,
                Some(file.sha256),
                &dest,
                progress,
                cancel,
            )
            .await
    }

    fn clean(
        &self,
        models: &ModelStore,
        samples: &[f32],
        sample_rate: u32,
        progress: CleanProgressFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<Vec<f32>> {
        if cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        let mut filter = self.load(models)?;
        progress(0.05);
        denoise(&mut filter, samples, sample_rate, progress, cancel)
    }
}

/// Copies the development copy of the model into place, refusing one that
/// is not the pinned file.
fn copy_checked(src: &Path, dest: &Path, file: &PinnedFile) -> Result<()> {
    let len = std::fs::metadata(src)
        .map_err(|e| EngineError::io(src, e))?
        .len();
    let sha = crate::models::sha256_file(src).map_err(|e| EngineError::io(src, e))?;
    if len != file.size || !sha.eq_ignore_ascii_case(file.sha256) {
        return Err(EngineError::Download {
            file: file.path.to_string(),
            reason: format!(
                "{} ({MODEL_PATH_VAR}) is not the pinned model ({len} bytes, sha256 {sha})",
                src.display()
            ),
        });
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| EngineError::io(parent, e))?;
    }
    let mut part = dest.as_os_str().to_os_string();
    part.push(".part");
    let part = PathBuf::from(part);
    std::fs::copy(src, &part).map_err(|e| EngineError::io(&part, e))?;
    std::fs::rename(&part, dest).map_err(|e| EngineError::io(dest, e))?;
    log::info!("DeepFilterNet 3 model copied from {}", src.display());
    Ok(())
}

// ---------------------------------------------------------------- the filter

/// What [`denoise`] needs from the network: hop-sized frames at
/// [`MODEL_RATE`], each output frame `delay` samples behind its input.
pub trait FrameFilter {
    fn hop(&self) -> usize;
    fn delay(&self) -> usize;
    /// Filters one frame of `hop()` samples. Never sees a frame quieter
    /// than [`QUIET_FRAME_MS`] (see [`lift_quiet_frames`]).
    fn process(&mut self, input: &[f32], output: &mut [f32]) -> Result<()>;
}

/// libDF's streaming model.
pub struct TractFilter {
    model: df::tract::DfTract,
}

impl TractFilter {
    /// Blocking.
    pub fn load(path: &Path, s: &DfSettings) -> Result<Self> {
        if !path.is_file() {
            return Err(EngineError::NoCleaner);
        }
        let params = df::tract::DfParams::new(path.to_path_buf()).map_err(|e| {
            EngineError::CleanerFailed(format!("could not read DeepFilterNet 3: {e:#}"))
        })?;
        let mut rp = df::tract::RuntimeParams::default_with_ch(1)
            .with_atten_lim(s.atten_lim_db)
            .with_thresholds(s.min_db_thresh, s.max_db_erb_thresh, s.max_db_df_thresh);
        if s.post_filter_beta > 0.0 {
            rp = rp.with_post_filter(s.post_filter_beta);
        }
        let model = df::tract::DfTract::new(params, &rp).map_err(|e| {
            EngineError::CleanerFailed(format!("could not load DeepFilterNet 3: {e:#}"))
        })?;
        if model.sr != MODEL_RATE as usize || model.hop_size == 0 {
            return Err(EngineError::CleanerFailed(format!(
                "unexpected DeepFilterNet model: {} Hz, hop {}",
                model.sr, model.hop_size
            )));
        }
        Ok(Self { model })
    }
}

impl FrameFilter for TractFilter {
    fn hop(&self) -> usize {
        self.model.hop_size
    }

    /// The STFT's overlap plus the model's lookahead, as upstream's own
    /// delay compensation (`deep-filter -D`) computes it.
    fn delay(&self) -> usize {
        self.model.fft_size - self.model.hop_size + self.model.lookahead * self.model.hop_size
    }

    fn process(&mut self, input: &[f32], output: &mut [f32]) -> Result<()> {
        let hop = self.hop();
        let shape_err = |e: ndarray::ShapeError| EngineError::Internal(format!("frame: {e}"));
        let noisy = ndarray::ArrayView2::from_shape((1, hop), input).map_err(shape_err)?;
        let enh = ndarray::ArrayViewMut2::from_shape((1, hop), output).map_err(shape_err)?;
        self.model
            .process(noisy, enh)
            .map(|_lsnr| ())
            .map_err(|e| EngineError::CleanerFailed(format!("DeepFilterNet 3: {e:#}")))
    }
}

/// libDF outputs silence for a frame whose mean square is under 1e-7 (about
/// -70 dBFS RMS) and returns before advancing its buffers, which would
/// shift everything around such a frame by a hop. Frames under this get a
/// faint dither first (see [`lift_quiet_frames`]).
pub const QUIET_FRAME_MS: f32 = 2e-7;

/// Adds deterministic white noise at about -64 dBFS RMS to every `hop`
/// frame quieter than [`QUIET_FRAME_MS`], so the network processes it. The
/// network then removes most of it as the noise it is: what is left sits
/// near -88 dBFS with the attenuation limit.
pub fn lift_quiet_frames(x: &mut [f32], hop: usize) {
    // Mean square 4e-7: a uniform noise in [-a, a] has a^2 / 3.
    let a = (3.0f32 * 4e-7).sqrt();
    let mut seed: u32 = 0x9E37_79B9;
    for frame in x.chunks_mut(hop) {
        let ms = frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32;
        if ms >= QUIET_FRAME_MS {
            continue;
        }
        for s in frame.iter_mut() {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let u = (seed >> 8) as f32 / (1u32 << 24) as f32; // [0, 1)
            *s += a * (2.0 * u - 1.0);
        }
    }
}

/// Runs `filter` over a mono clip at any rate and returns the same number
/// of samples at the same rate, time-aligned with the input, its speech
/// level matched to the input's ([`match_level`]). Blocking.
pub fn denoise(
    filter: &mut dyn FrameFilter,
    samples: &[f32],
    rate: u32,
    progress: CleanProgressFn<'_>,
    cancel: &CancellationToken,
) -> Result<Vec<f32>> {
    let n = samples.len();
    if n == 0 || rate == 0 {
        return Err(EngineError::InvalidReference(
            "the clip to clean is empty".into(),
        ));
    }
    let hop = filter.hop();
    let delay = filter.delay();
    if hop == 0 {
        return Err(EngineError::Internal("a filter with no hop".into()));
    }
    let input = resample(
        &Mono {
            samples: samples.to_vec(),
            rate,
        },
        MODEL_RATE,
    )?
    .samples;
    let m = input.len();
    // Enough frames for every input sample to come out after the delay,
    // the last frame padded with zeros (lifted like any quiet frame).
    let frames = (m + delay).div_ceil(hop);
    let mut padded = input;
    padded.resize(frames * hop, 0.0);
    lift_quiet_frames(&mut padded, hop);
    let mut out = vec![0.0f32; padded.len()];
    let step = (frames / 40).max(1);
    for (i, (inp, outp)) in padded.chunks(hop).zip(out.chunks_mut(hop)).enumerate() {
        if cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        filter.process(inp, outp)?;
        if i % step == 0 {
            progress(0.05 + 0.9 * i as f32 / frames as f32);
        }
    }
    let aligned = Mono {
        samples: out[delay..delay + m].to_vec(),
        rate: MODEL_RATE,
    };
    let mut cleaned = resample(&aligned, rate)?.samples;
    cleaned.resize(n, 0.0);
    let gain = match_level(samples, &mut cleaned, rate);
    log::info!(
        "DeepFilterNet 3: output gain {:+.2} dB",
        20.0 * gain.log10()
    );
    progress(1.0);
    Ok(cleaned)
}

// ---------------------------------------------------------------- level

/// The output never goes above this, whatever the input did: -0.01 dBFS,
/// so a 16-bit file of it cannot clip.
pub const PEAK_CEILING: f32 = 0.999;
/// The ceiling for an input that peaked lower: no more than -1 dBFS.
pub const QUIET_CEILING: f32 = 0.891_250_9; // 10^(-1/20)
/// Level matching never moves the output by more than this, in dB: past it
/// the clip is not speech the network kept but something it removed.
pub const MAX_GAIN_DB: f32 = 6.0;
/// Frames of the cleaned clip within this many dB of its loud frames are
/// the speech whose level is matched.
const SPEECH_RANGE_DB: f32 = 30.0;
const LEVEL_FRAME_SECS: f32 = 0.02;

/// Scales `cleaned` so that its level over the speech (the frames within 30
/// dB of its loud ones, found on the cleaned clip, where the background no
/// longer counts) equals the input's over the same frames, by at most
/// ±6 dB; then lowers it if needed so that its peak stays under the
/// ceiling: the input's own peak or -1 dBFS, whichever is higher, and never
/// above [`PEAK_CEILING`]. Returns the gain applied.
pub fn match_level(original: &[f32], cleaned: &mut [f32], rate: u32) -> f32 {
    let frame = ((rate as f32 * LEVEL_FRAME_SECS) as usize).max(1);
    let energy = |x: &[f32]| x.iter().map(|s| f64::from(*s) * f64::from(*s)).sum::<f64>();
    let cleaned_frames: Vec<f64> = cleaned.chunks(frame).map(energy).collect();
    let mut sorted = cleaned_frames.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let loud = sorted[((sorted.len() - 1) as f64 * 0.95) as usize];
    let mut gain = 1.0f32;
    if loud > 0.0 {
        let floor = loud * 10f64.powf(-f64::from(SPEECH_RANGE_DB) / 10.0);
        let (mut e_in, mut e_out) = (0.0f64, 0.0f64);
        for (i, e) in cleaned_frames.iter().enumerate() {
            if *e >= floor {
                e_out += e;
                let start = i * frame;
                e_in += energy(&original[start..(start + frame).min(original.len())]);
            }
        }
        if e_out > 0.0 && e_in > 0.0 {
            let max = 10f32.powf(MAX_GAIN_DB / 20.0);
            gain = ((e_in / e_out).sqrt() as f32).clamp(1.0 / max, max);
        }
    }
    let peak_in = original.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let peak_out = cleaned.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    // QUIET_CEILING < PEAK_CEILING, both constants: clamp cannot panic.
    let ceiling = peak_in.clamp(QUIET_CEILING, PEAK_CEILING);
    if peak_out * gain > ceiling {
        gain = ceiling / peak_out;
    }
    cleaned.iter_mut().for_each(|s| *s *= gain);
    gain
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::f32::consts::TAU;

    /// A pure delay of `delay` samples with a gain, in hop-sized frames:
    /// what the pipeline sees of the network, minus the denoising.
    struct DelayLine {
        hop: usize,
        delay: usize,
        gain: f32,
        line: VecDeque<f32>,
        /// Frames quieter than libDF's skip threshold that reached it.
        quiet_frames: usize,
    }

    impl DelayLine {
        fn new(gain: f32) -> Self {
            // DeepFilterNet 3's figures: hop 480, fft 960, lookahead 2.
            let (hop, delay) = (480, 960 - 480 + 2 * 480);
            Self {
                hop,
                delay,
                gain,
                line: std::iter::repeat_n(0.0, delay).collect(),
                quiet_frames: 0,
            }
        }
    }

    impl FrameFilter for DelayLine {
        fn hop(&self) -> usize {
            self.hop
        }
        fn delay(&self) -> usize {
            self.delay
        }
        fn process(&mut self, input: &[f32], output: &mut [f32]) -> Result<()> {
            assert_eq!(input.len(), self.hop);
            let ms = input.iter().map(|s| s * s).sum::<f32>() / input.len() as f32;
            if ms < 1e-7 {
                self.quiet_frames += 1;
            }
            for (i, o) in input.iter().zip(output.iter_mut()) {
                self.line.push_back(*i);
                *o = self.gain * self.line.pop_front().unwrap();
            }
            Ok(())
        }
    }

    fn run(filter: &mut DelayLine, x: &[f32], rate: u32) -> Vec<f32> {
        denoise(filter, x, rate, &|_| {}, &CancellationToken::new()).unwrap()
    }

    fn argmax_abs(x: &[f32]) -> usize {
        x.iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap()
            .0
    }

    /// Speech-like: a 140 Hz harmonic tone, 300 ms on, 200 ms off.
    fn bursts(rate: u32, secs: f32, level: f32) -> Vec<f32> {
        (0..(rate as f32 * secs) as usize)
            .map(|i| {
                let t = i as f32 / rate as f32;
                let on = (t % 0.5) < 0.3;
                let tone: f32 = (1..6)
                    .map(|k| (TAU * 140.0 * k as f32 * t).sin() / k as f32)
                    .sum();
                if on { level * tone / 2.3 } else { 0.0 }
            })
            .collect()
    }

    #[test]
    fn the_spec_is_honest_and_the_registry_offers_it() {
        assert_eq!(DEEPFILTERNET3.removes, &[CleanTarget::Noise]);
        assert!(!DEEPFILTERNET3.name.to_lowercase().contains("music"));
        assert_eq!(DEEPFILTERNET3.download_bytes, 7_983_136);
        let reg = super::super::registered_cleaners();
        assert_eq!(reg.len(), 1);
        assert_eq!(reg[0].spec().id, "deepfilternet3");
        let info = super::super::CleanerInfo::new(reg[0].spec(), false);
        assert_eq!(
            serde_json::to_value(&info).unwrap(),
            serde_json::json!({"id":"deepfilternet3","name":"DeepFilterNet 3",
                "removes":["noise"],"downloadBytes":7_983_136,"licence":"MIT OR Apache-2.0",
                "attribution":"DeepFilterNet by Hendrik Schröter et al.","installed":false})
        );
        assert!(MODEL_URL.starts_with("https://"));
        assert!(MODEL_URL.ends_with(MODEL_FILE.path));
        const { assert!(ATTEN_LIM_DB > 0.0 && ATTEN_LIM_DB < 100.0, "a real limit") };
        assert_eq!(DfSettings::default(), DfSettings::CONSERVATIVE);
    }

    #[test]
    fn length_and_rate_are_kept_for_any_length() {
        for rate in [16_000, 22_050, 24_000, 44_100, 48_000] {
            for n in [1, 2, 10, 479, 480, 481, 1439, 1441, 4_000, rate as usize] {
                let x: Vec<f32> = (0..n).map(|i| 0.1 * (i as f32 * 0.05).sin()).collect();
                let out = run(&mut DelayLine::new(1.0), &x, rate);
                assert_eq!(out.len(), n, "{n} samples at {rate} Hz");
                assert!(out.iter().all(|s| s.is_finite()));
            }
        }
    }

    #[test]
    fn an_impulse_stays_at_its_sample() {
        for rate in [16_000, 24_000, 44_100, 48_000] {
            for pos in [0usize, 1, 997, rate as usize / 3, rate as usize - 1] {
                let mut x = vec![0.0f32; rate as usize];
                // On a faint bed so that no frame needs lifting.
                for (i, s) in x.iter_mut().enumerate() {
                    *s = 0.002 * (i as f32 * 0.7).sin();
                }
                x[pos] = 0.8;
                let out = run(&mut DelayLine::new(1.0), &x, rate);
                assert_eq!(argmax_abs(&out), pos, "click at {pos}, {rate} Hz");
                // Band-limited twice (to 48 kHz and back), a one-sample click
                // loses some of its peak, not its place or its sign.
                assert!(out[pos] > 0.6, "{}", out[pos]);
            }
        }
    }

    #[test]
    fn a_sine_keeps_its_phase() {
        let rate = 44_100;
        let f = 997.0;
        let x: Vec<f32> = (0..rate)
            .map(|i| 0.5 * (TAU * f * i as f32 / rate as f32).sin())
            .collect();
        let out = run(&mut DelayLine::new(1.0), &x, rate as u32);
        // Away from the edges, sample by sample.
        let mid = &out[2_000..rate - 2_000];
        let err = mid
            .iter()
            .zip(&x[2_000..rate - 2_000])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        // 1e-3 of a 0.5 sine at 1 kHz is under 0.1 sample of shift.
        assert!(err < 1e-3, "max error {err}");
    }

    #[test]
    fn the_level_over_speech_is_matched_and_nothing_clips() {
        let rate = 24_000;
        let x = bursts(rate, 3.0, 0.3);
        for gain in [0.5f32, 0.7, 1.0, 1.4] {
            let out = run(&mut DelayLine::new(gain), &x, rate);
            let on = |v: &[f32]| {
                let e: f64 = v
                    .chunks(480)
                    .filter(|c| c.iter().any(|s| s.abs() > 0.01))
                    .flat_map(|c| c.iter().map(|s| f64::from(*s).powi(2)))
                    .sum();
                10.0 * e.log10()
            };
            let diff = on(&out) - on(&x);
            assert!(diff.abs() < 0.2, "gain {gain}: {diff:.2} dB");
        }
        // A clip peaking at 0 dBFS, through a filter that overshoots.
        let mut hot = bursts(rate, 3.0, 1.0);
        let peak = hot.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        hot.iter_mut().for_each(|s| *s /= peak);
        for gain in [0.7f32, 1.0, 1.3] {
            let out = run(&mut DelayLine::new(gain), &hot, rate);
            let p = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            assert!(p <= PEAK_CEILING, "gain {gain}: peak {p}");
            assert!(p > 0.95, "not needlessly quieter: {p}");
        }
        // A quiet clip may be brought back up, but not past -1 dBFS.
        let quiet = bursts(rate, 3.0, 0.8);
        let out = run(&mut DelayLine::new(1.0 / 1.9), &quiet, rate);
        let p = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(p <= QUIET_CEILING + 1e-6, "{p}");
    }

    #[test]
    fn match_level_is_bounded() {
        let rate = 16_000;
        let x = bursts(rate, 1.0, 0.3);
        // The network removed nearly everything: no +40 dB of make-up gain.
        let mut y: Vec<f32> = x.iter().map(|s| s * 0.01).collect();
        let g = match_level(&x, &mut y, rate);
        assert!((20.0 * g.log10() - MAX_GAIN_DB).abs() < 1e-3, "{g}");
        // Silence in, silence out.
        let mut z = vec![0.0f32; 1600];
        assert_eq!(match_level(&vec![0.0; 1600], &mut z, rate), 1.0);
        assert!(z.iter().all(|s| *s == 0.0));
    }

    #[test]
    fn quiet_frames_never_reach_the_network() {
        let rate = 48_000;
        // Speech, then digital silence, then a -80 dBFS hush, then speech.
        let mut x = bursts(rate, 1.0, 0.3);
        x.extend(std::iter::repeat_n(0.0, 30_000));
        x.extend((0..30_000).map(|i| 1e-4 * (i as f32 * 0.3).sin()));
        x.extend(bursts(rate, 1.0, 0.3));
        let mut f = DelayLine::new(1.0);
        let out = run(&mut f, &x, rate);
        assert_eq!(f.quiet_frames, 0);
        // The lift is faint: what came out of the silence is about -64 dBFS
        // RMS (this filter removes none of it; the network removes most).
        let start = rate as usize + f.delay + 2_000;
        let lifted = &out[start..start + 20_000];
        let rms = (lifted.iter().map(|s| s * s).sum::<f32>() / lifted.len() as f32).sqrt();
        assert!(20.0 * rms.log10() < -60.0, "{rms}");
        // Alignment survives the silence.
        let tail = x.len() - rate as usize;
        let err = out[tail + 1_000..x.len() - 1_000]
            .iter()
            .zip(&x[tail + 1_000..x.len() - 1_000])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(err < 1e-2, "{err}");
    }

    #[test]
    fn cancelling_stops_between_frames() {
        let cancel = CancellationToken::new();
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let progress = |_f: f32| {
            if calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 2 {
                cancel.cancel();
            }
        };
        let x = bursts(48_000, 2.0, 0.3);
        let r = denoise(&mut DelayLine::new(1.0), &x, 48_000, &progress, &cancel);
        assert!(matches!(r, Err(EngineError::Cancelled)));
    }

    fn store() -> (tempfile::TempDir, ModelStore) {
        let dir = tempfile::tempdir().unwrap();
        let s = ModelStore::new(dir.path().join("models"));
        (dir, s)
    }

    fn fake_model() -> (Vec<u8>, PinnedFile) {
        let bytes: Vec<u8> = (0..50_000u32).map(|i| (i * 31 % 251) as u8).collect();
        let sha = {
            use sha2::Digest;
            let d = sha2::Sha256::digest(&bytes);
            d.iter().map(|b| format!("{b:02x}")).collect::<String>()
        };
        let file = PinnedFile {
            path: "DeepFilterNet3_onnx.tar.gz",
            size: bytes.len() as u64,
            sha256: Box::leak(sha.into_boxed_str()),
        };
        (bytes, file)
    }

    #[tokio::test]
    async fn install_downloads_checks_and_reports() {
        let (bytes, file) = fake_model();
        let srv = crate::testutil::FileServer::start(vec![("/m.tar.gz".into(), bytes.clone())]);
        let (_d, m) = store();
        let cleaner = DeepFilterNet3 {
            settings: DfSettings::CONSERVATIVE,
            source: ModelSource {
                url: format!("{}/m.tar.gz", srv.url()),
                file,
            },
            dev_model: None,
        };
        assert!(!cleaner.installed(&m));
        assert_eq!(
            cleaner.model_path(&m),
            m.root()
                .join("cleaners/deepfilternet3/DeepFilterNet3_onnx.tar.gz")
        );
        let last = std::sync::Mutex::new(None);
        cleaner
            .install(
                &m,
                &|p| *last.lock().unwrap() = Some(p),
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert!(cleaner.installed(&m));
        let p = last.into_inner().unwrap().unwrap();
        assert_eq!((p.downloaded_bytes, p.total_bytes), (file.size, file.size));
        // Installed: nothing is fetched again.
        let hits = srv.hits();
        cleaner
            .install(&m, &|_| {}, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(srv.hits(), hits);
        // Removed (the folder, as the engine does): not installed.
        std::fs::remove_dir_all(cleaner.dir(&m)).unwrap();
        assert!(!cleaner.installed(&m));
    }

    #[tokio::test]
    async fn a_corrupt_download_is_refused_and_not_installed() {
        let (mut bytes, file) = fake_model();
        bytes[100] ^= 0xff;
        let srv = crate::testutil::FileServer::start(vec![("/m.tar.gz".into(), bytes)]);
        let (_d, m) = store();
        let cleaner = DeepFilterNet3 {
            settings: DfSettings::CONSERVATIVE,
            source: ModelSource {
                url: format!("{}/m.tar.gz", srv.url()),
                file,
            },
            dev_model: None,
        };
        let e = cleaner
            .install(&m, &|_| {}, &CancellationToken::new())
            .await
            .unwrap_err();
        assert!(e.to_string().contains("checksum"), "{e}");
        assert!(!cleaner.installed(&m));
    }

    #[tokio::test]
    async fn the_development_copy_is_checked_then_copied() {
        let (bytes, file) = fake_model();
        let (d, m) = store();
        let good = d.path().join("good.tar.gz");
        std::fs::write(&good, &bytes).unwrap();
        let bad = d.path().join("bad.tar.gz");
        std::fs::write(&bad, &bytes[1..]).unwrap();
        let mut cleaner = DeepFilterNet3 {
            settings: DfSettings::CONSERVATIVE,
            source: ModelSource {
                // Never reached: the copy is used.
                url: "http://127.0.0.1:9/none".into(),
                file,
            },
            dev_model: Some(bad),
        };
        let e = cleaner
            .install(&m, &|_| {}, &CancellationToken::new())
            .await
            .unwrap_err();
        assert!(e.to_string().contains("not the pinned model"), "{e}");
        assert!(!cleaner.installed(&m));
        cleaner.dev_model = Some(good);
        cleaner
            .install(&m, &|_| {}, &CancellationToken::new())
            .await
            .unwrap();
        assert!(cleaner.installed(&m));
    }

    #[test]
    fn cleaning_without_the_model_says_so() {
        let (_d, m) = store();
        let e = DeepFilterNet3::from_env()
            .clean(&m, &[0.1; 480], 48_000, &|_| {}, &CancellationToken::new())
            .unwrap_err();
        assert!(matches!(e, EngineError::NoCleaner), "{e}");
    }

    /// The real model on a real clip: `CLONE_STUDIO_DEEPFILTER_MODEL` names
    /// the model archive, `CS_DEEPFILTER_TEST_WAV` a mono or stereo WAV of
    /// speech (the trial's excerpt). Checks that the network's output is
    /// aligned with its input to the sample, before and after a stretch of
    /// digital silence, and that a clip normalised to 0 dBFS does not clip.
    #[test]
    #[ignore = "needs the DeepFilterNet 3 model and a speech WAV"]
    fn real_model_keeps_length_alignment_and_headroom() {
        let model = PathBuf::from(std::env::var_os(MODEL_PATH_VAR).expect(MODEL_PATH_VAR));
        let wav = PathBuf::from(std::env::var_os("CS_DEEPFILTER_TEST_WAV").expect("wav"));
        let clip = crate::zonos::audio::read_wav(&wav).unwrap();
        let rate = clip.rate;
        // Insert half a second of digital silence after 5 s.
        let cut = 5 * rate as usize;
        let mut x = clip.samples[..cut].to_vec();
        x.extend(std::iter::repeat_n(0.0, rate as usize / 2));
        x.extend_from_slice(&clip.samples[cut..]);
        let mut filter = TractFilter::load(&model, &DfSettings::CONSERVATIVE).unwrap();
        assert_eq!(
            (filter.hop(), filter.delay()),
            (480, 1440),
            "DeepFilterNet 3's frame and delay"
        );
        let out = denoise(&mut filter, &x, rate, &|_| {}, &CancellationToken::new()).unwrap();
        assert_eq!(out.len(), x.len());
        // Lag of the best cross-correlation, window by window.
        let lag_of = |a: &[f32], b: &[f32]| -> i64 {
            (-200i64..=200)
                .max_by(|&l1, &l2| {
                    let c = |l: i64| -> f64 {
                        (300..a.len() - 300)
                            .map(|i| f64::from(a[i]) * f64::from(b[(i as i64 + l) as usize]))
                            .sum()
                    };
                    c(l1).total_cmp(&c(l2))
                })
                .unwrap()
        };
        let win = 2 * rate as usize;
        let mut checked = 0;
        for start in (0..x.len() - win).step_by(win) {
            let (a, b) = (&x[start..start + win], &out[start..start + win]);
            if a.iter().map(|s| s * s).sum::<f32>() / (win as f32) < 1e-5 {
                continue;
            }
            assert_eq!(lag_of(a, b), 0, "window at {start}");
            checked += 1;
        }
        assert!(checked >= 4, "{checked} windows checked");
        // Normalised to 0 dBFS.
        let peak = x.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let hot: Vec<f32> = x.iter().map(|s| s / peak).collect();
        let mut filter = TractFilter::load(&model, &DfSettings::CONSERVATIVE).unwrap();
        let out = denoise(&mut filter, &hot, rate, &|_| {}, &CancellationToken::new()).unwrap();
        let p = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(p <= PEAK_CEILING, "{p}");
    }
}
