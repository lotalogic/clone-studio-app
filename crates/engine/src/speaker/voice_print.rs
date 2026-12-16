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

//! The assistant's own voice as a print: a sample of about 10 s generated
//! with the voice the assistant speaks with, embedded by the speaker model,
//! kept with the voice (`voices/<id>/print.json`, 0600). The listener then
//! tells the assistant's echo through the loudspeakers apart from the user
//! and other people (cs-agent `owner_gate::is_own_voice`), and the owner
//! gate knows when the assistant speaks with a clone of the owner.
//!
//! **Made once** per voice and made again only when it is stale: another
//! speaker model or revision, the voice re-cloned (its profile files are
//! newer: [`voice_stamp`]), or [`PRINT_VERSION`] changed. The voice's
//! tuning is left out of the stamp on purpose: today's only parameter, the
//! speed, changes the rate, not the timbre a speaker model hears.

use super::{ProfileModel, SpeakerModelSpec, cosine, normalised};
use crate::error::{EngineError, Result};
use crate::zonos::audio::Mono;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const PRINT_FILE: &str = "print.json";
pub const PRINT_VERSION: u32 = 1;
/// Windows embedded over the sample (the trial's verification length),
/// averaged.
pub const WINDOW_SECS: f32 = 3.0;
pub const HOP_SECS: f32 = 1.5;

/// Two or three neutral sentences per language, about 10 s spoken.
pub fn sample_text(language: &str) -> &'static str {
    match language.split(['-', '_']).next().unwrap_or("") {
        "fr" => {
            "Bonjour, je suis votre assistant. Je vous écoute : dites-moi ce que vous voulez faire aujourd’hui, et je m’en occupe tout de suite."
        }
        "de" => {
            "Hallo, ich bin Ihr Assistent. Ich höre Ihnen zu: Sagen Sie mir, was Sie heute tun möchten, und ich kümmere mich sofort darum."
        }
        "es" => {
            "Hola, soy su asistente. Le escucho: dígame qué quiere hacer hoy y me encargo enseguida."
        }
        "it" => {
            "Ciao, sono il tuo assistente. Ti ascolto: dimmi che cosa vuoi fare oggi e me ne occupo subito."
        }
        "pt" => {
            "Olá, sou o seu assistente. Estou a ouvir: diga-me o que quer fazer hoje e trato disso já."
        }
        "nl" => {
            "Hallo, ik ben je assistent. Ik luister: vertel me wat je vandaag wilt doen, en ik regel het meteen."
        }
        _ => {
            "Hello, I am your assistant. I am listening: tell me what you would like to do today, and I will take care of it right away."
        }
    }
}

/// The print of one voice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoicePrint {
    pub version: u32,
    pub voice_id: String,
    /// [`voice_stamp`] when it was made.
    pub voice_stamp: String,
    pub model: ProfileModel,
    /// The voice's TTS model (`ModelId`), for the record.
    pub tts_model: String,
    /// Normalised mean of the sample's windows.
    pub embedding: Vec<f32>,
    pub sample_secs: f32,
    pub created_ms: u64,
}

impl VoicePrint {
    /// Usable with `spec` for the voice as it is now.
    pub fn fresh(&self, spec: &SpeakerModelSpec, voice_id: &str, stamp: &str) -> bool {
        self.version == PRINT_VERSION
            && self.voice_id == voice_id
            && self.voice_stamp == stamp
            && self.model == ProfileModel::of(spec)
            && self.embedding.len() == spec.dim
    }

    pub fn score(&self, embedding: &[f32]) -> f32 {
        cosine(&self.embedding, embedding)
    }
}

/// What identifies the voice's sound: its creation time and the newest
/// modification of its profile files (everything in its folder but
/// `voice.json`, which the tuning rewrites, and the print). Blocking.
pub fn voice_stamp(voice_dir: &Path, created_unix: u64) -> String {
    let newest = std::fs::read_dir(voice_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let n = e.file_name();
            n != "voice.json" && n != PRINT_FILE && !n.to_string_lossy().ends_with(".tmp")
        })
        .filter_map(|e| e.metadata().ok()?.modified().ok())
        .filter_map(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .max()
        .unwrap_or(0);
    format!("{created_unix}-{newest}")
}

