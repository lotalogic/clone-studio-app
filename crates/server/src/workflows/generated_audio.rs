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

//! `generated_audio`: the Generate tab's list on the stage ("show me the
//! generated audio", then "send the second one to Alice on WhatsApp"). In-app
//! only, a trusted host
//! scene: one compact line per audio, most recent first (voice, the first
//! words of its text, length, date), a player for the one selected, and per
//! line Listen, Send…, Export, Delete. Started in code by the phrases of
//! `generated_audio.show` or by the model. Choosing "Send…" asks who and
//! where, then hands over to `send_voice_message` with that audio (the
//! host starts it: `WorkflowHost::workflow_done`), which opens the site,
//! the discussion and asks the user's click.
//!
//! What the model gets of the list: ids, voices, lengths, dates and the
//! first words of each text (the user's own content, as `speak` texts are).

use async_trait::async_trait;
use cs_lang::{Lang, mt, tr};
use serde_json::{Map, Value, json};
use std::sync::Arc;

use super::{Ctx, Expect, Field, Input, Next, Opt, Step, Workflow, WorkflowDef, voice};
use crate::stage::protocol::Node;
use crate::studio::ApiResult;

/// The clip name prefix of a generated audio's player (`generated-<id>`).
pub const CLIP_PREFIX: &str = "generated-";
/// Lines shown (the list scrolls) and lines told to the model.
pub const SHOWN: usize = 200;
pub const TOLD: usize = 30;
/// The first words of a text: what a line shows and the model is told.
pub const FIRST_WORDS_CHARS: usize = 60;

/// One generated audio.
#[derive(Debug, Clone, PartialEq)]
pub struct GenItem {
    /// `[0-9a-z-]`, 40 at most (the app's store).
    pub id: String,
    pub voice_id: String,
    pub voice_name: String,
    pub text: String,
    pub secs: f64,
    /// Unix milliseconds.
    pub at_ms: u64,
    /// Seconds making it took; `None` for audio made before it was timed.
    pub gen_secs: Option<f64>,
}

/// What the app does for it.
#[async_trait]
pub trait GeneratedHost: Send + Sync + 'static {
    /// The list, most recent first.
    async fn list(&self) -> Vec<GenItem>;
    /// Exports it with the native save dialog (the Generate tab's Export).
    async fn export(&self, id: &str) -> ApiResult<bool>;
    async fn delete(&self, id: &str) -> ApiResult<()>;
}

/// A clip name for a generated audio (`generated-<id>`), or the id a clip
/// name names.
pub fn clip_of(id: &str) -> String {
    format!("{CLIP_PREFIX}{id}")
}

pub fn id_of_clip(clip: &str) -> Option<&str> {
    clip.strip_prefix(CLIP_PREFIX).filter(|id| {
        !id.is_empty()
            && id.len() <= 40
            && id
                .bytes()
                .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase() || b == b'-')
    })
}

/// The first words of a text, cut at a word, with an ellipsis.
pub fn first_words(text: &str) -> String {
    let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() <= FIRST_WORDS_CHARS {
        return t;
    }
    let cut: String = t.chars().take(FIRST_WORDS_CHARS).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(a, _)| a);
    format!("{cut}…")
}

/// Which line the user named: "le deuxième", "le dernier", "celui de 12
/// secondes" (a length that only one has), "celui avec la voix d'Alice" (a
/// voice only one has). Index in `items`.
pub fn pick(lang: Lang, items: &[GenItem], said: &str) -> Option<usize> {
    let n = voice::normalise(said);
    let words: Vec<&str> = n.split(' ').filter(|w| !w.is_empty()).collect();
    // A length first: "12" is a length when one audio lasts that long.
    let lex = cs_lang::lexicon(lang);
    for i in 0..words.len() {
        if let Some((secs, _)) = lex.number_at(&words, i) {
            let fit: Vec<usize> = (0..items.len())
                .filter(|&k| items[k].secs.round() as u64 == secs)
                .collect();
            if let [one] = fit.as_slice() {
                return Some(*one);
            }
        }
    }
    let voices: Vec<usize> = (0..items.len())
        .filter(|&k| {
            let v = voice::normalise(&items[k].voice_name);
            !v.is_empty() && voice::has_phrase(&n, &v)
        })
        .collect();
    let distinct: std::collections::HashSet<&str> =
        voices.iter().map(|&k| items[k].voice_id.as_str()).collect();
    if distinct.len() == 1 && !voices.is_empty() {
        // The most recent of that voice.
        return voices.first().copied();
    }
    voice::ordinal(lang, said, items.len())
}

