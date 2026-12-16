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

//! Audio I/O for Clone Studio: device listing, microphone capture with level
//! metering, playback, WAV encoding and resampling, and voice activity
//! detection for hands-free listening.
//!
//! The crate does not depend on Tauri. Long-lived streams are owned by
//! [`AudioEngine`], which runs them on a dedicated thread; see the crate README
//! for the threading model.

mod aec;
mod clip;
mod cut;
mod device;
mod engine;
mod error;
mod fallback;
mod level;
mod loopback;
mod render_tap;
mod spectrum;
mod stream_resample;
#[cfg(test)]
mod test_signal;
mod trim;
mod vad;

pub use aec::{
    AEC_FRAME_SAMPLES, AEC_SAMPLE_RATE, Aec3, Aec3Tuning, EchoCanceller, EchoCleaner, EchoMetrics,
    EchoPath, MAX_HOLD_SECS, RENDER_LEAD_SECS,
};
pub use clip::{Clip, downmix, test_tone};
pub use cut::{CutOptions, Shortened};
pub use device::{DeviceInfo, list_input_devices, list_output_devices};
pub use engine::{AudioEngine, ListenEvent, PlaybackEnd};
pub use error::{AudioError, Result};
pub use fallback::{
    Action as FallbackAction, DIGITAL_SILENCE_PEAK, Dead, Fallback, FallbackWhy, GONE_OBSERVATIONS,
    InputHealth, InputProbe, MAX_SWITCHES, NO_AUDIO_SECS, Observation, PROBE_EVERY_SECS,
    PROBE_SECS, RETURN_STABLE_SECS, SILENT_SECS, SWITCH_WINDOW_SECS, probe_input,
};
pub use level::{CLIP_THRESHOLD, Level, LevelMeter, MIN_DB, amplitude_to_db};
pub use loopback::{
    LOOPBACK_GAP, LOOPBACK_STREAM_BASE, Loopback, OWN_SOUND_HOLD, ReferenceChoice, StreamCounter,
};
pub use render_tap::{RenderBlock, RenderTap};
pub use spectrum::{
    MIC_SPECTRUM_RATE_HZ, SPECTRUM_BANDS, SPECTRUM_CEIL_DB, SPECTRUM_FLOOR_DB, SPECTRUM_MAX_HZ,
    SPECTRUM_MIN_HZ, SPEECH_TRACK_HOP_MS, SPEECH_TRACK_STRIDE, SpectrumAnalyzer, SpectrumFrame,
    SpectrumStream, SpeechTrackData, band_byte, band_edges, envelope_byte, spectrum_window_len,
    speech_track,
};
pub use stream_resample::StreamResampler;
pub use trim::{TrimOptions, Trimmed};
pub use vad::{
    EnergyScorer, SpeechScorer, Utterance, VAD_FRAME_SAMPLES, VAD_SAMPLE_RATE, VadEvent,
    VadOptions, VoiceDetector,
};
pub mod volume;
