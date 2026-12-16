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

//! The owner of the app, as the workflows and the tools reach it: their
//! first name, their voice print (made by the `owner_voice` workflow, the
//! engine's `speaker` module keeps it), the "owner's voice only" gate's
//! state, and the first-run steps that concern them (the name, the
//! assistant's voice, the enrolment). Behind one host trait the app
//! implements (`src-tauri/src/owner.rs`); a fake in the tests.
//!
//! What leaves here for the tools is [`OwnerFacts`]: the name, whether a
//! print exists and whether the gate is on. Never the print, its scores or
//! the phrases.

use async_trait::async_trait;
use cs_engine::zonos::audio::Mono;
use rmcp::schemars::{self, JsonSchema};
use serde::Serialize;

use crate::studio::{ApiError, ApiResult};

/// What the tools may say about the owner.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct OwnerFacts {
    pub name: Option<String>,
    /// `present` or `absent`.
    pub voice_profile: String,
    /// `on` or `off`.
    pub gate: String,
    /// Why it is off (`disabled`, `no-profile`, `no-model`,
    /// `needs-reenrolment`, `assistant-voice-is-yours`, `enrolling`).
    pub gate_off_why: Option<String>,
}

/// The new print, as the workflow tells the user.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Enrolled {
    /// Embeddings were made: the gate can run now. False: the phrases are
    /// kept and the print is made once a speaker model is installed.
    pub ready: bool,
    /// Phrases that sound unlike the others (a quality check of the
    /// enrolment: noise, another voice, a wrong take). Never a threshold.
    pub weak_phrases: usize,
}

/// The speaker model to download before a print can be made.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelDownload {
    /// Its id in the shared install slot (`InstallationStatus::model`).
    pub id: String,
    pub name: String,
    pub bytes: u64,
    /// Its licence, shown before the download.
    pub licence: String,
}

/// Download progress, 0 to 1.
pub type InstallProgress = std::sync::Arc<dyn Fn(f32) + Send + Sync>;

/// One self-test sentence against the new print.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelfTest {
    pub recognised: bool,
    /// The score as a bar, 0 to 1 (the threshold at about the middle): no
    /// number is shown by default.
    pub bar: f32,
}

/// A ready-made voice the assistant can speak with, whatever provides it
/// (today a manifest model's presets, Kokoro's on a fresh installation; a
/// later provider may ship default voices of its own). The first-run voice
/// step is written against this listing only.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadyVoice {
    /// The provider's own key for it (opaque to the step).
    pub key: String,
    pub label: String,
    /// Its language code ("fr", "en"...).
    pub language: String,
    pub gender: Option<String>,
    /// A credit line to show with it, when its licence asks for one.
    pub credit: Option<String>,
    /// Set when the voice is usable with limits (some words misread): why.
    pub limits: Option<String>,
    /// It is the assistant's voice now.
    pub current: bool,
}

/// The ready-made voices on offer and a sentence about them (where more
/// voices come from), in the UI language.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReadyVoices {
    pub voices: Vec<ReadyVoice>,
    pub note: Option<String>,
}

/// A first-run step (`InitFlags` in the settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitStep {
    Name,
    Voice,
    Enrolment,
}

#[async_trait]
pub trait OwnerHost: Send + Sync + 'static {
    async fn facts(&self) -> OwnerFacts;
    /// Saves the first name the user confirmed (`owner.name`, theirs only:
    /// the workflow calls it after their confirmation).
    async fn set_name(&self, name: &str) -> ApiResult<()>;
    /// The assistant has no name yet: the user has not given one (there is
    /// no default name), so the first run asks for it. False where the host
    /// keeps no assistant name.
    async fn assistant_unnamed(&self) -> bool {
        false
    }
    /// Saves the name the user confirmed for the assistant (`assistant.name`,
    /// as the user's change); refused when it is not a valid name.
    async fn set_assistant_name(&self, _name: &str) -> ApiResult<()> {
        Err(ApiError::unavailable(
            "The assistant's name cannot be set here.",
        ))
    }
    /// What to download before a print can be made (a speaker model is
    /// registered and not installed); `None` when nothing is needed or no
    /// model exists in this build.
    async fn model_download(&self) -> Option<ModelDownload>;
    /// Downloads it in the app's shared install slot (one install at a time
    /// across every model kind: `busy` while another runs).
    async fn install_model(&self, progress: InstallProgress) -> ApiResult<()>;
    /// Makes the print from the phrases (kept, 0600).
    async fn enrol(&self, name: &str, phrases: Vec<Mono>) -> ApiResult<Enrolled>;
    /// `None`: no model to test with.
    async fn self_test(&self, audio: Mono) -> ApiResult<Option<SelfTest>>;
    async fn delete_print(&self) -> ApiResult<()>;
    /// A first-run step was done (`skipped`: "Plus tard").
    async fn init_step(&self, step: InitStep, skipped: bool);
    /// The enrolment workflow runs: the gate steps aside meanwhile.
    fn set_enrolling(&self, on: bool);

    /// Makes the print of the assistant's current voice if it is missing
    /// or stale (a sample generated with it, embedded by the speaker
    /// model), so the listener does not take its echo for the user. False
    /// when it could not be made now (no speaker model: made later, by
    /// itself, once one is installed).
    async fn memorise_assistant_voice(&self) -> ApiResult<bool> {
        Ok(false)
    }

    /// The ready-made voices the assistant can speak with now (`lang`: the
    /// note's language).
    async fn ready_voices(&self, _lang: cs_lang::Lang) -> ReadyVoices {
        ReadyVoices::default()
    }
    /// Plays a ready-made voice's sample (cached after the first time).
    async fn preview_ready_voice(&self, _key: &str) -> ApiResult<()> {
        Err(ApiError::unavailable(
            "Ready-made voices are not available here.",
        ))
    }
    /// Adopts it (added as a voice once) as the assistant's voice. Returns
    /// its name.
    async fn adopt_ready_voice(&self, _key: &str) -> ApiResult<String> {
        Err(ApiError::unavailable(
            "Ready-made voices are not available here.",
        ))
    }
}
