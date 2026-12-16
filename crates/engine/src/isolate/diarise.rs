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

//! Who speaks when in an isolated vocals stem, and which parts of each voice
//! are worth listening to and cloning. Pure logic over numbers the pipeline
//! computes (VAD probabilities, CAM++ window embeddings, transcripts,
//! levels): everything here runs in tests without a model.
//!
//! Every constant comes from the voice isolation trial
//! (`~/Dev/voice-isolation-trial`, 2026-11-25: `scripts/segment.py`,
//! `diar.py`, `produce.py`, logs `sweep*_roformer.txt`), where this pipeline
//! found the two voices of a hard excerpt (a film scene, loud music and
//! effects) and set a group of shouts aside.

/// The frame grid of the labels, in seconds.
pub const GRID: f32 = 0.1;

// ---------------------------------------------------------------- VAD

/// Speech starts at this Silero probability...
pub const VAD_ON: f32 = 0.5;
/// ...and goes on while at least this (the hands-free detector's hysteresis).
pub const VAD_OFF: f32 = 0.35;
/// A segment ends after this much below [`VAD_OFF`] (`segment.py` gap).
pub const VAD_GAP_SECS: f32 = 0.3;
/// Shorter segments are dropped.
pub const MIN_SEGMENT_SECS: f32 = 0.25;
/// Each segment is padded by this on both sides.
pub const SEGMENT_PAD_SECS: f32 = 0.1;

// ---------------------------------------------------------------- windows

/// CAM++ windows: 1.5 s every 0.5 s inside a segment (the trial's sweep: 2
/// and 2.5 s windows merged the two voices).
pub const WINDOW_SECS: f32 = 1.5;
pub const HOP_SECS: f32 = 0.5;
/// Segments shorter than this get no window.
pub const MIN_WINDOW_SECS: f32 = 0.6;
/// Windows at least this long are clustered (shorter ones only vote).
pub const RELIABLE_SECS: f32 = 1.0;

// ---------------------------------------------------------------- clusters

/// Average-linkage clustering of the windows stops below this mean cosine
/// similarity between two clusters ("clustering at 0.2").
pub const CLUSTER_SIMILARITY: f32 = 0.2;
/// Then clusters whose mean voices agree at least this much are one voice
/// (the sweep: 0.25 merged the two voices, 0.35 split one).
pub const MERGE_SIMILARITY: f32 = 0.3;
/// A cluster covering less than this many seconds is not a voice: its
/// windows go to the nearest voice.
pub const MIN_CLUSTER_SPAN_SECS: f32 = 3.0;
/// A frame whose best voice scores under this is nobody's.
pub const MIN_FRAME_SIMILARITY: f32 = 0.2;

// ---------------------------------------------------------------- turns

/// A change of voice inside a segment moves to the nearest real pause (VAD
/// under this) within [`SNAP_FRAMES`] frames: window embeddings place a
/// turn 0.3 to 1 s off.
pub const SNAP_VAD: f32 = 0.3;
pub const SNAP_FRAMES: usize = 10;
/// Without such a pause, this much is trimmed on each side of the change
/// (the boundary is unsure there)...
pub const UNSURE_TRIM_SECS: f32 = 0.4;
/// ...and this much at a sure change.
pub const SURE_TRIM_SECS: f32 = 0.1;
/// Shorter runs are dropped.
pub const MIN_RUN_SECS: f32 = 0.5;

// ---------------------------------------------------------------- voices

