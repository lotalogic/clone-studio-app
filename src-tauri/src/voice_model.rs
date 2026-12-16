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

//! "Use model X" over the app (`cs_server::voice_model`): the install
//! request when the model is missing (then this again once installed), the
//! voice last used with it (`Settings::last_voice_by_model`), or the
//! chooser `choose_voice_for_model` on the stage. The ready-made voices of
//! a model: ZONOS3-Mini's and Kokoro's first-voice offers, OmniVoice's
//! designed gallery, a manifest model's presets.

use async_trait::async_trait;
use cs_engine::{ModelId, VoiceMeta};
use cs_lang::mt;
use cs_server::voice_model::{Branch, UseVoiceModelOut, VoiceModelHost, branch};
use cs_server::workflows::voice_for_model::{VoiceChoice, VoiceForModelHost};
use cs_server::{ApiError, ApiResult};
use tauri::{AppHandle, Manager};

use crate::state::AppState;

fn failed(e: impl std::fmt::Display) -> ApiError {
    ApiError::failed(e.to_string())
}

fn model_of(id: &str) -> ApiResult<ModelId> {
    ModelId::named(id)
        .ok_or_else(|| ApiError::invalid(mt!(voice_model::NO_SUCH_MODEL, id = format!("{id:?}"))))
}

async fn lang(app: &AppHandle) -> cs_lang::Lang {
    let s = app.state::<AppState>().settings.lock().await.clone();
    cs_lang::Lang::from_code(&crate::assistant::language_of(&s))
}

/// The switch's confirmation (`voice_model::NOW_USING`), said with the new
/// voice now when the slot is free, else once it frees.
fn confirm_later(app: &AppHandle, model: ModelId, voice: String) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let text = cs_lang::tr!(
            lang(&app).await,
            voice_model::NOW_USING,
            model = model.display_name(),
            voice = voice
        );
        crate::late::say_late(&app, text);
    });
}

/// The assistant speaks with `voice` now (the settings path: remembered for
/// its model, the voice print recomputed as on any voice change).
async fn switch_to(app: &AppHandle, voice: &VoiceMeta) -> ApiResult<()> {
    crate::settings_api::patch_user(
        app,
        crate::settings_api::one("assistant.voice", voice.id.clone()),
    )
    .await
    .map_err(failed)?;
    log::info!(
        "voice model: the assistant speaks with {} ({}) now",
        voice.id,
        voice.model
    );
    confirm_later(app, voice.model, voice.name.clone());
    Ok(())
}

fn switched(name: &str, voice: String) -> UseVoiceModelOut {
    UseVoiceModelOut {
        status: "switched".into(),
        note: mt!(voice_model::SWITCHED, name = name, voice = voice),
        voice: Some(voice),
    }
}

/// "Use model `model`": see the module doc.
pub async fn use_model(app: &AppHandle, model: &str) -> ApiResult<UseVoiceModelOut> {
    use_model_with(app, model, true).await
}

