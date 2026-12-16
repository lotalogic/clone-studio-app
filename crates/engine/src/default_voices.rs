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

//! ZONOS3-Mini default voices shipped with the app
//! (`crates/engine/default-voices/<lang>_<gender>/`): for each language one
//! woman and one man, each a 192-float speaker
//! embedding (`voice.npy`) and its metadata (`voice.toml`: name, language,
//! gender, the conditions measured on the reference, the source with its
//! licence and credit, the embedding's SHA-256). Compiled into the binary:
//! nothing is downloaded and no audio is shipped.
//!
//! Made by the trial of 2026-11-24 (`~/Dev/zonos-default-voices/`,
//! `RESULTS.md`) with the app's own pipeline (reference resampled to
//! 44.1 kHz, `spk-encoder-cli`, the speaking rate measured as at clone
//! time). French follows the user's choice of 2026-11-25: the Kyutai donor
//! `fr_m_don_2181` (CC0) and the CML-TTS reader `fr_f_cml_12080` (CC BY 4.0),
//! not the trial's picks. The trial of 2026-11-25 (same folder, its own
//! section of `RESULTS.md`) added Mandarin, Japanese, Korean and a Dutch
//! woman, and replaced the Dutch man (the CML-TTS reader shipped first cut
//! the greeting), all from FLEURS (CC BY 4.0); Dutch is usable with limits
//! ([`Status::Limited`]). Arabic and Hebrew were measured and are not
//! shipped: an interface in those languages is offered the English voices.
//! Chinese and Japanese voices carry no speaking rate (their references
//! were measured before the rate rule counted unspaced scripts), so ZONOS
//! speaks them at its own pace. Credits: [`ATTRIBUTION`].

use crate::error::{EngineError, Result};
use crate::zonos::conditions::ReferenceConditions;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

/// `default-voices/ATTRIBUTION.md`, shown by the app as the credits.
pub const ATTRIBUTION: &str = include_str!("../default-voices/ATTRIBUTION.md");

/// The sentence a default voice's sample says, per language (the trial's
/// greeting); English for any other.
const GREETINGS: &[(&str, &str)] = &[
    ("fr", "Bonjour ! Comment puis-je vous aider ?"),
    ("en", "Hello! How can I help you?"),
    ("de", "Hallo! Wie kann ich Ihnen helfen?"),
    ("es", "¡Hola! ¿En qué puedo ayudarle?"),
    ("it", "Buongiorno! Come posso aiutarla?"),
    ("pt", "Olá! Como posso ajudar você?"),
    ("nl", "Hallo! Hoe kan ik u helpen?"),
    ("zh", "你好！有什么可以帮您？"),
    ("ja", "こんにちは。何かお手伝いできることはありますか？"),
    ("ko", "안녕하세요! 무엇을 도와드릴까요?"),
];

pub fn greeting(language: &str) -> &'static str {
    GREETINGS
        .iter()
        .find(|(l, _)| *l == language)
        .or_else(|| GREETINGS.iter().find(|(l, _)| *l == "en"))
        .map_or("Hello!", |(_, t)| t)
}

/// Embedding length of a ZONOS3-Mini speaker.
pub const DIM: usize = 192;

macro_rules! shipped {
    ($($key:literal),* $(,)?) => {
        &[$((
            $key,
            include_str!(concat!("../default-voices/", $key, "/voice.toml")),
            include_bytes!(concat!("../default-voices/", $key, "/voice.npy")) as &[u8],
        )),*]
    };
}

/// (folder, metadata, embedding), in the order offered: language, then
/// woman before man.
static FILES: &[(&str, &str, &[u8])] = shipped!(
    "fr_f", "fr_m", "en_f", "en_m", "de_f", "de_m", "es_f", "es_m", "it_f", "it_m", "pt_f", "pt_m",
    "nl_f", "nl_m", "zh_f", "zh_m", "ja_f", "ja_m", "ko_f", "ko_m",
);

/// How far a shipped voice can be trusted, from its trial.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// Heard right by speech-to-text on every test sentence.
    #[default]
    Ready,
    /// Usable with limits: some words misread (Dutch, 2026-11-25).
    Limited,
}

/// Languages written without spaces between words: a reference's speaking
/// rate may be absent for them (see the module comment).
const UNSPACED: &[&str] = &["zh", "ja"];