pub struct Def {
    pub host: Arc<dyn GeneratedHost>,
}

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "generated_audio"
    }
    fn navigable(&self) -> bool {
        true
    }
    fn description(&self) -> String {
        mt!(workflows::generated_audio::DESCRIPTION)
    }
    fn intents(&self) -> &'static [super::route::Intent] {
        &[super::route::Intent::Send, super::route::Intent::Play]
    }
    fn args_help(&self) -> String {
        mt!(workflows::generated_audio::ARGS)
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        _args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let items = self.host.list().await;
        Ok(Box::new(Listing {
            host: self.host.clone(),
            lang: ctx.lang,
            items,
            selected: None,
            at: At::List,
            notice: None,
            to: None,
            site: None,
            chosen: Vec::new(),
        }))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    List,
    To,
    Delete,
}

struct Listing {
    host: Arc<dyn GeneratedHost>,
    lang: Lang,
    items: Vec<GenItem>,
    selected: Option<usize>,
    at: At,
    notice: Option<String>,
    /// Several lines checked to send together (at most
    /// [`super::voice_message::MAX_PER_CONFIRM`]).
    chosen: Vec<usize>,
    /// Said with "envoie-le à Alice par WhatsApp": prefilled.
    to: Option<String>,
    site: Option<String>,
}

/// The host of a messaging site named by its word ("WhatsApp"), or a host
/// given as such: the sites' descriptors (`messaging_sites`).
pub fn site_host(lang: Lang, said: &str) -> Option<String> {
    crate::messaging_sites::host_of(lang, said)
}

/// "Envoie-le à Alice par WhatsApp": the recipient and the site, as said.
/// A recipient's name as the pattern took it, without what follows it in
/// the request: "Alice avec la voix de Bob" is "Alice" (a stop word or a
/// voice named, an article or the note's word end it, as does a pause:
/// "Alice, dis-lui…").
fn name_only(lex: &cs_lang::Lexicon, took: &str) -> String {
    use cs_lang::lex::voice_commands::voice_message as vm;
    let toks = cs_lang::tokens(took);
    let words: Vec<&str> = toks.iter().map(|t| t.folded.as_str()).collect();
    let mut end = 0;
    while end < toks.len() {
        if end > 0
            && (lex.word(vm::STOPS, words[end])
                || lex.word(vm::ARTICLE, words[end])
                || lex.starts_at(vm::NOTE, &words, end).is_some()
                || lex.starts_at(vm::VOICE_OF, &words, end).is_some()
                || lex.starts_at(vm::THEIR_VOICE, &words, end).is_some())
        {
            break;
        }
        end += 1;
        let next = toks.get(end).map_or(took.len(), |t| t.start);
        if took[toks[end - 1].end..next]
            .chars()
            .any(|c| matches!(c, '.' | ',' | ';' | ':' | '!' | '?'))
        {
            break;
        }
    }
    match end {
        0 => String::new(),
        n => cs_lang::trim_heard(took[..toks[n - 1].end].trim()).to_string(),
    }
}

pub fn send_words(lang: Lang, said: &str) -> Option<(String, Option<String>)> {
    let lex = cs_lang::lexicon(lang);
    let c = lex.pattern(cs_lang::pat::generated_audio::SEND, said)?;
    let name = name_only(&lex, c.get("name")?);
    if name.is_empty() {
        return None;
    }
    // A service no descriptor describes stays as said: the send refuses
    // it rather than going elsewhere.
    let site = c.get("site").and_then(|s| {
        site_host(lang, s).or_else(|| crate::messaging_sites::unsupported_named(lang, s))
    });
    Some((name, site))
}

impl Listing {
    fn line(&self, i: usize, it: &GenItem) -> Value {
        let lang = self.lang;
        let secs = format!("{:.0}", it.secs);
        let mut meta = tr!(
            lang,
            generated_audio::META,
            secs = secs,
            date = super::known::when(it.at_ms, lang)
        );
        if let Some(g) = it.gen_secs {
            meta.push_str(" · ");
            meta.push_str(&tr!(
                lang,
                generated_audio::GENERATED_IN,
                secs = cs_lang::decimal(lang, g, 1)
            ));
        }
        json!({
            "id": format!("g{i}"),
            "title": format!("{} · {}", it.voice_name, first_words(&it.text)),
            "meta": meta,
            "current": self.selected == Some(i),
            "actions": [
                {"id": "listen", "label": tr!(lang, generated_audio::LISTEN), "icon": "play"},
                {"id": "send", "label": tr!(lang, generated_audio::SEND), "icon": "voice", "tone": "primary"},
                {"id": "export", "label": tr!(lang, generated_audio::EXPORT), "icon": "download"},
                {"id": "delete", "label": tr!(lang, generated_audio::DELETE), "icon": "trash"},
            ],
        })
    }

