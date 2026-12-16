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

use thiserror::Error;

#[derive(Debug, Error)]
pub enum AudioError {
    /// The requested device id is not (or no longer) present. Callers can fall
    /// back to the default device by passing `None`.
    #[error("audio device not found: {0}")]
    DeviceNotFound(String),

    /// The host reports no default device for this direction.
    #[error("no default {0} device")]
    NoDefaultDevice(&'static str),

    /// The OS refused access, typically the microphone privacy setting.
    #[error("access to the audio device was denied: {0}")]
    PermissionDenied(cpal::Error),

    #[error("unsupported sample format: {0}")]
    UnsupportedFormat(String),

    #[error("audio backend error: {0}")]
    Backend(cpal::Error),

    #[error("an input stream is busy: {0}")]
    Busy(&'static str),

    #[error("not recording")]
    NotRecording,

    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    #[error("WAV error: {0}")]
    Wav(#[from] hound::Error),

    #[error("resampling failed: {0}")]
    Resample(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// This system does not offer it (yet).
    #[error("not supported on this system: {0}")]
    Unsupported(&'static str),

    /// The engine thread is gone (it panicked or was shut down).
    #[error("audio engine stopped")]
    EngineStopped,
}

impl From<cpal::Error> for AudioError {
    fn from(e: cpal::Error) -> Self {
        match e.kind() {
            cpal::ErrorKind::PermissionDenied => AudioError::PermissionDenied(e),
            _ => AudioError::Backend(e),
        }
    }
}

pub type Result<T> = std::result::Result<T, AudioError>;