/// A run's words count when it has at least this many...
pub const MIN_RUN_WORDS: usize = 2;
/// ...the music the separator removed is less than this many dB above it
/// (over louder music the speech-to-text invents words on shouts)...
pub const MAX_MUSIC_OVER_DB: f32 = 3.0;
/// ...and it is louder than this.
pub const MIN_RUN_DB: f32 = -30.0;
/// A voice needs this many counted words...
pub const MIN_VOICE_WORDS: usize = 8;
/// ...in this much speech.
pub const MIN_VOICE_SPEECH_SECS: f32 = 4.0;
/// The listening excerpt: one run of this length, or the best runs joined.
pub const EXCERPT_MIN_SECS: f32 = 5.0;
pub const EXCERPT_MAX_SECS: f32 = 8.0;
/// The cloning reference: the best runs until this much...
pub const REFERENCE_MIN_SECS: f32 = 10.0;
/// ...never more than this (the app's range limit).
pub const REFERENCE_MAX_SECS: f32 = 20.0;
/// Silence between joined pieces.
pub const JOIN_GAP_SECS: f32 = 0.25;
/// Pitch hint bounds (median f0): low under, high over.
pub const LOW_PITCH_HZ: f32 = 160.0;
pub const HIGH_PITCH_HZ: f32 = 180.0;

// ================================================================ VAD

/// A stretch of speech, in seconds from the start of the audio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub start: f32,
    pub end: f32,
}

impl Segment {
    pub fn secs(&self) -> f32 {
        self.end - self.start
    }
}

/// Speech segments from Silero probabilities (one per `frame_secs`), as the
/// hands-free detector segments: hysteresis, a gap to end, short ones out,
/// then padded.
pub fn segments(probs: &[f32], frame_secs: f32, total_secs: f32) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut on = false;
    let (mut start, mut last) = (0.0f32, 0.0f32);
    for (i, p) in probs.iter().enumerate() {
        let t = i as f32 * frame_secs;
        if !on {
            if *p >= VAD_ON {
                on = true;
                start = t;
                last = t;
            }
        } else if *p >= VAD_OFF {
            last = t;
        } else if t - last > VAD_GAP_SECS {
            out.push(Segment {
                start,
                end: last + frame_secs,
            });
            on = false;
        }
    }
    if on {
        out.push(Segment {
            start,
            end: last + frame_secs,
        });
    }
    out.into_iter()
        .filter(|s| s.secs() >= MIN_SEGMENT_SECS)
        .map(|s| Segment {
            start: (s.start - SEGMENT_PAD_SECS).max(0.0),
            end: (s.end + SEGMENT_PAD_SECS).min(total_secs),
        })
        .collect()
}

/// The CAM++ windows over the segments.
pub fn windows(segs: &[Segment]) -> Vec<(f32, f32)> {
    let mut w = Vec::new();
    for s in segs {
        let (a, b) = (s.start, s.end);
        if b - a < MIN_WINDOW_SECS {
            continue;
        }
        if b - a <= WINDOW_SECS {
            w.push((a, b));
            continue;
        }
        let mut t = a;
        while t + WINDOW_SECS < b {
            w.push((t, t + WINDOW_SECS));
            t += HOP_SECS;
        }
        w.push((b - WINDOW_SECS, b));
    }
    w
}

// ================================================================ clusters

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn normalise(mut v: Vec<f32>) -> Vec<f32> {
    let n = dot(&v, &v).sqrt();
    if n > 0.0 && n.is_finite() {
        for x in &mut v {
            *x /= n;
        }
    }
    v
}

fn mean_of<'a>(vs: impl Iterator<Item = &'a Vec<f32>>) -> Vec<f32> {
    let mut m: Vec<f32> = Vec::new();
    for v in vs {
        if m.is_empty() {
            m = vec![0.0; v.len()];
        }
        for (a, x) in m.iter_mut().zip(v) {
            *a += x;
        }
    }
    normalise(m)
}