    fn index(&self, item: &str) -> Option<usize> {
        item.strip_prefix('g')
            .and_then(|n| n.parse::<usize>().ok())
            .filter(|i| *i < self.items.len())
    }

    fn list_step(&self) -> Step {
        let lang = self.lang;
        let mut s = Step::new(
            "gen-list",
            tr!(lang, generated_audio::TITLE),
            if self.items.is_empty() {
                tr!(lang, generated_audio::EMPTY)
            } else {
                tr!(lang, generated_audio::SAY)
            },
            Expect::Choice {
                options: vec![Opt::new("done", tr!(lang, generated_audio::DONE)).icon("check")],
            },
        );
        if let Some(i) = self.selected
            && let Some(it) = self.items.get(i)
        {
            s.body.push(
                Node::trusted("gen-play", "player")
                    .prop("clip", clip_of(&it.id))
                    .prop(
                        "label",
                        tr!(
                            lang,
                            generated_audio::PLAY_LABEL,
                            voice = it.voice_name,
                            secs = format!("{:.0}", it.secs)
                        ),
                    )
                    .prop("durationSecs", it.secs),
            );
        }
        let lines: Vec<Value> = self
            .items
            .iter()
            .take(SHOWN)
            .enumerate()
            .map(|(i, it)| self.line(i, it))
            .collect();
        s.body.push(
            Node::trusted("act-gen", "list")
                .prop("items", lines)
                .prop("density", "compact")
                .prop("select", "multi")
                .prop("empty", tr!(lang, generated_audio::EMPTY)),
        );
        s.can_back = false;
        s
    }

    /// What the model is told of the list (`view.listed`).
    fn told(&self) -> String {
        let lines: Vec<String> = self
            .items
            .iter()
            .take(TOLD)
            .map(|it| {
                format!(
                    "{} ({}, {:.0} s, {}: \"{}\")",
                    it.id,
                    it.voice_name,
                    it.secs,
                    it.at_ms,
                    first_words(&it.text)
                )
            })
            .collect();
        mt!(
            workflows::generated_audio::LISTED,
            count = self.items.len(),
            list = lines.join("; ")
        )
    }

    fn handover(&self, i: usize, to: &str, site: Option<&str>) -> Next {
        // The lines checked together (this one among them), else this one.
        let ids: Vec<&str> = if self.chosen.contains(&i) {
            self.chosen
                .iter()
                .take(super::voice_message::MAX_PER_CONFIRM)
                .map(|&k| self.items[k].id.as_str())
                .collect()
        } else {
            vec![self.items[i].id.as_str()]
        };
        Next::Done(json!({
            "send": {"audio": ids, "to": to, "site": site},
            "listed": self.told(),
            "next": mt!(workflows::generated_audio::HANDOVER),
        }))
    }
}

#[async_trait]
impl Workflow for Listing {
    fn step(&self) -> Step {
        let lang = self.lang;
        let mut s = match self.at {
            At::List => self.list_step(),
            At::To => {
                let mut s = Step::new(
                    "gen-to",
                    tr!(lang, generated_audio::TO_TITLE),
                    tr!(lang, generated_audio::TO_SAY),
                    Expect::Form {
                        fields: vec![
                            Field::text("to", tr!(lang, generated_audio::TO_LABEL))
                                .value(self.to.clone().unwrap_or_default()),
                            Field::select(
                                "site",
                                tr!(lang, generated_audio::SITE_LABEL),
                                crate::messaging_sites::all()
                                    .into_iter()
                                    .map(|s| Opt::new(s.host(), s.name.clone()))
                                    .collect(),
                            )
                            .value(
                                self.site
                                    .clone()
                                    .or_else(crate::messaging_sites::first_host)
                                    .unwrap_or_default(),
                            ),
                        ],
                        submit: tr!(lang, generated_audio::TO_SUBMIT),
                    },
                );
                if let Some(i) = self.selected
                    && let Some(it) = self.items.get(i)
                {
                    s.body.push(
                        Node::trusted("gen-play", "player")
                            .prop("clip", clip_of(&it.id))
                            .prop(
                                "label",
                                tr!(
                                    lang,
                                    generated_audio::PLAY_LABEL,
                                    voice = it.voice_name,
                                    secs = format!("{:.0}", it.secs)
                                ),
                            )
                            .prop("durationSecs", it.secs),
                    );
                }
                s.focus = 1;
                s
            }
            At::Delete => Step::new(
                "gen-delete",
                tr!(lang, generated_audio::DELETE_TITLE),
                tr!(lang, generated_audio::DELETE_TITLE),
                Expect::Choice {
                    options: vec![
                        Opt::new("yes", tr!(lang, generated_audio::DELETE_YES)).icon("trash"),
                        Opt::new("no", tr!(lang, generated_audio::DELETE_NO)),
                    ],
                },
            ),
        };
        s.notice = self.notice.clone();
        s
    }

