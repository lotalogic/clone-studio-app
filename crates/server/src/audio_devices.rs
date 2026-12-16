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

//! The audio inputs and outputs, as the in-app assistant reaches them
//! (`list_audio_devices`, `set_audio_device`, the code-level commands and
//! the stage's device scene). Only the in-app assistant and the CLI brains'
//! private MCP get the tools: a wrong device can make the app deaf or
//! silent, so outside agents never list or change them (the user asked for
//! it for the in-app assistant on 2026-11-24, not for agents).
//!
//! What is decided here, without devices: the listing's shape and its
//! spoken summary, which listed device a spoken name means ([`match_device`],
//! ambiguous answers return the candidates), and when a new microphone
//! counts as not hearing the user ([`InputCheck`]). The host switches
//! through the settings path of the Audio settings screen.

use async_trait::async_trait;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::studio::ApiResult;
use cs_lang::{Lang, Lexicon, tr, trn};

/// Inputs or outputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Input,
    Output,
}

impl DeviceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Output => "output",
        }
    }
}

/// One device as listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AudioDevice {
    /// Stable id (the one the settings keep).
    pub id: String,
    pub name: String,
    /// The system's default device of its kind.
    pub is_default: bool,
    /// What the app uses now (the system default when it follows it).
    pub selected: bool,
}

/// Both lists and what is selected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AudioDeviceList {
    pub inputs: Vec<AudioDevice>,
    pub outputs: Vec<AudioDevice>,
    /// The app follows the system's default input (no device chosen).
    pub input_follows_default: bool,
    pub output_follows_default: bool,
    /// The chosen device is plugged in now (always true when following the
    /// default). When it is not, the app uses the system default.
    pub input_present: bool,
    pub output_present: bool,
}

/// Raw facts from the host: `(id, name, is_default)` per device, and the
/// ids the settings hold (`None`: the system default).
pub fn build(
    inputs: &[(String, String, bool)],
    outputs: &[(String, String, bool)],
    chosen_input: Option<&str>,
    chosen_output: Option<&str>,
) -> AudioDeviceList {
    fn side(list: &[(String, String, bool)], chosen: Option<&str>) -> (Vec<AudioDevice>, bool) {
        let present = chosen.is_none_or(|c| list.iter().any(|(id, ..)| id == c));
        let devices: Vec<AudioDevice> = list
            .iter()
            .map(|(id, name, is_default)| AudioDevice {
                id: id.clone(),
                name: name.clone(),
                is_default: *is_default,
                selected: match chosen {
                    Some(c) if present => id == c,
                    _ => *is_default,
                },
            })
            .collect();
        // The device in use first, then the system default, then the
        // others in the system's order (`crate::current`). Every list shown
        // (stage, tools, spoken ordinals) is this one.
        use crate::current::{Role, ordered};
        let devices = ordered(
            devices,
            &[
                (Role::InUse, &|d: &AudioDevice| d.selected),
                (Role::Default, &|d: &AudioDevice| d.is_default),
            ],
        );
        (devices, present)
    }
    let (inputs, input_present) = side(inputs, chosen_input);
    let (outputs, output_present) = side(outputs, chosen_output);
    AudioDeviceList {
        inputs,
        outputs,
        input_follows_default: chosen_input.is_none(),
        output_follows_default: chosen_output.is_none(),
        input_present,
        output_present,
    }
}

impl AudioDeviceList {
    pub fn of(&self, kind: DeviceKind) -> &[AudioDevice] {
        match kind {
            DeviceKind::Input => &self.inputs,
            DeviceKind::Output => &self.outputs,
        }
    }

    pub fn selected(&self, kind: DeviceKind) -> Option<&AudioDevice> {
        self.of(kind).iter().find(|d| d.selected)
    }
}

/// A small count spelled ("deux"), a larger one in digits, capitalised
/// to start a sentence.
fn count_words(lang: Lang, n: usize) -> String {
    let n = n as u64;
    let w = if n <= 10 {
        cs_lang::spell(lang, n)
    } else {
        n.to_string()
    };
    cs_lang::capitalised(&w)
}

