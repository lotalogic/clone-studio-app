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

//! The speech-to-text models the app knows (`SttModelInfo` in api.ts).
//!
//! Adding a model is one entry in [`STT_MODELS`]: a single pinned file from
//! any Hugging Face repo, stored under its family's folder of `<models>/`
//! ([`SttFamily::dir`], see [`SttModel::dir`]). The descriptive fields are
//! facts about the file (size, quantisation, the Whisper size it derives
//! from, whether the language can be forced); the app makes no accuracy or
//! speed claim, the comparison command measures them on the user's audio.

use crate::models::PinnedFile;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// `SttFamily` in api.ts: the model architecture, which sets the file
/// format, the folder and how the runtime (transcribe.cpp for both, see
/// `stt::native`) drives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SttFamily {
    /// OpenAI Whisper, as a whisper.cpp ggml `.bin` file.
    Whisper,
    /// NVIDIA Parakeet TDT, as a transcribe.cpp GGUF file.
    Parakeet,
    Qwen3Asr,
    /// Mistral's Voxtral (2507): a Whisper-large-v3 encoder feeding a causal
    /// language model, as a transcribe.cpp GGUF file.
    Voxtral,
    /// NVIDIA Nemotron 3.5 ASR Streaming: cache-aware FastConformer-RNNT with
    /// language-ID prompt conditioning, as a transcribe.cpp GGUF file
    /// (`general.architecture == "parakeet"`).
    Nemotron,
    Cohere,
    Granite,
    CanaryQwen,
}

impl SttFamily {
    pub const ALL: [SttFamily; 8] = [
        SttFamily::Whisper,
        SttFamily::Parakeet,
        SttFamily::Qwen3Asr,
        SttFamily::Voxtral,
        SttFamily::Nemotron,
        SttFamily::Cohere,
        SttFamily::Granite,
        SttFamily::CanaryQwen,
    ];

    /// Stable kebab-case key (matches serde and `api.ts`).
    pub const fn key(self) -> &'static str {
        match self {
            SttFamily::Whisper => "whisper",
            SttFamily::Parakeet => "parakeet",
            SttFamily::Qwen3Asr => "qwen3-asr",
            SttFamily::Voxtral => "voxtral",
            SttFamily::Nemotron => "nemotron",
            SttFamily::Cohere => "cohere",
            SttFamily::Granite => "granite",
            SttFamily::CanaryQwen => "canary-qwen",
        }
    }

    /// Parses a family from its stable [`Self::key`].
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.key() == key)
    }

    /// The family's folder under the models root; every file of the family
    /// lives in it or below (the Artifacts screen measures it).
    pub const fn dir(self) -> &'static str {
        match self {
            SttFamily::Whisper => STT_DIR,
            SttFamily::Parakeet => PARAKEET_DIR,
            SttFamily::Qwen3Asr => "qwen3-asr",
            SttFamily::Voxtral => "voxtral",
            SttFamily::Nemotron => "nemotron",
            SttFamily::Cohere => "cohere",
            SttFamily::Granite => "granite",
            SttFamily::CanaryQwen => "canary-qwen",
        }
    }

    /// The `general.architecture` transcribe.cpp reports once it has loaded
    /// a file of this family.
    pub const fn arch(self) -> &'static str {
        match self {
            SttFamily::Whisper => "whisper",
            SttFamily::Parakeet | SttFamily::Nemotron => "parakeet",
            SttFamily::Qwen3Asr => "qwen3_asr",
            SttFamily::Cohere => "cohere_asr",
            SttFamily::Granite => "granite_speech",
            SttFamily::CanaryQwen => "canary_qwen",
            SttFamily::Voxtral => "voxtral",
        }
    }
}

/// `SttSizeClass` in api.ts: the Whisper size the model derives from, as in
/// its name. `large-v3-turbo` is large-v3 with a pruned decoder: `Large`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SttSizeClass {
    Base,
    Small,
    Medium,
    Large,
}

/// `SttCaution` in api.ts: a behaviour measured on the model that the user
/// should know before choosing it. Declared on the entry, shown wherever
/// the size warning is (the stage's models list, the first-run wizard),
/// its words in the language files (`models_list.toml` `caution_<key>`,
/// `src/i18n` `sttCaution`). A measured fact, never an accuracy ranking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SttCaution {
    /// It can reply to what was said (a short question, a command) instead
    /// of transcribing it.
    MayAnswer,
}

impl SttCaution {
    /// The key of its text in the language files.
    pub const fn key(self) -> &'static str {
        match self {
            SttCaution::MayAnswer => "may-answer",
        }
    }
}

/// One speech-to-text model: one file, pinned to a commit and a hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SttModel {
    /// Stable id, stored in settings: never rename one.
    pub id: &'static str,
    /// Product name, not translated.
    pub name: &'static str,
    pub family: SttFamily,
    /// Hugging Face repo, revision (commit) and file, with the size and LFS
    /// SHA-256 the repo listing gives at that revision.
    pub repo: &'static str,
    pub revision: &'static str,
    pub file: PinnedFile,
    /// Directory under the models root. Always the family's folder
    /// ([`SttFamily::dir`]) or below it, so the family's artifact counts
    /// every file; entries from another repo whose file names could collide
    /// use a subdirectory.
    pub dir: &'static str,
    /// SPDX id of the weights' licence.
    pub license: &'static str,
    /// The credit the licence requires (CC-BY), shown with the model.
    /// English, not translated. `None` when the licence asks for nothing
    /// shown in the app.
    pub attribution: Option<&'static str>,
    /// `None`: multilingual (Whisper's ~99 languages). `Some`: the only
    /// languages it was made for (a fine-tuned model). Descriptive only:
    /// nothing is refused on that basis.
    pub languages: Option<&'static [&'static str]>,
    /// The transcription follows the language asked for (Whisper's language
    /// token). False: the model detects the language itself, accepts a hint
    /// and ignores it, so a very short clip can come out in another language.
    pub forces_language: bool,
    /// `None`: not a Whisper model.
    pub size_class: Option<SttSizeClass>,
    /// ggml quantisation type from the file name ("q5_0", "q8_0"…); `None`
    /// for full precision (f16).
    pub quantization: Option<&'static str>,
    /// Memory while loaded, with its source (`facts.rs`): measured for the
    /// default Whisper and the Parakeet files, estimated from the file size
    /// for the others.
    pub memory: crate::facts::MemoryNeed,
    /// Parameter count: OpenAI's figure for each Whisper size (README of
    /// openai/whisper), NVIDIA's from the name for Parakeet; `None` when the
    /// model card gives none (the distilled French decoders).
    pub parameters: Option<&'static str>,
    /// The languages the model was trained or fine-tuned specifically for
    /// (ISO 639-1), as its upstream card says: the French fine-tunes of
    /// large-v3 give `["fr"]`. Empty: a general model, whatever it covers
    /// (`languages`). Lists put the models made for the user's language
    /// first; a fact from the card, never an accuracy claim.
    pub optimised_for: &'static [&'static str],
    /// Behaviours measured on this model the user should know of; empty
    /// for most.
    pub cautions: &'static [SttCaution],
}

