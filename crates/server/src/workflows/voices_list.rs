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

//! `voices_list`: the user's available voices on the stage, grouped by name
//! (one section per name with one sub-section per model), with a button to
//! switch to grouping by model (one section per model, voices sorted
//! alphanumerically underneath).

use async_trait::async_trait;
use cs_lang::lex::voices_list as w;
use cs_lang::{Lang, mt, tr};
use serde_json::{Map, Value, json};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::Arc;

use super::{Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef, voice};
use crate::stage::protocol::Node;

/// Maximum sections shown (keeps well below `stage::scene::MAX_NODES`).
const MAX_SECTIONS: usize = 80;
/// Maximum rows inside one section.
const MAX_ROWS_PER_SECTION: usize = 100;

/// One available voice, as this workflow displays it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceRow {
    pub id: String,
    pub name: String,
    pub language: String,
    pub model_id: String,
    pub model_name: String,
    pub is_assistant: bool,
    pub is_active: bool,
    pub installed: bool,
}

/// What the app provides to `voices_list`.
#[async_trait]
pub trait VoicesListHost: Send + Sync + 'static {
    async fn voices(&self) -> Vec<VoiceRow>;
}

/// How the list groups the voices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupBy {
    /// One section per voice name, with one sub-section per model.
    Name,
    /// One section per model, with voices sorted alphanumerically underneath.
    Model,
}

impl GroupBy {
    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "name" => Some(Self::Name),
            "model" => Some(Self::Model),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Model => "model",
        }
    }
}

/// Natural alphanumeric comparator: folds case and accents, and compares
/// embedded runs of ASCII digits numerically (`"Voix 2"` < `"Voix 10"`).
pub fn alnum_cmp(a: &str, b: &str) -> Ordering {
    let fa = cs_engine::voices::voice_name_key(a);
    let fb = cs_engine::voices::voice_name_key(b);
    let ord = natural_cmp(&fa, &fb);
    if ord != Ordering::Equal {
        return ord;
    }
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    loop {
        match (ai.peek(), bi.peek()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&ac), Some(&bc)) if ac.is_ascii_digit() && bc.is_ascii_digit() => {
                let mut an = String::new();
                while let Some(&c) = ai.peek() {
                    if c.is_ascii_digit() {
                        an.push(c);
                        ai.next();
                    } else {
                        break;
                    }
                }
                let mut bn = String::new();
                while let Some(&c) = bi.peek() {
                    if c.is_ascii_digit() {
                        bn.push(c);
                        bi.next();
                    } else {
                        break;
                    }
                }
                let as_trim = an.trim_start_matches('0');
                let bs_trim = bn.trim_start_matches('0');
                let ord = as_trim
                    .len()
                    .cmp(&bs_trim.len())
                    .then_with(|| as_trim.cmp(bs_trim))
                    .then_with(|| an.len().cmp(&bn.len()));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(_), Some(_)) => {
                let ac = ai.next().unwrap();
                let bc = bi.next().unwrap();
                let ord = ac.cmp(&bc);
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

/// Groups voices by name (case/accent-insensitive key), sections sorted
/// alphanumerically by name, sub-sections sorted alphanumerically by model.
pub fn grouped_by_name(voices: &[VoiceRow]) -> Vec<(String, Vec<&VoiceRow>)> {
    let mut map: BTreeMap<String, (String, Vec<&VoiceRow>)> = BTreeMap::new();
    for v in voices {
        let key = cs_engine::voices::voice_name_key(&v.name);
        map.entry(key)
            .and_modify(|(_, list)| list.push(v))
            .or_insert_with(|| (v.name.clone(), vec![v]));
    }
    let mut groups: Vec<(String, Vec<&VoiceRow>)> = map.into_values().collect();
    groups.sort_by(|a, b| alnum_cmp(&a.0, &b.0));
    for (_, list) in &mut groups {
        list.sort_by(|a, b| {
            alnum_cmp(&a.model_name, &b.model_name).then_with(|| alnum_cmp(&a.id, &b.id))
        });
    }
    groups
}

/// Groups voices by model, sections sorted alphanumerically by model name,
/// voices inside each model section sorted alphanumerically by voice name.
pub fn grouped_by_model(voices: &[VoiceRow]) -> Vec<(String, Vec<&VoiceRow>)> {
    let mut map: BTreeMap<String, (String, Vec<&VoiceRow>)> = BTreeMap::new();
    for v in voices {
        map.entry(v.model_id.clone())
            .and_modify(|(_, list)| list.push(v))
            .or_insert_with(|| (v.model_name.clone(), vec![v]));
    }
    let mut groups: Vec<(String, Vec<&VoiceRow>)> = map.into_values().collect();
    groups.sort_by(|a, b| alnum_cmp(&a.0, &b.0));
    for (_, list) in &mut groups {
        list.sort_by(|a, b| alnum_cmp(&a.name, &b.name).then_with(|| alnum_cmp(&a.id, &b.id)));
    }
    groups
}

pub struct Def {
    pub host: Arc<dyn VoicesListHost>,
}

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "voices_list"
    }
    fn description(&self) -> String {
        mt!(workflows::voices_list::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::voices_list::ARGS)
    }
    fn params(&self) -> &'static [super::params::Param] {
        use super::params::{Param, Ty};
        const P: &[Param] =
            &[Param::new("group_by", Ty::Choice, "voices-list").options(&["name", "model"])];
        P
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let group_by = args
            .get("group_by")
            .and_then(Value::as_str)
            .and_then(GroupBy::parse)
            .unwrap_or(GroupBy::Name);
        let voices = self.host.voices().await;
        Ok(Box::new(VoicesList {
            host: self.host.clone(),
            lang: ctx.lang,
            voices,
            group_by,
            toggled: false,
        }))
    }
}