/// One sentence per kind, written to be said: "Entrée : Micro MacBook Pro.
/// Sortie : AirPods de John. Deux autres sorties disponibles."
pub fn summary(list: &AudioDeviceList, lang: Lang) -> String {
    let mut out = Vec::new();
    for kind in [DeviceKind::Input, DeviceKind::Output] {
        let label = match kind {
            DeviceKind::Input => tr!(lang, audio_devices::INPUT),
            DeviceKind::Output => tr!(lang, audio_devices::OUTPUT),
        };
        let devices = list.of(kind);
        let name = list.selected(kind).map(|d| d.name.as_str());
        out.push(match name {
            Some(n) => tr!(lang, audio_devices::IN_USE, kind = label, device = n),
            None => tr!(lang, audio_devices::NONE, kind = label),
        });
        let present = match kind {
            DeviceKind::Input => list.input_present,
            DeviceKind::Output => list.output_present,
        };
        if !present {
            out.push(tr!(lang, audio_devices::UNPLUGGED));
        }
        let others = devices.len().saturating_sub(usize::from(name.is_some()));
        if others > 0 {
            let count = count_words(lang, others);
            out.push(match kind {
                DeviceKind::Input => trn!(lang, audio_devices::OTHER_INPUTS, others, count = count),
                DeviceKind::Output => {
                    trn!(lang, audio_devices::OTHER_OUTPUTS, others, count = count)
                }
            });
        }
    }
    out.join(" ")
}

// ---------------------------------------------------------------- matching

/// What a spoken or written device name means in one list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Match {
    /// Follow the system default ("par défaut").
    Default,
    /// The device used before the last switch ("l'ancien micro").
    Previous,
    /// The index of one listed device.
    One(usize),
    /// Several fit: their indexes, to ask which.
    Ambiguous(Vec<usize>),
    NoMatch,
}

/// Lower case, accents off, letters and digits only, single spaces.
pub fn normalise(s: &str) -> String {
    cs_lang::fold(s)
}