pub fn path(voice_dir: &Path) -> PathBuf {
    voice_dir.join(PRINT_FILE)
}

/// The stored print, if readable. Blocking.
pub fn load(voice_dir: &Path) -> Option<VoicePrint> {
    serde_json::from_slice(&std::fs::read(path(voice_dir)).ok()?).ok()
}

/// Writes it, owner-only. Blocking.
pub fn save(voice_dir: &Path, p: &VoicePrint) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(p).map_err(|e| EngineError::Internal(e.to_string()))?;
    super::write_private(&path(voice_dir), &bytes)
}

/// The windows of a sample of `n` samples at 16 kHz: [`WINDOW_SECS`] every
/// [`HOP_SECS`], the tail included; the whole when shorter.
pub fn windows(n: usize) -> Vec<(usize, usize)> {
    let sr = super::SAMPLE_RATE as f32;
    let (w, h) = ((WINDOW_SECS * sr) as usize, (HOP_SECS * sr) as usize);
    if n <= w {
        return vec![(0, n)];
    }
    let mut out = Vec::new();
    let mut a = 0;
    while a + w <= n {
        out.push((a, a + w));
        a += h;
    }
    if out.last().is_some_and(|l| l.1 < n) {
        out.push((n - w, n));
    }
    out
}

/// From this much of the assistant's own speech, a provisional print is
/// made at once (the first sentence said with a new voice, its
/// confirmation, usually is): one 3 s window or less, weaker than the
/// 10 s sample's mean, but there while the next sentences play.
pub const SPEECH_PROVISIONAL_SECS: f32 = 2.5;
/// From this much, the print is complete and kept (nothing extra is
/// synthesised for it).
pub const SPEECH_FULL_SECS: f32 = 8.0;

/// What [`SpeechSampler::offer`] gives back.
#[derive(Debug, Clone, PartialEq)]
pub enum Sampled {
    /// Not enough of the voice yet.
    Gathering,
    /// Enough for a provisional print (made once per voice).
    Provisional(Mono),
    /// Enough for the whole print.
    Full(Mono),
}

/// The assistant's own sentences, gathered as they are generated, for
/// the print of a voice that has none: its confirmation sentence after a
/// change of voice is the first sample, so the print is ready while the
/// answer plays, with nothing synthesised for it.
#[derive(Debug, Clone, Default)]
pub struct SpeechSampler {
    voice: Option<String>,
    samples: Vec<f32>,
    rate: u32,
    provisional_given: bool,
}

impl SpeechSampler {
    /// One generated sentence of `voice` (any rate). Another voice, or
    /// another rate, starts again.
    pub fn offer(&mut self, voice: &str, samples: &[f32], rate: u32) -> Sampled {
        if self.voice.as_deref() != Some(voice) || self.rate != rate {
            *self = Self {
                voice: Some(voice.to_string()),
                rate,
                ..Self::default()
            };
        }
        self.samples.extend_from_slice(samples);
        let secs = self.samples.len() as f32 / rate.max(1) as f32;
        let mono = |s: &Self| Mono {
            samples: s.samples.clone(),
            rate,
        };
        if secs >= SPEECH_FULL_SECS {
            let m = mono(self);
            *self = Self::default();
            Sampled::Full(m)
        } else if secs >= SPEECH_PROVISIONAL_SECS && !self.provisional_given {
            self.provisional_given = true;
            Sampled::Provisional(mono(self))
        } else {
            Sampled::Gathering
        }
    }

