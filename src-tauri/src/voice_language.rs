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

//! The assistant's voice follows the language of its answers, and asks the
//! user first.
//!
//! Per answer, the language is decided in code from the text about to be
//! said (`cs_agent::answer_lang`, once per answer, sticky between answers).
//! When it differs from the main voice's (`assistant.voice`), the voice for
//! that language is, in order: the user's choice
//! (`assistant.voiceFor.<lang>`: a voice, or keep the main one); in mode
//! `always`, or once the user said yes, [`pick`]: the voice last set as the
//! assistant's in that language, an installed voice of that language (same
//! model as the main voice first, same gender when known), a shipped
//! default voice of that language (adopted silently; only when its model
//! is installed: nothing is installed by itself); else the main voice. In
//! mode `ask` (the default) an undecided language is spoken with the main
//! voice and, after the answer, asked once (`voice_for_language`, the
//! stage's closed choice in the language spoken); "later" or no answer: not
//! asked again this session. `assistant.voice` never changes; canned
//! phrases keep the main voice.

use async_trait::async_trait;
use cs_engine::ModelId;
use cs_server::ApiResult;
use cs_server::workflows::voice_language::{LangAnswer, VoiceLanguageHost};
use std::collections::HashSet;
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

use crate::settings::{KEEP_MAIN_VOICE, VoiceFollow};
use crate::state::AppState;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// One voice, as the choice needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct V {
    pub id: String,
    pub language: String,
    pub model: ModelId,
    pub installed: bool,
    /// Known for the shipped default voices.
    pub gender: Option<String>,
}

/// What speaks a language when it is not the main voice's.
#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    Main,
    Voice(String),
    /// A shipped default voice, to adopt.
    Default(String),
}

/// The voice for `lang` (steps b to e: the user's own choice is read
/// before).
pub fn pick(lang: &str, main: &V, voices: &[V], last: Option<&str>, zonos_installed: bool) -> Pick {
    if let Some(id) = last
        && voices
            .iter()
            .any(|v| v.id == id && v.language == lang && v.installed)
    {
        return Pick::Voice(id.to_string());
    }
    let mut mine: Vec<&V> = voices
        .iter()
        .filter(|v| v.language == lang && v.installed)
        .collect();
    mine.sort_by_key(|v| {
        (
            v.model != main.model,
            main.gender.is_some() && v.gender != main.gender,
        )
    });
    if let Some(v) = mine.first() {
        return Pick::Voice(v.id.clone());
    }
    if zonos_installed {
        let gender = main.gender.clone().unwrap_or_else(|| "female".into());
        let defaults = cs_engine::default_voices::all();
        let of_lang: Vec<_> = defaults.iter().filter(|d| d.language == lang).collect();
        if let Some(d) = of_lang
            .iter()
            .find(|d| d.gender == gender)
            .or_else(|| of_lang.first())
        {
            return Pick::Default(d.id.clone());
        }
    }
    Pick::Main
}

/// What the speaker does for an answer in `lang`.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    /// Speak with this voice (`None`: the main one).
    Speak(Option<String>),
    /// Speak with the main voice now; ask about this proposal after.
    MainThenAsk(Pick),
}

/// The plan for an answer in `lang` (main voice's language `main_lang`).
pub fn plan(
    lang: &str,
    main: &V,
    mode: VoiceFollow,
    chosen: Option<&str>,
    asked: bool,
    proposal: Pick,
    confident: bool,
) -> Plan {
    if lang == main.language {
        return Plan::Speak(None);
    }
    match chosen {
        Some(KEEP_MAIN_VOICE) => return Plan::Speak(None),
        Some(id) => return Plan::Speak(Some(id.to_string())),
        None => {}
    }
    match (mode, &proposal) {
        (VoiceFollow::Never, _) | (_, Pick::Main) => Plan::Speak(None),
        (VoiceFollow::Always, Pick::Voice(id)) => Plan::Speak(Some(id.clone())),
        // A default voice to adopt first: the next answer uses it.
        (VoiceFollow::Always, Pick::Default(_)) => Plan::MainThenAsk(proposal),
        (VoiceFollow::Ask, _) if asked || !confident => Plan::Speak(None),
        (VoiceFollow::Ask, _) => Plan::MainThenAsk(proposal),
    }
}