    async fn answer(&mut self, ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        self.notice = None;
        match (self.at, input) {
            (At::List, Input::Choice(c)) if c == "done" => Ok(Next::Done(json!({
                "listed": self.told(),
            }))),
            (At::List, Input::Action(a)) if a.starts_with("multi-") => {
                self.chosen = a["multi-".len()..]
                    .split(',')
                    .filter_map(|x| self.index(x))
                    .take(super::voice_message::MAX_PER_CONFIRM)
                    .collect();
                if let Some(&i) = self.chosen.first() {
                    self.selected = Some(i);
                }
                Ok(Next::Show)
            }
            (At::List, Input::Action(a)) => {
                let (what, item) = a.split_once('-').ok_or("bad action")?;
                let i = self
                    .index(item)
                    .ok_or_else(|| tr!(lang, generated_audio::CHOOSE_FIRST))?;
                self.selected = Some(i);
                match what {
                    "select" => Ok(Next::Show),
                    "listen" => {
                        // The step shown again with the selected one's
                        // player, then it plays (the real playback state).
                        ctx.stage.show_host(
                            super::render(&self.step(), lang),
                            Some(self.step().title.clone()),
                        );
                        ctx.stage
                            .play_player("gen-play")
                            .await
                            .map_err(|e| e.shown(lang))?;
                        Ok(Next::Show)
                    }
                    "send" => {
                        self.at = At::To;
                        Ok(Next::Show)
                    }
                    "export" => {
                        let id = self.items[i].id.clone();
                        if self.host.export(&id).await.map_err(|e| e.shown(lang))? {
                            self.notice = Some(tr!(lang, generated_audio::EXPORTED));
                        }
                        Ok(Next::Show)
                    }
                    "delete" => {
                        self.at = At::Delete;
                        Ok(Next::Show)
                    }
                    _ => Err(tr!(lang, generated_audio::CHOOSE_FIRST)),
                }
            }
            // "Envoie le deuxième à Alice par WhatsApp", read in code.
            (At::List | At::To, Input::Form(v)) if v.contains_key("to") => {
                if let Some(i) = v
                    .get("item")
                    .and_then(Value::as_str)
                    .and_then(|x| self.index(x))
                {
                    self.selected = Some(i);
                }
                if let Some(items) = v.get("items").and_then(Value::as_str) {
                    self.chosen = items
                        .split(',')
                        .filter_map(|x| self.index(x))
                        .take(super::voice_message::MAX_PER_CONFIRM)
                        .collect();
                    if let Some(&i) = self.chosen.first() {
                        self.selected = Some(i);
                    }
                }
                let i = self
                    .selected
                    .ok_or_else(|| tr!(lang, generated_audio::CHOOSE_FIRST))?;
                let to = v
                    .get("to")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(String::from)
                    .ok_or_else(|| tr!(lang, generated_audio::TO_SAY))?;
                let site = v
                    .get("site")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .or_else(|| self.site.clone());
                Ok(self.handover(i, &to, site.as_deref()))
            }
            (At::Delete, Input::Choice(c)) => {
                if c == "yes"
                    && let Some(i) = self.selected
                {
                    let id = self.items[i].id.clone();
                    self.host.delete(&id).await.map_err(|e| e.shown(lang))?;
                    self.items = self.host.list().await;
                    self.selected = None;
                    self.notice = Some(tr!(lang, generated_audio::DELETED));
                }
                self.at = At::List;
                Ok(Next::Show)
            }
            _ => Err(tr!(lang, generated_audio::CHOOSE_FIRST)),
        }
    }

    async fn progress(&mut self, _ctx: &Ctx<'_>) -> Next {
        Next::Show
    }

