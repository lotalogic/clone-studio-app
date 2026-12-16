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

//! The assistant's texts, out of the code: the rules of the system prompt,
//! in English for every assistant language (`prompts/rules/`), and one small
//! file per assistant language (`prompts/lang/<code>.toml`) with its name,
//! the line telling the model to answer in it, the example phrasings the
//! rules quote, and every phrase the app says itself on the assistant's
//! behalf (greeting, sleep and wake, error explanations, devices…).
//!
//! The files are compiled in (`include_str!`). In debug builds,
//! `CLONE_STUDIO_PROMPTS_DIR` names a folder with the same layout, read
//! again each time a text is needed, so a rule can be edited and tried
//! without rebuilding; a file missing there is taken from the embedded
//! set, and a folder that does not parse or check falls back to the
//! embedded files with one log line. Release builds ignore it: the prompt
//! is part of what keeps the assistant on the rails (even though the
//! safety rules are enforced in code).
//!
//! Templates use `{{name}}`: a value the code passes, `ex.<key>` (an
//! example of the language, else English's), `lang.name` or
//! `lang.english_name`. `{{` not followed by a name and `}}` is literal
//! text (the JSON in the rules). Values are inserted as they are, never
//! read again as a template.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// The development override (debug builds only).
pub use cs_lang::PROMPTS_DIR_ENV;

/// The rule paragraphs and the values each may use (besides `ex.*` and
/// `lang.*`).
const RULES: &[(&str, &str, &[&str])] = &[
    ("core", include_str!("../prompts/rules/core.md"), &[]),
    ("cloning", include_str!("../prompts/rules/cloning.md"), &[]),
    (
        "voices_models",
        include_str!("../prompts/rules/voices_models.md"),
        &[],
    ),
    ("stage", include_str!("../prompts/rules/stage.md"), &[]),
    (
        "brain",
        include_str!("../prompts/rules/brain.md"),
        &["what", "where"],
    ),
    (
        "web",
        include_str!("../prompts/rules/web.md"),
        &["how", "sources"],
    ),
    ("web_off", include_str!("../prompts/rules/web_off.md"), &[]),
    ("page", include_str!("../prompts/rules/page.md"), &[]),
];

const LINES: &str = include_str!("../prompts/rules/lines.toml");

/// The short lines (`rules/lines.toml`) and the values each may use.
const LINE_VARS: &[(&str, &[&str])] = &[
    ("name", &["name"]),
    ("unnamed", &[]),
    ("voices.none", &[]),
    ("voices.header", &[]),
    ("voices.line", &["id", "name", "language", "model", "speed"]),
    ("voices.fast", &[]),
    ("voices.slow", &[]),
    ("voices.unavailable", &[]),
    ("voices.assistant", &["name", "id", "model"]),
    ("voices.silent", &[]),
    ("brain.model", &["model"]),
    ("brain.effort", &["effort"]),
    ("brain.here", &[]),
    ("brain.servers", &["vendor"]),
    ("web.own", &[]),
    ("web.app", &["scope"]),
    ("web.sources_stage", &[]),
    ("web.sources_aloud", &[]),
    ("page.shown", &["url", "title"]),
    ("page.state_sign_in", &[]),
    ("page.state_dialog", &[]),
    ("page.state_ready", &[]),
    ("owner.name", &["name"]),
    ("owner.filter_on", &[]),
    ("owner.filter_off", &[]),
    ("owner.no_print", &[]),
    ("owner.tools", &[]),
    ("owner.offer", &[]),
    ("workflow.none", &[]),
    ("developer.line", &[]),
    ("turn.interrupted", &[]),
    ("turn.interrupted_heard", &["heard"]),
    ("turn.recap", &[]),
    ("cli.tools_only", &[]),
    ("turn.recap_user", &[]),
    ("state.rule", &[]),
];

// ------------------------------------------------------------- languages

/// An assistant language: one of the registered codes (`cs_lang`). The
/// rules are the same for all; the language decides the answer language,
/// the examples and the phrases the app says.
pub use cs_lang::Lang as PromptLanguage;

