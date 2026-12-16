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

//! The pure decision of the "owner's voice only" gate: one utterance's
//! score against the owner's profile, its voiced length and whether the
//! owner was verified a moment ago, to [`Verdict`]. No state, no clock: the
//! caller (cs-agent `owner_gate`) keeps the recent-verification window.
//!
//! The rule is the speaker trial's (`~/Dev/speaker-trial/RESULTS.md`,
//! section 1), whose numbers come with the model ([`Policy`]): **the
//! threshold depends on the length, not on the user** (a per-user threshold
//! from a few phrases was worse there), and noise only costs the owner's
//! acceptance, not others' rejection. With CAM++:
//!
//! | voiced speech | the owner if |
//! |---|---|
//! | ≥ 2.5 s | score ≥ 0.43 |
//! | 1.5 to 2.5 s | score ≥ 0.40 |
//! | 0.8 to 1.5 s | score ≥ 0.37, or ≥ 0.25 when verified in the last 30 s |
//! | < 0.8 s | score ≥ 0.37 ([`Policy::short_threshold`], window or not), or ≥ 0.25 when verified in the last 30 s |
//!
//! The < 0.8 s bar without the window (2026-11-25: the owner's short
//! requests scoring 0.50 and 0.62 were dropped as unsure 80 s after the
//! last verification): the trial's section 7 gives, at 0.5 s, FA 0.6 %
//! (clean) / 0.3 % (far) / 0.4 % (babble 10 dB) at 0.35 and 0.1 / 0.0 /
//! 0.0 % at 0.43, so 0.37 keeps another voice's acceptance under the 1 %
//! of the longer bands; its cost is the owner's: FR about 29 to 51 %
//! (clean), 61 to 84 % (far, babble) at 0.5 s, against 100 % before.
//!
//! The user's strictness moves every threshold by one step. Unsure (only a
//! code-level command said with the assistant's name passes, a product
//! choice the trial leaves open) is a score just under its threshold, or a
//! short utterance with no recent verification that is not clearly
//! someone else's.

use serde::{Deserialize, Serialize};

/// What the gate concludes about one utterance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    /// The owner: as today.
    Owner,
    /// Someone else: dropped like junk, nothing sent, nothing kept.
    NotOwner,
    /// Cannot tell: accepted only for a code-level command said with the
    /// assistant's name (`owner_gate::OwnerGate::admit`).
    Unsure,
}

/// How strict the user wants the filter (`owner.strictness`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Strictness {
    /// Lets more through: fewer of the owner's sentences lost in noise.
    Lenient,
    #[default]
    Balanced,
    /// Lets less through: a similar voice is more often refused.
    Strict,
}

impl Strictness {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lenient => "lenient",
            Self::Balanced => "balanced",
            Self::Strict => "strict",
        }
    }

    /// Steps of [`Policy::strictness_step`] added to every threshold.
    pub fn steps(self) -> f32 {
        match self {
            Self::Lenient => -1.0,
            Self::Balanced => 0.0,
            Self::Strict => 1.0,
        }
    }
}

/// The decision's numbers, per model (each spreads its scores its own way).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Policy {
    /// `(minimum voiced seconds, threshold)`, longest first: an utterance
    /// takes the first band it reaches.
    pub bands: &'static [(f32, f32)],
    /// An utterance shorter than this (every band's, or under its band's
    /// threshold) is the owner at [`Policy::recent_threshold`] when the
    /// owner was verified within the recent window.
    pub recent_below_secs: f32,
    pub recent_threshold: f32,
    /// An utterance too short for every band is the owner at this score
    /// even without a recent verification (a clearly high score).
    pub short_threshold: f32,
    /// The recent-verification window, in seconds.
    pub recent_window_secs: f32,
    /// Under a band's threshold by less than this, with no recent
    /// verification: unsure rather than refused.
    pub unsure_band: f32,
    /// What one step of [`Strictness`] moves every threshold by.
    pub strictness_step: f32,
    /// The assistant's own voice (a 10 s sample) scoring this much against
    /// the owner's profile is a clone of the owner: the gate cannot tell
    /// its echo from the user and turns itself off.
    pub clone_threshold: f32,
    /// An enrolment phrase scoring under this against the mean of the
    /// others is flagged (a quality check only, never a threshold).
    pub weak_phrase: f32,
}

impl Policy {
    fn offset(&self, s: Strictness) -> f32 {
        s.steps() * self.strictness_step
    }

    /// The threshold of an utterance of `speech_secs` (the shortest band's
    /// below it), with the user's strictness.
    pub fn threshold(&self, speech_secs: f32, s: Strictness) -> f32 {
        let base = self
            .bands
            .iter()
            .find(|(min, _)| speech_secs >= *min)
            .or(self.bands.last())
            .map_or(1.0, |b| b.1);
        base + self.offset(s)
    }

    /// The utterance is long enough for a band (otherwise it relies on a
    /// recent verification).
    pub fn in_bands(&self, speech_secs: f32) -> bool {
        self.bands.iter().any(|(min, _)| speech_secs >= *min)
    }

    pub fn recent_window(&self) -> std::time::Duration {
        std::time::Duration::from_secs_f32(self.recent_window_secs.max(0.0))
    }
}

/// One utterance's evidence.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Evidence {
    /// The score against the owner's profile; `None` when there was too
    /// little audio to embed, or embedding failed.
    pub score: Option<f32>,
    /// Voiced seconds (the detector's count).
    pub speech_secs: f32,
    /// The owner was verified within [`Policy::recent_window_secs`].
    pub recent: bool,
}