/// Average-linkage agglomerative clustering on cosine similarity: merges
/// the two clusters of highest mean pairwise similarity while it is at
/// least `min_similarity` (scipy's `linkage(average)` cut at `1 - min`).
/// `embs` must be normalised. Returns a cluster index per item.
pub fn average_linkage(embs: &[Vec<f32>], min_similarity: f32) -> Vec<usize> {
    let n = embs.len();
    let mut members: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
    let mut alive: Vec<bool> = vec![true; n];
    // Mean similarity between clusters (Lance-Williams update).
    let mut sim = vec![vec![0f32; n]; n];
    for i in 0..n {
        for j in 0..n {
            sim[i][j] = dot(&embs[i], &embs[j]);
        }
    }
    loop {
        let mut best = (usize::MAX, usize::MAX, f32::MIN);
        for i in 0..n {
            if !alive[i] {
                continue;
            }
            for j in i + 1..n {
                if alive[j] && sim[i][j] > best.2 {
                    best = (i, j, sim[i][j]);
                }
            }
        }
        let (a, b, s) = best;
        if a == usize::MAX || s < min_similarity {
            break;
        }
        let (na, nb) = (members[a].len() as f32, members[b].len() as f32);
        for k in 0..n {
            if alive[k] && k != a && k != b {
                let v = (na * sim[a][k] + nb * sim[b][k]) / (na + nb);
                sim[a][k] = v;
                sim[k][a] = v;
            }
        }
        let moved = std::mem::take(&mut members[b]);
        members[a].extend(moved);
        alive[b] = false;
    }
    let mut label = vec![0usize; n];
    for (c, m) in members.iter().enumerate().filter(|(i, _)| alive[*i]) {
        for &i in m {
            label[i] = c;
        }
    }
    label
}

/// The voices found among the windows: each a normalised centroid.
#[derive(Debug, Clone, PartialEq)]
pub struct Clusters {
    /// The voices' mean embeddings (normalised), at least one when any
    /// window was reliable.
    pub centroids: Vec<Vec<f32>>,
    /// Clusters dropped as too small (seconds they covered), for the log.
    pub small: Vec<f32>,
}

/// Clusters the reliable windows (at least [`RELIABLE_SECS`]): average
/// linkage at [`CLUSTER_SIMILARITY`], then merges of clusters whose mean
/// voices agree at [`MERGE_SIMILARITY`], then drops clusters covering less
/// than [`MIN_CLUSTER_SPAN_SECS`] (when at least one is larger).
pub fn cluster(wins: &[(f32, f32)], embs: &[Vec<f32>]) -> Clusters {
    let reliable: Vec<usize> = (0..wins.len())
        .filter(|&i| wins[i].1 - wins[i].0 >= RELIABLE_SECS.min(WINDOW_SECS))
        .collect();
    if reliable.is_empty() {
        return Clusters {
            centroids: Vec::new(),
            small: Vec::new(),
        };
    }
    let e: Vec<Vec<f32>> = reliable
        .iter()
        .map(|&i| normalise(embs[i].clone()))
        .collect();
    let lab = average_linkage(&e, CLUSTER_SIMILARITY);
    // Groups of window indexes (into `reliable`).
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut ids: Vec<usize> = Vec::new();
    for (k, l) in lab.iter().enumerate() {
        match ids.iter().position(|x| x == l) {
            Some(g) => groups[g].push(k),
            None => {
                ids.push(*l);
                groups.push(vec![k]);
            }
        }
    }
    // Merge while two mean voices agree.
    loop {
        if groups.len() < 2 {
            break;
        }
        let cents: Vec<Vec<f32>> = groups
            .iter()
            .map(|g| mean_of(g.iter().map(|&k| &e[k])))
            .collect();
        let mut best = (0, 0, f32::MIN);
        for i in 0..cents.len() {
            for j in i + 1..cents.len() {
                let s = dot(&cents[i], &cents[j]);
                if s > best.2 {
                    best = (i, j, s);
                }
            }
        }
        if best.2 < MERGE_SIMILARITY {
            break;
        }
        let moved = groups.remove(best.1);
        groups[best.0].extend(moved);
    }
    // Span on a 0.1 s grid of the windows each group holds.
    let span = |g: &Vec<usize>| -> f32 {
        let mut cells = std::collections::BTreeSet::new();
        for &k in g {
            let (a, b) = wins[reliable[k]];
            let (i0, i1) = ((a / GRID).floor() as i64, (b / GRID).ceil() as i64);
            for c in i0..i1 {
                cells.insert(c);
            }
        }
        cells.len() as f32 * GRID
    };
    let spans: Vec<f32> = groups.iter().map(span).collect();
    let any_big = spans.iter().any(|s| *s >= MIN_CLUSTER_SPAN_SECS);
    let mut centroids = Vec::new();
    let mut small = Vec::new();
    for (g, s) in groups.iter().zip(&spans) {
        if !any_big || *s >= MIN_CLUSTER_SPAN_SECS {
            centroids.push(mean_of(g.iter().map(|&k| &e[k])));
        } else {
            small.push(*s);
        }
    }
    Clusters { centroids, small }
}

