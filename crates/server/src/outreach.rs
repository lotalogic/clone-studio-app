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

//! Outreach campaign core (`docs/decisions/messaging.md`, "An outreach
//! campaign from a contacts file"):
//! - CSV parsing in code (header detection across all twelve languages;
//!   `,` and `;` delimiters; empty / unreadable / oversized file refusals).
//! - Single-template drafting prompt (NO contact data ever reaches a model)
//!   and deterministic placeholder substitution in code (`{first_name}`,
//!   `{name}`, `{company}`, `{last_name}`, `{handle}`).
//! - Bounded batch mode ([`BatchGrant`], constructible ONLY from a trusted
//!   box-ticked stage [`Consent`], clamped to 1..=100 contacts, default 20,
//!   and at least 2 minutes between contacts) and [`run_batch`].
//!
//! Logs carry counts and stop reasons only — never file names, paths,
//! contact names, phone numbers, handles, or message texts.

use std::path::Path;
use std::time::Duration;

use async_trait::async_trait;
use cs_lang::{Lang, mt, tr};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::stage::Consent;
use crate::stage::protocol::Node;
use crate::studio::ApiResult;
use crate::workflows::voice_message::MAX_TEXT_CHARS;
use crate::workflows::{Expect, Step};

/// Largest contacts CSV file read (bytes).
pub const MAX_CSV_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum contacts retained from one CSV file.
pub const MAX_CSV_ROWS: usize = 5_000;

/// Batch mode contact count bounds: 20 default, 100 max.
pub const BATCH_CONTACTS_DEFAULT: u32 = 20;
pub const BATCH_CONTACTS_MIN: u32 = 1;
pub const BATCH_CONTACTS_MAX: u32 = 100;
pub const BATCH_CONTACTS_STEP: u32 = 5;

/// Batch mode pace bounds (seconds per contact): at least 2 minutes.
pub const BATCH_PACE_DEFAULT_SECS: u64 = 120;
pub const BATCH_PACE_MIN_SECS: u64 = 120;
pub const BATCH_PACE_MAX_SECS: u64 = 900;
pub const BATCH_PACE_STEP_SECS: u64 = 60;

/// How messages of an outreach campaign are sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutreachForm {
    Voice,
    Text,
}

impl OutreachForm {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Voice => "voice",
            Self::Text => "text",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "voice" | "voice_message" => Some(Self::Voice),
            "text" => Some(Self::Text),
            _ => None,
        }
    }
}

/// One contact row read in code from the user's CSV file. Never sent to a
/// model and never logged.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Contact {
    pub name: String,
    pub first_name: String,
    pub last_name: String,
    pub phone: String,
    pub handle: String,
    /// Optional messaging site host from a `site` column (canonical host).
    pub site: Option<String>,
    pub company: String,
}

impl Contact {
    /// Display label for the user on the stage (never logged or sent to a model).
    pub fn display_name(&self) -> String {
        for candidate in [&self.name, &self.first_name, &self.handle, &self.phone] {
            let t = candidate.trim();
            if !t.is_empty() {
                return t.to_string();
            }
        }
        String::new()
    }

    /// Makes the contact's names known to `names`, so that none reaches a
    /// model under its own name.
    pub fn learn_names(&self, names: &crate::pseudonyms::Pseudonyms) {
        for n in [&self.name, &self.first_name, &self.last_name] {
            names.person(n);
        }
        names.person(&self.full_name());
    }

    /// Full name for `{name}` substitution.
    pub fn full_name(&self) -> String {
        if !self.name.trim().is_empty() {
            return self.name.trim().to_string();
        }
        let parts: Vec<&str> = [self.first_name.trim(), self.last_name.trim()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        parts.join(" ")
    }

    /// First name for `{first_name}` substitution (first column, else first
    /// word of `name`).
    pub fn greeting_name(&self) -> String {
        if !self.first_name.trim().is_empty() {
            return self.first_name.trim().to_string();
        }
        self.name
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_string()
    }

    /// Ordered search queries to open this contact's discussion on the
    /// messaging site (name, phone, handle — deduplicated, non-empty).
    pub fn lookup_queries(&self) -> Vec<String> {
        let mut out = Vec::new();
        for raw in [&self.name, &self.phone, &self.handle, &self.first_name] {
            let q = raw.trim();
            if !q.is_empty() && !out.iter().any(|existing: &String| existing == q) {
                out.push(q.to_string());
            }
        }
        out
    }

    fn has_identifier(&self) -> bool {
        !self.name.trim().is_empty()
            || !self.first_name.trim().is_empty()
            || !self.phone.trim().is_empty()
            || !self.handle.trim().is_empty()
    }
}

/// Why a CSV contacts file was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsvError {
    Unreadable,
    TooLarge,
    Empty,
}

