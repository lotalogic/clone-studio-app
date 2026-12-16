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

//! Non-destructive audio editing. An edit never touches its input: each one
//! writes a new version (16-bit WAV, owner-only) next to the previous ones, and
//! a small history ([`EditStack`]) lets "annule" restore the previous version
//! and "rétablis l'original" drop them all.
//!
//! - **Operations** ([`EditOp`]): trim N seconds from the start or the end,
//!   keep a range, remove a range (sample-exact: `round(secs × rate)`), and
//!   normalise the level; a denoised version comes from the engine's
//!   cleaner chain and is pushed as a processed version. Every edit point
//!   gets a [`FADE_SECS`] linear fade (no click), inside the kept audio, so
//!   lengths stay exact.
//! - **No minimum length** (the user's correction): any non-empty result is
//!   kept; only an empty one is refused ([`EditError::Empty`]). The length a
//!   voice clone needs is checked when cloning, not here.
//! - **Where it lives.** A voice of an isolation result: beside its files in
//!   the result's folder of the download memory (`downloads/isolation/<id>/`,
//!   `voice-N-reference.eK.wav`), the history in `result.json` (so
//!   "Reprendre" brings the edited state back; the original reference stays
//!   and is recoverable). A file opened in the workbench: a session folder
//!   `cache/edits/<id>/` (0700, files 0600) holding the decoded copy of the
//!   file (`v0.wav`, at most [`MAX_OPEN_SECS`]) and the versions; removed
//!   when the editor closes, and the whole `cache/edits` at every launch
//!   ([`sweep`]): working copies, nothing the user asked to keep. The user's
//!   file is only read, never written nor copied anywhere else; an export
//!   writes a new WAV where the user chose and refuses the source's path.
//! - **Provenance.** Each version carries its [`Piece`]s: which span of the
//!   source (the video, the file) each part of it comes from, and the
//!   silences joining them; cut and kept spans move with the audio, so a
//!   voice cloned from an edited clip records the source ranges it really
//!   holds.
//!
//! Blocking (file I/O and decoding): call from a blocking thread.

use crate::error::{EngineError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A fade at every edit point: long enough to remove the click of a cut
/// mid-waveform, short enough to be inaudible on speech.
pub const FADE_SECS: f64 = 0.005;
/// The longest part of a file the workbench opens (from its start): a
/// 15-minute WAV copy is about 90 MB at 48 kHz, and every edit rewrites it.
pub const MAX_OPEN_SECS: f64 = 15.0 * 60.0;
/// The workbench's sessions, under `cache/`.
pub const DIR: &str = "edits";
/// What "normalise" aims for: the speech's RMS (its active frames), with
/// the peak never above -1 dBFS.
pub const NORMALISE_DBFS: f32 = -20.0;
/// A time this far past the end is read as the end (lengths are shown
/// rounded to 0.1 s, so the user may say a little more).
pub const END_SLACK_SECS: f64 = 0.15;

/// One edit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum EditOp {
    /// The first `secs` seconds go.
    TrimStart { secs: f64 },
    /// The last `secs` seconds go.
    TrimEnd { secs: f64 },
    /// Only `[start, end]` stays.
    Keep { start: f64, end: f64 },
    /// `[start, end]` goes; the two sides are joined.
    Remove { start: f64, end: f64 },
    /// The level brought to [`NORMALISE_DBFS`].
    Normalise,
    /// Background noise reduced (DeepFilterNet 3, the reference cleaner):
    /// done by the engine's cleaner chain, pushed with [`EditStack::push`].
    Denoise,
}

impl EditOp {
    /// Changes the audio's level or content but not its timing.
    pub fn processes(&self) -> bool {
        matches!(self, Self::Normalise | Self::Denoise)
    }
}

/// Why an edit was not made, in terms the caller turns into a sentence.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EditError {
    /// Nothing would be left of a clip of `secs` seconds.
    #[error("Nothing would be left of the {secs:.1} s clip.")]
    Empty { secs: f64 },
    /// `at` is past the end of a clip of `secs` seconds.
    #[error("{at:.1} s is past the end of the clip ({secs:.1} s).")]
    PastEnd { at: f64, secs: f64 },
    /// Not a range: the end is not after the start, or a time is negative
    /// or not a number.
    #[error("The range {start:.1} s to {end:.1} s is not valid.")]
    BadRange { start: f64, end: f64 },
    /// An amount of zero or less.
    #[error("Nothing to cut: {secs:.1} s.")]
    NoAmount { secs: f64 },
    #[error("There is nothing to undo.")]
    NothingToUndo,
    /// The clip is silent: there is no level to normalise.
    #[error("The clip is silent.")]
    Silent,
    /// An export over the file that was opened.
    #[error("The edited audio cannot replace the file it comes from; choose another name.")]
    SameAsSource,
    /// Not one of this module's sessions or versions.
    #[error("This edit session is gone.")]
    Gone,
}

