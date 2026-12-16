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

//! The voice models the app knows: their ids (`ModelId` in api.ts) and what
//! the UI shows about them (`ModelInfo`). A voice belongs to the model that
//! created it: the profiles are not interchangeable.

use serde::{Deserialize, Serialize};

/// `ModelId` in api.ts: the id of a catalogue entry
/// (`tts_models::entries`), opaque to the code, which reads what it needs
/// from the entry (its engine kind, capabilities, files, facts) rather than
/// branching on the id ("Model catalogue" in AGENTS.md).
///
/// Serialised as its string id: `"omnivoice"`, `"zonos3-mini"`, the id of a
/// shipped manifest, or of a valid user entry. Ids are validated against the
/// catalogue when read: an unknown one is refused, so a voice or a request
/// can only name a model the app knows. Voices saved before models existed
/// have no `model` field and are OmniVoice voices, hence the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ModelId(&'static str);

impl Default for ModelId {
    fn default() -> Self {
        Self::Omnivoice
    }
}

/// The voice languages the app offers (`LanguageId` values of the UI).
pub const APP_LANGUAGES: [&str; 7] = ["fr", "en", "de", "es", "it", "pt", "nl"];

impl Serialize for ModelId {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ModelId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[allow(non_upper_case_globals)]
impl ModelId {
    /// The ids of the two built-in entries, named for the old files that
    /// carry no model (the default), tests and the engine kinds' own
    /// modules: code elsewhere reads the entry instead (`no_model_ids.rs`).
    pub const Omnivoice: ModelId = ModelId("omnivoice");
    pub const Zonos3Mini: ModelId = ModelId("zonos3-mini");

    /// The built-in entries' ids (fakes and tests list them).
    pub const BUILT_IN: [ModelId; 2] = [Self::Omnivoice, Self::Zonos3Mini];

    /// An id written in code (tests, a fake host): not checked against the
    /// catalogue; use [`str::parse`] for anything read.
    pub const fn from_static(id: &'static str) -> ModelId {
        ModelId(id)
    }

    /// Every model, in display order: the catalogue's entries (the built-in
    /// kinds', the shipped manifests, then the user's).
    pub fn all() -> Vec<ModelId> {
        crate::tts_models::entries()
            .into_iter()
            .map(|m| ModelId(m.id.as_str()))
            .collect()
    }

    /// Its catalogue entry.
    pub fn entry(self) -> Option<&'static crate::tts_models::Manifest> {
        crate::tts_models::entry(self.0)
    }

    /// The engine kind that runs it.
    pub fn kind(self) -> crate::tts_models::EngineKind {
        self.entry().map(|m| m.engine).unwrap_or_default()
    }

    /// The model run by `kind`, for a kind that runs one entry (the
    /// built-in kinds).
    pub fn of_kind(kind: crate::tts_models::EngineKind) -> Option<ModelId> {
        crate::tts_models::entries()
            .into_iter()
            .find(|m| m.engine == kind)
            .map(|m| ModelId(m.id.as_str()))
    }