// ------------------------------------------------------------- phrases

macro_rules! phrases {
    ($($(#[$doc:meta])* $v:ident = $key:literal [$($arg:literal),*];)*) => {
        /// A phrase the app says (or shows) itself on the assistant's
        /// behalf, from the assistant language's file (`[phrases]`).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Say { $($(#[$doc])* $v),* }

        impl Say {
            pub const ALL: &'static [Say] = &[$(Say::$v),*];

            /// Its key in `[phrases]` (dotted: `[phrases.error] busy`).
            pub fn key(self) -> &'static str {
                match self { $(Say::$v => $key),* }
            }

            /// The values it takes, as `{{name}}`.
            pub fn args(self) -> &'static [&'static str] {
                match self { $(Say::$v => &[$($arg),*]),* }
            }
        }
    };
}

phrases! {
    /// At launch, with the assistant's voice.
    Greeting = "greeting" [];
    /// Acknowledges a sleep command ("<name>, pause").
    Sleep = "sleep" [];
    /// Acknowledges the name said while asleep, or the name alone.
    Wake = "wake" [];
    /// The word joining the last two choices of a list ("A, B or C").
    Or = "or" [];
    Blocked = "error.blocked" ["cause"];
    BlockedCli = "error.blocked_cli" ["cause"];
    StillBlocked = "error.still_blocked" ["cause"];
    Busy = "error.busy" [];
    Unreachable = "error.unreachable" [];
    OtherError = "error.other" [];
    CauseQuota = "cause.quota_exceeded" [];
    CauseAuth = "cause.auth" [];
    CausePermission = "cause.permission_denied" [];
    CauseModelNotFound = "cause.model_not_found" [];
    CauseEffort = "cause.unsupported_effort" [];
    CauseMemory = "cause.insufficient_memory" [];
    CauseLocalModel = "cause.local_model" [];
    CauseCliNotFound = "cause.cli_not_found" [];
    CauseCliNotLoggedIn = "cause.cli_not_logged_in" [];
    CauseCliTooOld = "cause.cli_too_old" [];
    CauseCliUntested = "cause.cli_untested" [];
    CauseNoModel = "cause.no_model" [];
    CliNotLoggedIn = "cli.not_logged_in" ["program"];
    CliNotFound = "cli.not_found" ["program"];
    CliTooOld = "cli.too_old" ["program"];
    CliUntested = "cli.untested" ["program"];
    CliQuota = "cli.quota_exceeded" ["program"];
    StepLimit = "turn.step_limit" [];
    Malformed = "turn.malformed" [];
    Refused = "turn.refused" [];
    QuotaUntil = "quota.until" ["date", "time"];
    QuotaReached = "quota.reached" [];
    DeviceNoPrevious = "device.no_previous" [];
    DeviceAlready = "device.already" ["device"];
    DeviceOpenFailed = "device.open_failed" ["device", "error", "previous"];
    DeviceHearMe = "device.hear_me" ["device"];
    DeviceRecordWith = "device.record_with" ["device"];
    DeviceListeningOn = "device.listening_on" ["device"];
    DeviceNowUsing = "device.now_using" ["device"];
    DeviceHeardNothing = "device.heard_nothing" ["device", "previous"];
    DeviceListeningWith = "device.listening_with" ["device"];
    DeviceSpeakingOn = "device.speaking_on" ["device"];
    DeviceWhich = "device.which" ["choices"];
    /// Said in place of a device's name: the system default…
    DeviceDefault = "device.default" [];
    /// …or a device no longer listed.
    DevicePrevious = "device.previous" [];
    /// The chosen device stopped working: the system default is used for
    /// now (the choice is kept).
    DeviceInputFallback = "device.input_fallback" ["device", "fallback"];
    DeviceOutputFallback = "device.output_fallback" ["device", "fallback"];
    DeviceBothFallback = "device.both_fallback" ["device", "input", "output"];
    /// The chosen device works again and is used again.
    DeviceBack = "device.back" ["device"];
    /// Said in place of a chosen device's name when it was never listed
    /// this session.
    DeviceChosenInput = "device.chosen_input" [];
    DeviceChosenOutput = "device.chosen_output" [];
    VolumeUnavailable = "volume.unavailable" ["error"];
    VolumeLevel = "volume.level" ["percent"];
    VolumeAsk = "volume.ask" [];
    VoiceSeveral = "voice.several" [];
    VoiceUsing = "voice.using" ["voice"];
    EnableStage = "brains.enable_stage" [];
    DeveloperActive = "developer.active" [];
    DeveloperChooseRepository = "developer.choose_repository" [];
    DeveloperChooseCodex = "developer.choose_codex" [];
    DeveloperSetUp = "developer.set_up" [];
    DeveloperPreview = "developer.preview" [];
    /// Said once when the owner's short utterances are dropped as unsure.
    OwnerUnsure = "owner.unsure" [];
}