/// Measured on the trial machine (see `facts.rs`).
const fn measured(mut m: SttModel, memory: crate::facts::MemoryNeed) -> SttModel {
    m.memory = memory;
    m
}

/// OpenAI's parameter count of each Whisper size.
const fn whisper_parameters(size: SttSizeClass, turbo: bool) -> &'static str {
    match (size, turbo) {
        (_, true) => "809M",
        (SttSizeClass::Base, _) => "74M",
        (SttSizeClass::Small, _) => "244M",
        (SttSizeClass::Medium, _) => "769M",
        (SttSizeClass::Large, _) => "1550M",
    }
}

impl SttModel {
    /// The file name on disk: the last component of the repo path.
    pub fn file_name(&self) -> &'static str {
        self.file.path.rsplit('/').next().unwrap_or(self.file.path)
    }

    /// Path relative to the models root.
    pub fn relative_path(&self) -> PathBuf {
        Path::new(self.dir).join(self.file_name())
    }

    /// Absolute path under `models_root`.
    pub fn path_in(&self, models_root: &Path) -> PathBuf {
        models_root.join(self.relative_path())
    }

    /// The file is there with its pinned size. Blocking (one stat). The hash
    /// is checked when the file is downloaded, not here.
    pub fn installed_in(&self, models_root: &Path) -> bool {
        std::fs::metadata(self.path_in(models_root))
            .is_ok_and(|m| m.is_file() && m.len() == self.file.size)
    }
}

/// Where every Whisper file lives, under the models root. Also the
/// directory of the single Whisper file of earlier versions, which is why
/// the default model needs no download after an update.
pub const STT_DIR: &str = "whisper";

/// Where every Parakeet file lives, under the models root.
pub const PARAKEET_DIR: &str = "parakeet";

/// The official whisper.cpp conversions. Sizes and hashes from
/// `/api/models/ggerganov/whisper.cpp/tree/<rev>` (LFS size and oid).
const GGML_REPO: &str = "ggerganov/whisper.cpp";
const GGML_REVISION: &str = "5359861c739e955e79d9a303bcbc70fb988958b1";

const fn ggml(
    id: &'static str,
    name: &'static str,
    path: &'static str,
    size: u64,
    sha256: &'static str,
    size_class: SttSizeClass,
    quantization: Option<&'static str>,
) -> SttModel {
    SttModel {
        id,
        name,
        family: SttFamily::Whisper,
        repo: GGML_REPO,
        revision: GGML_REVISION,
        file: PinnedFile { path, size, sha256 },
        dir: STT_DIR,
        // The repo's licence; OpenAI's Whisper weights are MIT too.
        license: "MIT",
        attribution: None,
        languages: None,
        forces_language: true,
        size_class: Some(size_class),
        quantization,
        memory: crate::facts::MemoryNeed::stt_estimate(size),
        parameters: Some(whisper_parameters(size_class, is_turbo(path))),
        // OpenAI's multilingual checkpoints.
        optimised_for: &[],
        cautions: &[],
    }
}

/// `large-v3-turbo` in the file name.
const fn is_turbo(path: &str) -> bool {
    let b = path.as_bytes();
    let n = b"turbo";
    let mut i = 0;
    while i + n.len() <= b.len() {
        let mut j = 0;
        while j < n.len() && b[i + j] == n[j] {
            j += 1;
        }
        if j == n.len() {
            return true;
        }
        i += 1;
    }
    false
}

/// bofenghuang's French fine-tunes of large-v3, converted to ggml in each
/// repo. Every repo names its file `ggml-model-q5_0.bin`, so each gets a
/// subfolder named after the repo. Sizes and hashes from each repo's tree
/// listing at the pinned commit; licence MIT per each model card.
const fn french(
    id: &'static str,
    name: &'static str,
    repo: &'static str,
    revision: &'static str,
    dir: &'static str,
    size: u64,
    sha256: &'static str,
) -> SttModel {
    SttModel {
        id,
        name,
        family: SttFamily::Whisper,
        repo,
        revision,
        file: PinnedFile {
            path: "ggml-model-q5_0.bin",
            size,
            sha256,
        },
        dir,
        license: "MIT",
        attribution: None,
        languages: Some(&["fr"]),
        forces_language: true,
        size_class: Some(SttSizeClass::Large),
        quantization: Some("q5_0"),
        memory: crate::facts::MemoryNeed::stt_estimate(size),
        parameters: None,
        // Each model card: large-v3 fine-tuned (and distilled) on French.
        optimised_for: &["fr"],
        cautions: &[],
    }
}

/// The 25 European languages of Parakeet TDT 0.6B v3 (model card, and the
/// GGUF's `general.languages`), Parakeet Ultra's too.
const PARAKEET_V3_LANGUAGES: &[&str] = &[
    "bg", "hr", "cs", "da", "nl", "en", "et", "fi", "fr", "de", "el", "hu", "it", "lv", "lt", "mt",
    "pl", "pt", "ro", "ru", "sk", "sl", "es", "sv", "uk",
];