/// Labels on the [`GRID`]: 0 nobody (or no window), else the voice (1-based,
/// numbered by first appearance); with the margin between the best and the
/// second voice.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameLabels {
    pub labels: Vec<u32>,
    pub margins: Vec<f32>,
}

/// Each frame takes the voice whose centroid the windows covering it are
/// closest to on average; under [`MIN_FRAME_SIMILARITY`] it is nobody's.
pub fn label_frames(
    total_secs: f32,
    wins: &[(f32, f32)],
    embs: &[Vec<f32>],
    centroids: &[Vec<f32>],
) -> FrameLabels {
    let n = (total_secs / GRID) as usize + 1;
    let c = centroids.len();
    let mut acc = vec![vec![0f32; c]; n];
    let mut cnt = vec![0u32; n];
    for (w, e) in wins.iter().zip(embs) {
        let e = normalise(e.clone());
        let s: Vec<f32> = centroids.iter().map(|m| dot(&e, m)).collect();
        let (i0, i1) = (
            (w.0 / GRID).round() as usize,
            ((w.1 / GRID).round() as usize).min(n),
        );
        for i in i0..i1 {
            for (a, v) in acc[i].iter_mut().zip(&s) {
                *a += v;
            }
            cnt[i] += 1;
        }
    }
    let mut raw = vec![0u32; n];
    let mut margins = vec![0f32; n];
    for i in 0..n {
        if cnt[i] == 0 || c == 0 {
            continue;
        }
        let avg: Vec<f32> = acc[i].iter().map(|a| a / cnt[i] as f32).collect();
        let mut order: Vec<usize> = (0..c).collect();
        order.sort_by(|a, b| avg[*b].total_cmp(&avg[*a]));
        let best = avg[order[0]];
        let second = if c > 1 { avg[order[1]] } else { 0.0 };
        margins[i] = best - second;
        if best >= MIN_FRAME_SIMILARITY {
            raw[i] = order[0] as u32 + 1;
        }
    }
    // Renumber by first appearance.
    let mut order: Vec<u32> = Vec::new();
    for &v in &raw {
        if v > 0 && !order.contains(&v) {
            order.push(v);
        }
    }
    let labels = raw
        .iter()
        .map(|&v| {
            if v == 0 {
                0
            } else {
                order
                    .iter()
                    .position(|x| *x == v)
                    .map_or(0, |p| p as u32 + 1)
            }
        })
        .collect();
    FrameLabels { labels, margins }
}

// ================================================================ turns

/// One voice's stretch inside one segment.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub voice: u32,
    pub start: f32,
    pub end: f32,
    /// Mean margin of its frames: how sure the label is.
    pub margin: f32,
    /// The run is a whole segment (no change of voice at its edges).
    pub clean_edges: bool,
}

impl Run {
    pub fn secs(&self) -> f32 {
        self.end - self.start
    }
}