impl CsvError {
    /// One-line user-facing refusal in `lang`.
    pub fn shown(self, lang: Lang) -> String {
        match self {
            Self::Unreadable => tr!(lang, outreach::FILE_UNREADABLE),
            Self::TooLarge => tr!(lang, outreach::FILE_TOO_LARGE),
            Self::Empty => tr!(lang, outreach::FILE_EMPTY),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColKind {
    FirstName,
    LastName,
    Name,
    Phone,
    Handle,
    Site,
    Company,
}

fn norm_header(raw: &str) -> String {
    let cleaned = raw.replace(['_', '-'], " ");
    cs_lang::fold(&cleaned)
}

fn header_forms(c: cs_lang::Concept) -> Vec<String> {
    cs_lang::raw_forms_everywhere(c)
        .into_iter()
        .map(|f| norm_header(&f))
        .filter(|f| !f.is_empty())
        .collect()
}

fn classify_header(cell: &str) -> Option<ColKind> {
    use cs_lang::lex::outreach as w;
    let key = norm_header(cell);
    if key.is_empty() {
        return None;
    }
    // Check specific name parts before generic `name` so "first name" / "last name"
    // always bind to their dedicated columns.
    for (concept, kind) in [
        (w::COL_FIRST_NAME, ColKind::FirstName),
        (w::COL_LAST_NAME, ColKind::LastName),
        (w::COL_NAME, ColKind::Name),
        (w::COL_PHONE, ColKind::Phone),
        (w::COL_HANDLE, ColKind::Handle),
        (w::COL_SITE, ColKind::Site),
        (w::COL_COMPANY, ColKind::Company),
    ] {
        if header_forms(concept).iter().any(|f| f == &key) {
            return Some(kind);
        }
    }
    None
}

/// Detects whether a CSV uses `;` or `,` by counting outside double quotes on
/// the first non-empty line.
fn detect_delimiter(text: &str) -> char {
    let first = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    let mut in_quotes = false;
    let mut commas = 0usize;
    let mut semis = 0usize;
    for c in first.chars() {
        match c {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => commas += 1,
            ';' if !in_quotes => semis += 1,
            _ => {}
        }
    }
    if semis > commas { ';' } else { ',' }
}

/// Minimal RFC 4180 CSV parser supporting `,` or `;`, double-quoted fields,
/// escaped `""`, and CRLF/LF line endings.
fn parse_rows(text: &str, delim: char) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.trim().is_empty() {
            field.clear();
            in_quotes = true;
        } else if c == delim {
            row.push(field.trim().to_string());
            field.clear();
        } else if c == '\r' || c == '\n' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(field.trim().to_string());
            field.clear();
            if row.iter().any(|cell| !cell.is_empty()) {
                rows.push(std::mem::take(&mut row));
                if rows.len() > MAX_CSV_ROWS + 1 {
                    break;
                }
            } else {
                row.clear();
            }
        } else {
            field.push(c);
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field.trim().to_string());
        if row.iter().any(|cell| !cell.is_empty()) {
            rows.push(row);
        }
    }
    rows
}

fn looks_like_phone(s: &str) -> bool {
    let digits = s.chars().filter(|c| c.is_ascii_digit()).count();
    let letters = s.chars().filter(|c| c.is_alphabetic()).count();
    digits >= 6 && letters == 0
}

fn resolve_site_cell(raw: &str, lang: Lang) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    crate::messaging_sites::by_host(trimmed)
        .map(|s| s.host().to_string())
        .or_else(|| crate::messaging_sites::host_of(lang, trimmed))
        .or_else(|| crate::messaging_sites::host_of(Lang::English, trimmed))
}

