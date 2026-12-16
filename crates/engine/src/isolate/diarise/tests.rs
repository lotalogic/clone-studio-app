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

use super::*;

/// A deterministic unit vector near `base` (speaker `k` of `dim`), with
/// noise `noise` and seed `s`.
fn voice(k: usize, s: u64, noise: f32) -> Vec<f32> {
    let dim = 64;
    let mut state = s
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407 + k as u64);
    let mut rnd = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
    };
    let mut v: Vec<f32> = (0..dim)
        .map(|i| if i % 8 == k % 8 { 1.0 } else { 0.0 })
        .collect();
    for x in &mut v {
        *x += noise * rnd();
    }
    normalise(v)
}

/// Windows of 1.5 s, one per 0.5 s, each assigned to a speaker.
fn wins_for(plan: &[(usize, f32, f32)], noise: f32) -> (Vec<(f32, f32)>, Vec<Vec<f32>>) {
    let mut w = Vec::new();
    let mut e = Vec::new();
    let mut seed = 1;
    for &(k, a, b) in plan {
        let mut t = a;
        while t + WINDOW_SECS <= b + 1e-3 {
            w.push((t, t + WINDOW_SECS));
            e.push(voice(k, seed, noise));
            seed += 1;
            t += HOP_SECS;
        }
    }
    (w, e)
}

#[test]
fn vad_segments_follow_the_detectors_hysteresis_and_padding() {
    let f = 0.032;
    // 1 s silence, 1 s speech, 0.2 s dip (kept), 1 s speech, 1 s silence,
    // a 0.1 s blip (dropped), silence.
    let mut p = Vec::new();
    let push = |p: &mut Vec<f32>, secs: f32, v: f32| {
        for _ in 0..(secs / f) as usize {
            p.push(v)
        }
    };
    push(&mut p, 1.0, 0.05);
    push(&mut p, 1.0, 0.9);
    push(&mut p, 0.2, 0.2);
    push(&mut p, 1.0, 0.8);
    push(&mut p, 1.0, 0.05);
    push(&mut p, 0.1, 0.9);
    push(&mut p, 1.0, 0.05);
    let total = p.len() as f32 * f;
    let s = segments(&p, f, total);
    assert_eq!(s.len(), 1, "{s:?}");
    assert!((s[0].start - 0.9).abs() < 0.05, "{s:?}");
    assert!((s[0].end - 3.3).abs() < 0.1, "{s:?}");
}

#[test]
fn windows_slide_inside_segments() {
    let w = windows(&[
        Segment {
            start: 0.0,
            end: 0.5,
        },
        Segment {
            start: 1.0,
            end: 2.2,
        },
        Segment {
            start: 3.0,
            end: 5.0,
        },
    ]);
    assert_eq!(
        w,
        vec![(1.0, 2.2), (3.0, 4.5), (3.5, 5.0)],
        "short segment skipped, one window for a short one, sliding plus the tail"
    );
}

#[test]
fn two_speakers_are_two_voices() {
    let (w, e) = wins_for(&[(0, 0.0, 10.0), (1, 10.0, 20.0), (0, 20.0, 26.0)], 0.3);
    let c = cluster(&w, &e);
    assert_eq!(c.centroids.len(), 2);
    let fl = label_frames(26.0, &w, &e, &c.centroids);
    assert_eq!(fl.labels[30], 1, "the first voice heard is 1");
    assert_eq!(fl.labels[150], 2);
    assert_eq!(fl.labels[230], 1);
}

#[test]
fn three_speakers_are_three_voices() {
    let (w, e) = wins_for(
        &[
            (0, 0.0, 8.0),
            (1, 8.0, 16.0),
            (2, 16.0, 24.0),
            (1, 24.0, 30.0),
        ],
        0.3,
    );
    let c = cluster(&w, &e);
    assert_eq!(c.centroids.len(), 3);
    let fl = label_frames(30.0, &w, &e, &c.centroids);
    assert_eq!(
        (
            fl.labels[40],
            fl.labels[120],
            fl.labels[200],
            fl.labels[270]
        ),
        (1, 2, 3, 2)
    );
}

#[test]
fn a_short_speaker_and_an_outlier_are_not_voices() {
    // Speaker 2 speaks 2 s only (under the 3 s span); one window is a
    // shout unlike anyone.
    let (mut w, mut e) = wins_for(&[(0, 0.0, 10.0), (2, 10.0, 12.0), (1, 12.0, 22.0)], 0.3);
    w.push((22.0, 23.5));
    e.push(voice(5, 999, 0.1));
    let c = cluster(&w, &e);
    assert_eq!(c.centroids.len(), 2, "small: {:?}", c.small);
    assert!(c.small.iter().all(|s| *s < MIN_CLUSTER_SPAN_SECS));
    let fl = label_frames(24.0, &w, &e, &c.centroids);
    // The outlier's frames are nobody's.
    assert_eq!(fl.labels[228], 0);
}

