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

//! Ready-made voices: OmniVoice's voice design. OmniVoice ships no preset
//! voices; given no reference it speaks in a voice described by attributes
//! (`instruct`: one value per category, gender, age, pitch, checked by
//! `omnivoice.models.omnivoice._resolve_instruct` in the installed 0.2.1),
//! or in a random one given none. Upstream trained voice design on Chinese
//! and English and says it "may be unstable" in other languages, so the
//! gallery is what was measured to work (see AGENTS.md, "Ready-made voices").
//!
//! A card is a [`VoiceSpec`] and a fixed seed: the sidecar seeds its random
//! generators before generating, so a card gives the same voice every time.
//! Its preview (a sample of about 8 s, one fixed sentence per language) is
//! generated on demand and cached under `cache/designed/<id>/`, the id
//! being a hash of everything that decides the audio ([`preview_id`]).
//! Adopting a preview clones it like any reference, so the voice stays the
//! same across generations; only a preview the engine made, named by its
//! id, can be adopted ([`DesignStore::get`]): no real recording can pass for
//! a designed voice, which is why that path needs no consent step.

use crate::error::{EngineError, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Bump when anything that shapes a preview changes outside the key's
/// fields (generation parameters, the sidecar's seeding), so old previews
/// are not reused.
pub const DESIGN_VERSION: u32 = 1;

pub const PREVIEW_WAV: &str = "preview.wav";
pub const PREVIEW_JSON: &str = "preview.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Gender {
    Female,
    Male,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Age {
    Child,
    Teenager,
    YoungAdult,
    MiddleAged,
    Elderly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pitch {
    VeryLow,
    Low,
    Moderate,
    High,
    VeryHigh,
}

/// What a designed voice is asked to be: `VoiceSpec` in api.ts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSpec {
    pub gender: Gender,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age: Option<Age>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<Pitch>,
}

impl VoiceSpec {
    pub const fn new(gender: Gender, age: Option<Age>, pitch: Option<Pitch>) -> Self {
        Self { gender, age, pitch }
    }

    /// OmniVoice's `instruct`: its English items, comma and space, one per
    /// category, in a fixed order (part of the cache key).
    pub fn instruct(&self) -> String {
        let mut items = vec![match self.gender {
            Gender::Female => "female",
            Gender::Male => "male",
        }];
        if let Some(a) = self.age {
            items.push(match a {
                Age::Child => "child",
                Age::Teenager => "teenager",
                Age::YoungAdult => "young adult",
                Age::MiddleAged => "middle-aged",
                Age::Elderly => "elderly",
            });
        }
        if let Some(p) = self.pitch {
            items.push(match p {
                Pitch::VeryLow => "very low pitch",
                Pitch::Low => "low pitch",
                Pitch::Moderate => "moderate pitch",
                Pitch::High => "high pitch",
                Pitch::VeryHigh => "very high pitch",
            });
        }
        items.join(", ")
    }
}

/// One card of the gallery: `GalleryCard` in api.ts. The labels are the
/// UI's (`src/i18n/`) and the stage workflow's, by id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryCard {
    pub id: &'static str,
    pub spec: VoiceSpec,
    pub seed: u32,
}

const fn card(
    id: &'static str,
    gender: Gender,
    age: Age,
    pitch: Option<Pitch>,
    seed: u32,
) -> GalleryCard {
    GalleryCard {
        id,
        spec: VoiceSpec::new(gender, Some(age), pitch),
        seed,
    }
}

