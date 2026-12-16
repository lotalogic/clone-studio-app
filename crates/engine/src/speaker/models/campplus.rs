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

//! CAM++ (3D-Speaker, trained on VoxCeleb), the speaker model chosen by the
//! speaker trial (`~/Dev/speaker-trial/RESULTS.md`, 2026-11-24): 512-dim
//! embeddings, cosine scores, Apache-2.0 code and weights, 29.6 MB, run on
//! the CPU by tract 0.19 (already linked for DeepFilterNet 3).
//!
//! - **Front end** ([`Fbank`]): Kaldi fbank as 3D-Speaker trains it, exactly
//!   as the trial's Rust port (checked there against kaldi-native-fbank +
//!   onnxruntime: cosine ≥ 0.9999999): 16 kHz float samples in [-1, 1],
//!   frames of 400 with a shift of 160 (`snip_edges`), DC removed,
//!   pre-emphasis 0.97, Povey window, 512-point FFT power, 80 Kaldi mel bins
//!   20 Hz to 8 kHz (Nyquist bin excluded, no normalisation),
//!   `ln(max(e, f32::EPSILON))`, then the per-bin mean over the utterance
//!   subtracted.
//! - **The graph patch, at load time** ([`patch_reduce_prod`]): tract
//!   0.19.16 cannot translate the statistics pooling's `ReduceProd` over a
//!   shape slice once the length is symbolic. The downloaded file stays the
//!   upstream one (its SHA-256 is pinned); the parsed protobuf is patched in
//!   memory before tract sees it: that one node becomes Cast to float →
//!   ReduceProd over axis 0 → Cast to int64, the same value (exact below
//!   2^24), as the trial's `scripts/patch_for_tract.py` writes it. Nothing is
//!   shipped or rewritten on disk; [`PATCH`] names it in the revision.
//! - **Input capped at 5 s** ([`MAX_EMBED_SECS`]): tract allocates per
//!   length (162 MB for 3 s, 337 MB for 16 s in the trial). Longer audio is
//!   embedded on its loudest 5 s ([`loudest_window`]): the caller already
//!   passes the voiced span, and the trial found windows falling in pauses
//!   scoring near 0 for their own speaker, so the most energetic window is
//!   the most voiced one. Enrolment phrases are about 5 s: whole.

use super::super::decide::Policy;
use super::super::{SpeakerFile, SpeakerModelSpec, SpeakerVerifier};
use crate::error::{EngineError, Result};
use crate::facts::MemoryNeed;
use crate::models::PinnedFile;
use realfft::RealFftPlanner;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tract_onnx::pb;
use tract_onnx::prelude::*;

pub const SAMPLE_RATE: usize = 16_000;
const FRAME: usize = 400;
const SHIFT: usize = 160;
const NFFT: usize = 512;
pub const NMEL: usize = 80;
/// Longest audio embedded at once (memory grows with the length).
pub const MAX_EMBED_SECS: f32 = 5.0;
/// The in-memory graph patch, part of the revision: embeddings made with
/// another patch are not compared with these.
pub const PATCH: &str = "reduceprod-cast-1";
pub const FILE_NAME: &str = "3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx";

/// The trial's decision rule (section 1 of its report): thresholds by
/// voiced length at about 1 % false acceptance, the recent-owner tier, and
/// the clone check on a 10 s sample of the assistant's voice.
pub const POLICY: Policy = Policy {
    bands: &[(2.5, 0.43), (1.5, 0.40), (0.8, 0.37)],
    recent_below_secs: 1.5,
    recent_threshold: 0.25,
    // RESULTS.md section 7: at 0.5 s, FA 0.3 to 0.6 % at 0.35, 0.0 to 0.1 %
    // at 0.43 (clean, far, babble 10 dB): under 1 % at 0.37.
    short_threshold: 0.37,
    recent_window_secs: 30.0,
    unsure_band: 0.03,
    strictness_step: 0.03,
    clone_threshold: 0.40,
    weak_phrase: 0.6,
};