/// The speaker's state for the answers (managed with the speaker).
#[derive(Default)]
pub struct VoiceLanguage {
    pub lang: Mutex<cs_agent::answer_lang::AnswerLanguage>,
    /// This answer's voice, once decided (`Some(None)`: the main one).
    pub answer_voice: Mutex<Option<Option<String>>>,
    /// To ask after this answer: (language, proposal).
    pub pending: Mutex<Option<(String, Pick)>>,
    /// Asked (or put off) this session.
    pub asked: Mutex<HashSet<String>>,
    /// The proposals asked about, by language (for the workflow's answer).
    pub proposals: Mutex<std::collections::HashMap<String, Pick>>,
}

impl VoiceLanguage {
    /// A turn's answer begins.
    pub fn begin(&self) {
        lock(&self.lang).begin();
        *lock(&self.answer_voice) = None;
    }
}

async fn voices_of(app: &AppHandle) -> Vec<V> {
    let state = app.state::<AppState>();
    let mut out = Vec::new();
    for v in state.engine.list_voices().await {
        let gender = match &v.source {
            Some(cs_engine::ReferenceSource::Default(d)) => Some(d.gender.clone()),
            _ => None,
        };
        out.push(V {
            installed: state.engine.model_installed(v.model).await,
            id: v.id,
            language: v.language,
            model: v.model,
            gender,
        });
    }
    out
}

/// The voice a sentence of the running answer is said with (`main`: the
/// voice the turn fixed). Decided on the answer's first sentences.
pub async fn voice_for_sentence(app: &AppHandle, main: &str, text: &str) -> String {
    let Some(vl) = app.try_state::<VoiceLanguage>() else {
        return main.into();
    };
    if let Some(v) = lock(&vl.answer_voice).clone() {
        return v.unwrap_or_else(|| main.into());
    }
    let (lang, confident) = {
        let mut l = lock(&vl.lang);
        (l.sentence(text), l.confident())
    };
    let Some(lang) = lang else {
        return main.into();
    };
    let voices = voices_of(app).await;
    let Some(main_v) = voices.iter().find(|v| v.id == main).cloned() else {
        return main.into();
    };
    let s = app.state::<AppState>().settings.lock().await.clone();
    let zonos = app
        .state::<AppState>()
        .engine
        .model_installed(cs_engine::first_voice::default_voices().model())
        .await;
    let proposal = pick(
        lang,
        &main_v,
        &voices,
        s.last_voice_by_language.get(lang).map(String::as_str),
        zonos,
    );
    let asked = lock(&vl.asked).contains(lang);
    let chosen = s
        .voice_by_language
        .get(lang)
        .filter(|id| *id == KEEP_MAIN_VOICE || voices.iter().any(|v| v.id == **id && v.installed))
        .map(String::as_str);
    let p = plan(
        lang,
        &main_v,
        s.voice_follows_language,
        chosen,
        asked,
        proposal,
        confident,
    );
    let voice = match p {
        Plan::Speak(v) => v,
        Plan::MainThenAsk(pick) => {
            *lock(&vl.pending) = Some((lang.to_string(), pick));
            None
        }
    };
    if voice.is_some() {
        log::info!("voice: answer in {lang}, spoken with that language's voice");
    }
    *lock(&vl.answer_voice) = Some(voice.clone());
    voice.unwrap_or_else(|| main.into())
}