    /// The entry of a model run by the generic Python host.
    pub fn manifest(self) -> Option<&'static crate::tts_models::Manifest> {
        crate::tts_models::manifest(self.0)
    }

    /// A spoken or displayed model name. Persisted ids still use strict FromStr.
    /// A family name is usable only when it identifies one supported variant.
    pub fn named(name: &str) -> Option<Self> {
        let name = name.trim();
        if let Ok(id) = name.parse() {
            return Some(id);
        }
        fn key(value: &str) -> String {
            value
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .map(|c| c.to_ascii_lowercase())
                .collect()
        }
        let wanted = key(name);
        if wanted.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || " -_./".contains(c))
        {
            return None;
        }
        let mut matches = Self::all().into_iter().filter(|id| {
            let label = id.display_name();
            key(label) == wanted
                || key(id.as_str()) == wanted
                || id.entry().is_some_and(|m| {
                    label
                        .split_whitespace()
                        .next()
                        .is_some_and(|family| key(family) == wanted)
                        || m.files.iter().any(|file| {
                            file.repo
                                .as_deref()
                                .is_some_and(|repo| repo.eq_ignore_ascii_case(name))
                        })
                        // The upstream checkpoint a converted file was
                        // made from ("Qwen/Qwen3-TTS-12Hz-0.6B-Base").
                        || m.upstream.iter().any(|u| {
                            u.strip_prefix("https://huggingface.co/")
                                .is_some_and(|repo| repo.eq_ignore_ascii_case(name))
                        })
                })
        });
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }

    pub fn as_str(self) -> &'static str {
        self.0
    }

    /// The id of a model this version no longer ships
    /// ([`crate::tts_models::RETIRED`]), for a record that only names it: it
    /// has no entry, so nothing can run it.
    pub fn retired(id: &str) -> Option<ModelId> {
        crate::tts_models::RETIRED
            .iter()
            .find(|r| **r == id && crate::tts_models::entry(id).is_none())
            .map(|r| ModelId(r))
    }

    /// Product name, not translated.
    pub fn display_name(self) -> &'static str {
        self.entry().map_or("?", |m| m.name.as_str())
    }

    /// SPDX id of the weights' licence (the model card's).
    pub fn license(self) -> &'static str {
        self.entry().map_or("", |m| m.license.weights.as_str())
    }

    pub fn commercial_use(self) -> bool {
        self.entry().is_some_and(|m| m.license.commercial_use)
    }

    /// Whether it builds voices from a reference recording (Kokoro does
    /// not: its voices are its presets).
    pub fn clones(self) -> bool {
        self.entry().is_some_and(|m| m.capabilities.clones)
    }

    /// Like OmniVoice in the memory rule: never in memory next to the
    /// local language model.
    pub fn heavy(self) -> bool {
        self.entry()
            .is_some_and(|m| m.residency == crate::tts_models::ResidencyClass::LikeOmnivoice)
    }

    /// The model continues from its reference (prompt continuation: the
    /// reference's audio and transcript come first, the new text follows):
    /// the reference must end at a pause (`reference_edges`). An entry
    /// declares it (`continues_from_reference`, else as `needs_transcript`).
    pub fn continues_from_reference(self) -> bool {
        self.entry().is_some_and(|m| m.continues_from_reference())
    }

    /// Whether cloning uses the text of the reference take (ZONOS3-Mini
    /// clones from a speaker embedding, which needs only the audio).
    pub fn needs_transcript(self) -> bool {
        self.entry()
            .is_some_and(|m| m.capabilities.needs_transcript)
    }

    /// It designs ready-made voices from a description.
    pub fn designs_voices(self) -> bool {
        self.entry().is_some_and(|m| m.designs_voices)
    }

    /// The app languages this model speaks, in [`APP_LANGUAGES`] order.
    pub fn languages(self) -> Vec<&'static str> {
        APP_LANGUAGES
            .into_iter()
            .filter(|l| self.speaks(l))
            .collect()
    }

    pub fn speaks(self, language: &str) -> bool {
        self.entry().is_some_and(|m| m.speaks(language))
    }

    /// Bytes of a full install, for display: its files (or snapshot), its
    /// environment's estimate, and its kind's runtime.
    pub fn install_bytes(self) -> u64 {
        self.entry().map_or(0, |m| m.install_bytes())
    }

    /// Memory while loaded, with its source (see `facts.rs`).
    pub fn memory(self) -> crate::facts::MemoryNeed {
        self.entry()
            .map_or(crate::facts::MemoryNeed::Unknown, |m| m.memory_need())
    }

    /// File name of a voice profile made by this model, inside the voice's
    /// folder.
    pub fn profile_file(self) -> &'static str {
        self.entry()
            .map_or("voice.bin", |m| m.profile_file.as_str())
    }

    /// Stored as `engine` in `voice.json`, for diagnostics.
    pub(crate) fn engine_tag(self) -> &'static str {
        self.entry().map_or("", |m| m.engine_tag.as_str())
    }
}

