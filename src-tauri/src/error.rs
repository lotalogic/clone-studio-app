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

use cs_audio::AudioError;
use cs_engine::EngineError;
use serde::{Serialize, Serializer};
use std::path::PathBuf;

use crate::clips::Slot;

/// Every command rejects with `to_string()` of one of these (see api.ts).
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The UI matches this exact string (`runSetup` in api.ts).
    #[error("cancelled")]
    Cancelled,

    #[error("Setup is already running.")]
    SetupRunning,

    #[error("A model is already being installed.")]
    ModelInstallRunning,

    #[error("An import is already running.")]
    ImportRunning,

    #[error("The audio is already being cleaned.")]
    CleanRunning,

    #[error("The reference has not been cleaned, so there is no other version to choose.")]
    NoCleanedReference,

    #[error("Unknown language: {0:?}.")]
    InvalidLanguage(String),

    #[error("The transcript is empty. Type what is said in the recording.")]
    EmptyTranscript,

    #[error("{}", no_clip_message(*.0))]
    NoClip(Slot),

    #[error("This audio no longer exists.")]
    GeneratedNotFound,

    #[error("The recording is too short ({0:.1} s). Record at least {1:.0} seconds.")]
    ReferenceTooShort(f32, f32),

    #[error("A recording is already running.")]
    AlreadyRecording,

    #[error("Not recording.")]
    NotRecording,

    #[error("There is no text to speak.")]
    EmptyText,

    #[error("Invalid argument: {0}")]
    InvalidArgument(String),

    #[error("Could not read or write {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("{}", audio_message(.0))]
    Audio(#[from] AudioError),

    #[error(transparent)]
    Engine(#[from] EngineError),

    #[error(transparent)]
    CloneRequest(#[from] cs_server::QueueError),

    #[error("Could not show {path} in the file manager: {message}")]
    Reveal { path: PathBuf, message: String },

    #[error("Internal error: {0}")]
    Internal(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

impl Serialize for Error {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

fn no_clip_message(slot: Slot) -> &'static str {
    match slot {
        Slot::Reference => "Nothing has been recorded for the reference yet.",
        Slot::Dictation => "Nothing has been dictated yet.",
        Slot::Message => "No voice message has been recorded yet.",
    }
}

/// Where the system keeps the microphone permission.
#[cfg(target_os = "macos")]
const MIC_DENIED: &str = "Access to the microphone was denied. Allow Clone Studio in System \
                          Settings > Privacy & Security > Microphone.";
#[cfg(windows)]
const MIC_DENIED: &str = "Access to the microphone was denied. Turn on \"Let desktop apps access \
                          your microphone\" in Settings > Privacy & security > Microphone.";
#[cfg(not(any(target_os = "macos", windows)))]
const MIC_DENIED: &str = "Access to the microphone was denied. Check that no other program \
                          holds it and that your user may use audio devices.";

/// cs-audio messages are terse and technical; reword the ones a user meets.
fn audio_message(e: &AudioError) -> String {
    match e {
        AudioError::PermissionDenied(_) => MIC_DENIED.into(),
        AudioError::DeviceNotFound(_) => "The selected audio device is no longer available.".into(),
        AudioError::NoDefaultDevice(dir) => format!("No {dir} device is available."),
        AudioError::Busy(what) => format!("The microphone is busy ({what})."),
        AudioError::NotRecording => "Not recording.".into(),
        other => format!("Audio error: {other}"),
    }
}