/// A part of a clip: `len` samples taken from the source at `src` seconds,
/// or silence put between two parts (`src: None`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    pub len: u64,
    pub src: Option<f64>,
}

/// A version of a clip: its file (in its folder), rate, length, level, and
/// where its parts come from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipFacts {
    pub file: String,
    pub rate: u32,
    pub samples: u64,
    /// RMS, dBFS.
    pub level_db: f32,
    pub pieces: Vec<Piece>,
}

impl ClipFacts {
    pub fn secs(&self) -> f64 {
        self.samples as f64 / f64::from(self.rate.max(1))
    }

    /// Seconds that come from the source (the joining silences left out).
    pub fn source_secs(&self) -> f64 {
        let n: u64 = self
            .pieces
            .iter()
            .filter(|p| p.src.is_some())
            .map(|p| p.len)
            .sum();
        n as f64 / f64::from(self.rate.max(1))
    }

    /// The spans of the source the clip holds, in order, to 0.01 s.
    pub fn source_ranges(&self) -> Vec<(f64, f64)> {
        let r = f64::from(self.rate.max(1));
        let round = |x: f64| (x * 100.0).round() / 100.0;
        self.pieces
            .iter()
            .filter_map(|p| p.src.map(|s| (round(s), round(s + p.len as f64 / r))))
            .collect()
    }

    /// The one span of the source the clip is, when it is one (no joined
    /// parts, no silence put in).
    pub fn contiguous(&self) -> Option<(f64, f64)> {
        match self.source_ranges().as_slice() {
            [one] if self.pieces.len() == 1 => Some(*one),
            _ => None,
        }
    }
}

/// An edit made: the operation and the version it gave.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditVersion {
    pub op: EditOp,
    pub clip: ClipFacts,
}

/// The edits of one clip, oldest first. The base clip is not in it: it is
/// the caller's (an isolated voice's reference, a session's `v0.wav`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditStack {
    pub versions: Vec<EditVersion>,
    /// The next version's number (files are never reused, so a player of
    /// an older version never plays a newer one under its name).
    pub next: u32,
}

impl EditStack {
    pub fn is_empty(&self) -> bool {
        self.versions.is_empty()
    }

    /// The version in use: the last edit, else `base`.
    pub fn current<'a>(&'a self, base: &'a ClipFacts) -> &'a ClipFacts {
        self.versions.last().map_or(base, |v| &v.clip)
    }

    /// Some version normalised or denoised the audio (its timing alone no
    /// longer says what it is).
    pub fn processed(&self) -> bool {
        self.versions.iter().any(|v| v.op.processes())
    }

    fn name(&mut self, stem: &str) -> String {
        self.next = self.next.max(1);
        let n = self.next;
        self.next += 1;
        format!("{stem}{n}.wav")
    }

    /// Applies `op` (not [`EditOp::Denoise`]) to the version in use: reads
    /// it from `dir`, writes the new version as `<stem><n>.wav` beside it.
    pub fn apply(
        &mut self,
        dir: &Path,
        stem: &str,
        base: &ClipFacts,
        op: EditOp,
    ) -> Result<&ClipFacts> {
        let cur = self.current(base).clone();
        let (x, rate) = read_mono(&dir.join(&cur.file))?;
        let (y, pieces) = apply(&x, rate, &cur.pieces, op)?;
        self.push(dir, stem, op, &y, rate, pieces)
    }

    /// Adds a version made elsewhere (denoised by the cleaner chain).
    pub fn push(
        &mut self,
        dir: &Path,
        stem: &str,
        op: EditOp,
        samples: &[f32],
        rate: u32,
        pieces: Vec<Piece>,
    ) -> Result<&ClipFacts> {
        if samples.is_empty() {
            return Err(EditError::Empty { secs: 0.0 }.into());
        }
        let file = self.name(stem);
        crate::isolate::write_wav(&dir.join(&file), samples, rate, 1)?;
        self.versions.push(EditVersion {
            op,
            clip: ClipFacts {
                file,
                rate,
                samples: samples.len() as u64,
                level_db: crate::isolate::diarise::level_db(samples),
                pieces,
            },
        });
        Ok(&self.versions[self.versions.len() - 1].clip)
    }

    /// Drops the last edit and its file.
    pub fn undo(&mut self, dir: &Path) -> Result<()> {
        let v = self.versions.pop().ok_or(EditError::NothingToUndo)?;
        let _ = std::fs::remove_file(dir.join(&v.clip.file));
        Ok(())
    }

    /// Drops every edit and its file: the base is in use again.
    pub fn restore(&mut self, dir: &Path) {
        for v in self.versions.drain(..) {
            let _ = std::fs::remove_file(dir.join(&v.clip.file));
        }
    }
}

// ---------------------------------------------------------------- the core

fn samples_at(t: f64, rate: u32) -> i64 {
    (t * f64::from(rate)).round() as i64
}