impl std::fmt::Display for ModelId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for ModelId {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        crate::tts_models::entry(s)
            .map(|m| ModelId(m.id.as_str()))
            .ok_or_else(|| format!("unknown model {s:?}"))
    }
}

/// `ModelInfo` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: ModelId,
    pub name: String,
    /// The program that runs it (from its engine kind).
    #[serde(default)]
    pub runtime: crate::runtimes::RuntimeId,
    pub installed: bool,
    pub install_bytes: u64,
    /// The part of `install_bytes` that is its runtime (an estimate,
    /// counted whether or not it is in place: the window takes what the
    /// runtime's row still downloads instead).
    #[serde(default)]
    pub runtime_bytes: u64,
    pub commercial_use: bool,
    pub license: String,
    pub needs_transcript: bool,
    pub languages: Vec<String>,
    /// Builds voices from a reference recording (false: presets only).
    pub clones: bool,
    /// How many ready-made voices it offers.
    pub preset_count: usize,
    /// One English sentence from the entry (the UI has its own,
    /// translated, for some models).
    pub description: Option<String>,
    /// A manifest model, which the user can remove.
    pub removable: bool,
    /// It can make a voice from a written description: where that is
    /// stated, whether a trial of ours checked it, whether the app offers
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_design: Option<crate::tts_models::VoiceDesign>,
    /// What the user may set (`model_params`), and the values in use.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<crate::model_params::ModelParam>,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub parameter_values: crate::model_params::Values,
    /// A model with one component per language: the languages installed
    /// (empty otherwise, or when not installed).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages_installed: Vec<String>,
    /// Some of its files are gated on Hugging Face: the terms and the page
    /// where they are accepted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<crate::tts_models::Gate>,
    /// It clones, but its cloning parts are gated and not installed: a
    /// Hugging Face token is needed (presets work without).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cloning_needs_token: bool,
    /// A model split by language: the languages the next install takes
    /// (installed ones, plus the assistant's and the interface's).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub install_languages: Vec<String>,
    /// The next install takes its cloning parts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub install_cloning: bool,
    /// Offered by the first-run wizard as a first voice model.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first_run: bool,
    /// Offered by the first-run wizard in its list of other models.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first_run_others: bool,
    /// An entry of the user's catalogue (`catalogue.rs`), not shipped.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub user_entry: bool,
    /// Whether it can clone now, and if not what is missing (from what the
    /// entry declares and what is installed). Set by `Engine::list_models`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloning: Option<CloneState>,
    /// It does not fit this computer's memory now (`hardware::too_large`).
    /// Set by `Engine::list_models`; a warning, never a refusal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub too_large: Option<crate::hardware::TooLarge>,
    /// How it would run on this computer (`hardware::support`): the
    /// graphics backend, or the processor only, or no runtime for the
    /// platform. Set by `Engine::list_models`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support: Option<crate::hardware::Support>,
}

/// Can a model clone now? Derived from the catalogue entry (its cloning
/// capability, its gated components) and what is installed: never from
/// the model's id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "state")]
pub enum CloneState {
    /// Installed with what cloning needs.
    Ready,
    /// `component` is to be installed (`bytes` to download): the whole
    /// model, or the cloning parts of an installed one.
    #[serde(rename_all = "camelCase")]
    NeedsInstall { component: Component, bytes: u64 },
    /// Its cloning parts are gated on Hugging Face and no token is set:
    /// `page` is where the terms are accepted; `bytes` what installing
    /// them downloads once the token is there.
    NeedsToken { page: String, bytes: u64 },
    /// The Hub refused the token for them (terms not accepted on `page`,
    /// or a token it does not take).
    NeedsTerms { page: String },
    /// It does not clone (ready-made voices only).
    NotSupported,
}

/// What a [`CloneState::NeedsInstall`] installs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Component {
    /// The model itself (not installed).
    Model,
    /// The cloning parts of a model installed without them.
    Cloning,
}

