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

//! "Use model X" (`use_voice_model`, and the code-level command "utilise le
//! modèle OmniVoice"): the assistant's voice moves to a voice of that model. A
//! voice belongs to the model that made it, so the operation is decided here,
//! in code, never by the model:
//!
//! | the model | what happens |
//! |---|---|
//! | not installed | the install request (the user confirms on screen); once installed, this again |
//! | used before, its voice still there | the assistant's voice switches to it at once; one short sentence said with the new voice |
//! | never used | `choose_voice_for_model` on the stage: the user's voices of that model, its ready-made voices, "clone a new voice" |
//!
//! Only the in-app assistant gets the tool (`Tools::with_voice_models`).

use crate::studio::ApiResult;
use async_trait::async_trait;
use rmcp::schemars::{self, JsonSchema};
use serde::Serialize;

/// What "use model X" does, from the facts (pure).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Branch {
    /// Not installed: ask the user to install it, then come back here.
    Install,
    /// The voice last used with it, which still exists.
    Switch(String),
    /// Never used (or its voice was deleted): the user chooses.
    Choose,
}

/// `remembered`: the voice last used with the model; `voices`: the ids of
/// the user's voices of that model now.
pub fn branch(installed: bool, remembered: Option<&str>, voices: &[String]) -> Branch {
    if !installed {
        return Branch::Install;
    }
    match remembered.filter(|r| voices.iter().any(|v| v == r)) {
        Some(id) => Branch::Switch(id.to_string()),
        None => Branch::Choose,
    }
}

/// The tool's result.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct UseVoiceModelOut {
    /// `switched` (the voice is in use; the app said so with it),
    /// `switching` (the switch goes on after the call returned; the app
    /// says its end with the new voice, or why it failed),
    /// `install-requested` (the user confirms the download on screen; the
    /// app continues by itself), `choosing` (the stage asks which voice;
    /// say nothing), or `already` (that model's voice is in use).
    pub status: String,
    /// The voice now in use, when switched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// What to tell the model about the next move.
    pub note: String,
}

#[async_trait]
pub trait VoiceModelHost: Send + Sync + 'static {
    /// Runs "use model `model`" (a registry id): see the module doc.
    async fn use_model(&self, model: &str) -> ApiResult<UseVoiceModelOut>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_branches() {
        let mine = vec!["v1".to_string(), "v2".to_string()];
        assert_eq!(branch(false, Some("v1"), &mine), Branch::Install);
        assert_eq!(branch(true, Some("v2"), &mine), Branch::Switch("v2".into()));
        // A remembered voice that was deleted is forgotten: the user chooses.
        assert_eq!(branch(true, Some("gone"), &mine), Branch::Choose);
        assert_eq!(branch(true, None, &mine), Branch::Choose);
        assert_eq!(branch(true, None, &[]), Branch::Choose);
    }
}