/// The cards offered, in display order. Chosen by the trial of 2026-11-21
/// (`~/Dev/voice-design-trial/RESULTS.md`): each was generated in French
/// and English and kept only if it was intelligible in French (Whisper
/// WER 0 % for all), of plausible length, unclipped, and its pitch went the
/// way its spec says. Age showed in no measurement (cards of one gender
/// differ about as much as two seeds of one card): to be judged by ear.
/// Seeds were fixed then; changing one changes the voice.
pub const GALLERY: &[GalleryCard] = &[
    card("woman-young", Gender::Female, Age::YoungAdult, None, 11),
    card("woman-middle", Gender::Female, Age::MiddleAged, None, 12),
    card("woman-elderly", Gender::Female, Age::Elderly, None, 14),
    // "low pitch" raised a woman's pitch instead (3 seeds): no low card.
    card(
        "woman-high",
        Gender::Female,
        Age::YoungAdult,
        Some(Pitch::High),
        15,
    ),
    card("man-young", Gender::Male, Age::YoungAdult, None, 21),
    card("man-middle", Gender::Male, Age::MiddleAged, None, 22),
    card("man-elderly", Gender::Male, Age::Elderly, None, 24),
    // "low pitch" went up for a man too (2 seeds); "very low" went down.
    card(
        "man-deep",
        Gender::Male,
        Age::MiddleAged,
        Some(Pitch::VeryLow),
        44,
    ),
];

pub fn gallery_card(id: &str) -> Option<&'static GalleryCard> {
    GALLERY.iter().find(|c| c.id == id)
}

/// The sentence a preview says, per voice language: neutral, without
/// digits (OmniVoice reads them as written), about 8 s at a normal pace.
/// Except in French, these are the New voice scripts (`src/lib/scripts.ts`);
/// the French script writes numbers as digits on purpose, so it gets its
/// own sentence. It becomes the voice's reference transcript.
pub fn design_text(language: &str) -> Option<&'static str> {
    Some(match language {
        "fr" => {
            "Le samedi matin, je vais au marché du quartier. On y trouve du pain chaud, des fruits de saison et des fleurs, puis je prends un café en terrasse."
        }
        "en" => {
            "On Saturday we drove to the harbour. Laura bought a hot water bottle and half a dozen scones, then laughed: “We can’t park the car here after four.”"
        }
        "de" => {
            "Am Samstag fuhr mein Onkel mit dem Zug nach Hamburg. Zwanzig Kinder warteten am Bahnsteig, und es gab Kirschkuchen bis spät in die Nacht."
        }
        "es" => {
            "El sábado, mi abuela Lucía salió a la calle con sus zapatos nuevos. Llovía, pero compramos cerezas en la plaza."
        }
        "it" => {
            "Domenica siamo andati a casa della nonna, vicino alla chiesa. Lei preparava una torta di pesche. Che cosa vuoi di più?"
        }
        "pt" => {
            "Ontem à tarde, a tia Diana fez um bolo de laranja. As crianças correram pela rua, e depois ouvimos a chuva cair devagar."
        }
        "nl" => {
            "Gisteren fietsten we met z’n vieren naar Scheveningen. Het waaide hard, maar in een huisje aan de duinen dronken we warme chocolademelk."
        }
        _ => return None,
    })
}

/// The cache key of a preview: 32 hex digits of a SHA-256 over everything
/// that decides its audio.
pub fn preview_id(
    spec: &VoiceSpec,
    seed: u32,
    language: &str,
    text: &str,
    model_revision: &str,
) -> String {
    let mut h = Sha256::new();
    h.update(format!(
        "clone-studio-design\nv{DESIGN_VERSION}\n{}\n{seed}\n{language}\n{model_revision}\n{text}",
        spec.instruct()
    ));
    h.finalize()
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn is_preview_id(id: &str) -> bool {
    id.len() == 32
        && id
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// A preview the engine generated: `preview.json` next to `preview.wav`,
/// and `DesignedPreview` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignedPreview {
    pub id: String,
    pub spec: VoiceSpec,
    pub seed: u32,
    pub language: String,
    /// What it says (becomes the voice's transcript).
    pub text: String,
    /// The OmniVoice snapshot that made it.
    pub model_revision: String,
    pub duration_secs: f64,
    pub sample_rate: u32,
    pub created_unix: u64,
}

impl DesignedPreview {
    /// The id its own fields hash to.
    pub fn expected_id(&self) -> String {
        preview_id(
            &self.spec,
            self.seed,
            &self.language,
            &self.text,
            &self.model_revision,
        )
    }
}

/// Where a designed voice came from: `source` in `voice.json`, kind
/// `designed` (`DesignedSource` in api.ts). Only the engine writes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignedSource {
    pub spec: VoiceSpec,
    pub seed: u32,
    /// The gallery card, when it came from one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    pub preview_id: String,
    pub model_revision: String,
}