/// The facts [`CloneState::of`] decides from.
#[derive(Debug, Clone, Default)]
pub struct CloneFacts {
    /// The entry declares a cloning capability.
    pub declared: bool,
    /// The model is installed.
    pub installed: bool,
    /// What cloning needs is installed.
    pub cloning_installed: bool,
    /// Its cloning parts are gated (need a Hugging Face token).
    pub gated: bool,
    /// A Hugging Face token is set.
    pub token: bool,
    /// The Hub refused the token for them at the last install.
    pub refused: bool,
    /// What installing what cloning needs downloads.
    pub bytes: u64,
    /// Where the gate's terms are accepted.
    pub page: String,
}

impl CloneState {
    pub fn of(f: CloneFacts) -> Self {
        if !f.declared {
            Self::NotSupported
        } else if f.installed && f.cloning_installed {
            Self::Ready
        } else if f.gated && !f.token {
            Self::NeedsToken {
                page: f.page,
                bytes: f.bytes,
            }
        } else if f.gated && f.refused {
            Self::NeedsTerms { page: f.page }
        } else {
            Self::NeedsInstall {
                component: if f.installed {
                    Component::Cloning
                } else {
                    Component::Model
                },
                bytes: f.bytes,
            }
        }
    }

    pub fn ready(&self) -> bool {
        *self == Self::Ready
    }
}

