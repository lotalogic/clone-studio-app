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

//! The voice types of api.ts and their mapping from cs-engine's.

use cs_engine::{CleaningRecord, ModelId, ReferenceSource, VoiceMeta};
use serde::{Deserialize, Serialize};

/// `Voice` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Voice {
    pub id: String,
    pub name: String,
    pub language: String,
    /// The model that created it and that speaks with it.
    pub model: ModelId,
    /// Unix time in milliseconds.
    pub created_at: u64,
    /// The video or file range the reference was taken from; `null`
    /// otherwise.
    pub source: Option<ReferenceSource>,
    /// How the reference was cleaned; `null` when the original was used.
    pub cleaning: Option<CleaningRecord>,
    /// What can be tuned for its model, with the voice's values
    /// (`cs_engine::tuning`): the Voices screen draws one slider per item.
    pub tuning: Vec<TuningValue>,
    /// The recording kept with it, to make it again with another model;
    /// `null` when none is (made before it was kept, or nobody recorded).
    pub original: Option<KeptOriginalInfo>,
    /// The recording was not kept, by the user's choice: it cannot be made
    /// again with another model.
    pub original_dropped: bool,
    /// Seconds its clone took; `null` for voices made before it was timed.
    pub clone_secs: Option<f64>,
}

/// `KeptOriginal` in api.ts: what the window shows of a kept recording
/// (never a path).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptOriginalInfo {
    pub secs: f64,
    /// The cleaned version is the one that was cloned (both are kept).
    pub cleaned: bool,
    /// A transcript is kept with it.
    pub has_transcript: bool,
    /// Unix time in milliseconds.
    pub saved_at: u64,
}

impl From<&cs_engine::voices::KeptOriginal> for KeptOriginalInfo {
    fn from(k: &cs_engine::voices::KeptOriginal) -> Self {
        Self {
            secs: k.secs,
            cleaned: k.used == cs_engine::voices::OriginalVersion::Cleaned,
            has_transcript: !k.text.trim().is_empty(),
            saved_at: k.saved_unix.saturating_mul(1000),
        }
    }
}

/// `VoiceTuningValue` in api.ts: one parameter of `cs_engine::tuning`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TuningValue {
    pub key: String,
    /// By UI language (the seven).
    pub labels: std::collections::BTreeMap<String, String>,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub default: f64,
    pub value: f64,
}

fn tuning_values(meta: &VoiceMeta) -> Vec<TuningValue> {
    cs_engine::tuning::params_for(meta.model)
        .into_iter()
        .map(|p| TuningValue {
            key: p.key.into(),
            labels: p
                .labels
                .iter()
                .map(|(l, s)| (l.to_string(), s.to_string()))
                .collect(),
            min: p.min,
            max: p.max,
            step: p.step,
            default: p.default,
            value: match p.key {
                "speed" => meta.tuning.and_then(|t| t.speed),
                _ => None,
            }
            .unwrap_or(p.default),
        })
        .collect()
}

impl From<VoiceMeta> for Voice {
    fn from(meta: VoiceMeta) -> Self {
        Self {
            // The engine keeps whole seconds; api.ts counts milliseconds.
            created_at: meta.created_unix.saturating_mul(1000),
            tuning: tuning_values(&meta),
            id: meta.id,
            name: meta.name,
            language: meta.language,
            model: meta.model,
            original: meta.original.as_ref().map(KeptOriginalInfo::from),
            original_dropped: meta.original_dropped,
            clone_secs: meta.clone_secs,
            source: meta.source,
            cleaning: meta.cleaning,
        }
    }
}

/// `ReferenceText` in api.ts: where the text of the reference take comes from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ReferenceText {
    /// The user read this script aloud: Whisper decides what was said, the
    /// script is only the fallback.
    Script { text: String },
    /// What was said, checked by the user: used verbatim, Whisper not run.
    Transcript { text: String },
}

/// What `transcribe_reference` returns for Whisper's output: the trimmed text,
/// or an empty string when nothing usable was recognised (now in cs-engine,
/// next to the filter every transcription path uses).
pub use cs_engine::usable_transcript;

