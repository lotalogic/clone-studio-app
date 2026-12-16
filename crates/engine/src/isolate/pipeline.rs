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

//! [`Engine::isolate_voices`]: the steps of the voice isolation trial, in
//! order, with progress, a time estimate and cancellation between (and
//! inside) the long steps.

use super::diarise::{self, Group, RunFacts, Segment};
use super::{
    DiscardedGroup, IsolatedClip, IsolatedVideo, IsolatedVoice, IsolationMethod, IsolationProgress,
    IsolationRequest, IsolationResult, IsolationStage, IsolationTimings, METHOD_WINDOWS,
    METHOD_WITH_SORTFORMER, PIPELINE_VERSION,
};
use crate::engine::Engine;
use crate::error::{EngineError, Result};
use crate::separate::Stereo;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

const SR16: u32 = 16_000;

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| EngineError::Internal(format!("isolation task: {e}")))?
}

fn check(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        Err(EngineError::Cancelled)
    } else {
        Ok(())
    }
}

fn to_16k(x: &[f32], rate: u32) -> Result<Vec<f32>> {
    crate::zonos::audio::resample(
        &crate::zonos::audio::Mono {
            samples: x.to_vec(),
            rate,
        },
        SR16,
    )
    .map(|m| m.samples)
}

fn slice(x: &[f32], rate: u32, a: f32, b: f32) -> &[f32] {
    let i = ((a.max(0.0) * rate as f32) as usize).min(x.len());
    let j = ((b.max(0.0) * rate as f32) as usize).clamp(i, x.len());
    &x[i..j]
}

fn stage_name(s: IsolationStage) -> &'static str {
    match s {
        IsolationStage::Downloading => "downloading",
        IsolationStage::Separating => "separating",
        IsolationStage::Detecting => "detecting",
        IsolationStage::Recognising => "recognising",
        IsolationStage::Transcribing => "transcribing",
    }
}

