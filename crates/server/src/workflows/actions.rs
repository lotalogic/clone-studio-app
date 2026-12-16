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

//! The actions of the step on screen as the model may press them: what a
//! click would do, for a request the code could not read itself (a name
//! the speech-to-text spelling hid, a request in other words). The model
//! gets each action's id and kind ([`model_json`]) and answers
//! `workflow_answer {action}`; [`press`] finds it again on the step shown
//! and the engine applies it on the same path as the click.
//!
//! What it never gives: a press on a `user_only` step (a trusted confirm,
//! consent, an approval), which stays a click (its actions are listed as
//! such); a label the step did not mark as shareable ([`Node::model_labels`]:
//! labels may be the user's data, a file name or a discussion), only the id
//! and the kind then; more than [`MAX_LISTED`] actions (the rest counted).
//! A choice's options are the step's `expects.options` already (answered by
//! id), not repeated here.

use serde_json::{Map, Value, json};

use super::{Expect, Input, Step};
use crate::stage::protocol::Node;

/// Actions listed to the model at most; the rest are counted.
pub const MAX_LISTED: usize = 40;

/// What pressing an action does.
#[derive(Debug)]
pub enum Press {
    Input(Input),
    Back,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    /// An `act-*` button, or a list item's action: `Input::Action(id)`.
    Action,
    /// The form's submit, with the values shown.
    Submit,
    /// A text step's Continue, with the text shown.
    Continue,
    Back,
    Cancel,
}

/// One action of the step shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Visible {
    /// What the model answers: the action a click on it reports.
    pub id: String,
    /// `button`, `item`, `submit`, `continue`, `back`, `cancel`.
    pub kind: &'static str,
    /// Its label, only when the step marked it shareable.
    pub label: Option<String>,
    /// A list item's title (the item the action acts on), same rule.
    pub item: Option<String>,
    how: How,
}

fn disabled(v: &Value) -> bool {
    v.get("disabled").and_then(Value::as_bool).unwrap_or(false)
}

fn walk(n: &Node, shared: bool, out: &mut Vec<Visible>) {
    let shared = shared || n.model_labels;
    let props = Value::Object(n.props.clone());
    if n.kind == "button"
        && let Some(id) = n.id.strip_prefix("act-")
        && !disabled(&props)
    {
        out.push(Visible {
            id: id.to_string(),
            kind: "button",
            label: shared
                .then(|| n.props.get("label").and_then(Value::as_str))
                .flatten()
                .map(String::from),
            item: None,
            how: How::Action,
        });
    }
    // A list's item actions: a press reports `<action>-<item>`
    // ([`super::click_input`]).
    if n.id.starts_with("act-")
        && let Some(items) = n.props.get("items").and_then(Value::as_array)
    {
        for it in items {
            let Some(item) = it.get("id").and_then(Value::as_str) else {
                continue;
            };
            for a in it
                .get("actions")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let Some(action) = a.get("id").and_then(Value::as_str) else {
                    continue;
                };
                if disabled(a) || disabled(it) {
                    continue;
                }
                let text = |v: &Value, k: &str| {
                    shared
                        .then(|| v.get(k).and_then(Value::as_str))
                        .flatten()
                        .map(String::from)
                };
                out.push(Visible {
                    id: format!("{action}-{item}"),
                    kind: "item",
                    label: text(a, "label"),
                    item: text(it, "title"),
                    how: How::Action,
                });
            }
        }
    }
    for c in &n.children {
        walk(c, shared, out);
    }
}

/// Every action of `step` the model may press, in the order shown (ids
/// unique, the first kept). None on a `user_only` step or at work.
pub fn visible(step: &Step) -> Vec<Visible> {
    if step.user_only() || matches!(step.expects, Expect::Progress { .. }) {
        return Vec::new();
    }
    let mut out = Vec::new();
    // A mirrored program's controls press its keys: the user's click only.
    if !step.mirror {
        for n in step.body.iter().chain(step.after.iter()) {
            walk(n, false, &mut out);
        }
    }
    let mut fixed = |id: &str, kind: &'static str, how: How| {
        out.push(Visible {
            id: id.into(),
            kind,
            label: None,
            item: None,
            how,
        })
    };
    match &step.expects {
        Expect::Form { .. } if step.mirror => {}
        Expect::Form { .. } => fixed("submit", "submit", How::Submit),
        Expect::Text { value, .. } if !value.trim().is_empty() => {
            fixed("continue", "continue", How::Continue)
        }
        _ => {}
    }
    if step.can_back {
        fixed("back", "back", How::Back);
    }
    if step.can_cancel {
        fixed("cancel", "cancel", How::Cancel);
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|v| seen.insert(v.id.clone()));
    out
}

