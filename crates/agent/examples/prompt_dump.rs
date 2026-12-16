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

//! Prints the system prompt of a sample turn for one assistant language
//! (two voices, the stage, a CLI brain, the owner, the web, a page shown):
//! what a turn sends, apart from the workflow context and the developer
//! line the desktop app adds. In a debug build it reads
//! `CLONE_STUDIO_PROMPTS_DIR` like the app, so an edited text can be
//! looked at before trying it.
//!
//! ```sh
//! cargo run -p cs-agent --example prompt_dump -- fr [--variants]
//! CLONE_STUDIO_PROMPTS_DIR=crates/agent/prompts cargo run -p cs-agent --example prompt_dump -- de
//! ```
//!
//! With `--host <name>` and/or `--said "<words>"` (and `--guides <dir>`,
//! a user guides folder), it prints the task guides a request would get
//! instead, after the sample:
//!
//! ```sh
//! cargo run -p cs-agent --example prompt_dump -- fr --host web.whatsapp.com --said "clone la voix d'Alice"
//! ```

use cs_agent::{
    BrainBrief, PromptLanguage, WebAccess, brain_prompt, owner_prompt, page_prompt,
    system_prompt_named, web_prompt,
};

mod sample {
    include!("../tests/fixtures/prompt/sample.rs");
}

fn main() {
    let code = std::env::args().nth(1).unwrap_or_else(|| "fr".into());
    let lang = PromptLanguage::from_code(&code);
    if lang.code() != code {
        eprintln!("{code}: not an assistant language, showing {}", lang.code());
    }
    println!("{}", sample::sample_prompt(lang));
    let args: Vec<String> = std::env::args().collect();
    let value = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let (host, said) = (value("--host"), value("--said"));
    if host.is_some() || said.is_some() {
        let dir = value("--guides").map(std::path::PathBuf::from);
        let set = cs_agent::guides::load(dir.as_deref());
        for (path, why) in &set.invalid {
            eprintln!("invalid guide {}: {why}", path.display());
        }
        let chosen =
            cs_agent::guides::relevant(&set, host.as_deref(), said.as_deref().unwrap_or(""));
        println!("\n=== guides for host {host:?}, words {said:?}");
        println!("{}", cs_agent::guides::prompt(&chosen));
        return;
    }
    if args.get(2).map(String::as_str) != Some("--variants") {
        return;
    }
    // The branches the sample does not take, to compare two versions.
    println!("\n=== no voices, no speech");
    println!("{}", system_prompt_named(lang, "", &[], None));
    println!("\n=== web off / own (no stage)");
    println!("{}", web_prompt(lang, &WebAccess::Off, false));
    println!("{}", web_prompt(lang, &WebAccess::Own, false));
    println!("\n=== owner variants");
    println!("{}", owner_prompt(lang, None, true, false, false));
    println!("{}", owner_prompt(lang, None, false, false, false));
    println!("\n=== page none");
    println!("{}", page_prompt(lang, None));
    println!("\n=== brain local");
    let local = BrainBrief {
        provider_name: "Local model".into(),
        model: "gemma".into(),
        model_name: None,
        effort: None,
        local: true,
        vendor: String::new(),
    };
    println!("{}", brain_prompt(lang, &local));
}
