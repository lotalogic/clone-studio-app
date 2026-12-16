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

//! Spoken commands decided in code, never by the language model: putting the
//! assistant to sleep and waking it, by name. A sleeping assistant sends
//! nothing to any model (with a hosted provider, that is privacy and cost):
//! every utterance is transcribed locally and compared with the wake
//! commands only, and anything else is dropped at once.
//!
//! Matching is on the normalised transcript (lower case, no accents, no
//! punctuation) and only on short, command-shaped utterances: the whole
//! utterance, once the assistant's name and a few polite words are taken off
//! its ends, must be one of the phrases below. "Dis-moi comment mettre en
//! pause une vidéo" or "Nova, c'est quoi une pause café ?" are requests
//! for the model, not commands.
//!
//! The name is matched loosely ([`NameMatcher`]): speech-to-text spells a
//! name as it hears it ("Novah", "Nowa", "Nofa", "No va"). The name is the
//! user's (`assistant.name`): there is no default one, and until it is
//! given nothing is matched as the name, so the commands that need it (waking
//! by voice, the named commands an unsure voice verdict lets through) wait
//! for it; the others work without it.
//!
//! [`Gate`] is the state machine around it (asleep or awake, and the
//! `blocked` condition after an error that would repeat on every turn),
//! over a clock the caller gives.

use crate::PromptLanguage;
use crate::lang::{Say, say};
use cs_lang::lex::voice_commands as w;
use cs_lang::{Concept, Lang, Lexicon};
use std::time::Duration;

/// The longest utterance (in words, after normalisation) that can be a
/// command: anything longer is a request.
pub const MAX_COMMAND_WORDS: usize = 8;

/// While blocked, a spoken reminder at most this often; silence otherwise.
pub const BLOCKED_REMINDER_EVERY: Duration = Duration::from_secs(5 * 60);

/// The same transient error is spoken at most once in this window.
pub const TRANSIENT_REPEAT_AFTER: Duration = Duration::from_secs(60);

/// Longest assistant name, in characters.
pub const MAX_NAME_CHARS: usize = 24;

/// What an utterance asks, in code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Sleep,
    Wake,
}

/// The assistant's name, as speech-to-text may write it. Generic over the configured
/// name, with extra spellings the user adds (exact after normalisation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameMatcher {
    /// Phonetic keys of the name and of each extra spelling.
    keys: Vec<String>,
    /// Normalised extra spellings, matched exactly (one or more words).
    extra: Vec<String>,
    /// Edit distance accepted against the name's key.
    tolerance: usize,
    /// Words the name has (a few names are two words), or the longest
    /// extra spelling (a three-character Chinese spelling is three tokens: each character is one).
    name_words: usize,
    /// The language the assistant is called in: its words and English's
    /// are recognised (`files/<code>/voice_commands.toml`).
    lang: Lang,
}

impl NameMatcher {
    pub fn new(name: &str, extra_spellings: &[String]) -> Self {
        let norm = normalise(name);
        let name_key = phonetic_key(&norm.replace(' ', ""));
        let extra: Vec<String> = extra_spellings
            .iter()
            .map(|s| normalise(s))
            .filter(|s| !s.is_empty())
            .collect();
        let mut keys = vec![name_key.clone()];
        keys.extend(extra.iter().map(|e| phonetic_key(&e.replace(' ', ""))));
        let name_words = extra
            .iter()
            .map(|e| e.split(' ').count())
            .chain([norm.split(' ').filter(|w| !w.is_empty()).count()])
            .max()
            .unwrap_or(1)
            .max(1);
        let tolerance = match name_key.chars().count() {
            0..=3 => 0,
            4..=7 => 1,
            _ => 2,
        };
        Self {
            keys,
            extra,
            tolerance,
            name_words,
            // French and English words at once, as every command was read
            // before the language files; callers that know the assistant's
            // language say it with `in_language`.
            lang: Lang::French,
        }
    }

    /// The commands are recognised in `lang` (and English).
    pub fn in_language(mut self, lang: Lang) -> Self {
        self.lang = lang;
        self
    }

    /// The language the commands are recognised in.
    pub fn lang(&self) -> Lang {
        self.lang
    }

    fn lexicon(&self) -> std::sync::Arc<Lexicon> {
        cs_lang::lexicon(self.lang)
    }

    /// Whether `candidate` (normalised, one word or a few joined) is the
    /// name. The first sound must agree and the rest be within the
    /// tolerance: "Nofa" and "Nava" are Nova, "lava" and "novel"
    /// are not.
    pub fn is_name(&self, candidate: &str) -> bool {
        let candidate = candidate.trim();
        if candidate.is_empty() {
            return false;
        }
        if self.extra.iter().any(|e| e == candidate) {
            return true;
        }
        let key = phonetic_key(&candidate.replace(' ', ""));
        if key.is_empty() {
            return false;
        }
        self.keys.iter().enumerate().any(|(i, k)| {
            if key == *k {
                return true;
            }
            // Extra spellings are exact (their key); the name is fuzzy.
            i == 0
                && self.tolerance > 0
                && key.chars().next() == k.chars().next()
                && levenshtein(&key, k) <= self.tolerance
        })
    }

    /// Takes the name off the start and the end of `words` (also when
    /// repeated, or split in two words by speech-to-text: "No va").
    /// Returns the words left and whether a name was found.
    fn strip<'a>(&self, mut words: &'a [&'a str]) -> (&'a [&'a str], bool) {
        let mut found = false;
        loop {
            let mut changed = false;
            for n in (1..=(self.name_words + 1)).rev() {
                if words.len() >= n && self.is_name(&words[..n].join(" ")) {
                    words = &words[n..];
                    found = true;
                    changed = true;
                    break;
                }
            }
            for n in (1..=(self.name_words + 1)).rev() {
                if words.len() >= n && self.is_name(&words[words.len() - n..].join(" ")) {
                    words = &words[..words.len() - n];
                    found = true;
                    changed = true;
                    break;
                }
            }
            if !changed {
                return (words, found);
            }
        }
    }
}

/// Lower case, no accents, letters and digits only, single spaces.
pub fn normalise(text: &str) -> String {
    cs_lang::fold(text)
}

/// A rough sound key: what differs between spellings of the same spoken
/// name is folded. Start: j / dj / g / ch / sh / zh are one sound; end:
/// s / ss / sse / ce / se / z are one sound; y is i, f and ph and w
/// are v; doubled letters count once; a final mute e goes.
pub fn phonetic_key(word: &str) -> String {
    let mut s: String = word
        .chars()
        .filter(|c| c.is_alphanumeric())
        .map(|c| match c {
            'y' => 'i',
            'w' | 'f' => 'v',
            'k' | 'q' => 'c',
            c => c,
        })
        .collect();
    s = s.replace("ph", "v");
    for (from, to) in [
        ("dj", "j"),
        ("ch", "j"),
        ("sh", "j"),
        ("zh", "j"),
        ("dg", "j"),
    ] {
        if let Some(rest) = s.strip_prefix(from) {
            s = format!("{to}{rest}");
            break;
        }
    }
    if let Some(rest) = s.strip_prefix('g')
        && rest.starts_with(['e', 'i'])
    {
        s = format!("j{rest}");
    }
    for (from, to) in [
        ("sse", "s"),
        ("ss", "s"),
        ("ce", "s"),
        ("se", "s"),
        ("z", "s"),
    ] {
        if s.len() > from.len() + 1
            && let Some(rest) = s.strip_suffix(from)
        {
            s = format!("{rest}{to}");
            break;
        }
    }
    // Doubled letters once.
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

/// Plain Levenshtein distance over characters.
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Takes the filler phrases off both ends, repeatedly.
fn strip_fillers<'a>(lex: &Lexicon, mut words: &'a [&'a str]) -> &'a [&'a str] {
    loop {
        let before = words.len();
        for f in lex.forms(w::FILLERS) {
            let n = f.split(' ').count();
            if words.len() >= n && words[..n].join(" ") == f.as_str() {
                words = &words[n..];
            }
            if words.len() >= n && words[words.len() - n..].join(" ") == f.as_str() {
                words = &words[..words.len() - n];
            }
        }
        if words.len() == before {
            return words;
        }
    }
}

/// The command `text` is, if any. `asleep`: only wake commands count, and
/// they need the name (a TV saying "réveille-toi" must not wake it).
/// Awake: sleep commands, with the name, or without it when unambiguous;
/// a wake command (the name alone, "Nova, tu es là ?") is answered by
/// the app too, without a turn. Without a name (the user has not given
/// one) nothing wakes it by voice: the stage's wake control does.
pub fn parse_command(text: &str, name: &NameMatcher, asleep: bool) -> Option<Command> {
    let norm = normalise(text);
    let words: Vec<&str> = norm.split(' ').filter(|w| !w.is_empty()).collect();
    if words.is_empty() || words.len() > MAX_COMMAND_WORDS + name.name_words + 2 {
        return None;
    }
    let lex = name.lexicon();
    let trimmed = strip_fillers(&lex, &words);
    let (core, named) = name.strip(trimmed);
    let core = strip_fillers(&lex, core);
    if core.len() > MAX_COMMAND_WORDS {
        return None;
    }
    let phrase = core.join(" ");
    // The bare name wakes too.
    let wake = named && (phrase.is_empty() || lex.is(w::wake::PHRASES, &phrase));
    if asleep {
        return wake.then_some(Command::Wake);
    }
    if lex.is(w::sleep::ALONE, &phrase) || (named && lex.is(w::sleep::NAMED, &phrase)) {
        return Some(Command::Sleep);
    }
    wake.then_some(Command::Wake)
}

/// Opening or closing the stage window by voice, or turning its live
/// captions on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowCommand {
    Show,
    Hide,
    /// Live captions on (`stage.captions`): "affiche le texte".
    ShowText,
    /// Live captions off: "cache le texte".
    HideText,
    /// The web page shown in place of the assistant view goes away:
    /// "ferme la page", "reviens", "close the page".
    ClosePage,
    /// "Annule tout", "arrête tout", "cancel everything": the workflow,
    /// the clone task, a waiting request and the page, whoever opened it.
    CancelAll,
    /// "Show me the generated audio": the Generate list on the stage.
    ShowGenerated,
    /// "Show me the speech recognition models": the models of a family
    /// (`models_list`'s `family` argument; `None`: every family),
    /// installed and installable, on the stage.
    ShowModels(Option<&'static str>),
    /// "Show me the available voices": the user's voices grouped by name
    /// (with a toggle to group by model) on the stage.
    ShowVoices,
}

/// The user taking control back, decided before anything else reads a
/// request (the step's answers, the interpreter, the brain): one order of
/// the instant core ([`instant_order`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstantOrder {
    /// "Cancel all": the workflow, the task, the page, whoever opened it.
    CancelAll,
    /// "Close the page" while a page is shown: the page, never the step's
    /// own Close (which a bare "close" still presses).
    ClosePage,
    /// A lone cancel word while a workflow waits: that workflow, at any
    /// step (a name field and the file picker included).
    CancelWorkflow,
    /// A stop word with nothing to cancel: the answer stops, no request.
    Stop,
    /// Orders said in one breath, each a cancel, a close or a stop
    /// ("cancel, close the page", "cancel and close") while a workflow
    /// waits: that workflow is cancelled, and the page closed too when one
    /// is shown and named.
    CancelWorkflowAnd { close_page: bool },
    /// "Stop watching" while a discussion watcher runs in the background.
    StopWatching,
    /// "Stop" or "stop outreach" while a batch outreach campaign runs.
    StopOutreach,
}

/// What the instant core knows of the app when it reads an utterance.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InstantFacts {
    /// A workflow is on screen (waiting for the user, or a step at work).
    pub workflow_waiting: bool,
    /// A web page is shown in place of the assistant view.
    pub page_shown: bool,
    /// A spoken command's work goes on in the background
    /// (`cs_server::late`): a cancel word is about it.
    pub work_under_way: bool,
    /// A discussion watcher is active in the background (`watch_discussion`).
    pub watching_discussion: bool,
    /// Automatic replies are active in a watched discussion: a bare "stop" or
    /// "stop the automatic replies" stops them immediately.
    pub auto_replying: bool,
    /// A bounded batch outreach campaign is active: a bare "stop" or "stop
    /// outreach" stops it immediately.
    pub outreach_batch: bool,
}

/// The instant core's order for `text`, in this order: "cancel all", then
/// "close the page" (it names the page, so it wins over a step's generic
/// close), then a cancel word on a waiting workflow (it cancels the
/// workflow, never only the speech), then a stop word. `None`: not one of
/// those; the step's own instant answers and the rest read it.
pub fn instant_order(
    text: &str,
    name: &NameMatcher,
    lang: PromptLanguage,
    facts: InstantFacts,
) -> Option<InstantOrder> {
    match window_command(text, name) {
        Some(WindowCommand::CancelAll) => return Some(InstantOrder::CancelAll),
        Some(WindowCommand::ClosePage) if facts.page_shown => {
            return Some(InstantOrder::ClosePage);
        }
        _ => {}
    }
    let (core, _) = {
        let norm = normalise(text);
        let words: Vec<String> = norm.split(' ').map(String::from).collect();
        let refs: Vec<&str> = words.iter().map(String::as_str).collect();
        let (core, n) = name.strip(&refs);
        (core.join(" "), n)
    };
    let core = if core.is_empty() {
        text.to_string()
    } else {
        core
    };
    if facts.watching_discussion || facts.auto_replying {
        let lex = name.lexicon();
        let norm = normalise(text);
        let words: Vec<&str> = norm.split(' ').filter(|w| !w.is_empty()).collect();
        let (stripped, _) = name.strip(strip_fillers(&lex, &words));
        let phrase = strip_fillers(&lex, stripped).join(" ");
        // The order may go on naming what is watched ("... the discussion
        // with Alice"): a stop form at the start is enough, unless the rest
        // joins a second order, which the compound path reads.
        let starts_stop = |c| {
            lex.strip_start(c, &phrase)
                .is_some_and(|rest| !rest.split_whitespace().any(|w| lex.is_and(w)))
        };
        if !phrase.is_empty()
            && (starts_stop(cs_lang::lex::watch_discussion::STOP)
                || starts_stop(cs_lang::lex::watch_discussion::STOP_AUTO))
        {
            return Some(InstantOrder::StopWatching);
        }
    }
    if facts.outreach_batch {
        let lex = name.lexicon();
        let norm = normalise(text);
        let words: Vec<&str> = norm.split(' ').filter(|w| !w.is_empty()).collect();
        let (stripped, _) = name.strip(strip_fillers(&lex, &words));
        let phrase = strip_fillers(&lex, stripped).join(" ");
        if !phrase.is_empty() && lex.is(cs_lang::lex::outreach::STOP, &phrase) {
            return Some(InstantOrder::StopOutreach);
        }
    }
    if (facts.workflow_waiting || facts.work_under_way)
        && cs_server::workflows::voice::is_cancel(lang, &core)
    {
        return Some(InstantOrder::CancelWorkflow);
    }
    if facts.outreach_batch && crate::handsfree::is_stop_command(&core, lang) {
        return Some(InstantOrder::StopOutreach);
    }
    if facts.auto_replying && crate::handsfree::is_stop_command(&core, lang) {
        return Some(InstantOrder::StopWatching);
    }
    if crate::handsfree::is_stop_command(&core, lang) {
        return Some(InstantOrder::Stop);
    }
    let parts = compound_parts(text, name, lang).filter(|p| p.len() >= 2)?;
    if parts.contains(&Part::CancelAll) {
        return Some(InstantOrder::CancelAll);
    }
    let page = parts.contains(&Part::ClosePage);
    let cancels = parts
        .iter()
        .any(|p| matches!(p, Part::Cancel | Part::ClosePage));
    if facts.workflow_waiting && cancels {
        return Some(InstantOrder::CancelWorkflowAnd {
            close_page: page && facts.page_shown,
        });
    }
    if page && facts.page_shown {
        return Some(InstantOrder::ClosePage);
    }
    Some(InstantOrder::Stop)
}

/// What one part of orders said in one breath is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    CancelAll,
    ClosePage,
    /// A cancel, or a close of what is shown ("close this").
    Cancel,
    Stop,
}

