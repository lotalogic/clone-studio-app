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

//! What each language's files recognise, from table files a translator can
//! read and extend: `crates/lang/tests/recognition/<code>.toml`. Each
//! section lists utterances that must be recognised (`yes`) and near misses
//! that must not (`no`, negations included), checked against the code that
//! decides them in the app (sleep, wake and stop are decided in code).
//!
//! Sections (all optional):
//! - `name_spellings`: how speech to text writes the assistant's name
//!   "Nova" (the tables' name) in this language (a script without Latin
//!   letters).
//! - `[cancel]`, `[back]`: a whole utterance cancels a workflow / goes back.
//! - `[sleep]`, `[wake]` (said while asleep), `[stop]`: yes / no.
//! - `[ordinals]`: utterance = position (1-based) among ten options.
//! - `[numbers]`: utterance = value.
//! - `[models]`: a whole utterance shows the models of a family
//!   (`models_list`): yes / no.
//! - `[device_kind]`: `input` / `output` lists of utterances naming a kind.
//! - `[[concept]]`: `key` (as in the files, e.g. "voice.verbs.listen"),
//!   `mode` "is" (the whole utterance) or "has" (contained), `yes`, `no`.
//! - `[[pattern]]`: `key`, `text`, `slot`, `value` (what the slot took).
//! - `[[voice_message]]`: `text` read as a voice message, with what it took:
//!   `to`, `voice`, `said` (the words to say), `own` (absent: none / false).
//! - `[voice_message_none]`: `no`, utterances that are no voice message.
//! - `gaps`: free notes on what this language does not recognise yet.

use cs_agent::lang::PromptLanguage as Lang;
use cs_agent::voice_commands::{Command, NameMatcher, parse_command};
use cs_server::audio_devices::{DeviceKind, kind_hint};
use cs_server::workflows::voice;

fn files() -> Vec<(Lang, toml::Table)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../lang/tests/recognition");
    let mut out = Vec::new();
    for lang in Lang::all() {
        let p = dir.join(format!("{}.toml", lang.code()));
        if let Ok(src) = std::fs::read_to_string(&p) {
            let t: toml::Table = src
                .parse()
                .unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            out.push((lang, t));
        }
    }
    out
}

fn list<'a>(t: &'a toml::Table, section: &str, key: &str) -> Vec<&'a str> {
    t.get(section)
        .and_then(|s| s.get(key))
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default()
}