/// A headset's hands-free endpoint (Bluetooth HFP: telephone quality, and
/// using it as an output takes its microphone too). Windows lists it next
/// to the stereo endpoint of the same headset: "Casque (WH-1000XM4 Stereo)"
/// and "Casque pour téléphone (WH-1000XM4 Hands-Free AG Audio)".
fn hands_free(lex: &Lexicon, name: &str) -> bool {
    lex.has(cs_lang::lex::audio_devices::HANDS_FREE, name)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != *cb);
            cur.push((prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

fn word_fits(q: &str, d: &str) -> bool {
    if q == d {
        return true;
    }
    let (lq, ld) = (q.chars().count(), d.chars().count());
    if lq >= 3 && ld >= 3 && (d.starts_with(q) || q.starts_with(d)) {
        return true;
    }
    lq >= 5 && ld >= 5 && edit_distance(q, d) <= 1
}

fn query_word_fits(lex: &Lexicon, q: &str, name_words: &[String]) -> bool {
    if name_words.iter().any(|d| word_fits(q, d)) {
        return true;
    }
    // "Mac Book" said in two words for "MacBook".
    if q.chars().count() >= 3 && name_words.concat().contains(q) {
        return true;
    }
    // A family said in a word ("le casque"), which device names spell their
    // own way ("AirPods de John").
    use cs_lang::lex::audio_devices::{headphones, screen, speakers};
    [
        (headphones::SAID, headphones::NAMES),
        (screen::SAID, screen::NAMES),
        (speakers::SAID, speakers::NAMES),
    ]
    .iter()
    .any(|(said, names)| {
        lex.word(*said, q)
            && name_words
                .iter()
                .any(|d| lex.forms(*names).iter().any(|n| word_fits(n, d)))
    })
}

/// Which of `devices` the text names: an id, the whole name, the
/// distinctive words of a name (case, accents and the kind's own words
/// aside: "les AirPods", "le micro du MacBook"), an ordinal of the list
/// ("le deuxième"), the system default or the previous device. Several fit:
/// [`Match::Ambiguous`], never a guess.
pub fn match_device(lang: Lang, text: &str, devices: &[AudioDevice]) -> Match {
    use cs_lang::lex::audio_devices as w;
    let lex = cs_lang::lexicon(lang);
    if let Some(i) = devices.iter().position(|d| d.id == text.trim()) {
        return Match::One(i);
    }
    let norm = normalise(text);
    if norm.is_empty() {
        return Match::NoMatch;
    }
    let whole: Vec<usize> = devices
        .iter()
        .enumerate()
        .filter(|(_, d)| normalise(&d.name) == norm)
        .map(|(i, _)| i)
        .collect();
    if whole.len() == 1 {
        return Match::One(whole[0]);
    }
    let words: Vec<&str> = norm
        .split(' ')
        .filter(|x| !lex.word(w::FILLER, x) && !lex.word(w::GENERIC, x))
        .collect();
    if words.is_empty() {
        return Match::NoMatch;
    }
    if words.iter().all(|x| lex.word(w::DEFAULT, x)) {
        return Match::Default;
    }
    if words
        .iter()
        .all(|x| lex.word(w::PREVIOUS, x) || lex.word(w::BACK, x))
        && words.iter().any(|x| lex.word(w::PREVIOUS, x))
    {
        return Match::Previous;
    }
    if let [x] = words.as_slice()
        && let Some(n) = lex.ordinal(x)
    {
        let i = (n as usize).saturating_sub(1);
        return if i < devices.len() {
            Match::One(i)
        } else {
            Match::NoMatch
        };
    }
    let fits: Vec<usize> = devices
        .iter()
        .enumerate()
        .filter(|(_, d)| {
            let name_words: Vec<String> = normalise(&d.name).split(' ').map(String::from).collect();
            words.iter().all(|q| query_word_fits(&lex, q, &name_words))
        })
        .map(|(i, _)| i)
        .collect();
    // "Le casque" with a headset listed twice means its stereo endpoint,
    // unless the words asked for the hands-free one.
    let fits = if fits.len() > 1 && !hands_free(&lex, &norm) {
        let full: Vec<usize> = fits
            .iter()
            .copied()
            .filter(|i| !hands_free(&lex, &devices[*i].name))
            .collect();
        if full.is_empty() { fits } else { full }
    } else {
        fits
    };
    match fits.as_slice() {
        [] => Match::NoMatch,
        [i] => Match::One(*i),
        _ => Match::Ambiguous(fits),
    }
}

/// The kind the words name ("le micro", "la sortie"), if only one.
pub fn kind_hint(lang: Lang, text: &str) -> Option<DeviceKind> {
    use cs_lang::lex::audio_devices as w;
    let lex = cs_lang::lexicon(lang);
    match (
        lex.has(w::INPUT_WORDS, text),
        lex.has(w::OUTPUT_WORDS, text),
    ) {
        (true, false) => Some(DeviceKind::Input),
        (false, true) => Some(DeviceKind::Output),
        _ => None,
    }
}

// ---------------------------------------------------------------- safety

/// Whether a new microphone hears the user, after a switch made while the
/// user is expected to answer. The window opens once the assistant has
/// finished saying its confirmation (nothing is expected while it speaks),
/// and closes [`InputCheck::WINDOW`] later; speech heard at any time since
/// the switch settles it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputCheck {
    quiet_since: Option<Duration>,
}

/// What [`InputCheck::poll`] concludes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    Waiting,
    /// Speech was heard: the new microphone works.
    Heard,
    /// Nothing heard in the window: switch back.
    Silent,
    /// The assistant never went quiet (a long answer, a workflow): no
    /// verdict, the device stays.
    GaveUp,
}

impl InputCheck {
    /// How long the user has to say something once the assistant is quiet.
    pub const WINDOW: Duration = Duration::from_secs(10);
    /// No verdict after this long since the switch.
    pub const LIMIT: Duration = Duration::from_secs(90);

    pub fn new() -> Self {
        Self { quiet_since: None }
    }

    /// `now`: time since the switch. `heard`: speech confirmed on the
    /// input since the switch. `quiet`: the assistant says and plays
    /// nothing now.
    pub fn poll(&mut self, now: Duration, heard: bool, quiet: bool) -> CheckState {
        if heard {
            return CheckState::Heard;
        }
        match (self.quiet_since, quiet) {
            (None, true) => self.quiet_since = Some(now),
            (Some(_), false) => self.quiet_since = None,
            _ => {}
        }
        if let Some(q) = self.quiet_since
            && now.saturating_sub(q) >= Self::WINDOW
        {
            return CheckState::Silent;
        }
        if now >= Self::LIMIT {
            return CheckState::GaveUp;
        }
        CheckState::Waiting
    }
}

impl Default for InputCheck {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------- host

/// Where to switch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Follow the system default.
    Default,
    /// Back to the device used before the last switch.
    Previous,
    /// A listed device, by id.
    Device(String),
}