#[test]
fn clusters_whose_voices_agree_are_merged() {
    // Two noisy halves of one speaker: average linkage may split them, the
    // centroid rule joins them. Two different speakers stay apart.
    let a: Vec<Vec<f32>> = (0..12).map(|s| voice(0, s, 0.9)).collect();
    let lab = average_linkage(&a, 0.6);
    let n = lab.iter().collect::<std::collections::HashSet<_>>().len();
    assert!(n > 1, "the strict cut splits one noisy voice");
    let w: Vec<(f32, f32)> = (0..12).map(|i| (i as f32, i as f32 + 1.5)).collect();
    let c = cluster(&w, &a);
    assert_eq!(c.centroids.len(), 1);
    let m = mean_of(c.centroids.iter());
    assert!(dot(&m, &voice(0, 1, 0.0)) > 0.8);
}

#[test]
fn average_linkage_stops_at_the_similarity() {
    let e = vec![
        normalise(vec![1.0, 0.0, 0.0]),
        normalise(vec![0.9, 0.1, 0.0]),
        normalise(vec![0.0, 1.0, 0.0]),
        normalise(vec![0.0, 0.0, 1.0]),
    ];
    let l = average_linkage(&e, 0.5);
    assert_eq!(l[0], l[1]);
    assert_ne!(l[0], l[2]);
    assert_ne!(l[2], l[3]);
    let l = average_linkage(&e, -1.0);
    assert!(l.iter().all(|x| *x == l[0]), "everything merges at -1");
}

fn labels(v: &[u32]) -> FrameLabels {
    FrameLabels {
        labels: v.to_vec(),
        margins: vec![0.3; v.len()],
    }
}

#[test]
fn a_turn_snaps_to_a_real_pause() {
    // One segment over 3 s; the labels change at frame 15 but the pause is
    // at frame 12.
    let mut v = vec![1u32; 15];
    v.extend(vec![2u32; 15]);
    let seg = [Segment {
        start: 0.0,
        end: 3.0,
    }];
    let r = runs(&labels(&v), &seg, |k| if k == 12 { 0.1 } else { 0.9 }, &[]);
    assert_eq!(r.len(), 2);
    assert!((r[0].end - (1.2 - SURE_TRIM_SECS)).abs() < 1e-4, "{r:?}");
    assert!((r[1].start - (1.2 + SURE_TRIM_SECS)).abs() < 1e-4, "{r:?}");
    assert!(!r[0].clean_edges && !r[1].clean_edges);
}

#[test]
fn a_turn_without_a_pause_is_trimmed_more() {
    let mut v = vec![1u32; 15];
    v.extend(vec![2u32; 15]);
    let seg = [Segment {
        start: 0.0,
        end: 3.0,
    }];
    let r = runs(&labels(&v), &seg, |_| 0.9, &[]);
    assert!((r[0].end - (1.5 - UNSURE_TRIM_SECS)).abs() < 1e-4, "{r:?}");
    assert!(
        (r[1].start - (1.5 + UNSURE_TRIM_SECS)).abs() < 1e-4,
        "{r:?}"
    );
}

#[test]
fn whole_segments_are_clean_runs_and_overlap_is_excluded() {
    let v = vec![1u32; 40];
    let seg = [
        Segment {
            start: 0.0,
            end: 1.0,
        },
        Segment {
            start: 1.5,
            end: 1.8,
        },
        Segment {
            start: 2.0,
            end: 4.0,
        },
    ];
    let r = runs(&labels(&v), &seg, |_| 0.9, &[]);
    assert_eq!(r.len(), 2, "the 0.3 s segment is too short: {r:?}");
    assert!(r.iter().all(|x| x.clean_edges));
    // Overlapped speech (frames 25..35) belongs to nobody.
    let mut ex = vec![false; 40];
    for x in &mut ex[25..35] {
        *x = true;
    }
    let r = runs(&labels(&v), &seg, |_| 0.9, &ex);
    let total: f32 = r.iter().map(Run::secs).sum();
    assert!(total < 2.0, "{r:?}");
}

fn fact(voice: u32, a: f32, b: f32, words: usize, margin: f32) -> RunFacts {
    RunFacts {
        run: Run {
            voice,
            start: a,
            end: b,
            margin,
            clean_edges: true,
        },
        text: "x ".repeat(words),
        words,
        level_db: -16.0,
        music_over_db: -6.0,
    }
}