fn leak(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

#[test]
fn every_language_recognises_its_table() {
    let mut failures = Vec::new();
    let mut checked = 0usize;
    for (lang, t) in files() {
        let code = lang.code();
        let spellings: Vec<String> = t
            .get("name_spellings")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let name = NameMatcher::new("Nova", &spellings).in_language(lang);
        let mut check = |what: &str, text: &str, want: bool, got: bool| {
            checked += 1;
            if want != got {
                failures.push(format!("{code} {what}: {text:?} expected {want}"));
            }
        };
        for (section, f) in [
            (
                "cancel",
                &(|x: &str| voice::is_cancel(lang, x)) as &dyn Fn(&str) -> bool,
            ),
            ("sleep", &|x: &str| {
                parse_command(x, &name, false) == Some(Command::Sleep)
            }),
            ("wake", &|x: &str| {
                parse_command(x, &name, true) == Some(Command::Wake)
            }),
            ("stop", &|x: &str| {
                cs_agent::handsfree::is_stop_command(x, lang)
            }),
            ("cancel_all", &|x: &str| {
                cs_agent::voice_commands::window_command(x, &name)
                    == Some(cs_agent::voice_commands::WindowCommand::CancelAll)
            }),
            ("models", &|x: &str| {
                matches!(
                    cs_agent::voice_commands::window_command(x, &name),
                    Some(cs_agent::voice_commands::WindowCommand::ShowModels(_))
                )
            }),
            ("back", &|x: &str| {
                let mut s = cs_server::workflows::Step::new(
                    "x",
                    "",
                    "",
                    cs_server::workflows::Expect::Text {
                        label: String::new(),
                        value: String::new(),
                    },
                );
                s.can_back = true;
                matches!(voice::command(&s, x, lang), Some(voice::Spoken::Back))
            }),
        ] {
            for y in list(&t, section, "yes") {
                check(section, y, true, f(y));
            }
            for n in list(&t, section, "no") {
                check(section, n, false, f(n));
            }
        }
        if let Some(o) = t.get("ordinals").and_then(|v| v.as_table()) {
            for (text, n) in o {
                let want = n.as_integer().map(|n| n as usize);
                let got = voice::ordinal(lang, text, 10).map(|i| i + 1);
                checked += 1;
                if want != got {
                    failures.push(format!(
                        "{code} ordinal {text:?}: {got:?}, expected {want:?}"
                    ));
                }
            }
        }
        if let Some(o) = t.get("numbers").and_then(|v| v.as_table()) {
            let lex = cs_lang::lexicon(lang);
            for (text, n) in o {
                let want = n.as_integer().map(|n| n as u64);
                let got = lex.number(text);
                checked += 1;
                if want != got {
                    failures.push(format!(
                        "{code} number {text:?}: {got:?}, expected {want:?}"
                    ));
                }
            }
        }
        for (key, kind) in [("input", DeviceKind::Input), ("output", DeviceKind::Output)] {
            for x in list(&t, "device_kind", key) {
                checked += 1;
                if kind_hint(lang, x) != Some(kind) {
                    failures.push(format!("{code} device kind {x:?}: expected {key}"));
                }
            }
        }
        let lex = cs_lang::lexicon(lang);
        for c in t
            .get("concept")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            let key = c.get("key").and_then(|v| v.as_str()).unwrap_or_default();
            let concept = cs_lang::Concept::new(leak(key));
            assert!(
                !lex.forms(concept).is_empty(),
                "{code}: unknown or empty concept {key}"
            );
            let whole = c.get("mode").and_then(|v| v.as_str()) != Some("has");
            let f = |x: &str| {
                if whole {
                    lex.is(concept, x)
                } else {
                    lex.has(concept, x)
                }
            };
            let yes = c
                .get("yes")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten();
            for y in yes.filter_map(|v| v.as_str()) {
                checked += 1;
                if !f(y) {
                    failures.push(format!("{code} {key}: {y:?} not recognised"));
                }
            }
            let no = c.get("no").and_then(|v| v.as_array()).into_iter().flatten();
            for n in no.filter_map(|v| v.as_str()) {
                checked += 1;
                if f(n) {
                    failures.push(format!("{code} {key}: {n:?} recognised by mistake"));
                }
            }
        }
        for p in t
            .get("pattern")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            let s = |k: &str| p.get(k).and_then(|v| v.as_str()).unwrap_or_default();
            let got = lex
                .pattern(cs_lang::Pattern::new(leak(s("key"))), s("text"))
                .and_then(|c| c.get(s("slot")).map(String::from));
            checked += 1;
            if got.as_deref() != Some(s("value")) {
                failures.push(format!(
                    "{code} pattern {}: {:?} gave {got:?}, expected {:?}",
                    s("key"),
                    s("text"),
                    s("value")
                ));
            }
        }
        for v in t
            .get("voice_message")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(String::from);
            let text = s("text").unwrap_or_default();
            checked += 1;
            let got = cs_agent::voice_commands::voice_message_command(&text, &name);
            let want = (
                s("to"),
                s("voice"),
                s("said"),
                v.get("own").and_then(|x| x.as_bool()).unwrap_or(false),
            );
            let got = got.map(|c| (c.recipient, c.voice, c.text, c.own));
            if got.as_ref() != Some(&want) {
                failures.push(format!(
                    "{code} voice message {text:?}: {got:?}, expected {want:?}"
                ));
            }
        }
        for n in list(&t, "voice_message_none", "no") {
            checked += 1;
            if let Some(c) = cs_agent::voice_commands::voice_message_command(n, &name) {
                failures.push(format!("{code} voice message {n:?} read by mistake: {c:?}"));
            }
        }
    }
    assert!(checked > 0, "no recognition table found");
    assert!(
        failures.is_empty(),
        "{} of {checked} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