/// The spans of `n` samples an operation keeps, in order, or why none.
/// The timing operations only; the others keep everything.
pub fn plan(
    op: EditOp,
    n: usize,
    rate: u32,
) -> std::result::Result<Vec<(usize, usize)>, EditError> {
    let rate = rate.max(1);
    let secs = n as f64 / f64::from(rate);
    let n_i = n as i64;
    let amount = |s: f64| -> std::result::Result<usize, EditError> {
        if !s.is_finite() || s <= 0.0 {
            return Err(EditError::NoAmount { secs: s });
        }
        let k = samples_at(s, rate);
        if k >= n_i {
            return Err(EditError::Empty { secs });
        }
        Ok(k.max(1) as usize)
    };
    let range = |a: f64, b: f64| -> std::result::Result<(usize, usize), EditError> {
        if !(a.is_finite() && b.is_finite()) || a < 0.0 || b <= a {
            return Err(EditError::BadRange { start: a, end: b });
        }
        if a >= secs {
            return Err(EditError::PastEnd { at: a, secs });
        }
        if b > secs + END_SLACK_SECS {
            return Err(EditError::PastEnd { at: b, secs });
        }
        let (sa, sb) = (
            samples_at(a, rate).clamp(0, n_i),
            samples_at(b, rate).clamp(0, n_i),
        );
        if sb <= sa {
            return Err(EditError::BadRange { start: a, end: b });
        }
        Ok((sa as usize, sb as usize))
    };
    if n == 0 {
        return Err(EditError::Empty { secs: 0.0 });
    }
    let spans = match op {
        EditOp::TrimStart { secs: s } => vec![(amount(s)?, n)],
        EditOp::TrimEnd { secs: s } => vec![(0, n - amount(s)?)],
        EditOp::Keep { start, end } => vec![range(start, end)?],
        EditOp::Remove { start, end } => {
            let (a, b) = range(start, end)?;
            vec![(0, a), (b, n)]
        }
        EditOp::Normalise | EditOp::Denoise => vec![(0, n)],
    };
    let spans: Vec<(usize, usize)> = spans.into_iter().filter(|(a, b)| b > a).collect();
    if spans.is_empty() {
        return Err(EditError::Empty { secs });
    }
    Ok(spans)
}

/// Checks `op` against a clip of `secs` seconds, before any file is read:
/// the same rules as [`apply`] (to the millisecond).
pub fn check(op: EditOp, secs: f64) -> std::result::Result<(), EditError> {
    const RATE: u32 = 48_000;
    plan(op, samples_at(secs.max(0.0), RATE) as usize, RATE).map(|_| ())
}

/// The length a clip of `secs` seconds has after `op` (0 when it is not
/// valid).
pub fn result_secs(op: EditOp, secs: f64) -> f64 {
    const RATE: u32 = 48_000;
    plan(op, samples_at(secs.max(0.0), RATE) as usize, RATE)
        .map(|s| s.iter().map(|(a, b)| b - a).sum::<usize>() as f64 / f64::from(RATE))
        .unwrap_or(0.0)
}

/// The pieces of samples `[a, b)` of a clip made of `pieces`.
fn slice_pieces(pieces: &[Piece], rate: u32, a: usize, b: usize) -> Vec<Piece> {
    let r = f64::from(rate.max(1));
    let mut out = Vec::new();
    let mut at = 0usize;
    for p in pieces {
        let (pa, pb) = (at, at + p.len as usize);
        at = pb;
        let (s, e) = (pa.max(a), pb.min(b));
        if e > s {
            out.push(Piece {
                len: (e - s) as u64,
                src: p.src.map(|x| x + (s - pa) as f64 / r),
            });
        }
    }
    out
}

/// Adjacent pieces that follow each other in the source become one.
fn merge(pieces: Vec<Piece>, rate: u32) -> Vec<Piece> {
    let r = f64::from(rate.max(1));
    let mut out: Vec<Piece> = Vec::with_capacity(pieces.len());
    for p in pieces {
        if let Some(last) = out.last_mut() {
            let follows = match (last.src, p.src) {
                (Some(a), Some(b)) => (a + last.len as f64 / r - b).abs() < 1.5 / r,
                (None, None) => true,
                _ => false,
            };
            if follows {
                last.len += p.len;
                continue;
            }
        }
        out.push(p);
    }
    out
}

/// The pieces of a clip of `samples` samples joined from source `ranges`
/// with `gap_secs` of silence between them (an isolated voice's reference).
/// The joins are rounded as the pipeline rounds them; the last piece takes
/// up any difference with the real length.
pub fn joined_pieces(ranges: &[(f64, f64)], gap_secs: f64, rate: u32, samples: u64) -> Vec<Piece> {
    let r = f64::from(rate.max(1));
    let mut out = Vec::new();
    for (k, (a, b)) in ranges.iter().enumerate() {
        if k > 0 {
            out.push(Piece {
                len: (gap_secs * r) as u64,
                src: None,
            });
        }
        out.push(Piece {
            len: ((b - a).max(0.0) * r).round() as u64,
            src: Some(*a),
        });
    }
    let total: u64 = out.iter().map(|p| p.len).sum();
    match out.last_mut() {
        Some(last) if total != samples => {
            last.len = (last.len + samples).saturating_sub(total);
        }
        None => out.push(Piece {
            len: samples,
            src: Some(0.0),
        }),
        _ => {}
    }
    out
}

