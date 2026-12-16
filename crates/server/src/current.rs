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

//! Lists: the one in use first.
//!
//! One rule, implemented here once: every list the app shows or returns
//! that has a notion of "the one in use" puts that item first and marks
//! it, then keeps its own order for the rest. Several kinds of "current"
//! may exist in one list (the assistant's voice and the voice `speak` uses
//! by default; the device in use and the system default): the caller gives
//! them in priority order, and each item carries every role it holds.
//!
//! Tool results, the ready `list` scenes they hold for `ui_show`, workflow
//! steps and the settings' lists all go through [`current_first`]; the
//! React side mirrors it in `src/lib/current.ts`. Spoken ordinals ("la
//! deuxième") count in the order this returns, since they read the list
//! as shown.
//!
//! Not reordered (the rule says "if relevant"): stable lists the user
//! scans by position or name (the interface and assistant languages,
//! effort levels and other scales, the language groups of the ready-made
//! voices, whose current voice comes first only inside its group), which
//! only mark or preselect the current one; lists with no "in use" (guides,
//! downloads, artifacts, generated audio).

use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What makes an item "current". Ordered by how the stage shows its mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    /// What the app uses now for this job: the device, the brain, the
    /// active speech-to-text model, the model of the assistant's voice.
    InUse,
    /// The voice the assistant speaks with.
    Assistant,
    /// A default: the system's default device, the model for new voices,
    /// the voice `speak` uses when none is named (the last one in Generate).
    Default,
}

impl Role {
    /// The value of a `list` item's `current` prop on the stage, which
    /// renders it as a localised badge (`docs/stage.md`).
    pub fn scene_value(self) -> Value {
        match self {
            Role::InUse => Value::Bool(true),
            Role::Assistant => Value::String("assistant".into()),
            Role::Default => Value::String("default".into()),
        }
    }

    /// The mark said or shown in host-built texts (workflow options).
    pub fn label(self, lang: cs_lang::Lang) -> String {
        match self {
            Role::InUse => cs_lang::tr!(lang, current::IN_USE),
            Role::Assistant => cs_lang::tr!(lang, current::ASSISTANT),
            Role::Default => cs_lang::tr!(lang, current::DEFAULT),
        }
    }
}

/// One item in display order, with the roles it holds (first: the one that
/// placed it).
#[derive(Debug, Clone, PartialEq)]
pub struct Marked<T> {
    pub item: T,
    pub roles: Vec<Role>,
}

impl<T> Marked<T> {
    pub fn is(&self, role: Role) -> bool {
        self.roles.contains(&role)
    }
    pub fn is_current(&self) -> bool {
        !self.roles.is_empty()
    }
}

/// A role and how to tell the items that hold it.
pub type Rule<'a, T> = (Role, &'a dyn Fn(&T) -> bool);