struct VoicesList {
    host: Arc<dyn VoicesListHost>,
    lang: Lang,
    voices: Vec<VoiceRow>,
    group_by: GroupBy,
    /// True after toggling the grouping mode: don't repeat the spoken intro.
    toggled: bool,
}

impl VoicesList {
    fn meta(&self, v: &VoiceRow) -> String {
        let lang = self.lang;
        let mut parts = Vec::new();
        if let Some(name) = super::language_name(lang, &v.language) {
            parts.push(name);
        } else if !v.language.is_empty() {
            parts.push(v.language.clone());
        }
        if !v.installed {
            parts.push(tr!(lang, voices_list::NOT_INSTALLED));
        }
        parts.join(" · ")
    }

    fn row_item(&self, title: &str, v: &VoiceRow) -> Value {
        let mut item = json!({
            "id": v.id,
            "title": title.chars().take(200).collect::<String>(),
            "meta": self.meta(v),
        });
        if v.is_assistant {
            item["current"] = json!("assistant");
        }
        if v.is_active {
            item["badge"] = json!(tr!(self.lang, voices_list::ACTIVE));
        }
        item
    }
}

#[async_trait]
impl Workflow for VoicesList {
    fn step(&self) -> Step {
        let lang = self.lang;
        let options = vec![
            Opt::new("close", tr!(lang, voices_list::CLOSE))
                .icon("close")
                .said(lang, w::CLOSE),
        ];
        let say = if self.toggled {
            String::new()
        } else {
            tr!(lang, voices_list::SAY)
        };
        let mut s = Step::new(
            "voices-list",
            tr!(lang, voices_list::TITLE),
            say,
            Expect::Choice { options },
        );
        s.can_back = false;
        if self.voices.is_empty() {
            s.body.push(
                Node::trusted("vl-empty", "text")
                    .prop("text", tr!(lang, voices_list::EMPTY))
                    .prop("tone", "muted"),
            );
            return s;
        }
        // Toggle button: switch between grouping by name and grouping by model.
        let (btn_id, btn_label, btn_icon) = match self.group_by {
            GroupBy::Name => (
                "act-group-by-model",
                tr!(lang, voices_list::GROUP_BY_MODEL),
                "model",
            ),
            GroupBy::Model => (
                "act-group-by-name",
                tr!(lang, voices_list::GROUP_BY_NAME),
                "voice",
            ),
        };
        s.body.push(
            Node::trusted(btn_id, "button")
                .prop("label", btn_label)
                .prop("tone", "secondary")
                .prop("icon", btn_icon),
        );
        match self.group_by {
            GroupBy::Name => {
                for (gi, (name, rows)) in grouped_by_name(&self.voices)
                    .into_iter()
                    .take(MAX_SECTIONS)
                    .enumerate()
                {
                    let items: Vec<Value> = rows
                        .into_iter()
                        .take(MAX_ROWS_PER_SECTION)
                        .map(|v| self.row_item(&v.model_name, v))
                        .collect();
                    let list = Node::trusted(format!("vl-name-list-{gi}"), "list")
                        .prop("items", items)
                        .prop("density", "compact");
                    let card = Node::trusted(format!("vl-name-{gi}"), "card")
                        .prop("title", name.chars().take(120).collect::<String>())
                        .child(list);
                    s.body.push(card);
                }
            }
            GroupBy::Model => {
                for (mi, (model, rows)) in grouped_by_model(&self.voices)
                    .into_iter()
                    .take(MAX_SECTIONS)
                    .enumerate()
                {
                    let items: Vec<Value> = rows
                        .into_iter()
                        .take(MAX_ROWS_PER_SECTION)
                        .map(|v| self.row_item(&v.name, v))
                        .collect();
                    let list = Node::trusted(format!("vl-model-list-{mi}"), "list")
                        .prop("items", items)
                        .prop("density", "compact");
                    let card = Node::trusted(format!("vl-model-{mi}"), "card")
                        .prop("title", model.chars().take(120).collect::<String>())
                        .child(list);
                    s.body.push(card);
                }
            }
        }
        s
    }

