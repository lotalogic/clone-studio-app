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

//! Per-voice tuning (`tuning` in `voice.json`): small, reversible changes to
//! how a voice speaks, asked by the user ("ma voix ZONOS est trop lente")
//! through the assistant, an agent or the Voices screen. It never touches
//! the reference audio, the profile or the consent.
//!
//! Every parameter is declared once in [`PARAMS`] (key, labels in the
//! twelve UI languages, range, step, default, the models that support it):
//! the tools, their validation and the UI are made from it. Absent tuning,
//! or a parameter at its default, sends exactly today's request.
//!
//! **speed** (0.8 to 1.25, step 0.05, default 1.0): a factor on the voice's
//! own pace, mapped to each engine's real control:
//! - ZONOS3-Mini: the requested `speaking_rate` condition = the rate
//!   measured on the reference at clone time × factor, clamped to the safe
//!   range (`conditions::RATE_SEND_MIN`..`RATE_SEND_MAX`, outside which the
//!   trials of 2026-11-21 saw words cut, sentence ends cut short and
//!   sentences run on). A voice cloned
//!   before rates were measured has none: its base is then
//!   [`ZONOS_UNMEASURED_RATE`], the rate ZONOS spoke at with the condition
//!   unknown (12.6 to 13.5 B/s in the same trial), so a factor moves it from
//!   where it was. The clamp means a factor below about 0.95 cannot slow such
//!   a voice further; "Edit the excerpt" re-clones it with a measured rate.
//! - OmniVoice: its `speed` argument (`OmniVoice.generate(speed=…)`, "> 1.0
//!   for faster", read in the installed package 0.2.1), which scales the
//!   number of audio tokens it plans for the text: a real pace change, not a
//!   resampling (which would shift the pitch).
//!
//! Expressiveness (ZONOS temperature) is not offered: the only trial varied
//! it once (0.9 chosen by ear over the server's default) and established no
//! safe range.

use serde::{Deserialize, Serialize};

use crate::registry::ModelId;
use crate::zonos::conditions::{RATE_SEND_MAX, RATE_SEND_MIN, ReferenceConditions};

/// The rate ZONOS3-Mini spoke at with `speaking_rate` unknown (bytes per
/// second; trial of 2026-11-21: 12.6 to 13.5), the base for voices without a
/// measured rate.
pub const ZONOS_UNMEASURED_RATE: f64 = 13.0;

/// `tuning` in `voice.json`. `None` fields are at their default.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceTuning {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
    /// dB around the voice's normalised level (`loudness`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<f64>,
}

impl VoiceTuning {
    /// Nothing differs from the defaults: stored as absent.
    pub fn is_default(&self) -> bool {
        self.speed.is_none_or(|s| (s - 1.0).abs() < 1e-9)
            && self.volume.is_none_or(|v| v.abs() < 1e-9)
    }

    /// The volume offset in dB (0 at the default).
    pub fn volume_db(t: Option<&Self>) -> f64 {
        t.and_then(|t| t.volume).unwrap_or(0.0)
    }

    /// `None` when at the defaults (what `voice.json` keeps).
    pub fn normalized(self) -> Option<Self> {
        (!self.is_default()).then_some(self)
    }
}

/// One tunable parameter.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TuningParam {
    pub key: &'static str,
    /// (language, label), the seven UI languages.
    pub labels: &'static [(&'static str, &'static str)],
    /// What it does, in English (tools and help).
    pub help: &'static str,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub default: f64,
}

pub const PARAMS: &[TuningParam] = &[
    TuningParam {
        key: "speed",
        labels: &[
            ("en", "Speed"),
            ("fr", "Vitesse"),
            ("de", "Tempo"),
            ("es", "Velocidad"),
            ("it", "Velocità"),
            ("pt", "Velocidade"),
            ("nl", "Snelheid"),
            ("zh", "语速"),
            ("ja", "話す速さ"),
            ("ko", "말하기 속도"),
            ("ar", "السرعة"),
            ("he", "מהירות"),
        ],
        help: "A factor on the voice's own pace: 1.0 is its natural pace, 1.1 about 10 % faster, \
           0.9 about 10 % slower. One step is 0.05.",
        min: 0.8,
        max: 1.25,
        step: 0.05,
        default: 1.0,
    },
    TuningParam {
        key: "volume",
        labels: &[
            ("en", "Volume"),
            ("fr", "Volume"),
            ("de", "Lautstärke"),
            ("es", "Volumen"),
            ("it", "Volume"),
            ("pt", "Volume"),
            ("nl", "Volume"),
            ("zh", "音量"),
            ("ja", "音量"),
            ("ko", "음량"),
            ("ar", "مستوى الصوت"),
            ("he", "עוצמה"),
        ],
        help: "Decibels around the voice's normalised level (every voice is brought to the same \
           loudness): +3 is a little louder, -3 a little quieter. One step is 1 dB.",
        min: -6.0,
        max: 6.0,
        step: 1.0,
        default: 0.0,
    },
];