/// The actions as the model reads them, in the step's JSON: at most
/// [`MAX_LISTED`], `actions_more` counting the rest. On a `user_only` step
/// the confirm, marked as the user's click only.
pub fn model_json(step: &Step, into: &mut Map<String, Value>) {
    if step.user_only() {
        into.insert(
            "actions".into(),
            json!([{"id": "confirm", "kind": "confirm", "user_click_only": true}]),
        );
        return;
    }
    let all = visible(step);
    if all.is_empty() {
        return;
    }
    let listed: Vec<Value> = all
        .iter()
        .take(MAX_LISTED)
        .map(|v| {
            let mut m = Map::new();
            m.insert("id".into(), v.id.clone().into());
            m.insert("kind".into(), v.kind.into());
            if let Some(l) = &v.label {
                m.insert("label".into(), l.clone().into());
            }
            if let Some(i) = &v.item {
                m.insert("item".into(), i.clone().into());
            }
            Value::Object(m)
        })
        .collect();
    into.insert("actions".into(), Value::Array(listed));
    if all.len() > MAX_LISTED {
        into.insert("actions_more".into(), (all.len() - MAX_LISTED).into());
    }
}

/// The action `id` of the step shown, as a click on it would answer; an
/// option id of a choice too. `None`: not one of them (or a `user_only`
/// step: never pressed for the model).
pub fn press(step: &Step, id: &str) -> Option<Press> {
    if step.user_only() {
        return None;
    }
    if let Expect::Choice { options } = &step.expects
        && let Some(o) = options.iter().find(|o| o.id == id && o.disabled.is_none())
    {
        return Some(Press::Input(Input::Choice(o.id.clone())));
    }
    let v = visible(step).into_iter().find(|v| v.id == id)?;
    Some(match v.how {
        How::Action => Press::Input(Input::Action(v.id)),
        How::Submit => {
            let mut m = Map::new();
            if let Expect::Form { fields, .. } = &step.expects {
                for f in fields {
                    if let Some(x) = &f.value {
                        m.insert(f.id.clone(), x.clone().into());
                    }
                }
            }
            Press::Input(Input::Form(m))
        }
        How::Continue => match &step.expects {
            Expect::Text { value, .. } => Press::Input(Input::Text(value.clone())),
            _ => return None,
        },
        How::Back => Press::Back,
        How::Cancel => Press::Cancel,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflows::Opt;

    fn list(shared: bool) -> Node {
        let n = Node::trusted("act-available", "list").prop(
            "items",
            json!([
                {"id": "3", "title": "Model A", "actions": [{"id": "install", "label": "Install Model A"}]},
                {"id": "4", "title": "Model B", "actions": [{"id": "install", "label": "Install Model B", "disabled": true}]},
            ]),
        );
        if shared { n.labels_to_model() } else { n }
    }

    fn step(shared: bool) -> Step {
        let mut s = Step::new(
            "s",
            "",
            "",
            Expect::Choice {
                options: vec![Opt::new("close", "Close")],
            },
        );
        s.body.push(list(shared));
        s.body
            .push(Node::trusted("act-retry", "button").prop("label", "Alice's discussion"));
        s
    }

    #[test]
    fn labels_only_where_the_step_shares_them_and_disabled_actions_left_out() {
        let v = visible(&step(true));
        assert_eq!(v[0].id, "install-3");
        assert_eq!(v[0].label.as_deref(), Some("Install Model A"));
        assert_eq!(v[0].item.as_deref(), Some("Model A"));
        assert!(!v.iter().any(|x| x.id == "install-4"));
        // A button outside the shared list: its id only.
        let b = v.iter().find(|x| x.id == "retry").unwrap();
        assert_eq!(b.label, None);
        let v = visible(&step(false));
        assert!(v.iter().all(|x| x.label.is_none() && x.item.is_none()));
    }

    #[test]
    fn a_press_is_the_clicks_input_and_never_on_a_confirm() {
        let s = step(true);
        assert!(
            matches!(press(&s, "install-3"), Some(Press::Input(Input::Action(a))) if a == "install-3")
        );
        assert!(matches!(press(&s, "close"), Some(Press::Input(Input::Choice(c))) if c == "close"));
        assert!(matches!(press(&s, "cancel"), Some(Press::Cancel)));
        assert!(press(&s, "install-4").is_none());
        assert!(press(&s, "install-99").is_none());
        let mut c = s.clone();
        c.expects = Expect::Confirm {
            title: String::new(),
            check: String::new(),
            confirm: String::new(),
            cancel: String::new(),
            decline: false,
            alt: None,
        };
        assert!(press(&c, "install-3").is_none());
        assert!(visible(&c).is_empty());
        let mut m = Map::new();
        model_json(&c, &mut m);
        assert_eq!(m["actions"][0]["user_click_only"], true);
    }

    #[test]
    fn at_most_forty_listed_and_the_rest_counted() {
        let mut s = step(true);
        let items: Vec<Value> = (0..60)
            .map(|i| json!({"id": i.to_string(), "title": "M", "actions": [{"id": "install", "label": "Install"}]}))
            .collect();
        s.body = vec![Node::trusted("act-x", "list").prop("items", items)];
        let mut m = Map::new();
        model_json(&s, &mut m);
        assert_eq!(m["actions"].as_array().unwrap().len(), MAX_LISTED);
        // 60 items, Back and Cancel.
        assert_eq!(m["actions_more"], 22);
    }
}
