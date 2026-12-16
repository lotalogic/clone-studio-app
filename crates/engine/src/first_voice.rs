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

//! The first voice of a fresh installation: on a machine with no voice
//! model, which model to install and which ready-made voices to offer, for
//! which language. One replaceable policy ([`FirstVoicePolicy`]) per
//! candidate: ZONOS3-Mini and the default voices shipped with the app
//! ([`ZonosDefaultVoices`], [`default_voices`], `default_voices.rs`: a
//! woman and a man per language, `source.kind: "default"` with a credit
//! line), and every catalogue entry marked `first_run` or
//! `first_run_others` ([`ManifestPresets`], its presets with their
//! licences). The default is [`policy`] / [`policy_for`], chosen by the
//! rules of `tts-models/first-voice.json` from the wizard's language and
//! this machine ([`crate::first_voice_rules`]): Qwen3-TTS where a graphics
//! card holds it and it has voices of the language, ZONOS3-Mini
//! otherwise. The smallest of the main list that needs no token (Kokoro)
//! is [`fallback`], offered by the install page when the default cannot be
//! installed. The first-run voice step (cs-server `owner_voice`), the
//! install page and the setup's install plan only read these.
//!
//! An installation that already has a voice model or a voice is never
//! changed by it ([`needs_first_voice`]).

use crate::error::{EngineError, Result};
use crate::registry::{ModelId, ModelInfo};
use crate::voices::VoiceMeta;
use crate::{Engine, ReferenceSource};
use async_trait::async_trait;
use std::path::PathBuf;

/// A ready-made voice the policy offers.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadyVoiceSpec {
    /// The policy's own key ("kokoro:ff_siwis").
    pub key: String,
    pub label: String,
    pub language: String,
    pub gender: Option<String>,
    /// A credit line to show with it, when its licence asks for one.
    pub credit: Option<String>,
    /// Set when the voice is usable with limits: why (English, from its
    /// trial). Dutch default voices.
    pub limits: Option<String>,
    /// The voice's own licence (SPDX, or "unknown"), when declared.
    pub licence: Option<String>,
    /// Upstream's default voice for its language: preselected.
    pub default: bool,
}

#[async_trait]
pub trait FirstVoicePolicy: Send + Sync {
    /// The model installed on a machine with no voice model.
    fn model(&self) -> ModelId;
    /// The ready-made voices on offer once [`model`](Self::model) is
    /// installed, in no particular order.
    fn voices(&self) -> Vec<ReadyVoiceSpec>;
    /// The voice given to the assistant right after the install, for the
    /// OS language: one of that language, else English.
    fn default_for(&self, language: &str) -> Option<String> {
        let v = self.voices();
        let lang = language.split(['-', '_']).next().unwrap_or("");
        let of = |l: &str| {
            v.iter()
                .find(|x| x.language == l && x.default)
                .or_else(|| v.iter().find(|x| x.language == l))
        };
        of(lang).or_else(|| of("en")).map(|x| x.key.clone())
    }
    /// One sentence about the offer (where more voices come from).
    fn note(&self, lang: cs_lang::Lang) -> Option<String>;
    /// Its sample, generated the first time and cached. Returns the WAV.
    async fn preview(&self, engine: &Engine, key: &str) -> Result<PathBuf>;
    /// `line` said with it before it is adopted (the choice still open),
    /// cached. Returns the WAV.
    async fn say(&self, engine: &Engine, key: &str, line: &str) -> Result<PathBuf>;
    /// Adds it as a voice of the user's (once: an existing one is reused).
    async fn adopt(&self, engine: &Engine, key: &str) -> Result<VoiceMeta>;
    /// `voice` is this offer's `key`.
    fn is(&self, voice: &VoiceMeta, key: &str) -> bool;
}

/// A catalogue model marked `first_run` and its presets (Kokoro's 54, one
/// of them French; Pocket TTS's 27 per language, each with its licence).
/// Keys are `<model id>:<preset id>` ("kokoro:ff_siwis").
pub struct ManifestPresets {
    model: ModelId,
}

impl ManifestPresets {
    fn preset_of<'a>(&self, key: &'a str) -> Result<&'a str> {
        key.strip_prefix(self.model.as_str())
            .and_then(|k| k.strip_prefix(':'))
            .ok_or_else(|| EngineError::UnknownPreset(self.model, key.to_string()))
    }
}