/// Snaps each change of voice inside a segment to the nearest real pause
/// (`vad(frame)` under [`SNAP_VAD`]) within [`SNAP_FRAMES`]; without one the
/// change stays and is unsure. Then cuts the runs: one voice inside one
/// segment, trimmed at changes ([`SURE_TRIM_SECS`], [`UNSURE_TRIM_SECS`]
/// when unsure), at least [`MIN_RUN_SECS`]. Frames in `excluded` (overlapped
/// speech) belong to nobody.
pub fn runs(
    labels: &FrameLabels,
    segs: &[Segment],
    vad: impl Fn(usize) -> f32,
    excluded: &[bool],
) -> Vec<Run> {
    let mut fl = labels.labels.clone();
    for (i, x) in excluded.iter().enumerate() {
        if *x && i < fl.len() {
            fl[i] = 0;
        }
    }
    let n = fl.len();
    let mut unsure = std::collections::HashSet::new();
    let bounds = |s: &Segment| {
        (
            ((s.start / GRID).round() as usize).min(n),
            ((s.end / GRID).round() as usize).min(n),
        )
    };
    for s in segs {
        let (i0, i1) = bounds(s);
        let mut i = i0 + 1;
        while i < i1 {
            if fl[i] != fl[i - 1] && fl[i] > 0 && fl[i - 1] > 0 {
                let lo = (i0 + 1).max(i.saturating_sub(SNAP_FRAMES));
                let hi = (i1.saturating_sub(1)).min(i + SNAP_FRAMES);
                let cand = (lo..=hi)
                    .filter(|&k| vad(k) < SNAP_VAD)
                    .min_by_key(|&k| (k as i64 - i as i64).abs());
                match cand {
                    None => {
                        unsure.insert(i);
                    }
                    Some(k) if k < i => {
                        let v = fl[i];
                        for x in &mut fl[k..i] {
                            *x = v;
                        }
                    }
                    Some(k) if k > i => {
                        let v = fl[i - 1];
                        for x in &mut fl[i..k] {
                            *x = v;
                        }
                        i = k;
                    }
                    _ => {}
                }
            }
            i += 1;
        }
    }
    let mut out = Vec::new();
    for s in segs {
        let (i0, i1) = bounds(s);
        let mut i = i0;
        while i < i1 {
            let c = fl[i];
            let mut j = i;
            while j < i1 && fl[j] == c {
                j += 1;
            }
            if c > 0 {
                let (mut a, mut b) = (i as f32 * GRID, j as f32 * GRID);
                if i > i0 {
                    a += if unsure.contains(&i) {
                        UNSURE_TRIM_SECS
                    } else {
                        SURE_TRIM_SECS
                    };
                }
                if j < i1 {
                    b -= if unsure.contains(&j) {
                        UNSURE_TRIM_SECS
                    } else {
                        SURE_TRIM_SECS
                    };
                }
                if b - a >= MIN_RUN_SECS {
                    let m = &labels.margins[i..j.min(labels.margins.len())];
                    out.push(Run {
                        voice: c,
                        start: a,
                        end: b,
                        margin: if m.is_empty() {
                            0.0
                        } else {
                            m.iter().sum::<f32>() / m.len() as f32
                        },
                        clean_edges: i == i0 && j == i1,
                    });
                }
            }
            i = j;
        }
    }
    out
}

// ================================================================ voices

/// A run with what the pipeline measured on it.
#[derive(Debug, Clone, PartialEq)]
pub struct RunFacts {
    pub run: Run,
    pub text: String,
    pub words: usize,
    /// Level of the isolated voice, dBFS.
    pub level_db: f32,
    /// The removed music's level minus the voice's, dB.
    pub music_over_db: f32,
}

impl RunFacts {
    /// Its words count toward a voice (see [`MAX_MUSIC_OVER_DB`]).
    pub fn worded(&self) -> bool {
        self.words >= MIN_RUN_WORDS
            && self.music_over_db < MAX_MUSIC_OVER_DB
            && self.level_db > MIN_RUN_DB
    }

    /// How clean it is: sure label, words, level, little music under it.
    pub fn score(&self) -> f32 {
        self.run.margin + 0.2 * f32::from(u8::from(self.run.clean_edges)) + 0.02 * self.words as f32
            - 0.02 * (-22.0 - self.level_db).max(0.0)
            - 0.01 * (self.music_over_db + 10.0).max(0.0)
    }
}

/// Words as the trial counted them: tokens with a letter, apostrophes split.
pub fn count_words(text: &str) -> usize {
    text.replace(['\'', '’'], " ")
        .split_whitespace()
        .filter(|w| w.chars().any(char::is_alphabetic))
        .count()
}

