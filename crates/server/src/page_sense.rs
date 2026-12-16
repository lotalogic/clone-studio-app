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

//! What the page tools decide in code about a page, from facts the page's
//! fixed script gathered (`page_controls.js`, actions `assess` and `find`):
//! whether the page asks the user to sign in, whether a dialog covers it
//! and what kind, and which rows or links match a name as it was heard.
//! Nothing site-specific: roles, input types, layout and a few words in
//! common languages. Pure and table-tested; the host runs the script.
//!
//! What a page shows is the site's data. These rules only choose what the
//! tool result tells the model to do (wait for the user, dismiss a notice,
//! refuse a consent banner, ask); every click is still the model's own
//! `control_page` call within a request of the user.

use cs_lang::mt;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

/// Facts about the page now (`page_controls.js` `assess`).
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct PageEvidence {
    /// Visible text fields by kind (never their content).
    pub fields: FieldCounts,
    /// Visible square pictures (canvas, img, svg) of at least 150 px.
    pub qr: u32,
    /// One of them is named as a QR code (label, alt, title).
    pub qr_labelled: bool,
    /// Visible headings (h1, h2, role heading), outside header and nav.
    pub headings: Vec<String>,
    /// Visible buttons and button-like links outside header and nav.
    pub buttons: Vec<String>,
    /// Visible text of the page, capped.
    pub text: String,
    /// Visible list or grid items in view, outside header and nav: the sign
    /// of content (a list of chats, articles).
    pub content_items: u32,
    /// What covers the content, if anything.
    pub dialog: Option<DialogEvidence>,
    /// `document.readyState` (empty: an older script, unknown).
    pub ready_state: String,
    /// Elements in the body: a page still booting has a handful.
    pub nodes: u32,
    /// A visible progress bar or a busy region (`aria-busy`): a web app's
    /// loading screen.
    pub busy: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct FieldCounts {
    pub password: u32,
    /// `autocomplete=one-time-code`, or a short numeric code field.
    pub otp: u32,
    pub email: u32,
    pub tel: u32,
    /// `autocomplete=username` or a field named like a login.
    pub username: u32,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct DialogEvidence {
    pub title: String,
    pub text: String,
    pub buttons: Vec<DialogButton>,
    /// Visible form fields inside it.
    pub fields: u32,
    /// How it was found: `modal` (declared), `overlay` (covers the content
    /// by layout).
    pub how: String,
    /// Whether it covers the page's composer (the last text box in view,
    /// hit-tested at its centre); `None`: the page has none.
    pub covers_compose: Option<bool>,
    /// What decided it, for the log (no page text).
    pub facts: DialogFacts,
}

/// The layout facts of a dialog, logged when a host step stops on it.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct DialogFacts {
    /// Sampled points of the viewport it covers (of 5; 5 for a declared
    /// modal).
    pub points: u32,
    /// Its area, in percent of the viewport.
    pub area: u32,
    pub role: String,
    pub tag: String,
    pub modal: bool,
    pub buttons: u32,
}

impl DialogEvidence {
    /// A layer found by layout alone that leaves the composer free: the page
    /// can be used beside it (a banner, a side panel), so it blocks
    /// nothing. A declared modal always blocks.
    pub fn leaves_compose_free(&self) -> bool {
        self.how == "overlay" && self.covers_compose == Some(false)
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
pub struct DialogButton {
    pub id: String,
    pub label: String,
    /// The least committing way to close a notice: click this one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dismiss: bool,
    /// A consent banner's refusing option (reject all, essential only).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub refuses: bool,
}

/// The page's state as the model is told it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PageStateKind {
    Ready,
    // The document is loading, or still nearly empty: not `ready` yet (a
    // plain comment: the tool schema stays a plain enum).
    Loading,
    SignIn,
    BlockedByDialog,
}

impl PageStateKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Loading => "loading",
            Self::SignIn => "sign_in",
            Self::BlockedByDialog => "blocked_by_dialog",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DialogKind {
    /// Informational, only dismiss-like actions, no field.
    Notice,
    /// Asks for a decision or consent (or unsure).
    Choice,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DialogHint {
    pub kind: DialogKind,
    /// A cookie or tracking consent banner.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub consent: bool,
    /// The site's words (data), capped.
    pub title: String,
    pub text: String,
    pub buttons: Vec<DialogButton>,
    /// Which word class made it a choice (`consent`, `choice`, `buttons`:
    /// neither, but its buttons are no close or acknowledge, `fields`), or
    /// `notice`: for the log only.
    #[serde(skip)]
    pub matched: &'static str,
}

/// `state` in `open_page`'s and `control_page`'s results.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PageStateHint {
    pub state: PageStateKind,
    /// Why, in code's words (`a QR code to scan`, `a password field`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialog: Option<DialogHint>,
    /// What to do, decided in code.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub instruction: String,
}

/// Notices a request may dismiss on its own: another may follow one, not
/// an endless chain.
pub const DISMISSALS_PER_TURN: u32 = 3;

fn norm(s: &str) -> String {
    cs_lang::fold(s)
}

/// `needle` appears in `hay` as whole words (both normalised).
fn has_words(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let h = format!(" {hay} ");
    h.contains(&format!(" {needle} "))
}

/// `hay` (normalised) holds a phrase of `c` in any language: a site is in
/// its own language (`web_controls.toml`).
fn any_words(hay: &str, c: cs_lang::Concept) -> bool {
    cs_lang::universal()
        .forms(c)
        .iter()
        .any(|w| has_words(hay, w))
}

/// The whole label is a phrase of `c`, in any language.
fn whole(label: &str, c: cs_lang::Concept) -> bool {
    cs_lang::universal().is(c, label)
}

fn is_close_symbol(label: &str) -> bool {
    matches!(label.trim(), "×" | "✕" | "✖" | "x" | "X" | "╳")
}

fn cap(s: &str, n: usize) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= n {
        return one;
    }
    let mut out: String = one.chars().take(n - 1).collect();
    out.push('…');
    out
}

/// The page's state, from its facts. A dialog over the page comes first
/// (it must go before anything else can be done, a sign-in page's
/// included); then a sign-in wall; else ready.
pub fn assess(e: &PageEvidence) -> PageStateHint {
    if is_loading(e) {
        return PageStateHint {
            state: PageStateKind::Loading,
            reason: Some(mt!(page_sense::STILL_LOADING)),
            dialog: None,
            instruction: mt!(page_sense::LOADING),
        };
    }
    if let Some(d) = e.dialog.as_ref().filter(|d| !d.leaves_compose_free()) {
        let hint = classify_dialog(d);
        let instruction = dialog_instruction(&hint);
        return PageStateHint {
            state: PageStateKind::BlockedByDialog,
            reason: Some(match hint.kind {
                DialogKind::Notice => mt!(page_sense::NOTICE_COVERS),
                DialogKind::Choice if hint.consent => mt!(page_sense::CONSENT_COVERS),
                DialogKind::Choice => mt!(page_sense::DIALOG_COVERS),
            }),
            dialog: Some(hint),
            instruction,
        };
    }
    if let Some(reason) = sign_in_reason(e) {
        return PageStateHint {
            instruction: mt!(page_sense::SIGN_IN, reason = reason),
            state: PageStateKind::SignIn,
            reason: Some(reason),
            dialog: None,
        };
    }
    PageStateHint {
        state: PageStateKind::Ready,
        reason: None,
        dialog: None,
        instruction: String::new(),
    }
}

/// Elements under which a page is taken as still booting when it shows
/// nothing interactive (no field, QR code, heading, button, item or dialog).
pub const BOOTING_NODES: u32 = 120;

/// Still loading: the document is not complete, or it is nearly empty / a
/// single-page app splash shell before its first interactive render. `ready`
/// needs neither.
pub fn is_loading(e: &PageEvidence) -> bool {
    if !e.ready_state.is_empty() && e.ready_state != "complete" {
        return true;
    }
    let f = &e.fields;
    let nothing = f.password + f.otp + f.email + f.tel + f.username == 0
        && e.qr == 0
        && e.headings.len() <= 1
        && e.buttons.is_empty()
        && e.content_items == 0
        && e.dialog.is_none()
        && e.text.trim().chars().count() < 200;
    // Known only from a script that counts (older ones say 0).
    let booting = nothing && e.nodes > 0 && e.nodes < BOOTING_NODES;
    // A loading screen: a progress bar over a page with no field and no
    // content yet (a message list's own bars come with its items).
    let splash = e.busy
        && f.password + f.otp + f.email + f.tel + f.username == 0
        && e.qr == 0
        && e.content_items < 3;
    booting || splash
}

fn sign_in_reason(e: &PageEvidence) -> Option<String> {
    let f = &e.fields;
    if f.password > 0 {
        return Some(mt!(page_sense::PASSWORD_FIELD));
    }
    if f.otp > 0 {
        return Some(mt!(page_sense::ONE_TIME_CODE_FIELD));
    }
    let headings: Vec<String> = e.headings.iter().map(|h| norm(h)).collect();
    let text = norm(&e.text);
    let has_qr_words = any_words(&text, cs_lang::lex::web_controls::QR)
        || headings
            .iter()
            .any(|h| any_words(h, cs_lang::lex::web_controls::QR));
    if e.qr > 0 && (e.qr_labelled || has_qr_words) {
        return Some(mt!(page_sense::QR_CODE));
    }
    let has_sign_in_words = any_words(&text, cs_lang::lex::web_controls::SIGN_IN)
        || headings
            .iter()
            .any(|h| any_words(h, cs_lang::lex::web_controls::SIGN_IN))
        || e.buttons
            .iter()
            .any(|b| any_words(&norm(b), cs_lang::lex::web_controls::SIGN_IN));
    // A QR sign-in screen whose QR canvas is still loading/refreshing (`qr == 0`),
    // showing sign-in and scan instructions with no content list (whether the
    // title is a heading or a styled div; numbered steps can appear as up to ~5 items).
    if e.content_items < 6 && has_qr_words && has_sign_in_words {
        return Some(mt!(page_sense::QR_CODE));
    }
    let ids = f.email + f.tel + f.username;
    // A sign-in form, not a page with a sign-in link in its header (the
    // header and nav are left out by the script) nor a content page with a
    // newsletter field.
    if ids > 0 && e.content_items < 8 {
        let heading = headings
            .iter()
            .any(|h| any_words(h, cs_lang::lex::web_controls::SIGN_IN));
        let button = e
            .buttons
            .iter()
            .any(|b| whole(b, cs_lang::lex::web_controls::SIGN_IN));
        if heading || button {
            return Some(mt!(page_sense::SIGN_IN_FORM));
        }
    }
    None
}

/// Notice or choice, decided in code; when unsure, a choice.
pub fn classify_dialog(d: &DialogEvidence) -> DialogHint {
    let words = norm(&format!(
        "{} {} {}",
        d.title,
        d.text,
        d.buttons
            .iter()
            .map(|b| b.label.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    ));
    let consent = any_words(&words, cs_lang::lex::web_controls::CONSENT);
    let mut buttons: Vec<DialogButton> = d
        .buttons
        .iter()
        .take(8)
        .map(|b| DialogButton {
            id: b.id.clone(),
            label: cap(&b.label, 60),
            dismiss: false,
            refuses: false,
        })
        .collect();
    let close = |l: &str| is_close_symbol(l) || whole(l, cs_lang::lex::web_controls::CLOSE);
    let ack = |l: &str| whole(l, cs_lang::lex::web_controls::ACK);
    let choice_words = any_words(&words, cs_lang::lex::web_controls::CHOICE);
    let plain_buttons = (1..=2).contains(&buttons.len())
        && buttons.iter().all(|b| close(&b.label) || ack(&b.label));
    let notice = d.fields == 0 && !consent && !choice_words && plain_buttons;
    let matched = if notice {
        "notice"
    } else if consent {
        "consent"
    } else if choice_words {
        "choice"
    } else if d.fields > 0 {
        "fields"
    } else {
        "buttons"
    };
    let kind = if notice {
        // The least committing: close / not now over continue / ok.
        let pick = buttons
            .iter()
            .position(|b| close(&b.label))
            .unwrap_or_default();
        buttons[pick].dismiss = true;
        DialogKind::Notice
    } else {
        if consent {
            for b in &mut buttons {
                b.refuses = whole(&b.label, cs_lang::lex::web_controls::REFUSE);
            }
        }
        DialogKind::Choice
    };
    DialogHint {
        kind,
        consent,
        title: cap(&d.title, 120),
        text: cap(&d.text, 160),
        buttons,
        matched,
    }
}

fn dialog_instruction(h: &DialogHint) -> String {
    match h.kind {
        DialogKind::Notice => {
            let id = h
                .buttons
                .iter()
                .find(|b| b.dismiss)
                .map(|b| b.id.as_str())
                .unwrap_or_default();
            mt!(page_sense::NOTICE, button = id)
        }
        DialogKind::Choice if h.consent => match h.buttons.iter().find(|b| b.refuses) {
            Some(b) => mt!(page_sense::CONSENT_REFUSE, button = b.id),
            None => mt!(page_sense::CONSENT_NO_REFUSE),
        },
        DialogKind::Choice => mt!(page_sense::DIALOG),
    }
}

// ---------------------------------------------------------------- find

/// A row, link or button the script listed for `find`.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct FindItem {
    pub id: String,
    /// The item's own name (a row's first line: a chat's contact).
    pub title: String,
    /// Its whole label (a chat row: name, last message, time).
    pub label: String,
    pub role: String,
    pub offscreen: bool,
    /// A row of a list or grid (a chat in the list), not a control inside
    /// the content.
    pub row: bool,
    /// Selected or current (the conversation open now).
    pub selected: bool,
    /// The list it belongs to: its role (`grid`, `list`, `listbox`…) or tag
    /// (`ul`, `ol`); empty when none.
    pub list: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum MatchBand {
    /// The words as said, accents and case aside.
    Exact,
    /// Every word said matches, allowing speech-to-text spellings.
    Close,
    /// Only some words match (a first name alone, part of a label).
    Weak,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct FindCandidate {
    pub id: String,
    /// The site's label (data).
    pub label: String,
    pub role: String,
    #[serde(rename = "match")]
    pub band: MatchBand,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub offscreen: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub row: bool,
    /// Already selected or open.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub selected: bool,
}

/// Candidates returned at most.
pub const FIND_MAX: usize = 5;

/// A rough sound key: spellings of one spoken name fold together (f / ph /
/// v / w, c / k / q, y / i, z / s, a silent h, doubled letters, a final
/// mute e).
pub fn sound_key(word: &str) -> String {
    let w = norm(word).replace(' ', "");
    let w = w.replace("ph", "f").replace("ck", "k");
    let chars: Vec<char> = w.chars().collect();
    let mut s = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let next = chars.get(i + 1).copied();
        let mapped = match c {
            'v' | 'w' => 'f',
            'k' | 'q' => 'k',
            'c' if matches!(next, Some('e' | 'i' | 'y')) => 's',
            'c' => 'k',
            'z' => 's',
            'y' => 'i',
            'h' => continue,
            c => c,
        };
        s.push(mapped);
    }
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    if out.chars().count() > 3 && out.ends_with('e') {
        out.pop();
    }
    out
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur.push(sub.min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// How well one word said matches one word of a label: 2 the same word,
/// 1 the same within speech-to-text spellings, 0 not.
fn word_match(said: &str, word: &str) -> u8 {
    if said == word {
        return 2;
    }
    let (a, b) = (sound_key(said), sound_key(word));
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    // The allowance scales with the word as written ("Ann" for "Alice": one
    // letter of four), the distance is the smaller of the written and the
    // sound forms'.
    let len = said.chars().count().max(word.chars().count());
    let allowed = match len {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    };
    u8::from(levenshtein(&a, &b).min(levenshtein(said, word)) <= allowed)
}

/// How `text` (a name as heard) matches `name`: its band, and a score to
/// order within it.
fn band_of(said: &str, name: &str) -> Option<(MatchBand, u32)> {
    let s = norm(said);
    let n = norm(name);
    if s.is_empty() || n.is_empty() {
        return None;
    }
    if has_words(&n, &s) {
        // The fewer other words, the better ("Alice" over "Alice-Sophie B").
        let extra = n.split(' ').count().saturating_sub(s.split(' ').count()) as u32;
        return Some((MatchBand::Exact, 1000 - extra.min(999)));
    }
    let words: Vec<&str> = n.split(' ').collect();
    let said: Vec<&str> = s.split(' ').collect();
    let mut matched = 0u32;
    let mut score = 0u32;
    for w in &said {
        let best = words.iter().map(|x| word_match(w, x)).max().unwrap_or(0);
        if best > 0 {
            matched += 1;
            score += u32::from(best);
        }
    }
    if matched == said.len() as u32 {
        return Some((MatchBand::Close, 500 + score));
    }
    // A word of three letters or more matched: a candidate all the same.
    if said
        .iter()
        .any(|w| w.chars().count() >= 3 && words.iter().any(|x| word_match(w, x) > 0))
    {
        return Some((MatchBand::Weak, score));
    }
    None
}

/// How a short answer as heard names `label` (an option shown): `Exact`
/// when its words are a run of the label's, `Close` when each of them is
/// one of the label's allowing speech-to-text spellings; a partial match
/// (`Weak`) is none. The score orders labels within a band (fewer other
/// words first).
pub fn names_label(said: &str, label: &str) -> Option<(MatchBand, u32)> {
    band_of(said, label).filter(|(b, _)| *b != MatchBand::Weak)
}

/// A name as heard fits `title` (a discussion's header): every word said
/// is one of its words, allowing speech-to-text spellings ("Alice" or
/// "Alyce" for "Alice Taylor"). What decides that the discussion open is
/// the one asked, before any search that could find others named alike.
pub fn fits(said: &str, title: &str) -> bool {
    band_of(said, title).is_some_and(|(b, _)| b != MatchBand::Weak)
}

/// The items matching a name as heard, best first, at most [`FIND_MAX`]:
/// by the item's own name first; a match only in the rest of its label (a
/// chat's last message) is weak at best.
pub fn rank(said: &str, items: &[FindItem]) -> Vec<FindCandidate> {
    let mut found: Vec<(MatchBand, u32, usize)> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        let own = if it.title.is_empty() {
            &it.label
        } else {
            &it.title
        };
        let mut by_name = band_of(said, own);
        // A control whose name merely contains the words in a longer label
        // ("Options of Alice's message"): weak; a list row is the item.
        if !it.row
            && let Some((band, score)) = by_name
            && band != MatchBand::Weak
            && norm(own).split(' ').count() > norm(said).split(' ').count() + 2
        {
            by_name = Some((MatchBand::Weak, score / 2));
        }
        let by_label = band_of(said, &it.label).map(|(_, s)| (MatchBand::Weak, s / 4));
        if let Some((band, score)) = by_name.or(by_label) {
            found.push((band, score, i));
        }
    }
    // Rows before other controls within a band.
    found.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(items[b.2].row.cmp(&items[a.2].row))
            .then(b.1.cmp(&a.1))
            .then(a.2.cmp(&b.2))
    });
    found
        .into_iter()
        .take(FIND_MAX)
        .map(|(band, _, i)| {
            let it = &items[i];
            FindCandidate {
                id: it.id.clone(),
                label: cap(
                    if it.title.is_empty() {
                        &it.label
                    } else {
                        &it.title
                    },
                    100,
                ),
                role: it.role.clone(),
                band,
                offscreen: it.offscreen,
                row: it.row,
                selected: it.selected,
            }
        })
        .collect()
}

/// The one candidate to act on without asking: exactly one exact or close
/// match (then several exact ones, or one exact among close ones, are
/// told apart by the user).
pub fn single_match(c: &[FindCandidate]) -> Option<&FindCandidate> {
    let mut strong: Vec<&FindCandidate> = c.iter().filter(|x| x.band != MatchBand::Weak).collect();
    // A list row and a control both named so: the row is the item.
    if strong.iter().any(|x| x.row) {
        strong.retain(|x| x.row);
    }
    match strong.as_slice() {
        [one] => Some(one),
        [first, rest @ ..] if first.band == MatchBand::Exact => rest
            .iter()
            .all(|x| x.band == MatchBand::Close)
            .then_some(*first),
        _ => None,
    }
}

/// What [`near`] found among a page's discussions for a name that matched
/// none of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Near {
    /// One title is closer than every other: asked about, never opened.
    One(String),
    /// Several are equally close: offered to choose from.
    Several(Vec<String>),
    None,
}

