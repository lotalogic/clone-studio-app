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

//! A voice named by its name: one name may exist with several models (one
//! voice per model, the sub-sections of the name, see
//! `cs_engine::voices::name_conflicts`), so a name resolves to one voice
//! only when its model is known.
//!
//! The rule, implemented once for every place that resolves a voice by
//! name (`speak` given a name, the voice of a voice message, the
//! workflows' voice values): the voices whose name is the one said
//! (exactly, else as heard); several names fit: nothing (the caller asks
//! which); one name with one voice: that one; one name with several
//! models: the one whose model was said in the same words
//! (`intent::pick_model`), else the one the caller prefers when exactly one
//! of them qualifies (the one in use, the assistant's, one of the default
//! model), else the name's voices, for the caller to ask which model.

use cs_engine::ModelId;
use cs_engine::voices::voice_name_key;
use cs_lang::Lang;

/// What a name resolves to.
#[derive(Debug, PartialEq)]
pub enum NameMatch<'a, T> {
    /// No voice of that name, or several names fit.
    None,
    One(&'a T),
    /// One name with several models and nothing to choose between them:
    /// the name's voices, in the order given.
    Models(Vec<&'a T>),
}

/// Normalises `text` like `voice_name_key`, additionally folding spoken number
/// words ("trois", "three", "vingt deux"…) to ASCII digits ("3", "22") so a
/// speech-to-text transcript like "Bruce Willis trois" matches "Bruce Willis 3".
pub fn spoken_number_key(lang: Lang, text: &str) -> String {
    let folded = cs_lang::fold(text);
    let toks: Vec<&str> = folded.split_whitespace().collect();
    if toks.is_empty() {
        return voice_name_key(text);
    }
    let lex = cs_lang::lexicon(lang);
    let en = (lang != Lang::English).then(|| cs_lang::lexicon(Lang::English));
    let mut out = Vec::with_capacity(toks.len());
    let mut i = 0;
    while i < toks.len() {
        if let Some((n, used)) = lex
            .number_at(&toks, i)
            .or_else(|| en.as_ref().and_then(|e| e.number_at(&toks, i)))
        {
            out.push(n.to_string());
            i += used;
        } else {
            out.push(toks[i].to_string());
            i += 1;
        }
    }
    out.join(" ")
}

fn number_tokens(key: &str) -> Vec<&str> {
    key.split_whitespace()
        .filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()))
        .collect()
}

/// The voices of `voices` whose name is `name` (by `voice_name_key`, then
/// with spoken numbers folded to digits), else those whose name was said
/// loosely (speech-to-text spellings), as long as only one name fits.
pub fn of_name<'a, T>(voices: &'a [T], name_of: impl Fn(&T) -> &str, name: &str) -> Vec<&'a T> {
    of_name_in(Lang::English, voices, name_of, name)
}

/// Like [`of_name`], also understanding spoken number words in `lang`
/// ("Bruce Willis trois" → "Bruce Willis 3").
pub fn of_name_in<'a, T>(
    lang: Lang,
    voices: &'a [T],
    name_of: impl Fn(&T) -> &str,
    name: &str,
) -> Vec<&'a T> {
    let trimmed = cs_lang::trim_heard(name);
    let key = voice_name_key(trimmed);
    let exact: Vec<&T> = voices
        .iter()
        .filter(|v| voice_name_key(name_of(v)) == key)
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    let num_key = spoken_number_key(lang, trimmed);
    let exact_num: Vec<&T> = voices
        .iter()
        .filter(|v| spoken_number_key(lang, name_of(v)) == num_key)
        .collect();
    if !exact_num.is_empty() {
        return exact_num;
    }
    let asked_nums = number_tokens(&num_key);
    let heard = [num_key.clone()];
    let loose: Vec<&T> = voices
        .iter()
        .filter(|v| {
            let v_num = spoken_number_key(lang, name_of(v));
            // When the user gave an explicit number ("Bruce Willis 3" / "4"),
            // never loosely match a voice with a different or missing number
            // ("Bruce Willis" or "Bruce Willis 2").
            if !asked_nums.is_empty() && number_tokens(&v_num) != asked_nums {
                return false;
            }
            crate::workflows::said_loosely(&heard, &v_num)
                || crate::workflows::said_loosely(&[v_num], &heard[0])
        })
        .collect();
    let first = loose.first().map(|v| voice_name_key(name_of(v)));
    if loose
        .iter()
        .all(|v| Some(voice_name_key(name_of(v))) == first)
    {
        loose
    } else {
        Vec::new()
    }
}