/// [`use_model`]; `start_choose` false: the chooser is not started (the
/// caller hands it over: a workflow holding the engine's lock).
async fn use_model_with(
    app: &AppHandle,
    model: &str,
    start_choose: bool,
) -> ApiResult<UseVoiceModelOut> {
    let m = model_of(model)?;
    let state = app.state::<AppState>();
    let info = state
        .engine
        .list_models()
        .await
        .into_iter()
        .find(|x| x.id == m)
        .ok_or_else(|| {
            ApiError::invalid(mt!(voice_model::NO_SUCH_MODEL, id = format!("{model:?}")))
        })?;
    let voices: Vec<VoiceMeta> = state
        .engine
        .list_voices()
        .await
        .into_iter()
        .filter(|v| v.model == m)
        .collect();
    let s = state.settings.lock().await.clone();
    let ids: Vec<String> = voices.iter().map(|v| v.id.clone()).collect();
    let remembered = s.last_voice_by_model.get(m.as_str()).cloned();
    let name = m.display_name();
    match branch(info.installed, remembered.as_deref(), &ids) {
        Branch::Install => {
            let r = app.state::<crate::model_requests::ModelRequests>().file(
                cs_server::model_install::ModelToInstall {
                    online: None,
                    kind: cs_server::model_install::ModelKind::Voice,
                    id: m.as_str().to_string(),
                    name: info.name.clone(),
                    bytes: info.install_bytes,
                    licence: info.license.clone(),
                    use_it: false,
                    gate: info.gate.clone(),
                    languages: info.install_languages.clone(),
                    cloning: info
                        .id
                        .manifest()
                        .filter(|m| m.cloning_gated())
                        .map(|_| info.install_cloning),
                    runtime: Box::pin(state.engine.missing_runtime(m)).await,
                },
                crate::commands::now_ms(),
            )?;
            app.state::<crate::model_requests::ModelRequests>()
                .then_use(m.as_str());
            crate::commands::emit(
                app,
                crate::model_requests::EV_MODEL_INSTALL_REQUEST,
                Some(r),
            );
            log::info!("voice model: {model} is not installed; its install is asked first");
            Ok(UseVoiceModelOut {
                status: "install-requested".into(),
                voice: None,
                note: mt!(voice_model::INSTALL_REQUESTED, name = name),
            })
        }
        Branch::Switch(id) => {
            if s.assistant_voice_id.as_deref() == Some(id.as_str()) {
                return Ok(UseVoiceModelOut {
                    status: "already".into(),
                    voice: voices.iter().find(|v| v.id == id).map(|v| v.name.clone()),
                    note: mt!(voice_model::ALREADY, name = name),
                });
            }
            let v = voices
                .iter()
                .find(|v| v.id == id)
                .cloned()
                .ok_or_else(|| ApiError::not_found(mt!(voice_model::VOICE_GONE)))?;
            if !start_choose {
                // The models list's Use: its notice says the voice in use,
                // so it waits for the switch (the list is the user's own
                // screen; a click holds no turn).
                switch_to(app, &v).await?;
                return Ok(switched(name, v.name.clone()));
            }
            // The settings path may wait behind a model at work (the
            // voice's engine loading): the turn that carries the order
            // does not. Done, the new voice confirms it (`confirm_later`);
            // failed, the reason is said once the slot is free.
            let (a, to) = (app.clone(), v.clone());
            let ui = lang(app).await;
            let late = app.clone();
            let done = crate::late::briefly(
                app,
                async move { switch_to(&a, &to).await },
                Err(ApiError::failed(mt!(voice_model::SWITCH_FAILED))),
                move |r: ApiResult<()>| async move {
                    if let Err(e) = r {
                        log::warn!(
                            "voice model: the switch failed after its turn: {:?}",
                            e.code
                        );
                        crate::late::say_late(&late, e.shown(ui));
                    }
                },
            )
            .await;
            match done {
                Some(r) => {
                    r?;
                    Ok(switched(name, v.name.clone()))
                }
                None => Ok(UseVoiceModelOut {
                    status: "switching".into(),
                    voice: Some(v.name.clone()),
                    note: mt!(voice_model::SWITCHING, name = name, voice = v.name),
                }),
            }
        }
        Branch::Choose if !start_choose => Ok(UseVoiceModelOut {
            status: "choosing".into(),
            voice: None,
            note: mt!(voice_model::CHOOSING, name = name),
        }),
        Branch::Choose => {
            let h = app
                .try_state::<crate::stage::StageHost>()
                .ok_or_else(|| ApiError::unavailable(mt!(voice_model::NO_STAGE)))?;
            let mut args = serde_json::Map::new();
            args.insert("model".into(), m.as_str().into());
            h.workflows
                .start(
                    "choose_voice_for_model",
                    &args,
                    cs_server::workflows::Origin::Model,
                )
                .await?;
            Ok(UseVoiceModelOut {
                status: "choosing".into(),
                voice: None,
                note: mt!(voice_model::CHOOSING, name = name),
            })
        }
    }
}

pub struct AppVoiceModels {
    pub app: AppHandle,
}

#[async_trait]
impl VoiceModelHost for AppVoiceModels {
    async fn use_model(&self, model: &str) -> ApiResult<UseVoiceModelOut> {
        use_model(&self.app, model).await
    }
}

