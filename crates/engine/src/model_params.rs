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

//! Model parameters: what a model lets the user set about how it runs.
//!
//! Each model declares its parameters once, here for the built-in ones and
//! in its `manifest.toml` (`[[parameters]]`) for the others; the settings
//! (`models.params.<modelId>.<key>`), the tools (`describe_models`,
//! `update_model_params`) and the UI are made from the declarations. No
//! model-specific setting or branch lives outside its declaration (the
//! mapping to an engine's own request stays in that engine's code).
//!
//! A model parameter is per model, used everywhere the model speaks
//! (assistant, Generate, exports, previews, voice messages); per-voice tuning
//! (`tuning.rs`) is per voice. Keyed by the model id as a string, so speech
//! to text or language models can declare parameters later through
//! [`declared`] (none do today; the language models' effort and thinking
//! stay settings with their own rules).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::registry::ModelId;

/// A choice's option.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParamOption {
    pub value: String,
    /// Language code → label.
    pub labels: BTreeMap<String, String>,
    #[serde(default)]
    pub help: String,
}

/// The shape of a value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ParamKind {
    Choice { options: Vec<ParamOption> },
    Number { min: f64, max: f64, step: f64 },
    Bool,
}

/// One parameter of a model. (`deny_unknown_fields` cannot be used with
/// the flattened kind.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelParam {
    pub key: String,
    /// Language code → label (the interface languages).
    pub labels: BTreeMap<String, String>,
    /// What it does, in English (tools and help).
    pub help: String,
    #[serde(flatten)]
    pub kind: ParamKind,
    pub default: Value,
    /// It changes the output's level: a voice's output gain is measured
    /// again for another value (`loudness`).
    #[serde(default)]
    pub affects_output: bool,
    /// Its range was tried (false: "not verified").
    #[serde(default)]
    pub verified: bool,
    /// The request field it maps to (default: `key`): a manifest model's
    /// adapter argument, or an audio.cpp request field. For audio.cpp,
    /// `options.<name>` puts it in the request's `options` object: the
    /// server reads only its generic fields (`seed`, `guidance_scale`,
    /// `max_tokens`…) at the top level and silently ignores a family's own
    /// setting there (measured on 0.9.7: Chatterbox's `exaggeration`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arg: Option<String>,
}

/// Values by key.
pub type Values = Map<String, Value>;

/// What `model` declares, in its catalogue entry (`[[parameters]]`).
/// ZONOS3-Mini declares none: its speaker guidance and temperature were
/// chosen by ear and no trial set a safe range. OmniVoice declares its two
/// decoding profiles, which its sidecar maps with [`omnivoice_request`].
pub fn declared(model: ModelId) -> Vec<ModelParam> {
    model
        .entry()
        .map(|m| m.parameters.clone())
        .unwrap_or_default()
}

/// By model id (any kind of model; only voice models declare today).
pub fn declared_by_id(id: &str) -> Vec<ModelParam> {
    ModelId::named(id).map(declared).unwrap_or_default()
}