/// Parses CSV text into contacts in code (never sends contact data to a model).
pub fn parse_contacts_csv(text: &str, lang: Lang) -> Result<Vec<Contact>, CsvError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.trim().is_empty() {
        return Err(CsvError::Empty);
    }
    let delim = detect_delimiter(text);
    let rows = parse_rows(text, delim);
    if rows.is_empty() {
        return Err(CsvError::Empty);
    }

    let first_row = &rows[0];
    let kinds: Vec<Option<ColKind>> = first_row.iter().map(|c| classify_header(c)).collect();
    let has_header = kinds.iter().any(Option::is_some);

    let data_rows = if has_header { &rows[1..] } else { &rows[..] };
    let mut contacts = Vec::new();
    for row in data_rows.iter().take(MAX_CSV_ROWS) {
        let mut c = Contact::default();
        if has_header {
            for (idx, kind) in kinds.iter().enumerate() {
                let Some(kind) = kind else { continue };
                let val = row.get(idx).map(|s| s.trim()).unwrap_or_default();
                if val.is_empty() {
                    continue;
                }
                match kind {
                    ColKind::FirstName if c.first_name.is_empty() => c.first_name = val.to_string(),
                    ColKind::LastName if c.last_name.is_empty() => c.last_name = val.to_string(),
                    ColKind::Name if c.name.is_empty() => c.name = val.to_string(),
                    ColKind::Phone if c.phone.is_empty() => c.phone = val.to_string(),
                    ColKind::Handle if c.handle.is_empty() => c.handle = val.to_string(),
                    ColKind::Site if c.site.is_none() => c.site = resolve_site_cell(val, lang),
                    ColKind::Company if c.company.is_empty() => c.company = val.to_string(),
                    _ => {}
                }
            }
        } else {
            // Headerless fallback: column 0 = name/phone, column 1 = phone/handle, column 2 = site.
            if let Some(col0) = row.first().map(|s| s.trim()).filter(|s| !s.is_empty()) {
                if looks_like_phone(col0) {
                    c.phone = col0.to_string();
                } else {
                    c.name = col0.to_string();
                }
            }
            if let Some(col1) = row.get(1).map(|s| s.trim()).filter(|s| !s.is_empty()) {
                if looks_like_phone(col1) {
                    c.phone = col1.to_string();
                } else {
                    c.handle = col1.to_string();
                }
            }
            if let Some(col2) = row.get(2).map(|s| s.trim()).filter(|s| !s.is_empty()) {
                c.site = resolve_site_cell(col2, lang);
            }
        }

        // Reconcile name / first_name / last_name (e.g. French `Prénom;Nom`
        // where `Nom` is the family name next to `Prénom`, or a single `Name`
        // column "Alice Taylor").
        if !c.first_name.is_empty() && !c.name.is_empty() && c.last_name.is_empty() {
            let fn_folded = cs_lang::fold(&c.first_name);
            let n_folded = cs_lang::fold(&c.name);
            if n_folded != fn_folded && !n_folded.starts_with(&format!("{fn_folded} ")) {
                c.last_name = c.name.clone();
                c.name = format!("{} {}", c.first_name, c.last_name);
            }
        }
        if c.name.is_empty() && (!c.first_name.is_empty() || !c.last_name.is_empty()) {
            c.name = [c.first_name.as_str(), c.last_name.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
        }
        if c.first_name.is_empty() && !c.name.is_empty() {
            let mut parts = c.name.split_whitespace();
            if let Some(first) = parts.next() {
                c.first_name = first.to_string();
                let rest: Vec<&str> = parts.collect();
                if c.last_name.is_empty() && !rest.is_empty() {
                    c.last_name = rest.join(" ");
                }
            }
        }

        if c.has_identifier() {
            contacts.push(c);
        }
    }

    if contacts.is_empty() {
        return Err(CsvError::Empty);
    }
    log::info!("outreach: parsed {} contacts from CSV", contacts.len());
    Ok(contacts)
}

/// The longest one contact's send may take (synthesis and page steps).
pub const SEND_MAX: Duration = Duration::from_secs(180);

/// [`read_contacts_csv`] off the async runtime's core threads.
pub async fn read_contacts_csv_async(path: &Path, lang: Lang) -> Result<Vec<Contact>, CsvError> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || read_contacts_csv(&path, lang))
        .await
        .unwrap_or(Err(CsvError::Unreadable))
}

/// Reads a contacts CSV file from disk in code. Refuses unreadable, oversized,
/// or empty files; never logs the file path or contact contents.
pub fn read_contacts_csv(path: &Path, lang: Lang) -> Result<Vec<Contact>, CsvError> {
    let meta = std::fs::metadata(path).map_err(|_| CsvError::Unreadable)?;
    if !meta.is_file() {
        return Err(CsvError::Unreadable);
    }
    if meta.len() > MAX_CSV_BYTES {
        return Err(CsvError::TooLarge);
    }
    let bytes = std::fs::read(path).map_err(|_| CsvError::Unreadable)?;
    let text = String::from_utf8(bytes).map_err(|_| CsvError::Unreadable)?;
    parse_contacts_csv(&text, lang)
}