/// The 28 languages (32 production locales: 19 transcription-ready + 13
/// broad-coverage) of NVIDIA Nemotron 3.5 ASR Streaming 0.6B per its model
/// card and the GGUF's `general.languages`. The 8 adaptation-ready locales
/// (incl. Hebrew `he-IL`) require fine-tuning and are excluded.
const NEMOTRON_35_LANGUAGES: &[&str] = &[
    "en", "es", "fr", "it", "pt", "nl", "de", "tr", "ru", "ar", "hi", "ja", "ko", "vi", "uk", "pl",
    "sv", "cs", "nb", "da", "bg", "fi", "hr", "sk", "zh", "hu", "ro", "et",
];

/// The 32 production BCP-47 locales in Nemotron 3.5 ASR's prompt dictionary
/// (`stt.parakeet.prompt.dictionary.locales`).
const NEMOTRON_35_LOCALES: &[&str] = &[
    "en-US", "en-GB", "es-US", "es-ES", "fr-FR", "fr-CA", "it-IT", "pt-BR", "pt-PT", "nl-NL",
    "de-DE", "tr-TR", "ru-RU", "ar-AR", "hi-IN", "ja-JP", "ko-KR", "vi-VN", "uk-UA", "pl-PL",
    "sv-SE", "cs-CZ", "nb-NO", "da-DK", "bg-BG", "fi-FI", "hr-HR", "sk-SK", "zh-CN", "hu-HU",
    "ro-RO", "et-EE",
];

/// Parakeet TDT GGUF files converted by the transcribe.cpp project. Sizes and
/// hashes from `/api/models/<repo>/tree/<rev>` (LFS size and oid). Licence
/// CC-BY-4.0 per the repo and the original model card. The language cannot
/// be forced: these GGUFs have no language-prompt tensors
/// (`stt.parakeet.prompt.num_prompts`), so transcribe.cpp ignores the hint.
#[allow(clippy::too_many_arguments)]
const fn parakeet(
    id: &'static str,
    name: &'static str,
    repo: &'static str,
    revision: &'static str,
    path: &'static str,
    size: u64,
    sha256: &'static str,
    attribution: &'static str,
) -> SttModel {
    SttModel {
        id,
        name,
        family: SttFamily::Parakeet,
        repo,
        revision,
        file: PinnedFile { path, size, sha256 },
        dir: PARAKEET_DIR,
        license: "CC-BY-4.0",
        attribution: Some(attribution),
        languages: Some(PARAKEET_V3_LANGUAGES),
        forces_language: false,
        size_class: None,
        quantization: Some("q8_0"),
        memory: crate::facts::MemoryNeed::stt_estimate(size),
        parameters: Some("0.6B"),
        // Multilingual (its 25 European languages), not one language's.
        optimised_for: &[],
        cautions: &[],
    }
}