#[test]
fn voices_need_words_and_speech_shouts_are_set_aside() {
    let mut f = vec![
        fact(1, 1.0, 4.0, 6, 0.4),
        fact(2, 5.0, 7.0, 1, 0.6),
        fact(1, 8.0, 11.0, 7, 0.4),
        fact(3, 12.0, 15.0, 5, 0.4),
    ];
    // Group 2: shouts (one word each).
    f.push(fact(2, 16.0, 18.0, 0, 0.6));
    let g = groups(f);
    assert_eq!(g.iter().map(|g| g.label).collect::<Vec<_>>(), vec![1, 2, 3]);
    assert_eq!(g[0].discarded, None);
    assert_eq!(g[0].words, 13);
    assert_eq!(g[1].discarded, Some(Discarded::NoWords));
    // 5 words: not enough.
    assert_eq!(g[2].discarded, Some(Discarded::NoWords));
    // Words over loud music do not count.
    let mut loud = fact(4, 20.0, 30.0, 20, 0.5);
    loud.music_over_db = 6.0;
    let g = groups(vec![loud]);
    assert_eq!(g[0].discarded, Some(Discarded::NoWords));
    // Enough words in too little speech.
    let g = groups(vec![fact(5, 0.0, 3.0, 10, 0.5)]);
    assert_eq!(g[0].discarded, Some(Discarded::TooLittleSpeech));
}

#[test]
fn excerpt_and_reference_pick_the_cleanest_runs_in_order() {
    let g = &groups(vec![
        fact(1, 0.0, 3.0, 6, 0.3),
        fact(1, 4.0, 10.5, 12, 0.5),
        fact(1, 12.0, 15.0, 6, 0.6),
        fact(1, 16.0, 19.0, 6, 0.2),
        fact(1, 20.0, 33.0, 30, 0.1),
    ])[0];
    // One run of 5 to 8 s exists: alone.
    assert_eq!(excerpt(g), vec![(4.0, 10.5)]);
    let r = reference(g);
    // Never over 20 s, at least 10 s, chronological, no overlap.
    let total: f32 = r.iter().map(|(a, b)| b - a).sum();
    assert!(
        (REFERENCE_MIN_SECS..=REFERENCE_MAX_SECS).contains(&total),
        "{r:?}"
    );
    assert!(r.windows(2).all(|w| w[0].1 <= w[1].0), "{r:?}");
    assert!(!r.contains(&(20.0, 33.0)) || total <= 20.0);
    // No run of 5 to 8 s: the best ones joined until 5 s.
    let g = &groups(vec![
        fact(1, 0.0, 3.0, 6, 0.3),
        fact(1, 4.0, 7.0, 6, 0.6),
        fact(1, 8.0, 10.5, 6, 0.5),
    ])[0];
    let e = excerpt(g);
    assert_eq!(e, vec![(4.0, 7.0), (8.0, 10.5)]);
    assert!((joined_secs(&e) - (5.5 + JOIN_GAP_SECS)).abs() < 1e-4);
}

#[test]
fn join_concatenates_with_gaps_and_caps() {
    let rate = 10;
    let x: Vec<f32> = (0..100).map(|i| i as f32).collect();
    let y = join(&x, rate, 1, &vec![(1.0, 2.0), (5.0, 6.0)], None);
    // 10 samples, a 0.25 s gap (2 samples), 10 samples.
    assert_eq!(y.len(), 22);
    assert_eq!(y[0], 10.0);
    assert_eq!(&y[10..12], &[0.0, 0.0]);
    assert_eq!(y[12], 50.0);
    let y = join(&x, rate, 1, &vec![(1.0, 2.0), (5.0, 6.0)], Some(1.5));
    assert_eq!(y.len(), 15);
    // Stereo keeps frames whole.
    let s: Vec<f32> = (0..200).map(|i| i as f32).collect();
    let y = join(&s, rate, 2, &vec![(1.0, 1.5)], None);
    assert_eq!(y.len(), 10);
    assert_eq!(y[0], 20.0);
    let mut z = vec![0.5f32, -1.5, 0.2];
    limit_peak(&mut z);
    assert!((z[1] + 0.891).abs() < 1e-3);
}

#[test]
fn words_pitch_and_levels() {
    assert_eq!(
        count_words("Monsieur, je détecte l’altitude 85 000 pieds."),
        6
    );
    assert_eq!(count_words("Oh. Ah !"), 2);
    let tone: Vec<f32> = (0..16_000)
        .map(|i| 0.3 * (std::f32::consts::TAU * 125.0 * i as f32 / 16_000.0).sin())
        .collect();
    let f = median_f0(&tone).unwrap();
    assert!((f - 125.0).abs() < 3.0, "{f}");
    assert_eq!(pitch_hint(Some(f)), Some("low"));
    assert_eq!(pitch_hint(Some(220.0)), Some("high"));
    assert!(median_f0(&vec![0.0; 16_000]).is_none());
    assert!((level_db(&vec![0.1; 100]) + 20.0).abs() < 0.1);
}