struct ClearDiarizer(std::sync::Arc<std::sync::Mutex<Option<(&'static str, String)>>>);

impl Drop for ClearDiarizer {
    fn drop(&mut self) {
        if let Ok(mut g) = self.0.lock() {
            *g = None;
        }
    }
}

impl Engine {
    /// A stored result `id` of `key`, reused (the video touched).
    async fn reuse_isolation(
        &self,
        root: &std::path::Path,
        id: &str,
        key: &crate::media::MediaKey,
    ) -> Result<Option<IsolationResult>> {
        let (r3, id2) = (root.to_path_buf(), id.to_string());
        let Some(r) = blocking(move || Ok(super::load_cached(&r3, &id2))).await? else {
            return Ok(None);
        };
        log::info!("isolation {id}: reused from the download memory");
        let (mem, v) = (self.downloads().clone(), key.as_key());
        blocking(move || {
            mem.touch_video(&v);
            Ok(())
        })
        .await?;
        Ok(Some(r))
    }

    /// Isolates the voices of `[start, end]` of a YouTube video (see the
    /// module documentation). Needs the separator and the speaker model
    /// installed (Sortformer is used when installed); downloads the 0.9 MB
    /// speech detector if missing. A result already stored for the same
    /// request is returned at once.
    pub async fn isolate_voices(
        &self,
        req: &IsolationRequest,
        progress: &(dyn Fn(IsolationProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<IsolationResult> {
        self.isolate_voices_with(req, false, progress, cancel).await
    }

    /// [`Engine::isolate_voices`]; `fresh`: the audio downloaded again and
    /// everything recomputed, the stored result replaced only once the new
    /// one is complete (a failure keeps it). The result is recorded in the
    /// download memory.
    pub async fn isolate_voices_with(
        &self,
        req: &IsolationRequest,
        fresh: bool,
        progress: &(dyn Fn(IsolationProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<IsolationResult> {
        let model_id = self.separator(None).map(|s| s.manifest().id.clone());
        let task = self.tasks().start(
            crate::runtime_diag::TaskKind::Isolation,
            model_id,
            Some("downloading"),
        );
        let on_progress = |p: IsolationProgress| {
            task.set_phase(stage_name(p.stage));
            if let Some(f) = p.fraction {
                task.set_progress(f);
            }
            progress(p);
        };
        let result = self
            .isolate_voices_inner(req, fresh, &on_progress, cancel)
            .await;
        if let Ok(r) = &result {
            task.set_audio_secs(r.duration_secs);
        }
        task.finish(crate::runtime_diag::task_outcome_of(&result));
        result
    }

    async fn isolate_voices_inner(
        &self,
        req: &IsolationRequest,
        fresh: bool,
        progress: &(dyn Fn(IsolationProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<IsolationResult> {
        let root = self.root().to_path_buf();
        let link = crate::media::parse_media_link(&req.url)?;
        crate::media::validate_long_range(req.start_secs, req.end_secs)?;
        let sep = self
            .separator(None)
            .ok_or_else(|| EngineError::SeparatorNotInstalled("voice separator".into()))?
            .clone();
        let m = sep.manifest();
        // The item's key: read from a YouTube link, else remembered for
        // this link; otherwise only known once yt-dlp has probed it.
        let known = match link.known_key() {
            Some(k) => Some(k),
            None => {
                let (mem, u) = (self.downloads().clone(), req.url.clone());
                blocking(move || Ok(mem.key_for_link(&u)))
                    .await?
                    .and_then(|k| crate::media::MediaKey::from_stored(&k))
            }
        };
        let rid = |k: &crate::media::MediaKey| {
            super::result_id(
                &k.result_part(),
                req.start_secs,
                req.end_secs,
                &m.revision(),
            )
        };
        if !fresh
            && let Some(k) = &known
            && let Some(r) = self.reuse_isolation(&root, &rid(k), k).await?
        {
            return Ok(r);
        }
        // In use while it runs: never evicted meanwhile.
        let _held = known.as_ref().map(|k| self.downloads().hold(&k.as_key()));
        if !self.speaker().installed() {
            return Err(EngineError::NoSpeakerModel);
        }
        if !self.vad_installed().await {
            self.install_vad(&|_| {}, cancel).await?;
        }
        let est_audio = (req.end_secs - req.start_secs).max(0.0);
        let estimate = super::estimate_secs(est_audio, m.secs_per_audio_sec);
        let started = Instant::now();
        let left = |done_fraction: f64| -> Option<f64> {
            Some(((1.0 - done_fraction).max(0.0) * estimate).round())
        };
        let mut timings = IsolationTimings::default();

        // 1. Download, stereo, float.
        let t = Instant::now();
        let dl = |p: crate::progress::ImportProgress| {
            let f = match (p.downloaded_bytes, p.total_bytes) {
                (Some(d), Some(t)) if t > 0 => Some(d as f32 / t as f32),
                _ => None,
            };
            progress(IsolationProgress {
                stage: IsolationStage::Downloading,
                fraction: f,
                remaining_secs: left(0.0),
            });
        };
        let audio = self
            .import_video_stereo_with(&req.url, req.start_secs, req.end_secs, fresh, &dl, cancel)
            .await?;
        let key = audio.key.clone();
        let id = rid(&key);
        let _held_now = known
            .is_none()
            .then(|| self.downloads().hold(&key.as_key()));
        if !fresh
            && known.is_none()
            && let Some(r) = self.reuse_isolation(&root, &id, &key).await?
        {
            return Ok(r);
        }
        let final_dir = super::cache_dir(&root, &id);
        // Built aside, moved in place once complete.
        let dir = final_dir.with_extension("new");
        let d2 = dir.clone();
        blocking(move || {
            let _ = std::fs::remove_dir_all(&d2);
            std::fs::create_dir_all(&d2).map_err(|e| EngineError::io(&d2, e))?;
            super::restrict(&d2, true);
            if let Some(p) = d2.parent() {
                super::restrict(p, true);
            }
            Ok(())
        })
        .await?;
        let fail = |e: EngineError| {
            let d = dir.clone();
            std::thread::spawn(move || {
                let _ = std::fs::remove_dir_all(d);
            });
            e
        };
        timings.download_secs = t.elapsed().as_secs_f64();
        let (start, end) = (audio.start_secs, audio.end_secs);
        let original = Stereo::from_interleaved(&audio.samples, audio.sample_rate);
        let rate = original.rate;
        let total_secs = original.secs() as f32;
        let (o2, d2) = (original.interleaved(), dir.clone());
        blocking(move || super::write_wav(&d2.join("original.wav"), &o2, rate, 2))
            .await
            .map_err(fail)?;
        check(cancel).map_err(fail)?;

        // 2. Separate (heavy; residency; killed after).
        let t = Instant::now();
        let sep_progress = |f: f32| {
            progress(IsolationProgress {
                stage: IsolationStage::Separating,
                fraction: Some(f),
                remaining_secs: left(0.85 * f64::from(f)),
            })
        };
        progress(IsolationProgress {
            stage: IsolationStage::Separating,
            fraction: Some(0.0),
            remaining_secs: left(0.0),
        });
        let (vocals, _info) = self
            .separate_vocals(&original, &dir, &sep_progress, cancel, req.despite_memory)
            .await
            .map_err(fail)?;
        timings.separate_secs = t.elapsed().as_secs_f64();
        let (v2, d2) = (vocals.interleaved(), dir.clone());
        blocking(move || super::write_wav(&d2.join("vocals.wav"), &v2, rate, 2))
            .await
            .map_err(fail)?;
        check(cancel).map_err(fail)?;

        // 3. Speech detection on the vocals, 16 kHz mono.
        let t = Instant::now();
        progress(IsolationProgress {
            stage: IsolationStage::Detecting,
            fraction: None,
            remaining_secs: left(0.86),
        });
        let vocals_mono = vocals.mono();
        let orig_mono = original.mono();
        let v16 = {
            let v = vocals_mono.clone();
            blocking(move || to_16k(&v, rate)).await.map_err(fail)?
        };
        let vad = self.load_vad().map_err(fail)?;
        let (probs, frame_secs) = {
            let v = v16.clone();
            blocking(move || {
                let mut vad = vad;
                let frame = vad.frame_samples() as f32 / SR16 as f32;
                let mut p = Vec::new();
                for c in v.chunks(SR16 as usize) {
                    p.extend(vad.feed(c)?);
                }
                Ok((p, frame))
            })
            .await
            .map_err(fail)?
        };
        let segs = diarise::segments(&probs, frame_secs, total_secs);
        let wins = diarise::windows(&segs);
        log::info!(
            "isolation {id}: {} speech segments, {:.1} s, {} windows",
            segs.len(),
            segs.iter().map(Segment::secs).sum::<f32>(),
            wins.len()
        );
        if wins.is_empty() {
            return Err(fail(EngineError::IsolationNoSpeech));
        }

        // 4. CAM++ on every window.
        let verifier = self.speaker().loaded_verifier().map_err(fail)?;
        let embs = {
            let (v, w, c) = (v16.clone(), wins.clone(), cancel.clone());
            let n = w.len();
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<f32>();
            let job = tokio::task::spawn_blocking(move || -> Result<Vec<Vec<f32>>> {
                let mut out = Vec::with_capacity(n);
                for (k, (a, b)) in w.iter().enumerate() {
                    if c.is_cancelled() {
                        return Err(EngineError::Cancelled);
                    }
                    out.push(verifier.embed(slice(&v, SR16, *a, *b))?);
                    if k % 8 == 0 {
                        let _ = tx.send((k + 1) as f32 / n as f32);
                    }
                }
                Ok(out)
            });
            tokio::pin!(job);
            loop {
                tokio::select! {
                    r = &mut job => break r.map_err(|e| EngineError::Internal(e.to_string())).and_then(|x| x).map_err(fail)?,
                    Some(f) = rx.recv() => progress(IsolationProgress {
                        stage: IsolationStage::Recognising,
                        fraction: Some(f),
                        remaining_secs: left(0.87 + 0.06 * f64::from(f)),
                    }),
                }
            }
        };
        check(cancel).map_err(fail)?;

        // 5. Sortformer, when installed: overlapped speech is nobody's.
        let grid_frames = (total_secs / diarise::GRID) as usize + 1;
        let (excluded, sortformer) = if self.sortformer_installed().await {
            let (models, v, slot) = (
                root.join("models"),
                v16.clone(),
                self.active_diarizer.clone(),
            );
            let _clear = ClearDiarizer(slot.clone());
            match blocking(move || {
                super::sortformer::diarise_with_device(&models, &v, |dev| {
                    if let Ok(mut g) = slot.lock() {
                        *g = Some((super::sortformer::ID, dev.to_string()));
                    }
                })
            })
            .await
            {
                Ok(turns) => {
                    let ex = super::sortformer::overlap_frames(&turns, grid_frames, diarise::GRID);
                    let n = super::sortformer::speakers(&turns, 3.0);
                    (ex, Some(n))
                }
                Err(e) => {
                    log::warn!("isolation {id}: Sortformer failed, going on without it: {e}");
                    (Vec::new(), None)
                }
            }
        } else {
            (Vec::new(), None)
        };
        let overlap_secs =
            sortformer.map(|_| excluded.iter().filter(|x| **x).count() as f32 * diarise::GRID);

        // 6. Voices.
        let clusters = diarise::cluster(&wins, &embs);
        if clusters.centroids.is_empty() {
            return Err(fail(EngineError::IsolationNoVoices));
        }
        let labels = diarise::label_frames(total_secs, &wins, &embs, &clusters.centroids);
        let vad_at = |k: usize| {
            let i = ((k as f32 * diarise::GRID) / frame_secs) as usize;
            probs
                .get(i.min(probs.len().saturating_sub(1)))
                .copied()
                .unwrap_or(0.0)
        };
        let runs = diarise::runs(&labels, &segs, vad_at, &excluded);
        timings.detect_secs = t.elapsed().as_secs_f64();
        log::info!(
            "isolation {id}: {} voices before checks, {} small clusters, {} runs{}",
            clusters.centroids.len(),
            clusters.small.len(),
            runs.len(),
            sortformer.map_or(String::new(), |n| format!(
                ", Sortformer heard {n} speakers"
            ))
        );

        // 7. Transcripts and levels of each run.
        let t = Instant::now();
        let mut facts = Vec::with_capacity(runs.len());
        for (k, r) in runs.iter().enumerate() {
            check(cancel).map_err(fail)?;
            progress(IsolationProgress {
                stage: IsolationStage::Transcribing,
                fraction: Some(k as f32 / runs.len().max(1) as f32),
                remaining_secs: left(0.93 + 0.06 * k as f64 / runs.len().max(1) as f64),
            });
            let mut pcm = slice(&v16, SR16, r.start, r.end).to_vec();
            if pcm.len() < SR16 as usize / 10 {
                pcm.resize(SR16 as usize / 10, 0.0);
            }
            let text = match self.transcribe(pcm, req.language.clone()).await {
                Ok(t) => t.text.trim().to_string(),
                Err(e) => {
                    log::warn!("isolation {id}: a run could not be transcribed: {e}");
                    String::new()
                }
            };
            let voice = slice(&vocals_mono, rate, r.start, r.end);
            let orig = slice(&orig_mono, rate, r.start, r.end);
            let music: Vec<f32> = orig.iter().zip(voice).map(|(o, v)| o - v).collect();
            let level = diarise::level_db(voice);
            facts.push(RunFacts {
                run: r.clone(),
                words: diarise::count_words(&text),
                text,
                level_db: level,
                music_over_db: diarise::level_db(&music) - level,
            });
        }
        let groups = diarise::groups(facts);

        // 8. Excerpts and references, written; the reference transcribed.
        let abs = |p: &diarise::Pieces| -> Vec<(f64, f64)> {
            p.iter()
                .map(|(a, b)| {
                    (
                        ((start + f64::from(*a)) * 10.0).round() / 10.0,
                        ((start + f64::from(*b)) * 10.0).round() / 10.0,
                    )
                })
                .collect()
        };
        let pitch = |g: &Group| -> Option<f32> {
            let mut x = Vec::new();
            for r in &g.runs {
                x.extend_from_slice(slice(&v16, SR16, r.run.start, r.run.end));
            }
            diarise::median_f0(&x)
        };
        let mut voices = Vec::new();
        let mut discarded = Vec::new();
        for g in &groups {
            let ranges = abs(&g.runs.iter().map(|r| (r.run.start, r.run.end)).collect());
            let f0 = pitch(g);
            let hint = diarise::pitch_hint(f0).map(String::from);
            if let Some(reason) = g.discarded {
                discarded.push(DiscardedGroup {
                    speech_secs: g.speech_secs,
                    ranges,
                    reason,
                    pitch_hint: hint,
                });
                continue;
            }
            let number = voices.len() as u32 + 1;
            let (ex, rf) = (diarise::excerpt(g), diarise::reference(g));
            let ex_x = diarise::join(&vocals_mono, rate, 1, &ex, Some(diarise::EXCERPT_MAX_SECS));
            let rf_x = diarise::join(&vocals_mono, rate, 1, &rf, None);
            let (ex_name, rf_name) = (
                format!("voice-{number}-excerpt.wav"),
                format!("voice-{number}-reference.wav"),
            );
            let (d2, e2, r2, en, rn) = (
                dir.clone(),
                ex_x.clone(),
                rf_x.clone(),
                ex_name.clone(),
                rf_name.clone(),
            );
            blocking(move || {
                super::write_wav(&d2.join(&en), &e2, rate, 1)?;
                super::write_wav(&d2.join(&rn), &r2, rate, 1)
            })
            .await
            .map_err(fail)?;
            let r16 = {
                let x = rf_x.clone();
                blocking(move || to_16k(&x, rate)).await.map_err(fail)?
            };
            let transcript = self
                .transcribe(r16, req.language.clone())
                .await
                .map(|t| t.text.trim().to_string())
                .ok()
                .filter(|t| !t.is_empty());
            voices.push(IsolatedVoice {
                number,
                speech_secs: g.speech_secs,
                ranges,
                words: g.words,
                pitch_hz: f0.map(|f| f.round()),
                pitch_hint: hint,
                excerpt: IsolatedClip {
                    file: ex_name,
                    secs: ex_x.len() as f32 / rate as f32,
                    ranges: abs(&ex),
                    transcript: None,
                },
                reference: IsolatedClip {
                    file: rf_name,
                    secs: rf_x.len() as f32 / rate as f32,
                    ranges: abs(&rf),
                    transcript,
                },
                edit: None,
            });
        }
        timings.transcribe_secs = t.elapsed().as_secs_f64();
        let result = IsolationResult {
            id: id.clone(),
            version: PIPELINE_VERSION,
            video: IsolatedVideo {
                url: audio.link.clone(),
                video_id: key.as_key(),
                title: audio.title.clone(),
                start_secs: start,
                end_secs: end,
            },
            method: IsolationMethod {
                separator: m.id.clone(),
                separator_revision: m.revision(),
                diarisation: if sortformer.is_some() {
                    METHOD_WITH_SORTFORMER
                } else {
                    METHOD_WINDOWS
                }
                .into(),
            },
            duration_secs: f64::from(total_secs),
            original_file: "original.wav".into(),
            vocals_file: "vocals.wav".into(),
            voices,
            discarded,
            sortformer_speakers: sortformer,
            overlap_secs,
            timings,
            created_ms: now_ms(),
        };
        let (d2, bytes) = (
            dir.clone(),
            serde_json::to_vec_pretty(&result).map_err(|e| EngineError::Internal(e.to_string()))?,
        );
        let fd = final_dir.clone();
        let stored = blocking(move || {
            let p = d2.join("result.json");
            std::fs::write(&p, bytes).map_err(|e| EngineError::io(&p, e))?;
            super::restrict(&p, false);
            // The new result replaces the old one only now.
            let _ = std::fs::remove_dir_all(&fd);
            std::fs::rename(&d2, &fd).map_err(|e| EngineError::io(&fd, e))?;
            Ok(crate::artifacts::disk_usage(&fd).unwrap_or(0))
        })
        .await
        .map_err(fail)?;
        let (mem, v, rec) = (
            self.downloads().clone(),
            key.as_key(),
            crate::downloads::IsolationRecord {
                result_id: id.clone(),
                start_secs: req.start_secs,
                end_secs: req.end_secs,
                separator: result.method.separator.clone(),
                separator_revision: result.method.separator_revision.clone(),
                pipeline_version: PIPELINE_VERSION,
                diarisation: result.method.diarisation.clone(),
                voices: result.voices.len() as u32,
                bytes: stored,
                created_ms: crate::downloads::now_ms(),
            },
        );
        blocking(move || {
            mem.record_isolation(&v, rec);
            Ok(())
        })
        .await?;
        log::info!(
            "isolation {id}: {} voice(s), {} group(s) set aside, {:.1} s of audio in {:.0} s",
            result.voices.len(),
            result.discarded.len(),
            total_secs,
            started.elapsed().as_secs_f64()
        );
        Ok(result)
    }
}