/// Every speech-to-text model, in display order: the official multilingual
/// Whisper files by size, then precision; then the French fine-tunes by
/// decoder depth (2, 4, 16, 32 layers), then GGUF models grouped by family.
pub const STT_MODELS: &[SttModel] = &[
    ggml(
        "whisper-base",
        "Whisper base",
        "ggml-base.bin",
        147_951_465,
        "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
        SttSizeClass::Base,
        None,
    ),
    ggml(
        "whisper-small-q5_1",
        "Whisper small q5_1",
        "ggml-small-q5_1.bin",
        190_085_487,
        "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
        SttSizeClass::Small,
        Some("q5_1"),
    ),
    ggml(
        "whisper-small",
        "Whisper small",
        "ggml-small.bin",
        487_601_967,
        "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
        SttSizeClass::Small,
        None,
    ),
    ggml(
        "whisper-medium-q5_0",
        "Whisper medium q5_0",
        "ggml-medium-q5_0.bin",
        539_212_467,
        "19fea4b380c3a618ec4723c3eef2eb785ffba0d0538cf43f8f235e7b3b34220f",
        SttSizeClass::Medium,
        Some("q5_0"),
    ),
    ggml(
        "whisper-medium",
        "Whisper medium",
        "ggml-medium.bin",
        1_533_763_059,
        "6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208",
        SttSizeClass::Medium,
        None,
    ),
    // Keep the original turbo file available to existing installations.
    measured(
        ggml(
            "whisper-large-v3-turbo-q5_0",
            "Whisper large-v3-turbo q5_0",
            "ggml-large-v3-turbo-q5_0.bin",
            574_041_195,
            "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
            SttSizeClass::Large,
            Some("q5_0"),
        ),
        crate::facts::MemoryNeed::Measured {
            min_bytes: 760_000_000,
            max_bytes: 780_000_000,
            note: "peak resident memory and footprint in the Parakeet trial of 2026-11-20 on \
                   the M2 Pro (~/Dev/parakeet-trial/RESULTS.md): 757 to 782 MB, measured \
                   through whisper-rs, which the app replaced since by transcribe.cpp (not \
                   measured again)",
        },
    ),
    ggml(
        "whisper-large-v3-turbo-q8_0",
        "Whisper large-v3-turbo q8_0",
        "ggml-large-v3-turbo-q8_0.bin",
        874_188_075,
        "317eb69c11673c9de1e1f0d459b253999804ec71ac4c23c17ecf5fbe24e259a1",
        SttSizeClass::Large,
        Some("q8_0"),
    ),
    ggml(
        "whisper-large-v3-turbo",
        "Whisper large-v3-turbo",
        "ggml-large-v3-turbo.bin",
        1_624_555_275,
        "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69",
        SttSizeClass::Large,
        None,
    ),
    ggml(
        "whisper-large-v3-q5_0",
        "Whisper large-v3 q5_0",
        "ggml-large-v3-q5_0.bin",
        1_081_140_203,
        "d75795ecff3f83b5faa89d1900604ad8c780abd5739fae406de19f23ecd98ad1",
        SttSizeClass::Large,
        Some("q5_0"),
    ),
    ggml(
        "whisper-large-v3",
        "Whisper large-v3",
        "ggml-large-v3.bin",
        3_095_033_483,
        "64d182b440b98d5203c4f9bd541544d84c605196c4f7b845dfa11fb23594d1e2",
        SttSizeClass::Large,
        None,
    ),
    french(
        "whisper-large-v3-french-distil-dec2-v0.2-q5_0",
        "Whisper large-v3 French distil-dec2 v0.2 q5_0",
        "bofenghuang/whisper-large-v3-distil-fr-v0.2",
        "a9e66d6b03c203f1c2730963bba9e96a80b26175",
        "whisper/bofenghuang-whisper-large-v3-distil-fr-v0.2",
        537_819_875,
        "785404fd5bd992de0363b7c242a6a6061d0674e4f58e3fbd6135d8faf912637e",
    ),
    french(
        "whisper-large-v3-french-distil-dec4-q5_0",
        "Whisper large-v3 French distil-dec4 q5_0",
        "bofenghuang/whisper-large-v3-french-distil-dec4",
        "a0ce74c16e81b7f54c30ed7fcd6cec790c4fda23",
        "whisper/bofenghuang-whisper-large-v3-french-distil-dec4",
        574_041_195,
        "dfed741ec820512c3c5e6ef5f518a795ef5299cfa5cb7f23ebe28b108a9e62cc",
    ),
    french(
        "whisper-large-v3-french-distil-dec16-q5_0",
        "Whisper large-v3 French distil-dec16 q5_0",
        "bofenghuang/whisper-large-v3-french-distil-dec16",
        "16bd02185bdaa6b00fb4b0deb46e47ac1b754b8e",
        "whisper/bofenghuang-whisper-large-v3-french-distil-dec16",
        791_369_259,
        "a804330f5cd369fb7447ad2935eb7bf5b1d628ba246a067255ac70775df720e4",
    ),
    french(
        "whisper-large-v3-french-q5_0",
        "Whisper large-v3 French q5_0",
        "bofenghuang/whisper-large-v3-french",
        "90a7cd1fea9cd69f80f5a0fc49738418dba96083",
        "whisper/bofenghuang-whisper-large-v3-french",
        1_081_140_203,
        "d8da7cb6cdadfac47829abf46fe8cd36fcfef06db5601bfd8acbcd40579010a5",
    ),
    SttModel {
        id: DEFAULT_STT_MODEL,
        name: "Nemotron 3.5 ASR Streaming 0.6B Q8_0",
        family: SttFamily::Nemotron,
        repo: "handy-computer/nemotron-3.5-asr-streaming-0.6b-gguf",
        revision: "53ce288f69326b415aeef030cfcb02a08a8096dd",
        file: PinnedFile {
            path: "nemotron-3.5-asr-streaming-0.6b-Q8_0.gguf",
            size: 751_094_240,
            sha256: "b94545b313b3223fda7b2857a52681da813935c2127643d1e9ff0c23d988089c",
        },
        dir: SttFamily::Nemotron.dir(),
        license: "OpenMDW-1.1",
        attribution: None,
        languages: Some(NEMOTRON_35_LANGUAGES),
        forces_language: true,
        size_class: None,
        quantization: Some("q8_0"),
        parameters: Some("0.6B"),
        memory: crate::facts::MemoryNeed::stt_estimate(751_094_240),
        // Multilingual (32 production locales across 28 languages per its card).
        optimised_for: &[],
        cautions: &[],
    },
    SttModel {
        id: "qwen3-asr-0.6b-q8_0",
        name: "Qwen3-ASR 0.6B Q8_0",
        family: SttFamily::Qwen3Asr,
        repo: "handy-computer/qwen3-asr-0.6b-gguf",
        revision: "7e7c69a577fa2725dfedbe34b5e999336e30a19b",
        file: PinnedFile {
            path: "Qwen3-ASR-0.6B-Q8_0.gguf",
            size: 850_423_456,
            sha256: "f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8",
        },
        dir: SttFamily::Qwen3Asr.dir(),
        license: "Apache-2.0",
        attribution: None,
        languages: Some(&[
            "zh", "en", "yue", "ar", "de", "fr", "es", "pt", "id", "it", "ko", "ru", "th", "vi",
            "ja", "tr", "hi", "ms", "nl", "sv", "da", "fi", "pl", "cs", "fil", "fa", "el", "ro",
            "hu", "mk",
        ]),
        forces_language: true,
        size_class: None,
        quantization: Some("q8_0"),
        parameters: Some("0.6B"),
        memory: crate::facts::MemoryNeed::stt_estimate(850_423_456),
        // Multilingual (30 languages and Chinese dialects per its card).
        optimised_for: &[],
        cautions: &[],
    },
    SttModel {
        id: "qwen3-asr-1.7b-q8_0",
        name: "Qwen3-ASR 1.7B Q8_0",
        family: SttFamily::Qwen3Asr,
        repo: "handy-computer/Qwen3-ASR-1.7B-gguf",
        revision: "0e0a596e3959c3f3f2ab7d443a5b6f0f4a4bba6f",
        file: PinnedFile {
            path: "Qwen3-ASR-1.7B-Q8_0.gguf",
            size: 2_185_030_624,
            sha256: "9a0d81792dfea2d5f278b8a63deb3ea6e02139ce42c2301f32ea19c4f77526b7",
        },
        dir: SttFamily::Qwen3Asr.dir(),
        license: "Apache-2.0",
        attribution: None,
        languages: Some(&[
            "zh", "en", "yue", "ar", "de", "fr", "es", "pt", "id", "it", "ko", "ru", "th", "vi",
            "ja", "tr", "hi", "ms", "nl", "sv", "da", "fi", "pl", "cs", "fil", "fa", "el", "ro",
            "hu", "mk",
        ]),
        forces_language: true,
        size_class: None,
        quantization: Some("q8_0"),
        parameters: Some("1.7B"),
        memory: crate::facts::MemoryNeed::stt_estimate(2_185_030_624),
        optimised_for: &[],
        cautions: &[],
    },
    SttModel {
        id: "cohere-transcribe-03-2026-q8_0",
        name: "Cohere Transcribe 2B (03-2026) Q8_0",
        family: SttFamily::Cohere,
        repo: "handy-computer/cohere-transcribe-03-2026-gguf",
        revision: "7353b6040bdc1be9e5a3823d99d5fe12afe88264",
        file: PinnedFile {
            path: "cohere-transcribe-03-2026-Q8_0.gguf",
            size: 2_410_655_232,
            sha256: "931916663432fd895423a4291a8400221802b288967ca2d435fc5e3141c9e71e",
        },
        dir: SttFamily::Cohere.dir(),
        license: "Apache-2.0",
        attribution: None,
        languages: Some(&[
            "en", "fr", "de", "es", "it", "pt", "nl", "pl", "el", "ar", "ja", "zh", "vi", "ko",
        ]),
        forces_language: true,
        size_class: None,
        quantization: Some("q8_0"),
        parameters: Some("2B"),
        memory: crate::facts::MemoryNeed::stt_estimate(2_410_655_232),
        optimised_for: &[],
        cautions: &[],
    },
    SttModel {
        id: "granite-speech-4.1-2b-q8_0",
        name: "IBM Granite Speech 4.1 2B Q8_0",
        family: SttFamily::Granite,
        repo: "handy-computer/granite-speech-4.1-2b-gguf",
        revision: "6c6a92dfc36d2b9eda767ef2fb2320237672c4b6",
        file: PinnedFile {
            path: "granite-speech-4.1-2b-Q8_0.gguf",
            size: 2_559_878_944,
            sha256: "f6054d4ceb6c4e1984a8d72de8f947d360731a4672311f6ce7b9110cce691369",
        },
        dir: SttFamily::Granite.dir(),
        license: "Apache-2.0",
        attribution: None,
        languages: Some(&["en", "fr", "de", "es", "pt", "ja"]),
        forces_language: false,
        size_class: None,
        quantization: Some("q8_0"),
        parameters: Some("2B"),
        memory: crate::facts::MemoryNeed::stt_estimate(2_559_878_944),
        optimised_for: &[],
        cautions: &[],
    },
    SttModel {
        id: "canary-qwen-2.5b-q8_0",
        name: "NVIDIA Canary-Qwen 2.5B Q8_0",
        family: SttFamily::CanaryQwen,
        repo: "handy-computer/canary-qwen-2.5b-gguf",
        revision: "a4480da236b7d99d7a12186868de021ef4ff5ced",
        file: PinnedFile {
            path: "canary-qwen-2.5b-Q8_0.gguf",
            size: 2_797_548_928,
            sha256: "d89aad1285d5bd5aa441c464d3a4cf37bd5474f70705408e71558d8627415b34",
        },
        dir: SttFamily::CanaryQwen.dir(),
        license: "CC-BY-4.0",
        attribution: Some(
            "Canary-Qwen 2.5B by NVIDIA (https://huggingface.co/nvidia/canary-qwen-2.5b), licensed under CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Converted to GGUF and quantised to Q8_0 by the transcribe.cpp project (https://huggingface.co/handy-computer/canary-qwen-2.5b-gguf).",
        ),
        languages: Some(&["en"]),
        forces_language: false,
        size_class: None,
        quantization: Some("q8_0"),
        parameters: Some("2.5B"),
        memory: crate::facts::MemoryNeed::stt_estimate(2_797_548_928),
        optimised_for: &[],
        cautions: &[],
    },
    // Tried on 2026-11-28 (M2 Pro, Metal, `examples/models_smoke.rs` on
    // macOS `say` clips; crates/engine/README.md, "Voxtral"): sentences of
    // 4 to 58 s in French and English came out exact (numbers as digits),
    // but a short spoken question or command can come back as a chat reply
    // instead of its transcript (Qwen3-ASR transcribed the same clips), and
    // digital silence can yield an invented sentence. The run already uses
    // Mistral's transcription prompt (`[/INST]lang:<code>[TRANSCRIBE]`,
    // transcribe.cpp's default task), so that is the model's own
    // behaviour: hence its caution. The linked transcribe-cpp-sys 0.4.2
    // (upstream 275cd50) has the `voxtral` architecture and descends from
    // 483c122, the commit this conversion was validated at (its model
    // card). Q4_K_M, the smallest of the repo's files, so that it can fit a
    // 16 GB machine.
    SttModel {
        id: "voxtral-mini-3b-2507-q4_k_m",
        name: "Voxtral Mini 3B 2507 Q4_K_M",
        family: SttFamily::Voxtral,
        repo: "handy-computer/Voxtral-Mini-3B-2507-gguf",
        revision: "3d4e8e74a2ada47b400b2957575b2a9c058efe80",
        file: PinnedFile {
            path: "Voxtral-Mini-3B-2507-Q4_K_M.gguf",
            size: 2_984_721_056,
            sha256: "3a6717aa8f8989108d260cbd237584289eec43cc987e10133c33643515936205",
        },
        dir: SttFamily::Voxtral.dir(),
        // The base model's (mistralai/Voxtral-Mini-3B-2507) and the
        // conversion's, per both cards.
        license: "Apache-2.0",
        attribution: None,
        // The model card's list (mistralai and the conversion agree).
        languages: Some(&["en", "fr", "de", "es", "it", "pt", "nl", "hi"]),
        // Its transcription prompt takes `lang:<code>` (transcribe.cpp's
        // voxtral prompt builder).
        forces_language: true,
        size_class: None,
        quantization: Some("q4_k_m"),
        parameters: Some("3B"),
        memory: crate::facts::MemoryNeed::stt_estimate(2_984_721_056),
        // A general multilingual model per its card.
        optimised_for: &[],
        cautions: &[SttCaution::MayAnswer],
    },
    measured(
        parakeet(
            "parakeet-tdt-0.6b-v3-q8_0",
            "Parakeet TDT 0.6B v3 Q8_0",
            "handy-computer/parakeet-tdt-0.6b-v3-gguf",
            "d8d8c32cb2017c57e5307767343e97870f8a7f53",
            "parakeet-tdt-0.6b-v3-Q8_0.gguf",
            739_508_576,
            "5859f77944efcd8eafa23a6350731960b2b55b2203df51f319665c807d802cc7",
            "Parakeet TDT 0.6B v3 by NVIDIA (https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3), \
             licensed under CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Converted \
             to GGUF and quantised to Q8_0 by the transcribe.cpp project \
             (https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v3-gguf); the weights were \
             not retrained.",
        ),
        crate::facts::MemoryNeed::Measured {
            min_bytes: 1_000_000_000,
            max_bytes: 1_000_000_000,
            note: "peak resident memory in the Parakeet trial of 2026-11-20 on the M2 Pro \
                   (~/Dev/parakeet-trial/RESULTS.md): 269 MB plus the 740 MB of weights mapped \
                   from the file (1 000 MB with mapping off)",
        },
    ),
    // A post-trained parakeet-tdt-0.6b-v3 (same architecture and tokenizer),
    // so the same runtime and options.
    measured(
        parakeet(
            "parakeet-ultra-q8_0",
            "Parakeet Ultra Q8_0",
            "handy-computer/parakeet-ultra-gguf",
            "a1539be1b849ea7463b88343e5277b373d0c4ea9",
            "parakeet-ultra-Q8_0.gguf",
            740_363_168,
            "007a59761e9258779f189df396b50d12b83bb5b79e66df4b955c230d2f2a0a59",
            "Parakeet Ultra by Moondream (https://huggingface.co/moondream/parakeet-ultra), a \
             post-trained version of NVIDIA's Parakeet TDT 0.6B v3, licensed under CC BY 4.0 \
             (https://creativecommons.org/licenses/by/4.0/). Converted to GGUF and quantised to \
             Q8_0 by the transcribe.cpp project \
             (https://huggingface.co/handy-computer/parakeet-ultra-gguf); the weights were not \
             retrained.",
        ),
        crate::facts::MemoryNeed::Measured {
            min_bytes: 1_000_000_000,
            max_bytes: 1_030_000_000,
            note: "peak resident memory in the Parakeet trial of 2026-11-20 on the M2 Pro \
                   (~/Dev/parakeet-trial/RESULTS.md): 287 MB plus the 740 MB of weights mapped \
                   from the file",
        },
    ),
];