/// Why a group of speech is not offered as a voice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Discarded {
    /// Speech without enough words: shouts, exclamations, singing.
    NoWords,
    /// Too little speech louder than the music.
    TooLittleSpeech,
}

/// One voice's group of runs, and whether it is a voice.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// The label of [`label_frames`] (by first appearance, all groups).
    pub label: u32,
    pub runs: Vec<RunFacts>,
    pub speech_secs: f32,
    pub words: usize,
    pub worded_secs: f32,
    /// `None` when it is a voice.
    pub discarded: Option<Discarded>,
}

/// The runs grouped by voice, in order of first appearance, each judged:
/// a voice needs [`MIN_VOICE_WORDS`] counted words in
/// [`MIN_VOICE_SPEECH_SECS`] of worded speech.
pub fn groups(facts: Vec<RunFacts>) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for f in facts {
        match out.iter_mut().find(|g| g.label == f.run.voice) {
            Some(g) => g.runs.push(f),
            None => out.push(Group {
                label: f.run.voice,
                runs: vec![f],
                speech_secs: 0.0,
                words: 0,
                worded_secs: 0.0,
                discarded: None,
            }),
        }
    }
    for g in &mut out {
        g.runs.sort_by(|a, b| a.run.start.total_cmp(&b.run.start));
        g.speech_secs = g.runs.iter().map(|r| r.run.secs()).sum();
        let worded: Vec<&RunFacts> = g.runs.iter().filter(|r| r.worded()).collect();
        g.words = worded.iter().map(|r| r.words).sum();
        g.worded_secs = worded.iter().map(|r| r.run.secs()).sum();
        g.discarded = if g.words < MIN_VOICE_WORDS {
            Some(Discarded::NoWords)
        } else if g.worded_secs < MIN_VOICE_SPEECH_SECS {
            Some(Discarded::TooLittleSpeech)
        } else {
            None
        };
    }
    out.sort_by(|a, b| {
        let s = |g: &Group| g.runs.first().map_or(f32::MAX, |r| r.run.start);
        s(a).total_cmp(&s(b))
    });
    out
}

/// Pieces to join, chronological.
pub type Pieces = Vec<(f32, f32)>;

fn ranked(g: &Group) -> Vec<&RunFacts> {
    let mut r: Vec<&RunFacts> = g.runs.iter().filter(|r| r.worded()).collect();
    r.sort_by(|a, b| b.score().total_cmp(&a.score()));
    r
}

/// The listening excerpt: the best single run of 5 to 8 s, else the best
/// runs until at least 5 s; chronological. Joined with
/// [`JOIN_GAP_SECS`] and cut at [`EXCERPT_MAX_SECS`] by the caller.
pub fn excerpt(g: &Group) -> Pieces {
    let r = ranked(g);
    let mut pick: Vec<&RunFacts> = r
        .iter()
        .copied()
        .filter(|x| (EXCERPT_MIN_SECS..=EXCERPT_MAX_SECS).contains(&x.run.secs()))
        .take(1)
        .collect();
    if pick.is_empty() {
        for x in &r {
            if pick.iter().map(|p| p.run.secs()).sum::<f32>() >= EXCERPT_MIN_SECS {
                break;
            }
            pick.push(x);
        }
    }
    let mut p: Pieces = pick.iter().map(|x| (x.run.start, x.run.end)).collect();
    p.sort_by(|a, b| a.0.total_cmp(&b.0));
    p
}

/// The cloning reference: the best runs until at least 10 s, never over
/// 20 s (a run that would pass it is skipped), chronological.
pub fn reference(g: &Group) -> Pieces {
    let mut pick: Vec<&RunFacts> = Vec::new();
    for x in ranked(g) {
        let len: f32 = pick.iter().map(|p| p.run.secs()).sum();
        if len >= REFERENCE_MIN_SECS {
            break;
        }
        if len + x.run.secs() <= REFERENCE_MAX_SECS {
            pick.push(x);
        }
    }
    let mut p: Pieces = pick.iter().map(|x| (x.run.start, x.run.end)).collect();
    p.sort_by(|a, b| a.0.total_cmp(&b.0));
    p
}