/// How far a word as heard is from a word of a title, with the relaxed
/// allowance of [`near`]; `None` past it. Short words get one edit, which
/// [`word_match`] refuses them: speech to text turns a short name into the
/// nearest common word ("Ana" heard as "and"), and a two- or three-letter
/// name has no room for any other kind of mistake.
fn near_word(said: &str, word: &str) -> Option<usize> {
    if said.chars().count() < 2 || word.chars().count() < 2 {
        return (said == word).then_some(0);
    }
    let (a, b) = (sound_key(said), sound_key(word));
    let d = if a.is_empty() || b.is_empty() {
        levenshtein(said, word)
    } else {
        levenshtein(&a, &b).min(levenshtein(said, word))
    };
    let len = said.chars().count().max(word.chars().count());
    let allowed = match len {
        0..=3 => 1,
        4..=7 => 2,
        _ => 3,
    };
    (d <= allowed).then_some(d)
}

/// The discussion titles (as the page lists them) closest to a name as
/// heard that none of them matched: every word said must be near one of a
/// title's words ([`near_word`]); the smallest total distance wins, then
/// the fewest other words. One such title alone is [`Near::One`]; a tie is
/// [`Near::Several`] (at most [`FIND_MAX`]). Code only: the titles are the
/// site's data and never reach a model.
pub fn near(said: &str, titles: &[String]) -> Near {
    let s = norm(said);
    let said: Vec<&str> = s.split(' ').filter(|w| !w.is_empty()).collect();
    if said.is_empty() {
        return Near::None;
    }
    let mut scored: Vec<((usize, usize), &String)> = Vec::new();
    for t in titles {
        let n = norm(t);
        let words: Vec<&str> = n.split(' ').filter(|w| !w.is_empty()).collect();
        if words.is_empty() {
            continue;
        }
        let mut total = 0;
        let fits = said.iter().all(
            |w| match words.iter().filter_map(|x| near_word(w, x)).min() {
                Some(d) => {
                    total += d;
                    true
                }
                None => false,
            },
        );
        if fits && !scored.iter().any(|(_, x)| *x == t) {
            scored.push(((total, words.len().saturating_sub(said.len())), t));
        }
    }
    let Some(best) = scored.iter().map(|(k, _)| *k).min() else {
        return Near::None;
    };
    let top: Vec<String> = scored
        .iter()
        .filter(|(k, _)| *k == best)
        .map(|(_, t)| (*t).clone())
        .take(FIND_MAX)
        .collect();
    match top.as_slice() {
        [one] => Near::One(one.clone()),
        _ => Near::Several(top),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_name_heard_as_a_common_word_is_near_its_discussion() {
        let rows = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let page = rows(&["Alice Taylor", "Ana", "Bob", "Work group"]);
        // Not a match by the page's own rule, near by the relaxed one.
        assert!(!fits("Ann", "Ana"));
        assert_eq!(near("Ann", &page), Near::One("Ana".into()));
        assert_eq!(near("Bop", &page), Near::One("Bob".into()));
        // A longer name, two letters off.
        assert_eq!(near("Alis Tailor", &page), Near::One("Alice Taylor".into()));
        // Equally near: offered, never guessed.
        let two = rows(&["Ana", "Ann", "Bob"]);
        assert!(matches!(near("Ane", &two), Near::Several(l) if l.len() == 2));
        // Nothing near.
        assert_eq!(near("Carol", &page), Near::None);
        assert_eq!(near("", &page), Near::None);
        // Every word said must be near one of the title's.
        assert_eq!(near("Ana Miller", &page), Near::None);
        // One letter is never near anything but itself.
        assert_eq!(near("b", &rows(&["Bo"])), Near::None);
    }

    fn ev(json: &str) -> PageEvidence {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn sign_in_walls_and_pages_that_are_not() {
        // A QR linking page (WhatsApp Web's shape, no site name used).
        let qr = ev(r#"{"qr":1,"headings":["Steps to log in"],
            "text":"Scan the QR code with your phone | Link with phone number instead","content_items":0}"#);
        let h = assess(&qr);
        assert_eq!(h.state, PageStateKind::SignIn);
        assert_eq!(h.reason.as_deref(), Some("a QR code to scan"));
        assert!(h.instruction.contains("do not ask anything else"));
        // French.
        let qr_fr =
            ev(r#"{"qr":1,"text":"Utilisez WhatsApp sur votre ordinateur | Scannez le code QR"}"#);
        assert_eq!(assess(&qr_fr).state, PageStateKind::SignIn);
        // A classic login form.
        let login = ev(
            r#"{"fields":{"email":1,"password":1},"headings":["Se connecter"],"buttons":["Se connecter"]}"#,
        );
        assert_eq!(assess(&login).reason.as_deref(), Some("a password field"));
        // Its first step (email only, password on the next page).
        let step = ev(r#"{"fields":{"email":1},"headings":["Sign in"],"buttons":["Next"]}"#);
        assert_eq!(assess(&step).state, PageStateKind::SignIn);
        // A logged-in two-pane app: lists, a search field, square avatars.
        let app = ev(
            r#"{"qr":0,"headings":["Chats"],"buttons":["New chat"],"content_items":19,"text":"Alice 14:02 | Paul"}"#,
        );
        assert_eq!(assess(&app).state, PageStateKind::Ready);
        // A news page with "Se connecter" in its header (left out by the
        // script) and a newsletter field among many articles.
        let news = ev(
            r#"{"fields":{"email":1},"headings":["Les titres du jour"],"buttons":["S'abonner"],"content_items":24}"#,
        );
        assert_eq!(assess(&news).state, PageStateKind::Ready);
        // A square picture without any word of scanning: not a QR wall.
        let photo = ev(r#"{"qr":1,"headings":["Recettes"],"text":"Tarte aux pommes"}"#);
        assert_eq!(assess(&photo).state, PageStateKind::Ready);
    }

    fn dialog(title: &str, text: &str, buttons: &[&str], fields: u32) -> PageEvidence {
        PageEvidence {
            dialog: Some(DialogEvidence {
                title: title.into(),
                text: text.into(),
                fields,
                how: "modal".into(),
                buttons: buttons
                    .iter()
                    .enumerate()
                    .map(|(i, l)| DialogButton {
                        id: format!("b{i}"),
                        label: (*l).into(),
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    /// A layer found by layout that leaves the page's composer free (a
    /// "get the app" panel beside the conversation) is not in the way; a
    /// declared modal is, wherever it sits; a layer over the composer is.
    #[test]
    fn a_layer_beside_the_composer_does_not_block() {
        let mut e = dialog(
            "Get the app",
            "Faster on your phone.",
            &["Open", "Learn more", "Settings"],
            0,
        );
        e.content_items = 12;
        let d = e.dialog.as_mut().unwrap();
        d.how = "overlay".into();
        d.covers_compose = Some(false);
        assert_eq!(assess(&e).state, PageStateKind::Ready);
        e.dialog.as_mut().unwrap().covers_compose = Some(true);
        assert_eq!(assess(&e).state, PageStateKind::BlockedByDialog);
        e.dialog.as_mut().unwrap().covers_compose = None;
        assert_eq!(assess(&e).state, PageStateKind::BlockedByDialog);
        let d = e.dialog.as_mut().unwrap();
        d.how = "modal".into();
        d.covers_compose = Some(false);
        assert_eq!(assess(&e).state, PageStateKind::BlockedByDialog);
        // What it says is its own short text, capped.
        let long = "x".repeat(400);
        let h = classify_dialog(&DialogEvidence {
            text: long,
            ..Default::default()
        });
        assert!(h.text.chars().count() <= 161, "{}", h.text.len());
    }

    #[test]
    fn dialogs_are_notices_or_choices() {
        // "What's new" with Continue: a notice, dismissed by Continue.
        let h = assess(&dialog(
            "What's new",
            "Chats now load faster.",
            &["Continue"],
            0,
        ));
        assert_eq!(h.state, PageStateKind::BlockedByDialog);
        let d = h.dialog.as_ref().unwrap();
        assert_eq!(d.kind, DialogKind::Notice);
        assert!(d.buttons[0].dismiss);
        assert!(h.instruction.contains("click on b0"), "{}", h.instruction);
        // Both: the least committing.
        let h = assess(&dialog("Nouveau", "", &["Continuer", "Plus tard"], 0));
        let d = h.dialog.unwrap();
        assert_eq!(d.kind, DialogKind::Notice);
        assert!(!d.buttons[0].dismiss && d.buttons[1].dismiss);
        // A close cross.
        let d = assess(&dialog("Tip", "Pin your chats.", &["×"], 0))
            .dialog
            .unwrap();
        assert_eq!(d.kind, DialogKind::Notice);
        // Cookies: a choice, the refusing option flagged.
        let h = assess(&dialog(
            "We value your privacy",
            "We use cookies to improve your experience.",
            &["Accept all", "Reject all", "Customise"],
            0,
        ));
        let d = h.dialog.as_ref().unwrap();
        assert_eq!(d.kind, DialogKind::Choice);
        assert!(d.consent);
        assert!(d.buttons[1].refuses && !d.buttons[0].refuses);
        assert!(h.instruction.contains("click on b1"), "{}", h.instruction);
        // French consent without a clear refusal: tell the user.
        let h = assess(&dialog(
            "Vos choix",
            "Nous utilisons des cookies.",
            &["Accepter", "Paramétrer"],
            0,
        ));
        assert!(h.instruction.contains("wait"));
        // Terms with only Accept: a choice, nothing to click.
        let h = assess(&dialog(
            "Updated terms",
            "Please review our new terms of service.",
            &["Accept"],
            0,
        ));
        let d = h.dialog.as_ref().unwrap();
        assert_eq!(d.kind, DialogKind::Choice);
        assert!(!d.buttons[0].dismiss && !d.buttons[0].refuses);
        assert!(h.instruction.contains("Do not decide"));
        // "OK" but about notifications: a choice.
        let d = assess(&dialog(
            "Turn on notifications",
            "Get notified of new messages.",
            &["OK", "Not now"],
            0,
        ))
        .dialog
        .unwrap();
        assert_eq!(d.kind, DialogKind::Choice);
        // A field: a choice.
        let d = assess(&dialog("Rename", "", &["OK"], 1)).dialog.unwrap();
        assert_eq!(d.kind, DialogKind::Choice);
        // Three neutral buttons: unsure, so a choice.
        let d = assess(&dialog("Hello", "", &["OK", "Close", "Later"], 0))
            .dialog
            .unwrap();
        assert_eq!(d.kind, DialogKind::Choice);
        // A dialog over a sign-in page comes first.
        let mut e = dialog("Cookies", "", &["Reject all", "Accept all"], 0);
        e.fields.password = 1;
        assert_eq!(assess(&e).state, PageStateKind::BlockedByDialog);
    }

    fn item(id: &str, title: &str, label: &str) -> FindItem {
        FindItem {
            id: id.into(),
            title: title.into(),
            label: label.into(),
            role: "row".into(),
            offscreen: false,
            row: true,
            selected: false,
            list: "grid".into(),
        }
    }

    #[test]
    fn a_row_wins_over_a_control_inside_the_conversation() {
        let mut rows = vec![item("row", "Alice Taylor", "Alice Taylor 14:02")];
        // The header of the open conversation and a message's menu.
        rows.push(FindItem {
            role: "button".into(),
            row: false,
            ..item("menu", "Ouvrir les options du message de Alice Taylor", "")
        });
        rows.push(FindItem {
            role: "button".into(),
            row: false,
            ..item("head", "Alice Taylor", "Alice Taylor en ligne")
        });
        let r = rank("Alice Tayler", &rows);
        assert_eq!(r[0].id, "row");
        assert_eq!(
            r.iter().find(|c| c.id == "menu").unwrap().band,
            MatchBand::Weak
        );
        assert_eq!(single_match(&r).map(|c| c.id.as_str()), Some("row"));
        // Already open: the row says so.
        rows[0].selected = true;
        let r = rank("Alice", &rows);
        assert!(single_match(&r).unwrap().selected);
    }

    #[test]
    fn names_as_heard_find_their_rows() {
        let rows = vec![
            item("1", "Alice Taylor", "Alice Taylor 14:02 Vocal 0:31"),
            item("2", "Paul Martin", "Paul Martin hier Bonne soirée"),
            item("3", "Alice Miller", "Alice Miller lundi À demain"),
            item("4", "Hélène Faure", "Hélène Faure 09:12 Photo"),
            item("5", "Famille", "Famille Paul: j'arrive"),
        ];
        let best = |s: &str| {
            let r = rank(s, &rows);
            r.first().map(|c| (c.id.clone(), c.band))
        };
        // Exact, accents and case aside.
        assert_eq!(best("helene faure"), Some(("4".into(), MatchBand::Exact)));
        // Speech-to-text spellings: f / ff / ph, a silent h, a letter.
        for said in [
            "Alice Tayler",
            "Halice Tailor",
            "Alyce Taylor",
            "Alis Taylor",
        ] {
            assert_eq!(best(said), Some(("1".into(), MatchBand::Close)), "{said}");
            assert!(single_match(&rank(said, &rows)).is_some(), "{said}");
        }
        // The surname alone, as heard.
        let r = rank("Tailer", &rows);
        assert_eq!(r[0].id, "1");
        assert_eq!(single_match(&r).map(|c| c.id.as_str()), Some("1"));
        // A first name two contacts share: two, the user chooses.
        let r = rank("Alice", &rows);
        assert_eq!(
            r.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["1", "3"]
        );
        assert!(single_match(&r).is_none());
        // A word only in another row's last message: weak, never alone.
        let r = rank("Paul", &rows);
        assert_eq!(r[0].id, "2");
        assert_eq!(r[0].band, MatchBand::Exact);
        assert_eq!(r[1].band, MatchBand::Weak);
        assert_eq!(single_match(&r).map(|c| c.id.as_str()), Some("2"));
        // No one.
        assert!(rank("Zoé Dupont", &rows).is_empty());
        assert_eq!(sound_key("Taylor"), sound_key("Tailor"));
        assert_eq!(sound_key("Halice"), sound_key("Alice"));
    }

    /// The run of 2026-11-27: called `ready` two seconds after navigation.
    /// A document still loading, a nearly empty app, a loading screen with
    /// its progress bar: `loading`. The login page (numbered steps and a QR
    /// code): `sign_in`.
    #[test]
    fn loading_is_never_ready_and_the_login_page_is_sign_in() {
        let base = PageEvidence {
            ready_state: "complete".into(),
            nodes: 400,
            ..Default::default()
        };
        let state = |e: &PageEvidence| assess(e).state;
        assert_eq!(
            state(&PageEvidence {
                ready_state: "interactive".into(),
                ..base.clone()
            }),
            PageStateKind::Loading
        );
        assert_eq!(
            state(&PageEvidence {
                nodes: 12,
                ..base.clone()
            }),
            PageStateKind::Loading
        );
        assert_eq!(
            state(&PageEvidence {
                busy: true,
                text: "WhatsApp | End-to-end encrypted".into(),
                ..base.clone()
            }),
            PageStateKind::Loading
        );
        // SPA splash shell whose progress bar just disappeared before redirect
        // to the QR screen (no buttons, no headings, no fields, no items).
        assert_eq!(
            state(&PageEvidence {
                nodes: 83,
                text: "WhatsApp | Chiffré de bout en bout | Chargement".into(),
                ..base.clone()
            }),
            PageStateKind::Loading
        );
        // QR sign-in screen whose QR canvas is still loading/refreshing (`qr == 0`),
        // even when its title is a styled <div> rather than an <h1>/<h2>.
        assert_eq!(
            state(&PageEvidence {
                qr: 0,
                headings: Vec::new(),
                buttons: vec![
                    "Télécharger".into(),
                    "Se connecter avec un numéro de téléphone".into(),
                ],
                text: "Scannez pour vous connecter | Scannez le code QR avec la caméra de votre téléphone".into(),
                content_items: 3,
                ..base.clone()
            }),
            PageStateKind::SignIn
        );
        let login = PageEvidence {
            qr: 1,
            headings: vec!["Steps to log in".into()],
            text: "Steps to log in | 1 | Open WhatsApp on your phone | 2 | Tap Menu | 3 | Point your phone at this screen to scan the QR code".into(),
            content_items: 3,
            ..base.clone()
        };
        assert_eq!(state(&login), PageStateKind::SignIn);
        assert_eq!(assess(&login).state.as_str(), "sign_in");
        // Content: ready (an older script's evidence too, which says nothing
        // of its loading).
        let chats = PageEvidence {
            content_items: 20,
            text: "Alice | 12:00 | Paul | 11:58".into(),
            ..base.clone()
        };
        assert_eq!(state(&chats), PageStateKind::Ready);
        assert_eq!(
            state(&PageEvidence {
                content_items: 20,
                text: "Alice | 12:00".into(),
                ..Default::default()
            }),
            PageStateKind::Ready
        );
    }
}