/// After an answer: ask about the language it was in, once, if a question
/// is pending (mode `ask`), or adopt the default voice (mode `always`).
pub async fn after_answer(app: &AppHandle) {
    let Some(vl) = app.try_state::<VoiceLanguage>() else {
        return;
    };
    let Some((lang, pick)) = lock(&vl.pending).take() else {
        return;
    };
    let s = app.state::<AppState>().settings.lock().await.clone();
    if s.voice_follows_language == VoiceFollow::Always {
        if let Pick::Default(id) = &pick
            && let Ok(meta) = app
                .state::<AppState>()
                .engine
                .add_default_voice(id, None)
                .await
        {
            let mut by = s.voice_by_language.clone();
            by.insert(lang.clone(), meta.id);
            let _ = crate::commands::update_settings(&app.state::<AppState>(), |x| {
                x.voice_by_language = by
            })
            .await;
        }
        return;
    }
    if !lock(&vl.asked).insert(lang.clone()) {
        return;
    }
    let state = app.state::<AppState>();
    // A name made with several models is said with the voice's model, so
    // the two choices can be told apart.
    let all = state.engine.list_voices().await;
    let name_of = |id: &str| {
        let v = all.iter().find(|v| v.id == id)?;
        let key = cs_engine::voices::voice_name_key(&v.name);
        let several = all
            .iter()
            .filter(|x| cs_engine::voices::voice_name_key(&x.name) == key)
            .count()
            > 1;
        Some(if several {
            format!("{} · {}", v.name, v.model.display_name())
        } else {
            v.name.clone()
        })
    };
    let voice_name = match &pick {
        Pick::Voice(id) => name_of(id),
        Pick::Default(id) => cs_engine::default_voices::get(id).map(|d| d.name.clone()),
        Pick::Main => None,
    };
    let main_id = s.assistant_voice_id.clone().unwrap_or_default();
    let main_name = name_of(&main_id);
    let (Some(voice), Some(main)) = (voice_name, main_name) else {
        return;
    };
    lock(&vl.proposals).insert(lang.clone(), pick);
    let Some(h) = app.try_state::<crate::stage::StageHost>() else {
        return;
    };
    let mut args = serde_json::Map::new();
    args.insert("lang".into(), lang.clone().into());
    args.insert("voice".into(), voice.into());
    args.insert("main".into(), main.into());
    log::info!("voice: asking whether to speak {lang} with a voice of that language");
    if let Err(e) = h
        .workflows
        .start(
            "voice_for_language",
            &args,
            cs_server::workflows::Origin::Click,
        )
        .await
    {
        log::info!("voice: the question was not shown ({})", e.message);
    }
}

/// The workflow's side: the answer remembered, the proposal heard.
pub struct AppVoiceLanguages {
    pub app: AppHandle,
}

impl AppVoiceLanguages {
    /// The proposed voice for `lang`, adopted if it is a default voice.
    async fn resolve(&self, lang: &str) -> Option<String> {
        let pick = self
            .app
            .try_state::<VoiceLanguage>()
            .and_then(|vl| lock(&vl.proposals).get(lang).cloned())?;
        match pick {
            Pick::Voice(id) => Some(id),
            Pick::Default(id) => self
                .app
                .state::<AppState>()
                .engine
                .add_default_voice(&id, None)
                .await
                .ok()
                .map(|m| m.id),
            Pick::Main => None,
        }
    }
}

#[async_trait]
impl VoiceLanguageHost for AppVoiceLanguages {
    async fn answer(&self, lang: &str, answer: LangAnswer) -> ApiResult<()> {
        let value = match answer {
            LangAnswer::Later => return Ok(()),
            LangAnswer::Keep => KEEP_MAIN_VOICE.to_string(),
            LangAnswer::Use => self
                .resolve(lang)
                .await
                .ok_or_else(|| cs_server::ApiError::failed("That voice is not available."))?,
        };
        let lang = lang.to_string();
        crate::commands::update_settings(&self.app.state::<AppState>(), |s| {
            s.voice_by_language.insert(lang, value);
        })
        .await
        .map(|_| ())
        .map_err(|e| cs_server::ApiError::failed(e.to_string()))
    }