pub static SPEC: SpeakerModelSpec = SpeakerModelSpec {
    id: "campplus-voxceleb",
    name: "CAM++ (3D-Speaker, VoxCeleb)",
    revision: "98daf9bc+reduceprod-cast-1",
    dim: 512,
    files: &[SpeakerFile {
        // sherpa-onnx's release of exported speaker models (an export of
        // ModelScope iic/speech_campplus_sv_en_voxceleb_16k); the SHA-256 is
        // the one of the release's checksum.txt, verified by the trial.
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx",
        file: PinnedFile {
            path: FILE_NAME,
            size: 29_596_979,
            sha256: "98daf9bcf1c8abf3db374fec4c27a5eda7c58705bb3f180d057b085a72a88bb5",
        },
    }],
    licence: "Apache-2.0 (3D-Speaker code and the ModelScope weights)",
    attribution: Some(
        "CAM++ by 3D-Speaker (Alibaba), trained on VoxCeleb; ONNX export by the sherpa-onnx project.",
    ),
    memory: MemoryNeed::Measured {
        min_bytes: 162_000_000,
        max_bytes: 337_000_000,
        note: "speaker trial of 2026-11-24 on the M2 Pro (tract 0.19.16, one thread): process peak 162 MB for a 3 s input and 337 MB for 16 s; the app caps the input at 5 s",
    },
    policy: POLICY,
    load,
};

fn load(dir: &Path) -> Result<Box<dyn SpeakerVerifier>> {
    Ok(Box::new(CamPlusPlus::load(&dir.join(FILE_NAME))?))
}

fn err(e: impl std::fmt::Display) -> EngineError {
    EngineError::Speaker(format!("CAM++: {e}"))
}

type Plan = SimplePlan<TypedFact, Box<dyn TypedOp>, Graph<TypedFact, Box<dyn TypedOp>>>;

/// The model, optimised once with a symbolic length, and its front end.
pub struct CamPlusPlus {
    plan: Mutex<Arc<Plan>>,
    fbank: Fbank,
}

impl CamPlusPlus {
    /// Reads, patches and optimises the graph (200 to 300 ms in the trial).
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).map_err(|e| EngineError::io(path, e))?;
        let mut proto = onnx()
            .proto_model_for_read(&mut bytes.as_slice())
            .map_err(err)?;
        let patched = patch_reduce_prod(&mut proto);
        if patched != 1 {
            return Err(err(format!(
                "expected one ReduceProd node to patch, found {patched}"
            )));
        }
        let mut m = onnx().model_for_proto_model(&proto).map_err(err)?;
        let t = m.symbol_table.sym("T").to_dim();
        m.set_input_fact(0, f32::fact([1.to_dim(), t, NMEL.to_dim()]).into())
            .map_err(err)?;
        for i in 0..m.output_outlets().map_err(err)?.len() {
            m.set_output_fact(i, InferenceFact::default())
                .map_err(err)?;
        }
        let plan = m
            .into_optimized()
            .map_err(err)?
            .into_runnable()
            .map_err(err)?;
        Ok(Self {
            plan: Mutex::new(Arc::new(plan)),
            fbank: Fbank::new(),
        })
    }

    /// The raw embedding of `samples` (16 kHz, at most [`MAX_EMBED_SECS`]).
    pub fn embed_raw(&self, samples: &[f32]) -> Result<Vec<f32>> {
        let (t, feats) = self.fbank.compute(samples);
        if t == 0 {
            return Err(err("too little audio"));
        }
        let plan = self.plan.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let input = tract_ndarray::Array3::from_shape_vec((1, t, NMEL), feats)
            .map_err(err)?
            .into_tensor();
        let out = plan.run(tvec!(input.into())).map_err(err)?;
        Ok(out[0].as_slice::<f32>().map_err(err)?.to_vec())
    }
}

impl SpeakerVerifier for CamPlusPlus {
    fn embed(&self, samples: &[f32]) -> Result<Vec<f32>> {
        let max = (MAX_EMBED_SECS * SAMPLE_RATE as f32) as usize;
        self.embed_raw(loudest_window(samples, max))
    }
}