/// What a switch did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Switched {
    pub kind: DeviceKind,
    /// The device used now.
    pub device: String,
    pub follows_default: bool,
    /// The device used before, which "the previous one" goes back to.
    pub previous: Option<String>,
    /// Already selected: nothing changed.
    pub unchanged: bool,
    /// What the assistant says now (an output: on the new output; an
    /// input: and the app listens for an answer, switching back after
    /// about 10 s of silence).
    pub say: String,
}

/// Why a switch is made: an input switched for the conversation is
/// checked by the user's next answer; one chosen for a take is checked by
/// the take itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchFor {
    Conversation,
    Take,
}

#[async_trait]
pub trait AudioDevicesHost: Send + Sync {
    async fn list(&self) -> ApiResult<AudioDeviceList>;
    /// Switches through the settings path of the Audio settings screen. An
    /// input that cannot open is switched back at once (`Err`).
    async fn switch(&self, kind: DeviceKind, to: Target, why: SwitchFor) -> ApiResult<Switched>;
    /// Plays the test sound on the output in use.
    async fn test_output(&self) -> ApiResult<()>;
    /// The assistant's language (summaries are written to be said).
    async fn language(&self) -> Lang {
        Lang::English
    }
}

/// `set_audio_device`'s arguments.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetDeviceArgs {
    pub kind: DeviceKind,
    /// The device: its id or name from list_audio_devices, words of its
    /// name as the user said them ("les AirPods"), "default" for the
    /// system default, or "previous" for the device used before.
    pub device: String,
}