    async fn answer(&mut self, _ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        match input {
            Input::Choice(c) if c == "close" => Ok(Next::Done(json!({"closed": true}))),
            Input::Action(a) if a == "group-by-model" => {
                self.group_by = GroupBy::Model;
                self.toggled = true;
                self.voices = self.host.voices().await;
                Ok(Next::Show)
            }
            Input::Action(a) if a == "group-by-name" => {
                self.group_by = GroupBy::Name;
                self.toggled = true;
                self.voices = self.host.voices().await;
                Ok(Next::Show)
            }
            _ => Err(tr!(lang, voices_list::CHOOSE)),
        }
    }

    async fn progress(&mut self, _: &Ctx<'_>) -> Next {
        Next::Show
    }

    fn back(&mut self) -> bool {
        false
    }

    async fn cleanup(&mut self, _: &Ctx<'_>) {}

    fn spoken_answer(&self, step: &Step, said: &str, lang: Lang) -> Option<voice::Spoken> {
        if let Some(c) = voice::command(step, said, lang) {
            return Some(c);
        }
        let lex = cs_lang::lexicon(lang);
        let u = voice::normalise(said);
        if lex.is(w::GROUP_BY_MODEL, &u) {
            return Some(voice::Spoken::Input(Input::Action("group-by-model".into())));
        }
        if lex.is(w::GROUP_BY_NAME, &u) {
            return Some(voice::Spoken::Input(Input::Action("group-by-name".into())));
        }
        voice::match_spoken(step, said, lang)
    }

    fn slots(&self) -> Value {
        json!({
            "group_by": self.group_by.as_str(),
            "count": self.voices.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflows::fake::FakeHost;
    use crate::workflows::{Origin, Workflows};
    use std::time::Duration;

    struct FakeVoices(Vec<VoiceRow>);

    #[async_trait]
    impl VoicesListHost for FakeVoices {
        async fn voices(&self) -> Vec<VoiceRow> {
            self.0.clone()
        }
    }

    fn row(id: &str, name: &str, model_id: &str, model_name: &str) -> VoiceRow {
        VoiceRow {
            id: id.into(),
            name: name.into(),
            language: "fr".into(),
            model_id: model_id.into(),
            model_name: model_name.into(),
            is_assistant: false,
            is_active: false,
            installed: true,
        }
    }

    #[test]
    fn alphanumeric_sort_handles_case_accents_and_numbers() {
        let mut names = vec!["Voix 10", "voix 2", "Élodie", "alice", "Bob", "Voix 1"];
        names.sort_by(|a, b| alnum_cmp(a, b));
        assert_eq!(
            names,
            vec!["alice", "Bob", "Élodie", "Voix 1", "voix 2", "Voix 10"]
        );
    }

    #[test]
    fn groups_by_name_then_model_and_by_model_then_alphanumeric_voices() {
        let voices = vec![
            row("1", "John", "zonos3-mini", "ZONOS3-Mini"),
            row("2", "Alice", "omnivoice", "OmniVoice"),
            row("3", "John", "omnivoice", "OmniVoice"),
            row("4", "Voix 10", "zonos3-mini", "ZONOS3-Mini"),
            row("5", "Voix 2", "zonos3-mini", "ZONOS3-Mini"),
        ];

        let by_name = grouped_by_name(&voices);
        let name_titles: Vec<&str> = by_name.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(name_titles, vec!["Alice", "John", "Voix 2", "Voix 10"]);
        let john_models: Vec<&str> = by_name[1].1.iter().map(|v| v.model_name.as_str()).collect();
        assert_eq!(john_models, vec!["OmniVoice", "ZONOS3-Mini"]);

        let by_model = grouped_by_model(&voices);
        let model_titles: Vec<&str> = by_model.iter().map(|(m, _)| m.as_str()).collect();
        assert_eq!(model_titles, vec!["OmniVoice", "ZONOS3-Mini"]);
        let omni_names: Vec<&str> = by_model[0].1.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(omni_names, vec!["Alice", "John"]);
        let zonos_names: Vec<&str> = by_model[1].1.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(zonos_names, vec!["John", "Voix 2", "Voix 10"]);
    }

    #[tokio::test]
    async fn workflow_starts_grouped_by_name_and_toggles_to_model() {
        let voices = vec![
            row("v1", "John", "zonos3-mini", "ZONOS3-Mini"),
            row("v2", "John", "omnivoice", "OmniVoice"),
            row("v3", "Alice", "zonos3-mini", "ZONOS3-Mini"),
        ];
        let stage = crate::stage::Stage::new("fr");
        let wf = Workflows::with(
            stage.clone(),
            Arc::new(FakeHost::default()),
            vec![Arc::new(Def {
                host: Arc::new(FakeVoices(voices)),
            })],
            Duration::from_secs(600),
        );
        wf.start("voices_list", &Map::new(), Origin::Voice)
            .await
            .unwrap();
        let s = wf.status().await.unwrap();
        assert_eq!(s["step"]["id"], "voices-list");
        assert_eq!(s["values"]["group_by"], "name");
        let root = stage.scene().expect("scene shown");
        assert!(root.find("act-group-by-model").is_some());
        assert_eq!(
            root.find("vl-name-0")
                .and_then(|n| n.props.get("title"))
                .and_then(Value::as_str),
            Some("Alice")
        );
        assert_eq!(
            root.find("vl-name-1")
                .and_then(|n| n.props.get("title"))
                .and_then(Value::as_str),
            Some("John")
        );
        // Click / voice toggle to group by model.
        let out = wf.spoken("regroupe par modèle").await.expect("toggled");
        assert!(
            out.say.as_deref().unwrap_or("").is_empty(),
            "toggling does not repeat the intro"
        );
        let s = wf.status().await.unwrap();
        assert_eq!(s["values"]["group_by"], "model");
        let root = stage.scene().expect("scene updated");
        assert!(root.find("act-group-by-name").is_some());
        assert_eq!(
            root.find("vl-model-0")
                .and_then(|n| n.props.get("title"))
                .and_then(Value::as_str),
            Some("OmniVoice")
        );
        assert_eq!(
            root.find("vl-model-1")
                .and_then(|n| n.props.get("title"))
                .and_then(Value::as_str),
            Some("ZONOS3-Mini")
        );
        let zonos_items = root
            .find("vl-model-list-1")
            .and_then(|n| n.props.get("items"))
            .and_then(Value::as_array)
            .unwrap();
        let titles: Vec<&str> = zonos_items
            .iter()
            .filter_map(|i| i["title"].as_str())
            .collect();
        assert_eq!(titles, vec!["Alice", "John"]);
        // Toggle back by name.
        wf.spoken("regroupe par nom").await.expect("toggled back");
        assert_eq!(wf.status().await.unwrap()["values"]["group_by"], "name");
    }
}