/// The verdict for `e`, with the user's strictness.
pub fn decide(e: &Evidence, s: Strictness, p: &Policy) -> Verdict {
    let Some(score) = e.score.filter(|x| x.is_finite()) else {
        return if e.recent {
            Verdict::Owner
        } else {
            Verdict::Unsure
        };
    };
    let recent_bar = p.recent_threshold + p.offset(s);
    if p.in_bands(e.speech_secs) {
        let th = p.threshold(e.speech_secs, s);
        let short = e.speech_secs < p.recent_below_secs;
        if score >= th || (e.recent && short && score >= recent_bar) {
            Verdict::Owner
        } else if !e.recent && score >= th - p.unsure_band {
            Verdict::Unsure
        } else {
            Verdict::NotOwner
        }
    } else if score >= p.short_threshold + p.offset(s) || (e.recent && score >= recent_bar) {
        Verdict::Owner
    } else if !e.recent && score >= recent_bar {
        // Too short to tell, and no recent verification: only a named
        // code-level command may pass.
        Verdict::Unsure
    } else {
        Verdict::NotOwner
    }
}

/// The assistant's own voice, scored against the owner's profile: a clone
/// of the owner at [`Policy::clone_threshold`] or more.
pub fn is_owner_clone(score: f32, p: &Policy) -> bool {
    score.is_finite() && score >= p.clone_threshold
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speaker::models::campplus::POLICY as P;

    fn v(score: Option<f32>, speech_secs: f32, recent: bool) -> Verdict {
        decide(
            &Evidence {
                score,
                speech_secs,
                recent,
            },
            Strictness::Balanced,
            &P,
        )
    }

    /// The trial's table: durations × scores × recent verification.
    #[test]
    fn decision_table_of_the_trial() {
        use Verdict::*;
        let rows: &[(Option<f32>, f32, bool, Verdict)] = &[
            // No score: the window decides.
            (None, 3.0, false, Unsure),
            (None, 0.3, true, Owner),
            (Some(f32::NAN), 3.0, false, Unsure),
            // ≥ 2.5 s: 0.43.
            (Some(0.43), 2.5, false, Owner),
            (Some(0.60), 5.0, false, Owner),
            (Some(0.41), 3.0, false, Unsure),
            (Some(0.39), 3.0, false, NotOwner),
            // A recent verification does not lower a long utterance's bar.
            (Some(0.30), 3.0, true, NotOwner),
            (Some(0.42), 3.0, true, NotOwner),
            // 1.5 to 2.5 s: 0.40.
            (Some(0.40), 1.5, false, Owner),
            (Some(0.40), 2.4, false, Owner),
            (Some(0.36), 2.0, false, NotOwner),
            (Some(0.30), 2.0, true, NotOwner),
            // 0.8 to 1.5 s: 0.37, or 0.25 when recent.
            (Some(0.37), 0.8, false, Owner),
            (Some(0.36), 1.0, false, Unsure),
            (Some(0.30), 1.0, false, NotOwner),
            (Some(0.30), 1.0, true, Owner),
            (Some(0.24), 1.4, true, NotOwner),
            // < 0.8 s: 0.37 window or not (a clearly high score), 0.25
            // when recent, unsure between the two without the window.
            (Some(0.25), 0.6, true, Owner),
            (Some(0.60), 0.6, false, Owner),
            (Some(0.62), 0.7, false, Owner),
            (Some(0.50), 0.4, false, Owner),
            (Some(0.37), 0.4, false, Owner),
            (Some(0.28), 0.4, false, Unsure),
            (Some(0.30), 0.4, false, Unsure),
            (Some(0.24), 0.6, true, NotOwner),
            (Some(0.10), 0.6, false, NotOwner),
        ];
        for (score, secs, recent, want) in rows {
            assert_eq!(
                v(*score, *secs, *recent),
                *want,
                "{score:?} {secs} {recent}"
            );
        }
        assert_eq!(P.recent_window().as_secs(), 30);
    }

    #[test]
    fn strictness_is_an_offset_on_every_threshold() {
        assert!((P.threshold(3.0, Strictness::Balanced) - 0.43).abs() < 1e-6);
        assert!((P.threshold(3.0, Strictness::Strict) - 0.46).abs() < 1e-6);
        assert!((P.threshold(2.0, Strictness::Lenient) - 0.37).abs() < 1e-6);
        assert!((P.threshold(0.2, Strictness::Balanced) - 0.37).abs() < 1e-6);
        let e = Evidence {
            score: Some(0.44),
            speech_secs: 3.0,
            recent: false,
        };
        assert_eq!(decide(&e, Strictness::Balanced, &P), Verdict::Owner);
        assert_eq!(decide(&e, Strictness::Strict, &P), Verdict::Unsure);
        assert_eq!(
            serde_json::to_value([
                Strictness::Lenient,
                Strictness::Balanced,
                Strictness::Strict
            ])
            .unwrap(),
            serde_json::json!(["lenient", "balanced", "strict"])
        );
        assert_eq!(Strictness::default(), Strictness::Balanced);
    }

    #[test]
    fn a_clone_of_the_owner_is_detected_at_the_trials_margin() {
        assert!(is_owner_clone(0.55, &P));
        assert!(is_owner_clone(0.40, &P));
        assert!(!is_owner_clone(0.38, &P));
        assert!(!is_owner_clone(f32::NAN, &P));
    }
}