/// The phrase in `lang` (English when the language lacks it), with its
/// values filled in.
pub fn say(lang: PromptLanguage, what: Say, args: &[(&str, &str)]) -> String {
    let t = texts();
    match t.phrase(lang, what, args) {
        Ok(s) => s,
        Err(e) => {
            log::warn!("assistant texts: phrase {}: {e}", what.key());
            embedded()
                .phrase(lang, what, args)
                .unwrap_or_else(|_| what.key().to_string())
        }
    }
}

/// `items` as a spoken list: "A, B or C".
pub fn or_list(lang: PromptLanguage, items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} {} {last}", rest.join(", "), say(lang, Say::Or, &[])),
    }
}

/// The format of a day in a spoken date (chrono), for `lang`.
pub fn date_format(lang: PromptLanguage) -> String {
    let t = texts();
    let f = &t.pack(lang).date_format;
    if f.is_empty() {
        t.pack(PromptLanguage::English).date_format.clone()
    } else {
        f.clone()
    }
}

// ------------------------------------------------------------- the texts

/// One assistant language's file.
#[derive(Debug, Clone, Default)]
pub struct Pack {
    pub name: String,
    pub english_name: String,
    pub machine_written: bool,
    pub date_format: String,
    /// Added to the first paragraph: answer in this language.
    pub answer: String,
    pub examples: BTreeMap<String, String>,
    pub phrases: BTreeMap<String, String>,
}

/// Every text, parsed.
#[derive(Debug, Clone)]
pub struct Texts {
    rules: BTreeMap<&'static str, String>,
    lines: BTreeMap<String, String>,
    packs: BTreeMap<&'static str, Pack>,
}

/// The embedded texts, parsed once.
fn embedded() -> Arc<Texts> {
    static EMBEDDED: OnceLock<Arc<Texts>> = OnceLock::new();
    EMBEDDED
        .get_or_init(|| {
            // The embedded files are compiled in and checked by the tests
            // (`the_embedded_texts_are_complete`): this cannot fail in a
            // build whose tests pass.
            #[allow(clippy::expect_used)]
            let t = Texts::load(None).expect("embedded assistant texts");
            Arc::new(t)
        })
        .clone()
}

/// The texts to use now: the override folder in a debug build when it is
/// set and sound, the embedded ones otherwise.
pub fn texts() -> Arc<Texts> {
    #[cfg(debug_assertions)]
    if let Some(dir) = std::env::var_os(PROMPTS_DIR_ENV).filter(|d| !d.is_empty()) {
        static LAST_ERROR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
        let loaded = Texts::load(Some(Path::new(&dir))).and_then(|t| t.check().map(|_| t));
        let mut last = LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner());
        match loaded {
            Ok(t) => {
                *last = None;
                return Arc::new(t);
            }
            Err(e) => {
                if last.as_deref() != Some(e.as_str()) {
                    log::warn!(
                        "assistant texts: {} ignored, using the embedded files: {e}",
                        Path::new(&dir).display()
                    );
                    *last = Some(e);
                }
            }
        }
    }
    embedded()
}