/// Input to the tool-less template drafter. Holds NO contact data, NO file
/// names, and NO paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateRequest {
    pub lang: Lang,
    pub goal: String,
    pub form: OutreachForm,
    pub has_company: bool,
}

/// Builds `(system_prompt, user_prompt)` for drafting ONE outreach message
/// template from the user's goal with NO tools and NO contact data.
pub fn build_template_prompt(req: &TemplateRequest) -> (String, String) {
    let system = mt!(outreach::SYSTEM);
    let form = match req.form {
        OutreachForm::Voice => mt!(outreach::FORM_VOICE),
        OutreachForm::Text => mt!(outreach::FORM_TEXT),
    };
    let placeholders = if req.has_company {
        mt!(outreach::PLACEHOLDERS_COMPANY)
    } else {
        mt!(outreach::PLACEHOLDERS_BASIC)
    };
    let goal: String = req.goal.trim().chars().take(600).collect();
    let user = mt!(
        outreach::USER_PROMPT,
        goal = goal,
        form = form,
        placeholders = placeholders
    );
    (system, user)
}

/// Cleans a drafted template (strips wrapping quotes, normalises whitespace,
/// caps at `MAX_TEXT_CHARS`).
pub fn clean_template(raw: &str) -> String {
    crate::discussion_watch::clean_draft(raw)
}

/// Replaces placeholders (`{first_name}`, `{last_name}`, `{name}`, `{full_name}`,
/// `{company}`, `{handle}`) in `template` using `contact`, entirely in code.
pub fn fill_template(template: &str, contact: &Contact) -> String {
    let first = contact.greeting_name();
    let full = contact.full_name();
    let last = contact.last_name.trim();
    let company = contact.company.trim();
    let handle = contact.handle.trim();

    // One pass over the template: a contact's value is copied, never read
    // again as a placeholder (a name holding "{company}" stays as written).
    let fills: [(&[&str], &str); 5] = [
        (&["{{first_name}}", "{first_name}"], first.as_str()),
        (&["{{last_name}}", "{last_name}"], last),
        (
            &["{{full_name}}", "{full_name}", "{{name}}", "{name}"],
            full.as_str(),
        ),
        (&["{{company}}", "{company}"], company),
        (&["{{handle}}", "{handle}"], handle),
    ];
    let mut out = String::with_capacity(template.len() + 64);
    let mut rest = template;
    'scan: while let Some(pos) = rest.find('{') {
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];
        for (keys, val) in &fills {
            if let Some(key) = keys.iter().find(|k| rest.starts_with(**k)) {
                out.push_str(val);
                rest = &rest[key.len()..];
                continue 'scan;
            }
        }
        out.push('{');
        rest = &rest[1..];
    }
    out.push_str(rest);

    // Collapse double spaces and remove stray space before punctuation left
    // behind when a placeholder expanded to empty (e.g. "Hello ,").
    let collapsed: String = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut tidied = String::with_capacity(collapsed.len());
    let chars: Vec<char> = collapsed.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == ' '
            && chars
                .get(i + 1)
                .is_some_and(|next| matches!(next, ',' | '.' | '!' | '?' | ';' | ':'))
        {
            continue;
        }
        tidied.push(c);
    }
    tidied.trim().chars().take(MAX_TEXT_CHARS).collect()
}

/// Clamps batch contact count to `1..=100`.
pub fn clamp_batch_contacts(max: u32) -> u32 {
    max.clamp(BATCH_CONTACTS_MIN, BATCH_CONTACTS_MAX)
}

/// Clamps batch pace to `120..=900` seconds (at least 2 minutes per contact).
pub fn clamp_batch_pace_secs(secs: u64) -> u64 {
    secs.clamp(BATCH_PACE_MIN_SECS, BATCH_PACE_MAX_SECS)
}

/// Steps batch max contacts on the confirm screen.
pub fn step_batch_contacts(current: u32, delta: i32) -> u32 {
    (current as i32 + delta).clamp(BATCH_CONTACTS_MIN as i32, BATCH_CONTACTS_MAX as i32) as u32
}