impl ModelInfo {
    pub fn new(id: ModelId, installed: bool) -> Self {
        Self {
            id,
            name: id.display_name().to_string(),
            runtime: crate::runtimes::RuntimeId::of_kind(id.kind()),
            installed,
            install_bytes: id.install_bytes(),
            runtime_bytes: id.kind().runtime_bytes(),
            commercial_use: id.commercial_use(),
            license: id.license().to_string(),
            needs_transcript: id.needs_transcript(),
            languages: id.languages().into_iter().map(String::from).collect(),
            clones: id.clones(),
            preset_count: id.entry().map_or(0, |m| m.presets.len()),
            description: id.entry().map(|m| m.description.clone()),
            removable: id.kind().removable(),
            voice_design: id.entry().and_then(|m| m.design()),
            parameters: crate::model_params::declared(id),
            parameter_values: crate::model_params::resolve(
                &crate::model_params::declared(id),
                None,
            ),
            languages_installed: Vec::new(),
            install_languages: Vec::new(),
            install_cloning: false,
            gate: id.entry().and_then(|m| m.gate.clone()),
            cloning_needs_token: false,
            first_run: id.entry().is_some_and(|m| m.first_run),
            first_run_others: id.entry().is_some_and(|m| m.first_run_others),
            // Only a user entry names an adapter (a shipped one has its own).
            user_entry: id.entry().is_some_and(|m| m.adapter.is_some()),
            cloning: None,
            too_large: None,
            support: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ids_serialise_like_api_ts() {
        for (id, s) in [
            (ModelId::Omnivoice, "omnivoice"),
            (ModelId::Zonos3Mini, "zonos3-mini"),
        ] {
            assert_eq!(serde_json::to_value(id).unwrap(), json!(s));
            assert_eq!(serde_json::from_value::<ModelId>(json!(s)).unwrap(), id);
            assert_eq!(s.parse::<ModelId>().unwrap(), id);
            assert_eq!(id.to_string(), s);
        }
        assert!("zonos".parse::<ModelId>().is_err());
        // Manifest ids round-trip as plain strings, unknown ones are refused.
        let k: ModelId = serde_json::from_value(json!("kokoro")).unwrap();
        assert_eq!(k, ModelId::from_static("kokoro"));
        assert_eq!(serde_json::to_value(k).unwrap(), json!("kokoro"));
        assert!(serde_json::from_value::<ModelId>(json!("chatterbox")).is_err());
        assert_eq!(
            ModelId::all().len(),
            crate::tts_models::BUILT_IN.len() + crate::tts_models::SHIPPED.len()
        );
        assert!(serde_json::from_value::<ModelId>(json!("Zonos3Mini")).is_err());
    }

    #[test]
    fn old_files_read_the_same_ids() {
        #[derive(Deserialize)]
        struct V {
            #[serde(default)]
            model: ModelId,
        }
        let read = |j: serde_json::Value| serde_json::from_value::<V>(j).map(|v| v.model);
        // A voice.json from before models existed: an OmniVoice voice.
        assert_eq!(read(json!({})).unwrap(), ModelId::Omnivoice);
        for s in ["omnivoice", "zonos3-mini", "kokoro", "pocket-tts"] {
            let m = read(json!({ "model": s })).unwrap();
            assert_eq!(m.as_str(), s);
            assert!(m.entry().is_some());
        }
        assert!(read(json!({"model": "not-a-model"})).is_err());
    }

    #[test]
    fn info_serialises_like_api_ts() {
        let v = serde_json::to_value(ModelInfo::new(ModelId::Zonos3Mini, false)).unwrap();
        assert_eq!(
            v,
            json!({
                "id": "zonos3-mini",
                "name": "ZONOS3-Mini",
                "runtime": "zonos-server",
                "installed": false,
                "installBytes": 663_150_624u64 + 452_325_440 + 45_385_728
                    + crate::zonos::RUNTIME_BYTES_ESTIMATE,
                "runtimeBytes": crate::zonos::RUNTIME_BYTES_ESTIMATE,
                "commercialUse": true,
                "license": "Apache-2.0",
                "needsTranscript": false,
                "languages": ["fr", "en", "de", "es", "it", "pt", "nl"],
                "clones": true,
                "presetCount": 0,
                "description": ModelId::Zonos3Mini.entry().unwrap().description,
                "removable": false,
            })
        );
        let o = ModelInfo::new(ModelId::Omnivoice, true);
        assert!(!o.commercial_use && o.needs_transcript && o.installed);
        assert_eq!(o.license, "CC-BY-NC-4.0");
        assert_eq!(o.languages.len(), 7);
    }

    #[test]
    fn cloning_states_come_from_the_declared_facts() {
        let page = || "https://huggingface.co/kyutai/pocket-tts".to_string();
        let f = |installed, cloning_installed, token, refused| CloneFacts {
            declared: true,
            installed,
            cloning_installed,
            gated: true,
            token,
            refused,
            bytes: 219,
            page: page(),
        };
        assert_eq!(
            CloneState::of(f(true, true, false, false)),
            CloneState::Ready
        );
        assert_eq!(
            CloneState::of(f(true, false, false, false)),
            CloneState::NeedsToken {
                page: page(),
                bytes: 219
            }
        );
        assert_eq!(
            CloneState::of(f(true, false, true, true)),
            CloneState::NeedsTerms { page: page() }
        );
        assert_eq!(
            CloneState::of(f(true, false, true, false)),
            CloneState::NeedsInstall {
                component: Component::Cloning,
                bytes: 219
            }
        );
        assert_eq!(
            CloneState::of(f(false, false, true, false)),
            CloneState::NeedsInstall {
                component: Component::Model,
                bytes: 219
            }
        );
        // Not gated: no token needed.
        let open = CloneFacts {
            gated: false,
            ..f(false, false, false, false)
        };
        assert_eq!(
            CloneState::of(open),
            CloneState::NeedsInstall {
                component: Component::Model,
                bytes: 219
            }
        );
        assert_eq!(
            CloneState::of(CloneFacts::default()),
            CloneState::NotSupported
        );
        assert_eq!(
            serde_json::to_value(CloneState::of(f(true, false, false, false))).unwrap(),
            json!({"state": "needs-token", "page": page(), "bytes": 219})
        );
        assert_eq!(
            serde_json::to_value(CloneState::of(f(true, false, true, false))).unwrap(),
            json!({"state": "needs-install", "component": "cloning", "bytes": 219})
        );
    }

    #[test]
    fn languages_and_profiles() {
        assert!(ModelId::Zonos3Mini.speaks("nl"));
        assert!(!ModelId::Zonos3Mini.speaks("xx"));
        assert!(ModelId::Omnivoice.speaks("ja"));
        assert_ne!(
            ModelId::Omnivoice.profile_file(),
            ModelId::Zonos3Mini.profile_file()
        );
    }
}