/// Id of the model installed by setup and used until the user picks another.
pub const DEFAULT_STT_MODEL: &str = "nemotron-3.5-asr-streaming-0.6b-q8_0";

/// The default model ([`DEFAULT_STT_MODEL`]).
pub fn default_stt_model() -> &'static SttModel {
    stt_model(DEFAULT_STT_MODEL).expect("default must be in the speech-to-text registry")
}

pub fn stt_model(id: &str) -> Option<&'static SttModel> {
    STT_MODELS.iter().find(|m| m.id == id)
}

/// `SttModelInfo` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SttModelInfo {
    pub id: String,
    pub name: String,
    pub family: SttFamily,
    pub repo: String,
    /// Path of the file in the repo.
    pub file: String,
    pub revision: String,
    pub bytes: u64,
    pub sha256: Option<String>,
    pub license: String,
    pub attribution: Option<String>,
    pub languages: Option<Vec<String>>,
    /// [`SttModel::optimised_for`]: the languages it was made for; empty
    /// for a general model.
    #[serde(default)]
    pub optimised_for: Vec<String>,
    /// [`SttModel::cautions`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cautions: Vec<SttCaution>,
    pub forces_language: bool,
    pub size_class: Option<SttSizeClass>,
    pub quantization: Option<String>,
    pub installed: bool,
    pub active: bool,
    pub is_default: bool,
}