/// `set_audio_device`'s result.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SetDeviceOut {
    /// Switched, when one device fitted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub switched: Option<Switched>,
    /// Several devices fit: ask the user which one (nothing changed).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(id: &str, name: &str) -> (String, String, bool) {
        (id.into(), name.into(), false)
    }

    fn sample() -> AudioDeviceList {
        let inputs = vec![
            (
                "mbp-mic".to_string(),
                "Microphone MacBook Pro".to_string(),
                true,
            ),
            dev("airpods-in", "AirPods de John"),
            dev("usb", "Yeti Stereo Microphone"),
        ];
        let outputs = vec![
            (
                "mbp-out".to_string(),
                "Haut-parleurs MacBook Pro".to_string(),
                true,
            ),
            dev("airpods-out", "AirPods de John"),
            dev("dell", "DELL U2720Q"),
        ];
        build(&inputs, &outputs, None, Some("airpods-out"))
    }

    #[test]
    fn the_listing_marks_the_selection_and_the_default() {
        let l = sample();
        assert!(l.input_follows_default && !l.output_follows_default);
        assert_eq!(l.selected(DeviceKind::Input).unwrap().id, "mbp-mic");
        assert_eq!(l.selected(DeviceKind::Output).unwrap().id, "airpods-out");
        // In use first, then the system default.
        assert!(l.outputs[0].selected && !l.outputs[0].is_default);
        assert!(l.outputs[1].is_default && !l.outputs[1].selected);
        // A chosen device unplugged: not present, the default is used.
        let gone = build(
            &[dev("a", "A")],
            &[("b".into(), "B".into(), true)],
            Some("zz"),
            None,
        );
        assert!(!gone.input_present && gone.output_present);
        assert!(gone.inputs.iter().all(|d| !d.selected));
        assert!(gone.outputs[0].selected);
        let v = serde_json::to_value(&l).unwrap();
        assert_eq!(v["inputs"][0]["is_default"], true);
        assert_eq!(v["outputs"][0]["selected"], true);
    }

    #[test]
    fn the_device_in_use_comes_first_then_the_default_and_ordinals_follow() {
        let inputs = vec![
            dev("a", "Alpha"),
            ("def".to_string(), "Défaut".to_string(), true),
            dev("b", "Bravo"),
            dev("usb", "Yeti Stereo Microphone"),
        ];
        let l = build(&inputs, &[], Some("usb"), None);
        let ids: Vec<&str> = l.inputs.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["usb", "def", "a", "b"]);
        // Following the default: it is the one in use, first.
        let l2 = build(&inputs, &[], None, None);
        let ids: Vec<&str> = l2.inputs.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(
            ids,
            ["def", "a", "b"]
                .iter()
                .copied()
                .chain(["usb"])
                .collect::<Vec<_>>()
        );
        // "Le premier" / "le deuxième" name the devices in the order shown.
        assert_eq!(
            match_device(Lang::French, "le premier", &l.inputs),
            Match::One(0)
        );
        assert_eq!(l.inputs[0].id, "usb");
        assert_eq!(
            match_device(Lang::French, "le deuxième", &l.inputs),
            Match::One(1)
        );
        assert_eq!(l.inputs[1].id, "def");
    }

    #[test]
    fn the_summary_is_written_to_be_said() {
        assert_eq!(
            summary(&sample(), Lang::French),
            "Entrée : Microphone MacBook Pro. Deux autres entrées disponibles. \
             Sortie : AirPods de John. Deux autres sorties disponibles."
        );
        let one = build(
            &[("m".into(), "Mic".into(), true)],
            &[("o".into(), "Out".into(), true), dev("x", "X")],
            None,
            None,
        );
        assert_eq!(
            summary(&one, Lang::English),
            "Input: Mic. Output: Out. One other output available."
        );
        let gone = build(&[], &[("o".into(), "Out".into(), true)], Some("zz"), None);
        assert!(summary(&gone, Lang::French).contains("débranché"));
    }

    #[test]
    fn device_names_are_matched_on_their_distinctive_words() {
        let l = sample();
        let m = |t: &str, k: DeviceKind| match_device(Lang::French, t, l.of(k));
        use DeviceKind::{Input as I, Output as O};
        // Positives (outputs: the AirPods in use first, then the default).
        for (t, k, want) in [
            ("les AirPods", O, 0),
            ("AirPods", I, 1),
            ("le micro du MacBook", I, 0),
            ("le micro du macbook pro", I, 0),
            ("les haut-parleurs du Mac Book", O, 1),
            ("Yéti", I, 2),
            ("le yeti", I, 2),
            ("l'écran Dell", O, 2),
            ("la sortie de l'écran", O, 2),
            ("le casque", O, 0),
            ("mes écouteurs", I, 1),
            ("airpod", O, 0),
            ("Airpods de John", O, 0),
            ("airpods-out", O, 0),
            ("le deuxième", O, 1),
            ("la sortie HDMI", O, 2),
            ("the third", I, 2),
        ] {
            assert_eq!(m(t, k), Match::One(want), "{t}");
        }
        assert_eq!(m("par défaut", O), Match::Default);
        assert_eq!(m("la sortie par défaut", O), Match::Default);
        assert_eq!(m("default", I), Match::Default);
        assert_eq!(m("l'ancien micro", I), Match::Previous);
        assert_eq!(m("la sortie précédente", O), Match::Previous);
        assert_eq!(m("previous", O), Match::Previous);
        // Near misses: nothing guessed.
        for t in [
            "le micro",
            "la sortie",
            "les enceintes Sonos",
            "le cinquième",
            "John Pro Max",
            "",
        ] {
            assert_eq!(m(t, O), Match::NoMatch, "{t}");
        }
        // Ambiguous: the candidates, not a guess.
        let two = build(
            &[],
            &[
                dev("a", "AirPods de John"),
                dev("b", "AirPods Pro de Marie"),
                dev("c", "MacBook Pro"),
            ],
            None,
            None,
        );
        assert_eq!(
            match_device(Lang::French, "les AirPods", &two.outputs),
            Match::Ambiguous(vec![0, 1])
        );
        assert_eq!(
            match_device(Lang::French, "les AirPods de Marie", &two.outputs),
            Match::One(1)
        );
        assert_eq!(
            match_device(Lang::French, "pro", &two.outputs),
            Match::Ambiguous(vec![1, 2])
        );
    }

    /// Names as Windows gives them (WASAPI friendly names): the first four
    /// are this development machine's on 2026-11-26 (French Windows 11),
    /// the others the usual shapes (Realtek, USB, a Bluetooth headset's two
    /// endpoints, a screen on an NVIDIA card).
    #[test]
    fn windows_device_names_are_matched_too() {
        let inputs = vec![
            (
                "w-brio".to_string(),
                "Microphone (Logitech BRIO)".to_string(),
                true,
            ),
            dev("w-array", "Réseau de microphones (Realtek(R) Audio)"),
            dev(
                "w-hfp-in",
                "Casque pour téléphone (WH-1000XM4 Hands-Free AG Audio)",
            ),
            dev("w-usb-in", "Microphone (2- USB Audio Device)"),
        ];
        let outputs = vec![
            (
                "w-hp".to_string(),
                "Haut-parleurs (High Definition Audio Device)".to_string(),
                true,
            ),
            dev(
                "w-sync",
                "1 - SyncMaster (AMD High Definition Audio Device)",
            ),
            dev("w-spdif", "Sortie numérique (High Definition Audio Device)"),
            dev("w-a2dp", "Casque (WH-1000XM4 Stereo)"),
            dev(
                "w-hfp",
                "Casque pour téléphone (WH-1000XM4 Hands-Free AG Audio)",
            ),
            dev("w-usb", "Speakers (2- USB Audio Device)"),
            dev("w-dell", "DELL U2720Q (NVIDIA High Definition Audio)"),
        ];
        let l = build(&inputs, &outputs, None, None);
        let id = |t: &str, k: DeviceKind| match match_device(Lang::French, t, l.of(k)) {
            Match::One(i) => l.of(k)[i].id.clone(),
            other => format!("{other:?}"),
        };
        use DeviceKind::{Input as I, Output as O};
        for (t, k, want) in [
            ("le micro du casque", I, "w-hfp-in"),
            ("mon casque", I, "w-hfp-in"),
            ("la webcam Logitech", I, "Match::NoMatch"),
            ("le micro Logitech", I, "w-brio"),
            ("le Brio", I, "w-brio"),
            ("Microphone (Logitech BRIO)", I, "w-brio"),
            ("le réseau de microphones", I, "w-array"),
            ("le micro realtek", I, "w-array"),
            ("le micro USB", I, "w-usb-in"),
            // The headset's stereo endpoint, not its hands-free one.
            ("le casque", O, "w-a2dp"),
            ("les écouteurs", O, "w-a2dp"),
            ("le casque hands free", O, "w-hfp"),
            ("le casque pour téléphone", O, "w-hfp"),
            ("la sortie numérique", O, "w-spdif"),
            ("l'écran", O, "Match::Ambiguous"),
            ("l'écran Dell", O, "w-dell"),
            ("le SyncMaster", O, "w-sync"),
            ("les enceintes USB", O, "w-usb"),
            ("les haut-parleurs USB", O, "w-usb"),
            ("la sortie par défaut", O, "Match::Default"),
        ] {
            let got = id(t, k);
            let ok = if let Some(kind) = want.strip_prefix("Match::") {
                got.starts_with(kind)
            } else {
                got == want
            };
            assert!(ok, "{t}: {got}, wanted {want}");
        }
        // "Les enceintes" alone (the verb is taken off by the caller): both
        // speaker endpoints fit; asked.
        assert_eq!(
            match_device(Lang::French, "les enceintes", l.of(O)),
            Match::Ambiguous(vec![0, 5])
        );
        assert_eq!(
            kind_hint(Lang::French, "passe sur les enceintes"),
            Some(DeviceKind::Output)
        );
        assert_eq!(
            kind_hint(Lang::French, "le micro du casque"),
            Some(DeviceKind::Input)
        );
    }

    #[test]
    fn a_silent_new_microphone_is_noticed_after_the_assistant_is_quiet() {
        let s = Duration::from_secs;
        // Speaking for 6 s: the 10 s start when it is quiet.
        let mut c = InputCheck::new();
        assert_eq!(c.poll(s(0), false, false), CheckState::Waiting);
        assert_eq!(c.poll(s(6), false, true), CheckState::Waiting);
        assert_eq!(c.poll(s(15), false, true), CheckState::Waiting);
        assert_eq!(c.poll(s(16), false, true), CheckState::Silent);
        // Heard: settled, whenever.
        let mut c = InputCheck::new();
        assert_eq!(c.poll(s(1), false, true), CheckState::Waiting);
        assert_eq!(c.poll(s(9), true, true), CheckState::Heard);
        // The assistant speaks again (a second sentence): the window
        // restarts after it.
        let mut c = InputCheck::new();
        c.poll(s(0), false, true);
        c.poll(s(5), false, false);
        assert_eq!(c.poll(s(12), false, true), CheckState::Waiting);
        assert_eq!(c.poll(s(21), false, true), CheckState::Waiting);
        assert_eq!(c.poll(s(22), false, true), CheckState::Silent);
        // Never quiet: no verdict.
        let mut c = InputCheck::new();
        assert_eq!(c.poll(s(91), false, false), CheckState::GaveUp);
    }
}