/// The parameters `model` supports: speed when its entry declares a
/// speaking-rate control; the volume always (the engine applies it to the
/// output, for every model).
pub fn params_for(model: ModelId) -> Vec<&'static TuningParam> {
    PARAMS
        .iter()
        .filter(|p| match p.key {
            "speed" => model.entry().is_some_and(|m| m.capabilities.speed),
            _ => true,
        })
        .collect()
}

/// Applies a patch (`{"speed": 1.1}`; `null` resets one) to `current` for
/// a voice of `model`: every key known and supported, every value a number
/// in range (rounded to the hundredth), all or nothing.
pub fn apply_patch(
    model: ModelId,
    current: Option<VoiceTuning>,
    patch: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<VoiceTuning>, String> {
    if patch.is_empty() {
        return Err("nothing to change".into());
    }
    let mut t = current.unwrap_or_default();
    let mut errors = Vec::new();
    for (k, v) in patch {
        let Some(p) = PARAMS.iter().find(|p| p.key == k) else {
            errors.push(format!(
                "{k:?} is not a voice setting (known: {})",
                PARAMS.iter().map(|p| p.key).collect::<Vec<_>>().join(", ")
            ));
            continue;
        };
        if !params_for(model).iter().any(|x| x.key == p.key) {
            errors.push(format!("{k} is not available for {}", model.display_name()));
            continue;
        }
        let value = match v {
            serde_json::Value::Null => None,
            serde_json::Value::Number(n) => match n.as_f64() {
                Some(x) if x.is_finite() && x >= p.min - 1e-9 && x <= p.max + 1e-9 => {
                    Some((x * 100.0).round() / 100.0)
                }
                _ => {
                    errors.push(format!("{k} must be between {} and {}", p.min, p.max));
                    continue;
                }
            },
            _ => {
                errors.push(format!("{k} must be a number, or null to reset it"));
                continue;
            }
        };
        match p.key {
            "speed" => t.speed = value,
            "volume" => t.volume = value,
            _ => {}
        }
    }
    if errors.is_empty() {
        Ok(t.normalized())
    } else {
        Err(errors.join("; "))
    }
}

/// ZONOS3-Mini: the conditions a generation sends, the voice's own with the
/// speed applied. Unchanged when the speed is at its default.
pub fn zonos_conditions(
    measured: Option<ReferenceConditions>,
    tuning: Option<&VoiceTuning>,
) -> Option<ReferenceConditions> {
    let Some(factor) = tuning
        .and_then(|t| t.speed)
        .filter(|s| (s - 1.0).abs() > 1e-9)
    else {
        return measured;
    };
    let mut c = measured.unwrap_or_default();
    let base = c
        .speaking_rate
        .filter(|r| r.is_finite())
        .unwrap_or(ZONOS_UNMEASURED_RATE);
    c.speaking_rate = Some((base * factor).clamp(RATE_SEND_MIN, RATE_SEND_MAX));
    Some(c)
}

/// OmniVoice: the `speed` argument, unless the caller set one itself.
pub fn omnivoice_speed(caller: Option<f32>, tuning: Option<&VoiceTuning>) -> Option<f32> {
    caller.or_else(|| {
        tuning
            .and_then(|t| t.speed)
            .filter(|s| (s - 1.0).abs() > 1e-9)
            .map(|s| s as f32)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn patch(v: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        v.as_object().cloned().unwrap()
    }

    #[test]
    fn descriptors_are_complete() {
        for p in PARAMS {
            // The interface languages (`src/i18n/locales.ts`).
            let langs = [
                "en", "fr", "de", "es", "it", "pt", "nl", "zh", "ja", "ko", "ar", "he",
            ];
            assert_eq!(p.labels.len(), langs.len(), "{}", p.key);
            for l in langs {
                assert!(p.labels.iter().any(|(k, _)| *k == l), "{} {l}", p.key);
            }
            assert!(p.min < p.default && p.default < p.max && p.step > 0.0);
        }
        assert_eq!(params_for(ModelId::Zonos3Mini).len(), 2);
        assert_eq!(params_for(ModelId::Omnivoice).len(), 2);
        // The volume for every model, also one without a speed control.
        assert!(
            params_for(ModelId::from_static("kokoro"))
                .iter()
                .any(|p| p.key == "volume")
        );
    }

    #[test]
    fn volume_is_a_tuning_too() {
        let z = ModelId::Zonos3Mini;
        let t = apply_patch(z, None, &patch(json!({"volume": -3})))
            .unwrap()
            .unwrap();
        assert_eq!(VoiceTuning::volume_db(Some(&t)), -3.0);
        assert!(apply_patch(z, None, &patch(json!({"volume": 9}))).is_err());
        assert_eq!(
            apply_patch(z, Some(t), &patch(json!({"volume": 0}))).unwrap(),
            None
        );
    }

    #[test]
    fn patches_are_checked_all_or_nothing() {
        let z = ModelId::Zonos3Mini;
        assert_eq!(
            apply_patch(z, None, &patch(json!({"speed": 1.1}))).unwrap(),
            Some(VoiceTuning {
                speed: Some(1.1),
                volume: None
            })
        );
        // Back to the default, or reset: stored as absent.
        assert_eq!(
            apply_patch(z, None, &patch(json!({"speed": 1.0}))).unwrap(),
            None
        );
        let cur = Some(VoiceTuning {
            speed: Some(1.2),
            volume: None,
        });
        assert_eq!(
            apply_patch(z, cur, &patch(json!({"speed": null}))).unwrap(),
            None
        );
        for bad in [
            json!({"speed": 2.0}),
            json!({"speed": 0.5}),
            json!({"speed": "fast"}),
            json!({"pitch": 1.0}),
            json!({"speed": 1.1, "temperature": 0.5}),
        ] {
            assert!(apply_patch(z, cur, &patch(bad.clone())).is_err(), "{bad}");
        }
        assert!(apply_patch(z, cur, &serde_json::Map::new()).is_err());
        assert_eq!(
            apply_patch(z, None, &patch(json!({"speed": 1.074}))).unwrap(),
            Some(VoiceTuning {
                speed: Some(1.07),
                volume: None
            })
        );
    }

    #[test]
    fn zonos_speed_moves_the_measured_rate_within_the_safe_range() {
        let measured = ReferenceConditions {
            speaking_rate: Some(15.0),
            fmax_hz: Some(15000.0),
            loudness_lufs: None,
        };
        let t = |s: f64| VoiceTuning {
            speed: Some(s),
            volume: None,
        };
        // No tuning, or the default: the voice's conditions as they are.
        assert_eq!(zonos_conditions(Some(measured), None), Some(measured));
        assert_eq!(
            zonos_conditions(Some(measured), Some(&t(1.0))),
            Some(measured)
        );
        assert_eq!(zonos_conditions(None, None), None);
        let c = zonos_conditions(Some(measured), Some(&t(1.1))).unwrap();
        assert!((c.speaking_rate.unwrap() - 16.5).abs() < 1e-9);
        assert_eq!(c.fmax_hz, Some(15000.0), "the rest kept");
        // Clamped to the range the trial found safe.
        let fast = ReferenceConditions {
            speaking_rate: Some(20.0),
            ..Default::default()
        };
        assert_eq!(
            zonos_conditions(Some(fast), Some(&t(1.25)))
                .unwrap()
                .speaking_rate,
            Some(RATE_SEND_MAX)
        );
        // Never measured: from the rate it spoke at unknown.
        let c = zonos_conditions(None, Some(&t(1.2))).unwrap();
        assert!((c.speaking_rate.unwrap() - 15.6).abs() < 1e-9);
        assert_eq!(
            zonos_conditions(None, Some(&t(0.8))).unwrap().speaking_rate,
            Some(RATE_SEND_MIN)
        );
    }

    /// The request ZONOS3-Mini gets: byte for byte the same without tuning
    /// (or at the default), the rate moved with a factor.
    #[test]
    fn zonos_request_bytes() {
        use crate::zonos::server::generate_body;
        const TEXT: &str = "Bonjour, je suis prêt à vous aider.";
        let measured = ReferenceConditions {
            speaking_rate: Some(15.0),
            fmax_hz: None,
            loudness_lufs: Some(-20.0),
        };
        for m in [Some(measured), None] {
            let before = generate_body(TEXT, Some("fr_fr"), b"NPY", m.as_ref()).to_string();
            for t in [
                None,
                Some(VoiceTuning::default()),
                Some(VoiceTuning {
                    speed: Some(1.0),
                    volume: None,
                }),
            ] {
                let now = zonos_conditions(m, t.as_ref());
                assert_eq!(
                    generate_body(TEXT, Some("fr_fr"), b"NPY", now.as_ref()).to_string(),
                    before
                );
            }
        }
        let tuned = zonos_conditions(
            Some(measured),
            Some(&VoiceTuning {
                speed: Some(1.1),
                volume: None,
            }),
        );
        let b = generate_body(TEXT, Some("fr_fr"), b"NPY", tuned.as_ref());
        assert_eq!(b["condition_values"], json!({"speaking_rate": 16.5}));
        assert_eq!(b["temperature"], 0.9, "nothing else changes");
    }

    #[test]
    fn omnivoice_speed_is_its_own_argument() {
        let t = VoiceTuning {
            speed: Some(0.9),
            volume: None,
        };
        assert_eq!(omnivoice_speed(None, Some(&t)), Some(0.9));
        assert_eq!(omnivoice_speed(None, None), None);
        assert_eq!(
            omnivoice_speed(
                None,
                Some(&VoiceTuning {
                    speed: Some(1.0),
                    volume: None
                })
            ),
            None
        );
        assert_eq!(
            omnivoice_speed(Some(1.3), Some(&t)),
            Some(1.3),
            "the caller's wins"
        );
    }

    #[test]
    fn stored_as_camel_case_and_absent_by_default() {
        assert_eq!(
            serde_json::to_value(VoiceTuning {
                speed: Some(1.1),
                volume: None
            })
            .unwrap(),
            json!({"speed": 1.1})
        );
        assert_eq!(
            serde_json::to_value(VoiceTuning::default()).unwrap(),
            json!({})
        );
    }
}
