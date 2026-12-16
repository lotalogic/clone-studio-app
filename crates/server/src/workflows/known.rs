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

//! A link already downloaded or processed (cs-engine `downloads`): the one
//! question the workflows ask before downloading again, its options and
//! spoken forms (matched in code), and the facts shown with it. Shared by
//! `isolate_voices`, `clone_voice` (video mode) and the page view's
//! downloads (`web_download`).

use cs_engine::downloads::VideoRecall;
use cs_lang::{Lang, tr, trn};

use super::{Opt, voice};
use crate::stage::protocol::Node;

/// "le 26/11/2026" / "on Nov 26, 2026", local time.
pub fn when(ms: u64, lang: Lang) -> String {
    use chrono::TimeZone;
    use std::fmt::Write as _;
    match chrono::Local.timestamp_millis_opt(ms as i64).single() {
        Some(d) => {
            // The format comes from a language file: a bad one is ISO.
            let mut date = String::new();
            if write!(date, "{}", d.format(&tr!(lang, known::DATE_FORMAT))).is_err() {
                date = d.format("%Y-%m-%d").to_string();
            }
            tr!(lang, known::ON_DATE, date = date)
        }
        None => tr!(lang, known::EARLIER),
    }
}

/// "1,2 Go" / "350 Mo".
pub fn size(bytes: u64, lang: Lang) -> String {
    let m = bytes as f64 / 1e6;
    if m >= 1000.0 {
        format!(
            "{} {}",
            cs_lang::decimal(lang, m / 1000.0, 1),
            tr!(lang, known::GIGABYTES)
        )
    } else {
        format!(
            "{} {}",
            cs_lang::decimal(lang, m.max(1.0), 0),
            tr!(lang, known::MEGABYTES)
        )
    }
}

fn clock(s: f64) -> String {
    let s = s.max(0.0);
    format!("{}:{:02}", (s / 60.0) as u64, (s % 60.0) as u64)
}

/// The two answers: reuse (first, the default) or download again.
pub fn options(lang: Lang) -> Vec<Opt> {
    use cs_lang::lex::known as w;
    vec![
        Opt::new("reuse", tr!(lang, known::REUSE))
            .icon("check")
            .said(lang, w::REUSE),
        Opt::new("again", tr!(lang, known::AGAIN))
            .icon("download")
            .said(lang, w::AGAIN),
    ]
}

/// The question about a video, said once: "Déjà téléchargé le 26/11/2026
/// et 3 voix isolées. Reprendre ce résultat ou télécharger de nouveau ?"
pub fn video_question(r: &VideoRecall, lang: Lang) -> String {
    let d = r.done.as_ref();
    let at = when(d.map_or(r.audio_ms.unwrap_or(0), |d| d.at_ms), lang);
    match d.and_then(|d| d.voices) {
        Some(n) => trn!(lang, known::QUESTION_VOICES, n, when = at),
        None => tr!(lang, known::QUESTION, when = at),
    }
}

/// What exists, shown (never said): the title, the range, the date, what
/// was computed and the space it takes.
pub fn video_facts(r: &VideoRecall, start: f64, end: f64, lang: Lang) -> Vec<Node> {
    let mut out = Vec::new();
    if let Some(title) = r.title.as_deref().filter(|s| !s.is_empty()) {
        out.push(
            Node::trusted("known-title", "text")
                .prop("text", title.to_string())
                .prop("clamp", 2),
        );
    }
    let mut line = format!("{} → {}", clock(start), clock(end));
    if let Some(a) = r.audio_ms {
        line.push_str(&tr!(lang, known::AUDIO_DOWNLOADED, when = when(a, lang)));
    }
    if let Some(d) = &r.done {
        let at = when(d.at_ms, lang);
        line.push_str(&match d.voices {
            Some(n) => tr!(lang, known::VOICES_ISOLATED_AT, n = n, when = at),
            None => tr!(lang, known::EXCERPT_TAKEN, when = at),
        });
    }
    if r.bytes > 0 {
        line.push_str(&format!(" · {}", size(r.bytes, lang)));
    }
    out.push(
        Node::trusted("known-facts", "text")
            .prop("text", line)
            .prop("tone", "muted")
            .prop("size", "sm"),
    );
    out
}

/// The one line said in the working step when no question was asked:
/// what was reused, or why it is downloaded again.
pub fn video_detail(r: &VideoRecall, lang: Lang, isolation: bool) -> Option<String> {
    if let Some(g) = r.gone_ms {
        return Some(tr!(lang, known::GONE, when = when(g, lang)));
    }
    if isolation && let Some(o) = r.older_ms {
        return Some(tr!(lang, known::OLDER, when = when(o, lang)));
    }
    r.audio_ms
        .map(|a| tr!(lang, known::REUSED, when = when(a, lang)))
}

/// Reads "reprends" / "retélécharge" in code (any step offering these
/// options): `Some(true)` reuse, `Some(false)` again.
pub fn spoken(text: &str, lang: Lang) -> Option<bool> {
    let step = super::Step::new(
        "known",
        "",
        "",
        super::Expect::Choice {
            options: options(lang),
        },
    );
    match voice::match_spoken(&step, text, lang)? {
        voice::Spoken::Input(super::Input::Choice(c)) => Some(c == "reuse"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_forms_are_read_in_code() {
        for s in [
            "reprends",
            "Reprends.",
            "le même",
            "utilise celui-là",
            "reprendre",
            "reuse",
            "the same one",
            "use that one",
        ] {
            assert_eq!(spoken(s, Lang::French), Some(true), "{s}");
        }
        for s in [
            "recommence",
            "retélécharge",
            "Télécharge-le de nouveau",
            "de nouveau",
            "télécharger de nouveau",
            "download again",
            "start over",
        ] {
            assert_eq!(spoken(s, Lang::French), Some(false), "{s}");
        }
        for s in [
            "bonjour",
            "pas le même",
            "je ne sais pas",
            "quelle heure est-il",
        ] {
            assert_eq!(spoken(s, Lang::French), None, "{s}");
        }
    }

    #[test]
    fn the_question_names_the_date_and_what_was_done() {
        let r = VideoRecall {
            audio_ms: Some(1_764_000_000_000),
            done: Some(cs_engine::downloads::Done {
                at_ms: 1_764_000_000_000,
                voices: Some(3),
                result_id: Some("x".into()),
            }),
            ..Default::default()
        };
        let q = video_question(&r, Lang::French);
        assert!(
            q.starts_with("Déjà téléchargé le ") && q.contains("3 voix isolées"),
            "{q}"
        );
        assert!(q.ends_with("Reprendre ce résultat ou télécharger de nouveau ?"));
        let excerpt = VideoRecall {
            done: Some(cs_engine::downloads::Done {
                at_ms: 1_764_000_000_000,
                voices: None,
                result_id: None,
            }),
            ..r.clone()
        };
        assert!(!video_question(&excerpt, Lang::French).contains("voix"));
        assert!(video_question(&r, Lang::English).contains("3 voices isolated"));
    }
}