/// Checks one value against its parameter.
pub fn check(p: &ModelParam, v: &Value) -> Result<Value, String> {
    match (&p.kind, v) {
        (ParamKind::Choice { options }, Value::String(s))
            if options.iter().any(|o| o.value == *s) =>
        {
            Ok(v.clone())
        }
        (ParamKind::Choice { options }, _) => Err(format!(
            "{} must be one of {}",
            p.key,
            options
                .iter()
                .map(|o| o.value.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
        (ParamKind::Number { min, max, step }, Value::Number(n)) => match n.as_f64() {
            Some(x) if x.is_finite() && x >= min - 1e-9 && x <= max + 1e-9 => {
                let snapped = min + ((x - min) / step).round() * step;
                Ok(Value::from(
                    (snapped.clamp(*min, *max) * 1000.0).round() / 1000.0,
                ))
            }
            _ => Err(format!("{} must be between {min} and {max}", p.key)),
        },
        (ParamKind::Number { min, max, .. }, _) => {
            Err(format!("{} must be a number from {min} to {max}", p.key))
        }
        (ParamKind::Bool, Value::Bool(_)) => Ok(v.clone()),
        (ParamKind::Bool, _) => Err(format!("{} must be true or false", p.key)),
    }
}

/// Validates a declaration (manifests, tests): default valid, labels and
/// options present.
pub fn validate(params: &[ModelParam]) -> Result<(), String> {
    let mut seen = std::collections::HashSet::new();
    for p in params {
        if p.key.is_empty() || !p.key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("parameter key {:?}: letters, digits and _", p.key));
        }
        if !seen.insert(p.key.as_str()) {
            return Err(format!("parameter {} declared twice", p.key));
        }
        if !p.labels.contains_key("en") || p.help.trim().is_empty() {
            return Err(format!("parameter {}: an English label and a help", p.key));
        }
        match &p.kind {
            ParamKind::Choice { options } if options.len() < 2 => {
                return Err(format!("parameter {}: at least two options", p.key));
            }
            ParamKind::Number { min, max, step } if !(min < max && *step > 0.0) => {
                return Err(format!("parameter {}: min < max and step > 0", p.key));
            }
            _ => {}
        }
        check(p, &p.default).map_err(|e| format!("default: {e}"))?;
    }
    Ok(())
}

/// Every parameter's value: the stored one when still valid, else its
/// default.
pub fn resolve(params: &[ModelParam], stored: Option<&Values>) -> Values {
    params
        .iter()
        .map(|p| {
            let v = stored
                .and_then(|s| s.get(&p.key))
                .and_then(|v| check(p, v).ok())
                .unwrap_or_else(|| p.default.clone());
            (p.key.clone(), v)
        })
        .collect()
}

/// Applies `patch` (`null` resets a key) to the stored values, all or
/// nothing; what is kept is only what differs from the defaults.
pub fn apply_patch(
    params: &[ModelParam],
    stored: &Values,
    patch: &Values,
) -> Result<Values, String> {
    if patch.is_empty() {
        return Err("nothing to change".into());
    }
    let mut out = stored.clone();
    let mut errors = Vec::new();
    for (k, v) in patch {
        let Some(p) = params.iter().find(|p| p.key == *k) else {
            errors.push(if params.is_empty() {
                format!("{k:?}: this model has no parameters")
            } else {
                format!(
                    "{k:?} is not a parameter of this model (known: {})",
                    params
                        .iter()
                        .map(|p| p.key.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            });
            continue;
        };
        if v.is_null() {
            out.remove(k);
            continue;
        }
        match check(p, v) {
            Ok(v) if v == p.default => {
                out.remove(k);
            }
            Ok(v) => {
                out.insert(k.clone(), v);
            }
            Err(e) => errors.push(e),
        }
    }
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors.join("; "))
    }
}

/// The values of the parameters that change the output's level, as one
/// key (`profile=fast`): a voice's output gain measured with another key
/// is measured again.
pub fn output_key(params: &[ModelParam], values: &Values) -> String {
    let mut parts: Vec<String> = params
        .iter()
        .filter(|p| p.affects_output)
        .map(|p| format!("{}={}", p.key, values.get(&p.key).unwrap_or(&p.default)))
        .collect();
    parts.sort();
    parts.join(";")
}

/// OmniVoice's request from its values: (decoding steps, guidance scale).
/// The engine's code for its own parameter, not a setting elsewhere.
pub fn omnivoice_request(values: &Values) -> (u32, Option<f32>) {
    match values.get("profile").and_then(Value::as_str) {
        Some("normal") => (crate::tts::OMNIVOICE_NORMAL_STEPS, None),
        _ => (10, Some(2.5)),
    }
}

/// A manifest model's adapter arguments from its values (by `arg`).
pub fn adapter_args(params: &[ModelParam], values: &Values) -> Values {
    params
        .iter()
        .map(|p| {
            (
                p.arg.clone().unwrap_or_else(|| p.key.clone()),
                values
                    .get(&p.key)
                    .cloned()
                    .unwrap_or_else(|| p.default.clone()),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn obj(v: Value) -> Values {
        v.as_object().cloned().unwrap()
    }

    #[test]
    fn declarations_are_valid_and_complete() {
        let langs = [
            "en", "fr", "de", "es", "it", "pt", "nl", "zh", "ja", "ko", "ar", "he",
        ];
        for m in ModelId::all() {
            let params = declared(m);
            validate(&params).unwrap_or_else(|e| panic!("{}: {e}", m.as_str()));
            // The built-in entries label theirs in every interface language.
            if !m.kind().removable() {
                for p in &params {
                    for l in langs {
                        assert!(p.labels.contains_key(l), "{} {l}", p.key);
                    }
                }
            }
        }
        assert_eq!(declared(ModelId::Omnivoice)[0].default, json!("fast"));
        assert!(declared(ModelId::Zonos3Mini).is_empty());
        assert!(
            declared_by_id("whisper-large-v3-turbo").is_empty(),
            "no STT parameter yet"
        );
    }

    #[test]
    fn patches_are_all_or_nothing() {
        let p = declared(ModelId::Omnivoice);
        let none = Values::new();
        assert_eq!(
            apply_patch(&p, &none, &obj(json!({"profile": "normal"}))).unwrap(),
            obj(json!({"profile": "normal"}))
        );
        // Back to the default: stored as absent.
        assert!(
            apply_patch(
                &p,
                &obj(json!({"profile": "normal"})),
                &obj(json!({"profile": "fast"}))
            )
            .unwrap()
            .is_empty()
        );
        assert!(
            apply_patch(
                &p,
                &obj(json!({"profile": "normal"})),
                &obj(json!({"profile": null}))
            )
            .unwrap()
            .is_empty()
        );
        for bad in [
            json!({"profile": "slow"}),
            json!({"steps": 32}),
            json!({"profile": "normal", "x": 1}),
            json!({"profile": 16}),
        ] {
            assert!(apply_patch(&p, &none, &obj(bad.clone())).is_err(), "{bad}");
        }
        assert!(apply_patch(&p, &none, &Values::new()).is_err());
        assert!(
            apply_patch(&[], &none, &obj(json!({"x": 1})))
                .unwrap_err()
                .contains("no parameters")
        );
    }

    #[test]
    fn values_resolve_with_defaults_and_map_to_the_request() {
        let p = declared(ModelId::Omnivoice);
        let v = resolve(&p, None);
        assert_eq!(v, obj(json!({"profile": "fast"})));
        assert_eq!(omnivoice_request(&v), (10, Some(2.5)));
        let n = resolve(&p, Some(&obj(json!({"profile": "normal", "stale": 1}))));
        assert_eq!(
            omnivoice_request(&n),
            (crate::tts::OMNIVOICE_NORMAL_STEPS, None)
        );
        // A stored value no longer valid: the default.
        assert_eq!(resolve(&p, Some(&obj(json!({"profile": "x"})))), v);
        assert_eq!(output_key(&p, &n), "profile=\"normal\"");
    }

    #[test]
    fn numbers_and_bools_are_checked() {
        let num = ModelParam {
            key: "exaggeration".into(),
            labels: [("en".to_string(), "Expressiveness".to_string())].into(),
            help: "h".into(),
            kind: ParamKind::Number {
                min: 0.25,
                max: 1.0,
                step: 0.05,
            },
            default: json!(0.5),
            affects_output: false,
            verified: false,
            arg: None,
        };
        assert_eq!(check(&num, &json!(0.74)).unwrap(), json!(0.75));
        assert!(check(&num, &json!(1.5)).is_err());
        assert!(check(&num, &json!("x")).is_err());
        let b = ModelParam {
            kind: ParamKind::Bool,
            default: json!(false),
            ..num.clone()
        };
        assert!(check(&b, &json!(true)).is_ok() && check(&b, &json!(1)).is_err());
        assert!(validate(&[num.clone(), num]).is_err(), "twice");
    }
}

#[cfg(test)]
mod manifest_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_manifest_declares_parameters_and_its_adapter_gets_them() {
        let m = ModelId::from_static("chatterbox-mtl");
        let p = declared(m);
        assert_eq!(
            p.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(),
            ["exaggeration", "cfg_weight"]
        );
        assert!(p.iter().all(|p| !p.verified && p.affects_output));
        // Defaults: exactly the values the adapter used before.
        let v = resolve(&p, None);
        assert_eq!(
            Value::Object(adapter_args(&p, &v)),
            json!({"exaggeration": 0.5, "cfg_weight": 0.5})
        );
        // An unknown key never reaches the adapter.
        let mut stored = Values::new();
        stored.insert("temperature".into(), json!(0.9));
        assert!(apply_patch(&p, &Values::new(), &stored).is_err());
        assert!(!adapter_args(&p, &resolve(&p, Some(&stored))).contains_key("temperature"));
        // Kokoro and Qwen3-TTS declare none (Kokoro's speed is the voice's
        // tuning).
        assert!(declared(ModelId::from_static("kokoro")).is_empty());
    }
}