/// One shipped voice.
#[derive(Debug, Clone, PartialEq)]
pub struct DefaultVoice {
    /// "default-fr-f".
    pub id: String,
    /// Neutral, in the voice's own language: "Voix féminine (français)".
    pub name: String,
    pub language: String,
    /// "female" or "male".
    pub gender: String,
    pub status: Status,
    /// Why, when [`Status::Limited`] (English, from the trial).
    pub status_note: Option<String>,
    pub conditions: ReferenceConditions,
    pub source: Source,
    /// The `.npy` file as shipped.
    pub npy: &'static [u8],
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Source {
    pub dataset: String,
    pub speaker: String,
    pub url: String,
    pub licence: String,
    pub licence_url: String,
    pub attribution: String,
    pub reference_sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Toml {
    id: String,
    name: String,
    language: String,
    gender: String,
    candidate: String,
    #[serde(default)]
    status: Status,
    status_note: Option<String>,
    embedding: Embedding,
    conditions: ReferenceConditions,
    source: Source,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Embedding {
    file: String,
    dim: usize,
    dtype: String,
    sha256: String,
}

impl DefaultVoice {
    /// The engine's own record of where the voice came from.
    pub fn reference_source(&self) -> crate::voices::DefaultSource {
        crate::voices::DefaultSource {
            id: self.id.clone(),
            language: self.language.clone(),
            gender: self.gender.clone(),
            licence: self.source.licence.clone(),
            licence_url: self.source.licence_url.clone(),
            attribution: self.source.attribution.clone(),
            url: self.source.url.clone(),
        }
    }
}

fn invalid(key: &str, why: impl std::fmt::Display) -> EngineError {
    EngineError::Internal(format!("default voice {key}: {why}"))
}

/// The floats of a `.npy` holding one little-endian float32 vector of
/// [`DIM`] values (format 1.0, as NumPy writes it).
pub fn parse_npy(bytes: &[u8]) -> std::result::Result<Vec<f32>, String> {
    if bytes.len() < 10 || &bytes[..6] != b"\x93NUMPY" {
        return Err("not a .npy file".into());
    }
    let hlen = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
    let header = bytes
        .get(10..10 + hlen)
        .and_then(|h| std::str::from_utf8(h).ok())
        .ok_or("bad header")?;
    if !header.contains("'<f4'") || !header.contains(&format!("({DIM},)")) {
        return Err(format!("unexpected header {header}"));
    }
    if header.contains("'fortran_order': True") {
        return Err("fortran order".into());
    }
    let data = &bytes[10 + hlen..];
    if data.len() != DIM * 4 {
        return Err(format!("{} data bytes", data.len()));
    }
    Ok(data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect())
}

fn parse(key: &str, toml_text: &str, npy: &'static [u8]) -> Result<DefaultVoice> {
    let t: Toml = toml::from_str(toml_text).map_err(|e| invalid(key, e))?;
    let (lang, g) = key.split_once('_').ok_or_else(|| invalid(key, "folder"))?;
    let gender = match g {
        "f" => "female",
        "m" => "male",
        _ => return Err(invalid(key, "gender")),
    };
    if t.language != lang || t.gender != gender || t.id != format!("default-{lang}-{g}") {
        return Err(invalid(
            key,
            "id, language or gender does not match the folder",
        ));
    }
    if !t.candidate.starts_with(&format!("{key}_")) {
        return Err(invalid(key, "candidate"));
    }
    if t.embedding.file != "voice.npy" || t.embedding.dim != DIM || t.embedding.dtype != "float32" {
        return Err(invalid(key, "embedding"));
    }
    let sha = hex(&Sha256::digest(npy));
    if sha != t.embedding.sha256 {
        return Err(invalid(key, "the embedding does not match its SHA-256"));
    }
    let floats = parse_npy(npy).map_err(|e| invalid(key, e))?;
    if floats.iter().any(|x| !x.is_finite()) || floats.iter().all(|x| *x == 0.0) {
        return Err(invalid(key, "embedding values"));
    }
    let s = &t.source;
    if [
        &s.dataset,
        &s.speaker,
        &s.licence,
        &s.attribution,
        &s.reference_sha256,
    ]
    .iter()
    .any(|x| x.trim().is_empty())
        || !s.url.starts_with("https://")
        || !s.licence_url.starts_with("https://creativecommons.org/")
        || !(s.licence.starts_with("CC BY 4.0") || s.licence.starts_with("CC0 1.0"))
    {
        return Err(invalid(key, "source, licence or credit"));
    }
    let rate_ok = match t.conditions.speaking_rate {
        Some(r) => (7.0..=30.0).contains(&r),
        None => UNSPACED.contains(&lang),
    };
    if !rate_ok {
        return Err(invalid(key, "speaking rate"));
    }
    if (t.status == Status::Limited) != t.status_note.as_ref().is_some_and(|n| !n.trim().is_empty())
    {
        return Err(invalid(
            key,
            "a limited voice says why, a ready one has no note",
        ));
    }
    if t.name.trim().is_empty() {
        return Err(invalid(key, "name"));
    }
    Ok(DefaultVoice {
        id: t.id,
        name: t.name,
        language: t.language,
        gender: gender.into(),
        status: t.status,
        status_note: t.status_note,
        conditions: t.conditions,
        source: t.source,
        npy,
        sha256: sha,
    })
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

static ALL: LazyLock<Vec<DefaultVoice>> = LazyLock::new(|| {
    FILES
        .iter()
        .filter_map(|(key, toml_text, npy)| match parse(key, toml_text, npy) {
            Ok(v) => Some(v),
            Err(e) => {
                // Checked by the tests; never expected in a build.
                log::error!("{e}");
                None
            }
        })
        .collect()
});

/// Every shipped voice, in the order offered.
pub fn all() -> &'static [DefaultVoice] {
    &ALL
}

pub fn get(id: &str) -> Option<&'static DefaultVoice> {
    all().iter().find(|v| v.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_voice_is_valid_and_credited() {
        for (key, toml_text, npy) in FILES {
            let v = parse(key, toml_text, npy).unwrap();
            assert_eq!(parse_npy(v.npy).unwrap().len(), DIM);
            assert!(ATTRIBUTION.contains(&v.source.attribution), "{key}");
            assert!(ATTRIBUTION.contains(&v.sha256), "{key}");
        }
        assert_eq!(all().len(), FILES.len());
        // One woman and one man per language.
        for lang in ["fr", "en", "de", "es", "it", "pt", "nl", "zh", "ja", "ko"] {
            for g in ["female", "male"] {
                assert_eq!(
                    all()
                        .iter()
                        .filter(|v| v.language == lang && v.gender == g)
                        .count(),
                    1,
                    "{lang} {g}"
                );
            }
        }
        // Arabic and Hebrew were measured and are not ready: not shipped.
        assert!(
            !all()
                .iter()
                .any(|v| v.language == "ar" || v.language == "he")
        );
        // Neutral names, never a person's name or a dataset id; the
        // language in brackets (full-width in Chinese and Japanese).
        for v in all() {
            assert!(!v.name.chars().any(|c| c.is_ascii_digit()), "{}", v.name);
            assert!(v.name.contains('(') || v.name.contains('（'), "{}", v.name);
        }
        // Every shipped language is one the ZONOS server normalises, and
        // has its own greeting.
        for v in all() {
            assert!(
                crate::zonos::server_language(&v.language).is_some(),
                "{}",
                v.id
            );
            assert!(GREETINGS.iter().any(|(l, _)| *l == v.language), "{}", v.id);
        }
        // Only Dutch is usable with limits; only unspaced scripts lack a rate.
        for v in all() {
            assert_eq!(v.status == Status::Limited, v.language == "nl", "{}", v.id);
            assert_eq!(
                v.conditions.speaking_rate.is_none(),
                v.language == "zh" || v.language == "ja",
                "{}",
                v.id
            );
        }
    }

    /// The Dutch man shipped on 2026-11-24 (CML-TTS reader 11290) cut the
    /// greeting: replaced by a FLEURS speaker under the same id, so a voice
    /// already adopted from it keeps its own copied embedding.
    #[test]
    fn dutch_man_is_the_fleurs_speaker() {
        let m = get("default-nl-m").unwrap();
        assert_eq!(
            m.sha256,
            "3de26cc4999a2d5e5e5217809d5ee4c003c849de75280ae923c51d9cae31c33e"
        );
        assert_ne!(
            m.sha256,
            "4f196020d06e62d0f1618a69e620ec0037d163b88ee5e6b76ddb7a054a3594e0"
        );
        assert!(m.source.attribution.contains("FLEURS"));
        assert!(!ATTRIBUTION.contains("reader id 11290"));
        assert_eq!(m.status, Status::Limited);
        let f = get("default-nl-f").unwrap();
        assert_eq!(f.status, Status::Limited);
        assert!(f.status_note.is_some());
        assert!(ATTRIBUTION.contains("arXiv:2205.12446"));
    }

    /// The user's French man is measured faster than the clamp: the
    /// measured rate is kept, clamped only when sent.
    #[test]
    fn french_man_keeps_his_measured_rate() {
        let m = get("default-fr-m").unwrap();
        assert_eq!(m.conditions.speaking_rate, Some(23.747));
        assert_eq!(m.status, Status::Ready);
    }

    /// French: the user's choices (2026-11-25), pinned by their embeddings.
    #[test]
    fn french_voices_are_the_users_choices() {
        let f = get("default-fr-f").unwrap();
        assert_eq!(
            f.sha256,
            "2d920c07755f4dfe4d433d241d34af24ef25fc997ada022504432280aec23a3e"
        );
        assert!(f.source.attribution.contains("reader id 12080"));
        assert_eq!(f.source.licence, "CC BY 4.0");
        assert_eq!(f.name, "Voix féminine (français)");
        let m = get("default-fr-m").unwrap();
        assert_eq!(
            m.sha256,
            "2fdd07e46486b805fc35fe884444ea25c22d4aca8a83313119feabd460ffae65"
        );
        assert!(m.source.url.ends_with("voice-donations/2181.wav"));
        assert_eq!(m.source.licence, "CC0 1.0");
        assert_eq!(m.name, "Voix masculine (français)");
    }

    #[test]
    fn npy_parser_refuses_other_shapes() {
        assert!(parse_npy(b"nope").is_err());
        let (_, _, npy) = FILES[0];
        let mut bad = npy.to_vec();
        bad.pop();
        assert!(parse_npy(&bad).is_err());
    }
}