/// Steps batch pace (seconds) on the confirm screen.
pub fn step_batch_pace_secs(current: u64, delta_secs: i64) -> u64 {
    (current as i64 + delta_secs).clamp(BATCH_PACE_MIN_SECS as i64, BATCH_PACE_MAX_SECS as i64)
        as u64
}

/// Applies one bound-adjustment button press (`max-less`, `max-more`,
/// `pace-less`, `pace-more`) on the trusted batch confirm step.
pub fn apply_batch_bound_action(action: &str, max_contacts: &mut u32, pace_secs: &mut u64) -> bool {
    match action {
        "max-less" => {
            *max_contacts = step_batch_contacts(*max_contacts, -(BATCH_CONTACTS_STEP as i32));
            true
        }
        "max-more" => {
            *max_contacts = step_batch_contacts(*max_contacts, BATCH_CONTACTS_STEP as i32);
            true
        }
        "pace-less" => {
            *pace_secs = step_batch_pace_secs(*pace_secs, -(BATCH_PACE_STEP_SECS as i64));
            true
        }
        "pace-more" => {
            *pace_secs = step_batch_pace_secs(*pace_secs, BATCH_PACE_STEP_SECS as i64);
            true
        }
        _ => false,
    }
}

/// Builds the trusted `Expect::Confirm` step (`outreach-batch-confirm`) that
/// states the file's contact count, template, form, max contacts, and pace,
/// with editable stepper controls.
#[allow(clippy::too_many_arguments)]
pub fn batch_confirm_step(
    lang: Lang,
    contact_count: usize,
    template: &str,
    form: OutreachForm,
    voice_name: Option<&str>,
    site: &str,
    max_contacts: u32,
    pace_secs: u64,
    notice: Option<String>,
) -> Step {
    let site_label = if site.is_empty() {
        String::new()
    } else {
        crate::messaging_sites::label(site)
    };
    let tpl_short: String = template.chars().take(400).collect();
    let pace_mins = pace_secs / 60;

    let mut s = Step::new(
        "outreach-batch-confirm",
        tr!(lang, outreach::batch::CONFIRM_TITLE),
        tr!(lang, outreach::batch::CONFIRM_SAY),
        Expect::Confirm {
            title: tr!(lang, outreach::batch::CONFIRM_TITLE),
            check: tr!(lang, outreach::batch::CONFIRM_CHECK),
            confirm: tr!(lang, outreach::batch::CONFIRM_START),
            cancel: tr!(lang, voice::CANCEL),
            decline: true,
            alt: None,
        },
    );
    s.can_back = false;
    s.notice = notice;

    let form_line = match form {
        OutreachForm::Voice => tr!(
            lang,
            outreach::batch::FACT_FORM_VOICE,
            voice = voice_name.unwrap_or_default(),
            site = site_label
        ),
        OutreachForm::Text => tr!(lang, outreach::batch::FACT_FORM_TEXT, site = site_label),
    };

    let facts = Node::trusted("batch-facts", "card")
        .prop(
            "title",
            tr!(lang, outreach::batch::FACT_CONTACTS, count = contact_count),
        )
        .child(Node::trusted("batch-fact-form", "text").prop("text", form_line))
        .child(Node::trusted("batch-fact-template", "text").prop(
            "text",
            tr!(lang, outreach::batch::FACT_TEMPLATE, template = tpl_short),
        ))
        .child(
            Node::trusted("batch-fact-limits", "text")
                .prop(
                    "text",
                    tr!(
                        lang,
                        outreach::batch::FACT_LIMITS,
                        max = max_contacts,
                        mins = pace_mins
                    ),
                )
                .prop("tone", "muted")
                .prop("size", "sm"),
        );
    s.body.push(facts);

    let max_row = Node::trusted("batch-max-row", "stack")
        .prop("direction", "row")
        .prop("gap", "sm")
        .child(
            Node::trusted("act-max-less", "button")
                .prop("label", tr!(lang, outreach::batch::CONTACTS_LESS))
                .prop("tone", "secondary")
                .prop("disabled", max_contacts <= BATCH_CONTACTS_MIN),
        )
        .child(Node::trusted("batch-max-val", "text").prop(
            "text",
            tr!(lang, outreach::batch::CONTACTS_LABEL, max = max_contacts),
        ))
        .child(
            Node::trusted("act-max-more", "button")
                .prop("label", tr!(lang, outreach::batch::CONTACTS_MORE))
                .prop("tone", "secondary")
                .prop("disabled", max_contacts >= BATCH_CONTACTS_MAX),
        );
    let pace_row = Node::trusted("batch-pace-row", "stack")
        .prop("direction", "row")
        .prop("gap", "sm")
        .child(
            Node::trusted("act-pace-less", "button")
                .prop("label", tr!(lang, outreach::batch::PACE_LESS))
                .prop("tone", "secondary")
                .prop("disabled", pace_secs <= BATCH_PACE_MIN_SECS),
        )
        .child(Node::trusted("batch-pace-val", "text").prop(
            "text",
            tr!(lang, outreach::batch::PACE_LABEL, mins = pace_mins),
        ))
        .child(
            Node::trusted("act-pace-more", "button")
                .prop("label", tr!(lang, outreach::batch::PACE_MORE))
                .prop("tone", "secondary")
                .prop("disabled", pace_secs >= BATCH_PACE_MAX_SECS),
        );
    s.body.push(max_row);
    s.body.push(pace_row);
    s
}