#[async_trait]
impl FirstVoicePolicy for ManifestPresets {
    fn model(&self) -> ModelId {
        self.model
    }

    fn voices(&self) -> Vec<ReadyVoiceSpec> {
        self.model
            .entry()
            .map(|m| {
                m.presets
                    .iter()
                    .map(|p| ReadyVoiceSpec {
                        key: format!("{}:{}", m.id, p.id),
                        label: p.name.clone(),
                        language: p.language.clone(),
                        gender: p.gender.clone(),
                        credit: p.credit.clone(),
                        limits: None,
                        licence: p.licence.clone(),
                        // A voice made from a free recording (cloned from
                        // a shipped one, or its profile computed ahead):
                        // the woman first, as the default voices.
                        default: p.language_default
                            || ((p.reference.is_some() || p.profile.is_some())
                                && p.gender.as_deref() == Some("female")),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn note(&self, lang: cs_lang::Lang) -> Option<String> {
        let m = self.model.entry()?;
        // A model that does not clone says where more voices come from.
        Some(if m.capabilities.clones {
            cs_lang::tr!(lang, first_voice::PRESETS_NOTE, model = m.name)
        } else {
            cs_lang::tr!(lang, first_voice::KOKORO_NOTE)
        })
    }

    async fn preview(&self, engine: &Engine, key: &str) -> Result<PathBuf> {
        engine
            .preview_preset(self.model, self.preset_of(key)?, None, &|_| {})
            .await
    }

    async fn say(&self, engine: &Engine, key: &str, line: &str) -> Result<PathBuf> {
        engine
            .say_with_preset(self.model, self.preset_of(key)?, line, &|_| {})
            .await
    }

    async fn adopt(&self, engine: &Engine, key: &str) -> Result<VoiceMeta> {
        if let Some(v) = engine
            .list_voices()
            .await
            .into_iter()
            .find(|v| self.is(v, key))
        {
            return Ok(v);
        }
        engine
            .add_preset_voice(self.model, self.preset_of(key)?, None, None)
            .await
    }

    fn is(&self, voice: &VoiceMeta, key: &str) -> bool {
        matches!(&voice.source, Some(ReferenceSource::Preset(p))
            if p.model == self.model.as_str() && Some(p.preset.as_str()) == self.preset_of(key).ok())
    }
}

/// ZONOS3-Mini (`light`: next to the local language model, spoken sentence
/// by sentence) and the default voices shipped with the app: a woman and a
/// man per language (none yet for Arabic and Hebrew: English is offered),
/// the woman first (the default given to the assistant).
pub struct ZonosDefaultVoices;

#[async_trait]
impl FirstVoicePolicy for ZonosDefaultVoices {
    /// The entry the default voices are made for (`default_voices = true`).
    fn model(&self) -> ModelId {
        ModelId::all()
            .into_iter()
            .find(|m| m.entry().is_some_and(|e| e.default_voices))
            .unwrap_or_default()
    }

    fn voices(&self) -> Vec<ReadyVoiceSpec> {
        crate::default_voices::all()
            .iter()
            .map(|v| ReadyVoiceSpec {
                key: v.id.clone(),
                label: v.name.clone(),
                language: v.language.clone(),
                gender: Some(v.gender.clone()),
                credit: Some(v.source.attribution.clone()),
                limits: (v.status == crate::default_voices::Status::Limited)
                    .then(|| v.status_note.clone().unwrap_or_default()),
                licence: Some(v.source.licence.clone()),
                default: v.gender == "female",
            })
            .collect()
    }

    fn note(&self, lang: cs_lang::Lang) -> Option<String> {
        Some(cs_lang::tr!(lang, first_voice::ZONOS_NOTE))
    }

    async fn preview(&self, engine: &Engine, key: &str) -> Result<PathBuf> {
        engine.preview_default_voice(key, &|_| {}).await
    }

    async fn say(&self, engine: &Engine, key: &str, line: &str) -> Result<PathBuf> {
        engine.say_with_default_voice(key, line, &|_| {}).await
    }

    async fn adopt(&self, engine: &Engine, key: &str) -> Result<VoiceMeta> {
        engine.add_default_voice(key, None).await
    }

    fn is(&self, voice: &VoiceMeta, key: &str) -> bool {
        matches!(&voice.source, Some(ReferenceSource::Default(d)) if d.id == key)
    }
}

/// The entry the app ships default voices for (ZONOS3-Mini), whatever the
/// machine: what the default voices' own features (their languages, the
/// voice proposed when the language changes) read.
pub fn default_voices() -> &'static dyn FirstVoicePolicy {
    &ZonosDefaultVoices
}

/// The model a fresh installation gets on this machine when the language
/// is not known: [`policy_on`] here.
pub fn policy() -> &'static dyn FirstVoicePolicy {
    let (hw, on) = crate::hardware::here();
    policy_on(hw, on, None)
}

/// [`policy`] for a wizard shown in `language` (a locale: its region is
/// ignored).
pub fn policy_for(language: &str) -> &'static dyn FirstVoicePolicy {
    let (hw, on) = crate::hardware::here();
    policy_on(hw, on, Some(language))
}

/// The default first voice model on `hw` and `on` for `language` (`None`:
/// unknown): the first of the shipped rules that holds
/// ([`crate::first_voice_rules`], `tts-models/first-voice.json`), else
/// [`default_voices`].
pub fn policy_on(
    hw: &crate::hardware::Hardware,
    on: &crate::hardware::Platform,
    language: Option<&str>,
) -> &'static dyn FirstVoicePolicy {
    crate::first_voice_rules::shipped()
        .choose(hw, on, language)
        .and_then(candidate)
        .unwrap_or(default_voices())
}

/// The candidate of `model`, without [`policy`] (which reads this).
fn candidate(model: ModelId) -> Option<&'static dyn FirstVoicePolicy> {
    if model == default_voices().model() {
        return Some(default_voices());
    }
    MANIFEST_CANDIDATES
        .iter()
        .find(|p| p.model == model)
        .map(|p| p as &'static dyn FirstVoicePolicy)
}

/// The catalogue's first-run candidates, in its order.
static MANIFEST_CANDIDATES: std::sync::LazyLock<Vec<ManifestPresets>> =
    std::sync::LazyLock::new(|| {
        // Any engine kind: what makes a candidate is declared by the entry.
        crate::tts_models::entries()
            .into_iter()
            .filter(|m| (m.first_run || m.first_run_others) && !m.presets.is_empty())
            .map(|m| ManifestPresets {
                model: ModelId::from_static(m.id.as_str()),
            })
            .collect()
    });

/// `model` is offered in the wizard's list of other models (not as a line
/// of its own), where it speaks the wizard's language.
pub fn among_others(model: ModelId) -> bool {
    model.entry().is_some_and(|m| m.first_run_others)
}

/// The candidates the wizard offers for `language` (a locale: its region
/// is ignored): every one of the main list, and of the others those that
/// speak it.
pub fn candidates_for(language: &str) -> Vec<&'static dyn FirstVoicePolicy> {
    let lang = language.split(['-', '_']).next().unwrap_or("");
    candidates()
        .into_iter()
        .filter(|p| !among_others(p.model()) || p.model().speaks(lang))
        .collect()
}