/// The `len`-sample window of `x` with the most energy (stepped by 0.25 s),
/// or `x` whole when it is not longer.
pub fn loudest_window(x: &[f32], len: usize) -> &[f32] {
    if x.len() <= len || len == 0 {
        return x;
    }
    let step = SAMPLE_RATE / 4;
    // Prefix sums of energy, in f64 so long inputs keep their precision.
    let mut acc = Vec::with_capacity(x.len() + 1);
    acc.push(0.0f64);
    for v in x {
        let last = *acc.last().unwrap_or(&0.0);
        acc.push(last + f64::from(*v) * f64::from(*v));
    }
    let mut best = (0usize, f64::MIN);
    let mut start = 0;
    while start + len <= x.len() {
        let e = acc[start + len] - acc[start];
        if e > best.1 {
            best = (start, e);
        }
        start += step;
    }
    // The tail window, so the end of the audio is a candidate too.
    let last = x.len() - len;
    if acc[x.len()] - acc[last] > best.1 {
        best.0 = last;
    }
    &x[best.0..best.0 + len]
}

/// Replaces each `ReduceProd` node by Cast(float) → ReduceProd(axes [0],
/// keepdims 0) → Cast(int64), the trial's patch. Returns how many nodes
/// were patched.
pub fn patch_reduce_prod(model: &mut pb::ModelProto) -> usize {
    use pb::attribute_proto::AttributeType;
    use pb::tensor_proto::DataType;
    let Some(graph) = model.graph.as_mut() else {
        return 0;
    };
    let attr_int = |name: &str, v: i64| pb::AttributeProto {
        name: name.into(),
        r#type: AttributeType::Int as i32,
        i: v,
        ..Default::default()
    };
    let mut n = 0;
    let mut nodes = Vec::with_capacity(graph.node.len() + 2);
    for node in std::mem::take(&mut graph.node) {
        if node.op_type != "ReduceProd" || node.input.is_empty() || node.output.is_empty() {
            nodes.push(node);
            continue;
        }
        let (src, dst) = (node.input[0].clone(), node.output[0].clone());
        let (src_f, dst_f) = (format!("{src}_f"), format!("{dst}_f"));
        nodes.push(pb::NodeProto {
            input: vec![src],
            output: vec![src_f.clone()],
            name: format!("{}_cast_in", node.name),
            op_type: "Cast".into(),
            attribute: vec![attr_int("to", DataType::Float as i64)],
            ..Default::default()
        });
        nodes.push(pb::NodeProto {
            input: vec![src_f],
            output: vec![dst_f.clone()],
            name: node.name.clone(),
            op_type: "ReduceProd".into(),
            attribute: vec![
                pb::AttributeProto {
                    name: "axes".into(),
                    r#type: AttributeType::Ints as i32,
                    ints: vec![0],
                    ..Default::default()
                },
                attr_int("keepdims", 0),
            ],
            ..Default::default()
        });
        nodes.push(pb::NodeProto {
            input: vec![dst_f],
            output: vec![dst],
            name: format!("{}_cast_out", node.name),
            op_type: "Cast".into(),
            attribute: vec![attr_int("to", DataType::Int64 as i64)],
            ..Default::default()
        });
        n += 1;
    }
    graph.node = nodes;
    n
}

/// Kaldi fbank with 3D-Speaker's settings, then mean normalisation.
pub struct Fbank {
    window: Vec<f32>,
    /// Per mel bin: the first FFT bin and the weights from there.
    mel: Vec<(usize, Vec<f32>)>,
    fft: Arc<dyn realfft::RealToComplex<f32>>,
}

impl Default for Fbank {
    fn default() -> Self {
        Self::new()
    }
}

