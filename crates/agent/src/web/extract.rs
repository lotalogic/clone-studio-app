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

//! Readable text from a fetched page: the title and the main text, without
//! scripts, styles, navigation, headers, footers, forms or embedded media,
//! cut to a budget a 16k-context local model can afford.
//!
//! HTML goes through html5ever's tokenizer (the HTML standard's, so
//! entities, comments and broken markup are read as a browser would) with
//! a sink that switches it to raw text inside `<script>`, `<style>` and the
//! like, as the tree builder would. No DOM is built: text inside `<main>`
//! or `<article>` is kept apart and preferred when there is enough of it.

use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{
    BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use std::cell::RefCell;

/// Characters of page text given to the model (about 2 000 to 2 500
/// tokens), the rest cut with a note.
pub const TEXT_BUDGET_CHARS: usize = 8_000;
/// Below this, the main/article text is not trusted to be the page's
/// content and the whole body is used.
const MAIN_MIN_CHARS: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extracted {
    pub title: String,
    pub text: String,
    /// The text was cut to the budget.
    pub truncated: bool,
    /// Characters before cutting.
    pub full_chars: usize,
}

/// Elements whose content is never page text.
const SKIPPED: &[&str] = &[
    "script", "style", "noscript", "template", "svg", "math", "nav", "header", "footer", "aside",
    "form", "button", "select", "iframe", "object", "embed", "canvas", "audio", "video", "picture",
    "map", "dialog", "menu",
];
/// Elements that end a line.
const BLOCKS: &[&str] = &[
    "p",
    "div",
    "br",
    "li",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "tr",
    "section",
    "article",
    "main",
    "blockquote",
    "pre",
    "table",
    "ul",
    "ol",
    "dl",
    "dd",
    "dt",
    "figcaption",
    "hr",
    "address",
    "details",
    "summary",
    "caption",
    "td",
    "th",
];

#[derive(Default)]
struct State {
    title: String,
    in_title: bool,
    /// Open skipped elements, innermost last.
    skip: Vec<String>,
    main_depth: usize,
    all: String,
    main: String,
}

#[derive(Default)]
struct Sink(RefCell<State>);

impl State {
    fn push(&mut self, s: &str) {
        self.all.push_str(s);
        if self.main_depth > 0 {
            self.main.push_str(s);
        }
    }

    fn tag(&mut self, t: &Tag) -> TokenSinkResult<()> {
        let name: &str = &t.name;
        match t.kind {
            TagKind::StartTag => {
                if name == "title" && self.skip.is_empty() {
                    self.in_title = !t.self_closing;
                    return TokenSinkResult::RawData(RawKind::Rcdata);
                }
                let raw = match name {
                    "script" => Some(RawKind::ScriptData),
                    "style" | "xmp" | "iframe" | "noembed" | "noframes" | "noscript" => {
                        Some(RawKind::Rawtext)
                    }
                    "textarea" => Some(RawKind::Rcdata),
                    _ => None,
                };
                if SKIPPED.contains(&name) || name == "textarea" {
                    if !t.self_closing {
                        self.skip.push(name.to_string());
                    }
                } else if self.skip.is_empty() {
                    if name == "main" || name == "article" {
                        self.main_depth += 1;
                    }
                    if BLOCKS.contains(&name) {
                        self.push("\n");
                    } else if name == "img" {
                        // An image's alt text is part of what the page says.
                        if let Some(a) = t.attrs.iter().find(|a| &*a.name.local == "alt") {
                            let alt = a.value.trim();
                            if !alt.is_empty() {
                                self.push(&format!(" {alt} "));
                            }
                        }
                    }
                }
                match raw {
                    Some(k) => TokenSinkResult::RawData(k),
                    None => TokenSinkResult::Continue,
                }
            }
            TagKind::EndTag => {
                if name == "title" {
                    self.in_title = false;
                } else if let Some(i) = self.skip.iter().rposition(|n| n == name) {
                    self.skip.truncate(i);
                } else if self.skip.is_empty() {
                    if (name == "main" || name == "article") && self.main_depth > 0 {
                        self.main_depth -= 1;
                    }
                    if BLOCKS.contains(&name) {
                        self.push("\n");
                    }
                }
                TokenSinkResult::Continue
            }
        }
    }
}

impl TokenSink for Sink {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut st = self.0.borrow_mut();
        match token {
            Token::TagToken(t) => return st.tag(&t),
            Token::CharacterTokens(s) => {
                if st.in_title {
                    st.title.push_str(&s);
                } else if st.skip.is_empty() {
                    st.push(&s);
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

/// Collapses spaces inside lines and runs of blank lines.
pub fn tidy(s: &str) -> String {
    let mut out = String::new();
    let mut blank = 0;
    for line in s.lines() {
        let l = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if l.is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        out.push_str(&l);
    }
    out
}

/// Cuts `text` to `budget` characters at a word boundary, with a note.
pub fn cut(text: &str, budget: usize) -> (String, bool) {
    let n = text.chars().count();
    if n <= budget {
        return (text.to_string(), false);
    }
    let mut out: String = text.chars().take(budget).collect();
    if let Some(i) = out.rfind(char::is_whitespace).filter(|i| *i > budget / 2) {
        out.truncate(i);
    }
    out.push_str(&format!(
        "\n[Truncated: the page has {} more characters, not shown.]",
        n - out.chars().count()
    ));
    (out, true)
}

/// Title and readable text of an HTML page.
pub fn html(source: &str, budget: usize) -> Extracted {
    let tok = Tokenizer::new(Sink::default(), TokenizerOpts::default());
    let input = BufferQueue::default();
    input.push_back(html5ever::tendril::StrTendril::from_slice(source));
    let _ = tok.feed(&input);
    tok.end();
    let st = tok.sink.0.into_inner();
    let main = tidy(&st.main);
    let body = if main.chars().count() >= MAIN_MIN_CHARS {
        main
    } else {
        tidy(&st.all)
    };
    let full_chars = body.chars().count();
    let (text, truncated) = cut(&body, budget);
    Extracted {
        title: tidy(&st.title).replace('\n', " "),
        text,
        truncated,
        full_chars,
    }
}

/// Plain text or JSON, as it is, cut to the budget.
pub fn plain(source: &str, budget: usize) -> Extracted {
    let body = tidy(source);
    let full_chars = body.chars().count();
    let (text, truncated) = cut(&body, budget);
    Extracted {
        title: String::new(),
        text,
        truncated,
        full_chars,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<!doctype html>
<html><head><title>Les marées &amp; la Lune — Exemple</title>
<style>body { color: red } .x::after { content: "STYLE" }</style>
<script>var secret = "SCRIPT"; document.write("<p>INJECTED</p>");</script>
</head><body>
<header><nav><a href="/">Accueil</a> <a href="/x">Menu</a></nav></header>
<aside>Publicité : achetez</aside>
<main>
<h1>Pourquoi les marées ?</h1>
<p>La Lune attire l'eau des océans&nbsp;: c'est la <b>marée</b>.</p>
<!-- a comment that is not text -->
<p>Il y a deux marées hautes par jour, environ toutes les 12&#160;h 25.</p>
<img src="a.png" alt="Schéma des marées">
<form><input value="FORM"><button>Envoyer</button></form>
<script type="text/plain">ALSO SCRIPT</script>
<noscript>NOSCRIPT</noscript>
</main>
<footer>© 2026 Exemple — Mentions légales</footer>
</body></html>"#;

    #[test]
    fn keeps_title_and_main_text_only() {
        let e = html(PAGE, 8000);
        assert_eq!(e.title, "Les marées & la Lune — Exemple");
        // Short main: the whole body is used, still without chrome.
        for gone in [
            "SCRIPT",
            "STYLE",
            "INJECTED",
            "Accueil",
            "Menu",
            "Publicité",
            "FORM",
            "Envoyer",
            "NOSCRIPT",
            "Mentions",
            "comment",
        ] {
            assert!(!e.text.contains(gone), "{gone} in {:?}", e.text);
        }
        assert!(e.text.contains("Pourquoi les marées ?"));
        // Entities decoded; no-break spaces become plain spaces.
        assert!(
            e.text
                .contains("La Lune attire l'eau des océans : c'est la marée.")
        );
        assert!(e.text.contains("toutes les 12 h 25."));
        assert!(e.text.contains("Schéma des marées"));
        assert!(!e.truncated);
    }

    #[test]
    fn prefers_a_long_main_and_cuts_to_the_budget() {
        let long = "mot ".repeat(400);
        let page = format!(
            "<title>T</title><body><div>Hors article</div><article><p>{long}</p></article></body>"
        );
        let e = html(&page, 8000);
        assert!(!e.text.contains("Hors article"));
        let e = html(&page, 100);
        assert!(e.truncated);
        assert!(e.text.ends_with("not shown.]"));
        assert!(e.text.chars().count() < 160);
        assert_eq!(e.full_chars, long.trim().chars().count());
    }

    #[test]
    fn broken_markup_does_not_leak_scripts() {
        let e = html("<p>a<script>evil()</p><p>b", 1000);
        assert!(!e.text.contains("evil"), "{:?}", e.text);
        let e = html(
            "<p>visible<style>x{}</style> text</p><svg><text>SVG</text></svg>",
            1000,
        );
        assert_eq!(e.text, "visible text");
        let p = plain("  {\"a\":   1}\n\n\n\nb ", 1000);
        assert_eq!(p.text, "{\"a\": 1}\n\nb");
    }
}