/// Resolves `name` among `voices` (see the module's rule). `said`: the
/// whole utterance or argument, where a model may be named too ("Alice
/// with OmniVoice"); `prefer`: the voices the caller would take when the
/// model is not said (the one in use, the assistant's...).
pub fn resolve<'a, T>(
    lang: Lang,
    voices: &'a [T],
    name_of: impl Fn(&T) -> &str,
    model_of: impl Fn(&T) -> ModelId,
    name: &str,
    said: &str,
    prefer: impl Fn(&T) -> bool,
) -> NameMatch<'a, T> {
    let fit = of_name_in(lang, voices, &name_of, name);
    match fit.as_slice() {
        [] => return NameMatch::None,
        [one] => return NameMatch::One(one),
        _ => {}
    }
    let ids: Vec<&'static str> = fit.iter().map(|v| model_of(v).as_str()).collect();
    let names: Vec<&'static str> = fit.iter().map(|v| model_of(v).display_name()).collect();
    let options: Vec<(&str, &str)> = ids.iter().copied().zip(names.iter().copied()).collect();
    if let Some(i) = crate::workflows::intent::pick_model(lang, said, &options) {
        return NameMatch::One(fit[i]);
    }
    let preferred: Vec<&&T> = fit.iter().filter(|v| prefer(v)).collect();
    if let [one] = preferred.as_slice() {
        return NameMatch::One(one);
    }
    NameMatch::Models(fit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voices() -> Vec<(&'static str, ModelId)> {
        vec![
            ("Alice", ModelId::Zonos3Mini),
            ("alice", ModelId::Omnivoice),
            ("Bob", ModelId::Omnivoice),
        ]
    }

    fn run(
        name: &str,
        said: &str,
        prefer: Option<ModelId>,
    ) -> NameMatch<'static, (&'static str, ModelId)> {
        let v: &'static [(&str, ModelId)] = Box::leak(voices().into_boxed_slice());
        resolve(
            Lang::English,
            v,
            |x| x.0,
            |x| x.1,
            name,
            said,
            |x| Some(x.1) == prefer,
        )
    }

    #[test]
    fn a_name_with_one_voice_is_that_voice() {
        assert!(matches!(
            run("bob", "bob", None),
            NameMatch::One(("Bob", _))
        ));
        assert!(matches!(run("Carol", "Carol", None), NameMatch::None));
    }

    #[test]
    fn a_name_with_several_models_needs_the_model() {
        let z = ModelId::Zonos3Mini;
        let said = format!("Alice with {}", ModelId::Omnivoice.display_name());
        assert!(
            matches!(run("Alice", &said, None), NameMatch::One((_, m)) if *m == ModelId::Omnivoice)
        );
        assert!(matches!(run("Alice", "Alice", Some(z)), NameMatch::One((_, m)) if *m == z));
        match run("Alice", "Alice", None) {
            NameMatch::Models(v) => assert_eq!(v.len(), 2),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn numbered_names_match_digits_and_spoken_numbers_without_falling_back_to_base() {
        let list = vec![
            ("Bruce Willis", ModelId::Omnivoice),
            ("Bruce Willis 2", ModelId::Omnivoice),
            ("Bruce Willis 3", ModelId::Zonos3Mini),
        ];
        let pick =
            |lang: Lang, name: &str| resolve(lang, &list, |x| x.0, |x| x.1, name, name, |_| false);
        assert!(matches!(
            pick(Lang::French, "Bruce Willis 3"),
            NameMatch::One(("Bruce Willis 3", ModelId::Zonos3Mini))
        ));
        assert!(matches!(
            pick(Lang::French, "Bruce Willis trois"),
            NameMatch::One(("Bruce Willis 3", ModelId::Zonos3Mini))
        ));
        assert!(matches!(
            pick(Lang::English, "Bruce Willis three"),
            NameMatch::One(("Bruce Willis 3", ModelId::Zonos3Mini))
        ));
        assert!(matches!(
            pick(Lang::French, "Bruce Wilis trois"),
            NameMatch::One(("Bruce Willis 3", ModelId::Zonos3Mini))
        ));
        assert!(matches!(
            pick(Lang::French, "Bruce Willis deux"),
            NameMatch::One(("Bruce Willis 2", ModelId::Omnivoice))
        ));
        assert!(matches!(
            pick(Lang::French, "Bruce Willis"),
            NameMatch::One(("Bruce Willis", ModelId::Omnivoice))
        ));
        // Asking for a number that does not exist must never fall back to "Bruce Willis".
        assert!(matches!(
            pick(Lang::French, "Bruce Willis 4"),
            NameMatch::None
        ));
        assert!(matches!(
            pick(Lang::French, "Bruce Willis quatre"),
            NameMatch::None
        ));
    }
}