/// The previews, under `<root>/cache/designed/`.
#[derive(Debug, Clone)]
pub struct DesignStore {
    dir: PathBuf,
}

impl DesignStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The folder of preview `id`; `None` for anything that is not an id
    /// (so no path can be smuggled through it).
    pub fn folder(&self, id: &str) -> Option<PathBuf> {
        is_preview_id(id).then(|| self.dir.join(id))
    }

    /// The preview `id` if the engine made it: an id's folder holding a
    /// `preview.json` whose fields hash to that id, and its WAV. Anything
    /// else is `None`. Blocking (reads the folder).
    pub fn get(&self, id: &str) -> Option<(DesignedPreview, PathBuf)> {
        let folder = self.folder(id)?;
        let json = std::fs::read(folder.join(PREVIEW_JSON)).ok()?;
        let p: DesignedPreview = serde_json::from_slice(&json).ok()?;
        if p.id != id || p.expected_id() != id {
            log::warn!("designed preview {id}: its record does not match its id; ignored");
            return None;
        }
        let wav = folder.join(PREVIEW_WAV);
        wav.is_file().then_some((p, wav))
    }

    /// Records a preview whose WAV was written to `folder(id)/preview.wav`.
    /// Blocking.
    pub fn commit(&self, p: &DesignedPreview) -> Result<()> {
        let folder = self
            .folder(&p.id)
            .ok_or_else(|| EngineError::Internal(format!("bad preview id {:?}", p.id)))?;
        let path = folder.join(PREVIEW_JSON);
        let tmp = folder.join(format!("{PREVIEW_JSON}.tmp"));
        let bytes = serde_json::to_vec_pretty(p)
            .map_err(|e| EngineError::Internal(format!("preview record: {e}")))?;
        std::fs::write(&tmp, bytes).map_err(|e| EngineError::io(&tmp, e))?;
        std::fs::rename(&tmp, &path).map_err(|e| EngineError::io(&path, e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_to_instruct() {
        let cases: &[(VoiceSpec, &str)] = &[
            (VoiceSpec::new(Gender::Female, None, None), "female"),
            (
                VoiceSpec::new(Gender::Female, Some(Age::YoungAdult), None),
                "female, young adult",
            ),
            (
                VoiceSpec::new(Gender::Male, Some(Age::MiddleAged), Some(Pitch::Low)),
                "male, middle-aged, low pitch",
            ),
            (
                VoiceSpec::new(Gender::Male, Some(Age::Elderly), Some(Pitch::VeryLow)),
                "male, elderly, very low pitch",
            ),
            (
                VoiceSpec::new(Gender::Female, Some(Age::Teenager), Some(Pitch::VeryHigh)),
                "female, teenager, very high pitch",
            ),
            (
                VoiceSpec::new(Gender::Female, Some(Age::Child), Some(Pitch::Moderate)),
                "female, child, moderate pitch",
            ),
            (
                VoiceSpec::new(Gender::Male, None, Some(Pitch::High)),
                "male, high pitch",
            ),
        ];
        for (spec, want) in cases {
            assert_eq!(spec.instruct(), *want, "{spec:?}");
        }
        // Every item is one OmniVoice 0.2.1 accepts (utils/voice_design.py).
        const VALID: &[&str] = &[
            "male",
            "female",
            "child",
            "teenager",
            "young adult",
            "middle-aged",
            "elderly",
            "very low pitch",
            "low pitch",
            "moderate pitch",
            "high pitch",
            "very high pitch",
        ];
        for c in GALLERY {
            for item in c.spec.instruct().split(", ") {
                assert!(VALID.contains(&item), "{}: {item}", c.id);
            }
        }
    }

    #[test]
    fn spec_json_shape() {
        let s = VoiceSpec::new(Gender::Male, Some(Age::MiddleAged), Some(Pitch::VeryLow));
        let v = serde_json::to_value(s).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"gender": "male", "age": "middle-aged", "pitch": "very-low"})
        );
        let back: VoiceSpec =
            serde_json::from_value(serde_json::json!({"gender": "female"})).unwrap();
        assert_eq!(back, VoiceSpec::new(Gender::Female, None, None));
    }

    #[test]
    fn gallery_is_consistent() {
        let mut ids: Vec<_> = GALLERY.iter().map(|c| c.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), GALLERY.len(), "unique ids");
        assert!((6..=8).contains(&GALLERY.len()));
        for l in ["fr", "en", "de", "es", "it", "pt", "nl"] {
            let t = design_text(l).unwrap();
            assert!(!t.chars().any(|c| c.is_ascii_digit()), "{l}: no digits");
        }
        assert_eq!(design_text("zz"), None);
    }

    #[test]
    fn cache_keying() {
        let spec = VoiceSpec::new(Gender::Female, Some(Age::YoungAdult), None);
        let base = preview_id(&spec, 11, "fr", "Bonjour.", "rev1");
        assert!(is_preview_id(&base), "{base}");
        assert_eq!(base, preview_id(&spec, 11, "fr", "Bonjour.", "rev1"));
        let other = VoiceSpec::new(Gender::Female, Some(Age::Elderly), None);
        let variants = [
            preview_id(&other, 11, "fr", "Bonjour.", "rev1"),
            preview_id(&spec, 12, "fr", "Bonjour.", "rev1"),
            preview_id(&spec, 11, "en", "Bonjour.", "rev1"),
            preview_id(&spec, 11, "fr", "Salut.", "rev1"),
            preview_id(&spec, 11, "fr", "Bonjour.", "rev2"),
        ];
        for v in &variants {
            assert_ne!(*v, base);
        }
        assert!(!is_preview_id("../../voices"));
        assert!(!is_preview_id(&base.to_uppercase()));
        assert!(!is_preview_id(&base[..31]));
    }

    #[test]
    fn the_store_takes_only_its_own_previews() {
        let tmp = tempfile::tempdir().unwrap();
        let store = DesignStore::new(tmp.path());
        let spec = VoiceSpec::new(Gender::Male, Some(Age::Elderly), None);
        let mut p = DesignedPreview {
            id: String::new(),
            spec,
            seed: 24,
            language: "fr".into(),
            text: "Bonjour.".into(),
            model_revision: "rev".into(),
            duration_secs: 2.0,
            sample_rate: 24000,
            created_unix: 1,
        };
        p.id = p.expected_id();
        let folder = store.folder(&p.id).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        // No WAV yet: not a preview.
        store.commit(&p).unwrap();
        assert!(store.get(&p.id).is_none());
        std::fs::write(folder.join(PREVIEW_WAV), b"RIFF").unwrap();
        assert_eq!(store.get(&p.id).unwrap().0, p);
        // A record edited to say something else no longer matches its id.
        let mut forged = p.clone();
        forged.seed = 25;
        std::fs::write(
            folder.join(PREVIEW_JSON),
            serde_json::to_vec(&forged).unwrap(),
        )
        .unwrap();
        assert!(store.get(&p.id).is_none());
        // Paths and unknown ids name nothing.
        assert!(store.folder("../x").is_none());
        assert!(store.get("/etc/passwd").is_none());
        assert!(store.get(&"0".repeat(32)).is_none());
    }
}