/// Every model the first-run wizard may install first: [`policy`], then
/// [`default_voices`] when it is not the policy, then the catalogue's
/// `first_run` and `first_run_others` entries in its order.
pub fn candidates() -> Vec<&'static dyn FirstVoicePolicy> {
    candidates_after(policy())
}

/// [`candidates`] with `first` (one of them) first.
pub fn candidates_after(
    first: &'static dyn FirstVoicePolicy,
) -> Vec<&'static dyn FirstVoicePolicy> {
    std::iter::once(first)
        .chain(std::iter::once(default_voices()))
        .chain(
            MANIFEST_CANDIDATES
                .iter()
                .map(|p| p as &'static dyn FirstVoicePolicy),
        )
        .fold(Vec::new(), |mut out, p| {
            if !out
                .iter()
                .any(|q: &&dyn FirstVoicePolicy| q.model() == p.model())
            {
                out.push(p);
            }
            out
        })
}

/// The alternative the install page offers when [`policy`]'s model cannot
/// be installed (a runtime missing or a failed download), so a first run is never
/// stuck: among the catalogue's candidates that need no token, the smallest
/// to install (the quickest way out of a failed install, and the one most
/// machines hold).
pub fn fallback() -> &'static dyn FirstVoicePolicy {
    MANIFEST_CANDIDATES
        .iter()
        // Of the main list only: the others are a deliberate choice.
        .filter(|p| p.model.entry().is_some_and(|m| m.first_run && !m.gated()))
        .min_by_key(|p| p.model.install_bytes())
        .map_or(default_voices(), |p| p as &'static dyn FirstVoicePolicy)
}

