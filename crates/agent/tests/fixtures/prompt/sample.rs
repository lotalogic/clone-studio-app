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

// The prompt of a sample turn (two voices, the stage, a CLI brain, the
// owner, the web through the app's tools, a page shown): sample values
// only, included by `examples/prompt_dump.rs` and by the prompt's own tests
// (the snapshot `en.txt`), never by the shipped library. Not the workflow
// context or the developer line, which the desktop app adds.

/// The sample turn's prompt in `lang`.
pub fn sample_prompt(lang: cs_agent::PromptLanguage) -> String {
    use cs_agent::{BrainBrief, PageBrief, VoiceBrief, WebAccess};
    let voices = [
        VoiceBrief {
            id: "a1f3c9e2".into(),
            name: "Alice".into(),
            language: "fr".into(),
            model: "ZONOS3-Mini".into(),
            fast: false,
            available: true,
        },
        VoiceBrief {
            id: "b7d24e10".into(),
            name: "John".into(),
            language: "en".into(),
            model: "Kokoro".into(),
            fast: true,
            available: false,
        },
    ];
    let mut p = cs_agent::system_prompt_named(lang, "Nova", &voices, Some("a1f3c9e2"));
    p.push_str("\n\n");
    p.push_str(&cs_agent::stage_prompt(lang));
    p.push_str(&cs_agent::brain_prompt(
        lang,
        &BrainBrief {
            provider_name: "Claude Code (CLI)".into(),
            model: "haiku".into(),
            model_name: Some("Claude Haiku 5.5".into()),
            effort: Some("high".into()),
            local: false,
            vendor: "Anthropic".into(),
        },
    ));
    p.push_str(&cs_agent::owner_prompt(lang, Some("John"), true, true, true));
    p.push_str(&cs_agent::web_prompt(
        lang,
        &WebAccess::AppTools {
            scope: "Wikipedia (en) only".into(),
        },
        true,
    ));
    p.push_str(&cs_agent::page_prompt(
        lang,
        Some(&PageBrief {
            url: "https://example.org/".into(),
            title: "Example".into(),
            state: Some("ready".into()),
        }),
    ));
    p
}