fn fade(y: &mut [f32], len: usize, fade_in: bool, fade_out: bool) {
    let f = len.min(y.len() / 2);
    if f == 0 {
        return;
    }
    for i in 0..f {
        let g = i as f32 / f as f32;
        if fade_in {
            y[i] *= g;
        }
        if fade_out {
            let j = y.len() - 1 - i;
            y[j] *= g;
        }
    }
}

/// The level that "normalise" sets: the RMS of the active 20 ms frames
/// (within 40 dB of the loudest), in dBFS; `None` for silence.
fn active_rms_db(x: &[f32], rate: u32) -> Option<f32> {
    let frame = (rate as usize / 50).max(1);
    let frames: Vec<f64> = x
        .chunks(frame)
        .map(|c| c.iter().map(|v| f64::from(*v) * f64::from(*v)).sum::<f64>() / c.len() as f64)
        .collect();
    let loud = frames.iter().copied().fold(0.0f64, f64::max);
    if loud <= 1e-12 {
        return None;
    }
    let floor = loud * 1e-4;
    let active: Vec<f64> = frames.into_iter().filter(|p| *p >= floor).collect();
    let p = active.iter().sum::<f64>() / active.len().max(1) as f64;
    Some((10.0 * p.log10()) as f32)
}

/// Applies `op` to mono `x` at `rate` made of `pieces`: the new samples and
/// pieces. Timing operations are sample-exact with [`FADE_SECS`] fades at
/// every edit point; [`EditOp::Normalise`] scales to [`NORMALISE_DBFS`]
/// (the peak at most -1 dBFS). [`EditOp::Denoise`] is not done here.
pub fn apply(x: &[f32], rate: u32, pieces: &[Piece], op: EditOp) -> Result<(Vec<f32>, Vec<Piece>)> {
    let n = x.len();
    match op {
        EditOp::Denoise => Err(EngineError::Internal(cs_lang::mt!(edit::DENOISE_ELSEWHERE))),
        EditOp::Normalise => {
            let level = active_rms_db(x, rate).ok_or(EditError::Silent)?;
            let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
            let mut gain = 10f32.powf((NORMALISE_DBFS - level) / 20.0);
            gain = gain.min(0.891 / peak.max(1e-9));
            Ok((x.iter().map(|v| v * gain).collect(), pieces.to_vec()))
        }
        _ => {
            let spans = plan(op, n, rate)?;
            let f = ((FADE_SECS * f64::from(rate)).round() as usize).max(1);
            let mut y = Vec::with_capacity(spans.iter().map(|(a, b)| b - a).sum());
            let mut out_pieces = Vec::new();
            for (a, b) in &spans {
                let start = y.len();
                y.extend_from_slice(&x[*a..*b]);
                fade(&mut y[start..], f, *a > 0, *b < n);
                out_pieces.extend(slice_pieces(pieces, rate, *a, *b));
            }
            Ok((y, merge(out_pieces, rate)))
        }
    }
}

// ---------------------------------------------------------------- files

/// A WAV file as mono floats and its rate (channels averaged).
pub fn read_mono(path: &Path) -> Result<(Vec<f32>, u32)> {
    let bad = |e: hound::Error| EngineError::Internal(format!("wav {}: {e}", path.display()));
    let mut r = hound::WavReader::open(path).map_err(bad)?;
    let spec = r.spec();
    let ch = usize::from(spec.channels.max(1));
    let flat: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r
            .samples::<f32>()
            .collect::<std::result::Result<_, _>>()
            .map_err(bad)?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            r.samples::<i32>()
                .map(|s| s.map(|v| v as f32 * scale))
                .collect::<std::result::Result<_, _>>()
                .map_err(bad)?
        }
    };
    let mono = if ch == 1 {
        flat
    } else {
        flat.chunks(ch)
            .map(|c| c.iter().sum::<f32>() / c.len() as f32)
            .collect()
    };
    Ok((mono, spec.sample_rate))
}

/// The facts of a base clip already on disk: its file in `dir`, its rate
/// and length read from it, its pieces the source `ranges` joined with
/// `gap_secs` of silence ([`joined_pieces`]).
pub fn base_facts(
    dir: &Path,
    file: &str,
    ranges: &[(f64, f64)],
    gap_secs: f64,
) -> Result<ClipFacts> {
    let (x, rate) = read_mono(&dir.join(file))?;
    let samples = x.len() as u64;
    Ok(ClipFacts {
        file: file.to_string(),
        rate,
        samples,
        level_db: crate::isolate::diarise::level_db(&x),
        pieces: joined_pieces(ranges, gap_secs, rate, samples),
    })
}