/// The length of pieces once joined with [`JOIN_GAP_SECS`].
pub fn joined_secs(p: &Pieces) -> f32 {
    let s: f32 = p.iter().map(|(a, b)| b - a).sum();
    s + JOIN_GAP_SECS * p.len().saturating_sub(1) as f32
}

/// Joins `[a, b)` pieces of `x` (`rate` samples per second, `channels`
/// interleaved) with [`JOIN_GAP_SECS`] of silence, at most `max_secs`.
pub fn join(x: &[f32], rate: u32, channels: usize, p: &Pieces, max_secs: Option<f32>) -> Vec<f32> {
    let ch = channels.max(1);
    let frames = x.len() / ch;
    let at = |t: f32| ((t.max(0.0) * rate as f32) as usize).min(frames) * ch;
    let gap = vec![0.0f32; (JOIN_GAP_SECS * rate as f32) as usize * ch];
    let mut out = Vec::new();
    for (k, (a, b)) in p.iter().enumerate() {
        if k > 0 {
            out.extend_from_slice(&gap);
        }
        out.extend_from_slice(&x[at(*a)..at(*b).max(at(*a))]);
    }
    if let Some(m) = max_secs {
        out.truncate((m * rate as f32) as usize * ch);
    }
    out
}

/// Scales `x` down so its peak is at most -1 dBFS; never up.
pub fn limit_peak(x: &mut [f32]) {
    const CEIL: f32 = 0.891; // -1 dBFS
    let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
    if peak > CEIL {
        let g = CEIL / peak;
        for v in x {
            *v *= g;
        }
    }
}

/// RMS level in dBFS (-120 for silence).
pub fn level_db(x: &[f32]) -> f32 {
    if x.is_empty() {
        return -120.0;
    }
    let p = x.iter().map(|v| f64::from(*v) * f64::from(*v)).sum::<f64>() / x.len() as f64;
    (10.0 * (p + 1e-12).log10()) as f32
}

/// Median fundamental frequency by autocorrelation (the trial's `f0`):
/// 40 ms frames every 10 ms at 16 kHz, voiced when correlated at 0.5,
/// 60 to 400 Hz. `None` with fewer than 20 voiced frames.
pub fn median_f0(x: &[f32]) -> Option<f32> {
    const SR: usize = 16_000;
    let (n, h) = (640usize, 160usize);
    let (lo, hi) = (SR / 400, SR / 60);
    let mut found = Vec::new();
    let mut i = 0;
    while i + n < x.len() {
        let fr = &x[i..i + n];
        let mean = fr.iter().sum::<f32>() / n as f32;
        let f: Vec<f32> = fr.iter().map(|v| v - mean).collect();
        let rms = (f.iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt();
        if rms >= 0.01 {
            let ac0: f32 = f.iter().map(|v| v * v).sum();
            let mut best = (0usize, f32::MIN);
            for lag in lo..hi.min(n) {
                let c: f32 = f[..n - lag].iter().zip(&f[lag..]).map(|(a, b)| a * b).sum();
                if c > best.1 {
                    best = (lag, c);
                }
            }
            if best.0 > 0 && best.1 / (ac0 + 1e-12) > 0.5 {
                found.push(SR as f32 / best.0 as f32);
            }
        }
        i += h;
    }
    if found.len() <= 20 {
        return None;
    }
    found.sort_by(f32::total_cmp);
    Some(found[found.len() / 2])
}

/// `low`, `medium` or `high` from a median f0.
pub fn pitch_hint(f0: Option<f32>) -> Option<&'static str> {
    f0.map(|f| {
        if f < LOW_PITCH_HZ {
            "low"
        } else if f > HIGH_PITCH_HZ {
            "high"
        } else {
            "medium"
        }
    })
}

#[cfg(test)]
mod tests;