/// The longest utterance read as orders said in one breath.
const MAX_COMPOUND_WORDS: usize = 14;

/// Orders said in one breath: the utterance cut at punctuation and at the
/// joining words (`voice_commands.compound.join`), each part, the name and
/// fillers aside, a cancel, a close, "close the page", "cancel all" or a
/// stop word. `None` when any part is something else.
fn compound_parts(text: &str, name: &NameMatcher, lang: PromptLanguage) -> Option<Vec<Part>> {
    let lex = name.lexicon();
    let mut pieces: Vec<Vec<String>> = Vec::new();
    let mut total = 0;
    for chunk in text.split([',', ';', '.', '!', '?', '\u{2026}']) {
        let norm = normalise(chunk);
        let words: Vec<&str> = norm.split(' ').filter(|w| !w.is_empty()).collect();
        total += words.len();
        let mut cur: Vec<String> = Vec::new();
        let mut i = 0;
        while i < words.len() {
            let two = (i + 1 < words.len()).then(|| format!("{} {}", words[i], words[i + 1]));
            let skip = match two {
                Some(t) if lex.is(w::compound::JOIN, &t) => 2,
                _ if lex.is(w::compound::JOIN, words[i]) => 1,
                _ => 0,
            };
            if skip > 0 {
                pieces.push(std::mem::take(&mut cur));
                i += skip;
            } else {
                cur.push(words[i].to_string());
                i += 1;
            }
        }
        pieces.push(cur);
    }
    if total == 0 || total > MAX_COMPOUND_WORDS {
        return None;
    }
    let mut parts = Vec::new();
    for p in pieces.iter().filter(|p| !p.is_empty()) {
        let refs: Vec<&str> = p.iter().map(String::as_str).collect();
        let (core, _) = name.strip(strip_fillers(&lex, &refs));
        let phrase = strip_fillers(&lex, core).join(" ");
        if phrase.is_empty() {
            continue;
        }
        let part = if lex.is(w::page::CANCEL_ALL, &phrase) {
            Part::CancelAll
        } else if lex.is(w::page::CLOSE, &phrase) {
            Part::ClosePage
        } else if cs_server::workflows::voice::is_cancel(lang, &phrase)
            || lex.is(cs_lang::lex::voice::CLOSE, &phrase)
        {
            Part::Cancel
        } else if crate::handsfree::is_stop_command(&phrase, lang) {
            Part::Stop
        } else {
            return None;
        };
        parts.push(part);
    }
    Some(parts)
}

/// "Affiche-toi", "Nova, cache-toi", "hide yourself", "affiche le
/// texte", "cache le texte": the whole utterance
/// (name and polite words aside) is one of the phrases. Decided in code,
/// like sleep and wake: the window opens at once, without a model.
pub fn window_command(text: &str, name: &NameMatcher) -> Option<WindowCommand> {
    let norm = normalise(text);
    let words: Vec<&str> = norm.split(' ').filter(|w| !w.is_empty()).collect();
    if words.is_empty() || words.len() > MAX_COMMAND_WORDS + name.name_words + 2 {
        return None;
    }
    let lex = name.lexicon();
    let (core, _) = name.strip(strip_fillers(&lex, &words));
    let phrase = strip_fillers(&lex, core).join(" ");
    [
        (w::window::SHOW, WindowCommand::Show),
        (w::window::HIDE, WindowCommand::Hide),
        (w::captions::SHOW, WindowCommand::ShowText),
        (w::captions::HIDE, WindowCommand::HideText),
        (w::page::CLOSE, WindowCommand::ClosePage),
        (w::page::CANCEL_ALL, WindowCommand::CancelAll),
        (
            cs_lang::lex::generated_audio::SHOW,
            WindowCommand::ShowGenerated,
        ),
    ]
    .into_iter()
    .find(|(c, _)| lex.is(*c, &phrase))
    .map(|(_, cmd)| cmd)
    .or_else(|| models_command(&lex, &phrase))
    .or_else(|| voices_command(&lex, &phrase))
}

/// "Affiche moi les voix disponibles", "show me the available voices":
/// a verb of showing followed by the voices phrase.
fn voices_command(lex: &cs_lang::Lexicon, phrase: &str) -> Option<WindowCommand> {
    use cs_lang::lex::voices_list as v;
    let rest = lex.strip_start(v::SHOW, phrase)?;
    lex.is(v::VOICES, &rest)
        .then_some(WindowCommand::ShowVoices)
}

/// "Show me the voice models", "liste les modèles de transcription": a
/// verb of showing, then one family's words (or the models of every
/// family). The family is `models_list`'s argument.
fn models_command(lex: &cs_lang::Lexicon, phrase: &str) -> Option<WindowCommand> {
    use cs_lang::lex::models_list as m;
    // Without a verb, a family named alone ("the STT models?") asks for its
    // list too; "models" alone does not.
    let (rest, verb) = match lex.strip_start(m::SHOW, phrase) {
        Some(r) => (r, true),
        None => (phrase.to_string(), false),
    };
    let every = verb.then_some((m::EVERY, None));
    every
        .into_iter()
        .chain([
            (m::VOICE, Some("voice")),
            (m::SPEECH_TO_TEXT, Some("speech_to_text")),
            (m::LANGUAGE, Some("language")),
            (m::CLEANER, Some("cleaner")),
            (m::VOICE_DETECTOR, Some("voice_detector")),
        ])
        .find(|(c, _)| lex.is(*c, &rest))
        .map(|(_, f)| WindowCommand::ShowModels(f))
}

/// A command decided in code (sleep, wake, the window, the captions, the
/// page, a stop word) said *with the assistant's name*: what an unsure
/// voice verdict may let through (`owner_gate`), because a stranger's
/// short phrase rarely starts with the name and these commands are cheap
/// and harmless.
pub fn is_named_command(text: &str, name: &NameMatcher) -> bool {
    let norm = normalise(text);
    let words: Vec<&str> = norm.split(' ').filter(|w| !w.is_empty()).collect();
    if words.is_empty() || words.len() > MAX_COMMAND_WORDS + name.name_words + 2 {
        return false;
    }
    let lex = name.lexicon();
    let (core, named) = name.strip(strip_fillers(&lex, &words));
    if !named {
        return false;
    }
    let core = strip_fillers(&lex, core).join(" ");
    parse_command(text, name, false).is_some()
        || parse_command(text, name, true).is_some()
        || window_command(text, name).is_some()
        || crate::handsfree::is_stop_command(&core, name.lang)
}

/// The utterance starts with the assistant's name ("Nova, utilise la
/// nouvelle voix"), fillers before it allowed ("hé Nova").
pub fn starts_with_name(text: &str, name: &NameMatcher) -> bool {
    let norm = normalise(text);
    let words: Vec<&str> = norm.split(' ').filter(|w| !w.is_empty()).collect();
    let words = strip_fillers(&name.lexicon(), &words);
    let n = name.name_words.max(1);
    (1..=n + 1).any(|k| words.len() >= k && name.is_name(&words[..k].join(" ")))
}

/// The words of a short utterance, normalised, the name and polite words
/// off its ends; `None` when it has more than `max_words` left.
pub fn command_core(text: &str, name: &NameMatcher, max_words: usize) -> Option<String> {
    let norm = normalise(text);
    let words: Vec<&str> = norm.split(' ').filter(|w| !w.is_empty()).collect();
    let lex = name.lexicon();
    let (core, _) = name.strip(strip_fillers(&lex, &words));
    let core = strip_fillers(&lex, core);
    (!core.is_empty() && core.len() <= max_words).then(|| core.join(" "))
}

/// A transport command for the clip the user asked to hear
/// (`files/<code>/playback.toml`): what acts on that playback only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Stop,
    Pause,
    Resume,
}

impl Transport {
    /// For the log.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stop => "stop",
            Self::Pause => "pause",
            Self::Resume => "resume",
        }
    }
}

/// "Stop", "Nova, mets en pause", "reprends s'il te plaît": the whole
/// utterance (the name and the fillers off its ends) is one transport
/// form, said alone or repeated ("stop stop"). Anything longer is not one:
/// a sentence over a clip keeps the clip guard's strict rule.
pub fn transport_command(text: &str, name: &NameMatcher) -> Option<Transport> {
    use cs_lang::lex::playback as p;
    let norm = normalise(text);
    let words: Vec<&str> = norm.split(' ').filter(|w| !w.is_empty()).collect();
    if words.is_empty() || words.len() > MAX_COMMAND_WORDS + name.name_words + 2 {
        return None;
    }
    let lex = name.lexicon();
    let (core, _) = name.strip(strip_fillers(&lex, &words));
    let core = strip_fillers(&lex, core);
    if core.is_empty() {
        return None;
    }
    let phrase = core.join(" ");
    let kinds = [
        (p::STOP, Transport::Stop),
        (p::PAUSE, Transport::Pause),
        (p::RESUME, Transport::Resume),
    ];
    let one = |s: &str| kinds.iter().find(|(c, _)| lex.is(*c, s)).map(|(_, t)| *t);
    if let Some(t) = one(&phrase) {
        return Some(t);
    }
    // "Stop stop", "pause pause": one word said again.
    let first = one(core[0])?;
    (core.len() <= 3 && core.iter().all(|w| one(w) == Some(first))).then_some(first)
}

/// A move in the session's history, said (`files/<code>/history.toml`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryCommand {
    Back,
    Forward,
    /// "Montre l'historique", "qu'est-ce que j'ai fait".
    List,
    /// "Reviens à la sélection": back to the last place of this workflow.
    BackTo(&'static str),
}