/// The list in display order: the items holding the first rule's role
/// first, then the second's..., then the others in their given order
/// (a stable sort, so applying it again changes nothing).
pub fn current_first<T>(items: Vec<T>, rules: &[Rule<'_, T>]) -> Vec<Marked<T>> {
    let mut v: Vec<(usize, Marked<T>)> = items
        .into_iter()
        .map(|item| {
            let roles: Vec<Role> = rules
                .iter()
                .filter(|(_, holds)| holds(&item))
                .map(|(r, _)| *r)
                .collect();
            let rank = rules
                .iter()
                .position(|(_, holds)| holds(&item))
                .unwrap_or(rules.len());
            (rank, Marked { item, roles })
        })
        .collect();
    v.sort_by_key(|(rank, _)| *rank);
    v.into_iter().map(|(_, m)| m).collect()
}

/// [`current_first`] inside each group of a list grouped by `group` (the
/// models of `describe_models`, one family after another): the groups keep
/// their order of first appearance, each has its current item first.
pub fn current_first_within<T, K: PartialEq>(
    items: Vec<T>,
    group: impl Fn(&T) -> K,
    rules: &[Rule<'_, T>],
) -> Vec<Marked<T>> {
    let mut groups: Vec<(K, Vec<T>)> = Vec::new();
    for item in items {
        let k = group(&item);
        match groups.iter_mut().find(|(g, _)| *g == k) {
            Some((_, v)) => v.push(item),
            None => groups.push((k, vec![item])),
        }
    }
    groups
        .into_iter()
        .flat_map(|(_, v)| current_first(v, rules))
        .collect()
}

/// Voices grouped by name (`cs_engine::voices::voice_name_key`): the
/// voices of one name together (one per model, the sub-sections of the
/// name), the groups in the order of their first voice in `items` (so the
/// group of the one in use comes first), and inside a group the current
/// ones first, then those whose model is installed (`installed`), then the
/// others, each in their given order. `items` is already in display order
/// ([`current_first`]); applying this again changes nothing.
pub fn grouped_by_name<T>(
    items: Vec<Marked<T>>,
    name: impl Fn(&T) -> &str,
    installed: impl Fn(&T) -> bool,
) -> Vec<Marked<T>> {
    let mut groups: Vec<(String, Vec<Marked<T>>)> = Vec::new();
    for m in items {
        let k = cs_engine::voices::voice_name_key(name(&m.item));
        match groups.iter_mut().find(|(g, _)| *g == k) {
            Some((_, v)) => v.push(m),
            None => groups.push((k, vec![m])),
        }
    }
    groups
        .into_iter()
        .flat_map(|(_, mut v)| {
            v.sort_by_key(|m| {
                if m.is_current() {
                    0
                } else if installed(&m.item) {
                    1
                } else {
                    2
                }
            });
            v
        })
        .collect()
}

/// One group of a list shown by logical group, in display order.
#[derive(Debug, Clone, PartialEq)]
pub struct Group<G, T> {
    pub group: G,
    /// The group of the one in use: it holds a current item, or is in use
    /// itself (a provider on its program's own default model).
    pub current: bool,
    pub items: Vec<Marked<T>>,
}

/// A list shown by logical group (the models of each provider, the voices
/// of each language): the group of the one in use first, the other groups
/// in their given order; inside each group [`current_first`]. `in_use`
/// tells a group that is current by itself, whatever its items; a group
/// holding an item of an earlier rule comes before one holding a later
/// rule's. A stable sort: applying it again changes nothing.
pub fn grouped_current_first<G, T>(
    groups: Vec<(G, Vec<T>)>,
    in_use: impl Fn(&G) -> bool,
    rules: &[Rule<'_, T>],
) -> Vec<Group<G, T>> {
    let mut v: Vec<(usize, Group<G, T>)> = groups
        .into_iter()
        .map(|(group, items)| {
            let best = items
                .iter()
                .filter_map(|i| rules.iter().position(|(_, holds)| holds(i)))
                .min();
            let own = in_use(&group);
            let rank = if own {
                0
            } else {
                best.map_or(rules.len() + 1, |r| r + 1)
            };
            let g = Group {
                current: own || best.is_some(),
                items: current_first(items, rules),
                group,
            };
            (rank, g)
        })
        .collect();
    v.sort_by_key(|(rank, _)| *rank);
    v.into_iter().map(|(_, g)| g).collect()
}

/// [`current_first`] without the marks.
pub fn ordered<T>(items: Vec<T>, rules: &[Rule<'_, T>]) -> Vec<T> {
    current_first(items, rules)
        .into_iter()
        .map(|m| m.item)
        .collect()
}

/// Marks a `list` scene item with its first role (`current` prop).
pub fn mark_item(item: &mut Value, roles: &[Role]) {
    if let (Some(r), Some(o)) = (roles.first(), item.as_object_mut()) {
        o.insert("current".into(), r.scene_value());
    }
}

/// Said with every list a tool returns, so a model that builds its own
/// scene from it keeps the order.
pub const ORDER_NOTE: &str =
    "Items are in display order, the one in use first: keep this order when showing them.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_lists_put_the_group_in_use_first_and_its_current_item_first() {
        let groups = vec![
            ("local", vec!["small", "large"]),
            ("program", vec!["fast", "deep", "wide"]),
            ("hosted", vec![]),
            ("other", vec!["plain"]),
        ];
        let rules: &[Rule<'_, &str>] = &[
            (Role::InUse, &|m: &&str| *m == "deep"),
            (Role::Default, &|m: &&str| *m == "large"),
        ];
        let shown = grouped_current_first(groups.clone(), |_| false, rules);
        let order: Vec<&str> = shown.iter().map(|g| g.group).collect();
        // The group of the one in use, then the group of the default, then
        // the others as given; an empty group keeps its place.
        assert_eq!(order, ["program", "local", "hosted", "other"]);
        fn items(g: &Group<&'static str, &'static str>) -> Vec<&'static str> {
            g.items.iter().map(|m| m.item).collect()
        }
        assert_eq!(items(&shown[0]), ["deep", "fast", "wide"]);
        assert!(shown[0].items[0].is(Role::InUse) && shown[0].current);
        assert_eq!(items(&shown[1]), ["large", "small"]);
        assert!(shown[1].current && !shown[2].current && !shown[3].current);
        assert!(shown[2].items.is_empty());
        // A group in use by itself (no item marked) still comes first.
        let own = grouped_current_first(groups.clone(), |g| *g == "hosted", &[]);
        assert_eq!(own[0].group, "hosted");
        assert!(own[0].current);
        assert_eq!(
            own.iter().map(|g| g.group).collect::<Vec<_>>(),
            ["hosted", "local", "program", "other"]
        );
        // Applying it again changes nothing.
        let again = grouped_current_first(
            shown
                .iter()
                .map(|g| (g.group, g.items.iter().map(|m| m.item).collect()))
                .collect(),
            |_| false,
            rules,
        );
        assert_eq!(again, shown);
    }

    fn ids(v: &[Marked<&str>]) -> Vec<String> {
        v.iter().map(|m| m.item.to_string()).collect()
    }

    #[test]
    fn a_single_current_item_comes_first_and_the_rest_keeps_its_order() {
        let is_c = |s: &&str| *s == "c";
        let out = current_first(vec!["a", "b", "c", "d"], &[(Role::InUse, &is_c)]);
        assert_eq!(ids(&out), ["c", "a", "b", "d"]);
        assert_eq!(out[0].roles, [Role::InUse]);
        assert!(out[1..].iter().all(|m| !m.is_current()));
    }

    #[test]
    fn several_roles_rank_in_the_order_given_and_an_item_keeps_them_all() {
        let assistant = |s: &&str| *s == "d";
        let default = |s: &&str| *s == "b" || *s == "d";
        let out = current_first(
            vec!["a", "b", "c", "d"],
            &[(Role::Assistant, &assistant), (Role::Default, &default)],
        );
        assert_eq!(ids(&out), ["d", "b", "a", "c"]);
        assert_eq!(out[0].roles, [Role::Assistant, Role::Default]);
        assert_eq!(out[1].roles, [Role::Default]);
        // The second role alone, the first absent.
        let none = |_: &&str| false;
        let out = current_first(
            vec!["a", "b", "c"],
            &[(Role::Assistant, &none), (Role::Default, &default)],
        );
        assert_eq!(ids(&out), ["b", "a", "c"]);
    }

    #[test]
    fn no_current_item_leaves_the_list_as_it_was() {
        let none = |_: &&str| false;
        let out = current_first(vec!["a", "b", "c"], &[(Role::InUse, &none)]);
        assert_eq!(ids(&out), ["a", "b", "c"]);
        assert_eq!(
            ordered(Vec::<&str>::new(), &[(Role::InUse, &none)]).len(),
            0
        );
    }

    #[test]
    fn it_is_idempotent() {
        let c = |s: &&str| *s == "c" || *s == "e";
        let d = |s: &&str| *s == "a";
        let rules: [Rule<'_, &str>; 2] = [(Role::InUse, &c), (Role::Default, &d)];
        let once = ordered(vec!["a", "b", "c", "d", "e"], &rules);
        assert_eq!(once, ["c", "e", "a", "b", "d"]);
        assert_eq!(ordered(once.clone(), &rules), once);
    }

    #[test]
    fn within_groups_each_group_has_its_current_first() {
        let c = |s: &&str| *s == "b2" || *s == "a3";
        let out = current_first_within(
            vec!["a1", "a2", "b1", "b2", "a3"],
            |s: &&str| s.as_bytes()[0],
            &[(Role::InUse, &c)],
        );
        assert_eq!(ids(&out), ["a3", "a1", "a2", "b2", "b1"]);
    }

    #[test]
    fn voices_of_one_name_stay_together_the_current_group_first() {
        // (name, model installed)
        let items = vec![
            ("Bob", true),
            ("alice", false),
            ("Carol", true),
            ("Alice ", true),
            ("ALICE", true),
        ];
        let assistant = |v: &(&str, bool)| v.0 == "ALICE";
        let marked = current_first(items, &[(Role::Assistant, &assistant)]);
        let out = grouped_by_name(marked, |v| v.0, |v| v.1);
        let names: Vec<&str> = out.iter().map(|m| m.item.0).collect();
        // The assistant's first, then its name's installed, then the rest.
        assert_eq!(names, ["ALICE", "Alice ", "alice", "Bob", "Carol"]);
        let again = grouped_by_name(out, |v| v.0, |v| v.1);
        let names2: Vec<&str> = again.iter().map(|m| m.item.0).collect();
        assert_eq!(names2, names);
    }

    #[test]
    fn a_scene_item_gets_its_first_role() {
        let mut it = serde_json::json!({"id": "v1", "title": "Marie"});
        mark_item(&mut it, &[]);
        assert!(it.get("current").is_none());
        mark_item(&mut it, &[Role::Assistant, Role::Default]);
        assert_eq!(it["current"], "assistant");
        mark_item(&mut it, &[Role::InUse]);
        assert_eq!(it["current"], true);
    }
}