/// "Use the model X" said with no model list on screen, `words` naming one
/// installed speech-to-text model and no voice model: it becomes the active
/// one, in code (the user's own order). The line to say; `None`: not that
/// (the request goes on).
pub async fn use_stt_spoken(app: &AppHandle, words: &str, lang: cs_lang::Lang) -> Option<String> {
    use cs_server::workflows::models_list::closest_named;
    let state = app.state::<AppState>();
    let voice = state.engine.list_models().await;
    let pairs: Vec<(&str, &str)> = voice
        .iter()
        .map(|m| (m.name.as_str(), m.id.as_str()))
        .collect();
    if !closest_named(lang, words, &pairs).is_empty() {
        return None;
    }
    let stt: Vec<cs_engine::SttModelInfo> = state
        .engine
        .list_stt_models()
        .await
        .into_iter()
        .filter(|m| m.installed)
        .collect();
    let pairs: Vec<(&str, &str)> = stt
        .iter()
        .map(|m| (m.name.as_str(), m.id.as_str()))
        .collect();
    let found = closest_named(lang, words, &pairs);
    let [one] = found.as_slice() else {
        return None;
    };
    let m = &stt[*one];
    if m.active {
        return Some(cs_lang::tr!(
            lang,
            models_list::ALREADY_IN_USE,
            model = m.name
        ));
    }
    // The selection waits for a transcription or a load in progress and
    // goes through the settings: never inside the turn for longer than the
    // answer wait.
    let (a, id, name) = (app.clone(), m.id.clone(), m.name.clone());
    crate::late::spoken(app, lang, async move {
        match crate::commands::select_stt_model(a.clone(), a.state(), id.clone()).await {
            Ok(_) => {
                log::info!("speech to text: {id} in use now, said by the user");
                Some(cs_lang::tr!(lang, models_list::NOW_USED, model = name))
            }
            Err(e) => {
                log::warn!("speech to text: {id} could not be used: {e}");
                // The engine's reason when it has one for the user (not
                // installed, files damaged...), else the generic line.
                Some(crate::local_api::api_error(e).shown(lang))
            }
        }
    })
    .await
}

/// The stage's model list: Use on an installed model, the user's own act.
pub struct AppModelUse {
    pub app: AppHandle,
}

#[async_trait]
impl cs_server::workflows::models_list::ModelUseHost for AppModelUse {
    async fn use_speech_to_text(&self, id: &str) -> ApiResult<()> {
        crate::commands::select_stt_model(self.app.clone(), self.app.state(), id.to_string())
            .await
            .map(|_| ())
            .map_err(failed)
    }

    async fn use_voice(&self, id: &str) -> ApiResult<cs_server::workflows::models_list::VoiceUse> {
        use cs_server::workflows::models_list::VoiceUse;
        let out = use_model_with(&self.app, id, false).await?;
        Ok(match out.status.as_str() {
            "switched" => VoiceUse::Switched {
                voice: out.voice.unwrap_or_default(),
            },
            "already" => VoiceUse::Already,
            "install-requested" => VoiceUse::InstallRequested,
            _ => VoiceUse::Choose,
        })
    }
}

// ---------------------------------------------------------------- chooser

fn lang_code(l: &str) -> &str {
    l.split(['-', '_']).next().unwrap_or("")
}

#[async_trait]
impl VoiceForModelHost for AppVoiceModels {
    fn model_name(&self, model: &str) -> String {
        ModelId::named(model).map_or_else(|| model.to_string(), |m| m.display_name().to_string())
    }

    async fn clone_state(&self, model: &str) -> Option<cs_engine::CloneState> {
        let id = ModelId::named(model)?;
        let engine = self.app.state::<crate::state::AppState>().engine.clone();
        engine
            .list_models()
            .await
            .into_iter()
            .find(|m| m.id == id)
            .and_then(|m| m.cloning)
    }