/// The language id rule the engine applies (it becomes Whisper's language and
/// a JSON field), checked here for the commands that only transcribe.
pub fn valid_language(language: &str) -> bool {
    !language.is_empty()
        && language.len() <= 16
        && language
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_engine::VideoSource;

    fn meta() -> VoiceMeta {
        VoiceMeta {
            id: "019a3b4c5d6e7f8091a2".into(),
            name: "Ma voix".into(),
            language: "fr".into(),
            model: cs_engine::ModelId::Omnivoice,
            ref_text: "Bonjour".into(),
            ref_text_source: cs_engine::RefTextSource::Whisper,
            created_unix: 1_795_125_000,
            engine: "omnivoice-0.2.1".into(),
            source: None,
            cleaning: None,
            conditions: None,
            tuning: None,
            reference_level: None,
            output_level: None,
            original: None,
            clone_secs: None,
            original_dropped: false,
        }
    }

    #[test]
    fn voice_mapping() {
        let v = Voice::from(meta());
        assert_eq!(
            v,
            Voice {
                id: "019a3b4c5d6e7f8091a2".into(),
                name: "Ma voix".into(),
                language: "fr".into(),
                model: ModelId::Omnivoice,
                created_at: 1_795_125_000_000,
                source: None,
                cleaning: None,
                tuning: v.tuning.clone(),
                original: None,
                original_dropped: false,
                clone_secs: None,
            }
        );
        // OmniVoice voices tune their speed and volume; untuned, at the
        // defaults.
        assert_eq!(v.tuning.len(), 2);
        assert_eq!(
            (v.tuning[0].key.as_str(), v.tuning[0].value),
            ("speed", 1.0)
        );
        assert_eq!(v.tuning[0].labels["fr"], "Vitesse");
        // Exactly the fields of api.ts, nothing internal (refText, engine).
        let json = serde_json::to_string(&v).unwrap();
        assert!(
            json.starts_with(r#"{"id":"019a3b4c5d6e7f8091a2","name":"Ma voix","language":"fr","model":"omnivoice","createdAt":1795125000000,"source":null,"cleaning":null,"tuning":[{"key":"speed","#),
            "{json}"
        );
        let from_video = Voice::from(VoiceMeta {
            source: Some(
                VideoSource::new(
                    "https://youtu.be/dQw4w9WgXcQ",
                    61.5,
                    72.0,
                    Some("Talk".into()),
                )
                .unwrap()
                .into(),
            ),
            ..meta()
        });
        assert_eq!(
            serde_json::to_value(&from_video).unwrap()["source"],
            serde_json::json!({"kind":"video","url":"https://www.youtube.com/watch?v=dQw4w9WgXcQ",
                "videoId":"dQw4w9WgXcQ","title":"Talk","startSecs":61.5,"endSecs":72.0})
        );
        let z = Voice::from(VoiceMeta {
            model: ModelId::Zonos3Mini,
            ..meta()
        });
        assert!(
            serde_json::to_string(&z)
                .unwrap()
                .contains(r#""model":"zonos3-mini""#)
        );
        let odd = Voice::from(VoiceMeta {
            created_unix: u64::MAX,
            ..meta()
        });
        assert_eq!(odd.created_at, u64::MAX);
    }

    #[test]
    fn reference_source_decodes_like_api_ts() {
        // What `createVoice` and `recloneVoice` send back, as the import gave it.
        let s: ReferenceSource = serde_json::from_str(
            r#"{"kind":"video","url":"https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "videoId":"dQw4w9WgXcQ","title":null,"startSecs":3,"endSecs":13.5}"#,
        )
        .unwrap();
        let ReferenceSource::Video(v) = s else {
            panic!()
        };
        assert_eq!((v.start_secs, v.end_secs, v.title), (3.0, 13.5, None));
        // An absolute path as this OS writes one (the check is the OS's).
        let path = if cfg!(windows) {
            r"C:\\Users\\me\\Music\\a.mp3"
        } else {
            "/Users/me/Music/a.mp3"
        };
        let f: ReferenceSource = serde_json::from_str(&format!(
            r#"{{"kind":"file","path":"{path}","fileName":"a.mp3",
            "sizeBytes":1000,"modifiedMs":1795125000000,"startSecs":0,"endSecs":10}}"#
        ))
        .unwrap();
        let ReferenceSource::File(f) = f.checked().unwrap() else {
            panic!()
        };
        assert_eq!((f.file_name.as_str(), f.size_bytes), ("a.mp3", 1000));
        let none: Option<ReferenceSource> = serde_json::from_str("null").unwrap();
        assert_eq!(none, None);
        for bad in [
            r#"{"kind":"video","url":"x","videoId":"y"}"#,
            r#"{"kind":"podcast","url":"x"}"#,
            r#"{"kind":"file","path":"/a.mp3"}"#,
        ] {
            assert!(
                serde_json::from_str::<ReferenceSource>(bad).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn reference_text_decodes_like_api_ts() {
        let s: ReferenceText =
            serde_json::from_str(r#"{"kind":"script","text":"Il y a 70 ans"}"#).unwrap();
        assert_eq!(
            s,
            ReferenceText::Script {
                text: "Il y a 70 ans".into()
            }
        );
        let t: ReferenceText =
            serde_json::from_str(r#"{"text":"soixante-dix","kind":"transcript"}"#).unwrap();
        assert_eq!(
            t,
            ReferenceText::Transcript {
                text: "soixante-dix".into()
            }
        );
        for bad in [
            r#"{"kind":"whisper","text":"x"}"#,
            r#"{"kind":"script"}"#,
            r#"{"text":"x"}"#,
            r#""x""#,
        ] {
            assert!(serde_json::from_str::<ReferenceText>(bad).is_err(), "{bad}");
        }
        // `createVoice(.., null, model)` for a model that needs no text.
        let none: Option<ReferenceText> = serde_json::from_str("null").unwrap();
        assert_eq!(none, None);
    }

    #[test]
    fn unusable_transcripts_become_empty() {
        for nothing in [
            "",
            "   ",
            "\n\t",
            "...",
            " … ",
            "?!",
            "- -",
            "[BLANK_AUDIO]",
            " (silence) ",
            "[Musique] ...",
        ] {
            assert_eq!(usable_transcript(nothing), "", "{nothing:?}");
        }
        assert_eq!(usable_transcript("  Bonjour.  "), "Bonjour.");
        assert_eq!(usable_transcript("70"), "70");
        assert_eq!(usable_transcript("Ça va ?"), "Ça va ?");
        assert_eq!(usable_transcript("日本語"), "日本語");
        // Words around an annotation keep the whole text untouched.
        assert_eq!(
            usable_transcript("[rires] Bon, on y va."),
            "[rires] Bon, on y va."
        );
    }

    #[test]
    fn language_ids() {
        for ok in ["fr", "en", "zh-cn", "yue", "pt_BR"] {
            assert!(valid_language(ok), "{ok}");
        }
        for bad in ["", "../fr", "fr fr", "a\"b", "abcdefghijklmnopq"] {
            assert!(!valid_language(bad), "{bad}");
        }
    }
}