/// "Retour", "écran précédent", "suivant", "reviens à la liste", "montre
/// l'historique": the whole utterance (the name and fillers off its ends).
pub fn history_command(text: &str, name: &NameMatcher) -> Option<HistoryCommand> {
    use cs_lang::lex::history as h;
    let phrase = command_core(text, name, MAX_COMMAND_WORDS)?;
    let lex = name.lexicon();
    [
        (h::BACK, HistoryCommand::Back),
        (h::FORWARD, HistoryCommand::Forward),
        (h::LIST, HistoryCommand::List),
        (h::TO_FILES, HistoryCommand::BackTo("open_files")),
        (h::TO_LIST, HistoryCommand::BackTo("generated_audio")),
        (h::TO_EDITOR, HistoryCommand::BackTo("audio_workbench")),
    ]
    .into_iter()
    .find(|(c, _)| lex.is(*c, &phrase))
    .map(|(_, cmd)| cmd)
}

/// Commands addressed to the host, including when the current brain is blocked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostCommand {
    SourceEditing,
    LaunchPreview,
    SpeechLatency,
    Current,
    Configure,
    AssistantVoice(String),
    List,
    /// The models of one provider, by its id (`cs_server::brains`).
    ListOf(String),
    Switch(String),
}

/// The rest of `phrase` after one of `c`'s forms and a space, longest
/// form first (`None` when none starts it).
fn after_form<'a>(lex: &Lexicon, c: Concept, phrase: &'a str) -> Option<&'a str> {
    let mut forms = lex.forms(c).to_vec();
    forms.sort_by_key(|f| std::cmp::Reverse(f.len()));
    forms
        .iter()
        .find_map(|f| phrase.strip_prefix(f.as_str())?.strip_prefix(' '))
}

pub fn host_command(text: &str, name: &NameMatcher) -> Option<HostCommand> {
    use w::host;
    let normalized = normalise(text);
    let words: Vec<_> = normalized.split_whitespace().collect();
    let lex = name.lexicon();
    let (core, _) = name.strip(strip_fillers(&lex, &words));
    let core = strip_fillers(&lex, core);
    if core.len() > 16 {
        return None;
    }
    let phrase = core.join(" ");
    // A capability question ends at the object. A request that continues
    // with a specific edit must reach the coding assistant.
    if lex
        .forms(host::SOURCE_EDIT)
        .iter()
        .filter_map(|f| phrase.strip_prefix(f.as_str())?.strip_prefix(' '))
        .any(|object| lex.is(host::SOURCE_OBJECTS, object))
    {
        return Some(HostCommand::SourceEditing);
    }
    if let Some(voice) = after_form(&lex, host::USE_VOICE, &phrase) {
        return Some(HostCommand::AssistantVoice(voice.to_owned()));
    }
    // The list of one provider's models: the request without the
    // provider's name is one of the forms, whatever the provider (its
    // names are the lexicon's).
    if let Some((provider, rest)) = cs_server::brains::provider_and_rest(lex.lang(), &phrase)
        && lex.is(host::LIST_BRAINS_OF, &rest)
    {
        return Some(HostCommand::ListOf(provider.into()));
    }
    for (c, cmd) in [
        (host::LAUNCH_PREVIEW, HostCommand::LaunchPreview),
        (host::SPEECH_LATENCY, HostCommand::SpeechLatency),
        (host::CONFIGURE, HostCommand::Configure),
        (host::LIST_BRAINS, HostCommand::List),
        (host::CURRENT_BRAIN, HostCommand::Current),
    ] {
        if lex.is(c, &phrase) {
            return Some(cmd);
        }
    }
    after_form(&lex, host::SWITCH, &phrase)
        .filter(|s| !s.is_empty())
        .map(|s| HostCommand::Switch(s.into()))
}

/// The utterance opens (the name and fillers aside) with a question for a
/// named AI ("ask ChatGPT to …", `ask_brain.toml`): the one-off question
/// workflow `ask_brain`, started in code with the utterance as its request.
/// No length limit: the question is the rest of the utterance.
pub fn asks_a_brain(text: &str, name: &NameMatcher) -> bool {
    let normalized = normalise(text);
    let words: Vec<_> = normalized.split_whitespace().collect();
    let lex = name.lexicon();
    let (core, _) = name.strip(strip_fillers(&lex, &words));
    let core = strip_fillers(&lex, core);
    cs_server::workflows::ask_brain::read(lex.lang(), &core.join(" ")).is_some_and(|a| a.at == 0)
}

// ---------------------------------------------------------------- gate

/// An error that will happen again on every turn until the user fixes it:
/// quota, key, permission, model, memory, missing brain. A turn ending with
/// one of these blocks the next utterances.
pub fn is_blocking_error(kind: &str) -> bool {
    matches!(
        kind,
        "quota-exceeded"
            | "auth"
            | "permission-denied"
            | "model-not-found"
            | "unsupported-effort"
            | "insufficient-memory"
            | "not-configured"
            | "local-model"
            // The CLI providers (`crate::cli`): missing, signed out, too old.
            | "cli-not-found"
            | "cli-not-logged-in"
            | "cli-too-old"
            | "cli-untested"
    )
}

/// An error that may pass by itself: said once, never blocks.
pub fn is_transient_error(kind: &str) -> bool {
    matches!(
        kind,
        "rate-limited" | "overloaded" | "server" | "network" | "timeout" | "interrupted"
    )
}

/// What the app says itself, without any model: the acknowledgements and
/// the explanations of errors, in the assistant's language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phrase {
    Asleep,
    Awake,
    /// The first failure of a blocking error.
    Blocked,
    /// A later utterance while blocked.
    StillBlocked,
    Transient,
    OtherError,
}

/// The sentence for `phrase`; `kind` is the error kind for the error
/// phrases.
pub fn phrase(lang: PromptLanguage, phrase: Phrase, kind: &str) -> String {
    phrase_for(lang, phrase, kind, None)
}

/// A CLI provider's blocking error, naming its command (`claude`,
/// `codex`): the cause and what to do, which is not in the settings.
fn cli_cause(lang: PromptLanguage, kind: &str, program: &str) -> Option<String> {
    let what = match kind {
        "cli-not-logged-in" => Say::CliNotLoggedIn,
        "cli-not-found" => Say::CliNotFound,
        "cli-too-old" => Say::CliTooOld,
        "cli-untested" => Say::CliUntested,
        "quota-exceeded" => Say::CliQuota,
        _ => return None,
    };
    Some(say(lang, what, &[("program", program)]))
}

/// The cause of a blocking error, as said after "I can't answer:".
fn cause(kind: &str) -> Say {
    match kind {
        "quota-exceeded" => Say::CauseQuota,
        "auth" => Say::CauseAuth,
        "permission-denied" => Say::CausePermission,
        "model-not-found" => Say::CauseModelNotFound,
        "unsupported-effort" => Say::CauseEffort,
        "insufficient-memory" => Say::CauseMemory,
        "local-model" => Say::CauseLocalModel,
        "cli-not-found" => Say::CauseCliNotFound,
        "cli-not-logged-in" => Say::CauseCliNotLoggedIn,
        "cli-too-old" => Say::CauseCliTooOld,
        "cli-untested" => Say::CauseCliUntested,
        _ => Say::CauseNoModel,
    }
}

/// Why a provider gave no answer, as said after "<provider> could not
/// answer:" (a one-off question, `ask_brain`): the cause of a blocking
/// error, the busy or unreachable line of a passing one, else the generic
/// error line. From the same sentences as the assistant's own errors.
pub fn cause_line(lang: PromptLanguage, kind: &str) -> String {
    if is_blocking_error(kind) {
        say(lang, cause(kind), &[])
    } else if is_transient_error(kind) {
        phrase(lang, Phrase::Transient, kind)
    } else {
        say(lang, Say::OtherError, &[])
    }
}

/// [`phrase`], with the command of the active CLI provider when there is
/// one, so a CLI error is explained with its own remedy. The sentences are
/// the assistant language's (`prompts/lang/<code>.toml`, `[phrases]`).
pub fn phrase_for(
    lang: PromptLanguage,
    phrase: Phrase,
    kind: &str,
    program: Option<&str>,
) -> String {
    if let Some(c) = program.and_then(|p| cli_cause(lang, kind, p))
        && matches!(phrase, Phrase::Blocked | Phrase::StillBlocked)
    {
        let what = if phrase == Phrase::Blocked {
            Say::BlockedCli
        } else {
            Say::StillBlocked
        };
        return say(lang, what, &[("cause", &c)]);
    }
    let cause = || say(lang, cause(kind), &[]);
    match phrase {
        Phrase::Asleep => say(lang, Say::Sleep, &[]),
        Phrase::Awake => say(lang, Say::Wake, &[]),
        Phrase::Blocked => say(lang, Say::Blocked, &[("cause", &cause())]),
        Phrase::StillBlocked => say(lang, Say::StillBlocked, &[("cause", &cause())]),
        Phrase::Transient => match kind {
            "rate-limited" | "overloaded" | "server" => say(lang, Say::Busy, &[]),
            _ => say(lang, Say::Unreachable, &[]),
        },
        Phrase::OtherError => say(lang, Say::OtherError, &[]),
    }
}

/// Why the gate refuses turns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    /// The error kind (`AssistantErrorKind`).
    pub kind: String,
    /// The provider's message, English.
    pub message: String,
    /// When it began, on the caller's clock.
    pub since: Duration,
}

/// What to do with one usable utterance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// A turn for the model, with this text.
    Turn(String),
    /// Asleep now; say the phrase if any.
    Sleep(Option<Phrase>),
    /// Awake now; say the phrase if any.
    Wake(Option<Phrase>),
    /// Awake already and called by name: answer "I'm here", no turn.
    Present(Option<Phrase>),
    /// Asleep, not a wake command: dropped, nothing kept.
    IgnoredAsleep,
    /// Blocked: no turn; a reminder this time or nothing.
    Blocked(Option<Phrase>),
}

/// What to do after a turn ended with an error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorReaction {
    /// Blocked from now on; say why.
    Block(Phrase),
    /// Say it (transient, or another error), once in a while.
    Say(Phrase),
    /// Already said recently.
    Quiet,
}

/// Sleep, wake and the blocked condition. Pure: the caller gives the time
/// and does the talking.
#[derive(Debug, Clone, Default)]
pub struct Gate {
    asleep: bool,
    blocked: Option<Blocked>,
    last_reminder: Option<Duration>,
    last_said: Option<(String, Duration)>,
}

impl Gate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn asleep(&self) -> bool {
        self.asleep
    }

    pub fn blocked(&self) -> Option<&Blocked> {
        self.blocked.as_ref()
    }

    /// Asleep or awake by a click (or hands-free off: awake). Returns
    /// whether it changed.
    pub fn set_asleep(&mut self, asleep: bool) -> bool {
        let changed = self.asleep != asleep;
        self.asleep = asleep;
        changed
    }

    /// The cause was fixed (settings changed, a test connection succeeded,
    /// the user asked to retry). Returns whether it was blocked.
    pub fn unblock(&mut self) -> bool {
        self.last_reminder = None;
        self.blocked.take().is_some()
    }

    /// One usable utterance (already judged real speech).
    pub fn decide(
        &mut self,
        text: &str,
        name: &NameMatcher,
        acknowledge: bool,
        now: Duration,
    ) -> Decision {
        let ack = |p: Phrase| acknowledge.then_some(p);
        match parse_command(text, name, self.asleep) {
            Some(Command::Wake) if self.asleep => {
                self.asleep = false;
                return Decision::Wake(ack(Phrase::Awake));
            }
            Some(Command::Wake) => return Decision::Present(ack(Phrase::Awake)),
            Some(Command::Sleep) => {
                self.asleep = true;
                return Decision::Sleep(ack(Phrase::Asleep));
            }
            None if self.asleep => return Decision::IgnoredAsleep,
            None => {}
        }
        if self.blocked.is_some() {
            let due = self
                .last_reminder
                .is_none_or(|t| now.saturating_sub(t) >= BLOCKED_REMINDER_EVERY);
            if due {
                self.last_reminder = Some(now);
                return Decision::Blocked(Some(Phrase::StillBlocked));
            }
            return Decision::Blocked(None);
        }
        Decision::Turn(text.trim().to_string())
    }

    /// A turn ended with error `kind` (`message` for the record).
    pub fn on_error(&mut self, kind: &str, message: &str, now: Duration) -> ErrorReaction {
        if kind == "cancelled" {
            return ErrorReaction::Quiet;
        }
        if is_blocking_error(kind) {
            self.blocked = Some(Blocked {
                kind: kind.to_string(),
                message: message.to_string(),
                since: now,
            });
            // The explanation counts as the first reminder.
            self.last_reminder = Some(now);
            return ErrorReaction::Block(Phrase::Blocked);
        }
        let repeat = self
            .last_said
            .as_ref()
            .is_some_and(|(k, t)| k == kind && now.saturating_sub(*t) < TRANSIENT_REPEAT_AFTER);
        if repeat {
            return ErrorReaction::Quiet;
        }
        self.last_said = Some((kind.to_string(), now));
        ErrorReaction::Say(if is_transient_error(kind) {
            Phrase::Transient
        } else {
            Phrase::OtherError
        })
    }

    /// A turn succeeded: forget the transient error said last.
    pub fn on_success(&mut self) {
        self.last_said = None;
    }
}