    fn back(&mut self) -> bool {
        if self.at == At::List {
            return false;
        }
        self.at = At::List;
        true
    }

    async fn cleanup(&mut self, _ctx: &Ctx<'_>) {}

    /// "Le deuxième", "celui de 12 secondes", "envoie-le à Alice par
    /// WhatsApp" (the one selected, or the one named in the same words).
    fn spoken_answer(&self, step: &Step, text: &str, lang: Lang) -> Option<voice::Spoken> {
        if self.at != At::List || self.items.is_empty() {
            return voice::match_spoken(step, text, lang);
        }
        if let Some((to, site)) = send_words(lang, text) {
            let mut m = Map::new();
            m.insert("to".into(), to.into());
            if let Some(s) = site {
                m.insert("site".into(), s.into());
            }
            // "Send the second one to Alice": the one named in the same
            // words; "the first and the third": several, one click.
            let several = voice::positions_in(lang, text, self.items.len());
            if several.len() > 1 {
                m.insert(
                    "items".into(),
                    several
                        .iter()
                        .map(|i| format!("g{i}"))
                        .collect::<Vec<_>>()
                        .join(",")
                        .into(),
                );
            } else if let Some(i) = pick(lang, &self.items, text) {
                m.insert("item".into(), format!("g{i}").into());
            }
            return Some(voice::Spoken::Input(Input::Form(m)));
        }
        if let Some(s) = voice::match_spoken(step, text, lang) {
            return Some(s);
        }
        let i = pick(lang, &self.items, text)?;
        let listen = cs_lang::lexicon(lang)
            .any_word(cs_lang::lex::voice::verbs::LISTEN, &voice::normalise(text));
        Some(voice::Spoken::Input(Input::Action(format!(
            "{}-g{i}",
            if listen { "listen" } else { "select" }
        ))))
    }

    fn slots(&self) -> Value {
        json!({"count": self.items.len(), "selected": self.selected.map(|i| self.items[i].id.clone())})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<GenItem> {
        let it = |id: &str, voice: &str, secs: f64| GenItem {
            id: id.into(),
            voice_id: voice.to_lowercase(),
            voice_name: voice.into(),
            text:
                "Bonjour, je t'appelle pour te dire que tout va bien et que je rentre demain soir"
                    .into(),
            secs,
            at_ms: 1_764_000_000_000,
            gen_secs: None,
        };
        vec![
            it("a1", "Alice", 12.0),
            it("b2", "Paul", 23.4),
            it("c3", "Paul", 7.0),
        ]
    }

    #[test]
    fn a_line_is_named_by_position_length_or_voice() {
        let l = Lang::French;
        let v = items();
        assert_eq!(pick(l, &v, "le deuxième"), Some(1));
        assert_eq!(pick(l, &v, "le dernier"), Some(2));
        assert_eq!(pick(l, &v, "celui de 12 secondes"), Some(0));
        assert_eq!(pick(l, &v, "celui de vingt-trois secondes"), Some(1));
        assert_eq!(pick(l, &v, "celui avec la voix d'Alice"), Some(0));
        // Two of Paul: the most recent.
        assert_eq!(pick(l, &v, "celui de Paul"), Some(1));
        assert_eq!(pick(Lang::English, &v, "the second"), Some(1));
    }

    #[test]
    fn send_words_give_the_recipient_and_the_site() {
        let l = Lang::French;
        assert_eq!(
            send_words(l, "envoie-le à Alice par WhatsApp"),
            Some(("Alice".into(), Some("web.whatsapp.com".into())))
        );
        assert_eq!(
            send_words(l, "envoie le deuxième à Paul sur Telegram"),
            Some(("Paul".into(), Some("Telegram".into())))
        );
        assert_eq!(
            send_words(l, "envoie celui-là à Alice"),
            Some(("Alice".into(), None))
        );
        assert_eq!(
            send_words(Lang::English, "send it to Alice on WhatsApp"),
            Some(("Alice".into(), Some("web.whatsapp.com".into())))
        );
        assert_eq!(send_words(l, "affiche les audios générés"), None);
    }

    #[test]
    fn the_first_words_are_cut_at_a_word() {
        let t = first_words(&items()[0].text);
        assert!(
            t.ends_with('…') && t.chars().count() <= FIRST_WORDS_CHARS + 1,
            "{t}"
        );
        assert_eq!(first_words("Court."), "Court.");
        assert_eq!(id_of_clip(&clip_of("a1-b2")), Some("a1-b2"));
        assert_eq!(id_of_clip("generated-../x"), None);
    }
}