impl Fbank {
    pub fn new() -> Self {
        let window = (0..FRAME)
            .map(|i| {
                let a = 2.0 * std::f64::consts::PI / (FRAME as f64 - 1.0);
                (0.5 - 0.5 * (a * i as f64).cos()).powf(0.85) as f32
            })
            .collect();
        let mel_of = |f: f64| 1127.0 * (1.0 + f / 700.0).ln();
        let (lo, hi) = (mel_of(20.0), mel_of(SAMPLE_RATE as f64 / 2.0));
        let delta = (hi - lo) / (NMEL as f64 + 1.0);
        let bin_w = SAMPLE_RATE as f64 / NFFT as f64;
        let mut mel = Vec::with_capacity(NMEL);
        for b in 0..NMEL {
            let (l, c, r) = (
                lo + b as f64 * delta,
                lo + (b as f64 + 1.0) * delta,
                lo + (b as f64 + 2.0) * delta,
            );
            let mut first = None;
            let mut w = Vec::new();
            for i in 0..NFFT / 2 {
                let m = mel_of(bin_w * i as f64);
                if m > l && m < r {
                    let v = if m <= c {
                        (m - l) / (c - l)
                    } else {
                        (r - m) / (r - c)
                    };
                    first.get_or_insert(i);
                    w.push(v as f32);
                }
            }
            mel.push((first.unwrap_or(0), w));
        }
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(NFFT);
        Self { window, mel, fft }
    }