/// Bounded permission to send outreach messages in batch mode.
///
/// Constructible **only** from a [`Consent`] produced by a trusted stage
/// confirm click with its box ticked. Non-cloneable: covers one batch run.
#[derive(Debug)]
pub struct BatchGrant {
    consent: Consent,
    max_contacts: u32,
    pace_secs: u64,
}

impl BatchGrant {
    /// Creates a bounded batch grant from a trusted confirm [`Consent`],
    /// clamping max contacts to `1..=100` and pace to at least `120` seconds.
    pub fn from_consent(consent: Consent, max_contacts: u32, pace_secs: u64) -> Self {
        Self {
            consent,
            max_contacts: clamp_batch_contacts(max_contacts),
            pace_secs: clamp_batch_pace_secs(pace_secs),
        }
    }

    pub fn max_contacts(&self) -> u32 {
        self.max_contacts
    }

    pub fn pace_secs(&self) -> u64 {
        self.pace_secs
    }

    pub fn pace(&self) -> Duration {
        Duration::from_secs(self.pace_secs)
    }

    pub fn consent(&self) -> &Consent {
        &self.consent
    }
}

/// Specification for a batch outreach campaign (held in memory only, never
/// persisted as a resume point).
#[derive(Debug, Clone)]
pub struct BatchSpec {
    pub site: String,
    pub contacts: Vec<Contact>,
    pub template: String,
    pub form: OutreachForm,
    pub voice_id: Option<String>,
    pub voice_name: Option<String>,
    pub lang: Lang,
}

/// Live batch progress reported to the stage `work` strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchProgress {
    pub done: u32,
    pub sent: u32,
    pub failed: u32,
    pub limit: u32,
    pub site: String,
}

/// Why a batch outreach run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchStopReason {
    Completed,
    LimitReached,
    UserStopped,
    PageUnavailable,
}

/// Summary of a completed or stopped batch run (counts only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchOutcome {
    pub sent: u32,
    pub failed: u32,
    pub reason: BatchStopReason,
}

/// Failure when sending to one contact during a batch run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchSendError {
    /// This single contact could not be opened or sent to; continue with the rest.
    ContactFailed(String),
    /// The messaging page closed or is no longer available; stop the whole batch.
    PageUnavailable,
}

/// Sends one contact's outreach message during batch mode.
#[async_trait]
pub trait BatchSender: Send + Sync {
    async fn send_contact(
        &self,
        spec: &BatchSpec,
        contact: &Contact,
        filled_message: &str,
        consent: &Consent,
        stop: &CancellationToken,
    ) -> Result<(), BatchSendError>;
}

/// Receives batch lifecycle updates (stage `work` strip with Stop button).
#[async_trait]
pub trait BatchSink: Send + Sync {
    async fn on_progress(&self, spec: &BatchSpec, progress: &BatchProgress);
    async fn on_stopped(&self, spec: &BatchSpec, outcome: &BatchOutcome);
}

/// Host capabilities required by the `outreach` workflow.
#[async_trait]
pub trait OutreachHost: Send + Sync {
    /// Drafts ONE message template from the goal with NO tools and NO contact data.
    async fn draft_template(
        &self,
        req: &TemplateRequest,
        stop: &CancellationToken,
    ) -> Result<String, String>;