    async fn choices(&self, model: &str, language: &str, ui: cs_lang::Lang) -> Vec<VoiceChoice> {
        let Ok(m) = model_of(model) else {
            return Vec::new();
        };
        let state = self.app.state::<AppState>();
        let lang = lang_code(language).to_string();
        let mut out: Vec<VoiceChoice> = state
            .engine
            .list_voices()
            .await
            .into_iter()
            .filter(|v| v.model == m)
            .map(|v| {
                // A ready-made voice already added (an install adds those
                // of the user's language): its facts come from its preset.
                let preset = preset_of(&v, m)
                    .and_then(|id| m.manifest()?.presets.iter().find(|p| p.id == id));
                VoiceChoice {
                    key: format!("voice:{}", v.id),
                    label: v.name,
                    mine: true,
                    language: v.language,
                    gender: preset.and_then(|p| p.gender.clone()),
                    licence: preset.and_then(|p| p.licence.clone()),
                    default: false,
                    current: false,
                }
            })
            .collect();
        // The presets already among the user's voices are listed once,
        // as theirs.
        let adopted: Vec<String> = state
            .engine
            .list_voices()
            .await
            .iter()
            .filter(|v| v.model == m)
            .filter_map(|v| preset_of(v, m))
            .collect();
        let mut ready: Vec<VoiceChoice> = if let Some(p) = cs_engine::first_voice::for_model(m) {
            p.voices()
                .into_iter()
                .map(|v| VoiceChoice {
                    key: format!("ready:{}", v.key),
                    label: v.label,
                    mine: false,
                    language: v.language,
                    gender: v.gender,
                    licence: v.licence,
                    default: v.default,
                    current: false,
                })
                .collect()
        } else if m.designs_voices() {
            cs_engine::GALLERY
                .iter()
                .map(|c| VoiceChoice {
                    key: format!("card:{}", c.id),
                    label: cs_server::workflows::clone_voice::spec_label(&c.spec, ui),
                    mine: false,
                    language: lang.clone(),
                    gender: Some(
                        match c.spec.gender {
                            cs_engine::design::Gender::Female => "female",
                            cs_engine::design::Gender::Male => "male",
                        }
                        .into(),
                    ),
                    licence: None,
                    default: false,
                    current: false,
                })
                .collect()
        } else if let Some(man) = m.manifest() {
            man.presets
                .iter()
                .map(|p| VoiceChoice {
                    key: format!("preset:{}", p.id),
                    label: p.name.clone(),
                    mine: false,
                    language: p.language.clone(),
                    gender: p.gender.clone(),
                    licence: p.licence.clone(),
                    default: p.language_default,
                    current: false,
                })
                .collect()
        } else {
            Vec::new()
        };
        // The assistant's voice: marked, wherever it is listed.
        let assistant = state.settings.lock().await.assistant_voice_id.clone();
        for c in &mut out {
            c.current = c.key.strip_prefix("voice:") == assistant.as_deref();
        }
        // The user's language first (its default voice first), then
        // English, then the others; the chooser shows the user's language
        // and folds the rest.
        ready.retain(|c| {
            c.key
                .strip_prefix("preset:")
                .is_none_or(|id| !adopted.iter().any(|a| a == id))
        });
        ready.sort_by_key(|c| (c.language != lang, c.language != "en", !c.default));
        out.extend(ready);
        out
    }

    async fn listen(&self, model: &str, c: &VoiceChoice) -> ApiResult<()> {
        let m = model_of(model)?;
        let state = self.app.state::<AppState>();
        let wav = if let Some(id) = c.key.strip_prefix("voice:") {
            let v = state
                .engine
                .list_voices()
                .await
                .into_iter()
                .find(|v| v.id == id)
                .ok_or_else(|| ApiError::not_found(mt!(voice_model::VOICE_GONE)))?;
            // Said in the voice's own language.
            let text = cs_lang::tr!(
                cs_lang::Lang::from_code(lang_code(&v.language)),
                voice_model::PREVIEW
            );
            // Under the app's data directory (its cache), never elsewhere.
            let dir = state
                .settings_path
                .parent()
                .map(|d| d.join("cache").join("listen"))
                .ok_or_else(|| ApiError::failed(mt!(voice_model::NO_DATA_DIR)))?;
            std::fs::create_dir_all(&dir).map_err(failed)?;
            let wav = dir.join(format!("{}.wav", v.id));
            let options = crate::commands::speech_options();
            state
                .engine
                .generate_speech(&v.id, &text, &wav, options, &|_| {})
                .await
                .map_err(failed)?;
            wav
        } else if let Some(key) = c.key.strip_prefix("ready:") {
            let p = cs_engine::first_voice::for_model(m)
                .ok_or_else(|| ApiError::invalid(mt!(voice_model::NO_READY_VOICES)))?;
            p.preview(&state.engine, key).await.map_err(failed)?
        } else if let Some(card) = c.key.strip_prefix("card:") {
            let (spec, seed) = gallery(card)?;
            let p = state
                .engine
                .design_voice(spec, seed, &c.language, &|_| {})
                .await
                .map_err(failed)?;
            state
                .engine
                .designed_preview(&p.id)
                .await
                .ok_or_else(|| ApiError::failed(mt!(voice_model::SAMPLE_GONE)))?
                .1
        } else if let Some(preset) = c.key.strip_prefix("preset:") {
            state
                .engine
                .preview_preset(m, preset, Some(&c.language), &|_| {})
                .await
                .map_err(failed)?
        } else {
            return Err(ApiError::invalid("unknown voice"));
        };
        let clip = tokio::task::spawn_blocking(move || cs_audio::Clip::load_wav(&wav))
            .await
            .map_err(failed)?
            .map_err(failed)?;
        crate::commands::play_with_track(
            &state,
            &self.app,
            clip,
            crate::clips::Source::Generated(String::new()),
            None,
        )
        .await
        .map_err(failed)?;
        Ok(())
    }

