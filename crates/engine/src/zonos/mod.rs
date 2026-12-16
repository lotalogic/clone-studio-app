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

//! ZONOS3-Mini (Zyphra): a native ggml server, `zonos3-server`, driven over
//! its HTTP API on 127.0.0.1, plus `spk-encoder-cli`, which turns a
//! reference recording into the speaker embedding a voice is made of.
//!
//! - [`runtime`]: the native binaries under `<root>/runtimes/zonos3-mini/`.
//! - [`server`]: the [`TtsEngine`](crate::tts::TtsEngine) implementation.
//! - [`audio`]: WAV in, 44.1 kHz `.npy` out, so the encoder needs no ffmpeg.
//! - [`conditions`]: the prompt's condition rows, measured on the reference.

pub mod audio;
pub mod conditions;
pub mod runtime;
pub mod server;

pub use runtime::{RUNTIME_BYTES_ESTIMATE, Runtime};
pub use server::{ZonosConfig, ZonosServer};

/// The model's sample rate: what the encoder expects and the server returns.
pub const SAMPLE_RATE: u32 = 44_100;

/// The server's language code for an app language. The codes come from the
/// model's registry (`model/src/zonos3/registries/languages.json`, embedded
/// in `zonos3-server` and listed by `/v2/capabilities` as
/// `text_norm_languages`): there is one Portuguese (Brazilian), two
/// Englishes, US English being the default, and Mandarin is `cmn`. Only the
/// server's text normalisation (numbers, abbreviations) depends on it; the
/// voice's accent comes from the embedding. Without a code the server reads
/// digits raw: in Mandarin "25" came out as one digit (2026-11-25 trial).
/// Covers the voice languages and the interface languages (default voices
/// of zh, ja, ko; Arabic and Hebrew for voices the user clones).
/// The table is the entry's `[language_codes]`
/// (`tts-models/zonos3-mini/manifest.toml`).
pub fn server_language(language: &str) -> Option<&'static str> {
    crate::ModelId::of_kind(crate::tts_models::EngineKind::ZonosServer)
        .and_then(|m| m.entry())
        .and_then(|m| m.language_codes.get(language))
        .map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_every_app_language() {
        for l in crate::registry::APP_LANGUAGES {
            assert!(server_language(l).is_some(), "{l}");
        }
        // The twelve interface languages, one code each, as the server's
        // registry spells them.
        for (app, server) in [
            ("fr", "fr_fr"),
            ("en", "en_us"),
            ("de", "de"),
            ("es", "es"),
            ("it", "it"),
            ("pt", "pt_br"),
            ("nl", "nl"),
            ("zh", "cmn"),
            ("ja", "ja"),
            ("ko", "ko"),
            ("ar", "ar"),
            ("he", "he"),
        ] {
            assert_eq!(server_language(app), Some(server), "{app}");
        }
        assert_eq!(server_language(""), None);
        assert_eq!(server_language("cmn"), None);
        assert_eq!(server_language("zh-CN"), None);
        assert_eq!(server_language("xx"), None);
    }
}