    /// Forgets what was gathered (the print is made another way).
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// The normalised mean of embeddings.
pub fn mean(embs: &[Vec<f32>]) -> Vec<f32> {
    let Some(first) = embs.first() else {
        return Vec::new();
    };
    let mut m = vec![0.0; first.len()];
    for e in embs {
        for (a, x) in m.iter_mut().zip(e) {
            *a += x;
        }
    }
    normalised(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speaker::test_double;

    /// The confirmation sentence of a new voice (3.8 s, as on 2026-11-26)
    /// gives a provisional print at once; the full one comes with 8 s of
    /// speech; another voice starts again.
    #[test]
    fn the_assistants_own_sentences_make_its_print() {
        let mut s = SpeechSampler::default();
        let sentence = |secs: f32| vec![0.1f32; (secs * 24_000.0) as usize];
        assert_eq!(s.offer("v1", &sentence(1.0), 24_000), Sampled::Gathering);
        match s.offer("v1", &sentence(2.8), 24_000) {
            Sampled::Provisional(m) => {
                assert_eq!(m.rate, 24_000);
                assert_eq!(m.samples.len(), (3.8 * 24_000.0) as usize);
            }
            other => panic!("{other:?}"),
        }
        // Given once; more sentences gather toward the full print.
        assert_eq!(s.offer("v1", &sentence(2.0), 24_000), Sampled::Gathering);
        assert!(matches!(
            s.offer("v1", &sentence(2.5), 24_000),
            Sampled::Full(_)
        ));
        // Another voice starts from nothing.
        assert_eq!(s.offer("v2", &sentence(2.0), 24_000), Sampled::Gathering);
        assert!(matches!(
            s.offer("v2", &sentence(1.0), 24_000),
            Sampled::Provisional(_)
        ));
        assert_eq!(s.offer("v1", &sentence(1.0), 24_000), Sampled::Gathering);
    }

    #[test]
    fn windows_cover_the_sample() {
        let sr = 16_000;
        assert_eq!(windows(sr), vec![(0, sr)]);
        let w = windows(10 * sr);
        assert_eq!(w.first(), Some(&(0, 3 * sr)));
        assert_eq!(w.last().unwrap().1, 10 * sr);
        assert!(w.windows(2).all(|p| p[1].0 - p[0].0 <= 3 * sr / 2));
    }

    #[test]
    fn a_print_is_fresh_only_for_its_voice_model_and_stamp() {
        let spec = &test_double::SPEC;
        let p = VoicePrint {
            version: PRINT_VERSION,
            voice_id: "v1".into(),
            voice_stamp: "1-2".into(),
            model: ProfileModel::of(spec),
            tts_model: "zonos3-mini".into(),
            embedding: vec![0.1; spec.dim],
            sample_secs: 9.0,
            created_ms: 1,
        };
        assert!(p.fresh(spec, "v1", "1-2"));
        assert!(!p.fresh(spec, "v2", "1-2"), "another voice");
        assert!(!p.fresh(spec, "v1", "1-3"), "re-cloned");
        assert!(
            !p.fresh(&test_double::SPEC_V2, "v1", "1-2"),
            "another model revision"
        );
    }

    #[test]
    fn the_stamp_follows_the_profile_not_the_tuning() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("voice.json"), "{}").unwrap();
        std::fs::write(d.path().join("voice.npy"), "a").unwrap();
        let s1 = voice_stamp(d.path(), 7);
        std::thread::sleep(std::time::Duration::from_millis(20));
        // The tuning rewrites voice.json: same stamp.
        std::fs::write(d.path().join("voice.json"), "{\"tuning\":1}").unwrap();
        assert_eq!(voice_stamp(d.path(), 7), s1);
        // A re-clone writes the profile: new stamp.
        std::fs::write(d.path().join("voice.npy"), "b").unwrap();
        assert_ne!(voice_stamp(d.path(), 7), s1);
        // Saved private, read back.
        let p = VoicePrint {
            version: PRINT_VERSION,
            voice_id: "v".into(),
            voice_stamp: s1,
            model: ProfileModel::of(&test_double::SPEC),
            tts_model: "x".into(),
            embedding: vec![1.0, 0.0],
            sample_secs: 1.0,
            created_ms: 2,
        };
        save(d.path(), &p).unwrap();
        assert_eq!(load(d.path()), Some(p));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(path(d.path()))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(m & 0o777, 0o600);
        }
    }
}