    async fn stop(&self) {
        let state = self.app.state::<AppState>();
        if let Err(e) = crate::commands::stop_playback(state).await {
            log::info!("voice model: stop: {e}");
        }
    }

    async fn add(&self, model: &str, c: &VoiceChoice) -> ApiResult<String> {
        let voice = self.adopt(model, c).await?;
        crate::commands::emit(&self.app, crate::voice_deletion::EV_VOICES_CHANGED, ());
        log::info!("voice model: {} added to the user's voices", voice.id);
        Ok(voice.name)
    }

    async fn choose(&self, model: &str, c: &VoiceChoice) -> ApiResult<String> {
        let voice = self.adopt(model, c).await?;
        crate::commands::emit(&self.app, crate::voice_deletion::EV_VOICES_CHANGED, ());
        switch_to(&self.app, &voice).await?;
        Ok(voice.name)
    }
}

impl AppVoiceModels {
    /// The voice behind `c`: one of the user's, or a ready-made one added
    /// (once: an existing voice made from it is reused).
    async fn adopt(&self, model: &str, c: &VoiceChoice) -> ApiResult<VoiceMeta> {
        let m = model_of(model)?;
        let state = self.app.state::<AppState>();
        if let Some(preset) = c.key.strip_prefix("preset:")
            && let Some(v) = state.engine.list_voices().await.into_iter().find(|v| {
                matches!(&v.source, Some(cs_engine::ReferenceSource::Preset(p))
                    if p.model == m.as_str() && p.preset == preset)
            })
        {
            return Ok(v);
        }
        let voice: VoiceMeta = if let Some(id) = c.key.strip_prefix("voice:") {
            state
                .engine
                .list_voices()
                .await
                .into_iter()
                .find(|v| v.id == id)
                .ok_or_else(|| ApiError::not_found(mt!(voice_model::VOICE_GONE)))?
        } else if let Some(key) = c.key.strip_prefix("ready:") {
            let p = cs_engine::first_voice::for_model(m)
                .ok_or_else(|| ApiError::invalid(mt!(voice_model::NO_READY_VOICES)))?;
            p.adopt(&state.engine, key).await.map_err(failed)?
        } else if let Some(card) = c.key.strip_prefix("card:") {
            let (spec, seed) = gallery(card)?;
            let p = state
                .engine
                .design_voice(spec, seed, &c.language, &|_| {})
                .await
                .map_err(failed)?;
            state
                .engine
                .adopt_designed_voice(&p.id, &c.label, &|_| {})
                .await
                .map_err(failed)?
        } else if let Some(preset) = c.key.strip_prefix("preset:") {
            state
                .engine
                .add_preset_voice(m, preset, None, Some(&c.language))
                .await
                .map_err(failed)?
        } else {
            return Err(ApiError::invalid("unknown voice"));
        };
        Ok(voice)
    }
}

/// Right after `model` was installed: when it has ready-made voices, the
/// stage offers them for the user's language (`choose_voice_for_model`
/// with `after_install`).
pub async fn offer_voices_after_install(app: &AppHandle, model: ModelId) {
    let has_ready = cs_engine::first_voice::for_model(model).is_some()
        || model.manifest().is_some_and(|m| !m.presets.is_empty());
    if !has_ready {
        return;
    }
    let Some(h) = app.try_state::<crate::stage::StageHost>() else {
        return;
    };
    let mut args = serde_json::Map::new();
    args.insert("model".into(), model.as_str().into());
    args.insert("after_install".into(), true.into());
    match h
        .workflows
        .start(
            "choose_voice_for_model",
            &args,
            cs_server::workflows::Origin::Model,
        )
        .await
    {
        Ok(_) => log::info!("voice model: {model} installed; its voices are offered"),
        Err(e) => log::info!(
            "voice model: {model} installed; voices not offered: {}",
            e.message
        ),
    }
}

fn gallery(card: &str) -> ApiResult<(cs_engine::VoiceSpec, u32)> {
    cs_engine::GALLERY
        .iter()
        .find(|c| c.id == card)
        .map(|c| (c.spec, c.seed))
        .ok_or_else(|| ApiError::invalid("unknown card"))
}

/// The preset of `model` a voice was made from, if it is one.
fn preset_of(v: &VoiceMeta, model: ModelId) -> Option<String> {
    match &v.source {
        Some(cs_engine::ReferenceSource::Preset(p)) if p.model == model.as_str() => {
            Some(p.preset.clone())
        }
        _ => None,
    }
}