/// Writes `samples` to `dest` as 16-bit WAV (peak limited), refusing the
/// path of `source`: the file an edit came from is never replaced.
pub fn export_wav(samples: &[f32], rate: u32, source: Option<&Path>, dest: &Path) -> Result<()> {
    if !dest.is_absolute() {
        return Err(EngineError::InvalidReference(cs_lang::mt!(
            edit::EXPORT_NOT_ABSOLUTE,
            path = dest.display()
        )));
    }
    if let Some(src) = source
        && same_file(src, dest)
    {
        return Err(EditError::SameAsSource.into());
    }
    let mut y = samples.to_vec();
    crate::isolate::diarise::limit_peak(&mut y);
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let dir = dest.parent().ok_or_else(|| {
        EngineError::InvalidReference(cs_lang::mt!(edit::EXPORT_NO_FOLDER, path = dest.display()))
    })?;
    let tmp = dir.join(format!(".clone-studio-export-{}.tmp", std::process::id()));
    let werr = |e: hound::Error| EngineError::Internal(format!("wav: {e}"));
    {
        let mut w = hound::WavWriter::create(&tmp, spec).map_err(werr)?;
        for s in &y {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)
                .map_err(werr)?;
        }
        w.finalize().map_err(werr)?;
    }
    std::fs::rename(&tmp, dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        EngineError::io(dest, e)
    })
}

/// `a` and `b` name the same file (resolved; `b` need not exist yet).
pub fn same_file(a: &Path, b: &Path) -> bool {
    let resolve = |p: &Path| -> Option<PathBuf> {
        std::fs::canonicalize(p).ok().or_else(|| {
            let parent = std::fs::canonicalize(p.parent()?).ok()?;
            Some(parent.join(p.file_name()?))
        })
    };
    match (resolve(a), resolve(b)) {
        (Some(x), Some(y)) => {
            // Case-insensitive volumes (the macOS and Windows defaults)
            // name one file two ways.
            x == y
                || (cfg!(any(target_os = "macos", windows))
                    && x.to_string_lossy().to_lowercase() == y.to_string_lossy().to_lowercase())
        }
        _ => a == b,
    }
}

// ---------------------------------------------------------------- sessions

/// What the workbench knows of the file it opened.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionFile {
    pub path: PathBuf,
    pub file_name: String,
    /// The whole file's length.
    pub duration_secs: f64,
    /// What was opened: the file's first [`MAX_OPEN_SECS`] at most.
    pub opened_secs: f64,
    pub codec: String,
    pub sample_rate: u32,
    pub channels: usize,
    pub has_video: bool,
}

/// A file opened in the workbench: its decoded copy (`v0.wav`) and its
/// edits, in `cache/edits/<id>/`. Saved in `session.json` after every
/// change, so the app finds a version by id (`load`, `version_file`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSession {
    pub id: String,
    pub file: SessionFile,
    pub base: ClipFacts,
    pub stack: EditStack,
}

/// `id` is one of ours (16 hex digits): never a path.
pub fn valid_session(id: &str) -> bool {
    id.len() == 16 && id.chars().all(|c| c.is_ascii_hexdigit())
}

/// The folder of session `id`.
pub fn session_dir(root: &Path, id: &str) -> PathBuf {
    root.join("cache").join(DIR).join(id)
}

/// The file of version `n` of session `id` (0: the opened copy), if there.
pub fn version_file(root: &Path, id: &str, n: u32) -> Option<PathBuf> {
    valid_session(id)
        .then(|| session_dir(root, id).join(format!("v{n}.wav")))
        .filter(|p| p.is_file())
}