impl SttModelInfo {
    pub fn inference_language<'a>(&self, requested: Option<&'a str>) -> Option<&'a str> {
        if matches!(self.family, SttFamily::CanaryQwen | SttFamily::Granite) {
            None
        } else if self.family == SttFamily::Cohere {
            // Cohere requires a prompt language. Its native default is English.
            Some(
                requested
                    .and_then(|r| r.split(['-', '_']).next())
                    .filter(|r| {
                        self.languages
                            .as_ref()
                            .is_some_and(|l| l.iter().any(|x| x == r))
                    })
                    .unwrap_or("en"),
            )
        } else if self.family == SttFamily::Whisper
            && self
                .languages
                .as_ref()
                .is_some_and(|l| l.len() == 1 && l[0] == "en")
        {
            Some("en")
        } else if self.family == SttFamily::Nemotron {
            // `transcribe-asr.cpp` checks `params->language` by exact string
            // match against `general.languages`, which for Nemotron 3.5 ASR
            // carries the 32 BCP-47 locales (`en-US`, `fr-FR`, `zh-CN`, …),
            // not bare 2-letter ISO codes. Map a supported language to its
            // BCP-47 locale; unsupported or adaptation-ready languages (such
            // as Hebrew) return `None` so Nemotron uses its `auto` prompt slot.
            requested.and_then(|r| {
                if NEMOTRON_35_LOCALES.contains(&r) {
                    return Some(r);
                }
                let base = r.split(['-', '_']).next().unwrap_or(r);
                NEMOTRON_35_LOCALES
                    .iter()
                    .copied()
                    .find(|loc| loc.split('-').next() == Some(base))
            })
        } else if matches!(self.family, SttFamily::Qwen3Asr | SttFamily::Voxtral)
            && requested.is_some_and(|r| {
                self.languages
                    .as_ref()
                    .is_some_and(|l| !l.iter().any(|x| x == r))
            })
        {
            // transcribe.cpp refuses a language the GGUF does not list
            // (TRANSCRIBE_ERR_UNSUPPORTED_LANGUAGE): Qwen3-ASR has no Hebrew,
            // Voxtral lists eight languages. Detected rather than failed.
            None
        } else {
            requested
        }
    }

    pub fn path_in(&self, root: &Path) -> PathBuf {
        if let Some(m) = stt_model(&self.id) {
            return m.path_in(root);
        }
        root.join("whisper/online")
            .join(&self.id)
            .join("weights.bin")
    }

    pub fn installed_in(&self, root: &Path) -> bool {
        let path = self.path_in(root);
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.len() == self.bytes)
            && (!self.id.starts_with("hf-") || path.with_extension("ready").is_file())
    }

    pub fn new(m: &SttModel, installed: bool, active: bool) -> Self {
        Self {
            id: m.id.to_string(),
            name: m.name.to_string(),
            family: m.family,
            repo: m.repo.to_string(),
            file: m.file.path.to_string(),
            revision: m.revision.to_string(),
            bytes: m.file.size,
            sha256: (!m.file.sha256.is_empty()).then(|| m.file.sha256.to_string()),
            license: m.license.to_string(),
            attribution: m.attribution.map(String::from),
            languages: m
                .languages
                .map(|l| l.iter().map(|s| s.to_string()).collect()),
            optimised_for: m.optimised_for.iter().map(|s| s.to_string()).collect(),
            cautions: m.cautions.to_vec(),
            forces_language: m.forces_language,
            size_class: m.size_class,
            quantization: m.quantization.map(String::from),
            installed,
            active,
            is_default: m.id == DEFAULT_STT_MODEL,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashSet;

    #[test]
    fn ids_and_files_are_unique() {
        let ids: HashSet<_> = STT_MODELS.iter().map(|m| m.id).collect();
        assert_eq!(ids.len(), STT_MODELS.len());
        let paths: HashSet<_> = STT_MODELS.iter().map(|m| m.relative_path()).collect();
        assert_eq!(paths.len(), STT_MODELS.len(), "two models share a file");
        assert!(
            SttFamily::ALL
                .iter()
                .all(|family| STT_MODELS.iter().any(|m| m.family == *family))
        );
    }

    #[test]
    fn default_is_present_and_keeps_its_path() {
        let d = default_stt_model();
        assert_eq!(d.id, DEFAULT_STT_MODEL);
        assert_eq!(stt_model(DEFAULT_STT_MODEL), Some(d));
        assert_eq!(
            d.relative_path(),
            Path::new("nemotron/nemotron-3.5-asr-streaming-0.6b-Q8_0.gguf")
        );
        assert_eq!(d.file.size, 751_094_240);
        assert_eq!(
            d.repo,
            "handy-computer/nemotron-3.5-asr-streaming-0.6b-gguf"
        );
        assert_eq!(d.revision, "53ce288f69326b415aeef030cfcb02a08a8096dd");
        assert!(stt_model("nope").is_none());
    }

    #[test]
    fn entries_are_well_formed() {
        for m in STT_MODELS {
            assert!(
                m.relative_path().starts_with(m.family.dir()),
                "{} outside {}",
                m.id,
                m.family.dir()
            );
            assert!(!m.file.path.contains(".en."), "{}: English-only", m.id);
            assert_eq!(m.file.sha256.len(), 64, "{}", m.id);
            assert!(m.file.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            assert_eq!(m.revision.len(), 40, "{}", m.id);
            assert!(m.file.size > 50_000_000, "{}", m.id);
            assert!(
                m.id.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
            );
            // The name of a quantised file says so, and the reverse.
            assert_eq!(
                m.quantization.is_some(),
                m.file.path.to_ascii_lowercase().contains("-q"),
                "{}",
                m.id
            );
            if let Some(q) = m.quantization {
                assert!(m.file.path.to_ascii_lowercase().contains(q), "{}", m.id);
            }
            // Only Whisper has a Whisper size.
            let whisper = m.family == SttFamily::Whisper;
            assert_eq!(
                m.forces_language,
                !matches!(
                    m.family,
                    SttFamily::Parakeet | SttFamily::Granite | SttFamily::CanaryQwen
                ),
                "{}",
                m.id
            );
            assert_eq!(m.size_class.is_some(), whisper, "{}", m.id);
            // An attribution licence comes with its credit text.
            assert_eq!(
                m.attribution.is_some(),
                m.license.starts_with("CC-BY"),
                "{}",
                m.id
            );
            if let Some(a) = m.attribution {
                assert!(
                    a.contains("creativecommons.org/licenses/by/4.0"),
                    "{}",
                    m.id
                );
                assert!(a.contains(m.repo), "{}: credit the converter", m.id);
                assert!(!a.contains("  "), "{}: stray spaces", m.id);
            }
            let ext = if whisper { ".bin" } else { ".gguf" };
            assert!(m.file.path.ends_with(ext), "{}", m.id);
        }
    }

    #[test]
    fn french_fine_tunes_live_in_their_own_folders() {
        let fr: Vec<_> = STT_MODELS
            .iter()
            .filter(|m| m.repo.starts_with("bofenghuang/"))
            .collect();
        assert_eq!(fr.len(), 4);
        for m in &fr {
            assert_eq!(m.languages, Some(&["fr"][..]), "{}", m.id);
            assert_eq!(m.file.path, "ggml-model-q5_0.bin");
            assert_eq!(m.quantization, Some("q5_0"));
            assert_eq!(m.size_class, Some(SttSizeClass::Large));
            // One folder per repo, named after it, under the STT folder.
            let repo_name = m.repo.split('/').nth(1).unwrap();
            assert_eq!(
                m.relative_path(),
                Path::new(STT_DIR)
                    .join(format!("bofenghuang-{repo_name}"))
                    .join("ggml-model-q5_0.bin")
            );
        }
        // After the official entries, which keep their order (default index).
        let first_fr = STT_MODELS
            .iter()
            .position(|m| m.repo.starts_with("bofenghuang/"));
        assert_eq!(first_fr, Some(10));
        let info = SttModelInfo::new(fr[0], false, false);
        assert_eq!(
            serde_json::to_value(&info).unwrap()["languages"],
            json!(["fr"])
        );
        assert_eq!(info.repo, "bofenghuang/whisper-large-v3-distil-fr-v0.2");
    }

    #[test]
    fn installed_means_the_pinned_size() {
        let tmp = tempfile::tempdir().unwrap();
        let m = stt_model("whisper-base").unwrap();
        assert!(!m.installed_in(tmp.path()));
        let path = m.path_in(tmp.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let f = std::fs::File::create(&path).unwrap();
        f.set_len(m.file.size - 1).unwrap();
        assert!(!m.installed_in(tmp.path()));
        f.set_len(m.file.size).unwrap();
        assert!(m.installed_in(tmp.path()));
    }

    #[test]
    fn multilingual_and_english_ggufs_use_their_native_prompt_rules() {
        let model = |id| SttModelInfo::new(stt_model(id).unwrap(), false, false);
        let cohere = model("cohere-transcribe-03-2026-q8_0");
        assert_eq!(cohere.family.arch(), "cohere_asr");
        assert_eq!(cohere.inference_language(Some("fr-CA")), Some("fr"));
        assert_eq!(cohere.inference_language(None), Some("en"));
        assert_eq!(cohere.inference_language(Some("he")), Some("en"));
        let qwen = model("qwen3-asr-1.7b-q8_0");
        assert_eq!(qwen.family.arch(), "qwen3_asr");
        assert_eq!(qwen.languages, model("qwen3-asr-0.6b-q8_0").languages);
        assert_eq!(qwen.inference_language(Some("fr")), Some("fr"));
        let granite = model("granite-speech-4.1-2b-q8_0");
        assert_eq!(granite.family.arch(), "granite_speech");
        assert_eq!(granite.inference_language(Some("fr")), None);
        let canary = model("canary-qwen-2.5b-q8_0");
        assert_eq!(canary.family.arch(), "canary_qwen");
        assert_eq!(canary.languages.unwrap(), ["en"]);
        assert!(canary.attribution.unwrap().contains("NVIDIA"));
    }

    #[test]
    fn qwen_detects_a_language_it_does_not_list() {
        let n = SttModelInfo::new(stt_model(DEFAULT_STT_MODEL).unwrap(), true, true);
        assert_eq!(n.family, SttFamily::Nemotron);
        assert_eq!(n.inference_language(Some("en")), Some("en-US"));
        assert_eq!(n.inference_language(Some("en-GB")), Some("en-GB"));
        assert_eq!(n.inference_language(Some("fr")), Some("fr-FR"));
        assert_eq!(n.inference_language(Some("fr-CA")), Some("fr-CA"));
        assert_eq!(n.inference_language(Some("fr-BE")), Some("fr-FR"));
        assert_eq!(n.inference_language(Some("zh")), Some("zh-CN"));
        assert_eq!(n.inference_language(Some("ja")), Some("ja-JP"));
        assert_eq!(n.inference_language(Some("vi")), Some("vi-VN"));
        // Hebrew is adaptation-ready only on Nemotron 3.5 ASR: auto-detect.
        assert_eq!(n.inference_language(Some("he")), None);
        let q = SttModelInfo::new(stt_model("qwen3-asr-0.6b-q8_0").unwrap(), true, false);
        assert_eq!(q.inference_language(Some("fr")), Some("fr"));
        assert_eq!(q.inference_language(Some("ja")), Some("ja"));
        // Hebrew, an assistant language, is not one of Qwen3-ASR's.
        assert_eq!(q.inference_language(Some("he")), None);
        let w = SttModelInfo::new(stt_model("whisper-medium").unwrap(), true, false);
        assert_eq!(w.inference_language(Some("he")), Some("he"));
        let v = SttModelInfo::new(
            stt_model("voxtral-mini-3b-2507-q4_k_m").unwrap(),
            true,
            false,
        );
        assert_eq!(v.family, SttFamily::Voxtral);
        assert_eq!(v.inference_language(Some("fr")), Some("fr"));
        assert_eq!(v.inference_language(Some("ja")), None);
    }

    #[test]
    fn only_the_french_fine_tunes_are_made_for_one_language() {
        for m in STT_MODELS {
            let french = m.repo.starts_with("bofenghuang/");
            assert_eq!(
                m.optimised_for,
                if french { &["fr"][..] } else { &[] },
                "{}",
                m.id
            );
        }
    }

    #[test]
    fn info_serialises_like_api_ts() {
        let v = serde_json::to_value(SttModelInfo::new(
            stt_model("whisper-medium").unwrap(),
            true,
            false,
        ))
        .unwrap();
        assert_eq!(
            v,
            json!({
                "id": "whisper-medium",
                "name": "Whisper medium",
                "family": "whisper",
                "repo": "ggerganov/whisper.cpp",
                "file": "ggml-medium.bin",
                "revision": "5359861c739e955e79d9a303bcbc70fb988958b1",
                "bytes": 1_533_763_059u64,
                "sha256": "6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208",
                "license": "MIT",
                "attribution": null,
                "languages": null,
                "optimisedFor": [],
                "forcesLanguage": true,
                "sizeClass": "medium",
                "quantization": null,
                "installed": true,
                "active": false,
                "isDefault": false,
            })
        );
        let base = SttModelInfo::new(stt_model("whisper-base").unwrap(), false, true);
        assert_eq!(base.quantization, None);
        assert!(!base.is_default && base.active);
        assert_eq!(
            serde_json::to_value(base.size_class).unwrap(),
            json!("base")
        );
    }

    #[test]
    fn parakeet_models_live_in_their_folder_and_cannot_be_forced() {
        let p: Vec<_> = STT_MODELS
            .iter()
            .filter(|m| m.family == SttFamily::Parakeet)
            .collect();
        assert_eq!(
            p.iter().map(|m| m.id).collect::<Vec<_>>(),
            ["parakeet-tdt-0.6b-v3-q8_0", "parakeet-ultra-q8_0"]
        );
        // Last in display order, never the default.
        assert_eq!(
            STT_MODELS.len() - 2,
            STT_MODELS.iter().position(|m| m.id == p[0].id).unwrap()
        );
        let v3 = p[0];
        assert_eq!(
            v3.relative_path(),
            Path::new("parakeet/parakeet-tdt-0.6b-v3-Q8_0.gguf")
        );
        // The file the transcribe.cpp trial measured.
        assert_eq!(v3.file.size, 739_508_576);
        assert!(v3.attribution.unwrap().contains("NVIDIA"));
        assert!(p[1].attribution.unwrap().contains("Moondream"));
        let v = serde_json::to_value(SttModelInfo::new(v3, false, false)).unwrap();
        assert_eq!(v["family"], json!("parakeet"));
        assert_eq!(v["forcesLanguage"], json!(false));
        assert_eq!(v["sizeClass"], json!(null));
        assert_eq!(v["license"], json!("CC-BY-4.0"));
        assert_eq!(v["quantization"], json!("q8_0"));
        assert_eq!(v["languages"].as_array().unwrap().len(), 25);
        assert!(v["languages"].as_array().unwrap().contains(&json!("fr")));
        assert!(
            v["attribution"]
                .as_str()
                .unwrap()
                .starts_with("Parakeet TDT 0.6B v3 by NVIDIA")
        );
        // Each family's folder is distinct and none nests in another.
        let dirs: HashSet<_> = SttFamily::ALL.iter().map(|f| f.dir()).collect();
        assert_eq!(dirs.len(), SttFamily::ALL.len());
        assert_eq!(
            serde_json::to_value(SttFamily::Parakeet).unwrap(),
            json!("parakeet")
        );
    }
}