/// A file of the override folder, else the embedded one.
/// Windows line ends (a file checked out by git with `core.autocrlf`, or
/// edited in Notepad) become `\n`, so the prompt is the same everywhere.
fn read(dir: Option<&Path>, rel: &str, embedded: &'static str) -> Result<String, String> {
    let text = match dir.map(|d| d.join(rel)) {
        Some(p) if p.is_file() => {
            std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?
        }
        _ => embedded.to_string(),
    };
    Ok(text.replace("\r\n", "\n"))
}

/// A rule file as prompt text: the leading comment dropped, the lines of a
/// paragraph joined with one space, paragraphs separated by a blank line.
fn paragraphs(src: &str) -> String {
    let mut s = src.trim_start();
    if let Some(rest) = s.strip_prefix("<!--") {
        s = rest.split_once("-->").map(|(_, r)| r).unwrap_or_default();
    }
    s.split("\n\n")
        .map(|p| {
            p.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The string leaves of a TOML table, by dotted key.
fn flatten(
    prefix: &str,
    v: &toml::Value,
    out: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    match v {
        toml::Value::String(s) => {
            out.insert(prefix.to_string(), s.clone());
        }
        toml::Value::Table(t) => {
            for (k, v) in t {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten(&key, v, out)?;
            }
        }
        _ => return Err(format!("{prefix}: not a text")),
    }
    Ok(())
}

fn parse_pack(code: &str, src: &str) -> Result<Pack, String> {
    let v: toml::Table = src.parse().map_err(|e| format!("lang/{code}.toml: {e}"))?;
    let text = |k: &str| {
        v.get(k)
            .and_then(|x| x.as_str())
            .unwrap_or_default()
            .to_string()
    };
    if text("code") != code {
        return Err(format!("lang/{code}.toml: its code is {:?}", text("code")));
    }
    let table = |k: &str| -> Result<BTreeMap<String, String>, String> {
        let mut out = BTreeMap::new();
        if let Some(t) = v.get(k) {
            flatten("", t, &mut out).map_err(|e| format!("lang/{code}.toml [{k}] {e}"))?;
        }
        Ok(out)
    };
    let prompt = table("prompt")?;
    Ok(Pack {
        name: text("name"),
        english_name: text("english_name"),
        machine_written: v
            .get("machine_written")
            .and_then(|x| x.as_bool())
            .unwrap_or(true),
        date_format: text("date_format"),
        answer: prompt.get("answer").cloned().unwrap_or_default(),
        examples: table("examples")?,
        phrases: table("phrases")?,
    })
}

impl Texts {
    /// The texts from `dir` (each file there, else the embedded one), or
    /// the embedded ones.
    pub fn load(dir: Option<&Path>) -> Result<Self, String> {
        let mut rules = BTreeMap::new();
        for (name, src, _) in RULES {
            rules.insert(
                *name,
                paragraphs(&read(dir, &format!("rules/{name}.md"), src)?),
            );
        }
        let lines_src = read(dir, "rules/lines.toml", LINES)?;
        let lines_v: toml::Table = lines_src
            .parse()
            .map_err(|e| format!("rules/lines.toml: {e}"))?;
        let mut lines = BTreeMap::new();
        flatten("", &toml::Value::Table(lines_v), &mut lines)
            .map_err(|e| format!("rules/lines.toml: {e}"))?;
        let mut packs = BTreeMap::new();
        for lang in PromptLanguage::all() {
            let code = lang.code();
            let embedded = cs_lang::embedded_file(code, "language")
                .ok_or_else(|| format!("no language file for {code}"))?;
            let src = read(dir, &format!("lang/{code}.toml"), embedded)?;
            packs.insert(code, parse_pack(code, &src)?);
        }
        Ok(Self {
            rules,
            lines,
            packs,
        })
    }

    pub fn pack(&self, lang: PromptLanguage) -> &Pack {
        static EMPTY: OnceLock<Pack> = OnceLock::new();
        self.packs
            .get(lang.code())
            .or_else(|| self.packs.get("en"))
            .unwrap_or_else(|| EMPTY.get_or_init(Pack::default))
    }

    fn resolve(&self, lang: PromptLanguage, name: &str, args: &[(&str, &str)]) -> Option<String> {
        if let Some((_, v)) = args.iter().find(|(k, _)| *k == name) {
            return Some((*v).to_string());
        }
        let pack = self.pack(lang);
        if let Some(key) = name.strip_prefix("ex.") {
            return pack
                .examples
                .get(key)
                .or_else(|| self.pack(PromptLanguage::English).examples.get(key))
                .cloned();
        }
        match name {
            "lang.name" => Some(pack.name.clone()),
            "lang.english_name" => Some(pack.english_name.clone()),
            "os.name" => Some(OS_NAME.to_string()),
            _ => None,
        }
    }

    fn fill(
        &self,
        lang: PromptLanguage,
        template: &str,
        allowed: &[&str],
        args: &[(&str, &str)],
    ) -> Result<String, String> {
        render(template, |name| {
            let known = allowed.contains(&name)
                || name.starts_with("ex.")
                || name == "lang.name"
                || name == "lang.english_name"
                || name == "os.name";
            if !known {
                return None;
            }
            self.resolve(lang, name, args)
        })
    }

    /// A rule paragraph in `lang`.
    pub fn rule(
        &self,
        lang: PromptLanguage,
        name: &str,
        args: &[(&str, &str)],
    ) -> Result<String, String> {
        let (_, _, allowed) = RULES
            .iter()
            .find(|(n, _, _)| *n == name)
            .ok_or_else(|| format!("no rule {name}"))?;
        let t = self
            .rules
            .get(name)
            .ok_or_else(|| format!("no rule {name}"))?;
        self.fill(lang, t, allowed, args)
            .map_err(|e| format!("rules/{name}.md: {e}"))
    }

    /// A line of `rules/lines.toml`.
    pub fn line(
        &self,
        lang: PromptLanguage,
        key: &str,
        args: &[(&str, &str)],
    ) -> Result<String, String> {
        let (_, allowed) = LINE_VARS
            .iter()
            .find(|(k, _)| *k == key)
            .ok_or_else(|| format!("no line {key}"))?;
        let t = self
            .lines
            .get(key)
            .ok_or_else(|| format!("rules/lines.toml: no {key}"))?;
        self.fill(lang, t, allowed, args)
            .map_err(|e| format!("rules/lines.toml {key}: {e}"))
    }

    /// A phrase in `lang`, else in English.
    pub fn phrase(
        &self,
        lang: PromptLanguage,
        what: Say,
        args: &[(&str, &str)],
    ) -> Result<String, String> {
        let t = self
            .pack(lang)
            .phrases
            .get(what.key())
            .or_else(|| self.pack(PromptLanguage::English).phrases.get(what.key()))
            .ok_or_else(|| format!("no phrase {}", what.key()))?;
        self.fill(lang, t, what.args(), args)
    }

    /// Every rule, line and phrase renders in every language with the
    /// values its code gives, and English and French have every phrase and
    /// example: what makes a text folder usable.
    pub fn check(&self) -> Result<(), String> {
        for lang in PromptLanguage::all() {
            for (name, _, vars) in RULES {
                let args: Vec<(&str, &str)> = vars.iter().map(|v| (*v, "x")).collect();
                self.rule(lang, name, &args)?;
            }
            for (key, vars) in LINE_VARS {
                let args: Vec<(&str, &str)> = vars.iter().map(|v| (*v, "x")).collect();
                self.line(lang, key, &args)?;
            }
            for s in Say::ALL {
                let args: Vec<(&str, &str)> = s.args().iter().map(|v| (*v, "x")).collect();
                self.phrase(lang, *s, &args)
                    .map_err(|e| format!("lang/{}.toml {}: {e}", lang.code(), s.key()))?;
            }
        }
        for code in ["en", "fr"] {
            let lang = PromptLanguage::from_code(code);
            if let Some(missing) = self.missing(lang).first() {
                return Err(format!("lang/{code}.toml lacks {missing}"));
            }
        }
        Ok(())
    }

    /// What `lang`'s file lacks that English has (examples and phrases),
    /// and keys it has that English does not.
    pub fn missing(&self, lang: PromptLanguage) -> Vec<String> {
        let en = self.pack(PromptLanguage::English);
        let pack = self.pack(lang);
        let mut out = Vec::new();
        for k in en.examples.keys() {
            if !pack.examples.contains_key(k) {
                out.push(format!("[examples] {k}"));
            }
        }
        for s in Say::ALL {
            if !pack.phrases.contains_key(s.key()) {
                out.push(format!("[phrases] {}", s.key()));
            }
        }
        for k in pack.examples.keys() {
            if !en.examples.contains_key(k) {
                out.push(format!("unknown [examples] {k}"));
            }
        }
        for k in pack.phrases.keys() {
            if !Say::ALL.iter().any(|s| s.key() == k) {
                out.push(format!("unknown [phrases] {k}"));
            }
        }
        if pack.name.is_empty() || pack.english_name.is_empty() {
            out.push("name or english_name".into());
        }
        out
    }
}

pub use cs_lang::render;

/// The operating system the app runs on, for `{{os.name}}` in a rule: the
/// desktop tools act on this system's apps and windows.
const OS_NAME: &str = if cfg!(target_os = "macos") {
    "macOS"
} else if cfg!(windows) {
    "Windows"
} else {
    "Linux"
};

/// A rule paragraph from the texts in use; the embedded one if the
/// override's is unusable.
pub(crate) fn rule(lang: PromptLanguage, name: &str, args: &[(&str, &str)]) -> String {
    texts().rule(lang, name, args).unwrap_or_else(|e| {
        log::warn!("assistant texts: {e}");
        embedded().rule(lang, name, args).unwrap_or_default()
    })
}

/// A line of `rules/lines.toml` from the texts in use.
pub fn line(key: &str, args: &[(&str, &str)]) -> String {
    let lang = PromptLanguage::English;
    texts().line(lang, key, args).unwrap_or_else(|e| {
        log::warn!("assistant texts: {e}");
        embedded().line(lang, key, args).unwrap_or_default()
    })
}

/// The line telling the model which language to answer in (empty for
/// English).
pub(crate) fn answer_line(lang: PromptLanguage) -> String {
    texts().pack(lang).answer.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_texts_are_complete() {
        let t = Texts::load(None).unwrap();
        t.check().unwrap();
        // Other languages may lack a phrase (English is said instead):
        // reported, not failed.
        for lang in PromptLanguage::all() {
            let missing = t.missing(lang);
            assert!(
                !missing.iter().any(|m| m.starts_with("unknown")),
                "{}: {missing:?}",
                lang.code()
            );
            if !missing.is_empty() {
                eprintln!(
                    "warning: lang/{}.toml lacks {missing:?} (English is used)",
                    lang.code()
                );
            }
        }
    }

    #[test]
    fn every_language_names_itself_and_says_if_reviewed() {
        let t = Texts::load(None).unwrap();
        for lang in PromptLanguage::all() {
            let p = t.pack(lang);
            assert!(!p.name.is_empty() && !p.english_name.is_empty());
            // Only English and French were written by people so far.
            assert_eq!(
                p.machine_written,
                !["en", "fr"].contains(&lang.code()),
                "{}",
                lang.code()
            );
            // Each language but English says which language to answer in.
            assert_eq!(p.answer.is_empty(), lang.code() == "en");
            if lang.code() != "en" {
                assert!(p.answer.contains(&p.english_name), "{}", lang.code());
            }
        }
    }

    #[test]
    fn placeholders_are_named_and_checked() {
        let v = |n: &str| (n == "a").then(|| "{{b}}".to_string());
        // A value is never read again as a template.
        assert_eq!(render("x {{a}} y", v).unwrap(), "x {{b}} y");
        assert!(render("{{b}}", v).unwrap_err().contains("{{b}}"));
        // JSON braces are text.
        assert_eq!(
            render(r#"{"a": {"b": 1}} {{ a }} {{"#, v).unwrap(),
            r#"{"a": {"b": 1}} {{ a }} {{"#
        );
        let t = Texts::load(None).unwrap();
        // A value a rule does not take is refused even when given.
        assert!(t.rule(PromptLanguage::English, "core", &[]).is_ok());
        assert!(t.line(PromptLanguage::English, "voices.line", &[]).is_err());
        assert!(
            t.phrase(PromptLanguage::French, Say::DeviceAlready, &[])
                .is_err()
        );
    }

    #[test]
    fn rendered_texts_have_no_placeholder_left() {
        let t = Texts::load(None).unwrap();
        for lang in PromptLanguage::all() {
            for (name, _, vars) in RULES {
                let args: Vec<(&str, &str)> = vars.iter().map(|v| (*v, "x")).collect();
                let r = t.rule(lang, name, &args).unwrap();
                assert!(!r.contains("{{ex.") && !r.contains("{{lang."), "{name}");
                assert!(
                    !r.contains("<!--") && !r.contains('\n'),
                    "{name}: one paragraph"
                );
            }
        }
    }

    #[test]
    fn language_codes_and_the_registry() {
        assert_eq!(PromptLanguage::from_code("fr-CA"), PromptLanguage::French);
        assert_eq!(
            PromptLanguage::from_code("DE"),
            PromptLanguage::find("de").unwrap()
        );
        assert_eq!(PromptLanguage::from_code("xx"), PromptLanguage::English);
        assert_eq!(PromptLanguage::all().next(), Some(PromptLanguage::English));
        let codes: Vec<_> = PromptLanguage::all().map(|l| l.code()).collect();
        assert_eq!(
            codes,
            [
                "en", "fr", "de", "es", "it", "pt", "nl", "zh", "ja", "ko", "ar", "he"
            ]
        );
        assert_eq!(PromptLanguage::French.native_name(), "Français");
    }

    #[test]
    fn phrases_fall_back_to_english_and_fill_values() {
        assert_eq!(
            say(
                PromptLanguage::French,
                Say::DeviceAlready,
                &[("device", "AirPods")]
            ),
            "J’utilise déjà AirPods."
        );
        assert_eq!(
            or_list(PromptLanguage::French, &["A", "B", "C"]),
            "A, B ou C"
        );
        assert_eq!(or_list(PromptLanguage::English, &["A", "B"]), "A or B");
    }

    #[test]
    fn an_override_folder_replaces_files_and_bad_ones_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("rules")).unwrap();
        std::fs::write(
            dir.path().join("rules/web_off.md"),
            "<!-- c -->\nNo web\nhere.\n\nSecond.",
        )
        .unwrap();
        let t = Texts::load(Some(dir.path())).unwrap();
        t.check().unwrap();
        assert_eq!(
            t.rule(PromptLanguage::English, "web_off", &[]).unwrap(),
            "No web here.\n\nSecond."
        );
        // Untouched files are the embedded ones.
        assert_eq!(
            t.rule(PromptLanguage::English, "page", &[]).unwrap(),
            embedded()
                .rule(PromptLanguage::English, "page", &[])
                .unwrap()
        );
        std::fs::write(dir.path().join("rules/web_off.md"), "{{nope}}").unwrap();
        let bad = Texts::load(Some(dir.path())).unwrap();
        assert!(bad.check().unwrap_err().contains("nope"));
        std::fs::create_dir_all(dir.path().join("lang")).unwrap();
        std::fs::write(dir.path().join("lang/fr.toml"), "code = ").unwrap();
        assert!(Texts::load(Some(dir.path())).is_err());
    }
}