/// The version number of a session file name (`v3.wav` → 3).
pub fn version_of(file: &str) -> u32 {
    file.strip_prefix('v')
        .and_then(|s| s.strip_suffix(".wav"))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

/// Removes every session (at launch: they are working copies).
pub fn sweep(root: &Path) {
    let d = root.join("cache").join(DIR);
    if d.exists() && std::fs::remove_dir_all(&d).is_ok() {
        log::info!("edits: former sessions removed");
    }
}

fn new_id(path: &Path) -> String {
    use sha2::{Digest, Sha256};
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut h = Sha256::new();
    h.update(
        format!(
            "{}\0{now}\0{}\0{}",
            path.display(),
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        )
        .as_bytes(),
    );
    h.finalize()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl FileSession {
    /// Opens `path` (absolute, a file the decoder reads): probes it,
    /// decodes its first [`MAX_OPEN_SECS`] into a new session.
    pub fn open(root: &Path, path: &Path) -> Result<Self> {
        let info = crate::media::probe_audio_file(path)?;
        let opened = info.duration_secs.min(MAX_OPEN_SECS);
        let audio = crate::media::decode_range(path, 0.0, opened.max(0.1))?;
        if audio.samples.is_empty() {
            return Err(EngineError::InvalidRange(cs_lang::mt!(edit::NO_AUDIO)));
        }
        let id = new_id(path);
        let dir = session_dir(root, &id);
        std::fs::create_dir_all(&dir).map_err(|e| EngineError::io(&dir, e))?;
        crate::isolate::restrict(&dir, true);
        if let Some(p) = dir.parent() {
            crate::isolate::restrict(p, true);
        }
        let base_file = "v0.wav".to_string();
        crate::isolate::write_wav(&dir.join(&base_file), &audio.samples, audio.sample_rate, 1)?;
        let samples = audio.samples.len() as u64;
        let s = Self {
            id,
            file: SessionFile {
                path: path.to_path_buf(),
                file_name: info.file_name.clone(),
                duration_secs: info.duration_secs,
                opened_secs: samples as f64 / f64::from(audio.sample_rate.max(1)),
                codec: info.codec.clone(),
                sample_rate: info.sample_rate,
                channels: info.channels,
                has_video: info.has_video,
            },
            base: ClipFacts {
                file: base_file,
                rate: audio.sample_rate,
                samples,
                level_db: crate::isolate::diarise::level_db(&audio.samples),
                pieces: vec![Piece {
                    len: samples,
                    src: Some(0.0),
                }],
            },
            stack: EditStack::default(),
        };
        s.save(root)?;
        Ok(s)
    }

    /// Session `id` as last saved.
    pub fn load(root: &Path, id: &str) -> Result<Self> {
        if !valid_session(id) {
            return Err(EditError::Gone.into());
        }
        let p = session_dir(root, id).join("session.json");
        let bytes = std::fs::read(&p).map_err(|_| EngineError::from(EditError::Gone))?;
        serde_json::from_slice(&bytes).map_err(|_| EditError::Gone.into())
    }

    fn save(&self, root: &Path) -> Result<()> {
        let dir = session_dir(root, &self.id);
        let p = dir.join("session.json");
        let tmp = dir.join("session.json.tmp");
        let bytes =
            serde_json::to_vec_pretty(self).map_err(|e| EngineError::Internal(e.to_string()))?;
        std::fs::write(&tmp, bytes).map_err(|e| EngineError::io(&tmp, e))?;
        crate::isolate::restrict(&tmp, false);
        std::fs::rename(&tmp, &p).map_err(|e| EngineError::io(&p, e))
    }

    pub fn dir(&self, root: &Path) -> PathBuf {
        session_dir(root, &self.id)
    }

    /// The version in use.
    pub fn current(&self) -> &ClipFacts {
        self.stack.current(&self.base)
    }

    /// Its number (0: the opened copy).
    pub fn version(&self) -> u32 {
        version_of(&self.current().file)
    }

    pub fn edited(&self) -> bool {
        !self.stack.is_empty()
    }

    pub fn apply(&mut self, root: &Path, op: EditOp) -> Result<&ClipFacts> {
        let dir = self.dir(root);
        self.stack.apply(&dir, "v", &self.base, op)?;
        self.save(root)?;
        Ok(self.current())
    }

    /// A version made elsewhere from the current one (denoised): same
    /// timing, new samples.
    pub fn push_processed(
        &mut self,
        root: &Path,
        op: EditOp,
        samples: &[f32],
    ) -> Result<&ClipFacts> {
        let dir = self.dir(root);
        let cur = self.current().clone();
        self.stack
            .push(&dir, "v", op, samples, cur.rate, cur.pieces)?;
        self.save(root)?;
        Ok(self.current())
    }

    pub fn undo(&mut self, root: &Path) -> Result<&ClipFacts> {
        let dir = self.dir(root);
        self.stack.undo(&dir)?;
        self.save(root)?;
        Ok(self.current())
    }

    pub fn restore(&mut self, root: &Path) -> Result<&ClipFacts> {
        let dir = self.dir(root);
        self.stack.restore(&dir);
        self.save(root)?;
        Ok(self.current())
    }

    /// The version in use, as samples.
    pub fn samples(&self, root: &Path) -> Result<(Vec<f32>, u32)> {
        read_mono(&self.dir(root).join(&self.current().file))
    }

    /// Writes the version in use to `dest`: never over the opened file.
    pub fn export(&self, root: &Path, dest: &Path) -> Result<()> {
        if same_file(&self.file.path, dest) {
            return Err(EditError::SameAsSource.into());
        }
        let (x, rate) = self.samples(root)?;
        export_wav(&x, rate, Some(&self.file.path), dest)
    }

    /// Removes the session's folder.
    pub fn close(root: &Path, id: &str) {
        if valid_session(id) {
            let _ = std::fs::remove_dir_all(session_dir(root, id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: u32 = 1000;

    fn ramp(n: usize) -> Vec<f32> {
        (0..n).map(|i| 0.5 + (i % 7) as f32 * 0.01).collect()
    }

    fn one(n: usize) -> Vec<Piece> {
        vec![Piece {
            len: n as u64,
            src: Some(10.0),
        }]
    }

    #[test]
    fn trims_are_sample_exact_and_faded_at_the_cut_only() {
        let x = ramp(10_000);
        let (y, p) = apply(&x, R, &one(10_000), EditOp::TrimEnd { secs: 2.0 }).unwrap();
        assert_eq!(y.len(), 8000);
        // The kept start is untouched; the new end fades to silence.
        assert_eq!(&y[..7000], &x[..7000]);
        assert_eq!(y[7999], 0.0);
        assert!(y[7997] < x[7997]);
        assert_eq!(
            p,
            vec![Piece {
                len: 8000,
                src: Some(10.0)
            }]
        );
        let (y, p) = apply(&x, R, &one(10_000), EditOp::TrimStart { secs: 1.5 }).unwrap();
        assert_eq!(y.len(), 8500);
        assert_eq!(y[0], 0.0);
        assert_eq!(&y[10..], &x[1510..]);
        assert_eq!(
            p,
            vec![Piece {
                len: 8500,
                src: Some(11.5)
            }]
        );
        // Fades are FADE_SECS long: 5 samples at 1 kHz.
        assert!(y[4] < x[1504] && y[5] == x[1505]);
    }

    #[test]
    fn keep_and_remove_join_with_fades_and_move_the_pieces() {
        let x = ramp(10_000);
        let (y, p) = apply(
            &x,
            R,
            &one(10_000),
            EditOp::Keep {
                start: 3.0,
                end: 9.0,
            },
        )
        .unwrap();
        assert_eq!(y.len(), 6000);
        assert_eq!(p[0].src, Some(13.0));
        let (y, p) = apply(
            &x,
            R,
            &one(10_000),
            EditOp::Remove {
                start: 2.0,
                end: 3.0,
            },
        )
        .unwrap();
        assert_eq!(y.len(), 9000);
        // Faded out before the join, in after it.
        assert_eq!(y[2000], 0.0);
        assert!(y[1999] < x[1999]);
        assert_eq!(
            p,
            vec![
                Piece {
                    len: 2000,
                    src: Some(10.0)
                },
                Piece {
                    len: 7000,
                    src: Some(13.0)
                },
            ]
        );
        let c = ClipFacts {
            file: String::new(),
            rate: R,
            samples: 9000,
            level_db: 0.0,
            pieces: p,
        };
        assert_eq!(c.source_ranges(), vec![(10.0, 12.0), (13.0, 20.0)]);
        assert_eq!(c.contiguous(), None);
    }

    #[test]
    fn joined_references_keep_their_ranges_through_a_cut() {
        // Two pieces joined with 0.25 s of silence: 2 s + 0.25 + 3 s.
        let pieces = joined_pieces(&[(53.7, 55.7), (61.1, 64.1)], 0.25, R, 5250);
        assert_eq!(pieces.iter().map(|p| p.len).sum::<u64>(), 5250);
        // The last 2 s go: the second piece keeps its first second.
        let x = ramp(5250);
        let (y, p) = apply(&x, R, &pieces, EditOp::TrimEnd { secs: 2.0 }).unwrap();
        assert_eq!(y.len(), 3250);
        let c = ClipFacts {
            file: String::new(),
            rate: R,
            samples: 3250,
            level_db: 0.0,
            pieces: p,
        };
        assert_eq!(c.source_ranges(), vec![(53.7, 55.7), (61.1, 62.1)]);
        assert!((c.source_secs() - 3.0).abs() < 1e-9);
    }

    #[test]
    fn only_an_empty_result_is_refused() {
        let x = ramp(10_000);
        let p = one(10_000);
        for op in [
            EditOp::TrimEnd { secs: 10.0 },
            EditOp::TrimStart { secs: 12.0 },
            EditOp::Remove {
                start: 0.0,
                end: 10.0,
            },
        ] {
            assert!(
                matches!(
                    apply(&x, R, &p, op),
                    Err(EngineError::Edit(EditError::Empty { .. }))
                ),
                "{op:?}"
            );
        }
        // One second left is fine: no minimum here.
        let (y, _) = apply(&x, R, &p, EditOp::TrimEnd { secs: 9.0 }).unwrap();
        assert_eq!(y.len(), 1000);
        assert_eq!(
            check(
                EditOp::Keep {
                    start: 4.0,
                    end: 4.5
                },
                10.0
            ),
            Ok(())
        );
        assert_eq!(
            check(
                EditOp::Keep {
                    start: 4.0,
                    end: 12.0
                },
                10.0
            ),
            Err(EditError::PastEnd {
                at: 12.0,
                secs: 10.0
            })
        );
        // A little past the end (lengths are shown to 0.1 s) is the end.
        assert_eq!(
            check(
                EditOp::Keep {
                    start: 4.0,
                    end: 10.1
                },
                10.0
            ),
            Ok(())
        );
        assert!(matches!(
            check(
                EditOp::Keep {
                    start: 5.0,
                    end: 4.0
                },
                10.0
            ),
            Err(EditError::BadRange { .. })
        ));
        assert!(matches!(
            check(EditOp::TrimEnd { secs: 0.0 }, 10.0),
            Err(EditError::NoAmount { .. })
        ));
        assert!((result_secs(EditOp::TrimEnd { secs: 2.0 }, 9.4) - 7.4).abs() < 1e-6);
    }

    #[test]
    fn normalise_sets_the_level_and_never_clips() {
        let x: Vec<f32> = (0..48_000)
            .map(|i| 0.01 * ((i as f32) * 0.05).sin())
            .collect();
        let (y, _) = apply(&x, 48_000, &one(48_000), EditOp::Normalise).unwrap();
        let lvl = active_rms_db(&y, 48_000).unwrap();
        assert!((lvl - NORMALISE_DBFS).abs() < 0.5, "{lvl}");
        let loud: Vec<f32> = (0..48_000)
            .map(|i| if i % 2 == 0 { 0.99 } else { -0.99 })
            .collect();
        let (y, _) = apply(&loud, 48_000, &one(48_000), EditOp::Normalise).unwrap();
        assert!(y.iter().all(|v| v.abs() <= 0.8911));
        assert!(matches!(
            apply(&[0.0; 100], 48_000, &one(100), EditOp::Normalise),
            Err(EngineError::Edit(EditError::Silent))
        ));
    }

    fn write_source(path: &Path, secs: f64) {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..(secs * 16_000.0) as usize {
            let v = (8000.0 * ((i as f32) * 0.03).sin()) as i16;
            w.write_sample(v).unwrap();
            w.write_sample(v).unwrap();
        }
        w.finalize().unwrap();
    }

    #[test]
    fn a_session_edits_undoes_restores_and_never_touches_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        let user = tmp.path().join("Music");
        std::fs::create_dir_all(&user).unwrap();
        let src = user.join("interview.wav");
        write_source(&src, 10.0);
        let before = std::fs::read(&src).unwrap();

        let mut s = FileSession::open(&root, &src).unwrap();
        assert!(valid_session(&s.id));
        assert!((s.current().secs() - 10.0).abs() < 0.01);
        assert_eq!(s.version(), 0);
        s.apply(&root, EditOp::TrimEnd { secs: 2.0 }).unwrap();
        assert!((s.current().secs() - 8.0).abs() < 1e-9);
        assert_eq!(s.version(), 1);
        s.apply(&root, EditOp::TrimStart { secs: 1.0 }).unwrap();
        assert_eq!(s.current().contiguous(), Some((1.0, 8.0)));
        assert_eq!(s.version(), 2);
        let v2 = version_file(&root, &s.id, 2).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(&v2).unwrap().permissions().mode();
            assert_eq!(m & 0o777, 0o600);
        }
        // Undo: back to 8 s, the undone file gone; the history persists.
        s.undo(&root).unwrap();
        assert!(!v2.exists());
        assert!((s.current().secs() - 8.0).abs() < 1e-9);
        let again = FileSession::load(&root, &s.id).unwrap();
        assert_eq!(again, s);
        // A new edit after an undo never reuses the undone name.
        s.apply(
            &root,
            EditOp::Keep {
                start: 1.0,
                end: 2.0,
            },
        )
        .unwrap();
        assert_eq!(s.version(), 3);
        assert!((s.current().secs() - 1.0).abs() < 1e-9);
        s.restore(&root).unwrap();
        assert!(!s.edited());
        assert!(version_file(&root, &s.id, 1).is_none());
        assert!(matches!(
            s.undo(&root),
            Err(EngineError::Edit(EditError::NothingToUndo))
        ));
        // Export: anywhere but over the file itself.
        assert!(matches!(
            s.export(&root, &src),
            Err(EngineError::Edit(EditError::SameAsSource))
        ));
        assert!(matches!(
            s.export(&root, &user.join("./interview.wav")),
            Err(EngineError::Edit(EditError::SameAsSource))
        ));
        let out = user.join("interview edited.wav");
        s.apply(&root, EditOp::TrimEnd { secs: 4.0 }).unwrap();
        s.export(&root, &out).unwrap();
        let (y, rate) = read_mono(&out).unwrap();
        assert_eq!(rate, 16_000);
        assert_eq!(y.len(), 6 * 16_000);
        // The user's file is exactly as it was; the session goes on close.
        assert_eq!(std::fs::read(&src).unwrap(), before);
        FileSession::close(&root, &s.id);
        assert!(!session_dir(&root, &s.id).exists());
        assert!(matches!(
            FileSession::load(&root, &s.id),
            Err(EngineError::Edit(EditError::Gone))
        ));
        assert!(version_file(&root, "../x", 0).is_none());
        sweep(&root);
        assert!(!root.join("cache").join(DIR).exists());
    }
}