/// The policy of a model the setup may install: one of [`candidates`].
pub fn for_model(model: ModelId) -> Option<&'static dyn FirstVoicePolicy> {
    candidates().into_iter().find(|p| p.model() == model)
}

/// The candidate one of whose voices is `key`.
pub fn for_key(key: &str) -> Option<&'static dyn FirstVoicePolicy> {
    candidates()
        .into_iter()
        .find(|p| p.voices().iter().any(|v| v.key == key))
}

/// The policy whose voices to offer now: [`policy`] when its model is
/// installed or none is, else the first candidate installed (a first run
/// that installed Kokoro or Pocket TTS instead).
pub async fn active(engine: &Engine) -> &'static dyn FirstVoicePolicy {
    if engine.model_installed(policy().model()).await {
        return policy();
    }
    for p in candidates() {
        if engine.model_installed(p.model()).await {
            return p;
        }
    }
    policy()
}

/// A machine that needs its first voice: no voice model installed and no
/// voice at all. Anything else is an existing installation and is left as
/// it is.
pub fn needs_first_voice(models: &[ModelInfo], voices: &[VoiceMeta]) -> bool {
    voices.is_empty() && !models.iter().any(|m| m.installed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(v: &[&'static dyn FirstVoicePolicy]) -> Vec<&'static str> {
        v.iter().map(|p| p.model().as_str()).collect()
    }

    /// The wizard's other models: every one has voices ready, is offered
    /// only in a language it speaks, and is never the way out of a failed
    /// install.
    #[test]
    fn the_others_follow_the_wizard_language() {
        let others: Vec<_> = candidates()
            .into_iter()
            .filter(|p| among_others(p.model()))
            .collect();
        for id in [
            "ming-3.0-tts-0.5b",
            "breeze-tts-2",
            "fish-audio-s2-pro",
            "magpie-tts-357m",
            "phonon-31m-en",
        ] {
            assert!(ids(&others).contains(&id), "{id}");
        }
        for p in &others {
            assert!(!p.voices().is_empty(), "{}", p.model().as_str());
            assert!(!among_others(fallback().model()));
        }
        let (fr, en, ja) = (
            ids(&candidates_for("fr-FR")),
            ids(&candidates_for("en")),
            ids(&candidates_for("ja")),
        );
        // English-only entries are not offered to a French wizard.
        assert!(fr.contains(&"ming-3.0-tts-0.5b") && fr.contains(&"magpie-tts-357m"));
        assert!(!fr.contains(&"breeze-tts-2") && !fr.contains(&"phonon-31m-en"));
        assert!(en.contains(&"breeze-tts-2") && en.contains(&"phonon-31m-en"));
        assert!(!ja.contains(&"magpie-tts-357m") && !ja.contains(&"phonon-31m-en"));
        // The main list does not depend on the language.
        let main = |v: &[&'static str]| -> Vec<&'static str> {
            v.iter()
                .copied()
                .filter(|id| !others.iter().any(|p| p.model().as_str() == *id))
                .collect()
        };
        assert_eq!(main(&fr), main(&ja));
        assert_eq!(main(&fr)[0], policy().model().as_str());
    }

    /// A cloning entry's ready-made voices are shipped recordings: a woman
    /// and a man per language, the woman by default, each credited.
    #[test]
    fn reference_presets_offer_a_credited_pair() {
        for (id, langs) in [
            (
                "ming-3.0-tts-0.5b",
                vec!["fr", "en", "de", "es", "ja", "ko", "zh"],
            ),
            ("breeze-tts-2", vec!["en", "zh"]),
            (
                "fish-audio-s2-pro",
                vec!["fr", "en", "de", "es", "ja", "ko", "pt", "zh"],
            ),
        ] {
            let p = for_model(ModelId::from_static(id)).unwrap();
            let v = p.voices();
            assert_eq!(v.len(), langs.len() * 2, "{id}");
            for lang in langs {
                let of: Vec<_> = v.iter().filter(|x| x.language == lang).collect();
                assert_eq!(of.len(), 2, "{id} {lang}");
                assert!(of.iter().all(|x| x.credit.is_some()), "{id} {lang}");
                let default = p.default_for(lang).unwrap();
                let d = of.iter().find(|x| x.key == default).unwrap();
                assert_eq!(d.gender.as_deref(), Some("female"), "{id} {lang}");
            }
        }
    }

    /// An entry whose ready-made voices are profiles computed ahead is a
    /// candidate of the main list: a credited woman by default in each
    /// language it has voices for, and not the way out of a failed install
    /// while a smaller candidate exists.
    #[test]
    fn profile_presets_make_a_main_candidate() {
        let model = ModelId::from_static("chatterbox-mtl");
        let p = for_model(model).expect("a first-run candidate");
        assert!(!among_others(model));
        assert!(ids(&candidates_for("he")).contains(&"chatterbox-mtl"));
        assert_ne!(fallback().model(), model);
        let v = p.voices();
        for lang in ["fr", "en", "de", "es", "it", "pt", "nl", "zh", "ja", "ko"] {
            let default = p.default_for(lang).unwrap();
            let d = v.iter().find(|x| x.key == default).unwrap();
            assert_eq!(
                (d.language.as_str(), d.gender.as_deref()),
                (lang, Some("female")),
                "{lang}"
            );
            assert!(d.credit.is_some() && d.licence.is_some(), "{lang}");
        }
    }

    #[test]
    fn zonos_offers_a_woman_and_a_man_per_language() {
        let p = default_voices();
        assert_eq!(p.model(), ModelId::Zonos3Mini);
        let v = p.voices();
        assert_eq!(v.len(), 20);
        // The woman by default, for each of the twelve interface languages;
        // English for Arabic and Hebrew (no voice ready yet) and for any
        // other language. Region tags are ignored.
        for (lang, want) in [
            ("fr-FR", "default-fr-f"),
            ("en", "default-en-f"),
            ("de", "default-de-f"),
            ("es", "default-es-f"),
            ("it", "default-it-f"),
            ("pt-BR", "default-pt-f"),
            ("nl", "default-nl-f"),
            ("zh-CN", "default-zh-f"),
            ("zh_TW", "default-zh-f"),
            ("ja", "default-ja-f"),
            ("ko", "default-ko-f"),
            ("ar", "default-en-f"),
            ("he", "default-en-f"),
            ("", "default-en-f"),
        ] {
            assert_eq!(p.default_for(lang).as_deref(), Some(want), "{lang}");
        }
        assert!(v.iter().all(|x| x.credit.is_some() && x.gender.is_some()));
        // Dutch says it is usable with limits; the others do not.
        for x in &v {
            assert_eq!(x.limits.is_some(), x.language == "nl", "{}", x.key);
        }
        assert!(
            p.note(cs_lang::Lang::French)
                .unwrap()
                .contains("voix masculine")
        );
        // Light and fast: next to the local language model.
        assert!(!p.model().heavy());
        assert_eq!(for_model(ModelId::Zonos3Mini).unwrap().model(), p.model());
        assert_eq!(for_model(KOKORO).unwrap().model(), fallback().model());
        assert!(for_model(ModelId::Omnivoice).is_none());
    }

    const KOKORO: ModelId = ModelId::from_static("kokoro");

    #[test]
    fn kokoro_offers_its_presets_and_a_voice_per_language() {
        let p = fallback();
        assert_eq!(p.model(), KOKORO);
        let v = p.voices();
        assert!(v.len() >= 50, "{}", v.len());
        assert_eq!(p.default_for("fr-FR").as_deref(), Some("kokoro:ff_siwis"));
        // A language without a preset: English.
        let en = p.default_for("de").unwrap();
        assert!(v.iter().any(|x| x.key == en && x.language == "en"));
        assert!(
            p.note(cs_lang::Lang::French)
                .unwrap()
                .contains("une voix française")
        );
        // Each language with a preset gets one of its own; the others
        // (de, nl, ko, ar, he...) English. Region tags are ignored.
        for (lang, want) in [
            ("fr", "fr"),
            ("fr_CA", "fr"),
            ("es", "es"),
            ("it", "it"),
            ("pt-BR", "pt"),
            ("ja", "ja"),
            ("zh", "zh"),
            ("en-GB", "en"),
            ("nl", "en"),
            ("ko", "en"),
            ("ar", "en"),
            ("he", "en"),
            ("", "en"),
        ] {
            let k = p.default_for(lang).unwrap();
            let got = v.iter().find(|x| x.key == k).unwrap();
            assert_eq!(got.language, want, "{lang}");
        }
        // Light: next to the local language model, spoken sentence by
        // sentence (the app's "fast voice").
        assert!(!p.model().heavy());
    }

    #[test]
    fn only_a_machine_without_voice_model_nor_voice_needs_one() {
        let none = vec![
            ModelInfo::new(ModelId::Omnivoice, false),
            ModelInfo::new(ModelId::Zonos3Mini, false),
        ];
        assert!(needs_first_voice(&none, &[]));
        let zonos = vec![ModelInfo::new(ModelId::Zonos3Mini, true)];
        assert!(!needs_first_voice(&zonos, &[]));
    }

    #[test]
    fn the_catalogue_offers_pocket_tts_with_upstreams_voice_per_language() {
        let pocket = ModelId::from_static("pocket-tts");
        let p = for_model(pocket).expect("a first-run candidate");
        assert_eq!(
            p.default_for("fr-FR").as_deref(),
            Some("pocket-tts:fr-estelle")
        );
        assert_eq!(
            p.default_for("de").as_deref(),
            Some("pocket-tts:de-juergen")
        );
        assert_eq!(p.default_for("ja").as_deref(), Some("pocket-tts:en-alba"));
        let v = p.voices();
        assert_eq!(v.iter().filter(|x| x.language == "fr").count(), 27);
        assert!(v.iter().all(|x| x.licence.is_some()));
        assert!(
            p.note(cs_lang::Lang::French)
                .unwrap()
                .contains("Pocket TTS")
        );
        // Not the fallback: its cloning needs a token.
        assert_eq!(fallback().model(), KOKORO);
        let models: Vec<ModelId> = candidates_after(default_voices())
            .iter()
            .map(|p| p.model())
            .collect();
        assert_eq!(models[0], ModelId::Zonos3Mini);
        assert!(models.contains(&KOKORO) && models.contains(&pocket));
    }

    const QWEN: ModelId = ModelId::from_static("qwen3-tts-audiocpp");
    const GB: u64 = 1_000_000_000;

    /// A machine: its OS, system memory, discrete adapter (name, memory)
    /// and the backend of the audio.cpp build chosen for it.
    fn machine(
        os: &str,
        ram: u64,
        gpu: Option<(&str, u64)>,
        audiocpp: Option<&str>,
    ) -> (crate::hardware::Hardware, crate::hardware::Platform) {
        (
            crate::hardware::Hardware {
                total_memory_bytes: Some(ram * GB),
                gpu: gpu.map(|(name, vram)| crate::hardware::Gpu {
                    name: name.into(),
                    memory_bytes: vram * GB,
                }),
            },
            crate::hardware::Platform {
                os: os.into(),
                audiocpp_backend: audiocpp.map(str::to_string),
                audiocpp_untested: audiocpp != Some("vulkan"),
                chatterbox_backend: None,
            },
        )
    }

    fn default_on(
        m: &(crate::hardware::Hardware, crate::hardware::Platform),
        lang: Option<&str>,
    ) -> ModelId {
        policy_on(&m.0, &m.1, lang).model()
    }

    /// The shipped rules on each kind of machine and wizard language:
    /// Qwen3-TTS where a graphics backend has room for it and it has voices
    /// of the language; ZONOS3-Mini elsewhere (Russian: nobody has a voice
    /// of it, English voices as before).
    #[test]
    fn the_default_follows_the_machine_and_the_language() {
        const Z: ModelId = ModelId::Zonos3Mini;
        let machines = [
            (
                "NVIDIA 8 GB on CUDA",
                machine(
                    "windows",
                    32,
                    Some(("NVIDIA GeForce RTX 3070", 8)),
                    Some("cuda"),
                ),
                [QWEN, QWEN, Z, QWEN],
            ),
            (
                "AMD 8 GB on Vulkan",
                machine(
                    "windows",
                    32,
                    Some(("AMD Radeon RX 5700 XT", 8)),
                    Some("vulkan"),
                ),
                [QWEN, QWEN, Z, QWEN],
            ),
            (
                "AMD 4 GB on Vulkan",
                machine(
                    "windows",
                    16,
                    Some(("AMD Radeon RX 6500 XT", 4)),
                    Some("vulkan"),
                ),
                [Z, Z, Z, Z],
            ),
            (
                "Apple Silicon 16 GB",
                machine("macos", 16, None, Some("metal")),
                [QWEN, QWEN, Z, QWEN],
            ),
            // audio.cpp's Intel Mac build runs on the processor.
            (
                "Intel Mac",
                machine("macos", 16, None, Some("cpu")),
                [Z, Z, Z, Z],
            ),
            (
                "no GPU",
                machine("windows", 16, None, Some("vulkan")),
                [Z, Z, Z, Z],
            ),
        ];
        for (case, m, want) in machines {
            for (lang, want) in ["fr-FR", "en", "ru", "ja"].into_iter().zip(want) {
                assert_eq!(default_on(&m, Some(lang)), want, "{case}, {lang}");
            }
        }
    }

    /// The edges: memory, adapters not read, a build with no runtime, and
    /// Arabic, whose only voice is Voxtral TTS's on a large card.
    #[test]
    fn the_rules_read_memory_and_runtime() {
        const Z: ModelId = ModelId::Zonos3Mini;
        let amd8 = Some(("AMD Radeon RX 5700 XT", 8));
        for (case, m, lang, want) in [
            // Unified memory: 3.44 GB on the adapter and 3.47 GB beside it,
            // with the fit rule's headroom, do not fit in 8 GB.
            (
                "Apple Silicon 8 GB",
                machine("macos", 8, None, Some("metal")),
                "fr",
                Z,
            ),
            (
                "Linux, adapter not read",
                machine("linux", 32, None, Some("vulkan")),
                "fr",
                Z,
            ),
            (
                "integrated",
                machine(
                    "windows",
                    16,
                    Some(("Intel UHD Graphics", 1)),
                    Some("vulkan"),
                ),
                "fr",
                Z,
            ),
            (
                "little system memory",
                machine("windows", 3, amd8, Some("vulkan")),
                "fr",
                Z,
            ),
            (
                "no audio.cpp build",
                machine("linux", 32, amd8, None),
                "fr",
                Z,
            ),
            (
                "ROCm, never declared",
                machine("linux", 32, amd8, Some("rocm")),
                "fr",
                Z,
            ),
            (
                "Dutch",
                machine("windows", 32, amd8, Some("vulkan")),
                "nl",
                Z,
            ),
            (
                "Hebrew",
                machine("windows", 32, amd8, Some("vulkan")),
                "he",
                Z,
            ),
            (
                "Arabic, 8 GB",
                machine("windows", 32, amd8, Some("vulkan")),
                "ar",
                VOXTRAL,
            ),
            (
                "Arabic, 4 GB",
                machine(
                    "windows",
                    32,
                    Some(("AMD Radeon RX 6500 XT", 4)),
                    Some("vulkan"),
                ),
                "ar",
                Z,
            ),
            (
                "Arabic, Apple Silicon",
                machine("macos", 32, None, Some("metal")),
                "ar",
                Z,
            ),
        ] {
            assert_eq!(default_on(&m, Some(lang)), want, "{case}");
        }
        // The language unknown: the hardware decides.
        let m = machine("windows", 32, amd8, Some("vulkan"));
        assert_eq!(default_on(&m, None), QWEN);
        assert_eq!(
            default_on(&machine("macos", 16, None, Some("cpu")), None),
            Z
        );
    }

    const VOXTRAL: ModelId = ModelId::from_static("voxtral-tts");

    fn ready_languages(model: ModelId) -> Option<Vec<String>> {
        candidate(model).map(|p| p.voices().into_iter().map(|v| v.language).collect())
    }

    /// The shipped file is valid, and each kind of mistake is caught.
    #[test]
    fn the_rules_file_is_checked() {
        use crate::first_voice_rules::{Rules, shipped};
        let problems = shipped().problems(&ready_languages);
        assert!(problems.is_empty(), "{problems:?}");
        assert!(shipped().rules.len() >= 2);
        let bad = |json: &str| -> Vec<String> {
            let r: Rules = serde_json::from_str(json).unwrap();
            r.problems(&ready_languages)
        };
        let why = "a reason long enough to say why";
        let tail = format!(r#"{{"why": "{why}", "model": "zonos3-mini"}}"#);
        for (json, says) in [
            (
                format!(
                    r#"{{"rules": [{{"why": "{why}", "languages": ["fr"], "model": "zonos3-mini"}}]}}"#
                ),
                "last rule",
            ),
            (
                format!(r#"{{"rules": [{{"why": "{why}", "model": "nope"}}, {tail}]}}"#),
                "holds everywhere",
            ),
            (
                format!(
                    r#"{{"rules": [{{"why": "{why}", "languages": ["fr"], "model": "nope"}}, {tail}]}}"#
                ),
                "unknown model",
            ),
            (
                format!(
                    r#"{{"rules": [{{"why": "{why}", "languages": ["ru"], "model": "qwen3-tts-audiocpp"}}, {tail}]}}"#
                ),
                "no ready-made voice in ru",
            ),
            (
                format!(
                    r#"{{"rules": [{{"why": "{why}", "languages": ["nl"], "model": "qwen3-tts-audiocpp"}}, {tail}]}}"#
                ),
                "does not speak nl",
            ),
            (
                format!(
                    r#"{{"rules": [{{"why": "{why}", "backends": ["opencl"], "model": "qwen3-tts-audiocpp"}}, {tail}]}}"#
                ),
                "unknown backend",
            ),
            (
                format!(
                    r#"{{"rules": [{{"why": "{why}", "minVramGb": 4, "languages": ["fr"], "model": "qwen3-tts-audiocpp"}}, {tail}]}}"#
                ),
                "needs `backends`",
            ),
            (
                format!(
                    r#"{{"rules": [{{"why": "{why}", "languages": ["fr"], "model": "omnivoice"}}, {tail}]}}"#
                ),
                "not a first-run candidate",
            ),
            (
                format!(
                    r#"{{"rules": [{{"why": "short", "languages": ["fr"], "model": "kokoro"}}, {tail}]}}"#
                ),
                "reason",
            ),
        ] {
            let p = bad(&json);
            assert!(p.iter().any(|x| x.contains(says)), "{says}: {p:?}");
        }
        // An unknown field is refused when parsed.
        assert!(
            serde_json::from_str::<Rules>(
                r#"{"rules": [{"why": "x", "model": "kokoro", "vram": 4}]}"#
            )
            .is_err()
        );
    }

    /// Qwen3-TTS is a line of its own in every wizard language, the woman's
    /// voice of each language it has voices for, never the fallback.
    #[test]
    fn qwen_is_a_main_candidate() {
        let qwen = for_model(QWEN).expect("a first-run candidate");
        assert!(!among_others(QWEN));
        for lang in ["nl", "ar", "he", "fr"] {
            assert!(
                ids(&candidates_for(lang)).contains(&QWEN.as_str()),
                "{lang}"
            );
        }
        for lang in ["zh", "en", "ja", "ko", "de", "fr", "pt", "es", "it"] {
            let key = qwen.default_for(lang).unwrap();
            let v = qwen.voices().into_iter().find(|v| v.key == key).unwrap();
            assert_eq!(
                (v.language.as_str(), v.gender.as_deref()),
                (lang, Some("female"))
            );
            assert!(v.credit.is_some());
        }
        assert_ne!(fallback().model(), QWEN);
    }

    /// The list starts with the default, holds every candidate once, and
    /// keeps ZONOS3-Mini on the main list where it is not the default.
    #[test]
    fn the_default_leads_the_candidates() {
        let qwen = for_model(QWEN).unwrap();
        let after_qwen = candidates_after(qwen);
        let after_zonos = candidates_after(default_voices());
        assert_eq!(ids(&after_qwen)[..2], [QWEN.as_str(), "zonos3-mini"]);
        assert_eq!(ids(&after_zonos)[0], "zonos3-mini");
        assert_eq!(after_qwen.len(), after_zonos.len());
        for list in [&after_qwen, &after_zonos] {
            let mut seen = ids(list);
            seen.sort();
            seen.dedup();
            assert_eq!(seen.len(), list.len());
        }
    }
}