/// A name the user may give the assistant: 1 to 24 characters, letters
/// (any script), with inner spaces, hyphens or apostrophes.
pub fn valid_name(name: &str) -> bool {
    let n = name.trim();
    let count = n.chars().count();
    if name.chars().any(char::is_control) {
        return false;
    }
    (1..=MAX_NAME_CHARS).contains(&count)
        && n.chars().next().is_some_and(char::is_alphabetic)
        && n.chars()
            .all(|c| c.is_alphabetic() || c == ' ' || c == '-' || c == '\'' || c == '\u{2019}')
        && !normalise(n).is_empty()
}

pub fn volume_request(
    text: &str,
    name: &NameMatcher,
    pending: bool,
) -> Option<crate::volume::Request> {
    volume_request_in_context(text, name, pending, false)
}

pub fn volume_request_in_context(
    text: &str,
    name: &NameMatcher,
    pending: bool,
    slider_visible: bool,
) -> Option<crate::volume::Request> {
    use cs_lang::lex::volume as v;
    let lang = name.lang;
    let lex = name.lexicon();
    let percentage = |t: &str| crate::volume::percentage(lang, t);
    // Preserve the percent unit before general speech normalization drops
    // punctuation: "%" becomes the language's word for it.
    let unit = lex.forms(v::PERCENT).first().cloned().unwrap_or_default();
    let normalized = normalise(&text.replace('%', &format!(" {unit} ")));
    let words: Vec<_> = normalized.split_whitespace().collect();
    let (core, _) = name.strip(strip_fillers(&lex, &words));
    let phrase = strip_fillers(&lex, core).join(" ");
    let pronoun = |s: &str| {
        lex.forms(v::PRONOUN).iter().any(|p| {
            s.strip_prefix(p.as_str())
                .is_some_and(|r| r.starts_with(' '))
        })
    };
    let phrase = if pending || slider_visible {
        lex.forms(v::CORRECTION)
            .iter()
            .find_map(|prefix| phrase.strip_prefix(prefix.as_str())?.strip_prefix(' '))
            .filter(|target| percentage(target).is_some())
            .unwrap_or(&phrase)
    } else {
        &phrase
    };
    // A bare number can correct the last setting while the slider is still visible.
    let contextual = slider_visible && (pronoun(phrase) || percentage(phrase).is_some());
    let command = if (pending || contextual) && pronoun(phrase) {
        lex.forms(v::CORRECTION_SPLIT)
            .iter()
            .find_map(|n| phrase.rsplit_once(format!(" {n} ").as_str()))
            .filter(|(_, correction)| pronoun(correction))
            .map_or(phrase, |(_, correction)| correction)
    } else {
        phrase
    };
    let response = crate::volume::request(lang, command, pending || contextual)?;
    if matches!(response, crate::volume::Request::Set(_))
        && text
            .replace('−', "-")
            .as_bytes()
            .windows(2)
            .any(|w| w[0] == b'-' && w[1].is_ascii_digit())
    {
        return Some(crate::volume::Request::Invalid);
    }
    Some(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handsfree::{Ear, Moment, TurnTaking};

    fn nova() -> NameMatcher {
        NameMatcher::new("Nova", &[])
    }

    #[test]
    fn fuzzy_name_positives_and_negatives() {
        let m = nova();
        for yes in [
            "nova", "novah", "novva", "nowa", "nofa", "nava", "no va", "novas",
        ] {
            assert!(m.is_name(yes), "{yes} should be the name");
        }
        for no in [
            "lava", "novel", "nouveau", "bravo", "noir", "nous", "ova", "",
        ] {
            assert!(!m.is_name(no), "{no} should not be the name");
        }
        // The folded sounds: a name starting with j and ending with s (an
        // invented one), as speech-to-text spells it.
        let m = NameMatcher::new("Juvis", &[]);
        for yes in [
            "juvis", "juvisse", "djuvis", "chuvis", "shuvis", "juviss", "juvys", "juviz", "jufis",
            "juvi", "ju vis",
        ] {
            assert!(m.is_name(yes), "{yes} should be the name");
        }
        for no in [
            "service", "paris", "jus", "jupe", "avis", "juste", "jules", "jaune",
        ] {
            assert!(!m.is_name(no), "{no} should not be the name");
        }
        // Generic: another name, with its own extra spellings.
        let m = NameMatcher::new("Alfred", &["Al fred".into(), "Halfred".into()]);
        for yes in [
            "alfred", "alfredo", "alfrede", "al fred", "halfred", "alvred",
        ] {
            assert!(m.is_name(yes), "{yes}");
        }
        for no in ["alors", "afraid", "alfa", "fred"] {
            assert!(!m.is_name(no), "{no}");
        }
        // Short names are exact.
        let m = NameMatcher::new("Max", &[]);
        assert!(m.is_name("max") && !m.is_name("mas") && !m.is_name("mix"));
        // Accents and case are normalised.
        let m = NameMatcher::new("Élodie", &[]);
        assert!(m.is_name(&normalise("ÉLODIE")) && m.is_name("elodi"));
    }

    #[test]
    fn sleep_commands() {
        let m = nova();
        for s in [
            "Nova, mets-toi en pause.",
            "Nova pause",
            "Nova, en veille.",
            "Nova, dors.",
            "Nova, arrête d'écouter.",
            "Mets-toi en pause.",
            "Mets-toi en pause, s'il te plaît.",
            "Go to sleep, Nova.",
            "Nova, stop listening.",
            "Nova, pause.",
            "Stop listening.",
            "Nowa, pause !",
            "Nofa mets toi en veille",
            "Nova, Nova, pause.",
            "Hey Nova, go to sleep now.",
            "Arrête d'écouter Novah.",
        ] {
            assert_eq!(parse_command(s, &m, false), Some(Command::Sleep), "{s}");
        }
        for s in [
            "Dis-moi comment mettre en pause une vidéo.",
            "Nova, c'est quoi une pause café ?",
            "Pause.",
            "Dors.",
            "En veille.",
            "Nova, mets la vidéo en pause.",
            "Mets-toi en pause et dis-moi l'heure.",
            "Nova, est-ce que tu peux arrêter d'écouter la radio quand je parle ?",
            "Service, pause.",
            "J'arrive, pause.",
            "Paris pause",
            "",
            "Nova",
        ] {
            assert_ne!(parse_command(s, &m, false), Some(Command::Sleep), "{s}");
        }
    }

    #[test]
    fn wake_commands_need_the_name_while_asleep() {
        let m = nova();
        for s in [
            "Nova, réveille-toi.",
            "Nova réveil",
            "Nova, reviens.",
            "Nova, tu es là ?",
            "Réveille-toi Nova.",
            "Wake up Nova.",
            "Nova, wake up.",
            "Nova.",
            "Nova !",
            "Hey Nova!",
            "Nofa, tu es là ?",
            "Nava ?",
        ] {
            assert_eq!(parse_command(s, &m, true), Some(Command::Wake), "{s}");
        }
        for s in [
            "Réveille-toi.",
            "Wake up!",
            "Tu es là ?",
            "Nova, quelle heure est-il ?",
            "Nova, mets-toi en pause.",
            "Le service, réveille-toi.",
            "Paris, réveille-toi.",
            "Ravi de te voir",
            "Gare vite la voiture",
            "J'arrive !",
            "",
        ] {
            assert_eq!(parse_command(s, &m, true), None, "{s}");
        }
        // Awake, the name alone or "are you there" is a presence check.
        assert_eq!(parse_command("Nova ?", &m, false), Some(Command::Wake));
        assert_eq!(
            parse_command("Nova, quelle heure est-il ?", &m, false),
            None
        );
    }

    #[test]
    fn without_a_name_only_the_unnamed_commands_work() {
        let m = NameMatcher::new("", &[]);
        assert!(!m.is_name("nova") && !m.is_name(""));
        // Nothing wakes it by voice (a TV must not), the control does.
        for said in ["Réveille-toi.", "Wake up.", "Nova", "Tu es là ?"] {
            assert_eq!(parse_command(said, &m, true), None, "{said}");
        }
        // Sleep without the name still works; nothing is a named command.
        assert_eq!(
            parse_command("Mets-toi en pause.", &m, false),
            Some(Command::Sleep)
        );
        assert!(!is_named_command("Réveille-toi.", &m));
        assert!(!starts_with_name("Nova, utilise la nouvelle voix", &m));
    }

    #[test]
    fn extra_spellings_from_settings() {
        let m = NameMatcher::new("Nova", &["Noé-Va".into()]);
        assert!(m.is_name("noe va"));
        assert_eq!(
            parse_command("Noé-Va, réveille-toi.", &m, true),
            Some(Command::Wake)
        );
        assert_eq!(parse_command("Noé, réveille-toi.", &m, true), None);
    }

    #[test]
    fn long_or_embedded_phrases_are_never_commands() {
        let m = nova();
        let long = "Nova, mets-toi en pause pendant que je vais chercher le café dans la cuisine";
        assert_eq!(parse_command(long, &m, false), None);
        assert_eq!(parse_command(long, &m, true), None);
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    /// The fake provider: counts what would have reached a model.
    #[derive(Default)]
    struct FakeProvider {
        received: Vec<String>,
    }

    impl FakeProvider {
        fn handle(&mut self, d: &Decision) {
            if let Decision::Turn(t) = d {
                self.received.push(t.clone());
            }
        }
    }

    #[test]
    fn nothing_reaches_the_provider_while_asleep() {
        let m = nova();
        let mut g = Gate::new();
        let mut p = FakeProvider::default();
        let script: &[(&str, Decision)] = &[
            (
                "Quelle heure est-il ?",
                Decision::Turn("Quelle heure est-il ?".into()),
            ),
            (
                "Nova, mets-toi en pause.",
                Decision::Sleep(Some(Phrase::Asleep)),
            ),
            ("Quelle heure est-il ?", Decision::IgnoredAsleep),
            ("Mon numéro de carte est 4970 1234", Decision::IgnoredAsleep),
            ("Réveille-toi.", Decision::IgnoredAsleep),
            ("Nova, pause.", Decision::IgnoredAsleep),
            ("Service !", Decision::IgnoredAsleep),
            ("Novah, réveille-toi.", Decision::Wake(Some(Phrase::Awake))),
            ("Et maintenant ?", Decision::Turn("Et maintenant ?".into())),
        ];
        for (i, (text, expected)) in script.iter().enumerate() {
            let d = g.decide(text, &m, true, secs(i as u64));
            assert_eq!(&d, expected, "{text}");
            p.handle(&d);
        }
        assert_eq!(p.received, ["Quelle heure est-il ?", "Et maintenant ?"]);
        // Without acknowledgements, the same transitions, silently.
        let mut g = Gate::new();
        assert_eq!(
            g.decide("Nova pause", &m, false, secs(0)),
            Decision::Sleep(None)
        );
        assert!(g.asleep());
        assert_eq!(g.decide("Nova", &m, false, secs(1)), Decision::Wake(None));
        assert_eq!(
            g.decide("Nova ?", &m, true, secs(2)),
            Decision::Present(Some(Phrase::Awake))
        );
        // A click wakes too.
        g.set_asleep(true);
        assert!(g.set_asleep(false) && !g.asleep());
    }

    #[test]
    fn the_acknowledgement_is_not_heard_as_a_new_utterance() {
        // Half-duplex: the acknowledgement plays like any answer (the slot
        // is held while it is generated, the sound counts while it plays),
        // so the detector is deaf through it and for the echo tail.
        let mut ear = TurnTaking::new(crate::handsfree::Interruption::Off);
        let at = |ms: u64, turn: bool, playing: bool| Moment {
            now: Duration::from_millis(ms),
            turn_audible: turn,
            playing,
        };
        assert_eq!(ear.ear(at(0, true, false)), Ear::Deaf, "generating");
        assert_eq!(ear.ear(at(400, true, true)), Ear::Deaf, "playing");
        assert_eq!(ear.ear(at(1600, false, true)), Ear::Deaf, "slot released");
        assert_eq!(ear.ear(at(1700, false, false)), Ear::Deaf, "echo tail");
        assert_eq!(ear.ear(at(1600 + 300, false, false)), Ear::Hearing);
    }

    #[test]
    fn blocking_errors_block_until_fixed() {
        let m = nova();
        let mut g = Gate::new();
        let mut p = FakeProvider::default();
        assert_eq!(
            g.on_error("quota-exceeded", "credit balance is too low", secs(10)),
            ErrorReaction::Block(Phrase::Blocked)
        );
        assert_eq!(g.blocked().map(|b| b.kind.as_str()), Some("quota-exceeded"));
        // Seven utterances in a row: no doomed turn, no reminder at once.
        for i in 0..7 {
            let d = g.decide("Quelle heure est-il ?", &m, true, secs(20 + i));
            assert_eq!(d, Decision::Blocked(None));
            p.handle(&d);
        }
        // A reminder once the interval has passed, then quiet again.
        let later = secs(10) + BLOCKED_REMINDER_EVERY;
        assert_eq!(
            g.decide("Et là ?", &m, true, later),
            Decision::Blocked(Some(Phrase::StillBlocked))
        );
        assert_eq!(
            g.decide("Et là ?", &m, true, later + secs(1)),
            Decision::Blocked(None)
        );
        // Sleep and wake still work while blocked.
        assert_eq!(
            g.decide("Nova pause", &m, true, later + secs(2)),
            Decision::Sleep(Some(Phrase::Asleep))
        );
        assert_eq!(
            g.decide("Nova", &m, true, later + secs(3)),
            Decision::Wake(Some(Phrase::Awake))
        );
        assert!(p.received.is_empty());
        // Fixed (settings, test connection or retry): turns again.
        assert!(g.unblock());
        assert!(!g.unblock());
        let d = g.decide("Quelle heure est-il ?", &m, true, later + secs(4));
        p.handle(&d);
        assert_eq!(p.received.len(), 1);
    }

    #[test]
    fn transient_errors_are_said_once_and_do_not_block() {
        let mut g = Gate::new();
        assert_eq!(
            g.on_error("rate-limited", "", secs(0)),
            ErrorReaction::Say(Phrase::Transient)
        );
        assert_eq!(
            g.on_error("rate-limited", "", secs(5)),
            ErrorReaction::Quiet
        );
        assert!(g.blocked().is_none());
        assert_eq!(
            g.on_error("network", "", secs(6)),
            ErrorReaction::Say(Phrase::Transient)
        );
        assert_eq!(
            g.on_error("rate-limited", "", secs(200)),
            ErrorReaction::Say(Phrase::Transient)
        );
        g.on_success();
        assert_eq!(
            g.on_error("rate-limited", "", secs(201)),
            ErrorReaction::Say(Phrase::Transient)
        );
        assert_eq!(g.on_error("cancelled", "", secs(300)), ErrorReaction::Quiet);
        assert_eq!(
            g.on_error("protocol", "", secs(400)),
            ErrorReaction::Say(Phrase::OtherError)
        );
        for k in [
            "quota-exceeded",
            "auth",
            "permission-denied",
            "model-not-found",
            "insufficient-memory",
            "not-configured",
            "local-model",
        ] {
            assert!(is_blocking_error(k) && !is_transient_error(k), "{k}");
        }
    }

    #[test]
    fn phrases_are_localised() {
        #[allow(non_snake_case)]
        let (French, English) = (PromptLanguage::French, PromptLanguage::English);
        assert_eq!(
            phrase(French, Phrase::Asleep, ""),
            "D'accord, je me mets en pause."
        );
        assert_eq!(phrase(English, Phrase::Awake, ""), "I'm here.");
        assert_eq!(
            phrase(French, Phrase::Blocked, "quota-exceeded"),
            "Je ne peux pas répondre : le compte du service n'a plus de crédit. Il faut le corriger dans les réglages."
        );
        assert!(phrase(English, Phrase::StillBlocked, "auth").contains("access key"));
        assert_eq!(
            phrase_for(French, Phrase::Blocked, "cli-not-logged-in", Some("claude")),
            "Je ne peux pas répondre : la commande claude n'est pas connectée. Lancez-la une fois dans un terminal pour vous connecter."
        );
        assert!(
            phrase_for(
                English,
                Phrase::StillBlocked,
                "cli-not-found",
                Some("codex")
            )
            .contains("codex command")
        );
        assert!(
            phrase_for(French, Phrase::Blocked, "quota-exceeded", Some("codex"))
                .contains("abonnement")
        );
        // Without a CLI the usual wording.
        assert!(phrase_for(French, Phrase::Blocked, "quota-exceeded", None).contains("crédit"));
        for k in [
            "cli-not-found",
            "cli-not-logged-in",
            "cli-too-old",
            "cli-untested",
        ] {
            assert!(is_blocking_error(k) && !is_transient_error(k), "{k}");
        }
        assert!(
            !is_blocking_error("cli-unsafe"),
            "a single run was stopped; the next may be fine"
        );
    }

    #[test]
    fn names() {
        for ok in ["Nova", "Jean-Luc", "Ô Capitaine", "D'Artagnan", "Ada"] {
            assert!(valid_name(ok), "{ok}");
        }
        for bad in ["", " ", "N0va", "Nova\n", "-Nova", &"a".repeat(25)] {
            assert!(!valid_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn source_capability_keeps_edit_requests_for_the_model() {
        for text in [
            "Nova, peux-tu modifier ton code source ?",
            "Est-ce que tu peux modifier ton propre code source ?",
            "Can you edit your own source code?",
        ] {
            assert_eq!(
                host_command(text, &nova()),
                Some(HostCommand::SourceEditing)
            );
        }
        assert!(
            host_command(
                "Peux-tu modifier ton code source pour agrandir le bouton ?",
                &nova()
            )
            .is_none()
        );
    }

    #[test]
    fn brain_commands_use_whole_utterances() {
        let name = nova();
        for s in [
            "Quels modèles peux-tu utiliser ?",
            "Nova, montre les modèles.",
            "show the models",
        ] {
            assert_eq!(host_command(s, &name), Some(HostCommand::List), "{s}");
        }
        // One provider's models: the provider is read from the lexicon of
        // provider names, the rest is the same request for any of them.
        for (s, provider) in [
            ("Show me Antigravity's intelligence models", "agy-cli"),
            ("Show me the models of Claude Code", "claude-cli"),
            ("show the Codex models", "codex-cli"),
            (
                "Montre-moi les modèles d'intelligence d'Antigravity",
                "agy-cli",
            ),
            ("Nova, montre les modèles de Codex.", "codex-cli"),
            ("Affiche les modèles du modèle local", "local"),
        ] {
            assert_eq!(
                host_command(s, &name),
                Some(HostCommand::ListOf(provider.into())),
                "{s}"
            );
        }
        // A provider named in another request is not a list.
        assert_ne!(
            host_command("Antigravity is slow today", &name),
            Some(HostCommand::ListOf("agy-cli".into()))
        );
        assert_eq!(
            host_command("utilise le modèle local", &name),
            Some(HostCommand::Switch("le modele local".into()))
        );
        assert_eq!(
            host_command("Nova, configure mon assistant.", &name),
            Some(HostCommand::Configure)
        );
        assert_eq!(
            host_command("Utilise la voix Marine", &name),
            Some(HostCommand::AssistantVoice("marine".into()))
        );
        assert!(host_command("explique pourquoi il utilise Opus", &name).is_none());
    }

    #[test]
    fn transport_commands_over_a_clip() {
        let n = nova();
        for (said, want) in [
            ("Stop.", Transport::Stop),
            ("Arrête !", Transport::Stop),
            ("stop stop", Transport::Stop),
            ("Nova, arrête s'il te plaît", Transport::Stop),
            ("Pause.", Transport::Pause),
            ("Mets en pause", Transport::Pause),
            ("Nova pause", Transport::Pause),
            ("Reprends.", Transport::Resume),
            ("Continue", Transport::Resume),
            ("Lecture", Transport::Resume),
            ("resume please", Transport::Resume),
            ("Stop it", Transport::Stop),
        ] {
            assert_eq!(transport_command(said, &n), Some(want), "{said}");
        }
        // Near misses: a sentence, another command, a negation.
        for said in [
            "arrête de parler de ça et explique",
            "mets-toi en pause",
            "ne t'arrête pas",
            "continue à m'expliquer le modèle",
            "stop pause",
            "lis le fichier suivant",
            "pause le monde entier maintenant tout de suite et encore",
            "",
            "Nova",
        ] {
            assert_eq!(transport_command(said, &n), None, "{said}");
        }
        // Another language's words, English's too.
        let de = NameMatcher::new("Nova", &[]).in_language(Lang::from_code("de"));
        assert_eq!(transport_command("Weiter", &de), Some(Transport::Resume));
        assert_eq!(transport_command("pause", &de), Some(Transport::Pause));
    }

    #[test]
    fn history_commands() {
        let n = nova();
        for (said, want) in [
            ("Retour", HistoryCommand::Back),
            ("Nova, reviens en arrière", HistoryCommand::Back),
            ("écran précédent s'il te plaît", HistoryCommand::Back),
            ("Suivant.", HistoryCommand::Forward),
            ("Montre l'historique", HistoryCommand::List),
            ("Qu'est-ce que j'ai fait ?", HistoryCommand::List),
            (
                "Reviens à la sélection",
                HistoryCommand::BackTo("open_files"),
            ),
            ("reviens au fichier", HistoryCommand::BackTo("open_files")),
            (
                "Reviens à la liste",
                HistoryCommand::BackTo("generated_audio"),
            ),
            ("go back", HistoryCommand::Back),
        ] {
            assert_eq!(history_command(said, &n), Some(want), "{said}");
        }
        for said in [
            "retour à la maison demain matin",
            "reviens",
            "montre mes fichiers",
            "suivant le modèle que tu veux",
        ] {
            assert_eq!(history_command(said, &n), None, "{said}");
        }
    }

    #[test]
    fn asking_a_named_ai_is_read_in_code() {
        let fr = NameMatcher::new("Nova", &[]).in_language(Lang::from_code("fr"));
        let en = NameMatcher::new("Nova", &[]).in_language(Lang::from_code("en"));
        assert!(asks_a_brain(
            "Nova, demande à ChatGPT de me faire un résumé de Dune",
            &fr
        ));
        assert!(asks_a_brain(
            "Demande au modèle local pourquoi le ciel est bleu.",
            &fr
        ));
        assert!(asks_a_brain("Nova, ask Gemini to translate this", &en));
        assert!(asks_a_brain("ask Claude", &en));
        // Not a named AI, or not a request to ask it.
        assert!(!asks_a_brain("Demande à Alice de me rappeler", &fr));
        assert!(!asks_a_brain("Passe sur ChatGPT", &fr));
        assert!(!asks_a_brain("What does ChatGPT cost? Ask Gemini.", &en));
        // A brain switch is still a switch.
        assert_eq!(
            host_command("Passe sur ChatGPT", &fr),
            Some(HostCommand::Switch("chatgpt".into()))
        );
    }

    #[test]
    fn a_failed_one_off_question_says_why() {
        let en = PromptLanguage::English;
        assert_eq!(
            cause_line(en, "quota-exceeded"),
            say(en, Say::CauseQuota, &[])
        );
        assert_eq!(cause_line(en, "auth"), say(en, Say::CauseAuth, &[]));
        assert_eq!(
            cause_line(en, "network"),
            phrase(en, Phrase::Transient, "network")
        );
        assert_eq!(cause_line(en, "protocol"), say(en, Say::OtherError, &[]));
        for k in [
            "quota-exceeded",
            "auth",
            "server",
            "protocol",
            "not-configured",
        ] {
            assert!(!cause_line(PromptLanguage::French, k).is_empty(), "{k}");
        }
    }

    #[test]
    fn window_commands() {
        let n = NameMatcher::new("Nova", &[]);
        assert_eq!(
            window_command("Affiche-toi !", &n),
            Some(WindowCommand::Show)
        );
        assert_eq!(
            window_command("Nova, montre-toi s'il te plaît", &n),
            Some(WindowCommand::Show)
        );
        assert_eq!(
            window_command("Cache-toi, Nova.", &n),
            Some(WindowCommand::Hide)
        );
        assert_eq!(
            window_command("Hide yourself", &n),
            Some(WindowCommand::Hide)
        );
        assert_eq!(window_command("Affiche-toi et montre mes voix", &n), None);
        for said in [
            "affiche moi les voix disponibles",
            "Affiche-moi les voix disponibles.",
            "Nova, affiche les voix disponibles",
            "montre mes voix",
            "liste les voix disponibles",
            "show me the available voices",
            "show my voices",
        ] {
            assert_eq!(
                window_command(said, &n),
                Some(WindowCommand::ShowVoices),
                "{said}"
            );
        }
    }

    #[test]
    fn caption_commands() {
        let n = NameMatcher::new("Nova", &[]);
        for (said, want) in [
            ("Affiche le texte.", WindowCommand::ShowText),
            (
                "Nova, affiche le texte s'il te plaît",
                WindowCommand::ShowText,
            ),
            ("Montre ce que tu dis", WindowCommand::ShowText),
            (
                "Affiche le texte de la conversation",
                WindowCommand::ShowText,
            ),
            (
                "Nova, cache le texte de la conversation",
                WindowCommand::HideText,
            ),
            ("Active les sous-titres", WindowCommand::ShowText),
            ("Show the text, please", WindowCommand::ShowText),
            ("Turn on captions", WindowCommand::ShowText),
            ("Cache le texte !", WindowCommand::HideText),
            ("Nova, cache le texte", WindowCommand::HideText),
            ("Désactive les sous-titres", WindowCommand::HideText),
            ("Hide the text", WindowCommand::HideText),
            ("Turn off captions, Nova", WindowCommand::HideText),
        ] {
            assert_eq!(window_command(said, &n), Some(want), "{said}");
        }
        // Near misses: a request about text, not the command alone.
        for said in [
            "Affiche le texte de la vidéo",
            "Lis le texte",
            "Affiche le texte et cache-toi",
            "Cache le texte de la page des voix",
            "Montre ce que tu dis à Marie",
            "Le texte",
            "Show the text of my last message",
            "Hide the captions and the window",
            "Texte",
        ] {
            assert_eq!(window_command(said, &n), None, "{said}");
        }
    }

    #[test]
    fn closing_the_page_by_voice() {
        let n = NameMatcher::new("Nova", &[]);
        for said in [
            "Ferme la page.",
            "Nova, ferme la page s'il te plaît",
            "Ferme cette page",
            "Reviens !",
            "Nova reviens",
            "Reviens à l'assistant",
            "Close the page, please",
            "Close this page",
            "Come back, Nova",
            "Back to the assistant",
        ] {
            assert_eq!(
                window_command(said, &n),
                Some(WindowCommand::ClosePage),
                "{said}"
            );
        }
        for said in [
            "Affiche-moi les fichiers audio générés",
            "liste les voix générées",
            "show me the generated audio",
        ] {
            assert_eq!(
                window_command(said, &n),
                Some(WindowCommand::ShowGenerated),
                "{said}"
            );
        }
        // The models of a family, or of every family.
        for (said, family) in [
            (
                "Montre-moi les modèles de reconnaissance vocale",
                Some("speech_to_text"),
            ),
            ("show me the speech to text models", Some("speech_to_text")),
            ("liste les modèles de voix", Some("voice")),
            ("Nova, affiche les modèles", None),
            ("show me the language models", Some("language")),
            ("the STT models?", Some("speech_to_text")),
            ("speech to text models", Some("speech_to_text")),
            ("available transcription models", Some("speech_to_text")),
            (
                "les modèles de transcription disponibles",
                Some("speech_to_text"),
            ),
            (
                "which speech recognition models can I install",
                Some("speech_to_text"),
            ),
            // "Only" forms of the verb, and the LLMs as the language models.
            (
                "N'affiche que les modèles de reconnaissance vocale",
                Some("speech_to_text"),
            ),
            ("affiche seulement les modèles de voix", Some("voice")),
            ("Montre-moi uniquement les LLM", Some("language")),
            (
                "show only the speech recognition models",
                Some("speech_to_text"),
            ),
            ("just show me the LLMs", Some("language")),
            ("only show the voice models", Some("voice")),
            ("the LLMs?", Some("language")),
        ] {
            assert_eq!(
                window_command(said, &n),
                Some(WindowCommand::ShowModels(family)),
                "{said}"
            );
        }
        // "Models" alone, without a verb, is not a request for the list.
        assert_eq!(window_command("models", &n), None);
        // The brain words filter an open list only: said with no list,
        // they are not a request for the models list (the brains' own
        // commands read them).
        for said in [
            "montre les cerveaux",
            "show only the brains",
            "le cerveau",
            "montre les modèles d'intelligence",
            "show the intelligence models",
            "l'intelligence",
        ] {
            assert!(
                !matches!(window_command(said, &n), Some(WindowCommand::ShowModels(_))),
                "{said}"
            );
        }
        // "Annule tout": everything, the page included.
        for said in [
            "Annule tout",
            "Nova, annule tout.",
            "Arrête tout !",
            "Ferme tout",
            "Cancel everything",
            "stop everything please",
        ] {
            assert_eq!(
                window_command(said, &n),
                Some(WindowCommand::CancelAll),
                "{said}"
            );
        }
        for said in [
            "Annule",
            "Annule tout ce que tu as fait hier",
            "Ferme tout le dossier",
            "Tout est annulé ?",
        ] {
            assert_ne!(
                window_command(said, &n),
                Some(WindowCommand::CancelAll),
                "{said}"
            );
        }
        // Near misses: requests for the model, or other commands.
        for said in [
            "Ferme la page et ouvre Wikipédia",
            "Reviens à la page précédente",
            "Reviens en arrière",
            "Ferme la page des voix",
            "Je reviens",
            "La page est fermée ?",
            "Close the page about Lyon",
            "Come back later",
        ] {
            assert_eq!(window_command(said, &n), None, "{said}");
        }
        assert_eq!(
            window_command("Ferme la fenêtre", &n),
            Some(WindowCommand::Hide)
        );
    }
}

/// The voice models a spoken "use model X" may name: the model's id and
/// the concept of the words that name it (`[lexicon.voice_models]`).
const VOICE_MODELS: &[(&str, Concept)] = &[
    ("omnivoice", w::voice_models::OMNIVOICE),
    ("zonos3-mini", w::voice_models::ZONOS3_MINI),
    ("kokoro", w::voice_models::KOKORO),
    ("chatterbox", w::voice_models::CHATTERBOX),
    ("qwen3-tts-audiocpp", w::voice_models::QWEN3_TTS),
];

/// "Utilise le modèle OmniVoice", "passe sur ZONOS", "switch to Kokoro":
/// the voice model's id, matched as a whole short utterance (the name and
/// polite words off its ends). Anything more ("utilise OmniVoice pour
/// cloner ma voix") is the model's to read.
pub fn use_voice_model_command(text: &str, name: &NameMatcher) -> Option<&'static str> {
    let rest = use_model_words(text, name)?;
    let lex = name.lexicon();
    VOICE_MODELS
        .iter()
        .find(|(_, c)| lex.forms(*c).contains(&rest))
        .map(|(id, _)| *id)
}

/// The words a short "use model X" names its model by (folded, the verb,
/// article and polite words off): "use the model Whisper base" gives
/// "whisper base". The caller matches them against the models it has.
pub fn use_model_words(text: &str, name: &NameMatcher) -> Option<String> {
    use w::use_model;
    let norm = normalise(text);
    let words: Vec<&str> = norm.split(' ').filter(|w| !w.is_empty()).collect();
    if words.is_empty() || words.len() > MAX_COMMAND_WORDS + name.name_words + 2 {
        return None;
    }
    let lex = name.lexicon();
    let (core, _) = name.strip(strip_fillers(&lex, &words));
    let phrase = strip_fillers(&lex, core).join(" ");
    let rest = lex
        .forms(use_model::VERBS)
        .iter()
        .filter_map(|p| phrase.strip_prefix(&format!("{p} ")).map(str::trim))
        .find(|r| !r.is_empty())?;
    // "Use the model" with no name.
    if lex.forms(use_model::ARTICLES).iter().any(|f| f == rest) {
        return None;
    }
    let rest = after_form(&lex, use_model::ARTICLES, rest)
        .unwrap_or(rest)
        .trim();
    let rest = lex
        .forms(use_model::AFTER)
        .iter()
        .find_map(|a| rest.strip_suffix(a.as_str())?.strip_suffix(' '))
        .unwrap_or(rest)
        .trim();
    (!rest.is_empty()).then(|| rest.to_string())
}

#[cfg(test)]
mod use_model_tests {
    use super::*;

    #[test]
    fn use_model_commands_are_matched_whole_and_short() {
        let n = NameMatcher::new("Nova", &[]);
        for (t, want) in [
            ("Utilise le modèle OmniVoice.", Some("omnivoice")),
            ("Nova, passe sur ZONOS.", Some("zonos3-mini")),
            ("switche sur le modèle Kokoro", Some("kokoro")),
            ("Reviens sur Zonos 3 Mini", Some("zonos3-mini")),
            ("Use the OmniVoice model", Some("omnivoice")),
            ("switch to Chatterbox please", Some("chatterbox")),
            ("utilise Qwen", Some("qwen3-tts-audiocpp")),
            // Near misses: the model reads them.
            ("Utilise OmniVoice pour cloner ma voix", None),
            ("utilise la voix de Marie", None),
            ("passe sur la deuxième", None),
            ("OmniVoice", None),
            ("utilise le modèle", None),
            ("Utilise le modèle Whisper", None),
        ] {
            assert_eq!(use_voice_model_command(t, &n), want, "{t}");
        }
    }

    /// The words after the verb, for any model's name (the app matches
    /// them against its speech-to-text models).
    #[test]
    fn use_model_words_are_the_name_said() {
        let n = NameMatcher::new("Nova", &[]);
        for (t, want) in [
            ("Utilise le modèle Whisper base.", Some("whisper base")),
            ("Nova, passe sur xtral", Some("xtral")),
            ("use the model Parakeet Ultra", Some("parakeet ultra")),
            ("utilise le modèle", None),
            ("OmniVoice", None),
        ] {
            assert_eq!(use_model_words(t, &n).as_deref(), want, "{t}");
        }
    }
}

/// "Send Alice a voice message saying hi": a voice message into the
/// conversation of the page shown. Matched in code
/// (`lex::voice_commands::voice_message`), so it does not depend on the model.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VoiceMessageCommand {
    /// Whom to send it to, as heard ("Alice"), when said.
    pub recipient: Option<String>,
    /// The words to say, as the user said them.
    pub text: Option<String>,
    /// A voice named ("avec la voix de Paul").
    pub voice: Option<String>,
    /// The user's own voice, recorded ("record a voice message", "with my
    /// voice"), when no text was given to speak.
    pub own: bool,
    /// The user explicitly asked to record their own voice ("record ...",
    /// "with my voice"), rather than it being inferred from no voice/text.
    pub own_explicit: bool,
    /// The messaging site named ("on WhatsApp"), as its host: opened first
    /// when no page is shown.
    pub site: Option<String>,
    /// "With her voice": the recipient's own voice (one of the user's
    /// voices named like the recipient, or the open discussion).
    pub their_voice: bool,
}

/// Selecting or clearing the active cloned voice ("je veux utiliser la voix
/// de John", "arrête d'utiliser cette voix"). Matched in code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveVoiceCommand {
    Use(String),
    Clear,
}

/// "Je veux utiliser la voix de John", "use John's voice", "arrête d'utiliser
/// cette voix": selects a cloned voice as the active voice, or clears it.
/// Never matches a voice-message send request or a voice-model switch.
pub fn active_voice_command(text: &str, name: &NameMatcher) -> Option<ActiveVoiceCommand> {
    use w::active_voice as av;
    if voice_message_command(text, name).is_some() {
        return None;
    }
    let toks = cs_lang::tokens(text);
    let words: Vec<&str> = toks.iter().map(|t| t.folded.as_str()).collect();
    let lex = name.lexicon();
    let (core, _) = name.strip(strip_fillers(&lex, &words));
    let core = strip_fillers(&lex, core);
    if core.is_empty() || core.len() > 14 {
        return None;
    }
    let off = (0..=words.len().saturating_sub(core.len()))
        .find(|&i| words[i..i + core.len()] == *core)
        .unwrap_or(0);
    let phrase = core.join(" ");
    if lex.is(av::CLEAR, &phrase) {
        return Some(ActiveVoiceCommand::Clear);
    }
    if let Some(rest) = after_form(&lex, av::CLEAR_PREFIX, &phrase) {
        let count = rest.split_whitespace().count();
        if (1..=MAX_NAME_WORDS).contains(&count) {
            return Some(ActiveVoiceCommand::Clear);
        }
    }
    let raw = |a: usize, b: usize| -> String {
        cs_lang::trim_heard(&text[toks[off + a].start..toks[off + b - 1].end]).to_string()
    };
    let mut prefixes = lex.forms(av::USE_PREFIX).to_vec();
    prefixes.sort_by_key(|f| std::cmp::Reverse(f.len()));
    for f in &prefixes {
        if let Some(rest) = phrase
            .strip_prefix(f.as_str())
            .and_then(|r| r.strip_prefix(' '))
        {
            let prefix_words = f.split_whitespace().count();
            let rest_words = core.len().saturating_sub(prefix_words);
            if (1..=MAX_NAME_WORDS).contains(&rest_words)
                && !rest
                    .split_whitespace()
                    .any(|w| lex.word(w::voice_message::STOPS, w))
            {
                let target = raw(prefix_words, core.len());
                if !target.is_empty() {
                    return Some(ActiveVoiceCommand::Use(target));
                }
            }
        }
    }
    let mut poss_prefixes = lex.forms(av::USE_POSSESSIVE_PREFIX).to_vec();
    poss_prefixes.sort_by_key(|f| std::cmp::Reverse(f.len()));
    let mut poss_suffixes = lex.forms(av::USE_POSSESSIVE_SUFFIX).to_vec();
    poss_suffixes.sort_by_key(|f| std::cmp::Reverse(f.len()));
    for p in &poss_prefixes {
        let Some(after_p) = phrase
            .strip_prefix(p.as_str())
            .and_then(|r| r.strip_prefix(' '))
        else {
            continue;
        };
        for s in &poss_suffixes {
            let Some(mid) = after_p
                .strip_suffix(s.as_str())
                .and_then(|r| r.strip_suffix(' '))
            else {
                continue;
            };
            let p_words = p.split_whitespace().count();
            let s_words = s.split_whitespace().count();
            let mid_end = core.len().saturating_sub(s_words);
            if mid_end > p_words
                && mid_end - p_words <= MAX_NAME_WORDS
                && !mid
                    .split_whitespace()
                    .any(|w| lex.word(w::voice_message::STOPS, w))
            {
                let target = raw(p_words, mid_end);
                if !target.is_empty() {
                    return Some(ActiveVoiceCommand::Use(target));
                }
            }
        }
    }
    None
}

pub fn voice_message_command(text: &str, name: &NameMatcher) -> Option<VoiceMessageCommand> {
    read_voice_message(text, name).ok()
}

/// Why an utterance with a send (or record) verb was not read as a voice
/// message: `None` when it was, or when it has no such verb at all. For one
/// log line (never the text) when such a request goes elsewhere.
pub fn voice_message_miss(text: &str, name: &NameMatcher) -> Option<&'static str> {
    match read_voice_message(text, name) {
        Ok(_) | Err(Miss::NoVerb) => None,
        Err(Miss::NoNote) => Some("a send verb but no voice-message word"),
        Err(Miss::NoteTooFar) => Some("the voice-message word too far from the verb"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Miss {
    NoVerb,
    NoNote,
    NoteTooFar,
}

/// Words between the verb and the note ("envoie maintenant un vocal").
const MAX_BEFORE_NOTE: usize = 4;
/// The same when they are the recipient ("envoie à Alice Taylor un vocal").
const MAX_BEFORE_NOTE_WITH_RECIPIENT: usize = 7;
/// A name (recipient or voice) is at most this many words.
const MAX_NAME_WORDS: usize = 4;

fn read_voice_message(text: &str, name: &NameMatcher) -> Result<VoiceMessageCommand, Miss> {
    use w::voice_message as vm;
    let toks = cs_lang::tokens(text);
    let words: Vec<&str> = toks.iter().map(|t| t.folded.as_str()).collect();
    let lex = name.lexicon();
    let (core, _) = name.strip(strip_fillers(&lex, &words));
    // `core` is a run of `words`: its first word's index there.
    let off = (0..=words.len().saturating_sub(core.len()))
        .find(|&i| words[i..i + core.len()] == *core)
        .unwrap_or(0);
    let at = |c: Concept, i: usize| lex.starts_at(c, core, i).filter(|n| *n > 0);
    // The user's own spelling of `core[a..b]`, punctuation off its ends.
    let raw = |a: usize, b: usize| -> String {
        cs_lang::trim_heard(&text[toks[off + a].start..toks[off + b - 1].end]).to_string()
    };
    // Sentence punctuation after word `i` ends a name ("à Alice, avec…").
    let pause_after = |i: usize| -> bool {
        let end = toks[off + i].end;
        let next = toks.get(off + i + 1).map_or(text.len(), |t| t.start);
        text[end..next]
            .chars()
            .any(|c| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '«' | '»' | '"'))
    };
    let mut verb = None;
    let mut is_record = false;
    for i in 0..core.len() {
        if let Some(n) = at(vm::SEND, i) {
            verb = Some((i, n));
            break;
        }
        if let Some(n) = at(vm::RECORD, i) {
            verb = Some((i, n));
            is_record = true;
            break;
        }
    }
    let (vi, vn) = verb.ok_or(Miss::NoVerb)?;
    let after = vi + vn;
    // A name read from `from`: up to a stop word, a pause or the end.
    let name_from = |from: usize| -> Option<(usize, usize)> {
        let mut end = from;
        while end < core.len()
            && end - from < MAX_NAME_WORDS
            && !lex.word(vm::STOPS, core[end])
            && at(vm::VOICE_OF, end).is_none()
            && at(vm::THEIR_VOICE, end).is_none()
        {
            end += 1;
            if pause_after(end - 1) {
                break;
            }
        }
        (end > from).then_some((from, end))
    };
    // The voice: "the voice of Bob", "Bob's voice", "her voice".
    let mut voice = None;
    let mut their_voice = false;
    for k in after..core.len() {
        if let Some(n) = at(vm::VOICE_OF, k) {
            if let Some((a, b)) = name_from(k + n) {
                voice = Some(raw(a, b));
                break;
            }
        } else if at(vm::VOICE_POSSESSIVE, k).is_some() && k > after {
            let mut a = k;
            while a > after
                && k - a < MAX_NAME_WORDS
                && !lex.word(vm::STOPS, core[a - 1])
                && !lex.word(vm::TO, core[a - 1])
                && !lex.word(vm::ARTICLE, core[a - 1])
                && (a == k || !pause_after(a - 1))
            {
                a -= 1;
            }
            if a < k {
                voice = Some(raw(a, k));
                break;
            }
        } else if at(vm::THEIR_VOICE, k).is_some() {
            their_voice = true;
        }
    }
    // The voice-message word near the verb; else a plain "message" when a
    // voice is named ("send a message to Alice with the voice of Bob").
    let note = (after..core.len()).find_map(|j| at(vm::NOTE, j).map(|n| (j, n)));
    let named_voice = voice.is_some() || their_voice;
    let plain = || {
        (after..core.len())
            .find_map(|j| at(vm::MESSAGE, j).map(|n| (j, n)))
            .filter(|_| named_voice)
    };
    let (ni, nn) = note.or_else(plain).ok_or(Miss::NoNote)?;
    let gap = &core[after..ni];
    let to_first = gap.first().is_some_and(|w| lex.word(vm::TO, w));
    let max = if to_first {
        MAX_BEFORE_NOTE_WITH_RECIPIENT
    } else {
        MAX_BEFORE_NOTE
    };
    if gap.len() > max {
        return Err(Miss::NoteTooFar);
    }
    let mut out = VoiceMessageCommand::default();
    // The recipient after the note: "à Alice", "to Alice", or after an
    // intervening site mention ("un vocal whatsapp à Marie", "un message vocal
    // sur WhatsApp à Marie"), up to a stop.
    let site_span = |pos: usize| -> usize {
        if pos >= core.len() {
            return 0;
        }
        if cs_server::messaging_sites::by_said(name.lang, core[pos]).is_some() {
            return 1;
        }
        if pos + 2 <= core.len()
            && cs_server::messaging_sites::by_said(name.lang, core[pos + 1]).is_none()
        {
            let slice = core[pos..pos + 2].join(" ");
            if cs_server::messaging_sites::by_said(name.lang, &slice).is_some() {
                return 2;
            }
        }
        0
    };
    let mut pos = ni + nn;
    while pos < core.len() {
        if lex.word(vm::TO, core[pos]) {
            if let Some((a, b)) = name_from(pos + 1) {
                out.recipient = Some(raw(a, b));
            }
            break;
        }
        let span = site_span(pos);
        if span > 0 {
            pos += span;
            continue;
        }
        if lex.word(vm::STOPS, core[pos]) {
            let next_span = site_span(pos + 1);
            if next_span > 0 {
                pos += 1 + next_span;
                continue;
            }
        }
        break;
    }
    // Before it: "envoie à Alice un vocal", "send Alice a voice message"
    // (a name as written, with a capital, when no "to" introduces it).
    if out.recipient.is_none() && !gap.is_empty() {
        let mut a = after + usize::from(to_first);
        let mut b = ni;
        while b > a && lex.word(vm::ARTICLE, core[b - 1]) {
            b -= 1;
        }
        while a < b && lex.word(vm::ARTICLE, core[a]) {
            a += 1;
        }
        let capital = text[toks[off + a.min(core.len() - 1)].start..]
            .chars()
            .next()
            .is_some_and(char::is_uppercase);
        let is_site = b > a
            && cs_server::messaging_sites::by_said(name.lang, &core[a..b].join(" ")).is_some();
        if b > a
            && b - a <= MAX_NAME_WORDS
            && b < ni
            && (to_first || capital)
            && !is_site
            && !core[a..b].iter().any(|w| lex.word(vm::STOPS, w))
        {
            out.recipient = Some(raw(a, b));
        }
    }
    out.voice = voice;
    if out.voice.is_none() && their_voice {
        out.voice = out.recipient.clone();
    }
    out.their_voice = their_voice;
    out.text = words_to_say(name.lang, text);
    // The user's own voice, recorded, only when asked for ("record a voice
    // message", "with my voice"). No words said is not that request: the
    // text comes from the workflow (a reply waiting in the discussion's
    // composer, else asked with a field).
    let own_said = cs_lang::lexicon(name.lang).has(cs_lang::lex::voice_message::OWN_VOICE, text);
    out.own_explicit = own_said || is_record;
    out.own = out.own_explicit;
    if out.own {
        out.voice = None;
    }
    out.site = cs_server::messaging_sites::by_said(name.lang, text).map(|s| s.host().to_string());
    Ok(out)
}

/// The words to say: quoted (`« »`, `" "`, `“ ”`), else after a colon, else
/// after "et dis-lui", "saying"…
fn words_to_say(lang: Lang, raw: &str) -> Option<String> {
    let clean = |s: &str| {
        let t = s
            .trim()
            .trim_matches(|c: char| c == '«' || c == '»' || c == '"' || c == '“' || c == '”')
            .trim();
        (!t.is_empty()).then(|| t.to_string())
    };
    for (open, close) in [('«', '»'), ('“', '”'), ('"', '"')] {
        if let Some(a) = raw.find(open) {
            let rest = &raw[a + open.len_utf8()..];
            if let Some(b) = rest.find(close) {
                return clean(&rest[..b]);
            }
        }
    }
    if let Some(i) = raw.find(':') {
        return clean(&raw[i + 1..]);
    }
    let lower = raw.to_lowercase();
    // As written, the language's then English's: " et dis-lui ".
    let written = |c: Concept| {
        let mut f = cs_lang::own_forms(lang, c);
        if lang != Lang::English {
            f.extend(cs_lang::own_forms(Lang::English, c));
        }
        f.into_iter().map(|m| m.to_lowercase()).collect::<Vec<_>>()
    };
    let markers: Vec<String> = written(w::voice_message::SAY)
        .into_iter()
        .map(|m| format!(" {m} "))
        .chain(
            written(w::voice_message::SAY_OPEN)
                .into_iter()
                .map(|m| format!(" {m}")),
        )
        .collect();
    markers
        .iter()
        .filter_map(|m| lower.find(m.as_str()).map(|i| (i, m.len())))
        .min_by_key(|(i, _)| *i)
        // Lower-casing keeps byte offsets for the characters these markers
        // and French or English text use.
        .filter(|(i, n)| raw.is_char_boundary(*i) && raw.is_char_boundary(i + n))
        .and_then(|(i, n)| clean(&raw[i + n..]))
}

#[cfg(test)]
mod voice_message_tests {
    use super::*;

    #[test]
    fn voice_messages_are_read_in_code() {
        let n = NameMatcher::new("Nova", &[]);
        let c = voice_message_command(
            "Je veux que tu envoies un vocal à Hélène avec cette voix et tu lui dis « On se voit demain ? »",
            &n,
        )
        .unwrap();
        assert_eq!(c.recipient.as_deref(), Some("Hélène"));
        assert_eq!(c.text.as_deref(), Some("On se voit demain ?"));
        assert_eq!(c.voice, None);
        let c = voice_message_command(
            "Nova, envoie-lui un message vocal avec sa voix : coucou, ça va ?",
            &n,
        );
        // "envoie-lui" is normalised to "envoie lui".
        let c = c.unwrap();
        assert_eq!(c.text.as_deref(), Some("coucou, ça va ?"));
        assert_eq!(c.recipient, None);
        let c = voice_message_command(
            "send a voice message to Alice Taylor saying see you at eight",
            &n,
        )
        .unwrap();
        assert_eq!(c.recipient.as_deref(), Some("Alice Taylor"));
        assert_eq!(c.text.as_deref(), Some("see you at eight"));
        let c = voice_message_command(
            "Envoie un vocal à Paul avec la voix de Marie pour lui dire bonjour",
            &n,
        )
        .unwrap();
        assert_eq!(c.voice.as_deref(), Some("Marie"));
        assert_eq!(c.text.as_deref(), Some("bonjour"));
        assert_eq!(c.recipient.as_deref(), Some("Paul"));
        // Without words nor a voice: not a recording (the text is the
        // workflow's to find or ask).
        let c = voice_message_command("envoie un vocal", &n).unwrap();
        assert_eq!(c, VoiceMessageCommand::default());
        for t in [
            "record a voice message",
            "enregistre un message vocal",
            "envoie un message vocal avec ma voix",
        ] {
            assert!(voice_message_command(t, &n).is_some_and(|c| c.own), "{t}");
        }
        // A voice named: its words are dictated next, not recorded.
        let c = voice_message_command("send a voice message with the voice of Bob", &n).unwrap();
        assert_eq!(c.voice.as_deref(), Some("Bob"));
        assert!(!c.own && !c.own_explicit && c.text.is_none());
        // Site between the note and the recipient ("un vocal whatsapp à Marie").
        for (said, want_to) in [
            ("envoie un message vocal whatsapp à Marie", "Marie"),
            ("envoie un vocal whatsapp à Marie", "Marie"),
            ("envoie un message vocal sur WhatsApp à Marie", "Marie"),
            ("envoie un vocal par WhatsApp à Marie", "Marie"),
            ("envoie un vocal à Marie sur WhatsApp", "Marie"),
            ("send a WhatsApp voice message to Marie", "Marie"),
            ("send a voice message on WhatsApp to Marie", "Marie"),
        ] {
            let c = voice_message_command(said, &n).unwrap_or_else(|| panic!("{said}: not read"));
            assert_eq!(c.recipient.as_deref(), Some(want_to), "{said}");
            assert_eq!(c.site.as_deref(), Some("web.whatsapp.com"), "{said}");
            assert!(!c.own_explicit, "{said}");
        }
        assert!(
            voice_message_command("enregistre un message vocal", &n)
                .is_some_and(|c| c.own && c.own_explicit)
        );
        assert!(
            voice_message_command("envoie un message vocal avec ma voix", &n)
                .is_some_and(|c| c.own && c.own_explicit)
        );
        // Active cloned voice selection and clearing.
        for (said, want) in [
            (
                "je veux utiliser la voix de John",
                Some(ActiveVoiceCommand::Use("John".into())),
            ),
            (
                "Nova, je veux utiliser la voix de John.",
                Some(ActiveVoiceCommand::Use("John".into())),
            ),
            (
                "utilise la voix de John",
                Some(ActiveVoiceCommand::Use("John".into())),
            ),
            (
                "utilise la voix d'Alice",
                Some(ActiveVoiceCommand::Use("Alice".into())),
            ),
            (
                "je voudrais utiliser la voix clonée de Jean Paul",
                Some(ActiveVoiceCommand::Use("Jean Paul".into())),
            ),
            (
                "I want to use John's voice",
                Some(ActiveVoiceCommand::Use("John".into())),
            ),
            (
                "I want to use the voice of John",
                Some(ActiveVoiceCommand::Use("John".into())),
            ),
            (
                "arrête d'utiliser la voix de John",
                Some(ActiveVoiceCommand::Clear),
            ),
            ("n'utilise plus cette voix", Some(ActiveVoiceCommand::Clear)),
            ("stop using this voice", Some(ActiveVoiceCommand::Clear)),
            // Near misses: must not hijack other commands.
            ("envoie un vocal à Marie avec la voix de John", None),
            ("clone la voix de John", None),
            ("utilise la voix de John pour dire bonjour", None),
        ] {
            assert_eq!(active_voice_command(said, &n), want, "{said}");
        }
        // Why a send request was not read as one (for the log), only when
        // it has a send verb.
        assert_eq!(
            voice_message_miss("envoie une photo à Alice", &n),
            Some("a send verb but no voice-message word")
        );
        assert_eq!(voice_message_miss("quelle heure est-il", &n), None);
        assert_eq!(voice_message_miss("envoie un vocal à Alice", &n), None);
        // Not a voice message.
        for t in [
            "envoie un message à Paul",
            "clone la voix d'Alice depuis WhatsApp",
            "est-ce que le vocal d'Alice est assez long ?",
            "send the file to Paul and tell him it is a voice recording",
        ] {
            assert_eq!(voice_message_command(t, &n), None, "{t}");
        }
    }
}

#[cfg(test)]
mod instant_order_tests {
    use super::*;

    fn order(
        lang: Lang,
        text: &str,
        workflow_waiting: bool,
        page_shown: bool,
    ) -> Option<InstantOrder> {
        let name = NameMatcher::new("Nova", &[]).in_language(lang);
        instant_order(
            text,
            &name,
            lang,
            InstantFacts {
                workflow_waiting,
                page_shown,
                work_under_way: false,
                watching_discussion: false,
                auto_replying: false,
                outreach_batch: false,
            },
        )
    }

    #[test]
    fn stop_watching_is_recognised_when_a_watcher_runs() {
        let en = NameMatcher::new("Nova", &[]).in_language(Lang::English);
        let fr = NameMatcher::new("Nova", &[]).in_language(Lang::French);
        let watching = |on| InstantFacts {
            watching_discussion: on,
            ..InstantFacts::default()
        };
        let auto = InstantFacts {
            watching_discussion: true,
            auto_replying: true,
            ..InstantFacts::default()
        };
        assert_eq!(
            instant_order("stop watching", &en, Lang::English, watching(true)),
            Some(InstantOrder::StopWatching)
        );
        assert_eq!(
            instant_order(
                "Nova, stop watching, please!",
                &en,
                Lang::English,
                watching(true)
            ),
            Some(InstantOrder::StopWatching)
        );
        assert_eq!(
            instant_order("stop watching", &en, Lang::English, watching(false)),
            None
        );
        assert_eq!(
            instant_order("stop the automatic replies", &en, Lang::English, auto),
            Some(InstantOrder::StopWatching)
        );
        assert_eq!(
            instant_order("stop", &en, Lang::English, auto),
            Some(InstantOrder::StopWatching)
        );
        assert_eq!(
            instant_order("arrête de surveiller", &fr, Lang::French, watching(true)),
            Some(InstantOrder::StopWatching)
        );
        for said in [
            "arrête la surveillance de la conversation avec Alice",
            "Nova, arrête de surveiller la discussion avec Alice s'il te plaît",
        ] {
            assert_eq!(
                instant_order(said, &fr, Lang::French, watching(true)),
                Some(InstantOrder::StopWatching),
                "{said}"
            );
        }
        assert_eq!(
            instant_order(
                "stop watching the discussion with Alice",
                &en,
                Lang::English,
                watching(true)
            ),
            Some(InstantOrder::StopWatching)
        );
        assert_ne!(
            instant_order(
                "stop watching and open the discussion with Bob",
                &en,
                Lang::English,
                watching(true)
            ),
            Some(InstantOrder::StopWatching)
        );
        assert_eq!(
            instant_order(
                "Nova, arrête les réponses automatiques",
                &fr,
                Lang::French,
                auto
            ),
            Some(InstantOrder::StopWatching)
        );
        assert_eq!(
            instant_order("stop", &fr, Lang::French, auto),
            Some(InstantOrder::StopWatching)
        );
        assert_eq!(
            instant_order("cancel everything", &en, Lang::English, watching(true)),
            Some(InstantOrder::CancelAll)
        );
        let batch = InstantFacts {
            outreach_batch: true,
            ..InstantFacts::default()
        };
        assert_eq!(
            instant_order("stop", &en, Lang::English, batch),
            Some(InstantOrder::StopOutreach)
        );
        assert_eq!(
            instant_order("stop outreach", &en, Lang::English, batch),
            Some(InstantOrder::StopOutreach)
        );
        assert_eq!(
            instant_order("arrête la campagne", &fr, Lang::French, batch),
            Some(InstantOrder::StopOutreach)
        );
        assert_eq!(
            instant_order("stop outreach", &en, Lang::English, InstantFacts::default()),
            None
        );
    }

    /// A command's work going on after its turn (`cs_server::late`) gives
    /// a cancel word its object, as a workflow on screen does.
    #[test]
    fn a_cancel_word_reaches_work_under_way() {
        let name = NameMatcher::new("Nova", &[]).in_language(Lang::English);
        let facts = |work_under_way| InstantFacts {
            work_under_way,
            ..InstantFacts::default()
        };
        assert_eq!(
            instant_order("cancel", &name, Lang::English, facts(true)),
            Some(InstantOrder::CancelWorkflow)
        );
        assert_eq!(
            instant_order("cancel", &name, Lang::English, facts(false)),
            Some(InstantOrder::Stop)
        );
    }

    /// The instant core's table: who takes a short utterance first.
    #[test]
    fn the_instant_core_orders_cancel_close_and_stop() {
        use InstantOrder::*;
        let (fr, en) = (Lang::French, Lang::English);
        // (lang, text, workflow waiting, page shown, expected)
        let table: &[(Lang, &str, bool, bool, Option<InstantOrder>)] = &[
            // A lone cancel word on a waiting step cancels the workflow
            // (a name field or the picker alike: no step is consulted).
            (fr, "annule", true, false, Some(CancelWorkflow)),
            (fr, "Annule.", true, true, Some(CancelWorkflow)),
            (fr, "Nova, annule", true, false, Some(CancelWorkflow)),
            (fr, "annulez", true, false, Some(CancelWorkflow)),
            (en, "cancel", true, false, Some(CancelWorkflow)),
            // Nothing to cancel: the stop word stops the answer.
            (fr, "annule", false, false, Some(Stop)),
            (en, "cancel", false, true, Some(Stop)),
            (fr, "stop", false, false, Some(Stop)),
            // A stop word that is no cancel word stops, workflow or not.
            (fr, "chut", true, false, Some(Stop)),
            // "Cancel all" whatever is shown.
            (fr, "annule tout", true, true, Some(CancelAll)),
            (fr, "annule tout", false, false, Some(CancelAll)),
            (en, "cancel everything", true, false, Some(CancelAll)),
            // "Close the page" names the page: it wins over the step.
            (fr, "ferme la page", true, true, Some(ClosePage)),
            (en, "close the page", true, true, Some(ClosePage)),
            // No page shown: left to the step (its own Close) and the rest.
            (fr, "ferme la page", true, false, None),
            // A bare "close" is the step's own (its Close or cancel).
            (fr, "ferme", true, true, None),
            (en, "close", true, true, None),
            // Requests are not instant orders.
            (fr, "envoie un vocal à Alice", true, true, None),
            (
                en,
                "cancel the meeting with Bob tomorrow",
                true,
                false,
                None,
            ),
        ];
        for (lang, text, wf, page, want) in table {
            assert_eq!(
                order(*lang, text, *wf, *page),
                *want,
                "{text:?} (workflow {wf}, page {page})"
            );
        }
    }

    /// Orders said in one breath: each part a cancel, a close or a stop.
    #[test]
    fn orders_said_in_one_breath_cancel_the_workflow_and_close_the_page_named() {
        use InstantOrder::*;
        let (fr, en) = (Lang::French, Lang::English);
        let only = CancelWorkflowAnd { close_page: false };
        let and_page = CancelWorkflowAnd { close_page: true };
        let table: &[(Lang, &str, bool, bool, Option<InstantOrder>)] = &[
            (fr, "annuler, ferme la page", true, false, Some(only)),
            (fr, "Annuler, ferme la page.", true, true, Some(and_page)),
            (fr, "annule et ferme", true, false, Some(only)),
            (fr, "annule et ferme", true, true, Some(only)),
            (
                fr,
                "Nova, annule puis ferme la page",
                true,
                true,
                Some(and_page),
            ),
            (en, "cancel and close the page", true, false, Some(only)),
            (en, "cancel and close the page", true, true, Some(and_page)),
            (en, "cancel, close this", true, false, Some(only)),
            // No workflow: the page named is closed, else the speech stops.
            (fr, "annule, ferme la page", false, true, Some(ClosePage)),
            (fr, "annule, ferme la page", false, false, Some(Stop)),
            // "Cancel all" among them: everything.
            (
                fr,
                "annule tout et ferme la page",
                true,
                true,
                Some(CancelAll),
            ),
            // A part that is no order: not instant.
            (fr, "annule et envoie un vocal à Alice", true, true, None),
            (en, "cancel and clone the voice of Bob", true, false, None),
            // "Close the page" alone keeps its own way.
            (fr, "ferme la page", true, true, Some(ClosePage)),
            (fr, "ferme la page", true, false, None),
        ];
        for (lang, text, wf, page, want) in table {
            assert_eq!(
                order(*lang, text, *wf, *page),
                *want,
                "{text:?} (workflow {wf}, page {page})"
            );
        }
    }
}
