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

//! Reference recordings shipped with the app
//! (`crates/engine/reference-voices/<lang>_<gender>/`): for a language, one
//! woman and one man, each a short free-licence recording (`voice.wav`,
//! mono 16-bit) and its metadata (`voice.toml`: language, gender, what is
//! said, the source with its licence and credit, the SHA-256 of the clip and
//! of the recording it was taken from). Compiled into the binary: nothing is
//! downloaded.
//!
//! They are what a cloning model's ready-made voices are made from: a
//! catalogue entry declares a preset that names one (`Preset::reference`)
//! and repeats its licence, credit and source, so the catalogue itself says
//! where each voice comes from; the entry is refused when they differ.
//! Adopting such a preset clones the recording with the entry's own engine,
//! exactly as a recording of the user's would be. The licences (CC0 1.0,
//! CC BY 4.0) allow it; the recordings are the ones the ZONOS3-Mini default
//! voices were computed from (`default_voices.rs`).

use crate::error::{EngineError, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

macro_rules! shipped {
    ($($key:literal),* $(,)?) => {
        &[$((
            $key,
            include_str!(concat!("../reference-voices/", $key, "/voice.toml")),
            include_bytes!(concat!("../reference-voices/", $key, "/voice.wav")) as &[u8],
        )),*]
    };
}

/// (folder, metadata, recording), in the order offered: language, then
/// woman before man.
static FILES: &[(&str, &str, &[u8])] = shipped!(
    "fr_f", "fr_m", "en_f", "en_m", "de_f", "de_m", "es_f", "es_m", "it_f", "it_m", "ja_f", "ja_m",
    "ko_f", "ko_m", "nl_f", "nl_m", "pt_f", "pt_m", "zh_f", "zh_m",
);

/// The length a shipped recording may have, in seconds: what every cloning
/// entry of the catalogue accepts as a reference.
pub const SECS: (f64, f64) = (6.0, 10.0);

/// The licences a shipped recording may carry (SPDX), with their pages.
const LICENCES: &[(&str, &str)] = &[
    (
        "CC0-1.0",
        "https://creativecommons.org/publicdomain/zero/1.0/",
    ),
    ("CC-BY-4.0", "https://creativecommons.org/licenses/by/4.0/"),
];

/// One shipped recording.
#[derive(Debug, Clone, PartialEq)]
pub struct ReferenceVoice {
    /// "fr_f".
    pub key: String,
    pub language: String,
    /// "female" or "male".
    pub gender: String,
    /// What is said in the recording, for the models that clone with it.
    pub text: String,
    pub secs: f64,
    pub source: Source,
    /// The WAV as shipped.
    pub wav: &'static [u8],
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Source {
    pub dataset: String,
    pub speaker: String,
    /// The recording's own address, at a pinned revision.
    pub url: String,
    /// SPDX id.
    pub licence: String,
    pub licence_url: String,
    /// The credit line to show.
    pub attribution: String,
    /// SHA-256 of the recording at `url`.
    pub sha256: String,
    /// What was changed to make the clip ("none" when it is the recording).
    pub changes: String,
    /// How `text` was obtained.
    pub text_source: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Toml {
    id: String,
    language: String,
    gender: String,
    text: String,
    audio: Audio,
    source: Source,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Audio {
    file: String,
    sha256: String,
}

fn invalid(key: &str, why: impl std::fmt::Display) -> EngineError {
    EngineError::Internal(format!("reference voice {key}: {why}"))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn parse(key: &str, toml_text: &str, wav: &'static [u8]) -> Result<ReferenceVoice> {
    let t: Toml = toml::from_str(toml_text).map_err(|e| invalid(key, e))?;
    let (lang, g) = key.split_once('_').ok_or_else(|| invalid(key, "folder"))?;
    let gender = match g {
        "f" => "female",
        "m" => "male",
        _ => return Err(invalid(key, "gender")),
    };
    if t.id != key || t.language != lang || t.gender != gender {
        return Err(invalid(
            key,
            "id, language or gender does not match the folder",
        ));
    }
    let sha = hex(&Sha256::digest(wav));
    if t.audio.file != "voice.wav" || sha != t.audio.sha256 {
        return Err(invalid(key, "the recording does not match its SHA-256"));
    }
    let mono = crate::zonos::audio::read_wav_bytes(wav).map_err(|e| invalid(key, e))?;
    let secs = mono.duration_secs();
    if !(SECS.0..=SECS.1).contains(&secs) {
        return Err(invalid(key, format!("{secs:.2} s is out of range")));
    }
    let s = &t.source;
    if [
        &s.dataset,
        &s.speaker,
        &s.attribution,
        &s.changes,
        &s.text_source,
    ]
    .iter()
    .any(|x| x.trim().is_empty())
        || !s.url.starts_with("https://")
        || !is_sha256(&s.sha256)
        || !LICENCES
            .iter()
            .any(|(id, url)| *id == s.licence && *url == s.licence_url)
    {
        return Err(invalid(key, "source, licence or credit"));
    }
    // An unchanged recording is the source itself.
    if (s.changes == "none") != (s.sha256 == sha) {
        return Err(invalid(key, "changes do not match the source's SHA-256"));
    }
    if t.text.trim().is_empty() {
        return Err(invalid(key, "text"));
    }
    Ok(ReferenceVoice {
        key: key.to_string(),
        language: t.language,
        gender: gender.into(),
        text: t.text.trim().to_string(),
        secs,
        source: t.source,
        wav,
        sha256: sha,
    })
}

static ALL: LazyLock<Vec<ReferenceVoice>> = LazyLock::new(|| {
    FILES
        .iter()
        .filter_map(|(key, toml_text, wav)| match parse(key, toml_text, wav) {
            Ok(v) => Some(v),
            Err(e) => {
                // Checked by the tests; never expected in a build.
                log::error!("{e}");
                None
            }
        })
        .collect()
});

/// Every shipped recording, in the order offered.
pub fn all() -> &'static [ReferenceVoice] {
    &ALL
}

pub fn get(key: &str) -> Option<&'static ReferenceVoice> {
    all().iter().find(|v| v.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_recording_is_valid_and_credited() {
        for (key, toml_text, wav) in FILES {
            let v = parse(key, toml_text, wav).unwrap();
            assert!(v.secs >= SECS.0 && v.secs <= SECS.1, "{key}");
        }
        assert_eq!(all().len(), FILES.len());
        // One woman and one man per language shipped.
        let mut langs: Vec<&str> = all().iter().map(|v| v.language.as_str()).collect();
        langs.dedup();
        for lang in langs {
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
        assert!(get("fr_f").is_some() && get("xx_f").is_none());
    }

    /// The same people as the ZONOS3-Mini default voices: one source per
    /// language and gender for every model.
    #[test]
    fn they_are_the_default_voices_recordings() {
        for v in all() {
            let g = &v.gender[..1];
            let d = crate::default_voices::get(&format!("default-{}-{g}", v.language)).unwrap();
            assert_eq!(d.source.reference_sha256, v.source.sha256, "{}", v.key);
            assert_eq!(d.source.url, v.source.url, "{}", v.key);
        }
    }
}