    async fn listen(&self, lang: &str) -> ApiResult<()> {
        let id = self
            .resolve(lang)
            .await
            .ok_or_else(|| cs_server::ApiError::failed("That voice is not available."))?;
        let text = cs_engine::default_voices::greeting(lang);
        let state = self.app.state::<AppState>();
        let dir = std::env::temp_dir().join(format!("cs-voice-lang-{}", std::process::id()));
        let wav = dir.join("listen.wav");
        let fail = |e: String| cs_server::ApiError::failed(e);
        std::fs::create_dir_all(&dir).map_err(|e| fail(e.to_string()))?;
        state
            .engine
            .generate_speech(&id, text, &wav, crate::commands::speech_options(), &|_| {})
            .await
            .map_err(|e| fail(e.to_string()))?;
        let w = wav.clone();
        let clip = crate::commands::blocking(move || cs_audio::Clip::load_wav(&w))
            .await
            .map_err(|e| fail(e.to_string()))?
            .map_err(|e| fail(e.to_string()))?;
        crate::commands::play(
            &state,
            &self.app,
            clip,
            crate::clips::Source::VoicePreview(wav),
        )
        .await
        .map(|_| ())
        .map_err(|e| fail(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(id: &str, lang: &str, model: ModelId, installed: bool, gender: Option<&str>) -> V {
        V {
            id: id.into(),
            language: lang.into(),
            model,
            installed,
            gender: gender.map(String::from),
        }
    }

    #[test]
    fn the_voice_for_a_language_follows_the_order() {
        let main = v("nova", "fr", ModelId::Omnivoice, true, None);
        let voices = vec![
            main.clone(),
            v("z-en", "en", ModelId::Zonos3Mini, true, None),
            v("o-en", "en", ModelId::Omnivoice, true, None),
            v("x-en", "en", ModelId::Omnivoice, false, None),
        ];
        // b. The voice last set in that language.
        assert_eq!(
            pick("en", &main, &voices, Some("z-en"), true),
            Pick::Voice("z-en".into())
        );
        // c. Same model first; not an uninstalled one.
        assert_eq!(
            pick("en", &main, &voices, None, true),
            Pick::Voice("o-en".into())
        );
        // d. A shipped default voice of that language, only with its model.
        assert!(
            matches!(pick("de", &main, &voices, None, true), Pick::Default(id) if id.starts_with("default-de"))
        );
        assert_eq!(pick("de", &main, &voices, None, false), Pick::Main);
        // e. No voice at all for the language.
        assert_eq!(pick("ar", &main, &voices, None, true), Pick::Main);
        // Same gender as a default main voice.
        let man = v("m", "fr", ModelId::Zonos3Mini, true, Some("male"));
        assert!(
            matches!(pick("de", &man, std::slice::from_ref(&man), None, true), Pick::Default(id) if id.ends_with("-m"))
        );
    }

    #[test]
    fn asked_once_then_remembered_and_the_modes() {
        let main = v("nova", "fr", ModelId::Omnivoice, true, None);
        let prop = Pick::Voice("o-en".into());
        // Same language: the main voice.
        assert_eq!(
            plan(
                "fr",
                &main,
                VoiceFollow::Ask,
                None,
                false,
                prop.clone(),
                true
            ),
            Plan::Speak(None)
        );
        // Ask: main voice now, the question after; not when unsure or asked.
        assert_eq!(
            plan(
                "en",
                &main,
                VoiceFollow::Ask,
                None,
                false,
                prop.clone(),
                true
            ),
            Plan::MainThenAsk(prop.clone())
        );
        assert_eq!(
            plan(
                "en",
                &main,
                VoiceFollow::Ask,
                None,
                false,
                prop.clone(),
                false
            ),
            Plan::Speak(None)
        );
        assert_eq!(
            plan(
                "en",
                &main,
                VoiceFollow::Ask,
                None,
                true,
                prop.clone(),
                true
            ),
            Plan::Speak(None)
        );
        // Remembered: the chosen voice, or the main one kept.
        assert_eq!(
            plan(
                "en",
                &main,
                VoiceFollow::Ask,
                Some("o-en"),
                false,
                prop.clone(),
                true
            ),
            Plan::Speak(Some("o-en".into()))
        );
        assert_eq!(
            plan(
                "en",
                &main,
                VoiceFollow::Ask,
                Some(KEEP_MAIN_VOICE),
                false,
                prop.clone(),
                true
            ),
            Plan::Speak(None)
        );
        // Always: switch without asking; never: the main voice.
        assert_eq!(
            plan(
                "en",
                &main,
                VoiceFollow::Always,
                None,
                false,
                prop.clone(),
                true
            ),
            Plan::Speak(Some("o-en".into()))
        );
        assert_eq!(
            plan("en", &main, VoiceFollow::Never, None, false, prop, true),
            Plan::Speak(None)
        );
        // No proposal: the main voice, nothing asked.
        assert_eq!(
            plan("ar", &main, VoiceFollow::Ask, None, false, Pick::Main, true),
            Plan::Speak(None)
        );
    }
}
