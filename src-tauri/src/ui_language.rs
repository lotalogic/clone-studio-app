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

//! The interface language: the `ui.language` setting (`None` follows the
//! OS, which only the webview knows: `navigator.languages`) and a launch
//! override, `--lang <code>` or `CLONE_STUDIO_LANG`, that wins for one run
//! without changing the saved setting. The argument wins over the variable.
//! The UI resolves the language from [`get_ui_language`]; the stage page
//! gets the explicit choice in its `welcome` (`Stage::set_ui_locale`).
//!
//! The interface language is neither the assistant's language (what it
//! says, the stage's step texts: French or English) nor a voice's language.
//! Keep [`UI_LOCALES`] in step with `src/i18n/locales.ts`.

use serde::Serialize;
use std::sync::OnceLock;

use crate::settings::Settings;

pub const UI_LOCALES: &[&str] = &[
    "en", "fr", "de", "es", "it", "pt", "nl", "zh", "ja", "ko", "ar", "he",
];

/// Each language in itself (the settings document's option labels).
pub const AUTONYMS: &[(&str, &str)] = &[
    ("en", "English"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("es", "Español"),
    ("it", "Italiano"),
    ("pt", "Português"),
    ("nl", "Nederlands"),
    ("zh", "中文（简体）"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("ar", "العربية"),
    ("he", "עברית"),
];

pub fn is_ui_locale(code: &str) -> bool {
    UI_LOCALES.contains(&code)
}

/// The interface language for a language tag (`zh-Hant-TW` → `zh`, `iw` →
/// `he`, `pt_BR.UTF-8` → `pt`), as `localeOfTag` in `locales.ts`.
pub fn locale_of_tag(tag: &str) -> Option<&'static str> {
    let lower = tag.trim().to_ascii_lowercase();
    let primary = lower.split(['-', '_', ';', '.', '@']).next().unwrap_or("");
    let primary = if primary == "iw" { "he" } else { primary };
    UI_LOCALES.iter().copied().find(|c| *c == primary)
}

/// `--lang <code>` or `--lang=<code>` in `args` (the program name first).
fn lang_arg(args: impl IntoIterator<Item = String>) -> Option<String> {
    let mut it = args.into_iter().skip(1);
    while let Some(a) = it.next() {
        if a == "--lang" {
            return it.next();
        }
        if let Some(v) = a.strip_prefix("--lang=") {
            return Some(v.to_owned());
        }
    }
    None
}

/// The override from the argument, else the variable: the requested text
/// and the language it maps to (`None`: unknown, the setting applies).
fn resolve_override(
    arg: Option<String>,
    env: Option<String>,
) -> Option<(String, Option<&'static str>)> {
    let raw = arg.or(env).filter(|s| !s.trim().is_empty())?;
    let code = locale_of_tag(&raw);
    Some((raw, code))
}

static OVERRIDE: OnceLock<Option<&'static str>> = OnceLock::new();

/// This run's override, read once from the command line and environment.
pub fn launch_override() -> Option<&'static str> {
    *OVERRIDE.get_or_init(|| {
        match resolve_override(lang_arg(std::env::args()), std::env::var("CLONE_STUDIO_LANG").ok()) {
            None => None,
            Some((_, Some(code))) => {
                log::info!("interface language {code} for this run (launch override)");
                Some(code)
            }
            Some((raw, None)) => {
                log::warn!(
                    "unknown interface language {raw:?} (--lang or CLONE_STUDIO_LANG): using the setting; known: {}",
                    UI_LOCALES.join(", ")
                );
                None
            }
        }
    })
}

/// The language chosen explicitly for this run (override, else setting),
/// or `None` when it follows the OS.
pub fn explicit(settings: &Settings) -> Option<String> {
    launch_override()
        .map(str::to_owned)
        .or_else(|| settings.ui_language.clone())
}

/// `UiLanguage` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiLanguage {
    /// The saved setting; `None` follows the OS.
    pub setting: Option<String>,
    /// `--lang` or `CLONE_STUDIO_LANG` for this run, when known.
    pub r#override: Option<String>,
}

#[tauri::command]
pub async fn get_ui_language(
    state: tauri::State<'_, crate::state::AppState>,
) -> Result<UiLanguage, String> {
    let setting = state.settings.lock().await.ui_language.clone();
    Ok(UiLanguage {
        setting,
        r#override: launch_override().map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn reads_the_argument_in_both_forms() {
        assert_eq!(lang_arg(args(&["app", "--lang", "ja"])), Some("ja".into()));
        assert_eq!(lang_arg(args(&["app", "--lang=ar"])), Some("ar".into()));
        assert_eq!(lang_arg(args(&["app", "--other"])), None);
        // The program's own name is never read as an option.
        assert_eq!(lang_arg(args(&["--lang=fr"])), None);
    }

    #[test]
    fn maps_os_style_tags() {
        assert_eq!(locale_of_tag("zh-Hans-CN"), Some("zh"));
        assert_eq!(locale_of_tag("zh-TW"), Some("zh"));
        assert_eq!(locale_of_tag("iw"), Some("he"));
        assert_eq!(locale_of_tag("ar-EG"), Some("ar"));
        assert_eq!(locale_of_tag("pt_BR.UTF-8"), Some("pt"));
        assert_eq!(locale_of_tag("KO"), Some("ko"));
        assert_eq!(locale_of_tag("ru"), None);
    }

    #[test]
    fn the_argument_wins_and_an_unknown_code_falls_back() {
        assert_eq!(
            resolve_override(Some("he".into()), Some("ja".into())),
            Some(("he".into(), Some("he")))
        );
        assert_eq!(
            resolve_override(None, Some("ja".into())),
            Some(("ja".into(), Some("ja")))
        );
        assert_eq!(
            resolve_override(Some("xx".into()), None),
            Some(("xx".into(), None))
        );
        assert_eq!(resolve_override(None, Some(" ".into())), None);
    }

    #[test]
    fn autonyms_cover_every_locale() {
        let codes: Vec<&str> = AUTONYMS.iter().map(|(c, _)| *c).collect();
        assert_eq!(codes, UI_LOCALES);
    }
}