    /// Sends ONE text message into the open discussion on `site` after a
    /// trusted box-ticked confirm click ([`Consent`]).
    async fn send_text(
        &self,
        site: &str,
        discussion: &str,
        text: &str,
        consent: &Consent,
        stop: &CancellationToken,
    ) -> Result<(), String>;

    /// Starts bounded batch mode in the background; requires a trusted
    /// [`BatchGrant`].
    async fn start_batch(&self, spec: BatchSpec, grant: BatchGrant) -> ApiResult<()>;

    /// Stops any running batch campaign.
    async fn stop_batch(&self);

    /// Whether a batch campaign is currently running.
    async fn is_batch_running(&self) -> bool;
}

/// Runs a bounded batch outreach campaign until every contact up to
/// `grant.max_contacts()` has been processed, `stop` is cancelled, or the
/// messaging page becomes unavailable. Enforces `grant.pace()` (>= 2 min)
/// between consecutive contacts.
pub async fn run_batch(
    spec: BatchSpec,
    grant: BatchGrant,
    sender: &dyn BatchSender,
    sink: &dyn BatchSink,
    stop: CancellationToken,
) -> BatchOutcome {
    let limit = (spec.contacts.len() as u32).min(grant.max_contacts());
    let pace = grant.pace();
    let mut sent: u32 = 0;
    let mut failed: u32 = 0;
    let mut last_attempt: Option<Instant> = None;

    sink.on_progress(
        &spec,
        &BatchProgress {
            done: 0,
            sent: 0,
            failed: 0,
            limit,
            site: spec.site.clone(),
        },
    )
    .await;

    for (idx, contact) in spec.contacts.iter().enumerate() {
        if (idx as u32) >= grant.max_contacts() {
            let outcome = BatchOutcome {
                sent,
                failed,
                reason: BatchStopReason::LimitReached,
            };
            log::info!(
                "outreach batch: limit reached (sent={sent}, failed={failed}, limit={limit})"
            );
            sink.on_stopped(&spec, &outcome).await;
            return outcome;
        }
        if stop.is_cancelled() {
            let outcome = BatchOutcome {
                sent,
                failed,
                reason: BatchStopReason::UserStopped,
            };
            log::info!("outreach batch: stopped by user (sent={sent}, failed={failed})");
            sink.on_stopped(&spec, &outcome).await;
            return outcome;
        }
        if let Some(prev) = last_attempt {
            let elapsed = prev.elapsed();
            if elapsed < pace {
                tokio::select! {
                    biased;
                    _ = stop.cancelled() => {
                        let outcome = BatchOutcome {
                            sent,
                            failed,
                            reason: BatchStopReason::UserStopped,
                        };
                        log::info!("outreach batch: stopped during pace wait (sent={sent}, failed={failed})");
                        sink.on_stopped(&spec, &outcome).await;
                        return outcome;
                    }
                    _ = tokio::time::sleep(pace - elapsed) => {}
                }
            }
        }
        if stop.is_cancelled() {
            let outcome = BatchOutcome {
                sent,
                failed,
                reason: BatchStopReason::UserStopped,
            };
            sink.on_stopped(&spec, &outcome).await;
            return outcome;
        }

        let filled = fill_template(&spec.template, contact);
        if filled.trim().is_empty() {
            failed += 1;
        } else {
            // A send that never ends (a stuck page) ends the batch as an
            // unavailable page rather than holding it until a stop.
            let result = tokio::time::timeout(
                SEND_MAX,
                sender.send_contact(&spec, contact, &filled, grant.consent(), &stop),
            )
            .await
            .unwrap_or(Err(BatchSendError::PageUnavailable));
            // The pace is the gap between two sends, measured from the end
            // of this one: a long send does not shorten it.
            last_attempt = Some(Instant::now());
            match result {
                Ok(()) => sent += 1,
                Err(BatchSendError::ContactFailed(_)) => {
                    log::info!("outreach batch: contact skipped after send failure");
                    failed += 1;
                }
                Err(BatchSendError::PageUnavailable) => {
                    let outcome = BatchOutcome {
                        sent,
                        failed,
                        reason: BatchStopReason::PageUnavailable,
                    };
                    log::info!(
                        "outreach batch: stopped, page unavailable (sent={sent}, failed={failed})"
                    );
                    sink.on_stopped(&spec, &outcome).await;
                    return outcome;
                }
            }
        }

        sink.on_progress(
            &spec,
            &BatchProgress {
                done: sent + failed,
                sent,
                failed,
                limit,
                site: spec.site.clone(),
            },
        )
        .await;
    }

    let reason = if spec.contacts.len() as u32 > grant.max_contacts() {
        BatchStopReason::LimitReached
    } else {
        BatchStopReason::Completed
    };
    let outcome = BatchOutcome {
        sent,
        failed,
        reason,
    };
    log::info!("outreach batch: ended ({reason:?}, sent={sent}, failed={failed}, limit={limit})");
    sink.on_stopped(&spec, &outcome).await;
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_comma_and_semicolon_csv_with_headers() {
        let csv_en = "First Name,Last Name,Phone,Site,Company\n\
                      Alice,Taylor,+33 6 00 00 00 01,WhatsApp,Acme\n\
                      Bob,Miller,+33 6 00 00 00 02,whatsapp,BetaCorp\n";
        let rows = parse_contacts_csv(csv_en, Lang::English).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].first_name, "Alice");
        assert_eq!(rows[0].last_name, "Taylor");
        assert_eq!(rows[0].name, "Alice Taylor");
        assert_eq!(rows[0].phone, "+33 6 00 00 00 01");
        assert_eq!(rows[0].site.as_deref(), Some("web.whatsapp.com"));
        assert_eq!(rows[0].company, "Acme");

        let csv_fr = "\u{feff}Prénom;Nom;Téléphone;Handle\r\n\
                      Alice;Taylor;+33 6 00 00 00 01;@alice\r\n\
                      Bob;;+33 6 00 00 00 02;@bob\r\n";
        let rows_fr = parse_contacts_csv(csv_fr, Lang::French).unwrap();
        assert_eq!(rows_fr.len(), 2);
        assert_eq!(rows_fr[0].first_name, "Alice");
        assert_eq!(rows_fr[0].last_name, "Taylor");
        assert_eq!(rows_fr[0].name, "Alice Taylor");
        assert_eq!(rows_fr[0].handle, "@alice");
        assert_eq!(rows_fr[1].first_name, "Bob");
        assert_eq!(rows_fr[1].name, "Bob");
    }

    #[test]
    fn refuses_empty_and_unreadable_csv() {
        assert_eq!(parse_contacts_csv("", Lang::English), Err(CsvError::Empty));
        assert_eq!(
            parse_contacts_csv("name,phone\n  ,  \n", Lang::English),
            Err(CsvError::Empty)
        );
        assert_eq!(
            read_contacts_csv(
                Path::new("/nonexistent/contacts_missing.csv"),
                Lang::English
            ),
            Err(CsvError::Unreadable)
        );
    }

    #[test]
    fn a_contacts_value_is_never_read_as_a_placeholder() {
        let bob = Contact {
            name: "Bob {company}".into(),
            first_name: "Bob {company}".into(),
            last_name: String::new(),
            phone: String::new(),
            handle: String::new(),
            site: None,
            company: "Acme".into(),
        };
        assert_eq!(
            fill_template("Hi {first_name} from {{company}} {x}", &bob),
            "Hi Bob {company} from Acme {x}"
        );
    }

    #[test]
    fn fills_placeholders_in_code_and_tidies_empty_slots() {
        let alice = Contact {
            name: "Alice Taylor".into(),
            first_name: "Alice".into(),
            last_name: "Taylor".into(),
            phone: "+33 6 00 00 00 01".into(),
            handle: "@alice".into(),
            site: Some("web.whatsapp.com".into()),
            company: "Acme".into(),
        };
        let msg = fill_template(
            "Hello {first_name}, I am calling about {company} for {name}!",
            &alice,
        );
        assert_eq!(
            msg,
            "Hello Alice, I am calling about Acme for Alice Taylor!"
        );

        let phone_only = Contact {
            phone: "+33 6 00 00 00 02".into(),
            ..Default::default()
        };
        let msg2 = fill_template("Hello {first_name}, are you available?", &phone_only);
        assert_eq!(msg2, "Hello, are you available?");
    }

    #[test]
    fn batch_bounds_are_clamped() {
        assert_eq!(clamp_batch_contacts(0), BATCH_CONTACTS_MIN);
        assert_eq!(clamp_batch_contacts(500), BATCH_CONTACTS_MAX);
        assert_eq!(clamp_batch_pace_secs(10), BATCH_PACE_MIN_SECS);
        assert_eq!(clamp_batch_pace_secs(120), 120);
        assert_eq!(clamp_batch_pace_secs(3600), BATCH_PACE_MAX_SECS);
    }
}