    /// `T x 80`, row major, mean-normalised per bin; `T = 0` under 25 ms.
    pub fn compute(&self, x: &[f32]) -> (usize, Vec<f32>) {
        if x.len() < FRAME {
            return (0, Vec::new());
        }
        let t = 1 + (x.len() - FRAME) / SHIFT;
        let mut out = vec![0f32; t * NMEL];
        let mut buf = vec![0f32; NFFT];
        let mut spec = self.fft.make_output_vec();
        let mut scratch = self.fft.make_scratch_vec();
        for f in 0..t {
            let fr = &x[f * SHIFT..f * SHIFT + FRAME];
            let mean = fr.iter().sum::<f32>() / FRAME as f32;
            for (b, v) in buf.iter_mut().zip(fr) {
                *b = v - mean;
            }
            for i in (1..FRAME).rev() {
                buf[i] -= 0.97 * buf[i - 1];
            }
            buf[0] -= 0.97 * buf[0];
            for (b, w) in buf.iter_mut().zip(&self.window) {
                *b *= w;
            }
            for v in buf[FRAME..].iter_mut() {
                *v = 0.0;
            }
            // The sizes come from the plan itself: it cannot fail.
            if self
                .fft
                .process_with_scratch(&mut buf, &mut spec, &mut scratch)
                .is_err()
            {
                continue;
            }
            let row = &mut out[f * NMEL..(f + 1) * NMEL];
            for (b, (first, w)) in self.mel.iter().enumerate() {
                let mut e = 0f32;
                for (k, wk) in w.iter().enumerate() {
                    e += wk * spec[first + k].norm_sqr();
                }
                row[b] = e.max(f32::EPSILON).ln();
            }
        }
        for b in 0..NMEL {
            let m = (0..t).map(|f| out[f * NMEL + b]).sum::<f32>() / t as f32;
            for f in 0..t {
                out[f * NMEL + b] -= m;
            }
        }
        (t, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn testdata() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/speaker")
    }

    fn reference() -> (Vec<f32>, Value) {
        let wav = crate::zonos::audio::read_wav(&testdata().join("ref_3s.wav")).unwrap();
        assert_eq!(wav.rate, 16_000);
        let json: Value =
            serde_json::from_slice(&std::fs::read(testdata().join("campplus.json")).unwrap())
                .unwrap();
        (wav.samples, json)
    }

    fn floats(v: &Value) -> Vec<f32> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_f64().unwrap() as f32)
            .collect()
    }

    /// The trial's reference vector: rows 0-2 and the last fbank row of a
    /// 3 s French clip, from kaldi-native-fbank.
    #[test]
    fn fbank_matches_the_reference_vector() {
        let (x, r) = reference();
        let (t, f) = Fbank::new().compute(&x);
        assert_eq!(t as u64, r["frames"].as_u64().unwrap());
        let mut worst = 0f32;
        for (i, row) in r["fbank_rows_0_2"].as_array().unwrap().iter().enumerate() {
            for (a, b) in floats(row).iter().zip(&f[i * NMEL..(i + 1) * NMEL]) {
                worst = worst.max((a - b).abs());
            }
        }
        for (a, b) in floats(&r["fbank_last_row"])
            .iter()
            .zip(&f[(t - 1) * NMEL..t * NMEL])
        {
            worst = worst.max((a - b).abs());
        }
        assert!(worst < 1e-3, "fbank max abs diff {worst}");
    }

    #[test]
    fn the_input_is_capped_at_its_loudest_five_seconds() {
        let sr = SAMPLE_RATE;
        // 2 s quiet, 5 s loud, 3 s quiet.
        let mut x = vec![0.01f32; 2 * sr];
        x.extend((0..5 * sr).map(|i| 0.5 * (i as f32 * 0.05).sin()));
        x.extend(vec![0.01f32; 3 * sr]);
        let w = loudest_window(&x, 5 * sr);
        assert_eq!(w.len(), 5 * sr);
        let off = w.as_ptr() as usize - x.as_ptr() as usize;
        assert_eq!(off / 4, 2 * sr);
        // Short input: whole.
        assert_eq!(loudest_window(&x[..sr], 5 * sr).len(), sr);
        // A loud tail is reachable.
        let mut y = vec![0.01f32; 7 * sr + 100];
        let n = y.len();
        for v in &mut y[n - 5 * sr..] {
            *v = 0.4;
        }
        let w = loudest_window(&y, 5 * sr);
        assert_eq!(w.as_ptr() as usize - y.as_ptr() as usize, (n - 5 * sr) * 4);
    }

    #[test]
    fn the_patch_rewrites_one_reduce_prod_node() {
        let node = |op: &str, i: &str, o: &str| pb::NodeProto {
            input: vec![i.into()],
            output: vec![o.into()],
            op_type: op.into(),
            name: format!("n_{o}"),
            ..Default::default()
        };
        let mut m = pb::ModelProto {
            graph: Some(pb::GraphProto {
                node: vec![
                    node("Shape", "x", "s"),
                    node("ReduceProd", "s", "p"),
                    node("Cast", "p", "y"),
                ],
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(patch_reduce_prod(&mut m), 1);
        let ops: Vec<(String, Vec<String>, Vec<String>)> = m
            .graph
            .unwrap()
            .node
            .into_iter()
            .map(|n| (n.op_type, n.input, n.output))
            .collect();
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(ops[1], ("Cast".into(), s(&["s"]), s(&["s_f"])));
        assert_eq!(ops[2], ("ReduceProd".into(), s(&["s_f"]), s(&["p_f"])));
        assert_eq!(ops[3], ("Cast".into(), s(&["p_f"]), s(&["p"])));
        assert_eq!(ops.len(), 5);
    }

    /// The real model against the trial's embedding (onnxruntime on the
    /// original file). Needs the model: `CLONE_STUDIO_SPEAKER_MODEL_DIR`
    /// holding the ONNX file (e.g. `~/Dev/speaker-trial/downloads/models`);
    /// skipped without it.
    #[test]
    fn embedding_matches_the_reference_vector() {
        let Some(dir) = std::env::var_os("CLONE_STUDIO_SPEAKER_MODEL_DIR") else {
            eprintln!("skipped: CLONE_STUDIO_SPEAKER_MODEL_DIR is not set");
            return;
        };
        let path = Path::new(&dir).join(FILE_NAME);
        if !path.is_file() {
            eprintln!("skipped: {} is missing", path.display());
            return;
        }
        let (x, r) = reference();
        let m = CamPlusPlus::load(&path).unwrap();
        let e = m.embed(&x).unwrap();
        let want = floats(&r["embedding"]);
        assert_eq!(e.len(), 512);
        let cos = crate::speaker::cosine(&e, &want);
        let diff = e
            .iter()
            .zip(&want)
            .map(|(a, b)| (a - b).abs())
            .fold(0f32, f32::max);
        eprintln!("CAM++ reference: cosine {cos}, max abs diff {diff}");
        assert!(cos > 0.99999, "cosine {cos}");
    }
}
